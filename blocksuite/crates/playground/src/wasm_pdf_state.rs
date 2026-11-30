//! Scoped state machine for WebAssembly (`wasm32`) worker-backed PDF page counts and page
//! rasterization requests (`WasmPdfPageProvider`).
//!
//! Isolates per-view `scope_id` requests so:
//! - Closing view A (`clear_scope(scope_a)`) cancels A's pending entries without dropping B's;
//! - A single-page worker error (`deliver_page_error`) affects only scopes still waiting on that
//!   exact `(pdf_key, page_index, scale_bits)` request and never invalidates a valid document
//!   `PdfPageCount::Ready` or clobbers another view's in-flight page request;
//! - Document-level parse failures (`deliver_doc_error`) update `counts` independently.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use crate::block_flow::{
    PdfPageCount, PdfPreviewPage, PdfStagingMailbox, downsample_rgba_2x_until_cap,
    rgba_pixels_to_render_image,
};

pub(crate) type PdfPageKey = (u64, String, usize, u32);

pub(crate) struct WasmPdfState {
    counts: HashMap<String, PdfPageCount>,
    count_in_flight: HashSet<String>,
    pages: PdfStagingMailbox<PdfPageKey>,
    in_flight: HashSet<PdfPageKey>,
    cap_bytes: usize,
}

impl WasmPdfState {
    pub(crate) fn new(cap_bytes: usize) -> Self {
        Self {
            counts: HashMap::new(),
            count_in_flight: HashSet::new(),
            pages: PdfStagingMailbox::with_cap(cap_bytes),
            in_flight: HashSet::new(),
            cap_bytes,
        }
    }

    /// Returns `Ok(status)` when cached or already in-flight, or `Err(())` when the caller must
    /// dispatch a fresh `requestPdfPageCount` worker message.
    pub(crate) fn query_or_begin_count(&mut self, pdf_key: &str) -> Result<PdfPageCount, ()> {
        if let Some(&status) = self.counts.get(pdf_key) {
            return Ok(status);
        }
        if self.count_in_flight.insert(pdf_key.to_string()) {
            Err(())
        } else {
            Ok(PdfPageCount::Pending)
        }
    }

    pub(crate) fn cancel_count_request(&mut self, pdf_key: &str) {
        self.count_in_flight.remove(pdf_key);
    }

    /// Consumes a staged page result if present; otherwise registers `(scope_id, pdf_key,
    /// page_index, scale_bits)` in `in_flight` and reports whether a worker request must be sent.
    pub(crate) fn take_staged_or_begin_page(
        &mut self,
        scope_id: u64,
        pdf_key: &str,
        page_index: usize,
        scale: f32,
    ) -> (Option<Result<PdfPreviewPage, ()>>, bool) {
        let scale_bits = scale.to_bits();
        let key: PdfPageKey = (scope_id, pdf_key.to_string(), page_index, scale_bits);
        if let Some(staged) = self.pages.take(&key) {
            return (Some(staged), false);
        }
        let already_in_flight = self
            .in_flight
            .iter()
            .any(|(_, k, p, s)| k == pdf_key && *p == page_index && *s == scale_bits);
        self.in_flight.insert(key);
        (None, !already_in_flight)
    }

    pub(crate) fn cancel_page_request(
        &mut self,
        scope_id: u64,
        pdf_key: &str,
        page_index: usize,
        scale: f32,
    ) {
        let key: PdfPageKey = (scope_id, pdf_key.to_string(), page_index, scale.to_bits());
        self.in_flight.remove(&key);
    }

    pub(crate) fn deliver_page_count(&mut self, pdf_key: String, page_count: usize) {
        self.count_in_flight.remove(&pdf_key);
        let status = if page_count > 0 {
            PdfPageCount::Ready(page_count)
        } else {
            PdfPageCount::Invalid
        };
        self.counts.insert(pdf_key, status);
    }

    /// Marks document-level `page_count` parsing as `Invalid` without clobbering unrelated
    /// in-flight page requests.
    pub(crate) fn deliver_doc_error(&mut self, pdf_key: String) {
        self.count_in_flight.remove(&pdf_key);
        self.counts.insert(pdf_key, PdfPageCount::Invalid);
    }

