use affine_store::directory::DocMode;
use ui::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, svg,
};
use ui_tokens::icons::MORE_HORIZONTAL;

use super::{Controls, DocAction, Menu};
use crate::{
    DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, EDGELESS_ICON_SVG,
    doc_store::DesktopDocMeta,
    views_extra::{
        display_time,
        scroll::{DocRowKey, doc_identity},
        selection_icon, tag_chip,
    },
};

pub(super) fn doc_row(
    keys: &[DocRowKey],
    grid: bool,
    writable: bool,
    palette: DesktopPalette,
    controls: &Controls,
    app: &App,
) -> AnyElement {
    let store = &controls.shell.read(app).state.store;
    let state = controls.state.read(app);
    let mut cards = keys.iter().filter_map(|key| {
        let doc = &store.get_doc(&key.id)?.meta;
        Some(doc_item(
            doc,
            &store.tag_colors,
            grid,
            (
                state.selecting && writable,
                state.selected.contains(&doc.id),
            ),
            palette,
            controls,
        ))
    });
    let Some(first) = cards.next() else {
        return div().into_any_element();
    };
    if grid {
        div()
            .flex()
            .w_full()
            .gap(px(12.0))
            .pb(px(12.0))
            .child(first)
            .child(
                cards
                    .next()
                    .unwrap_or_else(|| div().flex_1().into_any_element()),
            )
            .into_any_element()
    } else {
        first
    }
}

pub(super) fn empty(label: &'static str, palette: DesktopPalette) -> Div {
    div()
        .flex()
        .justify_center()
        .py(px(64.0))
        .text_color(palette.text_muted)
        .child(label)
}

fn doc_item(
    doc: &DesktopDocMeta,
    colors: &std::collections::BTreeMap<String, u32>,
    grid: bool,
    (selecting, selected): (bool, bool),
    palette: DesktopPalette,
    controls: &Controls,
) -> AnyElement {
    let id = doc.id.clone();
    let menu_id = id.clone();
    let check_id = id.clone();
    let aux_id = id.clone();
    let identity = doc_identity(&id);
    let group: SharedString = format!("desktop.explorer.hover.{identity}").into();
    let icon = if doc.default_mode == DocMode::Edgeless {
        EDGELESS_ICON_SVG
    } else {
        DOC_ICON_SVG
    };
    let base = div()
        .id(("DesktopExplorerRow", identity))
        .snapshot(
            ui::snap_id!("desktop.list.doc.{id}"),
            Some("desktop.workbench"),
        )
        .group(group.clone())
        .min_w_0()
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_hover))
        .bg(if selected {
            palette.bg_active
        } else {
            ui::transparent_black()
        });
    let mut base = if selecting {
        base.on_click(controls.change(move |state, _| {
            if !state.selected.remove(&check_id) {
                state.selected.insert(check_id.clone());
            }
        }))
    } else {
        base.on_click(controls.doc_action(vec![id.clone()], DocAction::Open))
    };
    base.interactivity()
        .on_aux_click(controls.open_popup(move || Menu::Row(aux_id.clone())));
    let more = div()
        .id(("DesktopExplorerMenu", identity))
        .size(px(28.0))
        .flex_shrink(0.0)
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_pill))
        .group_hover(group, |mut style| {
            style.visibility = Some(ui::Visibility::Visible);
            style
        })
        .on_click(controls.open_popup(move || Menu::Row(menu_id.clone())))
        .child(
            svg()
                .data(MORE_HORIZONTAL.svg.as_bytes())
                .size(px(18.0))
                .text_color(palette.text_secondary),
        );
    let mut more = more;
    more.style().visibility = Some(ui::Visibility::Hidden);
    let title = if doc.title.is_empty() {
        "Untitled".to_string()
    } else {
        doc.title.clone()
    };
    let title_row = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_w_0()
        .when(selecting, |row| {
            row.child(selection_icon(selected, palette))
        })
        .child(
            svg()
                .data(icon)
                .size(px(18.0))
                .flex_shrink(0.0)
                .text_color(palette.text_secondary),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        );
    let tags = div().flex().flex_wrap().gap(px(4.0)).min_w_0().children(
        doc.tags
            .iter()
            .map(|tag| tag_chip(tag, colors.get(tag).copied(), palette)),
    );
    let timestamp = div()
        .flex_shrink(0.0)
        .text_size(px(12.0))
        .text_color(palette.text_muted)
        .child(display_time(Some(doc.updated_at_ms)));
    if grid {
        base.flex()
            .flex_1()
            .flex_col()
            .min_h(px(148.0))
            .p(px(12.0))
            .gap(px(8.0))
            .border_1()
            .border_color(palette.border)
            .child(title_row.child(more))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(palette.text_muted)
                    .child(doc.summary.clone()),
            )
            .child(tags)
            .child(timestamp)
    } else {
        base.flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .min_h(px(38.0))
            .px(px(8.0))
            .py(px(4.0))
            .child(title_row.flex_1().min_w(px(96.0)))
            .child(tags)
            .child(timestamp)
            .child(more)
    }
    .into_any_element()
}
