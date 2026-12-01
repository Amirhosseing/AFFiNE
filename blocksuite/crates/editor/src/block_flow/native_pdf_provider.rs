//! Async off-main-thread native `PdfPageProvider` backed by `HayroPdfRenderer`:
//! - Parses each PDF on a background thread. The views that opened it own the parsed document
//!   through their leases, and render jobs share it without a lock. The provider keeps only weak
//!   references, so two views that open the same content share one parse.
//! - Retains ZERO permanent pixel caches in the provider; background worker completions live
//!   only in a bounded (`<= 32 MiB`) take-on-read staging mailbox until `PlaygroundView` moves
//!   them into its single authoritative `<= 96 MiB` viewer cache (or drops them via `drop_image`).

use std::{
    any::Any,
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Condvar, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

use blocksuite_preview::pdf::{HayroPdfRenderer, PdfPageRenderer, PdfRenderRequest};

use super::{
    EmbeddedPdfDocument, PdfAsyncPageResult, PdfPageCount, PdfPageProvider, PdfPreviewPage,
    code_preview::notify_preview_wakeup,
    pdf_preview::{
        MAX_SINGLE_PDF_PAGE_RGBA_BYTES, PdfOpenResult, PdfOpened, PdfStagingMailbox,
        clamp_pdf_raster_scale, fast_pdf_content_hash, hayro_page_sizes,
    },
    preview::rgba_buffer_to_render_image,
};

const PDF_WORKER_THREADS: usize = 2;
const MAX_QUEUED_PDF_JOBS: usize = 24;
/// Embedded cards and the viewer at 100% both show a page at this scale first.
const FIRST_PAGE_SCALE: f32 = 1.5;
const THUMB_SCALE: f32 = 0.35;

/// `(cache_key, byte length, sampled hash)`: finds documents of equal content. Equality itself
/// is always checked on the bytes.
type PdfDocKey = (String, usize, u64);
/// `(scope_id, (cache_key, byte length, document id), page, effective scale bits)`. The document
/// id is unique per parse, so two contents with one sampled hash never share a staged page.
type PdfJobKey = (u64, PdfDocKey, usize, u32);

fn same_bytes(a: &Arc<Vec<u8>>, b: &Arc<Vec<u8>>) -> bool {
    Arc::ptr_eq(a, b) || a.as_slice() == b.as_slice()
}

/// One parsed PDF. Shared by the views that opened it and by the render jobs that run on it.
struct ParsedPdf {
    /// The document part of every [`PdfJobKey`] of this parse.
    job_doc: PdfDocKey,
    bytes: Arc<Vec<u8>>,
    renderer: HayroPdfRenderer,
    page_sizes: Arc<[(f32, f32)]>,
}

impl ParsedPdf {
    fn parse(key: &PdfDocKey, bytes: Arc<Vec<u8>>) -> Option<Arc<Self>> {
        let renderer = HayroPdfRenderer::from_shared(Arc::clone(&bytes)).ok()?;
        if renderer.page_count() == 0 {
            return None;
        }
        let page_sizes = hayro_page_sizes(&renderer);
        static NEXT_DOC_ID: AtomicU64 = AtomicU64::new(1);
        let job_doc = (
            key.0.clone(),
            key.1,
            NEXT_DOC_ID.fetch_add(1, Ordering::Relaxed),
        );
        Some(Arc::new(Self {
            job_doc,
            bytes,
            renderer,
            page_sizes,
        }))
    }

    fn opened(self: &Arc<Self>) -> PdfOpenResult {
        PdfOpenResult::Ready(PdfOpened {
            page_count: self.page_sizes.len(),
            page_sizes: Arc::clone(&self.page_sizes),
            lease: Some(Arc::clone(self) as Arc<dyn Any + Send + Sync>),
        })
    }

    fn render(&self, page_index: usize, scale: f32) -> Option<(PdfPreviewPage, usize)> {
        let buf = self
            .renderer
            .render_page(PdfRenderRequest::for_page(page_index, scale))
            .ok()?;
        let bytes = buf.byte_len();
        let image = rgba_buffer_to_render_image(&buf)?;
        Some((
            PdfPreviewPage {
                page_index,
                page_count: self.page_sizes.len(),
                image,
                width_pt: buf.logical_width.max(1.0),
                height_pt: buf.logical_height.max(1.0),
            },
            bytes,
        ))
    }
}

#[derive(Default)]
struct DocTable {
    /// Parsed documents that some view or job still holds. Never keeps a document alive.
    live: HashMap<PdfDocKey, Weak<ParsedPdf>>,
    /// The bytes in a background parse and the scopes that wait for it.
    opening: HashMap<PdfDocKey, (Arc<Vec<u8>>, Vec<u64>)>,
    /// Finished parses not yet collected by their scope (taken on read), with the parsed bytes.
    /// `None` is a document that did not parse.
    opened: HashMap<(u64, PdfDocKey), (Arc<Vec<u8>>, Option<Arc<ParsedPdf>>)>,
}

/// What a scope gets when it asks [`DocTable`] for a document.
enum Joined {
    Ready(Arc<ParsedPdf>),
    Invalid,
    /// The scope waits for a background parse. `first` is set when this call created the
    /// parse, so the caller must queue it.
    Waiting {
        first: bool,
    },
}

impl DocTable {
    /// Collects a finished parse for `scope_id`, reuses a document another view holds, or adds
    /// `scope_id` to the waiters of the parse of `bytes`. Bytes that differ from the running
    /// parse under the same key wait for it to finish, then open on their own.
    fn join(&mut self, scope_id: u64, key: &PdfDocKey, bytes: &Arc<Vec<u8>>) -> Joined {
        if let Some((parsed_bytes, doc)) = self.opened.remove(&(scope_id, key.clone()))
            && same_bytes(&parsed_bytes, bytes)
        {
            return doc.map_or(Joined::Invalid, Joined::Ready);
        }
        if let Some(doc) = self.live_doc(key, bytes) {
            return Joined::Ready(doc);
        }
        match self.opening.get_mut(key) {
            Some((parsing, waiting)) if same_bytes(parsing, bytes) => {
                if !waiting.contains(&scope_id) {
                    waiting.push(scope_id);
                }
                Joined::Waiting { first: false }
            }
            Some(_) => Joined::Waiting { first: false },
            None => {
                self.opening
                    .insert(key.clone(), (Arc::clone(bytes), vec![scope_id]));
                Joined::Waiting { first: true }
            }
        }
    }

    fn live_doc(&self, key: &PdfDocKey, bytes: &Arc<Vec<u8>>) -> Option<Arc<ParsedPdf>> {
        self.live
            .get(key)
            .and_then(Weak::upgrade)
            .filter(|doc| same_bytes(&doc.bytes, bytes))
    }

    /// Forgets the opens of the keys `of_source` selects that `scope_id` waits for or has not
    /// collected.
    fn forget(&mut self, scope_id: u64, mut of_source: impl FnMut(&PdfDocKey) -> bool) {
        for (key, (_, waiting)) in &mut self.opening {
            if of_source(key) {
                waiting.retain(|&id| id != scope_id);
            }
        }
        self.opened
            .retain(|(id, key), _| *id != scope_id || !of_source(key));
    }
}

enum PdfJob {
    Open {
        key: PdfDocKey,
        bytes: Arc<Vec<u8>>,
    },
    Render {
        key: PdfJobKey,
        doc: Arc<ParsedPdf>,
        scale: f32,
        is_thumb: bool,
    },
}

impl PdfJob {
    fn render_key(&self) -> Option<(&PdfJobKey, bool)> {
        match self {
            Self::Open { .. } => None,
            Self::Render { key, is_thumb, .. } => Some((key, *is_thumb)),
        }
    }
}

struct PdfWorkerQueue {
    jobs: VecDeque<PdfJob>,
    in_flight: HashMap<PdfJobKey, bool>,
    live_scopes: HashSet<u64>,
    active_workers: usize,
}

impl Default for PdfWorkerQueue {
    fn default() -> Self {
        Self {
            jobs: VecDeque::new(),
            in_flight: HashMap::new(),
            live_scopes: HashSet::from([0]),
            active_workers: 0,
        }
    }
}

impl PdfWorkerQueue {
    /// Queues `job` ahead of thumbnails, or behind them when it is one. Drops thumbnails first,
    /// then the oldest page render, while the queue is full. Open jobs are never dropped.
    fn push(&mut self, job: PdfJob) {
        while self.jobs.len() >= MAX_QUEUED_PDF_JOBS {
            let victim = self
                .jobs
                .iter()
                .position(|j| j.render_key().is_some_and(|(_, thumb)| thumb))
                .or_else(|| self.jobs.iter().position(|j| j.render_key().is_some()));
            let Some(dropped) = victim.and_then(|idx| self.jobs.remove(idx)) else {
                break;
            };
            if let Some((key, _)) = dropped.render_key() {
                self.in_flight.remove(key);
            }
        }
        if let Some((key, is_thumb)) = job.render_key() {
            self.in_flight.insert(key.clone(), is_thumb);
            if is_thumb {
                self.jobs.push_back(job);
                return;
            }
        }
        let first_thumb = self
            .jobs
            .iter()
            .position(|j| j.render_key().is_some_and(|(_, thumb)| thumb))
            .unwrap_or(self.jobs.len());
        self.jobs.insert(first_thumb, job);
    }

    fn retain_renders(&mut self, mut keep: impl FnMut(&PdfJobKey, bool) -> bool) {
        self.jobs
            .retain(|job| job.render_key().is_none_or(|(key, thumb)| keep(key, thumb)));
        self.in_flight.retain(|key, thumb| keep(key, *thumb));
    }
}

struct NativePdfRuntime {
    docs: Mutex<DocTable>,
    mailbox: Mutex<PdfStagingMailbox<PdfJobKey>>,
    queue: Mutex<PdfWorkerQueue>,
    cv_work: Condvar,
    cv_idle: Condvar,
    next_scope_id: AtomicU64,
    completed_renders: AtomicU64,
}

fn pdf_runtime() -> &'static Arc<NativePdfRuntime> {
    static RT: OnceLock<Arc<NativePdfRuntime>> = OnceLock::new();
    RT.get_or_init(|| {
        let rt = Arc::new(NativePdfRuntime {
            docs: Mutex::new(DocTable::default()),
            mailbox: Mutex::new(PdfStagingMailbox::with_cap(MAX_SINGLE_PDF_PAGE_RGBA_BYTES)),
            queue: Mutex::new(PdfWorkerQueue::default()),
            cv_work: Condvar::new(),
            cv_idle: Condvar::new(),
            next_scope_id: AtomicU64::new(1),
            completed_renders: AtomicU64::new(0),
        });
        for idx in 0..PDF_WORKER_THREADS {
            let worker_rt = Arc::clone(&rt);
            let _ = std::thread::Builder::new()
                .name(format!("affine-pdf-preview-{idx}"))
                .spawn(move || pdf_worker_loop(worker_rt));
        }
        rt
    })
}

