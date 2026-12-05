//! `Edit Description` popover of bookmark, card embed, and linked-doc cards (AFFiNE
//! `toggleEmbedCardEditModal`): a title field, a description field, `Reset` on a linked doc,
//! and `Save`. `Save` writes the trimmed title and description in one undo step and needs a
//! title. `Reset` clears the aliases of a linked doc. `Escape` and an outside press write
//! nothing.

use std::{cell::Cell, rc::Rc};

use ui::{
    AnyElement, ClickEvent, Context, FontWeight, MouseDownEvent, SharedString, Window, div,
    prelude::*, px,
};

use crate::{
    block_flow::FlowRect,
    theme::{Palette, TYPOGRAPHY},
};

use super::{
    BookmarkPrompt, BookmarkPromptKind, DocEdit, LinkBar, OverlayEffects, OverlayEvent,
    OverlayHost, OverlayScene, Overlays, POPOVER_EDGE_MARGIN, Placement, SingleLineInputSpec,
    chrome_border_color, chrome_panel_bg, emit, paint_single_line_input_inner_sized, place,
    place_popover,
};

use super::input_field::single_line_scroll_x;

const CARD_EDIT_WIDTH: f32 = 421.0;
const CARD_EDIT_PAD: f32 = 12.0;
const CARD_EDIT_FIELD_H: f32 = 28.0;
const CARD_EDIT_DESCRIPTION_H: f32 = 52.0;
const CARD_EDIT_BUTTON_H: f32 = 28.0;
const CARD_EDIT_OFFSET: f32 = 8.0;

/// The field of the card edit popover that takes text input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAliasField {
    Title,
    Description,
}

/// State of the card edit popover beside its title field ([`BookmarkPrompt::input`]).
#[derive(Clone, Debug, PartialEq)]
pub struct CardAliasEdit {
    pub description: LinkBar,
    pub focus: CardAliasField,
    /// The stored `(title, description)` properties, to skip a save that changes nothing.
    pub stored: (Option<String>, Option<String>),
    /// A linked doc card: its fields edit aliases of the document and `Reset` clears them.
    pub linked_doc: bool,
}

impl BookmarkPrompt {
    /// The field that takes text input: the description field of a card edit popover when it
    /// has focus, else the prompt input.
    pub fn active_input(&self) -> &LinkBar {
        match &self.kind {
            BookmarkPromptKind::CardAlias(edit) if edit.focus == CardAliasField::Description => {
                &edit.description
            }
            _ => &self.input,
        }
    }

    pub fn active_input_mut(&mut self) -> &mut LinkBar {
        match &mut self.kind {
            BookmarkPromptKind::CardAlias(edit) if edit.focus == CardAliasField::Description => {
                &mut edit.description
            }
            _ => &mut self.input,
        }
    }
}

impl Overlays {
    /// Open the card edit popover on `block_id` with the shown `title` and `description`.
    /// `stored` holds the block's own title and description properties.
    pub fn open_card_alias_prompt(
        &mut self,
        block_id: String,
        (title, description): (String, String),
        stored: (Option<String>, Option<String>),
        linked_doc: bool,
        now_ms: f64,
    ) {
        let mut description = LinkBar::new(description);
        let end = description.text().encode_utf16().count();
        description.input.select(end..end);
        let edit = CardAliasEdit {
            description,
            focus: CardAliasField::Title,
            stored,
            linked_doc,
        };
        self.open_single_line_prompt(block_id, BookmarkPromptKind::CardAlias(edit), title, now_ms);
        // The title opens selected, as AFFiNE selects the title input.
        if let Some(prompt) = self.bookmark_prompt_mut() {
            prompt.input.input.select_all();
        }
    }

    /// The open card edit popover, if any.
    pub fn card_alias_prompt(&self) -> Option<(&BookmarkPrompt, &CardAliasEdit)> {
        let prompt = self.bookmark_prompt()?;
        match &prompt.kind {
            BookmarkPromptKind::CardAlias(edit) => Some((prompt, edit)),
            _ => None,
        }
    }

