//! Settings category pages rendered inside `SettingsModal`.

use affine_store::directory::DocMode;
use ui::{App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, div, px};
use ui_tokens::icons;

use super::{
    MODAL_ID, SettingsModal,
    controls::{control_section, description_text, picker, section, value_row},
    new_doc_default_mode,
};
use crate::{DesktopFlexExt, DesktopPalette, state::ThemePreference};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Appearance,
    Editor,
    Shortcuts,
    Language,
    Preference,
    Storage,
    About,
}

impl Page {
    pub(super) const GENERAL: [Self; 4] = [
        Self::Appearance,
        Self::Editor,
        Self::Shortcuts,
        Self::Language,
    ];
    pub(super) const WORKSPACE: [Self; 2] = [Self::Preference, Self::Storage];

    pub(super) fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Appearance => ("Appearance", "desktop.settings.appearance"),
            Self::Editor => ("Editor", "desktop.settings.editor"),
            Self::Shortcuts => ("Shortcuts", "desktop.settings.shortcuts"),
            Self::Language => ("Language", "desktop.settings.language"),
            Self::Preference => ("Preference", "desktop.settings.preference"),
            Self::Storage => ("Storage", "desktop.settings.storage"),
            Self::About => ("About", "desktop.settings.about"),
        }
    }

    pub(super) fn id(self) -> &'static str {
        self.labels().1
    }

    pub(super) fn title_id(self) -> String {
        format!("{}.title", self.id())
    }

    pub(super) fn icon(self) -> &'static icons::IconDef {
        match self {
            Self::Appearance => &icons::BRUSH,
            Self::Editor => &icons::PEN,
            Self::Shortcuts => &icons::KEYBOARD,
            Self::Language => &icons::TEXT,
            Self::Preference => &icons::PAGE,
            Self::Storage => &icons::ATTACHMENT,
            Self::About => &icons::INFORMATION,
        }
    }
}

impl SettingsModal {
    pub(super) fn render_page(
        &self,
        page: Page,
        stacked: bool,
        compact: bool,
        app: &App,
    ) -> impl IntoElement + use<> {
        use DocMode::{Edgeless, Page as PageMode};
        let palette = self.palette;
        let values = |title, rows: &[(&'static str, &str)]| {
            section(
                title,
                rows.iter()
                    .map(|&(label, value)| value_row(label, value.to_owned(), palette)),
                palette,
            )
        };
        let (title, description, sections) = match page {
            Page::Appearance => (
                "Appearance settings",
                "Customize your AFFiNE appearance",
                self.appearance(stacked, compact, app),
            ),
            Page::Editor => (
                "Editor settings",
                "Preferences for creating and editing documents",
                vec![control_section(
                    "General",
                    "New Doc Default Mode",
                    "Choose how new documents open.",
                    picker(
                        &self.shell,
                        palette,
                        [
                            ("desktop.settings.mode.page", "Page", PageMode),
                            ("desktop.settings.mode.edgeless", "Edgeless", Edgeless),
                        ],
                        new_doc_default_mode(self.shell.read(app).state()),
                        |state, mode| state.default_doc_mode = mode,
                    ),
                    stacked,
                    palette,
                )],
            ),
            Page::Shortcuts => (
                "Keyboard shortcuts",
                "Shortcuts for the workbench and editor",
                shortcuts(app.platform_info().is_mac(), palette),
            ),
            Page::Language => (
                "Language",
                "Desktop display language",
                vec![values(None, &[("Display language", "English")])],
            ),
            Page::Preference => (
                "Workspace preference",
                "Your current workspace and its connection",
                vec![values(
                    Some("Workspace"),
                    &[
                        ("Workspace name", &self.workspace.name),
                        ("Sync status", self.workspace.sync),
                    ],
                )],
            ),
            Page::Storage => (
                "Storage",
                "Review workspace storage and export availability",
                vec![
                    values(
                        Some("Workspace storage"),
                        &[
                            ("Workspace type", self.workspace.access),
                            ("Documents", &self.workspace.documents.to_string()),
                        ],
                    ),
                    values(
                        Some("Export"),
                        &[("Workspace export", "Unavailable in this desktop shell")],
                    ),
                ],
            ),
            Page::About => (
                "About AFFiNE",
                "AFFiNE Desktop",
                vec![values(
                    Some("Version"),
                    &[("Desktop shell", env!("CARGO_PKG_VERSION"))],
                )],
            ),
        };
        let mut content = div().w_full();
        content.style().max_size.width = Some(px(560.0).into());
        let title = div()
            .snapshot(page.title_id(), Some(MODAL_ID))
            .text_size(px(16.0))
            .line_height(px(24.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title);
        let header = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(title)
            .child(description_text(description, palette));
        content
            .text_size(px(14.0))
            .line_height(px(22.0))
            .flex()
            .flex_col()
            .gap(px(24.0))
            .child(header)
            .children(sections)
    }

    fn appearance(&self, stacked: bool, compact: bool, app: &App) -> Vec<Div> {
        use ThemePreference::{Dark, Light, System};
        let palette = self.palette;
        let scheme = [
            ("desktop.settings.theme.light", "Light", Light),
            ("desktop.settings.theme.dark", "Dark", Dark),
            ("desktop.settings.theme.system", "System", System),
        ];
        let scheme = picker(&self.shell, palette, scheme, self.pref, |state, pref| {
            state.set_theme_preference(pref)
        });
        let mut sections = vec![control_section(
            "Theme",
            "Color Scheme",
            "Choose the color scheme used by AFFiNE.",
            scheme,
            stacked,
            palette,
        )];
        if !compact {
            let show_sidebar = self.shell.read(app).state().sidebar.open;
            let visibility = [
                ("desktop.settings.sidebar.show", "Show", true),
                ("desktop.settings.sidebar.hide", "Hide", false),
            ];
            let visibility = picker(
                &self.shell,
                palette,
                visibility,
                show_sidebar,
                |state, visible| {
                    state.sidebar.open = visible;
                },
            );
            sections.push(control_section(
                "Sidebar",
                "Show Sidebar",
                "Keep the workspace navigation visible.",
                visibility,
                stacked,
                palette,
            ));
        }
        sections
    }
}

fn shortcuts(mac: bool, palette: DesktopPalette) -> Vec<Div> {
    let (command, shift, alt) = if mac {
        ("⌘", "⇧", "⌥")
    } else {
        ("Ctrl+", "Shift+", "Alt+")
    };
    let shortcut = |label, chord: String| {
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.0))
            .child(div().min_w_0().child(label))
            .child(
                div()
                    .flex_shrink(0.0)
                    .rounded(px(4.0))
                    .px(px(6.0))
                    .bg(palette.bg_pill)
                    .text_size(px(12.0))
                    .child(chord),
            )
    };
    vec![
        section(
            Some("General"),
            [shortcut("Quick Search", format!("{command}K"))],
            palette,
        ),
        section(
            Some("Editor"),
            [
                shortcut("Undo", format!("{command}Z")),
                shortcut("Redo", format!("{command}{shift}Z")),
                shortcut("Bold", format!("{command}B")),
                shortcut("Italic", format!("{command}I")),
                shortcut("Underline", format!("{command}U")),
                shortcut("Heading 1–6", format!("{command}{alt}1–6")),
                shortcut("Bulleted list", format!("{command}{alt}8")),
                shortcut("Numbered list", format!("{command}{alt}9")),
                shortcut("Code block", format!("{command}{alt}C")),
            ],
            palette,
        ),
    ]
}
