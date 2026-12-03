use std::{cell::Cell, rc::Rc};

use blocksuite_editor::scroll::{ScrollAxis, wheel_delta};
use ui::{
    App, Context, Div, ElementId, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, px, svg,
};
use ui_kit::{VirtualList, VirtualWindow};
use ui_tokens::FONT_SANS;

use super::{
    button, created_at, display_time, max_width, resolve_tag_color, section_title, tag_chip,
    update_tag,
};
use crate::{
    CLOSE_ICON_SVG, DOC_ICON_SVG, DesktopFlexExt, DesktopPalette,
    doc_store::{DesktopDocMeta, DesktopDocStore},
    settings_modal::page_width_picker,
    workbench::DesktopShellView,
};

const LINK_ROW_HEIGHT: f32 = 28.0;
const LINK_ROW_GAP: f32 = 2.0;
const LINK_ROW_STRIDE: f32 = LINK_ROW_HEIGHT + LINK_ROW_GAP;
const BACKLINKS_OVERSCAN: f32 = 60.0;

pub(super) struct Properties {
    shell: Entity<DesktopShellView>,
    doc: String,
    workspace: String,
    scroll_key: ElementId,
    padding: f32,
    parent_snapshot: Option<&'static str>,
    palette: DesktopPalette,
}

impl Properties {
    pub(super) fn new(
        shell: Entity<DesktopShellView>,
        doc: String,
        workspace: String,
        scroll_key: ElementId,
        padding: f32,
        parent_snapshot: Option<&'static str>,
        palette: DesktopPalette,
    ) -> Self {
        Self {
            shell,
            doc,
            workspace,
            scroll_key,
            padding,
            parent_snapshot,
            palette,
        }
    }
}

#[derive(Default)]
struct Tags {
    open: bool,
    error: bool,
}

