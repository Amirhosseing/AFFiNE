//! Single-line field that filters workspace tags and names a new tag.

use std::ops::Range;

use blocksuite_editor::{
    inline_input::{Utf16ImeBuffer, utf16_len, utf16_to_byte},
    scroll::{ScrollAxis, wheel_delta},
};
use ui::{
    App, AppContext as _, Bounds, ClipboardItem, Context, Div, ElementInputHandler, Entity,
    EntityInputHandler, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Pixels, Point, Render, ScrollEvent, ShapedLine, Stateful, StatefulInteractiveElement, Styled,
    TextAlign, TextRun, UTF16Selection, WeakEntity, Window, canvas, div, fill, point, px, size,
};

use super::{
    Properties, PropertiesLocation, PropertiesScrollState, PropertyFocusStop, TagEdit, Tags,
    apply_tag_edit, button,
};
use crate::{DesktopPalette, doc_store::DesktopDocStore, workbench::DesktopShellView};

const PLACEHOLDER: &str = "Search or create tag…";
pub(super) const TAG_ROW_HEIGHT: f32 = 28.0;
pub(super) const TAG_ROW_GAP: f32 = 2.0;
pub(super) const TAG_ROW_STRIDE: f32 = TAG_ROW_HEIGHT + TAG_ROW_GAP;
const TAG_LIST_MAX_HEIGHT: f32 = 200.0;

/// One row of the tag picker.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum TagOption {
    /// Creates a tag with this name and adds it to the document.
    Create(String),
    /// Toggles this workspace tag on the document.
    Existing(String),
}

/// Show matching workspace tags. Offer Create when there is no exact match.
pub(super) fn tag_options(store: &DesktopDocStore, query: &str) -> Vec<TagOption> {
    let query = query.trim();
    let needle = query.to_lowercase();
    let mut exact = false;
    let mut options = Vec::new();
    for (tag, _, _) in store.all_tags_with_counts() {
        let label = store.tag_label(&tag);
        exact |= label == query;
        if label.to_lowercase().contains(&needle) {
            options.push(TagOption::Existing(tag));
        }
    }
    if !query.is_empty() && !exact {
        options.insert(0, TagOption::Create(query.to_owned()));
    }
    options
}

pub(super) struct TagInput {
    buffer: Utf16ImeBuffer,
    pub(super) focus: PropertyFocusStop,
    focus_on_mount: bool,
    bounds: Option<Bounds<Pixels>>,
    /// Picker row that `Enter` takes.
    highlighted: Option<usize>,
    focused_tag: Option<usize>,
    list_offset: f32,
    shell: Entity<DesktopShellView>,
    picker: WeakEntity<Tags>,
    scroll: WeakEntity<PropertiesScrollState>,
    doc: String,
    workspace: String,
    location: PropertiesLocation,
}

impl Properties {
    pub(super) fn add_tag_button(
        &self,
        picker: &Entity<Tags>,
        scroll: &Entity<PropertiesScrollState>,
        window: &Window,
        app: &App,
    ) -> Stateful<Div> {
        let is_closed = picker.read(app).input.is_none();
        let picker = picker.clone();
        let stop = &scroll.read(app).add_tag;
        let focus = stop.handle.clone();
        let weak_scroll = scroll.downgrade();
        let shell = self.shell.clone();
        let (doc, workspace) = (self.doc.clone(), self.workspace.clone());
        let location = self.location.clone();
        let id = match location {
            PropertiesLocation::Inspector => "desktop.inspector.tag.add",
            PropertiesLocation::PageInformation(_) => "desktop.header.info.tag.add",
        };
        let toggle = move |window: &mut Window, app: &mut App| {
            let input = if picker.read(app).input.is_none() {
                let weak_picker = picker.downgrade();
                Some(app.new(|app| {
                    TagInput::new(
                        PropertyFocusStop::new(app),
                        shell.clone(),
                        weak_picker,
                        weak_scroll.clone(),
                        doc.clone(),
                        workspace.clone(),
                        location.clone(),
                    )
                }))
            } else {
                focus.focus(window, app);
                None
            };
            picker.update(app, |picker, cx| {
                picker.input = input;
                picker.error = false;
                cx.notify();
            });
        };
        let click = toggle.clone();
        let palette = self.palette;
        button(id, "Add tag", palette, true)
            .snapshot(id, Some(self.location.parent_snapshot()))
            .snapshot_focused(stop.handle.is_focused(window))
            .track_focus(&stop.handle.clone().tab_stop(is_closed))
            .tab_stop(is_closed)
            .relative()
            .border(px(PropertyFocusStop::BORDER_WIDTH))
            .border_color(ui::transparent_black())
            .focus_visible(move |style| style.border_color(palette.text_primary))
            .child(stop.measure())
            .on_click(move |_, window, app| click(window, app))
            .on_key_down(move |event, window, app| {
                let key = &event.keystroke;
                if matches!(key.key.as_str(), "enter" | "space" | " ") && !key.modifiers.modified()
                {
                    toggle(window, app);
                    window.prevent_default();
                    app.stop_propagation();
                }
            })
    }
}