    /// Delivers a single-page render failure strictly to scopes still waiting on
    /// `(pdf_key, page_index, scale.to_bits())`, leaving document `counts` and other pages intact.
    pub(crate) fn deliver_page_error(
        &mut self,
        pdf_key: &str,
        page_index: usize,
        scale: f32,
    ) -> bool {
        let s_bits = scale.to_bits();
        let mut scopes = Vec::new();
        self.in_flight.retain(|(sc, k, p, s)| {
            let hit = k == pdf_key && *p == page_index && *s == s_bits;
            if hit {
                scopes.push(*sc);
            }
            !hit
        });
        if scopes.is_empty() {
            return false;
        }
        for sc in scopes {
            self.pages
                .stage_failed((sc, pdf_key.to_string(), page_index, s_bits));
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn deliver_page_ready(
        &mut self,
        pdf_key: String,
        page_index: usize,
        page_count: usize,
        scale: f32,
        width_px: u32,
        height_px: u32,
        rgba: &[u8],
    ) -> bool {
        let s_bits = scale.to_bits();
        let mut scopes = Vec::new();
        self.in_flight.retain(|(sc, k, p, s)| {
            let hit = k == &pdf_key && *p == page_index && *s == s_bits;
            if hit {
                scopes.push(*sc);
            }
            !hit
        });
        if scopes.is_empty() {
            return false;
        }
        let safe_scale = scale.max(f32::EPSILON);
        let orig_w_pt = ((width_px as f32) / safe_scale).max(1.0);
        let orig_h_pt = ((height_px as f32) / safe_scale).max(1.0);
        let (eff_w, eff_h, eff_rgba) =
            downsample_rgba_2x_until_cap(width_px, height_px, rgba, self.cap_bytes);
        if let Some(image) = rgba_pixels_to_render_image(eff_w, eff_h, &eff_rgba) {
            self.counts
                .insert(pdf_key.clone(), PdfPageCount::Ready(page_count));
            for sc in scopes {
                let page = PdfPreviewPage {
                    page_index,
                    page_count,
                    image: Arc::clone(&image),
                    width_pt: orig_w_pt,
                    height_pt: orig_h_pt,
                };
                let _ = self.pages.stage_ready(
                    (sc, pdf_key.clone(), page_index, s_bits),
                    page,
                    eff_rgba.len(),
                );
            }
        } else {
            for sc in scopes {
                self.pages
                    .stage_failed((sc, pdf_key.clone(), page_index, s_bits));
            }
        }
        true
    }

    pub(crate) fn prune_source(
        &mut self,
        scope_id: u64,
        source_id: &str,
        keep_keys: &HashSet<(usize, u32)>,
    ) -> Vec<Arc<ui::RenderImage>> {
        let prefix = format!("{source_id}:");
        let matches_src = |k: &str| k == source_id || k.starts_with(&prefix);
        self.in_flight.retain(|(sc, k, p, s)| {
            *sc != scope_id || !matches_src(k) || keep_keys.contains(&(*p, *s))
        });
        self.pages.drain_matching(|(sc, k, p, s)| {
            *sc == scope_id && matches_src(k) && !keep_keys.contains(&(*p, *s))
        })
    }

    pub(crate) fn clear_scope(&mut self, scope_id: u64) -> Vec<Arc<ui::RenderImage>> {
        self.in_flight.retain(|(sc, _, _, _)| *sc != scope_id);
        self.pages.drain_matching(|(sc, _, _, _)| *sc == scope_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_closed_scope_page_error_preserves_other_scope_pending_page_and_valid_count() {
        let mut state = WasmPdfState::new(32 * 1024 * 1024);
        assert_eq!(state.query_or_begin_count("doc"), Err(()));
        state.deliver_page_count("doc".into(), 5);
        assert_eq!(
            state.query_or_begin_count("doc"),
            Ok(PdfPageCount::Ready(5))
        );

        // View A (scope 1) requests page 0; View B (scope 2) requests page 1 of the same PDF.
        let (staged_a, send_a) = state.take_staged_or_begin_page(1, "doc", 0, 1.0);
        assert!(staged_a.is_none() && send_a);
        let (staged_b, send_b) = state.take_staged_or_begin_page(2, "doc", 1, 1.0);
        assert!(staged_b.is_none() && send_b);

        // View A closes before page 0 finishes; late error for page 0 arrives afterwards.
        let _ = state.clear_scope(1);
        assert!(
            !state.deliver_page_error("doc", 0, 1.0),
            "late error for closed scope A must be ignored without staging or waking"
        );
        assert_eq!(
            state.query_or_begin_count("doc"),
            Ok(PdfPageCount::Ready(5)),
            "single-page error must never downgrade known valid page count to Invalid"
        );
        assert_eq!(
            state.in_flight.len(),
            1,
            "view B's pending request for page 1 must remain registered"
        );

        // View B's page 1 succeeds and is consumed directly without re-sending!
        let rgba = vec![255u8; 4 * 4 * 4];
        assert!(state.deliver_page_ready("doc".into(), 1, 5, 1.0, 4, 4, &rgba));
        let (consumed_b, resend_b) = state.take_staged_or_begin_page(2, "doc", 1, 1.0);
        assert!(!resend_b);
        let page = consumed_b.expect("staged ready").expect("valid page");
        assert_eq!((page.page_index, page.page_count), (1, 5));

        // Open-scope page error marks only the failing page as Failed while keeping count Ready(5).
        let (_, send_c) = state.take_staged_or_begin_page(2, "doc", 2, 1.0);
        assert!(send_c);
        assert!(state.deliver_page_error("doc", 2, 1.0));
        let (failed_c, resend_c) = state.take_staged_or_begin_page(2, "doc", 2, 1.0);
        assert!(!resend_c && matches!(failed_c, Some(Err(()))));
        assert_eq!(
            state.query_or_begin_count("doc"),
            Ok(PdfPageCount::Ready(5))
        );

        // Document-level parse error independently marks invalid PDFs as Invalid.
        assert_eq!(state.query_or_begin_count("cancelled"), Err(()));
        state.cancel_count_request("cancelled");
        assert_eq!(state.query_or_begin_count("cancelled"), Err(()));
        state.cancel_count_request("cancelled");

        let (_, send_cancel) = state.take_staged_or_begin_page(2, "doc:4:deadbeef", 3, 1.0);
        assert!(send_cancel);
        state.cancel_page_request(2, "doc:4:deadbeef", 3, 1.0);
        let (_, send_prune) = state.take_staged_or_begin_page(2, "doc:4:deadbeef", 4, 1.0);
        assert!(send_prune);
        let drained = state.prune_source(2, "doc", &HashSet::new());
        assert!(drained.is_empty() && state.in_flight.is_empty());

        assert_eq!(state.query_or_begin_count("corrupt"), Err(()));
        state.deliver_doc_error("corrupt".into());
        assert_eq!(
            state.query_or_begin_count("corrupt"),
            Ok(PdfPageCount::Invalid)
        );
    }
}
