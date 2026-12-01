//! Connected workspace lifecycle of the desktop workbench.

use super::DesktopShellView;
use affine_client::{ClientError, ClientResult, SqliteSyncHost, WorkspaceSession};
use affine_store::sync::SpaceSyncEvent;
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Mutex},
};
use ui::Context;

type PendingUpdates = Arc<Mutex<VecDeque<(String, Vec<u8>)>>>;

pub(crate) struct EditorUpdates {
    workspace_id: String,
    started: HashSet<String>,
    pending: PendingUpdates,
}

impl EditorUpdates {
    pub(crate) fn record(
        &mut self,
        workspace_id: &str,
        doc_id: &str,
        page: &blocksuite_playground_doc::session::PageDocSession,
        delta: Vec<u8>,
    ) {
        if self.workspace_id != workspace_id {
            return;
        }
        // A newly bound SQLite store may not have the mounted editor's base.
        let bytes = if self.started.contains(doc_id) {
            delta
        } else if let Ok(base) = page.encode_update_v1() {
            self.started.insert(doc_id.to_owned());
            base
        } else {
            delta
        };
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back((doc_id.to_owned(), bytes));
    }
}

fn merge_editor_updates(
    pending: &PendingUpdates,
    session: &mut WorkspaceSession,
    time: i64,
) -> ClientResult<()> {
    let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
    while let Some((doc_id, bytes)) = pending.front() {
        session.merge_local_doc_update(doc_id, bytes, time)?;
        pending.pop_front();
    }
    Ok(())
}

pub(super) struct ConnectedWorkspace {
    pub(super) workspace_id: String,
    save: Box<dyn Fn() -> ClientResult<()>>,
    _timer: ui::Task<()>,
}

impl DesktopShellView {
    pub fn connect_workspace(
        &mut self,
        session: Arc<Mutex<WorkspaceSession>>,
        host: SqliteSyncHost,
        now_ms: i64,
        mut completed: impl FnMut(ClientResult<Vec<SpaceSyncEvent>>) + 'static,
        cx: &mut Context<Self>,
    ) -> ClientResult<()> {
        let workspace_id = self.state.store.active_workspace().id.clone();
        {
            let session = session.lock().unwrap_or_else(|e| e.into_inner());
            if session.space_id() != workspace_id || self.state.store.sqlite_backing.is_some() {
                return Err(ClientError::Store(
                    "select the writable workspace before connecting".into(),
                ));
            }
        }
        self.save_connected_workspace()?;
        let origin = {
            let mut session = session.lock().unwrap_or_else(|e| e.into_inner());
            host.connect(&mut session, now_ms)?;
            playground::BlockLink::server_origin(session.auth().base_url())
        };
        if let Some(origin) = origin {
            self.editor_host
                .workspace_origins
                .insert(workspace_id.clone(), origin);
            cx.notify();
        }
        let clock = cx.background_executor().clone();
        let start = clock.now();
        let pending = PendingUpdates::default();
        let save = {
            let pending = pending.clone();
            let host = host.clone();
            let session = session.clone();
            let clock = clock.clone();
            Box::new(move || {
                let time =
                    now_ms.saturating_add(
                        clock.now().saturating_duration_since(start).as_millis() as i64
                    );
                let mut session = session.lock().unwrap_or_else(|e| e.into_inner());
                merge_editor_updates(&pending, &mut session, time)?;
                host.save_local(&mut session, time)
            })
        };
        self.editor_host.connected_updates = Some(EditorUpdates {
            workspace_id: workspace_id.clone(),
            started: HashSet::new(),
            pending: pending.clone(),
        });
        self.connection = Some(ConnectedWorkspace {
            workspace_id,
            save,
            _timer: cx.spawn(async move |view, _cx| {
                loop {
                    clock.timer(SqliteSyncHost::INTERVAL).await;
                    if view.upgrade().is_none() {
                        break;
                    }
                    let time = now_ms.saturating_add(
                        clock.now().saturating_duration_since(start).as_millis() as i64,
                    );
                    let pending = pending.clone();
                    let result = host
                        .run_tick(
                            session.clone(),
                            move |session, runtime, store, transport, url| {
                                merge_editor_updates(&pending, session, time)?;
                                runtime.block_on(store.on_sync_tick(session, transport, url, time))
                            },
                        )
                        .await;
                    completed(result);
                }
            }),
        });
        Ok(())
    }

    fn save_connected_workspace(&self) -> ClientResult<()> {
        if let Some(connection) = &self.connection {
            (connection.save)()?;
        }
        Ok(())
    }

    pub fn disconnect_workspace(&mut self) -> ClientResult<()> {
        self.save_connected_workspace()?;
        self.editor_host.connected_updates = None;
        self.connection = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use affine_client::{EditorDocMode, HostKind, MemoryHostBridge, SqliteWorkspaceStore};
    use ui::{Application, HeadlessPlatform, prelude::*};
    use ui_tokens::ThemeMode;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn replacement_and_disconnect_save_each_session_to_its_own_database() {
        let dir = std::env::temp_dir().join(format!("desktop-switch-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app =
            Application::with_platform(HeadlessPlatform::new(900, 600, 1.0)).run_embedded(|_| {});
        let state = crate::DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-01");
        let shell = app.update(|cx| cx.new(|cx| DesktopShellView::new(state, cx)));
        let mut saved = Vec::new();
        for (index, space) in ["ws-affine-desktop", "ws-local-scratch"]
            .into_iter()
            .enumerate()
        {
            let store = Arc::new(
                SqliteWorkspaceStore::open(&dir, "workspace", "local", space)
                    .await
                    .unwrap(),
            );
            let session = Arc::new(Mutex::new(
                store
                    .load_workspace_session(
                        "desktop",
                        41,
                        HostKind::Native,
                        "local",
                        "https://app.affine.pro",
                        1_000,
                    )
                    .await
                    .unwrap(),
            ));
            let host = SqliteSyncHost::new(
                store.clone(),
                Arc::new(Mutex::new(MemoryHostBridge::new(
                    HostKind::Native,
                    "desktop",
                ))),
                "wss://app.affine.pro/socket.io/?EIO=4&transport=websocket".into(),
                tokio::runtime::Handle::current(),
            );
            app.update(|cx| {
                shell.update(cx, |view, cx| {
                    view.state.store.switch_workspace(index);
                    view.connect_workspace(
                        session.clone(),
                        host,
                        1_000,
                        |_| panic!("unexpected tick"),
                        cx,
                    )
                    .unwrap();
                })
            });
            let title = format!("Saved in {space}");
            let id = {
                let mut session = session.lock().unwrap();
                let (summary, pending) = session
                    .create_document("", EditorDocMode::Page, None, 1_010)
                    .unwrap();
                session.enqueue_pending_persist_updates(pending);
                let id = summary.id.as_str().to_owned();
                assert!(session.rename_document(&id, &title, 1_020).unwrap());
                id
            };
            saved.push((space, store, id, title));
        }
        app.update(|cx| shell.update(cx, |view, _| view.disconnect_workspace().unwrap()));
        for (space, store, id, title) in saved {
            store.close().await;
            let reopened = SqliteWorkspaceStore::open(&dir, "workspace", "local", space)
                .await
                .unwrap();
            let page = reopened
                .load_doc_session(&id, 42)
                .await
                .unwrap()
                .unwrap()
                .read_page_snapshot()
                .unwrap();
            assert!(
                matches!(page.root.unwrap().content, blocksuite_playground_doc::read::BlockContent::Page { title: stored } if stored.plain == title)
            );
            reopened.close().await;
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