impl NativePdfRuntime {
    fn docs(&self) -> std::sync::MutexGuard<'_, DocTable> {
        self.docs.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, PdfWorkerQueue> {
        self.queue.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn mailbox(&self) -> std::sync::MutexGuard<'_, PdfStagingMailbox<PdfJobKey>> {
        self.mailbox.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Parses `bytes` on the calling thread unless a view already holds the same content.
    /// Only the synchronous entry points use this. They have only a slice, so they copy it.
    fn parse_now(&self, cache_key: &str, bytes: &[u8]) -> Option<Arc<ParsedPdf>> {
        let key = doc_key_for(cache_key, bytes);
        let bytes = Arc::new(bytes.to_vec());
        if let Some(doc) = self.docs().live_doc(&key, &bytes) {
            return Some(doc);
        }
        let doc = ParsedPdf::parse(&key, bytes)?;
        let mut docs = self.docs();
        docs.live.retain(|_, weak| weak.strong_count() > 0);
        docs.live.insert(key, Arc::downgrade(&doc));
        Some(doc)
    }

    /// Takes the staged result of `doc`'s page or queues its render.
    fn request_page(
        &self,
        scope_id: u64,
        doc: &Arc<ParsedPdf>,
        page_index: usize,
        scale: f32,
    ) -> PdfAsyncPageResult {
        let Some(&(w_pt, h_pt)) = doc.page_sizes.get(page_index) else {
            return PdfAsyncPageResult::Failed;
        };
        let eff_scale = clamp_pdf_raster_scale(w_pt, h_pt, scale);
        let job_key: PdfJobKey = (
            scope_id,
            doc.job_doc.clone(),
            page_index,
            eff_scale.to_bits(),
        );
        if let Some(staged) = self.mailbox().take(&job_key) {
            return match staged {
                Ok(page) => PdfAsyncPageResult::Ready(page),
                Err(()) => PdfAsyncPageResult::Failed,
            };
        }
        {
            let mut q = self.queue();
            q.live_scopes.insert(scope_id);
            if !q.in_flight.contains_key(&job_key) {
                q.push(PdfJob::Render {
                    key: job_key,
                    doc: Arc::clone(doc),
                    scale: eff_scale,
                    is_thumb: (scale - THUMB_SCALE).abs() < 1e-4,
                });
            }
        }
        self.cv_work.notify_one();
        PdfAsyncPageResult::Pending
    }

    fn open(&self, key: PdfDocKey, bytes: Arc<Vec<u8>>) {
        let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let doc = ParsedPdf::parse(&key, Arc::clone(&bytes))?;
            let (w_pt, h_pt) = doc.page_sizes[0];
            let scale = clamp_pdf_raster_scale(w_pt, h_pt, FIRST_PAGE_SCALE);
            let first = doc.render(0, scale).map(|page| (scale.to_bits(), page));
            Some((doc, first))
        }))
        .ok()
        .flatten();
        let (parsed, first_page) = match parsed {
            Some((doc, first)) => (Some(doc), first),
            None => (None, None),
        };
        let mut docs = self.docs();
        let waiting = match docs.opening.get(&key) {
            Some((parsing, _)) if same_bytes(parsing, &bytes) => docs
                .opening
                .remove(&key)
                .map(|(_, waiting)| waiting)
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if let Some(doc) = &parsed {
            docs.live.retain(|_, weak| weak.strong_count() > 0);
            docs.live.insert(key.clone(), Arc::downgrade(doc));
        }
        // The first page goes to every waiting view before the document does, so the view shows
        // it after one wakeup. Embedded cards and the viewer at 100% both ask for it first.
        if let (Some(doc), Some((scale_bits, (page, page_bytes)))) = (&parsed, first_page) {
            self.completed_renders.fetch_add(1, Ordering::Relaxed);
            let q = self.queue();
            let mut mb = self.mailbox();
            for &scope_id in waiting.iter().filter(|id| q.live_scopes.contains(id)) {
                let job_key = (scope_id, doc.job_doc.clone(), 0, scale_bits);
                let _ = mb.stage_ready(job_key, page.clone(), page_bytes);
            }
        }
        for &scope_id in &waiting {
            let result = (Arc::clone(&bytes), parsed.as_ref().map(Arc::clone));
            docs.opened.insert((scope_id, key.clone()), result);
        }
        drop(docs);
        if !waiting.is_empty() {
            notify_preview_wakeup();
        }
    }

    fn render(&self, key: PdfJobKey, doc: Arc<ParsedPdf>, scale: f32) {
        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| doc.render(key.2, scale)))
                .ok()
                .flatten();
        drop(doc);
        if outcome.is_some() {
            self.completed_renders.fetch_add(1, Ordering::Relaxed);
        }
        let staged_now = {
            let mut q = self.queue();
            let still_wanted = q.in_flight.remove(&key).is_some() && q.live_scopes.contains(&key.0);
            if still_wanted {
                let mut mb = self.mailbox();
                match outcome {
                    Some((page, bytes)) => {
                        let _ = mb.stage_ready(key, page, bytes);
                    }
                    None => mb.stage_failed(key),
                }
            }
            still_wanted
        };
        if staged_now {
            notify_preview_wakeup();
        }
    }
}