#[derive(Default)]
struct PropertiesScrollState {
    offset: f32,
    viewport_height: Rc<Cell<Option<f32>>>,
    backlinks_top: Rc<Cell<Option<f32>>>,
    non_backlinks_height: Rc<Cell<Option<f32>>>,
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

impl RenderOnce for Properties {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let picker = window.use_keyed_state(
            format!("desktop.properties.tags.{}/{}", self.workspace, self.doc),
            app,
            |_, _| Tags::default(),
        );
        let scroll = window.use_keyed_state(
            ElementId::NamedInteger(
                SharedString::new_static("properties-scroll"),
                ui::hash(&(&self.workspace, &self.doc, self.parent_snapshot)),
            ),
            app,
            |_, _| PropertiesScrollState::default(),
        );
        let palette = self.palette;
        let state_ref = self.shell.read(app);
        let theme = state_ref.state.theme;
        let store = &state_ref.state.store;
        let Some(entry) = store.get_doc(&self.doc) else {
            return div().flex_1().min_h_0().w_full().into_any_element();
        };
        let meta = &entry.meta;
        let writable = !store.is_readonly_sqlite() && !meta.trashed;
        let mut tags = div().flex().flex_wrap().items_center().gap(px(4.0));
        let change = |tag: String, add: bool| {
            let shell = self.shell.clone();
            let picker = picker.clone();
            let doc = self.doc.clone();
            let workspace = self.workspace.clone();
            move |_: &ui::ClickEvent, _: &mut Window, app: &mut App| {
                shell.update(app, |shell, cx| {
                    if shell.state.store.active_workspace().id != workspace {
                        return;
                    }
                    let success = update_tag(&mut shell.state, &doc, &tag, add);
                    picker.update(cx, |picker, cx| {
                        picker.error = !success;
                        if success {
                            picker.open = false;
                        }
                        cx.notify();
                    });
                    cx.notify();
                });
            }
        };
        for tag in &meta.tags {
            let label = store.tag_label(tag);
            let chip = tag_chip(&label, resolve_tag_color(tag, store, theme), palette);
            tags = tags.child(if writable {
                chip.child(
                    button(
                        ElementId::NamedInteger(
                            SharedString::new_static("inspector-tag-remove"),
                            ui::hash(&tag),
                        ),
                        "×",
                        palette,
                        true,
                    )
                    .min_h(px(24.0))
                    .px(px(4.0))
                    .on_click(change(tag.clone(), false)),
                )
            } else {
                chip
            });
        }
        if writable {
            let picker = picker.clone();
            tags = tags.child(
                button("desktop.inspector.tag.add", "Add tag", palette, true).on_click(
                    move |_, _, app| {
                        picker.update(app, |picker, cx| {
                            picker.open = !picker.open;
                            picker.error = false;
                            cx.notify();
                        });
                    },
                ),
            );
        }
        if meta.tags.is_empty() && !writable {
            tags = tags.child(div().text_color(palette.text_muted).child("Empty"));
        }
        let mut properties = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w_full()
            .child(section_title("Workspace properties", palette))
            .child(property(
                "Created",
                div().child(display_time(created_at(store, &self.doc))),
                palette,
            ))
            .child(property(
                "Updated",
                div().child(display_time(Some(meta.updated_at_ms))),
                palette,
            ))
            .child(property("Tags", tags, palette))
            .child(
                property(
                    "Page width",
                    div().child(page_width_picker(
                        &self.shell,
                        &self.doc,
                        &self.workspace,
                        (
                            [
                                "desktop.inspector.page_width.standard",
                                "desktop.inspector.page_width.full",
                            ],
                            self.parent_snapshot,
                        ),
                        state_ref.state.effective_page_full_width(&self.doc),
                        writable,
                        palette,
                    )),
                    palette,
                )
                .items_center(),
            );
        if self.padding > 0.0 {
            properties = properties.p(px(self.padding));
        }
        let state = picker.read(app);
        if writable && state.open {
            let mut options = div().flex().flex_wrap().gap(px(4.0)).p(px(4.0));
            let mut has_options = false;
            for (tag, _, _) in store.all_tags_with_counts() {
                if !meta.tags.contains(&tag) {
                    has_options = true;
                    let color = resolve_tag_color(&tag, store, theme);
                    let option = button(
                        ElementId::NamedInteger(
                            SharedString::new_static("inspector-tag-option"),
                            ui::hash(&tag),
                        ),
                        "",
                        palette,
                        true,
                    )
                    .gap(px(5.0))
                    .child(
                        div()
                            .size(px(6.0))
                            .flex_shrink(0.0)
                            .rounded(px(3.0))
                            .bg(ui::rgb(color & 0x00ff_ffff)),
                    );
                    let label = store.tag_label(&tag);
                    options = options.child(option.child(label).on_click(change(tag, true)));
                }
            }
            if !has_options {
                options = options.child(
                    div()
                        .text_color(palette.text_muted)
                        .child("No other workspace tags"),
                );
            }
            properties = properties.child(options);
        }
        if state.error {
            properties = properties.child(
                div()
                    .text_color(palette.danger)
                    .child("Could not update tags."),
            );
        }
        let outgoing = meta
            .outgoing_refs
            .iter()
            .filter_map(|id| store.get_doc(id).map(|entry| &entry.meta));
        let backlinks = store.backlinks_for(&self.doc);
        let backlinks_count = backlinks.len();
        let backlinks_height = if backlinks_count == 0 {
            0.0
        } else {
            backlinks_count as f32 * LINK_ROW_STRIDE - LINK_ROW_GAP
        };

        let scroll_read = scroll.read(app);
        let raw_offset = scroll_read.offset;
        let measured_viewport = scroll_read.viewport_height.get();
        let measured_backlinks_top = scroll_read.backlinks_top.get();
        let measured_non_backlinks = scroll_read.non_backlinks_height.get();
        let viewport_cell = Rc::clone(&scroll_read.viewport_height);
        let backlinks_top_cell = Rc::clone(&scroll_read.backlinks_top);
        let non_backlinks_cell = Rc::clone(&scroll_read.non_backlinks_height);

        let offset = match (measured_viewport, measured_non_backlinks) {
            (Some(vp), Some(non_bl)) => raw_offset.min((non_bl + backlinks_height - vp).max(0.0)),
            _ => raw_offset,
        };
        let viewport_height = measured_viewport
            .unwrap_or_else(|| f32::from(window.viewport_size().height).max(800.0));
        let backlinks_top = measured_backlinks_top.unwrap_or(0.0);

        properties = properties
            .child(self.links("Outgoing links", outgoing, palette))
            .child(self.backlinks_section(
                &backlinks,
                offset,
                viewport_height,
                backlinks_top,
                &scroll,
                &viewport_cell,
                &backlinks_top_cell,
                palette,
            ));

