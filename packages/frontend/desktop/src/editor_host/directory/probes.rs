//! Load known synced documents and probe cold surface candidates.

use std::collections::HashSet;

#[cfg(not(target_family = "wasm"))]
use std::{collections::HashMap, rc::Rc};

#[cfg(not(target_family = "wasm"))]
use std::{
    fs::{self, File, Metadata},
    io::{Read, Seek, SeekFrom},
    time::SystemTime,
};

#[cfg(not(target_family = "wasm"))]
use blocksuite_playground_doc::session::PageDocSession;

use crate::doc_store::DesktopDocStore;
#[cfg(not(target_family = "wasm"))]
use crate::{sqlite_loader::SqliteLazyBacking, workbench::DesktopShellView};

#[cfg(not(target_family = "wasm"))]
use super::{DesktopDirectory, surface_targets};

#[derive(Default)]
pub(super) struct Probes {
    stamp: Option<ProbeStamp>,
    missing_synced: HashSet<String>,
    #[cfg(not(target_family = "wasm"))]
    pub(super) surface_targets: HashMap<String, HashSet<String>>,
    #[cfg(not(target_family = "wasm"))]
    pub(super) running: bool,
    #[cfg(not(target_family = "wasm"))]
    completed: Option<BatchResult>,
}

#[derive(Clone, PartialEq, Eq)]
struct ProbeStamp {
    meta_rev: u64,
    #[cfg(not(target_family = "wasm"))]
    sqlite: Option<SqliteDiskStamp>,
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, PartialEq, Eq)]
pub(super) struct SqliteDiskStamp {
    pub(super) database: Option<FileStamp>,
    pub(super) wal: Option<(FileStamp, Option<WalFrames>)>,
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, PartialEq, Eq)]
pub(super) struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    identity_and_change: (u64, u64, i64, i64),
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, PartialEq, Eq)]
pub(super) struct WalFrames {
    salt: [u8; 8],
    last_checksum: Option<[u8; 8]>,
}

impl Probes {
    fn check_stamp(&mut self, store: &DesktopDocStore, checked: &mut bool) {
        if *checked {
            return;
        }
        *checked = true;
        let stamp = ProbeStamp {
            meta_rev: store.derived.meta_rev,
            #[cfg(not(target_family = "wasm"))]
            sqlite: store
                .sqlite_backing
                .as_ref()
                .map(|backing| SqliteDiskStamp::read(&backing.path)),
        };
        if self.stamp.as_ref() != Some(&stamp) {
            self.missing_synced.clear();
            #[cfg(not(target_family = "wasm"))]
            self.surface_targets.clear();
            self.stamp = Some(stamp);
        }
    }

    pub(super) fn load_synced_doc(
        &mut self,
        store: &mut DesktopDocStore,
        checked_stamp: &mut bool,
        doc_id: &str,
    ) -> bool {
        if store
            .get_doc(doc_id)
            .is_some_and(|entry| entry.is_hydrated())
        {
            self.missing_synced.remove(doc_id);
            return true;
        }
        self.check_stamp(store, checked_stamp);
        if self.missing_synced.contains(doc_id) {
            return false;
        }
        #[cfg(all(test, not(target_family = "wasm")))]
        if store.sqlite_backing.is_some() && store.get_doc(doc_id).is_some() {
            super::tests::record_cold_read();
        }
        if store.ensure_doc_hydrated(doc_id) == Ok(true) {
            return true;
        }
        self.missing_synced.insert(doc_id.to_owned());
        false
    }
}

#[cfg(not(target_family = "wasm"))]
const SURFACE_BATCH: usize = 24;

#[cfg(not(target_family = "wasm"))]
struct SurfaceBatch {
    stamp: ProbeStamp,
    backing: SqliteLazyBacking,
    candidates: Vec<String>,
    missing: HashSet<String>,
}

#[cfg(not(target_family = "wasm"))]
struct SurfaceProbe {
    id: String,
    targets: HashSet<String>,
    owner: Option<(HashSet<String>, Vec<u8>)>,
}

