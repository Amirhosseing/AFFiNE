//! Searchable, scrollable code-block language selector (`overlay.code_lang_picker`) wired to
//! `OverlayEvent::SetCodeLanguage`, plus capitalized display names (`"Rust"`, `"TypeScript"`, ...).

use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseButton, MouseDownEvent, ScrollDelta,
    ScrollEvent, SharedString, Window, div, prelude::*, px,
};

use crate::{
    block_flow::{CODE_PADDING, FlowRect},
    theme::{Palette, TYPOGRAPHY},
};

use super::{
    LinkBar, OverlayEvent, OverlayHost, OverlayScene, Overlays, POPOVER_BORDER,
    POPOVER_EDGE_MARGIN, Placement, Presence, TOOLBAR_RADIUS, emit, place, place_popover,
};

const VISIBLE_LANG_ROWS: usize = 8;

/// Canonical BlockSuite / Shiki language catalog `(wire_id, display_label)`.
pub const CODE_LANGUAGES: &[(&str, &str)] = &[
    ("", "Plain Text"),
    ("rust", "Rust"),
    ("typescript", "TypeScript"),
    ("javascript", "JavaScript"),
    ("python", "Python"),
    ("go", "Go"),
    ("java", "Java"),
    ("c", "C"),
    ("cpp", "C++"),
    ("csharp", "C#"),
    ("swift", "Swift"),
    ("kotlin", "Kotlin"),
    ("html", "HTML"),
    ("css", "CSS"),
    ("json", "JSON"),
    ("yaml", "YAML"),
    ("toml", "TOML"),
    ("sql", "SQL"),
    ("bash", "Bash"),
    ("markdown", "Markdown"),
    ("mermaid", "Mermaid"),
    ("typst", "Typst"),
    ("diff", "Diff"),
    ("graphql", "GraphQL"),
    ("docker", "Dockerfile"),
];

/// Format a wire `prop:language` value into its capitalized display name (`"rust"` -> `"Rust"`).
pub fn display_code_language(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("plain")
        || trimmed.eq_ignore_ascii_case("plain text")
    {
        return "Plain Text".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    for &(id, label) in CODE_LANGUAGES {
        if !id.is_empty() && id == lower {
            return label.to_string();
        }
    }
    match lower.as_str() {
        "ts" => "TypeScript".to_string(),
        "js" => "JavaScript".to_string(),
        "py" => "Python".to_string(),
        "cs" => "C#".to_string(),
        "yml" => "YAML".to_string(),
        "sh" | "shell" => "Bash".to_string(),
        "md" => "Markdown".to_string(),
        "dockerfile" => "Dockerfile".to_string(),
        _ => {
            let mut chars = trimmed.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "Plain Text".to_string(),
            }
        }
    }
}

/// Filter [`CODE_LANGUAGES`] by case-insensitive substring match against wire id or display label.
pub fn filter_code_languages(query: &str) -> Vec<(&'static str, &'static str)> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return CODE_LANGUAGES.to_vec();
    }
    CODE_LANGUAGES
        .iter()
        .copied()
        .filter(|(id, label)| {
            id.contains(needle.as_str()) || label.to_ascii_lowercase().contains(needle.as_str())
        })
        .collect()
}

/// Open state of the searchable code-block language picker.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeLangPicker {
    pub block_id: String,
    pub input: LinkBar,
    pub selected: usize,
    pub scroll_offset: usize,
    pub presence: Presence,
    pub rect: Option<FlowRect>,
}

impl CodeLangPicker {
    pub fn ensure_selected_visible(&mut self, total: usize) {
        if total == 0 {
            self.selected = 0;
            self.scroll_offset = 0;
            return;
        }
        self.selected = self.selected.min(total - 1);
        let max_scroll = total.saturating_sub(VISIBLE_LANG_ROWS);
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset + VISIBLE_LANG_ROWS {
            self.scroll_offset = self.selected + 1 - VISIBLE_LANG_ROWS;
        }
        self.scroll_offset = self.scroll_offset.min(max_scroll);
    }
}

impl Overlays {
    /// Active (non-closing) code language picker.
    pub fn code_lang_picker(&self) -> Option<&CodeLangPicker> {
        self.code_lang_picker
            .as_ref()
            .filter(|p| !p.presence.closing)
    }