        let measured_limit = Rc::new(Cell::new(0.0_f32));
        let wheel_scroll = scroll.clone();
        let wheel_limit = Rc::clone(&measured_limit);
        let scroll_for_limit = scroll.clone();
        let measure = canvas(
            move |bounds, window, app| {
                let visible_height: f32 = window.content_mask().bounds.size.height.into();
                let content_height: f32 = bounds.size.height.into();
                non_backlinks_cell.set(Some((content_height - backlinks_height).max(0.0)));
                viewport_cell.set(Some(visible_height));
                let limit = (content_height - visible_height).max(0.0);
                measured_limit.set(limit);
                if raw_offset > limit {
                    window.defer(app, move |_, app| {
                        scroll_for_limit.update(app, |state, cx| {
                            if state.offset > limit {
                                state.offset = limit;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .id(self.scroll_key)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .overflow_hidden()
            .on_scroll(move |event, _, app| {
                wheel_scroll.update(app, |state, cx| {
                    let (_, dy) = wheel_delta(event, 0.0);
                    let mut axis = ScrollAxis::new(state.offset, wheel_limit.get());
                    if axis.apply(dy) {
                        state.offset = axis.offset;
                        cx.stop_propagation();
                        cx.notify();
                    }
                });
            })
            .child(
                div()
                    .relative()
                    .top(px(-offset))
                    .flex_shrink(0.0)
                    .w_full()
                    .child(properties)
                    .child(measure),
            )
            .into_any_element()
    }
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
        let mut row = div()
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
            .on_click(move |_, _, app| {
                shell.update(app, |shell, cx| {
                    if shell.state.store.active_workspace().id == workspace {
                        shell.state.open_doc_in_active_pane(&id);
                        cx.notify();
                    }
                });
            });
        if title == "Backlinks" {
            row = row
                .snapshot(
                    ui::snap_id!("desktop.inspector.backlink.{}", doc.id),
                    self.parent_snapshot,
                )
                .snapshot_text(label);
        }
        row
    }

    fn links<'a>(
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
    fn backlinks_section(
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

fn property(label: &'static str, value: Div, palette: DesktopPalette) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.0))
        .w_full()
        .text_size(px(13.0))
        .child(
            div()
                .w(px(76.0))
                .flex_shrink(0.0)
                .whitespace_nowrap()
                .text_color(palette.text_muted)
                .child(label),
        )
        .child(value.flex_1().min_w_0().text_color(palette.text_primary))
}

/// Render the standalone document information dialog at the workbench root.
pub fn render_doc_info_dialog(
    doc_id: &str,
    store: &DesktopDocStore,
    palette: DesktopPalette,
    viewport_height: f32,
    dismiss: impl Fn(&ui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    let dismiss = Rc::new(dismiss);
    let dismiss_backdrop = Rc::clone(&dismiss);
    let title = store.get_doc(doc_id).map_or_else(
        || "Document information".to_owned(),
        |entry| entry.meta.title.clone(),
    );
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .child(crate::workbench::backdrop(
            "desktop.doc_info.backdrop",
            palette,
            move |event, window, app| dismiss_backdrop(event, window, app),
        ))
        .child(
            max_width(div().id("desktop.doc_info.dialog").occlude(), px(480.0))
                .relative()
                .w_full()
                .h(px((viewport_height - 32.0).clamp(0.0, 560.0)))
                .flex()
                .flex_col()
                .p(px(24.0))
                .gap(px(14.0))
                .rounded(px(12.0))
                .bg(palette.bg_elevated)
                .font_family(FONT_SANS)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(18.0))
                                .text_color(palette.text_primary)
                                .child(title),
                        )
                        .child(
                            button("desktop.doc_info.close", "", palette, true)
                                .child(
                                    svg()
                                        .data(CLOSE_ICON_SVG)
                                        .size(px(16.0))
                                        .text_color(palette.text_secondary),
                                )
                                .on_click(move |event, window, app| dismiss(event, window, app)),
                        ),
                )
                .child(ui::ViewElement::new(Properties::new(
                    cx.entity(),
                    doc_id.to_owned(),
                    store.active_workspace().id.clone(),
                    "desktop.doc_info.scroll".into(),
                    0.0,
                    None,
                    palette,
                ))),
        )
}
