use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseDownEvent, MouseMoveEvent, ScrollEvent,
    SharedString, div, prelude::*, px,
};

use crate::theme::{Palette, TYPOGRAPHY};

use super::*;

/// Maximum height of the scrollable `@` linked-document list before internal scrolling kicks in.
const LINKED_DOC_LIST_MAX_HEIGHT: f32 = 286.0;

impl Overlays {
    pub(super) fn render_linked_doc<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        now_ms: f64,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        let menu = self.linked_doc.as_mut()?;
        menu.rect = None;
        let progress = menu.presence.progress(now_ms);
        if menu.presence.closing && progress <= 0.0 {
            return None;
        }
        let interactive = !menu.presence.closing;
        let progress = if interactive {
            progress.max(0.01)
        } else {
            progress
        };
        let anchor_world = caret_world_rect(scene.layout, &menu.block_id, menu.utf16_offset)?;
        if !scene.anchor_visible(&anchor_world) {
            return None;
        }
        let anchor = scene.world_to_screen(&anchor_world);
        let viewport = scene.popover_viewport();

        let item_count = menu.results.items.len();
        let row_count = item_count + 1;
        menu.selected = menu.selected.min(row_count.saturating_sub(1));
        let selected = menu.selected;

        let width = SLASH_MENU_WIDTH
            .min(viewport.w - 2.0 * POPOVER_EDGE_MARGIN)
            .max(0.0)
            .floor();
        let list_width = (width - 2.0 * SLASH_MENU_PADDING).max(0.0);
        let header_h = SLASH_HEADER_HEIGHT;
        let content_height = row_count as f32 * SLASH_ITEM_HEIGHT;
        let chrome = 2.0 * SLASH_MENU_PADDING + header_h;
        let desired = chrome + content_height.min(LINKED_DOC_LIST_MAX_HEIGHT);
        let room = |edge: f32| (edge - POPOVER_GAP - POPOVER_EDGE_MARGIN).floor();
        let room_below = room(viewport.bottom() - anchor.bottom());
        let room_above = room(anchor.y - viewport.y);
        let height = if desired <= room_below || desired <= room_above {
            desired
        } else {
            desired
                .min(room_below.max(room_above))
                .max(chrome + SLASH_ITEM_HEIGHT)
        };
        let placed = place_popover(
            anchor,
            (width, height),
            viewport,
            Placement::BelowStart,
            POPOVER_GAP,
            POPOVER_EDGE_MARGIN,
        );
        menu.rect = Some(placed.rect);

        let list_height = (height - chrome).max(SLASH_ITEM_HEIGHT);
        let max_scroll = (content_height - list_height).max(0.0);
        if std::mem::take(&mut menu.reveal_selected) {
            let sel_y = selected as f32 * SLASH_ITEM_HEIGHT;
            if sel_y < menu.scroll {
                menu.scroll = sel_y;
            } else if sel_y + SLASH_ITEM_HEIGHT > menu.scroll + list_height {
                menu.scroll = sel_y + SLASH_ITEM_HEIGHT - list_height;
            }
        }
        menu.scroll = menu.scroll.clamp(0.0, max_scroll).round();
        let scroll = menu.scroll;
        let row_width = if max_scroll > 0.0 {
            (list_width - SLASH_SCROLL_GUTTER).max(0.0)
        } else {
            list_width
        };

        let mut panel = place(placed.rect)
            .id("linked-doc-menu")
            .flex()
            .flex_col()
            .p(px(SLASH_MENU_PADDING))
            .rounded(px(SLASH_MENU_RADIUS))
            .bg(palette.panel)
            .shadow(
                palette
                    .theme
                    .shadows("--affine-overlay-panel-shadow")
                    .into(),
            )
            .opacity(progress)
            .snapshot("overlay.linked_doc_menu", Some("root.canvas"))
            .snapshot_focused(interactive)
            .snapshot_text(menu.query.clone());
        if interactive {
            panel = panel
                .occlude()
                .on_scroll(emit(cx, |event: &ScrollEvent| {
                    OverlayEvent::LinkedDocScroll(f32::from(event.delta.pixel_delta(px(20.0)).y))
                }))
                .on_mouse_down_out(emit(cx, |_: &MouseDownEvent| {
                    OverlayEvent::CloseLinkedDocMenu
                }));
        }

