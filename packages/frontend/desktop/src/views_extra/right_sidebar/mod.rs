mod frame_panel;
mod frame_title_input;
mod outline;
mod properties;
mod reorder;
#[cfg(test)]
mod tests;

use frame_title_input::FrameTitleInput;
pub(crate) use properties::render_doc_info_body;
use reorder::{ReorderList, frame_order_updates, write_frame_order};

use ui::{
    AppContext as _, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, Stateful, StatefulInteractiveElement, Styled, Window, div, px, svg,
};
use ui_tokens::{
    FONT_SANS, ThemeMode,
    icons::{BULLETED_LIST, FRAME},
};

#[cfg(test)]
pub(super) use super::FALLBACK_TAG_RGB;
pub(super) use super::{
    button, created_at, display_time, max_width, resolve_tag_color, tag_chip, update_tag,
    vertical_scroll,
};
use crate::{
    CLOSE_ICON_SVG, DesktopFlexExt, DesktopPalette, INFO_ICON_SVG, JOURNAL_ICON_SVG,
    doc_store::DesktopDocStore,
    workbench::{DesktopShellView, DocInspectorTab},
};

pub const WORKBENCH_SIDEBAR_WIDTH: f32 = 320.0;

#[derive(Clone, Copy)]
struct SwitcherStyle {
    mode: ThemeMode,
    track_bg: Hsla,
    active_bg: Hsla,
    hover_bg: Hsla,
    active_icon: Hsla,
    inactive_icon: Hsla,
}

impl SwitcherStyle {
    fn from_palette(palette: DesktopPalette) -> Self {
        let mode = if palette.bg_canvas.l < 0.5 {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        let tokens = crate::theme_tokens_for(mode);
        Self {
            mode,
            track_bg: crate::theme_color(
                tokens,
                "--affine-v2-switch-switchBackground-background",
                tokens.background_secondary,
            ),
            active_bg: crate::theme_color(
                tokens,
                "--affine-v2-switch-buttonBackground-active",
                tokens.background_primary,
            ),
            hover_bg: crate::theme_color(
                tokens,
                "--affine-v2-switch-buttonBackground-hover",
                tokens.hover,
            ),
            active_icon: crate::theme_color(
                tokens,
                "--affine-v2-switch-iconColor-active",
                tokens.text_secondary,
            ),
            inactive_icon: crate::theme_color(
                tokens,
                "--affine-v2-switch-iconColor-default",
                tokens.text_secondary,
            ),
        }
    }
}

pub(crate) fn render_doc_inspector(
    tab: DocInspectorTab,
    doc_id: Option<&str>,
    store: &DesktopDocStore,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    let key = format!(
        "desktop.inspector.scroll.{}.{doc_id:?}.{tab:?}",
        store.active_workspace().id
    );
    let content = match (tab, doc_id) {
        (DocInspectorTab::Info, Some(id)) => ui::ViewElement::new(properties::Properties::new(
            cx.entity(),
            id.to_owned(),
            store.active_workspace().id.clone(),
            key.into(),
            properties::PropertiesLocation::Inspector,
            palette,
        ))
        .into_any_element(),
        (DocInspectorTab::Outline, Some(id)) => ui::ViewElement::new(outline::OutlinePanel {
            shell: cx.entity(),
            doc: id.to_owned(),
            workspace: store.active_workspace().id.clone(),
            scroll_key: key.into(),
            palette,
        })
        .into_any_element(),
        (DocInspectorTab::Frame, Some(id)) => ui::ViewElement::new(frame_panel::FramePanel {
            shell: cx.entity(),
            doc: id.to_owned(),
            workspace: store.active_workspace().id.clone(),
            scroll_key: key.into(),
            palette,
        })
        .into_any_element(),
        _ => {
            let mut body = div().flex().flex_col().gap(px(10.0)).w_full();
            if let (DocInspectorTab::Journal, _) = (tab, doc_id) {
                body = body.child(super::journals::journal_month_picker(palette, cx));
            }
            vertical_scroll(key, body.p(px(16.0))).into_any_element()
        }
    };
    let switcher = SwitcherStyle::from_palette(palette);
    max_width(div().id("desktop.inspector"), ui::relative(1.0))
        .snapshot("desktop.inspector", Some("desktop.shell.root"))
        .w(px(WORKBENCH_SIDEBAR_WIDTH))
        .h_full()
        .flex_shrink(0.0)
        .bg(palette.bg_canvas)
        .border_l_1()
        .border_color(palette.border)
        .font_family(FONT_SANS)
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(12.0))
                .h(px(52.0))
                .flex_shrink(0.0)
                .border_b_1()
                .border_color(palette.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .p(px(4.0))
                        .rounded(px(8.0))
                        .bg(switcher.track_bg)
                        .child(inspector_tab_btn(
                            "desktop.inspector.tab.info",
                            "Properties",
                            INFO_ICON_SVG,
                            tab,
                            DocInspectorTab::Info,
                            switcher,
                            cx,
                        ))
                        .child(inspector_tab_btn(
                            "desktop.inspector.tab.journal",
                            "Journal",
                            JOURNAL_ICON_SVG,
                            tab,
                            DocInspectorTab::Journal,
                            switcher,
                            cx,
                        ))
                        .child(inspector_tab_btn(
                            "desktop.inspector.tab.outline",
                            "Outline",
                            BULLETED_LIST.svg.as_bytes(),
                            tab,
                            DocInspectorTab::Outline,
                            switcher,
                            cx,
                        ))
                        .child(inspector_tab_btn(
                            "desktop.inspector.tab.frame",
                            "Frame",
                            FRAME.svg.as_bytes(),
                            tab,
                            DocInspectorTab::Frame,
                            switcher,
                            cx,
                        )),
                )
                .child(div().flex_1())
                .child(
                    button("desktop.inspector.close", "", palette, true)
                        .child(
                            svg()
                                .data(CLOSE_ICON_SVG)
                                .size(px(16.0))
                                .text_color(palette.text_secondary),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.inspector_tab = None;
                            cx.notify();
                        })),
                ),
        )
        .child(content)
}