fn doc_key_for(cache_key: &str, bytes: &[u8]) -> PdfDocKey {
    (
        cache_key.to_string(),
        bytes.len(),
        fast_pdf_content_hash(bytes),
    )
}

fn pdf_worker_loop(rt: Arc<NativePdfRuntime>) {
    loop {
        let job = {
            let mut q = rt.queue();
            while q.jobs.is_empty() {
                q = rt.cv_work.wait(q).unwrap_or_else(|p| p.into_inner());
            }
            let Some(job) = q.jobs.pop_front() else {
                continue;
            };
            q.active_workers += 1;
            job
        };
        match job {
            PdfJob::Open { key, bytes } => rt.open(key, bytes),
            PdfJob::Render {
                key, doc, scale, ..
            } => rt.render(key, doc, scale),
        }
        let mut q = rt.queue();
        q.active_workers = q.active_workers.saturating_sub(1);
        if q.jobs.is_empty() && q.active_workers == 0 {
            rt.cv_idle.notify_all();
        }
    }
}

pub(super) struct NativePdfPageProvider;

impl PdfPageProvider for NativePdfPageProvider {
    fn page_count(&self, cache_key: &str, bytes: &[u8]) -> PdfPageCount {
        match pdf_runtime().parse_now(cache_key, bytes) {
            Some(doc) => PdfPageCount::Ready(doc.page_sizes.len()),
            None => PdfPageCount::Invalid,
        }
    }

