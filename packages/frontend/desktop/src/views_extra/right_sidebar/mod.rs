mod frame_panel;
mod outline;
mod properties;
#[cfg(test)]
mod tests;

pub(crate) use properties::render_doc_info_body;

use std::ops::Range;

use blocksuite_editor::{
    edgeless::{PresentationFrame, presentation_frames},
    inline_input::{Utf16ImeBuffer, utf16_len, utf16_to_byte},
};
use blocksuite_playground_doc::{
    DocError, DocResult,
    fractional_index::{generate_key_between, generate_n_keys_between},
    read::PageSnapshot,
    session::PageDocSession,
};
use ui::{
    AppContext as _, Bounds, ClipboardItem, Context, Div, ElementInputHandler, Entity, FocusHandle,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Pixels, Point, ShapedLine, Stateful, StatefulInteractiveElement, Styled, Subscription,
    TextAlign, TextRun, UTF16Selection, Window, canvas, div, fill, point, px, size, svg,
};
use ui_tokens::{
    FONT_SANS, ThemeMode,
    icons::{BULLETED_LIST, FRAME},
};
use y_octo::{Any, SessionValue};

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

#[derive(Clone)]
struct ReorderList {
    focus: ui::FocusHandle,
    active: std::rc::Rc<std::cell::Cell<bool>>,
    previous_focus: std::rc::Rc<std::cell::RefCell<Option<FocusHandle>>>,
}

struct ReorderDrag {
    source: String,
    list: ReorderList,
}

impl ui::Render for ReorderDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl ReorderList {
    fn new(app: &ui::App) -> Self {
        Self {
            focus: app.focus_handle(),
            active: Default::default(),
            previous_focus: Default::default(),
        }
    }

    fn stop(&self, window: &mut Window, app: &mut ui::App) -> bool {
        if !self.active.replace(false) {
            return false;
        }
        let previous = self.previous_focus.take();
        if self.focus.is_focused(window) {
            if let Some(previous) = previous {
                previous.focus(window, app);
            } else {
                window.blur(app);
            }
        }
        true
    }

    fn container(&self, element: Div) -> Div {
        let escape = self.clone();
        let outside = self.clone();
        let inside = self.clone();
        let focus = div()
            .absolute()
            .size(px(0.0))
            .track_focus(&self.focus)
            .on_key_down(move |event, window, app| {
                if event.keystroke.key == "escape"
                    && app.has_active_drag()
                    && escape.stop(window, app)
                {
                    app.stop_propagation();
                    window.prevent_default();
                }
            });
        element
            .child(focus)
            .on_mouse_up_out(MouseButton::Left, move |_, window, app| {
                outside.stop(window, app);
            })
            .on_mouse_up(MouseButton::Left, move |_, window, app| {
                inside.stop(window, app);
            })
    }

    fn row(
        &self,
        element: Stateful<Div>,
        id: &str,
        color: Hsla,
        drop: impl Fn(&str, bool, &mut Window, &mut ui::App) + 'static,
    ) -> Stateful<Div> {
        let center = std::rc::Rc::new(std::cell::Cell::new(px(0.0)));
        let center_measure = center.clone();
        let center_drop = center.clone();
        let target = id.to_owned();
        let owner = self.active.clone();
        let accepts = move |drag: &ReorderDrag| {
            drag.source != target && owner.get() && std::rc::Rc::ptr_eq(&owner, &drag.list.active)
        };
        let same_list = self.active.clone();
        let target = id.to_owned();
        let mut element = element.relative().child(
            ui::canvas(
                move |bounds, _, _| center_measure.set(bounds.center().y),
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        );
        element.interactivity().on_drag(
            ReorderDrag {
                source: id.to_owned(),
                list: self.clone(),
            },
            |drag, _, window, app| {
                drag.list.active.set(true);
                drag.list.previous_focus.replace(window.focused(app));
                drag.list.focus.focus(window, app);
                app.new(|_| ReorderDrag {
                    source: drag.source.clone(),
                    list: drag.list.clone(),
                })
            },
        );
        element
            .drag_over::<ReorderDrag>(move |style, drag, window, _| {
                if !accepts(drag) {
                    return style;
                }
                let style = if window.mouse_position().y < center.get() {
                    style.border_t(px(2.0))
                } else {
                    style.border_b(px(2.0))
                };
                style.border_color(color)
            })
            .on_drop(move |drag: &ReorderDrag, window, app| {
                if std::rc::Rc::ptr_eq(&same_list, &drag.list.active)
                    && drag.list.stop(window, app)
                    && drag.source != target
                {
                    drop(
                        &drag.source,
                        window.mouse_position().y >= center_drop.get(),
                        window,
                        app,
                    );
                }
            })
    }
}

struct FrameTitleInput {
    buffer: Utf16ImeBuffer,
    bounds: Option<Bounds<Pixels>>,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    palette: DesktopPalette,
    finish: Option<FinishFrameTitle>,
    blur: Option<Subscription>,
}

type FinishFrameTitle = Box<dyn FnOnce(Option<String>, &mut ui::App)>;

impl FrameTitleInput {
    fn open(
        original: String,
        palette: DesktopPalette,
        window: &mut Window,
        app: &mut ui::App,
        finish: impl FnOnce(Option<String>, &mut ui::App) + 'static,
    ) -> Entity<Self> {
        let focus = app.focus_handle();
        let previous_focus = window.focused(app);
        let mut buffer = Utf16ImeBuffer::new(original, false);
        buffer.select_all();
        let input = app.new(|cx: &mut Context<Self>| {
            let blur = cx.on_focus_out(&focus, window, |input, _, _, cx| input.finish(true, cx));
            Self {
                buffer,
                bounds: None,
                focus: focus.clone(),
                previous_focus,
                palette,
                finish: Some(Box::new(finish)),
                blur: Some(blur),
            }
        });
        focus.focus(window, app);
        input
    }