fn inspector_tab_btn(
    id: &'static str,
    label: &'static str,
    icon: &'static [u8],
    current: DocInspectorTab,
    target: DocInspectorTab,
    style: SwitcherStyle,
    cx: &mut Context<DesktopShellView>,
) -> Stateful<Div> {
    let active = current == target;
    let mut btn = div()
        .id(id)
        .snapshot(id, Some("desktop.inspector"))
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.0))
        .rounded(px(6.0))
        .cursor_pointer();
    if active {
        btn = btn
            .bg(style.active_bg)
            .shadow(crate::theme_shadow(style.mode, "--affine-button-shadow"));
    } else {
        let hover_bg = style.hover_bg;
        btn = btn
            .bg(ui::transparent_black())
            .hover(move |s| s.bg(hover_bg));
    }
    btn.interactivity()
        .tooltip(move |_, app| app.new(|_| TabTooltip(label, style.mode)).into());
    btn.child(svg().data(icon).size(px(20.0)).text_color(if active {
        style.active_icon
    } else {
        style.inactive_icon
    }))
    .on_click(cx.listener(move |this, _, _, cx| {
        this.state.inspector_tab = Some(target);
        cx.notify();
    }))
}

struct TabTooltip(&'static str, ThemeMode);

impl ui::Render for TabTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = crate::palette_for(self.1);
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .bg(palette.bg_elevated)
            .text_color(palette.text_primary)
            .text_size(px(12.0))
            .child(self.0)
    }
}

pub(super) fn section_title(label: &'static str, palette: DesktopPalette) -> Div {
    div()
        .text_size(px(14.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette.text_primary)
        .child(label)
}