    fn card_alias_edit_mut(&mut self) -> Option<&mut CardAliasEdit> {
        match &mut self.bookmark_prompt_mut()?.kind {
            BookmarkPromptKind::CardAlias(edit) => Some(edit),
            _ => None,
        }
    }

    /// Focus the clicked field and move its caret to the hit UTF-16 offset.
    pub(in crate::overlays) fn click_card_alias_field(
        &mut self,
        field: CardAliasField,
        offset: usize,
    ) -> bool {
        let Some(prompt) = self.bookmark_prompt_mut() else {
            return false;
        };
        let BookmarkPromptKind::CardAlias(edit) = &mut prompt.kind else {
            return false;
        };
        prompt.input.unmark();
        edit.description.unmark();
        edit.focus = field;
        prompt.active_input_mut().input.select(offset..offset);
        true
    }

    /// Move text input to the other field of the card edit popover (`Tab`).
    pub(in crate::overlays) fn toggle_card_alias_field(&mut self) -> bool {
        let Some(edit) = self.card_alias_edit_mut() else {
            return false;
        };
        edit.focus = match edit.focus {
            CardAliasField::Title => CardAliasField::Description,
            CardAliasField::Description => CardAliasField::Title,
        };
        true
    }

    /// `Save`: write the trimmed title and description. An empty title keeps the popover
    /// open and writes nothing. Returns `false` when the popover stays open.
    pub(in crate::overlays) fn save_card_alias(
        prompt: &BookmarkPrompt,
        edit: &CardAliasEdit,
        effects: &mut OverlayEffects,
    ) -> bool {
        let title = prompt.input.clone().into_committed_text().trim().to_owned();
        if title.is_empty() {
            return false;
        }
        let description = edit
            .description
            .clone()
            .into_committed_text()
            .trim()
            .to_owned();
        let next = (Some(title), Some(description));
        if next != edit.stored {
            effects.edits.push(DocEdit::SetCardAlias {
                block_id: prompt.block_id.clone(),
                title: next.0,
                description: next.1,
            });
        }
        true
    }

    /// `Reset`: clear the title and description aliases of a linked doc card.
    pub(in crate::overlays) fn reset_card_alias(
        &mut self,
        now_ms: f64,
        effects: &mut OverlayEffects,
    ) {
        let Some((prompt, edit)) = self.card_alias_prompt() else {
            return;
        };
        if !edit.linked_doc || edit.stored == (None, None) {
            return;
        }
        effects.edits.push(DocEdit::SetCardAlias {
            block_id: prompt.block_id.clone(),
            title: None,
            description: None,
        });
        self.close_bookmark_prompt_at(now_ms);
        effects.redraw = true;
    }

