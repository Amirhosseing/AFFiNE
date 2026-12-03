mod tag_input;

use std::{cell::Cell, rc::Rc};

use blocksuite_editor::scroll::{ScrollAxis, wheel_delta};
use ui::{
    App, AppContext as _, Context, Div, ElementId, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window, canvas, div, px, svg,
};
use ui_kit::{VirtualList, VirtualWindow};

use super::{
    button, created_at, display_time, resolve_tag_color, section_title, tag_chip, update_tag,
};
use crate::{
    DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, doc_store::DesktopDocMeta,
    settings_modal::page_width_picker, state::DesktopAppState, workbench::DesktopShellView,
};
use tag_input::{TAG_ROW_GAP, TAG_ROW_HEIGHT, TAG_ROW_STRIDE, TagInput, TagOption, tag_options};

const LINK_ROW_HEIGHT: f32 = 28.0;
const LINK_ROW_GAP: f32 = 2.0;
const LINK_ROW_STRIDE: f32 = LINK_ROW_HEIGHT + LINK_ROW_GAP;
const BACKLINKS_OVERSCAN: f32 = 60.0;

#[derive(Clone)]
pub(super) enum PropertiesLocation {
    Inspector,
    PageInformation(FocusHandle),
}

impl PropertiesLocation {
    fn parent_snapshot(&self) -> &'static str {
        match self {
            Self::Inspector => "desktop.inspector",
            Self::PageInformation(_) => "desktop.header.dialog",
        }
    }

    fn snapshot_prefix(&self) -> &'static str {
        match self {
            Self::Inspector => "desktop.inspector",
            Self::PageInformation(_) => "desktop.header.info",
        }
    }

    fn tag_list_snapshot(&self) -> &'static str {
        match self {
            Self::Inspector => "desktop.inspector.tag.list",
            Self::PageInformation(_) => "desktop.header.info.tag.list",
        }
    }

    fn page_width_snapshots(&self) -> [&'static str; 2] {
        match self {
            Self::Inspector => [
                "desktop.inspector.page_width.standard",
                "desktop.inspector.page_width.full",
            ],
            Self::PageInformation(_) => [
                "desktop.header.info.page_width.standard",
                "desktop.header.info.page_width.full",
            ],
        }
    }

    fn restore_focus(&self, window: &mut Window, app: &mut App) {
        if let Self::PageInformation(focus) = self {
            focus.focus(window, app);
        }
    }
}

pub(crate) fn render_doc_info_body(
    shell: Entity<DesktopShellView>,
    doc: String,
    workspace: String,
    focus: FocusHandle,
    palette: DesktopPalette,
) -> impl IntoElement {
    ui::ViewElement::new(Properties::new(
        shell,
        doc,
        workspace,
        "desktop.header.info.details".into(),
        PropertiesLocation::PageInformation(focus),
        palette,
    ))
}

pub(super) struct Properties {
    shell: Entity<DesktopShellView>,
    doc: String,
    workspace: String,
    scroll_key: ElementId,
    location: PropertiesLocation,
    palette: DesktopPalette,
}

impl Properties {
    pub(super) fn new(
        shell: Entity<DesktopShellView>,
        doc: String,
        workspace: String,
        scroll_key: ElementId,
        location: PropertiesLocation,
        palette: DesktopPalette,
    ) -> Self {
        Self {
            shell,
            doc,
            workspace,
            scroll_key,
            location,
            palette,
        }
    }
}

#[derive(Default)]
struct Tags {
    /// Search field of the open tag picker.
    input: Option<Entity<TagInput>>,
    error: bool,
}

enum TagEdit {
    Add(TagOption),
    Remove(String),
}

fn apply_tag_edit(
    shell: &mut DesktopShellView,
    picker: &WeakEntity<Tags>,
    doc: &str,
    workspace: &str,
    edit: TagEdit,
    cx: &mut Context<DesktopShellView>,
) {
    if shell.state.store.active_workspace().id != workspace {
        return;
    }
    let success = match edit {
        TagEdit::Add(TagOption::Existing(tag)) => update_tag(&mut shell.state, doc, &tag, true),
        TagEdit::Add(TagOption::Create(name)) => create_doc_tag(&mut shell.state, doc, &name),
        TagEdit::Remove(tag) => update_tag(&mut shell.state, doc, &tag, false),
    };
    if let Some(picker) = picker.upgrade() {
        picker.update(cx, |picker, cx| {
            picker.error = !success;
            cx.notify();
        });
    }
    cx.notify();
}