#[cfg(not(target_family = "wasm"))]
struct BatchResult {
    stamp: ProbeStamp,
    probes: Vec<SurfaceProbe>,
}

#[cfg(not(target_family = "wasm"))]
impl SurfaceBatch {
    fn read(self) -> BatchResult {
        let mut missing = self.missing;
        let mut probes = Vec::with_capacity(self.candidates.len());
        for id in self.candidates {
            #[cfg(test)]
            super::tests::record_cold_read();
            let bytes = self.backing.load_doc_update(&id).ok().flatten();
            let targets = bytes
                .as_deref()
                .and_then(|bytes| cold_surface_targets(&id, bytes))
                .unwrap_or_default();
            let matches: HashSet<_> = missing.extract_if(|id| targets.contains(id)).collect();
            let owner = bytes
                .filter(|_| !matches.is_empty())
                .map(|bytes| (matches, bytes));
            probes.push(SurfaceProbe { id, targets, owner });
            if missing.is_empty() {
                break;
            }
        }
        BatchResult {
            stamp: self.stamp,
            probes,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl Probes {
    fn next_batch(
        &self,
        store: &DesktopDocStore,
        missing: &HashSet<String>,
    ) -> Option<SurfaceBatch> {
        if self.running || missing.is_empty() {
            return None;
        }
        let backing = store.sqlite_backing.as_ref()?;
        let candidates: Vec<_> = store
            .views()
            .visible
            .iter()
            .filter(|id| {
                store.get_doc(id).is_some_and(|entry| !entry.is_hydrated())
                    && self
                        .surface_targets
                        .get(id.as_str())
                        .is_none_or(|targets| !targets.is_disjoint(missing))
            })
            .take(SURFACE_BATCH)
            .cloned()
            .collect();
        if candidates.is_empty() {
            return None;
        }
        Some(SurfaceBatch {
            stamp: self.stamp.clone()?,
            backing: backing.clone(),
            candidates,
            missing: missing.clone(),
        })
    }

    fn merge_batch(
        &mut self,
        store: &mut DesktopDocStore,
        missing: &mut HashSet<String>,
        batch: BatchResult,
    ) -> bool {
        if self.stamp.as_ref() != Some(&batch.stamp) {
            return false;
        }
        let mut hydrated = false;
        for SurfaceProbe {
            id,
            mut targets,
            owner,
        } in batch.probes
        {
            if let Some((selected, bytes)) = owner
                && !selected.is_disjoint(missing)
                && store
                    .get_doc(&id)
                    .is_some_and(|entry| !entry.is_hydrated() && !entry.meta.trashed)
            {
                if store.hydrate_doc(&id, Some(bytes)) == Ok(true) {
                    missing.retain(|id| !targets.contains(id));
                    hydrated = true;
                } else {
                    targets.clear();
                }
            }
            self.surface_targets.insert(id, targets);
        }
        if hydrated && let Some(stamp) = &mut self.stamp {
            // Hydration changes previews and backlinks. The cold candidate list is the same.
            stamp.meta_rev = store.derived.meta_rev;
        }
        hydrated
    }
}

#[cfg(not(target_family = "wasm"))]
impl DesktopDirectory {
    pub(super) fn probe_surfaces(
        &self,
        store: &mut DesktopDocStore,
        missing: &mut HashSet<String>,
        cx: &ui::Context<DesktopShellView>,
    ) -> bool {
        let mut catalog = self.catalog.borrow_mut();
        let probes = &mut catalog.probes;
        if missing.is_empty() || store.sqlite_backing.is_none() {
            probes.completed = None;
            return false;
        }
        probes.check_stamp(store, &mut false);
        let hydrated = probes
            .completed
            .take()
            .is_some_and(|batch| probes.merge_batch(store, missing, batch));
        if let Some(batch) = probes.next_batch(store, missing) {
            probes.running = true;
            let catalog = Rc::downgrade(&self.catalog);
            let workspace = self.workspace_id.clone();
            let task = cx.background_executor().spawn(async move { batch.read() });
            cx.spawn(async move |view, cx| {
                let result = task.await;
                let Some(catalog) = catalog.upgrade() else {
                    return;
                };
                let _ = view.update(cx, |shell, cx| {
                    let active = shell.state().store.active_workspace().id == workspace;
                    {
                        let mut catalog = catalog.borrow_mut();
                        catalog.probes.running = false;
                        catalog.probes.completed = active.then_some(result);
                    }
                    if active {
                        shell.sync_editors_from_observer(cx);
                    }
                });
            })
            .detach();
        }
        hydrated
    }

    #[cfg(test)]
    pub(super) fn finish_surface_probes(
        &self,
        store: &mut DesktopDocStore,
        missing: &mut HashSet<String>,
    ) -> usize {
        let mut catalog = self.catalog.borrow_mut();
        let probes = &mut catalog.probes;
        probes.check_stamp(store, &mut false);
        let mut reads = 0;
        while let Some(batch) = probes.next_batch(store, missing) {
            let result = batch.read();
            reads += result.probes.len();
            probes.merge_batch(store, missing, result);
        }
        reads
    }
}

#[cfg(not(target_family = "wasm"))]
impl SqliteDiskStamp {
    pub(super) fn read(path: &std::path::Path) -> Self {
        // Use metadata for the main file. Closing another handle can release SQLite's locks.
        let database = fs::metadata(path).ok().map(|meta| FileStamp::from(&meta));
        let mut wal_path = path.as_os_str().to_owned();
        wal_path.push("-wal");
        let wal = File::open(wal_path).ok().and_then(|mut file| {
            let stamp = FileStamp::from(&file.metadata().ok()?);
            let frames = WalFrames::read(&mut file, stamp.len);
            Some((stamp, frames))
        });
        Self { database, wal }
    }
}

#[cfg(not(target_family = "wasm"))]
impl From<&Metadata> for FileStamp {
    fn from(meta: &Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;

        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            identity_and_change: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl WalFrames {
    fn read(file: &mut File, len: u64) -> Option<Self> {
        const HEADER_LEN: u64 = 32;
        const FRAME_HEADER_LEN: u64 = 24;
        let mut header = [0; HEADER_LEN as usize];
        file.read_exact(&mut header).ok()?;
        let page_size = u32::from_be_bytes(header[8..12].try_into().ok()?);
        let salt = header[16..24].try_into().ok()?;
        let frame_len = FRAME_HEADER_LEN + u64::from(page_size);
        let frames = len.saturating_sub(HEADER_LEN) / frame_len;
        let mut read_frame = |index| -> Option<[u8; FRAME_HEADER_LEN as usize]> {
            file.seek(SeekFrom::Start(HEADER_LEN + index * frame_len))
                .ok()?;
            let mut frame = [0; FRAME_HEADER_LEN as usize];
            file.read_exact(&mut frame).ok()?;
            Some(frame)
        };
        let mut last_checksum = None;
        if frames > 0 {
            let tail = read_frame(frames - 1)?;
            if tail[8..16] == salt {
                last_checksum = tail[16..24].try_into().ok();
            } else {
                // After a checkpoint, SQLite can reuse the file and leave old frames at the end.
                // Find the last frame with the current salt in the new prefix.
                let mut start = 0;
                let mut end = frames - 1;
                while start < end {
                    let mid = start + (end - start) / 2;
                    let frame = read_frame(mid)?;
                    if frame[8..16] == salt {
                        last_checksum = frame[16..24].try_into().ok();
                        start = mid + 1;
                    } else {
                        end = mid;
                    }
                }
            }
        }
        Some(Self {
            salt,
            last_checksum,
        })
    }
}

#[cfg(not(target_family = "wasm"))]
fn cold_surface_targets(id: &str, bytes: &[u8]) -> Option<HashSet<String>> {
    let mut page = PageDocSession::new(id, 1).ok()?;
    page.apply_remote_update_v1(bytes).ok()?;
    let snapshot = page.read_page_snapshot().ok()?;
    Some(surface_targets(&snapshot).map(str::to_owned).collect())
}
