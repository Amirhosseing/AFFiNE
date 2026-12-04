//! Settings category pages rendered inside `SettingsModal`.

use affine_store::directory::DocMode;
use playground::EditorFontStyle::{Mono, Sans, Serif};
use ui::{
    App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    Window, div, px,
};
use ui_tokens::icons;

use super::{
    MODAL_ID, SettingsModal, WorkspaceSummary,
    controls::{
        FocusStops, control_row, control_section, description_text, picker, readonly_select,
        section, value_row,
    },
    new_doc_default_mode,
};
use crate::{DesktopFlexExt, DesktopPalette, state::ThemePreference};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Appearance,
    Editor,
    Shortcuts,
    Preference,
    Storage,
    About,
}

impl Page {
    pub(super) const ALL: [Self; 6] = [
        Self::Appearance,
        Self::Editor,
        Self::Shortcuts,
        Self::Preference,
        Self::Storage,
        Self::About,
    ];
    pub(super) const GENERAL: [Self; 3] = [Self::Appearance, Self::Editor, Self::Shortcuts];
    pub(super) const WORKSPACE: [Self; 2] = [Self::Preference, Self::Storage];

    pub(super) fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Appearance => ("Appearance", "desktop.settings.appearance"),
            Self::Editor => ("Editor", "desktop.settings.editor"),
            Self::Shortcuts => ("Shortcuts", "desktop.settings.shortcuts"),
            Self::Preference => ("Preference", "desktop.settings.preference"),
            Self::Storage => ("Storage", "desktop.settings.storage"),
            Self::About => ("About", "desktop.settings.about"),
        }
    }

    pub(super) fn id(self) -> &'static str {
        self.labels().1
    }

    #[cfg(test)]
    pub(super) fn title_id(self) -> String {
        format!("{}.title", self.id())
    }

    pub(super) fn icon(self) -> &'static icons::IconDef {
        match self {
            Self::Appearance => &icons::BRUSH,
            Self::Editor => &icons::PEN,
            Self::Shortcuts => &icons::KEYBOARD,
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
        stops: &mut FocusStops,
        window: &mut Window,
        app: &mut App,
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
                self.appearance(stacked, stops, window, app),
            ),
            Page::Editor => {
                let default_mode = new_doc_default_mode(self.shell.read(app).state());
                let font_style = self.shell.read(app).state().editor_font.style;
                let font_size = self.shell.read(app).state().editor_font.size();
                let full_width = self.shell.read(app).state().full_width_layout();
                (
                    "Editor settings",
                    "Preferences for creating and editing documents",
                    vec![
                        section(
                            Some("General"),
                            [
                                control_row(
                                    "New Doc Default Mode",
                                    "Choose how new documents open.",
                                    picker(
                                        &self.shell,
                                        palette,
                                        [
                                            ("desktop.settings.mode.page", "Page", PageMode),
                                            (
                                                "desktop.settings.mode.edgeless",
                                                "Edgeless",
                                                Edgeless,
                                            ),
                                        ],
                                        default_mode,
                                        |state, mode| state.default_doc_mode = mode,
                                        stops,
                                        window,
                                        app,
                                    ),
                                    stacked,
                                    palette,
                                ),
                                control_row(
                                    "Font Style",
                                    "Choose the typeface for document text.",
                                    picker(
                                        &self.shell,
                                        palette,
                                        [
                                            ("desktop.settings.font.sans", "Sans", Sans),
                                            ("desktop.settings.font.serif", "Serif", Serif),
                                            ("desktop.settings.font.mono", "Mono", Mono),
                                        ],
                                        font_style,
                                        |state, style| state.editor_font.style = style,
                                        stops,
                                        window,
                                        app,
                                    ),
                                    stacked,
                                    palette,
                                ),
                                control_row(
                                    "Font Size",
                                    "Choose the base size for document text.",
                                    super::font_size::slider(
                                        &self.shell,
                                        font_size,
                                        palette,
                                        stops,
                                        window,
                                        app,
                                    ),
                                    stacked,
                                    palette,
                                ),
                            ],
                            palette,
                        ),
                        control_section(
                            "Page",
                            "Default page width",
                            "Choose the default width for pages.",
                            picker(
                                &self.shell,
                                palette,
                                [
                                    ("desktop.settings.page_width.standard", "Standard", false),
                                    ("desktop.settings.page_width.full", "Full width", true),
                                ],
                                full_width,
                                crate::DesktopAppState::set_full_width_layout,
                                stops,
                                window,
                                app,
                            ),
                            stacked,
                            palette,
                        ),
                    ],
                )
            }
            Page::Shortcuts => (
                "Keyboard shortcuts",
                "Shortcuts for the workbench and editor",
                shortcuts(app.platform_info().is_mac(), palette),
            ),
            Page::Preference => {
                let workspace = WorkspaceSummary::of(self.shell.read(app));
                (
                    "Workspace preference",
                    "Your current workspace and its connection",
                    vec![values(
                        Some("Workspace"),
                        &[
                            ("Workspace name", &workspace.name),
                            ("Sync status", workspace.sync),
                        ],
                    )],
                )
            }
            Page::Storage => {
                let (storage, detail) = WorkspaceSummary::of(self.shell.read(app)).storage;
                let panel = setting_row(storage.clone(), detail, palette)
                    .snapshot(STORAGE_PANEL, Some(MODAL_ID))
                    .snapshot_text(format!("{storage}\n{detail}"))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(palette.bg_surface);
                (
                    "Storage",
                    "You can view current workspace's storage and files here.",
                    vec![section(None, [panel], palette)],
                )
            }
            Page::About => {
                let versions = div().flex().flex_col().gap(px(25.0)).children([
                    setting_row("AFFiNE", APP_VERSION, palette),
                    setting_row("Editor version", APP_VERSION, palette),
                    setting_row("Desktop build", env!("CARGO_PKG_VERSION"), palette),
                ]);
                (
                    "About AFFiNE",
                    "Information about AFFiNE",
                    vec![section(Some("Version"), [versions], palette)],
                )
            }
        };
        let mut content = div().w_full();
        content.style().max_size.width = Some(px(560.0).into());
        let title = div()
            .snapshot(ui::snap_id!("{}.title", page.id()), Some(MODAL_ID))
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

    fn appearance(
        &self,
        stacked: bool,
        stops: &mut FocusStops,
        window: &mut Window,
        app: &mut App,
    ) -> Vec<Div> {
        use ThemePreference::{Dark, Light, System};
        let palette = self.palette;
        let scheme = [
            ("desktop.settings.theme.light", "Light", Light),
            ("desktop.settings.theme.dark", "Dark", Dark),
            ("desktop.settings.theme.system", "System", System),
        ];
        let scheme = picker(
            &self.shell,
            palette,
            scheme,
            self.pref,
            |state, pref| state.set_theme_preference(pref),
            stops,
            window,
            app,
        );
        let rows = div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(control_row(
                "Color Scheme",
                "Choose the color scheme used by AFFiNE.",
                scheme,
                stacked,
                palette,
            ))
            .child(control_row(
                "Display language",
                "Select the language for the interface.",
                readonly_select("desktop.settings.appearance.language", "English", palette),
                stacked,
                palette,
            ));
        vec![section(Some("Theme"), [rows], palette)]
    }
}

/// The storage panel of the `Storage` page.
const STORAGE_PANEL: &str = "desktop.settings.storage.panel";

/// The web `0.27.5` build that this shell matches. The web app reports its package version as
/// both the app version and the editor version.
const APP_VERSION: &str = "0.27.5";

/// A web `SettingRow` without a control: a 14px semibold name over a 12px secondary description.
fn setting_row(
    name: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    palette: DesktopPalette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(name.into()))
        .child(
            div()
                .text_size(px(12.0))
                .line_height(px(20.0))
                .text_color(palette.text_secondary)
                .child(desc.into()),
        )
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