    fn page_dimensions(&self, cache_key: &str, bytes: &[u8]) -> Option<Vec<(f32, f32)>> {
        let doc = pdf_runtime().parse_now(cache_key, bytes)?;
        Some(doc.page_sizes.to_vec())
    }

    fn render_pdf_page(
        &self,
        cache_key: &str,
        bytes: &[u8],
        page_index: usize,
        scale: f32,
    ) -> Option<PdfPreviewPage> {
        let doc = pdf_runtime().parse_now(cache_key, bytes)?;
        let &(w_pt, h_pt) = doc.page_sizes.get(page_index)?;
        doc.render(page_index, clamp_pdf_raster_scale(w_pt, h_pt, scale))
            .map(|(page, _)| page)
    }

    fn open_document(&self, scope_id: u64, cache_key: &str, bytes: &Arc<Vec<u8>>) -> PdfOpenResult {
        let key = doc_key_for(cache_key, bytes);
        let rt = pdf_runtime();
        let first_waiter = match rt.docs().join(scope_id, &key, bytes) {
            Joined::Ready(doc) => return doc.opened(),
            Joined::Invalid => return PdfOpenResult::Invalid,
            Joined::Waiting { first } => first,
        };
        let mut q = rt.queue();
        q.live_scopes.insert(scope_id);
        if first_waiter {
            q.push(PdfJob::Open {
                key,
                bytes: Arc::clone(bytes),
            });
            drop(q);
            rt.cv_work.notify_one();
        }
        PdfOpenResult::Pending
    }