impl TagInput {
    pub(super) fn new(
        focus: PropertyFocusStop,
        shell: Entity<DesktopShellView>,
        picker: WeakEntity<Tags>,
        scroll: WeakEntity<PropertiesScrollState>,
        doc: String,
        workspace: String,
        location: PropertiesLocation,
    ) -> Self {
        Self {
            buffer: Utf16ImeBuffer::new(String::new(), false),
            focus,
            focus_on_mount: true,
            bounds: None,
            highlighted: None,
            focused_tag: None,
            list_offset: 0.0,
            shell,
            picker,
            scroll,
            doc,
            workspace,
            location,
        }
    }

    fn palette(&self, cx: &ui::App) -> DesktopPalette {
        crate::palette_for(self.shell.read(cx).state.theme)
    }

    pub(super) fn query(&self) -> &str {
        self.buffer.text()
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut ui::App) {
        self.focus.handle.focus(window, cx);
    }

    fn clear(&mut self, window: &Window) {
        self.buffer = Utf16ImeBuffer::new(String::new(), false);
        self.highlighted = None;
        self.focused_tag = None;
        self.list_offset = 0.0;
        window.notify_text_input_changed(&self.focus.handle);
        window.notify_text_selection_changed(&self.focus.handle);
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.focused_tag = None;
        if self.highlighted.is_some() {
            let count = self.options(cx).len();
            if let Some(index) = self.effective_highlighted(count) {
                self.reveal_candidate(index, count, cx);
            } else {
                self.list_offset = 0.0;
            }
        } else {
            self.list_offset = 0.0;
        }
        window.notify_text_input_changed(&self.focus.handle);
        window.notify_text_selection_changed(&self.focus.handle);
        cx.notify();
        self.notify_picker(cx);
    }

    pub(super) fn effective_highlighted(&self, count: usize) -> Option<usize> {
        let last = count.checked_sub(1)?;
        self.highlighted.map(|index| index.min(last))
    }

    fn reveal_candidate(&mut self, index: usize, count: usize, cx: &mut Context<Self>) {
        let (offset, height) = self.list_viewport(count);
        let top = index as f32 * TAG_ROW_STRIDE;
        self.list_offset = offset.max(top + TAG_ROW_HEIGHT - height).min(top);
        let row_top_in_list = index as f32 * TAG_ROW_STRIDE - self.list_offset;
        if let Some(scroll) = self.scroll.upgrade() {
            scroll.update(cx, |state, cx| {
                if state.reveal_tag_row(row_top_in_list, TAG_ROW_HEIGHT) {
                    cx.notify();
                }
            });
        }
    }

    fn notify_picker(&self, cx: &mut Context<Self>) {
        if let Some(picker) = self.picker.upgrade() {
            picker.update(cx, |_, cx| cx.notify());
        }
    }

    fn options(&self, cx: &Context<Self>) -> Vec<TagOption> {
        let store = &self.shell.read(cx).state.store;
        tag_options(store, self.query())
    }

    pub(super) fn focused_tag(&self, window: &Window) -> Option<usize> {
        self.focused_tag
            .filter(|_| self.focus.handle.is_focused(window))
    }

