//! Deterministic scheduler-clock hover controller (`500 ms` enter, `250 ms` leave, safe bridge)
//! and Page-mode hover affordance tracking for Image inner toolbars and Simple Tables.

use super::{HOVER_ENTER_DELAY_MS, HOVER_LEAVE_DELAY_MS};
use crate::{
    block_flow::{FlowKind, FlowRect, FormFactor},
    overlays::{OverlayScene, Overlays, TableHoverState},
};

/// Lifecycle phase of a scheduler-clock hover-triggered surface.
#[derive(Clone, Debug, PartialEq)]
pub enum HoverPhase<T> {
    Idle,
    Entering {
        target: T,
        since_ms: f64,
    },
    Open {
        target: T,
        opened_ms: f64,
    },
    Leaving {
        target: T,
        opened_ms: f64,
        leave_since_ms: f64,
    },
}

/// Pure scheduler-clock hover controller (`500 ms` enter, `250 ms` leave, safe bridge).
///
/// Drives the desktop Image inner toolbar.
#[derive(Clone, Debug, PartialEq)]
pub struct HoverController<T> {
    pub enter_delay_ms: f64,
    pub leave_delay_ms: f64,
    pub phase: HoverPhase<T>,
}

impl<T> Default for HoverController<T> {
    fn default() -> Self {
        Self::new(HOVER_ENTER_DELAY_MS, HOVER_LEAVE_DELAY_MS)
    }
}

impl<T> HoverController<T> {
    pub const fn new(enter_delay_ms: f64, leave_delay_ms: f64) -> Self {
        Self {
            enter_delay_ms,
            leave_delay_ms,
            phase: HoverPhase::Idle,
        }
    }

    /// Currently visible target (during `Open` or `Leaving` grace window).
    pub fn active_target(&self) -> Option<&T> {
        match &self.phase {
            HoverPhase::Open { target, .. } | HoverPhase::Leaving { target, .. } => Some(target),
            HoverPhase::Idle | HoverPhase::Entering { .. } => None,
        }
    }

    /// Pending target waiting for `enter_delay_ms`.
    pub fn entering_target(&self) -> Option<&T> {
        match &self.phase {
            HoverPhase::Entering { target, .. } => Some(target),
            _ => None,
        }
    }

    /// Next scheduler deadline (`ms`) when `tick` will transition state, if any.
    pub fn next_deadline_ms(&self) -> Option<f64> {
        match &self.phase {
            HoverPhase::Entering { since_ms, .. } => Some(since_ms + self.enter_delay_ms),
            HoverPhase::Leaving { leave_since_ms, .. } => {
                Some(leave_since_ms + self.leave_delay_ms)
            }
            HoverPhase::Idle | HoverPhase::Open { .. } => None,
        }
    }

    /// Immediately reset to `Idle`.
    pub fn reset(&mut self) -> bool {
        let was_idle = matches!(self.phase, HoverPhase::Idle);
        self.phase = HoverPhase::Idle;
        !was_idle
    }

    /// Pointer is hovering over the open floating surface or its safe bridge: cancel any pending leave.
    pub fn keep_open(&mut self) -> bool {
        if let HoverPhase::Leaving {
            target, opened_ms, ..
        } = std::mem::replace(&mut self.phase, HoverPhase::Idle)
        {
            self.phase = HoverPhase::Open { target, opened_ms };
            return true;
        }
        false
    }

    /// Pointer left both target and floating surface: begin the `leave_delay_ms` grace window.
    pub fn on_leave(&mut self, now_ms: f64) -> bool {
        match std::mem::replace(&mut self.phase, HoverPhase::Idle) {
            HoverPhase::Idle => false,
            HoverPhase::Entering { .. } => true,
            HoverPhase::Open { target, opened_ms } => {
                self.phase = HoverPhase::Leaving {
                    target,
                    opened_ms,
                    leave_since_ms: now_ms,
                };
                true
            }
            leaving @ HoverPhase::Leaving { .. } => {
                self.phase = leaving;
                false
            }
        }
    }

    /// Advance state machine at `now_ms`. Returns `true` if visibility changed.
    pub fn tick(&mut self, now_ms: f64) -> bool {
        match std::mem::replace(&mut self.phase, HoverPhase::Idle) {
            HoverPhase::Entering { target, since_ms } => {
                if now_ms >= since_ms + self.enter_delay_ms {
                    self.phase = HoverPhase::Open {
                        target,
                        opened_ms: now_ms,
                    };
                    true
                } else {
                    self.phase = HoverPhase::Entering { target, since_ms };
                    false
                }
            }
            HoverPhase::Leaving {
                target,
                opened_ms,
                leave_since_ms,
            } => {
                if now_ms >= leave_since_ms + self.leave_delay_ms {
                    self.phase = HoverPhase::Idle;
                    true
                } else {
                    self.phase = HoverPhase::Leaving {
                        target,
                        opened_ms,
                        leave_since_ms,
                    };
                    false
                }
            }
            other => {
                self.phase = other;
                false
            }
        }
    }
}