    fn request_page(
        &self,
        doc: &EmbeddedPdfDocument,
        page_index: usize,
        scale: f32,
    ) -> PdfAsyncPageResult {
        let parsed = doc
            .lease
            .as_ref()
            .and_then(|lease| Arc::clone(lease).downcast::<ParsedPdf>().ok());
        match parsed {
            Some(parsed) => pdf_runtime().request_page(doc.scope_id, &parsed, page_index, scale),
            None => PdfAsyncPageResult::Failed,
        }
    }
}

/// Registers a fresh live view scope ID in the native background PDF runtime.
pub fn register_native_pdf_scope() -> u64 {
    let rt = pdf_runtime();
    let id = rt.next_scope_id.fetch_add(1, Ordering::Relaxed);
    rt.queue().live_scopes.insert(id);
    id
}

/// Drops unstarted background jobs (and cancels in-flight staging) for `(scope_id, source_id)`
/// outside `keep_pages` and `keep_exact_keys`.
pub fn prune_unstarted_native_pdf_jobs_for_source(
    scope_id: u64,
    source_id: &str,
    keep_pages: &HashSet<usize>,
    keep_exact_keys: &HashSet<(usize, u32)>,
    keep_thumbs: bool,
) {
    pdf_runtime().queue().retain_renders(|key, is_thumb| {
        key.0 != scope_id
            || key.1.0 != source_id
            || (keep_thumbs && is_thumb)
            || keep_exact_keys.contains(&(key.2, key.3))
            || keep_pages.contains(&key.2)
    });
}

