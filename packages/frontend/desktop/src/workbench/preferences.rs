//! Desktop appearance and creation preferences.

use affine_store::directory::DocMode;

use super::DesktopShellView;
use crate::{
    doc_store::PageWidth,
    state::{EditorFontPreferences, ThemePreference},
};

impl DesktopShellView {
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn use_web_chrome(&mut self, host: Option<crate::wasm_entry::WebDesktopHost>) {
        self.state.web_chrome = true;
        self.was_split = self.state.split.is_split();
        self.web_host = host;
    }

    pub(crate) fn save_preferences(&self, before: (DocMode, ThemePreference)) {
        #[cfg(not(target_arch = "wasm32"))]
        let _ = before;
        #[cfg(target_arch = "wasm32")]
        self.save_host_preferences(before);
    }

    pub(crate) fn save_editor_font_preference(&self, before: EditorFontPreferences) {
        crate::wasm_entry::save_editor_font(before, self.state.editor_font);
    }

    pub(crate) fn save_full_width_preference(&self, before: bool) {
        let full_width = self.state.full_width_layout();
        if full_width != before {
            crate::wasm_entry::save_full_width_layout(full_width);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn save_host_preferences(&self, before: (DocMode, ThemePreference)) {
        if let Some(host) = &self.web_host {
            let mode = self.state.default_doc_mode;
            let theme = self.state.theme_preference;
            let mode = (mode != before.0).then(|| {
                match mode {
                    DocMode::Page => "page",
                    DocMode::Edgeless => "edgeless",
                }
                .to_owned()
            });
            let theme = (theme != before.1).then(|| {
                match theme {
                    ThemePreference::System => "system",
                    ThemePreference::Light => "light",
                    ThemePreference::Dark => "dark",
                }
                .to_owned()
            });
            if mode.is_some() || theme.is_some() {
                host.save_preferences(mode, theme);
            }
        }
    }

    pub(crate) fn apply_doc_page_width(
        &mut self,
        doc_id: &str,
        width: PageWidth,
        cx: &mut ui::Context<Self>,
    ) {
        self.sync_editors(cx);
        if self.state.store.set_doc_page_width(doc_id, width) {
            self.flush_persistence();
            cx.notify();
        }
    }

    pub(crate) fn flush_persistence(&mut self) {
        self.save_local_workspaces();
        #[cfg(not(target_family = "wasm"))]
        let _ = self.save_connected_workspace();
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn set_system_theme(
        &mut self,
        theme: ui_tokens::ThemeMode,
        cx: &mut ui::Context<Self>,
    ) {
        let previous = self.state.theme;
        self.state.set_system_theme(theme);
        if self.state.theme != previous {
            cx.notify();
        }
    }
}
