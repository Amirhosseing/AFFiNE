use blocksuite_playground_doc::read::BlockContent;
use ui::Keystroke;
use y_octo::Any;

use crate::block_flow::FlowRect;

use super::*;

/// Text a keystroke types, if it types any. `secondary` is the platform's command
/// modifier.
pub(super) fn typed_text(keystroke: &Keystroke, secondary: bool) -> Option<String> {
    let modifiers = &keystroke.modifiers;
    if secondary || modifiers.function {
        return None;
    }
    if let Some(text) = keystroke
        .key_char
        .as_ref()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
    {
        return Some(text.clone());
    }
    let mut chars = keystroke.key.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if !modifiers.alt => Some(if modifiers.shift {
            ch.to_uppercase().collect()
        } else {
            ch.to_string()
        }),
        _ => None,
    }
}

impl Overlays {
    pub(super) fn open_slash_mut(&mut self) -> Option<&mut SlashMenu> {
        self.slash.as_mut().filter(|menu| !menu.presence.closing)
    }

    /// Dismiss the slash menu. Returns whether one was open.
    pub fn close_slash(&mut self, now_ms: f64) -> bool {
        match self.open_slash_mut() {
            Some(menu) => {
                menu.presence.close(now_ms);
                true
            }
            None => false,
        }
    }

    /// The primary button went down on the page: the slash menu, linked-doc menu, the link
    /// field, context menu, and a block drag end.
    pub fn pointer_pressed(&mut self, now_ms: f64) {
        self.close_slash(now_ms);
        self.close_linked_doc(now_ms);
        self.close_link_popup(now_ms);
        self.close_context_menu(now_ms);
        self.close_block_menu(now_ms);
        self.close_link_field();
        self.close_equation_editor_at(now_ms);
        self.close_bookmark_prompt_at(now_ms);
        self.drag = None;
    }

    pub(super) fn open_slash(
        &mut self,
        block_id: String,
        utf16_offset: usize,
        anchor_world: Option<FlowRect>,
        in_document: bool,
        now_ms: f64,
    ) {
        let presence = match self.slash.take() {
            Some(menu) => menu.presence.reopened(now_ms),
            None => Presence::opening(now_ms),
        };
        self.slash = Some(SlashMenu {
            block_id,
            utf16_offset,
            query: String::new(),
            selected: 0,
            submenu_open: false,
            submenu_selected: 0,
            query_in_document: in_document,
            context: SlashContext::default(),
            hover_since_ms: now_ms,
            anchor_world,
            scroll: 0.0,
            reveal_selected: true,
            presence,
            rect: None,
            submenu_rect: None,
            preview_rect: None,
        });
    }

    /// Open the slash menu at a `/` the editor just typed into a block; the text after it
    /// is the filter.
    pub fn open_typed_slash(&mut self, block_id: String, slash_offset: usize, now_ms: f64) {
        self.open_slash(block_id, slash_offset, None, true, now_ms);
    }

    /// The `/` of the open menu now sits at `slash_offset` of its block, with `query` typed
    /// after it.
    pub fn set_typed_slash(&mut self, slash_offset: usize, query: String) {
        if let Some(menu) = self.open_slash_mut() {
            menu.utf16_offset = slash_offset;
        }
        self.set_slash_query(query, true);
    }

    /// Update the container context (`disableWhen` flags) of an open slash menu.
    pub fn set_slash_context(&mut self, context: SlashContext) {
        if let Some(menu) = self.open_slash_mut() {
            menu.context = context;
        }
    }

    /// Replace the open menu's filter.
    pub fn set_slash_query(&mut self, query: String, in_document: bool) -> bool {
        match self.open_slash_mut() {
            Some(menu) => {
                if menu.query != query || menu.query_in_document != in_document {
                    menu.query = query;
                    menu.query_in_document = in_document;
                    menu.selected = 0;
                    menu.submenu_open = false;
                    menu.submenu_selected = 0;
                    menu.reveal_selected = true;
                }
                true
            }
            None => false,
        }
    }