    fn finish(&mut self, commit: bool, cx: &mut Context<Self>) {
        self.blur.take();
        if let Some(finish) = self.finish.take() {
            let text = commit.then(|| std::mem::take(&mut self.buffer).into_committed_text());
            finish(text, cx);
        }
    }

    fn line(&self, bounds: Bounds<Pixels>, window: &Window) -> (ShapedLine, Point<Pixels>) {
        let text = self.buffer.display_text();
        let (selection, reversed) = self.buffer.shown_selection();
        let caret = if reversed {
            selection.start
        } else {
            selection.end
        };
        let byte = utf16_to_byte(&text, caret);
        let mut font = ui::font(ui_tokens::FONT_SANS);
        font.fallbacks = Some(blocksuite_editor::default_font_fallbacks());
        let run = TextRun {
            len: text.len(),
            font,
            color: self.palette.text_primary,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(text.into(), px(14.0), &[run], None);
        let overflow = (line.x_for_index(byte) + px(1.0) - bounds.size.width).max(px(0.0));
        let origin = point(bounds.origin.x - overflow, bounds.origin.y);
        (line, origin)
    }

    fn index_at(&self, cursor: Point<Pixels>, window: &Window) -> Option<usize> {
        let (line, origin) = self.line(self.bounds?, window);
        let byte = line.closest_index_for_x(cursor.x - origin.x);
        Some(utf16_len(&line.text[..byte]))
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if key == "escape" || (key == "enter" && !self.buffer.composing()) {
            self.finish(key == "enter", cx);
            if let Some(previous) = self.previous_focus.take() {
                previous.focus(window, cx);
            } else {
                window.blur(cx);
            }
        } else if self.buffer.composing() {
            cx.stop_propagation();
            return;
        } else if (mods.control || mods.platform) && key == "v" {
            let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                return;
            };
            self.buffer.replace(None, &text);
        } else if (mods.control || mods.platform) && matches!(key, "a" | "c" | "x") {
            if key == "a" {
                self.buffer.select_all();
            } else if !self.buffer.selected_text().is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    self.buffer.selected_text().to_owned(),
                ));
                if key == "x" {
                    self.buffer.replace(None, "");
                }
            }
        } else if self
            .buffer
            .key(key, mods.shift, mods.alt || mods.control)
            .is_none()
        {
            cx.stop_propagation();
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        self.changed(window, cx);
    }

    fn changed(&self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }
}