    pub(super) fn list_viewport(&self, count: usize) -> (f32, f32) {
        let content_height = (count as f32 * TAG_ROW_STRIDE - TAG_ROW_GAP).max(0.0);
        let height = content_height.min(TAG_LIST_MAX_HEIGHT);
        (self.list_offset.min(content_height - height), height)
    }

    pub(super) fn scroll_list(
        &mut self,
        event: &ScrollEvent,
        count: usize,
        cx: &mut Context<Self>,
    ) {
        let (_, dy) = wheel_delta(event, 0.0);
        let (offset, height) = self.list_viewport(count);
        let max = count as f32 * TAG_ROW_STRIDE - TAG_ROW_GAP - height;
        let mut axis = ScrollAxis::new(offset, max);
        if axis.apply(dy) {
            self.list_offset = axis.offset;
            self.notify_picker(cx);
            cx.stop_propagation();
        }
    }

    fn edit_tag(&self, edit: TagEdit, cx: &mut Context<Self>) {
        self.shell.update(cx, |shell, cx| {
            apply_tag_edit(shell, &self.picker, &self.doc, &self.workspace, edit, cx);
        });
    }

    pub(super) fn highlight(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.highlighted != Some(index) || self.focused_tag.is_some() {
            self.highlighted = Some(index);
            self.focused_tag = None;
            self.notify_picker(cx);
        }
    }

    pub(super) fn select(&mut self, option: TagOption, window: &Window, cx: &mut Context<Self>) {
        self.edit_tag(TagEdit::Select(option), cx);
        self.clear(window);
        cx.notify();
    }