    /// Handle one event. `scene` is absent while no page is laid out; events that need the
    /// page are then dropped.
    pub fn handle(
        &mut self,
        event: OverlayEvent,
        scene: Option<&OverlayScene<'_>>,
        now_ms: f64,
    ) -> OverlayEffects {
        let mut effects = OverlayEffects::default();
        match event {
            OverlayEvent::PointerMoved { x, y, pressed } => {
                let Some(scene) = scene else {
                    return effects;
                };
                // The button was released where no release event reached the page.
                if !pressed && self.drag.take().is_some() {
                    effects.redraw = true;
                }
                if let Some(drag) = self.drag.as_mut() {
                    if !drag.moved
                        && let Some((sx, sy)) = drag.start_screen
                        && (x - sx).hypot(y - sy) >= DRAG_START_THRESHOLD_PX
                    {
                        drag.moved = true;
                        effects.redraw = true;
                    }
                    if drag.moved {
                        drag.pointer_screen = Some((x, y));
                        let (world_x, world_y) = scene.screen_to_world(x, y);
                        let slot =
                            resolve_tree_drop_target(scene, &drag.dragged_ids, world_x, world_y);
                        drag.slot = slot;
                        effects.redraw = true;
                    }
                } else {
                    // A pointer on an open popover does not reach the blocks under it.
                    let shielded = [
                        self.slash_menu().and_then(|menu| menu.rect),
                        self.slash_menu().and_then(|menu| menu.submenu_rect),
                        self.slash_menu().and_then(|menu| menu.preview_rect),
                        self.linked_doc_menu().and_then(|menu| menu.rect),
                        self.link_popup().and_then(|popup| popup.rect),
                        self.open_toolbar().and_then(|toolbar| toolbar.rect),
                        self.open_toolbar().and_then(|toolbar| toolbar.submenu_rect),
                        self.image_toolbar_rect,
                        self.equation_editor().and_then(|editor| editor.rect),
                        self.bookmark_prompt().and_then(|prompt| prompt.rect),
                        self.context_menu().and_then(|menu| menu.rect),
                        self.block_menu().and_then(|menu| menu.rect),
                        self.block_menu().and_then(|menu| menu.submenu_rect),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|rect| rect.contains(x, y));
                    let hovered = if shielded {
                        self.hovered.clone()
                    } else {
                        hover_block(scene, x, y)
                    };
                    let (world_x, world_y) = scene.screen_to_world(x, y);
                    let handle_hot = !shielded
                        && !scene.page_readonly
                        && hovered
                            .as_deref()
                            .and_then(|block_id| scene.layout.block(block_id))
                            .and_then(|block| {
                                drag_handle_rect(
                                    block,
                                    scene.geometry.column_x,
                                    scene.window.0,
                                    scene.direction,
                                    block.has_gutter_chevron,
                                )
                            })
                            .is_some_and(|handle| handle.contains(world_x, world_y));
                    if hovered != self.hovered || handle_hot != self.handle_hot {
                        self.hovered = hovered;
                        self.handle_hot = handle_hot;
                        effects.redraw = true;
                    }
                }
            }
            OverlayEvent::PointerUp => {
                if let Some(drag) = self.drag.take() {
                    if !drag.moved
                        && let Some(anchor) = drag.start_screen
                    {
                        if drag.menu_was_open_for_self
                            || self
                                .block_menu()
                                .is_some_and(|m| m.block_id == drag.block_id)
                        {
                            self.close_block_menu(now_ms);
                        } else {
                            let (can_up, can_down) = scene
                                .and_then(|s| s.snapshot.root.as_ref())
                                .and_then(|root| find_parent(root, &drag.block_id))
                                .map_or((false, false), |(parent, idx)| {
                                    let next_unit =
                                        blocksuite_playground_doc::read::slot_after_collapsed_heading(
                                            parent, idx,
                                        );
                                    (idx > 0, next_unit < parent.children.len())
                                });
                            let handle_screen_rect = scene.and_then(|s| {
                                let block = s.layout.block(&drag.block_id)?;
                                let world = drag_handle_rect(
                                    block,
                                    s.geometry.column_x,
                                    s.window.0,
                                    s.direction,
                                    block.has_gutter_chevron,
                                )?;
                                Some(s.world_to_screen(&world))
                            });
                            effects.select_block = Some(drag.block_id.clone());
                            self.open_block_menu(drag.block_id, anchor, can_up, can_down, now_ms);
                            if let Some(menu) = self.block_menu_mut() {
                                menu.handle_screen_rect = handle_screen_rect;
                            }
                        }
                    } else if let Some(slot) = drag.slot {
                        let noop = scene
                            .and_then(|s| s.snapshot.root.as_ref())
                            .is_some_and(|root| slot.is_noop_for(root, &drag.dragged_ids));
                        if !noop {
                            effects.edits.push(DocEdit::ReorderMany {
                                parent_id: slot.parent_id,
                                child_ids: drag.dragged_ids,
                                insert_index: slot.insert_index,
                            });
                        }
                    }
                    effects.redraw = true;
                }
            }
            OverlayEvent::OpenSlashMenu {
                block_id,
                utf16_offset,
                anchor,
            } => {
                let Some(scene) = scene else {
                    return effects;
                };
                if scene.layout.block(&block_id).is_none() {
                    return effects;
                }
                let anchor_world = anchor.map(|anchor| {
                    let (x, y) = scene.screen_to_world(anchor.x, anchor.y);
                    FlowRect::new(x, y, anchor.w, anchor.h)
                });
                let utf16_offset = utf16_offset.min(text_len(scene, &block_id));
                self.open_slash(block_id, utf16_offset, anchor_world, false, now_ms);
                effects.slash_preview_timer = true;
                effects.redraw = true;
            }
            OverlayEvent::SetSlashQuery { query, in_document } => {
                if self.set_slash_query(query, in_document) {
                    if let Some(menu) = self.open_slash_mut() {
                        menu.hover_since_ms = now_ms;
                    }
                    effects.slash_preview_timer = true;
                    effects.redraw = true;
                }
            }
            OverlayEvent::CloseSlashMenu => {
                effects.redraw = self.close_slash(now_ms);
            }
            OverlayEvent::SlashHover(index) => self.slash_hover(index, now_ms, &mut effects),
            OverlayEvent::SlashExecute(index) => {
                self.execute_slash(Some(index), now_ms, &mut effects);
            }
            OverlayEvent::SlashSubmenuHover(index) => {
                self.slash_submenu_hover(index, now_ms, &mut effects);
            }
            OverlayEvent::SlashSubmenuExecute(index) => {
                self.execute_slash_submenu(Some(index), now_ms, &mut effects);
            }
            OverlayEvent::SlashScroll(delta) => {
                if let Some(menu) = self.open_slash_mut() {
                    // Clamped to the list when the menu is laid out.
                    menu.scroll = (menu.scroll - delta).max(0.0);
                    effects.redraw = true;
                }
            }
            // The selection is the editor's; the view sets it there.
            OverlayEvent::SetSelection(_) => {}
            OverlayEvent::Format(action) => self.format(action, &mut effects),
            OverlayEvent::FormatTurnInto(command) => {
                self.close_toolbar_submenu();
                effects.edits.push(DocEdit::TurnInto(command));
                effects.redraw = true;
            }
            OverlayEvent::FormatTextColor(color) => {
                self.close_toolbar_submenu();
                effects.edits.push(DocEdit::ColorMark {
                    key: "color",
                    value: color.fg_css_var(),
                });
                effects.redraw = true;
            }
            OverlayEvent::FormatBgColor(color) => {
                self.close_toolbar_submenu();
                effects.edits.push(DocEdit::ColorMark {
                    key: "background",
                    value: color.bg_css_var(),
                });
                effects.redraw = true;
            }
            OverlayEvent::LinkApply => self.apply_link(false, &mut effects),
            OverlayEvent::LinkRemove => self.apply_link(true, &mut effects),
            OverlayEvent::Paste(text) => effects.redraw = self.link_insert(&text),
            OverlayEvent::ToggleChecked(block_id) => {
                if let Some(scene) = scene
                    && let Some(BlockContent::List { checked, .. }) =
                        scene.snapshot.block(&block_id).map(|node| &node.content)
                {
                    if !*checked {
                        self.todo_pulses.insert(
                            block_id.clone(),
                            EaseOut::with_duration(0.0, 1.0, now_ms, TODO_PULSE_MS),
                        );
                    } else {
                        self.todo_pulses.remove(&block_id);
                    }
                    effects.edits.push(DocEdit::SetProp {
                        block_id,
                        key: "prop:checked",
                        value: if *checked { Any::False } else { Any::True },
                    });
                    effects.redraw = true;
                }
            }
            OverlayEvent::ToggleCollapsed(block_id) => {
                let Some(scene) = scene else {
                    return effects;
                };
                let Some(node) = scene.snapshot.block(&block_id) else {
                    return effects;
                };
                let is_local_paragraph = matches!(
                    node.content,
                    BlockContent::Paragraph {
                        kind: blocksuite_playground_doc::schema::ParagraphType::Text
                            | blocksuite_playground_doc::schema::ParagraphType::Quote,
                        ..
                    }
                );
                if is_local_paragraph {
                    // Non-heading Paragraph/Quote collapse is stored strictly in local view state
                    // (zero CRDT `prop:collapsed` writeback) to prevent Web collaborative ping-pong.
                    if node.children.is_empty() {
                        return effects;
                    }
                    let collapsed = scene.local_collapsed.contains(&block_id);
                    let rest = |c: bool| if c { 0.0 } else { 1.0 };
                    let from = self
                        .chevrons
                        .get(&block_id)
                        .map_or(rest(collapsed), |motion| motion.value_at(now_ms));
                    self.chevrons.insert(
                        block_id.clone(),
                        EaseOut::new(from, rest(!collapsed), now_ms),
                    );
                    effects.toggle_local_collapse = Some(block_id);
                    effects.redraw = true;
                    return effects;
                }
                // A toggle without children shows no state to turn between.
                let (collapsed, animated) = match &node.content {
                    BlockContent::List { collapsed, .. } => (*collapsed, !node.children.is_empty()),
                    BlockContent::Paragraph { collapsed, .. } => (*collapsed, true),
                    _ => return effects,
                };
                if animated {
                    let rest = |collapsed: bool| if collapsed { 0.0 } else { 1.0 };
                    let from = self
                        .chevrons
                        .get(&block_id)
                        .map_or(rest(collapsed), |motion| motion.value_at(now_ms));
                    self.chevrons.insert(
                        block_id.clone(),
                        EaseOut::new(from, rest(!collapsed), now_ms),
                    );
                }
                effects.edits.push(DocEdit::SetProp {
                    block_id,
                    key: "prop:collapsed",
                    value: if collapsed { Any::False } else { Any::True },
                });
            }
            OverlayEvent::CopyCode(block_id) => {
                if let Some(scene) = scene
                    && let Some(BlockContent::Code { text, .. }) =
                        scene.snapshot.block(&block_id).map(|node| &node.content)
                {
                    self.copied_generation += 1;
                    self.copied = Some((block_id, self.copied_generation));
                    effects.clipboard = Some(text.clone());
                    effects.copied_timer = Some(self.copied_generation);
                    effects.redraw = true;
                }
            }
            OverlayEvent::ToggleCodeWrap(block_id) => {
                super::helpers::push_toggle_code_wrap(block_id, scene, &mut effects);
            }
            OverlayEvent::SetCodeLanguage { block_id, language } => {
                effects.edits.push(DocEdit::SetProp {
                    block_id,
                    key: "prop:language",
                    value: super::helpers::normalize_code_language(&language),
                });
                effects.redraw = true;
            }
            OverlayEvent::ToggleCodePreview(_) | OverlayEvent::ExternalEmbedInteract { .. } => {}
            OverlayEvent::DragStart(block_id) => {
                self.start_drag(block_id, Vec::new(), now_ms);
                effects.redraw = true;
            }
            OverlayEvent::DragHandlePress { block_id, anchor } => {
                self.start_drag_with_anchor(block_id, Vec::new(), Some(anchor), now_ms);
                effects.redraw = true;
            }
            OverlayEvent::BlockMenuToggleTurnInto => {
                if let Some(menu) = self.block_menu_mut() {
                    menu.turn_into_open = !menu.turn_into_open;
                    effects.redraw = true;
                }
            }
            OverlayEvent::CloseBlockMenu => {
                effects.redraw = self.close_block_menu(now_ms);
            }
            OverlayEvent::BlockMenuAction { block_id, action } => {
                self.close_block_menu(now_ms);
                effects.block_menu_action = Some((block_id, action));
                effects.redraw = true;
            }
            OverlayEvent::OpenEquationEditor { target, initial } => {
                self.open_equation_editor(target, initial, now_ms);
                effects.redraw = true;
            }
            OverlayEvent::EquationApply => self.apply_equation(now_ms, &mut effects),
            OverlayEvent::EquationClick { x, y, shift } => {
                if let Some(editor) = self.equation_editor_mut()
                    && editor.click_at(x, y, shift)
                {
                    effects.redraw = true;
                }
            }
            OverlayEvent::CloseEquationEditor => {
                if self.close_equation_editor_at(now_ms) {
                    effects.redraw = true;
                }
            }
            OverlayEvent::OpenBookmarkPrompt { block_id } => {
                self.open_bookmark_prompt(block_id.clone(), now_ms);
                effects.redraw = true;
            }
            OverlayEvent::OpenCaptionPrompt { block_id } => {
                self.open_caption_for_block(block_id, scene, now_ms);
                effects.redraw = true;
            }
            OverlayEvent::BookmarkApply => self.apply_bookmark(now_ms, &mut effects),
            OverlayEvent::CloseBookmarkPrompt => {
                if self.close_bookmark_prompt_at(now_ms) {
                    effects.redraw = true;
                }
            }
            OverlayEvent::KeyboardToolbarScroll(delta_x) => {
                if let Some(s) = scene
                    && self.scroll_keyboard_toolbar_strip(s, delta_x)
                {
                    effects.redraw = true;
                }
            }
            OverlayEvent::KeyboardToolbarPanelScroll(delta_y) => {
                if let Some(s) = scene
                    && self.scroll_active_keyboard_tool_panel(s, delta_y)
                {
                    effects.redraw = true;
                }
            }
            OverlayEvent::LinkedDocScroll(delta) => {
                if let Some(menu) = self.linked_doc_menu_mut() {
                    menu.scroll = (menu.scroll - delta).max(0.0);
                    effects.redraw = true;
                }
            }
            OverlayEvent::CloseLinkPopup => {
                effects.redraw = self.close_link_popup(now_ms);
            }
            OverlayEvent::CloseContextMenu => {
                effects.redraw = self.close_context_menu(now_ms);
            }
            OverlayEvent::OpenLinkedDocMenu { .. }
            | OverlayEvent::SetLinkedDocQuery(_)
            | OverlayEvent::LinkedDocHover(_)
            | OverlayEvent::LinkedDocSelect(_)
            | OverlayEvent::LinkedDocExpandMore
            | OverlayEvent::CloseLinkedDocMenu
            | OverlayEvent::CreateLinkedDoc { .. }
            | OverlayEvent::LinkPopupAction(_)
            | OverlayEvent::KeyboardToolbar(_)
            | OverlayEvent::InsertImageBytes { .. }
            | OverlayEvent::InsertAttachmentBytes { .. }
            | OverlayEvent::SelectImageBlock(_)
            | OverlayEvent::ImageResizeStart { .. }
            | OverlayEvent::ImageToolbarAction { .. }
            | OverlayEvent::FocusTableCell { .. }
            | OverlayEvent::TableCellMouseDown { .. }
            | OverlayEvent::AttachmentPdfPage { .. }
            | OverlayEvent::OpenEmbedDoc { .. }
            | OverlayEvent::JumpToSurfaceRef { .. }
            | OverlayEvent::LongPressWord { .. }
            | OverlayEvent::OpenContextMenu { .. }
            | OverlayEvent::ContextMenuAction(_) => {}
        }
        effects
    }