        panel = panel.child(
            div()
                .flex_none()
                .w(px(list_width))
                .h(px(header_h))
                .px(px(8.0))
                .flex()
                .items_center()
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text_secondary)
                .child("Link to doc"),
        );

        let mut list = div()
            .relative()
            .flex_none()
            .w(px(list_width))
            .h(px(list_height))
            .overflow_hidden();

        let title_width = (row_width - 16.0 - 20.0 - 8.0).max(0.0);
        for (idx, matched) in menu.results.items.iter().enumerate() {
            let top = idx as f32 * SLASH_ITEM_HEIGHT - scroll;
            if top + SLASH_ITEM_HEIGHT <= 0.0 || top >= list_height {
                continue;
            }
            let fully_visible = top >= 0.0 && top + SLASH_ITEM_HEIGHT <= list_height;
            let is_selected = idx == selected;
            let icon_name = match matched.doc.mode {
                crate::directory::EditorDocMode::Page => "PageIcon",
                crate::directory::EditorDocMode::Edgeless => "EdgelessIcon",
            };
            let label = if matched.doc.title.is_empty() {
                "Untitled".to_string()
            } else {
                matched.doc.title.clone()
            };
            let mut row = div()
                .id(SharedString::from(format!("linked-doc-item-{idx}")))
                .absolute()
                .left(px(0.0))
                .top(px(top))
                .w(px(row_width))
                .h(px(SLASH_ITEM_HEIGHT))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(TYPOGRAPHY.font_sm_px))
                .text_color(palette.text_primary);
            if fully_visible {
                row = row
                    .snapshot(
                        SharedString::from(format!("overlay.linked_doc_menu.item.{idx}")),
                        Some("overlay.linked_doc_menu"),
                    )
                    .snapshot_focused(is_selected)
                    .snapshot_text(label.clone());
            }
            if is_selected {
                row = row.bg(palette.hover);
            }
            if interactive {
                row = row
                    .cursor_pointer()
                    .on_mouse_move(emit(cx, move |_: &MouseMoveEvent| {
                        OverlayEvent::LinkedDocHover(idx)
                    }))
                    .on_click(emit(cx, move |_: &ClickEvent| {
                        OverlayEvent::LinkedDocSelect(idx)
                    }));
            }
            let title_el = if matched.title_highlights.is_empty() || matched.doc.title.is_empty() {
                div()
                    .w(px(title_width))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(label)
            } else {
                let mut row_text = div()
                    .w(px(title_width))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .items_center();
                let u16_units: Vec<u16> = label.encode_utf16().collect();
                let mut cursor = 0usize;
                for span in &matched.title_highlights {
                    let s = span.start.min(u16_units.len());
                    let e = span.end.min(u16_units.len());
                    if s > cursor
                        && let Ok(plain_seg) = String::from_utf16(&u16_units[cursor..s])
                    {
                        row_text = row_text.child(div().flex_none().child(plain_seg));
                    }
                    if e > s
                        && let Ok(hl_seg) = String::from_utf16(&u16_units[s..e])
                    {
                        row_text = row_text.child(
                            div()
                                .flex_none()
                                .px(px(1.0))
                                .rounded(px(2.0))
                                .bg(palette.brand.opacity(0.18))
                                .text_color(palette.brand)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(hl_seg),
                        );
                    }
                    cursor = cursor.max(e);
                }
                if cursor < u16_units.len()
                    && let Ok(tail) = String::from_utf16(&u16_units[cursor..])
                {
                    row_text = row_text.child(div().flex_none().child(tail));
                }
                row_text
            };
            list = list.child(
                row.child(icon(icon_name, 16.0, palette.icon))
                    .child(title_el),
            );
        }

        let create_idx = item_count;
        let create_top = create_idx as f32 * SLASH_ITEM_HEIGHT - scroll;
        if create_top + SLASH_ITEM_HEIGHT > 0.0 && create_top < list_height {
            let fully_visible = create_top >= 0.0 && create_top + SLASH_ITEM_HEIGHT <= list_height;
            let create_selected = selected == create_idx;
            let trimmed = menu.query.trim();
            let create_label = if trimmed.is_empty() {
                "Create new page".to_string()
            } else {
                format!("Create \"{trimmed}\"")
            };
            let mut create_row = div()
                .id("linked-doc-create")
                .absolute()
                .left(px(0.0))
                .top(px(create_top))
                .w(px(row_width))
                .h(px(SLASH_ITEM_HEIGHT))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(TYPOGRAPHY.font_sm_px))
                .text_color(palette.text_primary);
            if fully_visible {
                create_row = create_row
                    .snapshot(
                        "overlay.linked_doc_menu.create",
                        Some("overlay.linked_doc_menu"),
                    )
                    .snapshot_focused(create_selected)
                    .snapshot_text(create_label.clone());
            }
            if create_selected {
                create_row = create_row.bg(palette.hover);
            }
            if interactive {
                create_row = create_row
                    .cursor_pointer()
                    .on_mouse_move(emit(cx, move |_: &MouseMoveEvent| {
                        OverlayEvent::LinkedDocHover(create_idx)
                    }))
                    .on_click(emit(cx, move |_: &ClickEvent| {
                        OverlayEvent::LinkedDocSelect(create_idx)
                    }));
            }
            list = list.child(
                create_row
                    .child(icon("LinkedPageIcon", 16.0, palette.icon))
                    .child(
                        div()
                            .w(px(title_width))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(create_label),
                    ),
            );
        }

        if max_scroll > 0.0 {
            let thumb_height = (list_height * list_height / content_height)
                .max(24.0)
                .round();
            let thumb_top = ((list_height - thumb_height) * scroll / max_scroll).round();
            list = list.child(
                div()
                    .absolute()
                    .left(px(list_width - 4.0))
                    .top(px(thumb_top))
                    .w(px(3.0))
                    .h(px(thumb_height))
                    .rounded(px(1.5))
                    .bg(palette.text_secondary.opacity(0.35)),
            );
        }

        Some(panel.child(list).into_any_element())
    }
}