impl<T: PartialEq> HoverController<T> {
    /// Pointer entered or remains over `target`.
    pub fn on_hover(&mut self, target: T, now_ms: f64) -> bool {
        match &mut self.phase {
            HoverPhase::Open { target: cur, .. } if *cur == target => false,
            HoverPhase::Entering { target: cur, .. } if *cur == target => false,
            HoverPhase::Leaving {
                target: cur,
                opened_ms,
                ..
            } if *cur == target => {
                let opened = *opened_ms;
                self.phase = HoverPhase::Open {
                    target,
                    opened_ms: opened,
                };
                true
            }
            HoverPhase::Open { .. } | HoverPhase::Leaving { .. } => {
                self.phase = HoverPhase::Entering {
                    target,
                    since_ms: now_ms,
                };
                true
            }
            HoverPhase::Idle | HoverPhase::Entering { .. } => {
                self.phase = HoverPhase::Entering {
                    target,
                    since_ms: now_ms,
                };
                true
            }
        }
    }
}

/// True when `(x, y)` lies inside `surface`, `anchor`, or the safe corridor bridging them.
pub fn safe_bridge_contains(surface: FlowRect, anchor: FlowRect, x: f32, y: f32) -> bool {
    let pad = 10.0;
    let expanded = FlowRect::new(
        surface.x - pad,
        surface.y - pad,
        surface.w + 2.0 * pad,
        surface.h + 2.0 * pad,
    );
    if expanded.contains(x, y) || anchor.contains(x, y) {
        return true;
    }
    let bridge_top = anchor.y.min(surface.y) - 4.0;
    let bridge_bottom = anchor.bottom().max(surface.bottom()) + 4.0;
    let bridge_left = anchor.x.min(surface.x) - 4.0;
    let bridge_right = anchor.right().max(surface.right()) + 4.0;
    x >= bridge_left && x <= bridge_right && y >= bridge_top && y <= bridge_bottom
}

impl Overlays {
    /// Update the desktop 500 ms enter / 250 ms leave Image inner-toolbar hover controller
    /// and Simple Table hover state on pointer move.
    pub(crate) fn sync_hover_affordances(
        &mut self,
        scene: &OverlayScene<'_>,
        x: f32,
        y: f32,
        now_ms: f64,
    ) -> bool {
        let mut changed = false;
        let is_desktop = !scene.is_touch && scene.form_factor == FormFactor::Desktop;
        if !is_desktop || scene.page_readonly {
            return false;
        }
        if self
            .hovered_tooltip
            .as_ref()
            .is_some_and(|tip| !tip.anchor_screen.contains(x, y))
        {
            self.hovered_tooltip = None;
            changed = true;
        }
        let on_img_bar = self.image_toolbar_rect.is_some_and(|r| r.contains(x, y))
            || self.image_submenu_rect.is_some_and(|r| r.contains(x, y));
        if on_img_bar {
            changed |= self.image_hover.keep_open();
        } else {
            let (wx, wy) = scene.screen_to_world(x, y);
            let hit_img = scene.layout.blocks.iter().find_map(|b| {
                if b.body.kind != FlowKind::Image {
                    return None;
                }
                let local = b.body.image_box()?;
                let world = local.translated(b.x, b.y);
                world.contains(wx, wy).then(|| b.block_id.clone())
            });
            match hit_img {
                Some(bid) => changed |= self.image_hover.on_hover(bid, now_ms),
                None => changed |= self.image_hover.on_leave(now_ms),
            }
        }

        if self.table_hover.add_drag.is_none() {
            let (wx, wy) = scene.screen_to_world(x, y);
            let hit_table = scene.layout.blocks.iter().find_map(|b| {
                if b.body.kind != FlowKind::Table {
                    return None;
                }
                let r = b.rect();
                let expanded = FlowRect::new(r.x - 24.0, r.y - 22.0, r.w + 48.0, r.h + 44.0);
                if !expanded.contains(wx, wy) {
                    return None;
                }
                let scroll_x = self.code_scroll_x(&b.block_id);
                let lx = wx - b.x + scroll_x;
                let ly = wy - b.y;
                let cell = b
                    .body
                    .table_cells
                    .iter()
                    .find(|c| c.rect.contains(lx, ly))
                    .or_else(|| {
                        b.body.table_cells.iter().min_by(|a, c| {
                            let da = (a.rect.x + a.rect.w * 0.5 - lx)
                                .hypot(a.rect.y + a.rect.h * 0.5 - ly);
                            let dc = (c.rect.x + c.rect.w * 0.5 - lx)
                                .hypot(c.rect.y + c.rect.h * 0.5 - ly);
                            da.total_cmp(&dc)
                        })
                    });
                Some((
                    b.block_id.clone(),
                    cell.map(|c| c.row_id.clone()),
                    cell.map(|c| c.column_id.clone()),
                ))
            });
            match hit_table {
                Some((bid, rid, cid)) => {
                    if self.table_hover.block_id.as_deref() != Some(bid.as_str()) {
                        self.table_hover.hover_since_ms = now_ms;
                        changed = true;
                    }
                    if self.table_hover.row_id != rid || self.table_hover.column_id != cid {
                        changed = true;
                    }
                    let pointer = Some((x, y - scene.topbar_height));
                    changed |= self.table_hover.pointer != pointer;
                    self.table_hover.pointer = pointer;
                    self.table_hover.block_id = Some(bid);
                    self.table_hover.row_id = rid;
                    self.table_hover.column_id = cid;
                }
                None if self.table_hover.block_id.is_some() => {
                    self.table_hover = TableHoverState::default();
                    changed = true;
                }
                None => {}
            }
        }
        changed
    }
}