    /// A key went down in the editor. The link field, while open, takes every key but the
    /// ones that type text, which reach it through the input handler; the slash menu takes
    /// its navigation keys, and the filter keys as well when the filter is its own rather
    /// than text in the document. `secondary` is the platform's command modifier.
    pub fn key_down(
        &mut self,
        keystroke: &Keystroke,
        secondary: bool,
        now_ms: f64,
    ) -> OverlayEffects {
        let mut effects = OverlayEffects::default();
        let key = keystroke.key.as_str();
        let shift = keystroke.modifiers.shift;

        if key == "escape" && self.drag.take().is_some() {
            effects.handled = true;
            effects.redraw = true;
            return effects;
        }

        if let Some((close, action)) = self
            .block_menu
            .as_mut()
            .and_then(|menu| menu.handle_key(key))
        {
            if close {
                self.close_block_menu(now_ms);
            }
            effects.block_menu_action = action;
            effects.handled = true;
            effects.redraw = true;
            return effects;
        }

        if let Some((close, action)) = self
            .context_menu
            .as_mut()
            .and_then(|menu| menu.handle_key(key))
        {
            if close {
                self.close_context_menu(now_ms);
            }
            effects.context_menu_action = action;
            effects.handled = true;
            effects.redraw = true;
            return effects;
        }

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum ActiveFieldKind {
            Equation,
            Bookmark,
            Link,
        }
        let active_kind = if self.equation_editor().is_some() {
            Some(ActiveFieldKind::Equation)
        } else if self.bookmark_prompt().is_some() {
            Some(ActiveFieldKind::Bookmark)
        } else if self.link_field().is_some() {
            Some(ActiveFieldKind::Link)
        } else {
            None
        };
        if let Some(field_kind) = active_kind {
            if self.active_text_field().is_some_and(LinkBar::composing) {
                if key == "escape"
                    && let Some(field) = self.active_text_field_mut()
                {
                    field.mark(None, "", None);
                    effects.handled = true;
                    effects.redraw = true;
                }
                return effects;
            }
            effects.handled = true;
            effects.redraw = true;
            match key {
                "enter" => match field_kind {
                    ActiveFieldKind::Equation => {
                        if shift {
                            if let Some(field) = self.active_text_field_mut() {
                                field.replace(None, "\n");
                            }
                        } else {
                            self.apply_equation(now_ms, &mut effects);
                        }
                    }
                    ActiveFieldKind::Bookmark => self.apply_bookmark(now_ms, &mut effects),
                    ActiveFieldKind::Link => self.apply_link(false, &mut effects),
                },
                "up" | "down" if field_kind == ActiveFieldKind::Equation && !secondary => {
                    if let Some(editor) = self.equation_editor_mut() {
                        editor.move_vertical_line(key == "down", shift);
                    }
                }
                "escape" => match field_kind {
                    ActiveFieldKind::Equation => {
                        self.close_equation_editor_at(now_ms);
                    }
                    ActiveFieldKind::Bookmark => {
                        self.close_bookmark_prompt_at(now_ms);
                    }
                    ActiveFieldKind::Link => {
                        self.close_link_field();
                    }
                },
                "v" if secondary => effects.paste = true,
                "c" | "x" if secondary => {
                    if let Some(field) = self.active_text_field_mut()
                        && !field.input.selection.is_empty()
                    {
                        effects.clipboard = Some(field.selected_text().to_string());
                        if key == "x" {
                            field.replace(None, "");
                        }
                    }
                }
                _ => {
                    if let Some(field) = self.active_text_field_mut()
                        && !field.key(key, shift, secondary)
                        && typed_text(keystroke, secondary).is_some()
                    {
                        effects.handled = false;
                        effects.redraw = false;
                    }
                }
            }
            return effects;
        }

        if key == "escape" && self.close_toolbar_submenu() {
            effects.handled = true;
            effects.redraw = true;
            return effects;
        }

        if key == "escape" && self.close_link_popup(now_ms) {
            effects.handled = true;
            effects.redraw = true;
            return effects;
        }

        self.slash_key_down(keystroke, secondary, now_ms, &mut effects);
        effects
    }