    /// Mutable access to the open code language picker.
    pub fn code_lang_picker_mut(&mut self) -> Option<&mut CodeLangPicker> {
        self.code_lang_picker
            .as_mut()
            .filter(|p| !p.presence.closing)
    }

    /// Open (or toggle off if already open for `block_id`) the searchable code language picker.
    pub fn open_code_lang_picker(&mut self, block_id: String, current_lang: &str, now_ms: f64) {
        if self
            .code_lang_picker()
            .is_some_and(|p| p.block_id == block_id)
        {
            self.close_code_lang_picker(now_ms);
            return;
        }
        self.close_slash(now_ms);
        self.close_linked_doc(now_ms);
        self.close_link_field();
        self.close_equation_editor_at(now_ms);
        self.close_bookmark_prompt_at(now_ms);
        let presence = match self.code_lang_picker.take() {
            Some(prev) => prev.presence.reopened(now_ms),
            None => Presence::opening(now_ms),
        };
        let norm = match current_lang.trim().to_ascii_lowercase().as_str() {
            "plain" | "plain text" => String::new(),
            "dockerfile" => "docker".to_string(),
            other => other.to_string(),
        };
        let initial_idx = CODE_LANGUAGES
            .iter()
            .position(|(id, _)| *id == norm)
            .unwrap_or(0);
        let mut picker = CodeLangPicker {
            block_id,
            input: LinkBar::new(String::new()),
            selected: initial_idx,
            scroll_offset: 0,
            presence,
            rect: None,
        };
        picker.ensure_selected_visible(CODE_LANGUAGES.len());
        self.code_lang_picker = Some(picker);
    }

    /// Dismiss the code language picker with a fade-out transition.
    pub fn close_code_lang_picker(&mut self, now_ms: f64) -> bool {
        match self.code_lang_picker_mut() {
            Some(picker) => {
                picker.presence.close(now_ms);
                true
            }
            None => false,
        }
    }

    pub(super) fn render_code_lang_picker<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        now_ms: f64,
        _window: &mut Window,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        let picker = self.code_lang_picker.as_mut()?;
        picker.rect = None;
        let progress = picker.presence.progress(now_ms);
        if picker.presence.closing && progress <= 0.0 {
            return None;
        }
        let interactive = !picker.presence.closing;
        let progress = if interactive {
            progress.max(0.01)
        } else {
            progress
        };
        let block = scene.layout.block(&picker.block_id)?;
        let (_, pad_x) = CODE_PADDING;
        let anchor_world = FlowRect::new(block.x + pad_x, block.y + 8.0, 120.0, 22.0);
        if !scene.anchor_visible(&anchor_world) {
            return None;
        }
        let query = picker.input.text();
        let items = filter_code_languages(&query);
        picker.ensure_selected_visible(items.len());
        let max_rows = items.len().clamp(1, VISIBLE_LANG_ROWS);
        let row_h = 26.0_f32;
        let search_h = 28.0_f32;
        let pad = 6.0_f32;
        let width = 196.0_f32;
        let height =
            (2.0 * (pad + POPOVER_BORDER) + search_h + 6.0 + max_rows as f32 * row_h).round();
        let anchor = scene.world_to_screen(&anchor_world);
        let viewport = scene.popover_viewport();
        let placed = place_popover(
            anchor,
            (width, height),
            viewport,
            Placement::BelowStart,
            4.0,
            POPOVER_EDGE_MARGIN,
        );
        picker.rect = Some(placed.rect);

        let block_id = picker.block_id.clone();
        let selected_idx = picker.selected;
        let scroll_off = picker.scroll_offset;
        let hover_bg = palette.hover;
        let current_lang = scene
            .snapshot
            .block(&block_id)
            .and_then(|n| match &n.content {
                blocksuite_playground_doc::read::BlockContent::Code { language, .. } => {
                    let l = language.trim().to_ascii_lowercase();
                    Some(if l == "dockerfile" {
                        "docker".to_string()
                    } else if l == "plain" || l == "plain text" {
                        String::new()
                    } else {
                        l
                    })
                }
                _ => None,
            })
            .unwrap_or_default();