/// Prunes queued and in-flight jobs for `(scope_id, source_id)` to the exact `(page_index, scale_bits)`
/// set currently wanted by the viewer and any pending embedded previews, preventing superseded
/// pre-zoom jobs from staging stale bitmaps after completion. It also forgets an open of
/// `source_id` that `scope_id` waits for or has not collected: a view prunes a source only when
/// its document is open or nothing of the view wants it any more.
pub fn prune_native_pdf_jobs_to_exact_keys(
    scope_id: u64,
    source_id: &str,
    keep_keys: &HashSet<(usize, u32)>,
) {
    let rt = pdf_runtime();
    rt.docs().forget(scope_id, |key| key.0 == source_id);
    rt.queue().retain_renders(|key, _| {
        key.0 != scope_id || key.1.0 != source_id || keep_keys.contains(&(key.2, key.3))
    });
}

/// Retires `scope_id`, cancels all queued/in-flight background jobs, forgets the parses it has
/// not collected, and drains all staged previews belonging to `scope_id` when a view or its
/// document state is cleared or dropped.
pub fn clear_native_pdf_scope(scope_id: u64) -> Vec<Arc<ui::RenderImage>> {
    let rt = pdf_runtime();
    rt.docs().forget(scope_id, |_| true);
    let drained = {
        let mut q = rt.queue();
        if scope_id != 0 {
            q.live_scopes.remove(&scope_id);
        }
        q.retain_renders(|key, _| key.0 != scope_id);
        rt.mailbox()
            .drain_matching(|(sc_id, _, _, _)| *sc_id == scope_id)
    };
    rt.docs().live.retain(|_, weak| weak.strong_count() > 0);
    drained
}

/// Deterministically blocks until all enqueued native background PDF preview jobs complete.
/// Intended for headless offscreen screenshot harnesses and `TestSession::settle` (zero `sleep`).
pub fn flush_native_pdf_previews() {
    let rt = pdf_runtime();
    let mut q = rt.queue();
    while !q.jobs.is_empty() || q.active_workers > 0 {
        q = rt.cv_idle.wait(q).unwrap_or_else(|p| p.into_inner());
    }
}

/// Drains unconsumed staged background PDF renders belonging strictly to `(scope_id, source_id)`
/// (excluding `keep_scales`), returning their `RenderImage` handles for deferred `window.drop_image`
/// reclamation without disturbing other views or embedded previews.
pub fn clear_staged_native_pdf_previews_for_source(
    scope_id: u64,
    source_id: &str,
    keep_scales: &[u32],
) -> Vec<Arc<ui::RenderImage>> {
    pdf_runtime()
        .mailbox()
        .drain_matching(|(sc_id, doc_k, _, sc)| {
            *sc_id == scope_id && doc_k.0 == source_id && !keep_scales.contains(sc)
        })
}

/// Drains staged background PDF renders for `(scope_id, source_id)` whose `(page_index, scale_bits)`
/// is NOT in `keep_keys`, immediately reclaiming superseded fallback scales (`1.0x`) once upgraded.
pub fn retain_staged_native_pdf_previews_for_source(
    scope_id: u64,
    source_id: &str,
    keep_keys: &HashSet<(usize, u32)>,
) -> Vec<Arc<ui::RenderImage>> {
    pdf_runtime()
        .mailbox()
        .drain_matching(|(sc_id, doc_k, page_idx, sc)| {
            *sc_id == scope_id && doc_k.0 == source_id && !keep_keys.contains(&(*page_idx, *sc))
        })
}

/// Total RGBA bytes currently waiting in the native staging mailbox across all scopes.
pub fn native_pdf_staged_bytes() -> usize {
    pdf_runtime().mailbox().total_bytes()
}

/// Total RGBA bytes currently waiting in the native staging mailbox for `scope_id`.
pub fn native_pdf_staged_bytes_for_scope(scope_id: u64) -> usize {
    pdf_runtime()
        .mailbox()
        .bytes_matching(|(sc_id, _, _, _)| *sc_id == scope_id)
}

/// Monotonic count of completed background PDF page rasterizations.
pub fn native_pdf_completed_renders() -> u64 {
    pdf_runtime().completed_renders.load(Ordering::Relaxed)
}