    fn attached_tag_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let store = &self.shell.read(cx).state.store;
        let Some(entry) = store.get_doc(&self.doc) else {
            return false;
        };
        let tags = &entry.meta.tags;
        let Some(last) = tags.len().checked_sub(1) else {
            return false;
        };
        let focused = self.focused_tag.filter(|index| *index <= last);
        match key {
            "left" => {
                self.highlighted = None;
                self.focused_tag = Some(focused.map_or(last, |index| index.saturating_sub(1)));
            }
            "right" => {
                self.highlighted = None;
                self.focused_tag = focused
                    .map(|index| index + 1)
                    .filter(|index| *index <= last)
            }
            "backspace" => {
                let tag = tags[focused.unwrap_or(last)].clone();
                self.edit_tag(TagEdit::Remove(tag), cx);
                self.focused_tag = focused.filter(|index| *index < last);
            }
            _ => return false,
        }
        cx.notify();
        self.notify_picker(cx);
        true
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        let key = stroke.key.as_str();
        let command = stroke.modifiers.platform || stroke.modifiers.control;
        if self.buffer.composing() {
            match key {
                "escape" => {
                    self.buffer.cancel_preedit();
                    self.changed(window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
                "enter" => cx.stop_propagation(),
                _ => {}
            }
            return;
        }

        match key {
            "escape" => {
                if let Some(picker) = self.picker.upgrade() {
                    picker.update(cx, |picker, cx| {
                        picker.input = None;
                        cx.notify();
                    });
                }
                self.location.restore_focus(window, cx);
            }
            "left" | "right" | "backspace"
                if self.buffer.text().is_empty() && self.attached_tag_key(key, cx) => {}
            "up" | "down" => {
                let count = self.options(cx).len();
                self.focused_tag = None;
                let current = self.effective_highlighted(count);
                self.highlighted = count.checked_sub(1).map(|last| match (current, key) {
                    (None, _) => 0,
                    (Some(index), "up") => index.saturating_sub(1),
                    (Some(index), _) => (index + 1).min(last),
                });
                if let Some(index) = self.effective_highlighted(count) {
                    self.reveal_candidate(index, count, cx);
                }
                cx.notify();
                self.notify_picker(cx);
            }
            "enter" => {
                if self.highlighted.is_some() {
                    let options = self.options(cx);
                    if let Some(option) = self
                        .effective_highlighted(options.len())
                        .and_then(|index| options.into_iter().nth(index))
                    {
                        self.select(option, window, cx);
                    }
                }
            }
            "c" | "x" if command => {
                let selection = self.buffer.selected_text();
                if !selection.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(selection.to_owned()));
                    if key == "x" {
                        self.buffer.replace(None, "");
                        self.changed(window, cx);
                    }
                }
            }
            "v" if command => {
                let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                    // Web clipboard events deliver text through the input handler.
                    return;
                };
                self.buffer.replace(None, &text);
                self.changed(window, cx);
            }
            _ if self
                .buffer
                .key(key, stroke.modifiers.shift, command)
                .is_some() =>
            {
                self.changed(window, cx);
            }
            _ if command => {}
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn line(&self, bounds: Bounds<Pixels>, palette: DesktopPalette, window: &Window) -> InputLine {
        let shown = self.buffer.display_text();
        let (selection, reversed) = self.buffer.shown_selection();
        let caret = if reversed {
            selection.start
        } else {
            selection.end
        };
        let mut font = ui::font(ui_tokens::FONT_SANS);
        font.fallbacks = Some(blocksuite_editor::default_font_fallbacks());
        let empty = shown.is_empty();
        let text = if empty { PLACEHOLDER.to_owned() } else { shown };
        let run = TextRun {
            len: text.len(),
            font,
            color: if empty {
                palette.text_muted
            } else {
                palette.text_primary
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(text.into(), px(13.0), &[run], None);
        let x = if empty {
            px(0.0)
        } else {
            line.x_for_index(utf16_to_byte(&line.text, caret))
        };
        let scroll = (x - (bounds.size.width - px(1.0)).max(px(0.0))).max(px(0.0));
        let origin = point(bounds.origin.x - scroll, bounds.origin.y);
        InputLine {
            line,
            origin,
            bounds,
            empty,
        }
    }
}

struct InputLine {
    line: ShapedLine,
    origin: Point<Pixels>,
    bounds: Bounds<Pixels>,
    empty: bool,
}

impl InputLine {
    fn index_at_x(&self, x: Pixels) -> usize {
        if self.empty {
            return 0;
        }
        let index = self.line.closest_index_for_x(x - self.origin.x);
        utf16_len(&self.line.text[..index])
    }

    fn range_bounds(&self, range: Range<usize>) -> Bounds<Pixels> {
        let x_at = |index| {
            if self.empty {
                self.origin.x
            } else {
                self.origin.x + self.line.x_for_index(utf16_to_byte(&self.line.text, index))
            }
        };
        let (start, end) = (x_at(range.start), x_at(range.end));
        let right = self.bounds.right();
        let left = start.min(end).clamp(
            self.bounds.origin.x,
            (right - px(1.0)).max(self.bounds.origin.x),
        );
        let width = end.max(start).max(left + px(1.0)).min(right) - left;
        Bounds::new(
            point(left, self.bounds.origin.y),
            size(width, self.bounds.size.height),
        )
    }
}

impl Render for TagInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Set focus after the shell renders the dialog focus scope.
        if std::mem::take(&mut self.focus_on_mount) {
            self.focus.handle.focus(window, cx);
            window.request_virtual_keyboard();
        }
        let id = match self.location {
            PropertiesLocation::Inspector => "desktop.inspector.tag.input",
            PropertiesLocation::PageInformation(_) => "desktop.header.info.tag.input",
        };
        let (selection, _) = self.buffer.shown_selection();
        let marked = self.buffer.marked_range();
        let entity = cx.entity();
        let layout_entity = entity.clone();
        let focus = self.focus.handle.clone();
        let palette = self.palette(cx);
        div()
            .id(id)
            .snapshot(id, Some(self.location.parent_snapshot()))
            .snapshot_focused(self.focus.handle.is_focused(window))
            .track_focus(&self.focus.handle)
            .tab_stop(true)
            .child(self.focus.measure())
            .relative()
            .w_full()
            .h(px(28.0))
            .rounded(px(6.0))
            .border(px(PropertyFocusStop::BORDER_WIDTH))
            .border_color(palette.border)
            .bg(palette.bg_canvas)
            .cursor(ui::CursorStyle::IBeam)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let field = layout_entity.read(cx);
                        field.line(bounds, field.palette(cx), window)
                    },
                    move |bounds, layout, window, cx| {
                        entity.update(cx, |field, _| field.bounds = Some(bounds));
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                        if !selection.is_empty() {
                            let bytes = utf16_to_byte(&layout.line.text, selection.start)
                                ..utf16_to_byte(&layout.line.text, selection.end);
                            for rect in layout.line.selection_rects_for_range(bytes) {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(layout.origin.x + rect.origin.x, bounds.origin.y),
                                        size(rect.size.width, bounds.size.height),
                                    ),
                                    palette.accent_soft,
                                ));
                            }
                        }
                        let _ = layout.line.paint(
                            layout.origin,
                            bounds.size.height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                        if let Some(range) = marked {
                            let mark = layout.range_bounds(range);
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(mark.origin.x, mark.bottom() - px(1.0)),
                                    size(mark.size.width, px(1.0)),
                                ),
                                palette.accent,
                            ));
                        }
                        if selection.is_empty() && focus.is_focused(window) {
                            window.paint_quad(fill(layout.range_bounds(selection), palette.accent));
                        }
                    },
                )
                .absolute()
                .top(px(5.0))
                .bottom(px(5.0))
                .left(px(8.0))
                .right(px(8.0)),
            )
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &ui::MouseDownEvent, window, cx| {
                    this.focus(window, cx);
                    if this.focused_tag.take().is_some() {
                        this.notify_picker(cx);
                    }
                    if let Some(bounds) = this.bounds {
                        let palette = this.palette(cx);
                        let index = this
                            .line(bounds, palette, window)
                            .index_at_x(event.position.x);
                        this.buffer.unmark();
                        this.buffer.move_caret(index, event.modifiers.shift);
                        window.notify_text_selection_changed(&this.focus.handle);
                        cx.notify();
                    }
                    window.request_virtual_keyboard();
                    cx.stop_propagation();
                }),
            )
    }
}