impl ui::Render for FrameTitleInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let focus = self.focus.clone();
        let palette = self.palette;
        let (selection, reversed) = self.buffer.shown_selection();
        let bounds_entity = entity.clone();
        let width = self.line(Bounds::default(), window).0.width() + px(12.0);
        div()
            .id("desktop.inspector.frame.title_input")
            .snapshot(
                "desktop.inspector.frame.title_input",
                Some("desktop.inspector"),
            )
            .snapshot_focused(self.focus.is_focused(window))
            .snapshot_text(self.buffer.display_text())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key))
            .on_mouse_down_out(cx.listener(|input, _, window, cx| {
                if input.focus.is_focused(window) {
                    input.finish(true, cx);
                    window.blur(cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &ui::MouseDownEvent, window, cx| {
                    if let Some(index) = this.index_at(event.position, window) {
                        this.buffer.unmark();
                        this.buffer.move_caret(index, event.modifiers.shift);
                        this.changed(window, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .cursor(ui::CursorStyle::IBeam)
            .w(width)
            .min_w(px(8.0))
            .h(px(20.0))
            .bg(palette.bg_canvas)
            .relative()
            .rounded(px(4.0))
            .border_1()
            .border_color(palette.accent)
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, window, cx| bounds_entity.read(cx).line(bounds, window),
                    move |bounds, (line, origin), window, cx| {
                        entity.update(cx, |input, _| input.bounds = Some(bounds));
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                        let from = utf16_to_byte(&line.text, selection.start);
                        let to = utf16_to_byte(&line.text, selection.end);
                        if selection.is_empty() {
                            let x = line.x_for_index(if reversed { from } else { to });
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(origin.x + x, bounds.origin.y + px(4.0)),
                                    size(px(1.0), bounds.size.height - px(8.0)),
                                ),
                                palette.accent,
                            ));
                        } else {
                            for rect in line.selection_rects_for_range(from..to) {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(origin.x + rect.origin.x, bounds.origin.y),
                                        size(rect.size.width, bounds.size.height),
                                    ),
                                    palette.accent_soft,
                                ));
                            }
                        }
                        let _ = line.paint(
                            origin,
                            bounds.size.height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    },
                )
                .absolute()
                .top_0()
                .bottom(px(0.0))
                .left(px(5.0))
                .right(px(5.0)),
            )
    }
}

impl ui::EntityInputHandler for FrameTitleInput {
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
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.buffer.mark(range, text, selection);
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, origin) = self.line(bounds, window);
        let x = |index| origin.x + line.x_for_index(utf16_to_byte(&line.text, index));
        let left = x(range.start).clamp(bounds.left(), bounds.right());
        let right = x(range.end).clamp(left, bounds.right());
        Some(Bounds::new(
            point(left, bounds.top()),
            size((right - left).max(px(1.0)), bounds.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        cursor: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.index_at(cursor, window)
    }
}

fn frame_order_updates(
    snapshot: &PageSnapshot,
    source: &str,
    target: &str,
    after: bool,
) -> DocResult<Option<Vec<(String, String)>>> {
    let mut frames = presentation_frames(snapshot);
    let Some(from) = frames.iter().position(|frame| frame.id == source) else {
        return Ok(None);
    };
    let Some(to) = frames.iter().position(|frame| frame.id == target) else {
        return Ok(None);
    };
    let to = to + usize::from(after) - usize::from(from < to + usize::from(after));
    if from == to {
        return Ok(None);
    }
    let frame = frames.remove(from);
    let key = |frame: &PresentationFrame| {
        snapshot
            .block(&frame.id)?
            .props
            .get("prop:presentationIndex")?
            .as_str()
            .filter(|key| !key.is_empty())
    };
    let lower = to.checked_sub(1).and_then(|index| frames.get(index));
    let upper = frames.get(to);
    let lo = lower.and_then(key);
    let hi = upper.and_then(key);
    let updates = if (lower.is_none() || lo.is_some())
        && (upper.is_none() || hi.is_some())
        && let Ok(index) = generate_key_between(lo, hi)
    {
        vec![(frame.id, index)]
    } else {
        frames.insert(to, frame);
        generate_n_keys_between(None, None, frames.len())
            .map_err(DocError::InvalidState)?
            .into_iter()
            .zip(frames)
            .map(|(index, frame)| (frame.id, index))
            .collect()
    };
    Ok(Some(updates))
}

fn write_frame_order(updates: Vec<(String, String)>, page: &mut PageDocSession) -> DocResult {
    page.structural_edit(0, |page| {
        for (id, index) in &updates {
            page.set_block_prop(
                id,
                "prop:presentationIndex",
                SessionValue::Any(Any::String(index.clone())),
                0,
            )?;
        }
        Ok(())
    })?;
    Ok(())
}