/// Returns `true` when no native background PDF rasterization jobs are queued or running.
pub fn native_pdf_is_idle() -> bool {
    let q = pdf_runtime().queue();
    q.jobs.is_empty() && q.active_workers == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A valid PDF whose page text carries `marker`, so every test owns distinct content.
    fn marked_pdf(marker: &str, pages: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let mut push = |out: &mut Vec<u8>, body: String| {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).as_bytes());
        };
        push(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
        push(
            &mut out,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {pages} >>",
                kids.join(" ")
            ),
        );
        push(
            &mut out,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        );
        for i in 0..pages {
            push(
                &mut out,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 120] \
                     /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
                    5 + i * 2
                ),
            );
            let stream = format!("BT /F1 12 Tf 10 60 Td ({marker} {i}) Tj ET");
            push(
                &mut out,
                format!(
                    "<< /Length {} >>\nstream\n{stream}\nendstream",
                    stream.len()
                ),
            );
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
        );
        for off in &offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                offsets.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    fn ready_lease(result: PdfOpenResult) -> Arc<ParsedPdf> {
        let PdfOpenResult::Ready(opened) = result else {
            panic!("the document must be open after the background parse");
        };
        opened
            .lease
            .expect("the native provider hands out a lease")
            .downcast::<ParsedPdf>()
            .ok()
            .expect("the lease is the parsed document")
    }

    #[test]
    fn pdf_doc_table_join_queues_one_parse_per_content_checks_bytes_and_hands_out_results_once() {
        let bytes = Arc::new(marked_pdf("join", 1));
        let copy = Arc::new(bytes.to_vec());
        let mut other = bytes.to_vec();
        other[bytes.len() / 2] ^= 1;
        let other = Arc::new(other);
        let key = doc_key_for("src", &bytes);
        let mut table = DocTable::default();
        let joins: [(u64, &Arc<Vec<u8>>, bool); 5] = [
            (1, &bytes, true),
            (1, &bytes, false),
            (2, &copy, false),
            (1, &bytes, false),
            (3, &other, false),
        ];
        for (step, (scope, payload, first)) in joins.into_iter().enumerate() {
            assert!(
                matches!(table.join(scope, &key, payload), Joined::Waiting { first: f } if f == first),
                "join {step} of scope {scope} queues a parse: {first}"
            );
        }
        assert_eq!(
            table.opening[&key].1,
            vec![1, 2],
            "other bytes under the same key wait without joining"
        );

        let doc = ParsedPdf::parse(&key, Arc::clone(&bytes)).unwrap();
        table.opening.remove(&key);
        table.live.insert(key.clone(), Arc::downgrade(&doc));
        table.opened.insert(
            (1, key.clone()),
            (Arc::clone(&bytes), Some(Arc::clone(&doc))),
        );
        table
            .opened
            .insert((2, key.clone()), (Arc::clone(&bytes), None));
        table
            .opened
            .insert((4, key.clone()), (Arc::clone(&other), None));
        let cases: [(u64, &Arc<Vec<u8>>, &str); 5] = [
            (1, &bytes, "ready from the finished parse"),
            (2, &copy, "invalid from the finished parse"),
            (
                4,
                &bytes,
                "ready from the live document, the failed parse had other bytes",
            ),
            (3, &copy, "ready from the live document of another view"),
            (3, &other, "waiting, the live document has other bytes"),
        ];
        for (scope, payload, expect) in cases {
            let got = match table.join(scope, &key, payload) {
                Joined::Ready(d) if Arc::ptr_eq(&d, &doc) => "ready",
                Joined::Ready(_) => "ready with another document",
                Joined::Invalid => "invalid",
                Joined::Waiting { .. } => "waiting",
            };
            assert!(
                expect.starts_with(got),
                "scope {scope}: got {got}, expected {expect}"
            );
        }
        assert!(table.opened.is_empty(), "finished parses are taken on read");

        table
            .opened
            .insert((5, key.clone()), (Arc::clone(&bytes), None));
        table.forget(5, |k| k.0 == "src");
        table.forget(3, |k| k.0 == "src");
        assert!(table.opened.is_empty() && table.opening[&key].1.is_empty());
        drop(doc);
        assert!(
            table.live_doc(&key, &bytes).is_none(),
            "the table never keeps a document alive"
        );
    }

    #[test]
    fn pdf_two_scopes_opening_the_same_content_share_one_parse_and_release_it_with_the_last_lease()
    {
        let rt = pdf_runtime();
        let provider = NativePdfPageProvider;
        let bytes = Arc::new(marked_pdf("two-scopes", 3));
        let (scope_a, scope_b) = (register_native_pdf_scope(), register_native_pdf_scope());
        assert!(matches!(
            provider.open_document(scope_a, "src-two", &bytes),
            PdfOpenResult::Pending | PdfOpenResult::Ready(_)
        ));
        let b_first = provider.open_document(scope_b, "src-two", &bytes);
        flush_native_pdf_previews();
        let lease_a = ready_lease(provider.open_document(scope_a, "src-two", &bytes));
        let lease_b = match b_first {
            PdfOpenResult::Ready(_) => ready_lease(b_first),
            _ => ready_lease(provider.open_document(scope_b, "src-two", &bytes)),
        };
        assert!(
            Arc::ptr_eq(&lease_a, &lease_b),
            "both scopes hold the one parsed document"
        );
        assert!(
            std::ptr::eq(lease_a.bytes.as_slice(), bytes.as_slice()),
            "the parse keeps the caller's allocation"
        );

        let handle = |scope_id: u64, lease: &Arc<ParsedPdf>| EmbeddedPdfDocument {
            renderer: None,
            scope_id,
            cache_key: "src-two".into(),
            bytes: Arc::clone(&bytes),
            page_count: lease.page_sizes.len(),
            page_sizes: Arc::clone(&lease.page_sizes),
            lease: Some(Arc::clone(lease) as Arc<dyn Any + Send + Sync>),
        };
        let (doc_a, doc_b) = (handle(scope_a, &lease_a), handle(scope_b, &lease_b));
        assert!(
            matches!(
                provider.request_page(&doc_a, 0, FIRST_PAGE_SCALE),
                PdfAsyncPageResult::Ready(ref page) if page.page_index == 0
            ),
            "the first page is rendered together with the parse"
        );
        assert!(matches!(
            provider.request_page(&doc_b, 2, 1.0),
            PdfAsyncPageResult::Pending
        ));
        drop(clear_native_pdf_scope(scope_a));
        drop((doc_a, lease_a));
        flush_native_pdf_previews();
        assert!(
            matches!(
                provider.request_page(&doc_b, 2, 1.0),
                PdfAsyncPageResult::Ready(ref page) if page.page_index == 2
            ),
            "closing scope A leaves the job of scope B running"
        );

        drop(doc_b);
        drop(lease_b);
        let _ = clear_native_pdf_scope(scope_b);
        let key = doc_key_for("src-two", &bytes);
        let docs = rt.docs();
        assert!(
            !docs.live.contains_key(&key),
            "the weak entry goes with the last lease"
        );
        assert!(!docs.opening.contains_key(&key));
        assert!(
            docs.opened
                .keys()
                .all(|(scope, _)| *scope != scope_a && *scope != scope_b)
        );
        drop(docs);
        assert_eq!(native_pdf_staged_bytes_for_scope(scope_a), 0);
        assert_eq!(native_pdf_staged_bytes_for_scope(scope_b), 0);
    }

    #[test]
    fn pdf_pruned_source_forgets_the_open_and_its_first_page_for_that_scope() {
        let rt = pdf_runtime();
        let bytes = Arc::new(marked_pdf("abandoned", 2));
        let scope = register_native_pdf_scope();
        assert!(matches!(
            NativePdfPageProvider.open_document(scope, "src-gone", &bytes),
            PdfOpenResult::Pending
        ));
        prune_native_pdf_jobs_to_exact_keys(scope, "src-gone", &HashSet::new());
        flush_native_pdf_previews();
        prune_native_pdf_jobs_to_exact_keys(scope, "src-gone", &HashSet::new());
        drop(retain_staged_native_pdf_previews_for_source(
            scope,
            "src-gone",
            &HashSet::new(),
        ));
        let key = doc_key_for("src-gone", &bytes);
        let docs = rt.docs();
        assert!(!docs.opened.contains_key(&(scope, key.clone())));
        assert!(
            docs.opening
                .get(&key)
                .is_none_or(|(_, w)| !w.contains(&scope))
        );
        assert!(
            docs.live
                .get(&key)
                .is_none_or(|weak| weak.strong_count() == 0),
            "nothing keeps the abandoned document alive"
        );
        drop(docs);
        assert_eq!(native_pdf_staged_bytes_for_scope(scope), 0);
        drop(clear_native_pdf_scope(scope));
    }
}