    /// Render the card edit popover above the card (below it when the card is near the top).
    pub(in crate::overlays) fn render_card_alias_prompt<V: OverlayHost>(
        &mut self,
        scene: &OverlayScene<'_>,
        palette: &Palette,
        now_ms: f64,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Option<AnyElement> {
        let prompt = self.bookmark.as_mut()?;
        prompt.rect = None;
        let progress = prompt.presence.progress(now_ms);
        if prompt.presence.closing && progress <= 0.0 {
            return None;
        }
        let interactive = !prompt.presence.closing;
        let progress = if interactive {
            progress.max(0.01)
        } else {
            progress
        };
        let anchor_world = scene.layout.block(&prompt.block_id).map(|b| b.rect())?;
        if !scene.page_viewport().intersects(&anchor_world) {
            return None;
        }
        let viewport = scene.popover_viewport();
        let width = CARD_EDIT_WIDTH
            .min(viewport.w - 2.0 * POPOVER_EDGE_MARGIN)
            .max(200.0)
            .floor();
        let height = 4.0 * CARD_EDIT_PAD
            + CARD_EDIT_FIELD_H
            + CARD_EDIT_DESCRIPTION_H
            + CARD_EDIT_BUTTON_H
            + 1.0;
        let placed = place_popover(
            scene.world_to_screen(&anchor_world),
            (width, height),
            viewport,
            Placement::AboveStart,
            CARD_EDIT_OFFSET,
            POPOVER_EDGE_MARGIN,
        );
        prompt.rect = Some(placed.rect);
        let field_w = width - 2.0 * CARD_EDIT_PAD - 1.0;
        let field_x = placed.rect.x + CARD_EDIT_PAD + 0.5;
        let title_y = placed.rect.y + CARD_EDIT_PAD + 0.5;
        let description_y = title_y + CARD_EDIT_FIELD_H + CARD_EDIT_PAD;
        prompt.input.bounds = Some(FlowRect::new(field_x, title_y, field_w, CARD_EDIT_FIELD_H));
        let BookmarkPromptKind::CardAlias(edit) = &mut prompt.kind else {
            return None;
        };
        edit.description.bounds = Some(FlowRect::new(
            field_x,
            description_y,
            field_w,
            CARD_EDIT_DESCRIPTION_H,
        ));
        let (title_ph, description_ph) = if edit.linked_doc {
            (
                "Add title alias",
                "Add description alias (empty to inherit document content)",
            )
        } else {
            ("Write a title", "Write a description...")
        };
        let can_save = !prompt.input.text().trim().is_empty();
        let can_reset = edit.linked_doc && edit.stored != (None, None);
        let fields = [
            (
                CardAliasField::Title,
                &prompt.input,
                title_ph,
                ui::snap_id!("overlay.embed_toolbar.card_edit_prompt.title"),
            ),
            (
                CardAliasField::Description,
                &edit.description,
                description_ph,
                ui::snap_id!("overlay.embed_toolbar.card_edit_prompt.description"),
            ),
        ]
        .map(|(field, bar, placeholder, snap)| {
            card_alias_field(
                field,
                bar,
                placeholder,
                snap,
                field_w,
                interactive && edit.focus == field,
                interactive,
                palette,
                window,
                cx,
            )
        });
        let mut actions = div()
            .flex()
            .child(div().flex_1())
            .items_center()
            .gap(px(8.0));
        if edit.linked_doc {
            actions = actions.child(card_alias_button(
                "card-edit-reset",
                ui::snap_id!("overlay.embed_toolbar.card_edit_prompt.reset"),
                "Reset",
                false,
                interactive && can_reset,
                OverlayEvent::CardAliasReset,
                palette,
                cx,
            ));
        }
        actions = actions.child(card_alias_button(
            "card-edit-save",
            ui::snap_id!("overlay.embed_toolbar.card_edit_prompt.save"),
            "Save",
            true,
            interactive && can_save,
            OverlayEvent::BookmarkApply,
            palette,
            cx,
        ));
        let [title, description] = fields;
        let mut root = place(placed.rect)
            .id("card-edit-prompt")
            .flex()
            .flex_col()
            .gap(px(CARD_EDIT_PAD))
            .p(px(CARD_EDIT_PAD))
            .rounded(px(4.0))
            .bg(chrome_panel_bg(palette))
            .border(px(0.5))
            .border_color(chrome_border_color(palette))
            .shadow(palette.theme.shadows("--affine-overlay-shadow").into())
            .opacity(progress)
            .snapshot(
                "overlay.embed_toolbar.card_edit_prompt",
                Some("root.canvas"),
            )
            .snapshot_focused(interactive)
            .child(title)
            .child(description)
            .child(actions);
        if interactive {
            root = root
                .occlude()
                .on_mouse_down(ui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(emit(cx, |_: &MouseDownEvent| {
                    OverlayEvent::CloseBookmarkPrompt
                }));
        }
        Some(root.into_any_element())
    }
}

#[allow(clippy::too_many_arguments)]
fn card_alias_field<V: OverlayHost>(
    field: CardAliasField,
    bar: &LinkBar,
    placeholder: &'static str,
    snap: ui::SnapshotId,
    width: f32,
    focused: bool,
    interactive: bool,
    palette: &Palette,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let shown: SharedString = bar.text().into();
    let field_height = match field {
        CardAliasField::Title => CARD_EDIT_FIELD_H,
        CardAliasField::Description => CARD_EDIT_DESCRIPTION_H,
    };
    let inner_height = field_height - 2.0;
    let empty = shown.is_empty();
    let caret_height = 16.0;
    let text_room = (width - 22.0).max(16.0);
    let input = paint_single_line_input_inner_sized(
        bar,
        &shown,
        SingleLineInputSpec {
            text_room,
            inner_height,
            caret_height,
            caret_top: ((inner_height - caret_height) * 0.5).round(),
            placeholder: "",
            focused,
        },
        TYPOGRAPHY.font_sm_px,
        palette,
        window,
    );
    let text_origin = Rc::new(Cell::new(px(0.0)));
    let mut inner = input.inner;
    if interactive {
        let text_origin = text_origin.clone();
        inner = inner.child(
            ui::canvas(
                move |bounds, _, _| text_origin.set(bounds.origin.x),
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        );
    }
    let border = if focused {
        palette.brand
    } else {
        palette.border
    };
    let mut el = div()
        .id(match field {
            CardAliasField::Title => "card-edit-title",
            CardAliasField::Description => "card-edit-description",
        })
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(field_height))
        .px(px(10.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .overflow_hidden()
        .text_size(px(TYPOGRAPHY.font_sm_px))
        .snapshot(snap, Some("overlay.embed_toolbar.card_edit_prompt"))
        .snapshot_focused(focused)
        .snapshot_text(shown)
        .child(inner)
        .when(empty, |field| {
            field.child(
                div()
                    .absolute()
                    .inset_0()
                    .px(px(11.0))
                    .flex()
                    .items_center()
                    .text_size(px(TYPOGRAPHY.font_xs_px))
                    .line_height(px(16.0))
                    .text_color(palette.text_secondary)
                    .child(div().w_full().child(placeholder)),
            )
        });
    if interactive {
        let line = input.line;
        let (selection, reversed) = bar.shown_selection();
        let caret = if reversed {
            selection.start
        } else {
            selection.end
        };
        let shown = bar.text();
        let caret_byte = crate::inline_input::utf16_to_byte(&shown, caret);
        let scroll = single_line_scroll_x(
            line.width().into(),
            line.x_for_index(caret_byte).into(),
            text_room,
        );
        el = el.cursor(ui::CursorStyle::IBeam).on_mouse_down(
            ui::MouseButton::Left,
            emit(cx, move |event: &MouseDownEvent| {
                let byte =
                    line.closest_index_for_x(event.position.x - text_origin.get() + px(scroll));
                let offset = shown[..byte].encode_utf16().count();
                OverlayEvent::CardAliasClick { field, offset }
            }),
        );
    }
    el.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn card_alias_button<V: OverlayHost>(
    id: &'static str,
    snap: ui::SnapshotId,
    label: &'static str,
    primary: bool,
    enabled: bool,
    event: OverlayEvent,
    palette: &Palette,
    cx: &mut Context<V>,
) -> AnyElement {
    let (bg, fg) = if primary {
        (palette.brand, palette.on_accent)
    } else {
        (palette.background, palette.text_primary)
    };
    let mut el = div()
        .id(id)
        .flex_none()
        .h(px(CARD_EDIT_BUTTON_H))
        .px(px(12.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(palette.border)
        .bg(bg)
        .flex()
        .items_center()
        .text_size(px(TYPOGRAPHY.font_xs_px))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .snapshot(snap, Some("overlay.embed_toolbar.card_edit_prompt"))
        .snapshot_text(label)
        .child(label);
    if enabled {
        let hover = bg.opacity(0.88);
        el = el
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(emit(cx, move |_: &ClickEvent| event.clone()));
    } else if primary {
        el = el.opacity(0.5);
    } else {
        el = el.text_color(palette.text_secondary.opacity(0.6));
    }
    el.into_any_element()
}
