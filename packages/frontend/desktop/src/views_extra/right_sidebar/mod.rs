mod outline;
mod properties;
#[cfg(test)]
mod tests;

pub use properties::render_doc_info_dialog;

use ui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div, px, svg,
};
use ui_tokens::{FONT_SANS, icons::BULLETED_LIST};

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
            16.0,
            Some("desktop.inspector"),
            palette,
        ))
        .into_any_element(),
        _ => {
            let mut body = div().flex().flex_col().gap(px(10.0)).w_full();
            match (tab, doc_id) {
                (DocInspectorTab::Outline, Some(id)) => {
                    body = body.child(ui::ViewElement::new(outline::OutlinePanel {
                        shell: cx.entity(),
                        doc: id.to_owned(),
                        workspace: store.active_workspace().id.clone(),
                        palette,
                    }));
                }
                (DocInspectorTab::Journal, _) => {
                    body = body.child(super::journals::journal_month_picker(palette, cx));
                }
                _ => {}
            }
            vertical_scroll(key, body.p(px(16.0))).into_any_element()
        }
    };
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
                .child(inspector_tab_btn(
                    "desktop.inspector.tab.outline",
                    "Outline",
                    BULLETED_LIST.svg.as_bytes(),
                    tab,
                    DocInspectorTab::Outline,
                    palette,
                    cx,
                ))
                .child(inspector_tab_btn(
                    "desktop.inspector.tab.info",
                    "Properties",
                    INFO_ICON_SVG,
                    tab,
                    DocInspectorTab::Info,
                    palette,
                    cx,
                ))
                .child(inspector_tab_btn(
                    "desktop.inspector.tab.journal",
                    "Journal",
                    JOURNAL_ICON_SVG,
                    tab,
                    DocInspectorTab::Journal,
                    palette,
                    cx,
                ))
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
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> Stateful<Div> {
    div()
        .id(id)
        .snapshot(id, Some("desktop.inspector"))
        .tab_stop(true)
        .flex()
        .items_center()
        .gap(px(6.0))
        .h(px(32.0))
        .px(px(7.0))
        .rounded(px(6.0))
        .text_size(px(13.0))
        .bg(if current == target {
            palette.bg_pill
        } else {
            ui::transparent_black()
        })
        .text_color(if current == target {
            palette.text_primary
        } else {
            palette.text_secondary
        })
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_hover))
        .child(
            svg()
                .data(icon)
                .size(px(16.0))
                .text_color(palette.text_secondary),
        )
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.inspector_tab = Some(target);
            cx.notify();
        }))
}

pub(super) fn section_title(label: &'static str, palette: DesktopPalette) -> Div {
    div()
        .text_size(px(14.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette.text_primary)
        .child(label)
}