fn create_doc_tag(state: &mut DesktopAppState, doc: &str, name: &str) -> bool {
    let store = &mut state.store;
    if store.is_readonly_sqlite()
        || store.get_doc(doc).is_none_or(|entry| entry.meta.trashed)
        || !store.create_tag(name)
    {
        return false;
    }
    let created = store
        .all_tags_with_counts()
        .into_iter()
        .map(|(id, _, _)| id)
        .find(|id| store.tag_label(id) == name);
    created.is_some_and(|id| update_tag(state, doc, &id, true))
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
        let parent_snapshot = Some(self.location.parent_snapshot());
        let prefix = self.location.snapshot_prefix();
        let picker = window.use_keyed_state(
            ElementId::NamedInteger(
                SharedString::new_static("properties-tags"),
                ui::hash(&(&self.workspace, &self.doc, parent_snapshot)),
            ),
            app,
            |_, _| Tags::default(),
        );
        let scroll = window.use_keyed_state(
            ElementId::NamedInteger(
                SharedString::new_static("properties-scroll"),
                ui::hash(&(&self.workspace, &self.doc, parent_snapshot)),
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
        let focused_tag = picker
            .read(app)
            .input
            .as_ref()
            .and_then(|input| input.read(app).focused_tag(window));
        for (index, tag) in meta.tags.iter().enumerate() {
            let label = store.tag_label(tag);
            let focused = focused_tag == Some(index);
            let chip = tag_chip(&label, resolve_tag_color(tag, store, theme), palette)
                .snapshot(ui::snap_id!("{prefix}.tag.attached.{tag}"), parent_snapshot)
                .snapshot_focused(focused);
            let chip = if focused {
                chip.bg(palette.accent_soft)
            } else {
                chip
            };
            tags = tags.child(if writable {
                let shell = self.shell.clone();
                let picker = picker.downgrade();
                let (doc, workspace, tag) = (self.doc.clone(), self.workspace.clone(), tag.clone());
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
                    .on_click(move |_, _, app| {
                        shell.update(app, |shell, cx| {
                            apply_tag_edit(
                                shell,
                                &picker,
                                &doc,
                                &workspace,
                                TagEdit::Remove(tag.clone()),
                                cx,
                            );
                        });
                    }),
                )
            } else {
                chip
            });
        }
        if writable {
            let picker = picker.clone();
            let shell = self.shell.clone();
            let (doc, workspace) = (self.doc.clone(), self.workspace.clone());
            let location = self.location.clone();
            let add = match location {
                PropertiesLocation::Inspector => "desktop.inspector.tag.add",
                PropertiesLocation::PageInformation(_) => "desktop.header.info.tag.add",
            };
            tags = tags.child(
                button(add, "Add tag", palette, true)
                    .snapshot(add, parent_snapshot)
                    .on_click(move |_, window, app| {
                        let input = if picker.read(app).input.is_none() {
                            let weak = picker.downgrade();
                            let focus = app.focus_handle();
                            Some(app.new(|_| {
                                TagInput::new(
                                    focus,
                                    shell.clone(),
                                    weak,
                                    doc.clone(),
                                    workspace.clone(),
                                    location.clone(),
                                )
                            }))
                        } else {
                            location.restore_focus(window, app);
                            None
                        };
                        picker.update(app, |picker, cx| {
                            picker.input = input;
                            picker.error = false;
                            cx.notify();
                        });
                    }),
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
            .child(property("Tags", tags, palette));
        let state = picker.read(app);
        if let Some(input) = state.input.clone().filter(|_| writable) {
            properties = properties.child(self.tag_picker(&input, &picker, &meta.tags, app));
        }
        if state.error {
            properties = properties.child(
                div()
                    .text_color(palette.danger)
                    .child("Could not update tags."),
            );
        }
        properties = properties.child(
            property(
                "Page width",
                div().child(page_width_picker(
                    &self.shell,
                    &self.doc,
                    &self.workspace,
                    (self.location.page_width_snapshots(), parent_snapshot),
                    state_ref.state.effective_page_full_width(&self.doc),
                    writable,
                    palette,
                )),
                palette,
            )
            .items_center(),
        );
        if matches!(self.location, PropertiesLocation::Inspector) {
            properties = properties.p(px(16.0));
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
    fn tag_picker(
        &self,
        input: &Entity<TagInput>,
        picker: &Entity<Tags>,
        attached: &[String],
        app: &App,
    ) -> Div {
        let palette = self.palette;
        let shell = self.shell.read(app);
        let store = &shell.state.store;
        let theme = shell.state.theme;
        let field = input.read(app);
        let options = tag_options(store, attached, field.query());
        let highlighted = field.highlighted;
        let prefix = self.location.snapshot_prefix();
        let list_snapshot = self.location.tag_list_snapshot();
        let count = options.len();
        let (offset, height) = field.list_viewport(count);
        let slice = VirtualList::fixed(count, TAG_ROW_STRIDE).window(height, offset, 0.0);
        let mut rows = div()
            .relative()
            .top(px(slice.leading_spacer - offset))
            .flex()
            .flex_col()
            .gap(px(TAG_ROW_GAP));
        for (index, option) in options
            .into_iter()
            .enumerate()
            .take(slice.visible_range.end)
            .skip(slice.visible_range.start)
        {
            let mut row = div()
                .id(ElementId::NamedInteger(
                    SharedString::new_static("inspector-tag-option"),
                    ui::hash(&option),
                ))
                .flex()
                .items_center()
                .gap(px(5.0))
                .h(px(TAG_ROW_HEIGHT))
                .flex_shrink(0.0)
                .px(px(8.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(move |style| style.bg(palette.hover_color));
            if highlighted == Some(index) {
                row = row.bg(palette.hover_color);
            }
            let row_top = index as f32 * TAG_ROW_STRIDE - offset;
            if row_top >= 0.0 && row_top + TAG_ROW_HEIGHT <= height {
                let id = match &option {
                    TagOption::Create(_) => ui::snap_id!("{prefix}.tag.create"),
                    TagOption::Existing(tag) => ui::snap_id!("{prefix}.tag.option.{tag}"),
                };
                row = row
                    .snapshot(id, Some(list_snapshot))
                    .snapshot_focused(highlighted == Some(index));
            }
            row = match &option {
                TagOption::Create(name) => row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(format!("Create \"{name}\"")),
                ),
                TagOption::Existing(tag) => row
                    .child(
                        div()
                            .size(px(6.0))
                            .flex_shrink(0.0)
                            .rounded(px(3.0))
                            .bg(ui::rgb(resolve_tag_color(tag, store, theme) & 0x00ff_ffff)),
                    )
                    .child(div().min_w_0().truncate().child(store.tag_label(tag))),
            };
            let shell = self.shell.clone();
            let picker = picker.downgrade();
            let input = input.clone();
            let (doc, workspace) = (self.doc.clone(), self.workspace.clone());
            rows = rows.child(row.on_click(move |_, window, app| {
                shell.update(app, |shell, cx| {
                    apply_tag_edit(
                        shell,
                        &picker,
                        &doc,
                        &workspace,
                        TagEdit::Add(option.clone()),
                        cx,
                    );
                });
                input.update(app, |input, cx| {
                    input.clear(window);
                    input.focus(window, cx);
                    cx.notify();
                });
            }));
        }
        let list = if count == 0 {
            div()
                .px(px(8.0))
                .py(px(4.0))
                .text_color(palette.text_muted)
                .child("No other workspace tags")
                .into_any_element()
        } else {
            let field = input.clone();
            div()
                .id(list_snapshot)
                .snapshot(list_snapshot, Some(self.location.parent_snapshot()))
                .h(px(height))
                .overflow_hidden()
                .on_scroll(move |event, _, app| {
                    field.update(app, |field, cx| field.scroll_list(event, count, cx));
                })
                .child(rows)
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .p(px(4.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(palette.border)
            .text_size(px(13.0))
            .text_color(palette.text_primary)
            .child(input.clone())
            .child(list)
    }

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