    /// Drop state that no longer matches the page, and finished transitions.
    pub(super) fn reconcile(&mut self, scene: &OverlayScene<'_>, now_ms: f64) {
        let layout = scene.layout;
        self.chevrons.retain(|block_id, motion| {
            !motion.is_finished(now_ms) && layout.block(block_id).is_some()
        });
        self.todo_pulses.retain(|block_id, motion| {
            !motion.is_finished(now_ms) && layout.block(block_id).is_some()
        });
        self.code_scroll.retain(|block_id, scroll| {
            match layout
                .block(block_id)
                .and_then(|block| block.body.code_scroll)
            {
                Some(code) => {
                    *scroll = scroll.clamp(0.0, code.max_x);
                    (*scroll - code.initial_x).abs() > f32::EPSILON
                }
                None => false,
            }
        });
        if self
            .hovered
            .as_ref()
            .is_some_and(|block_id| layout.block(block_id).is_none())
        {
            self.hovered = None;
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| layout.block(&drag.block_id).is_none())
        {
            self.drag = None;
        }
        if self
            .copied
            .as_ref()
            .is_some_and(|(block_id, _)| layout.block(block_id).is_none())
        {
            self.copied = None;
        }
        if self.slash.as_ref().is_some_and(|menu| {
            menu.presence.gone(now_ms) || layout.block(&menu.block_id).is_none()
        }) {
            self.slash = None;
        }
        if self.linked_doc.as_ref().is_some_and(|menu| {
            menu.presence.gone(now_ms) || layout.block(&menu.block_id).is_none()
        }) {
            self.linked_doc = None;
        }
        if self.link_popup.as_ref().is_some_and(|popup| {
            popup.presence.gone(now_ms) || layout.block(popup.target.block_id()).is_none()
        }) {
            self.link_popup = None;
        }
        self.sync_toolbar(scene.selection, now_ms);
        if self
            .toolbar
            .as_ref()
            .is_some_and(|toolbar| toolbar.presence.gone(now_ms))
        {
            self.toolbar = None;
        }
        if self.equation.as_ref().is_some_and(|editor| {
            editor.presence.gone(now_ms) || layout.block(editor.target.block_id()).is_none()
        }) {
            self.equation = None;
        }
        if self.bookmark.as_ref().is_some_and(|prompt| {
            prompt.presence.gone(now_ms) || layout.block(&prompt.block_id).is_none()
        }) {
            self.bookmark = None;
        }
        if self
            .context_menu
            .as_ref()
            .is_some_and(|menu| menu.presence.gone(now_ms))
        {
            self.context_menu = None;
        }
        if self.block_menu.as_ref().is_some_and(|menu| {
            menu.presence.gone(now_ms) || layout.block(&menu.block_id).is_none()
        }) {
            self.block_menu = None;
        }
    }
}