impl EntityInputHandler for TagInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (text, range) = self.buffer.text_for_range(range);
        *adjusted = Some(range);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (range, reversed) = self.buffer.shown_selection();
        Some(UTF16Selection { range, reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.buffer.marked_range()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.buffer.unmark();
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.buffer.replace(range, text);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.buffer.mark(range, text, selected);
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let palette = self.palette(cx);
        Some(self.line(bounds, palette, window).range_bounds(range))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.bounds?;
        let palette = self.palette(cx);
        bounds
            .contains(&position)
            .then(|| self.line(bounds, palette, window).index_at_x(position.x))
    }
}

#[cfg(test)]
mod tests {
    use ui::{AnyWindowHandle, Keystroke, point, px};
    use ui_tokens::ThemeMode;

    use crate::{DesktopAppState, DocInspectorTab, editor_host::tests::open_test_shell};

    #[test]
    fn backspace_on_an_empty_query_keeps_the_highlighted_candidate_for_enter() {
        const DOC: &str = "doc-sync";
        let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
        state.open_doc_in_active_pane(DOC);
        state.inspector_tab = Some(DocInspectorTab::Info);
        let (_, app, handle, window) = open_test_shell(state, 1280, 800);
        window.request_frame();
        let tags = || {
            app.update(|cx| {
                handle
                    .update(cx, |shell, _, _| {
                        shell
                            .state
                            .store
                            .get_doc(DOC)
                            .map_or(0, |e| e.meta.tags.len())
                    })
                    .expect("desktop view")
            })
        };
        let add = app.update(|cx| {
            handle
                .update(cx, |_, window, _| {
                    window.frame_snapshot().elements["desktop.inspector.tag.add"].bounds
                })
                .expect("desktop view")
        });
        window.simulate_click(point(
            px(add.x + add.width / 2.0),
            px(add.y + add.height / 2.0),
        ));
        window.request_frame();
        let key = |key: &'static str| {
            app.update(|cx| {
                AnyWindowHandle::from(handle)
                    .update(cx, |_, window, cx| {
                        window.dispatch_keystroke(Keystroke::parse(key).expect("key"), cx);
                    })
                    .expect("desktop window");
            });
            window.request_frame();
        };
        let attached = tags();
        assert!(attached > 0);
        key("down");
        key("backspace");
        assert_eq!(tags(), attached - 1);
        key("enter");
        assert_eq!(tags(), attached);
    }
}
