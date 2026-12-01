use crate::PlaygroundView;
use blocksuite_editor::{
    block_flow::FlowLayout,
    database::{self, DatabasePopoverOverlay, layout_database_popover_overlay},
};
use blocksuite_playground_doc::read::BlockContent;
use ui::Window;
impl PlaygroundView {
    /// Compute the active screen-space [`DatabasePopoverOverlay`] (`ColumnMenu`, `SelectPicker`,
    /// or `ToolbarPanel`) if any writable database block currently has one open.
    pub(crate) fn database_popover_overlay(
        &self,
        layout: &FlowLayout,
        window: &Window,
    ) -> Option<(String, DatabasePopoverOverlay)> {
        let block_id = self.active_database_authoring_block()?;
        let ui_state = self.flow.database_state.state_for(&block_id);
        let block = layout.block(&block_id)?;
        let data =
            self.snapshot
                .as_ref()
                .and_then(|snap| match &snap.block(&block_id)?.content {
                    BlockContent::Database(db) => Some(db),
                    _ => None,
                })?;
        let (_, canvas_size) = self.canvas_rect(window);
        let topbar = self.topbar_height();
        let geom = self.current_page_geometry(f32::from(canvas_size.width));
        let paint_scroll_y =
            blocksuite_editor::scroll::snap_device_pixel(self.scroll_y, window.scale_factor());
        let block_screen_origin = (geom.column_x + block.x, topbar + block.y - paint_scroll_y);
        let scroll_x = block
            .body
            .code_scroll
            .map_or(0.0, |cs| self.overlays.code_scroll_x_for(&block_id, cs));
        let record_anchor = self.database_record_sheet.as_ref().and_then(|sheet| {
            if sheet.block_id != block_id {
                return None;
            }
            let slot = if ui_state.authoring.toolbar_panel
                == Some(database::ActiveToolbarPanel::NewProperty)
            {
                super::RecordSlot::AddProperty
            } else {
                let ed = ui_state.authoring.active_cell.as_ref()?;
                if ed.row_id != sheet.row_id {
                    return None;
                }
                super::RecordSlot::Field(&ed.column_id)
            };
            let rect = self.record_value_rect(slot, window)?;
            Some(database::DatabasePopoverAnchor {
                rect: rect.translated(-block_screen_origin.0, -block_screen_origin.1),
                scrolls_x: false,
            })
        });
        let anchor = record_anchor.or_else(|| self.flow.database_popover_anchor(&block_id));
        let overflow_tabs = self.flow.database_overflow_tabs(&block_id);
        let offset_at = self.utc_offset_resolver();
        let overlay = layout_database_popover_overlay(
            data,
            &ui_state,
            block_screen_origin,
            block.body.width,
            scroll_x,
            anchor,
            overflow_tabs,
            self.window_size,
            topbar,
            self.theme,
            window.layout_direction(),
            self.form_factor,
            self.is_database_write_readonly(),
            self.flow.database_state.clock_ms,
            &offset_at,
            &self.page_titles,
            window,
        )?;
        Some((block_id, overlay))
    }
}
