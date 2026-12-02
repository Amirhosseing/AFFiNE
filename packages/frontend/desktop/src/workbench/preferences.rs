//! Desktop appearance and creation preferences.

use affine_store::directory::DocMode;

use super::DesktopShellView;
use crate::state::ThemePreference;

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
