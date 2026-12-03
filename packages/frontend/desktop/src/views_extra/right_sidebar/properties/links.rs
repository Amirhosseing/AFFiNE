use std::{cell::Cell, rc::Rc};

use ui::{
    Div, ElementId, Entity, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, canvas, div, px, svg,
};
use ui_kit::{VirtualList, VirtualWindow};

use super::{Properties, PropertiesLocation, PropertiesScrollState, section_title};
use crate::{DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, doc_store::DesktopDocMeta};

const LINK_ROW_HEIGHT: f32 = 28.0;
const LINK_ROW_GAP: f32 = 2.0;
const LINK_ROW_STRIDE: f32 = LINK_ROW_HEIGHT + LINK_ROW_GAP;
const BACKLINKS_OVERSCAN: f32 = 60.0;

pub(super) fn backlinks_height(count: usize) -> f32 {
    if count == 0 {
        0.0
    } else {
        count as f32 * LINK_ROW_STRIDE - LINK_ROW_GAP
    }
}

fn backlinks_window(
    count: usize,
    scroll_y: f32,
    viewport_height: f32,
    backlinks_top: f32,
) -> VirtualWindow {
    let vis_top = (scroll_y - backlinks_top).max(0.0);
    let vis_bottom = (scroll_y + viewport_height - backlinks_top).max(0.0);
    let vis_height = (vis_bottom - vis_top).max(0.0);
    VirtualList::fixed(count, LINK_ROW_STRIDE).window(vis_height, vis_top, BACKLINKS_OVERSCAN)
}

impl Properties {
    fn link_row(
        &self,
        title: &'static str,
        doc: &DesktopDocMeta,
        palette: DesktopPalette,
    ) -> ui::Stateful<Div> {
        let shell = self.shell.clone();
        let workspace = self.workspace.clone();
        let id = doc.id.clone();
        let label: SharedString = doc.title.clone().into();
        let in_dialog = matches!(self.location, PropertiesLocation::PageInformation(_));
        let row = div()
            .id(ElementId::NamedInteger(
                SharedString::new_static("inspector-link"),
                ui::hash(&(title, id.as_str())),
            ))
            .flex()
            .items_center()
            .gap(px(6.0))
            .min_h(px(LINK_ROW_HEIGHT))
            .px(px(6.0))
            .rounded(px(6.0))
            .text_size(px(13.0))
            .text_color(palette.text_primary)
            .cursor_pointer()
            .hover(move |style| style.bg(palette.hover_overlay))
            .child(
                svg()
                    .data(DOC_ICON_SVG)
                    .size(px(16.0))
                    .flex_shrink(0.0)
                    .text_color(palette.text_muted),
            )
            .child(div().min_w_0().truncate().child(label.clone()))
            .on_click(move |event, window, app| {
                let modifiers = event.modifiers();
                shell.update(app, |shell, cx| {
                    if shell.state.store.active_workspace().id != workspace {
                        return;
                    }
                    if in_dialog {
                        shell.close_header_overlay(window, cx);
                    }
                    if modifiers.shift {
                        shell.state.open_peek_view_with_mode(&id, None);
                    } else if modifiers.platform || modifiers.control {
                        shell.state.open_header_doc_in_new_tab(&id);
                    } else {
                        shell.state.open_doc_in_active_pane(&id);
                    }
                    cx.notify();
                });
            });
        let prefix = match (&self.location, title) {
            (PropertiesLocation::Inspector, "Backlinks") => "desktop.inspector.backlink.",
            (PropertiesLocation::Inspector, _) => "desktop.inspector.outgoing.",
            (PropertiesLocation::PageInformation(_), "Backlinks") => {
                "desktop.header.info.backlink."
            }
            (PropertiesLocation::PageInformation(_), _) => "desktop.header.info.outgoing.",
        };
        let id = &doc.id;
        row.snapshot(
            ui::snap_id!("{prefix}{id}"),
            Some(self.location.parent_snapshot()),
        )
        .snapshot_text(label)
    }

    pub(super) fn links<'a>(
        &self,
        title: &'static str,
        docs: impl Iterator<Item = &'a DesktopDocMeta>,
        palette: DesktopPalette,
    ) -> Div {
        let mut section = links_section_shell(title, palette);
        let mut empty = true;
        for doc in docs.filter(|doc| !doc.trashed) {
            empty = false;
            section = section.child(self.link_row(title, doc, palette));
        }
        if empty {
            section = section.child(empty_links_label(palette));
        }
        section
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn backlinks_section(
        &self,
        backlinks: &[&DesktopDocMeta],
        offset: f32,
        viewport_height: f32,
        backlinks_top: f32,
        scroll: &Entity<PropertiesScrollState>,
        viewport_cell: &Rc<Cell<Option<f32>>>,
        backlinks_top_cell: &Rc<Cell<Option<f32>>>,
        palette: DesktopPalette,
    ) -> Div {
        let section = links_section_shell("Backlinks", palette);
        let count = backlinks.len();
        if count == 0 {
            backlinks_top_cell.set(None);
            return section.child(empty_links_label(palette));
        }
        let slice = backlinks_window(count, offset, viewport_height, backlinks_top);
        let rendered_range = slice.visible_range.clone();
        let mut items = div().relative().flex().flex_col().w_full();
        if slice.leading_spacer > 0.0 {
            items = items.child(div().h(px(slice.leading_spacer)).flex_shrink(0.0));
        }
        for (idx_in_slice, doc) in backlinks[slice.visible_range.clone()].iter().enumerate() {
            let index = slice.visible_range.start + idx_in_slice;
            let mut row = self.link_row("Backlinks", doc, palette);
            if index + 1 < count {
                row = row.mb(px(LINK_ROW_GAP));
            }
            items = items.child(row);
        }
        let trailing_spacer = if slice.visible_range.end < count {
            ((count - slice.visible_range.end) as f32 * LINK_ROW_STRIDE - LINK_ROW_GAP).max(0.0)
        } else {
            0.0
        };
        if trailing_spacer > 0.0 {
            items = items.child(div().h(px(trailing_spacer)).flex_shrink(0.0));
        }

        let scroll_for_top = scroll.clone();
        let viewport_cell = Rc::clone(viewport_cell);
        let backlinks_top_cell = Rc::clone(backlinks_top_cell);
        let measure_top = canvas(
            move |bounds, window, app| {
                let mask = window.content_mask().bounds;
                let actual_top = f32::from(bounds.origin.y) - f32::from(mask.origin.y) + offset;
                let actual_viewport = f32::from(mask.size.height);
                backlinks_top_cell.set(Some(actual_top));
                viewport_cell.set(Some(actual_viewport));
                let new_range =
                    backlinks_window(count, offset, actual_viewport, actual_top).visible_range;
                if new_range != rendered_range {
                    window.defer(app, move |_, app| {
                        scroll_for_top.update(app, |_, cx| cx.notify());
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();
        section.child(items.child(measure_top))
    }
}

fn links_section_shell(title: &'static str, palette: DesktopPalette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .pt(px(12.0))
        .border_t_1()
        .border_color(palette.border)
        .child(section_title(title, palette))
}

fn empty_links_label(palette: DesktopPalette) -> Div {
    div()
        .text_size(px(12.0))
        .text_color(palette.text_muted)
        .child("None")
}