        let search_box = div()
            .flex_none()
            .w_full()
            .h(px(search_h))
            .px(px(8.0))
            .rounded(px(4.0))
            .bg(palette.background)
            .border_1()
            .border_color(palette.brand)
            .flex()
            .items_center()
            .text_size(px(TYPOGRAPHY.font_xs_px))
            .text_color(if query.is_empty() {
                palette.placeholder
            } else {
                palette.text_primary
            })
            .snapshot(
                "overlay.code_lang_picker.search",
                Some("overlay.code_lang_picker"),
            )
            .snapshot_focused(true)
            .snapshot_text(query.clone())
            .child(if query.is_empty() {
                "Search language...".to_string()
            } else {
                query
            });

        let mut list = div().flex().flex_col().overflow_hidden();
        for (idx, &(wire_id, label)) in items
            .iter()
            .enumerate()
            .skip(scroll_off)
            .take(VISIBLE_LANG_ROWS)
        {
            let is_current = current_lang == wire_id;
            let is_sel = idx == selected_idx;
            let bid = block_id.clone();
            let lang = wire_id.to_string();
            let mut row = div()
                .id(SharedString::from(format!("code-lang-row-{idx}")))
                .flex_none()
                .w_full()
                .h(px(row_h))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(if is_current {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if is_current {
                    palette.brand
                } else {
                    palette.text_primary
                })
                .when(is_sel, |el| el.bg(hover_bg))
                .snapshot(
                    SharedString::from(format!(
                        "overlay.code_lang_picker.item.{}",
                        if wire_id.is_empty() { "plain" } else { wire_id }
                    )),
                    Some("overlay.code_lang_picker"),
                )
                .snapshot_focused(is_current)
                .snapshot_text(label)
                .child(label);
            if interactive {
                row = row
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(emit(cx, move |_: &ClickEvent| {
                        OverlayEvent::SetCodeLanguage {
                            block_id: bid.clone(),
                            language: lang.clone(),
                        }
                    }));
            }
            list = list.child(row);
        }
        if items.is_empty() {
            list = list.child(
                div()
                    .h(px(row_h))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .text_size(px(TYPOGRAPHY.font_xs_px))
                    .text_color(palette.text_secondary)
                    .child("No matching language"),
            );
        }

        let mut root = place(placed.rect)
            .id("code-lang-picker")
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(pad))
            .rounded(px(TOOLBAR_RADIUS))
            .bg(palette.panel)
            .border_1()
            .border_color(palette.border)
            .shadow(
                palette
                    .theme
                    .shadows("--affine-overlay-panel-shadow")
                    .into(),
            )
            .opacity(progress)
            .snapshot("overlay.code_lang_picker", Some("root.canvas"))
            .snapshot_focused(interactive)
            .child(search_box)
            .child(list);
        if interactive {
            root = root
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(cx.listener(|view: &mut V, ev: &ScrollEvent, w, cx| {
                    cx.stop_propagation();
                    let dy = match ev.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y),
                        ScrollDelta::Lines(l) => l.y * 26.0,
                    };
                    if dy.abs() > 0.1 {
                        let rows = if dy < 0.0 { 1 } else { -1 };
                        view.dispatch_overlay(OverlayEvent::CodeLangPickerScroll(rows), w, cx);
                    }
                }))
                .on_mouse_down_out(emit(cx, |_: &MouseDownEvent| {
                    OverlayEvent::CloseCodeLangPicker
                }));
        }
        Some(root.into_any_element())
    }

    pub(super) fn handle_code_and_media_event(
        &mut self,
        event: &OverlayEvent,
        scene: Option<&OverlayScene<'_>>,
        now_ms: f64,
        effects: &mut super::OverlayEffects,
    ) {
        match event {
            OverlayEvent::OpenCodeLangPicker(block_id) => {
                let current_lang = scene
                    .and_then(|s| s.snapshot.block(block_id))
                    .and_then(|n| match &n.content {
                        blocksuite_playground_doc::read::BlockContent::Code {
                            language, ..
                        } => Some(language.as_str()),
                        _ => None,
                    })
                    .unwrap_or("");
                self.open_code_lang_picker(block_id.clone(), current_lang, now_ms);
                effects.redraw = true;
            }
            OverlayEvent::CodeLangPickerScroll(delta_rows) => {
                if let Some(picker) = self.code_lang_picker_mut() {
                    let total = filter_code_languages(&picker.input.text()).len();
                    let max_scroll = total.saturating_sub(VISIBLE_LANG_ROWS);
                    picker.scroll_offset = picker
                        .scroll_offset
                        .saturating_add_signed(*delta_rows)
                        .min(max_scroll);
                    effects.redraw = true;
                }
            }
            OverlayEvent::CloseCodeLangPicker => {
                effects.redraw = self.close_code_lang_picker(now_ms);
            }
            OverlayEvent::ToggleCodeLineNumber(block_id) => {
                let current = scene
                    .and_then(|s| s.snapshot.block(block_id))
                    .and_then(|n| n.props.get("prop:lineNumber").and_then(|v| v.as_bool()))
                    .unwrap_or(
                        scene.is_none_or(|s| s.form_factor != crate::block_flow::FormFactor::Phone),
                    );
                effects.edits.push(super::DocEdit::SetProp {
                    block_id: block_id.clone(),
                    key: "prop:lineNumber",
                    value: if current {
                        y_octo::Any::False
                    } else {
                        y_octo::Any::True
                    },
                });
                effects.redraw = true;
            }
            OverlayEvent::ToggleCodeCollapsed(block_id) => {
                let current = scene
                    .and_then(|s| s.snapshot.block(block_id))
                    .and_then(|n| n.props.get("prop:collapsed").and_then(|v| v.as_bool()))
                    .unwrap_or(false);
                effects.edits.push(super::DocEdit::SetProp {
                    block_id: block_id.clone(),
                    key: "prop:collapsed",
                    value: if current {
                        y_octo::Any::False
                    } else {
                        y_octo::Any::True
                    },
                });
                effects.redraw = true;
            }
            OverlayEvent::OpenImageLightbox(block_id) => {
                self.open_image_lightbox(block_id.clone(), now_ms);
                effects.redraw = true;
            }
            OverlayEvent::ImageLightboxZoom(delta) => {
                effects.redraw = self.set_image_lightbox_zoom(*delta);
            }
            OverlayEvent::ImageLightboxPan { dx, dy } => {
                effects.redraw = self.pan_image_lightbox(*dx, *dy);
            }
            OverlayEvent::CloseImageLightbox => {
                effects.redraw = self.close_image_lightbox(now_ms);
            }
            OverlayEvent::CalloutAction { block_id, action } => {
                self.handle_callout_action(block_id, action, effects);
            }
            OverlayEvent::CloseCalloutIconPicker => {
                effects.redraw = self.close_callout_icon_picker();
            }
            _ => {}
        }
    }

    pub(super) fn handle_code_lang_picker_key(
        &mut self,
        key: &str,
        now_ms: f64,
        effects: &mut super::OverlayEffects,
    ) -> bool {
        let Some(picker) = self.code_lang_picker_mut() else {
            return false;
        };
        let items = filter_code_languages(&picker.input.text());
        match key {
            "up" | "down" => {
                let len = items.len();
                if len > 0 {
                    let cur = picker.selected.min(len - 1);
                    picker.selected = if key == "down" {
                        (cur + 1) % len
                    } else {
                        (cur + len - 1) % len
                    };
                    picker.ensure_selected_visible(len);
                    effects.redraw = true;
                }
                effects.handled = true;
                true
            }
            "enter" => {
                if let Some(&(wire_id, _)) =
                    items.get(picker.selected.min(items.len().saturating_sub(1)))
                {
                    let block_id = picker.block_id.clone();
                    self.close_code_lang_picker(now_ms);
                    effects.edits.push(super::DocEdit::SetProp {
                        block_id,
                        key: "prop:language",
                        value: super::helpers::normalize_code_language(wire_id),
                    });
                } else {
                    self.close_code_lang_picker(now_ms);
                }
                effects.handled = true;
                effects.redraw = true;
                true
            }
            "escape" => {
                if picker.input.composing() {
                    picker.input.cancel_preedit();
                } else {
                    self.close_code_lang_picker(now_ms);
                }
                effects.handled = true;
                effects.redraw = true;
                true
            }
            _ => false,
        }
    }
}
