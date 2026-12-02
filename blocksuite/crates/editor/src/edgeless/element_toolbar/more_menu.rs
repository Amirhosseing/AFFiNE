//! Right-side `⋮ More` dropdown menu for `chrome.edgeless_element_toolbar`
//! (BlockSuite `0.27.5` `misc.ts` / `more.ts`: 30 px rows, 176 px min width, 4-level z-order,
//! Copy / Duplicate / Reload / Info, and hover-only destructive red Delete).

use ui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, MouseButton, SharedString, canvas, div,
    prelude::*, px,
};

use crate::{
    block_flow::FlowRect,
    overlays::{Placement, place_popover},
    theme::{IconPaint, Palette, PlaygroundTheme, TYPOGRAPHY},
};

use super::{
    EDGELESS_VIEWPORT_ID, EdgelessElementAction, EdgelessElementToolbarHost, ElementToolbarSummary,
    SurfaceBlockKind,
    widgets::{isolate_floating_chrome, paint_group_action_icon, toolbar_chrome_tokens},
};

const MENU_MIN_W: f32 = 220.0;
const ROW_H: f32 = 30.0;
const MENU_PAD: f32 = 6.0;
const ROW_GAP: f32 = 2.0;
const SEP_H: f32 = 9.0;

#[cfg(target_os = "macos")]
const COPY_SHORTCUT: &str = "⌘C";
#[cfg(not(target_os = "macos"))]
const COPY_SHORTCUT: &str = "Ctrl+C";

#[cfg(target_os = "macos")]
const DUPLICATE_SHORTCUT: &str = "⌘D";
#[cfg(not(target_os = "macos"))]
const DUPLICATE_SHORTCUT: &str = "Ctrl+D";

#[cfg(target_os = "macos")]
const DELETE_SHORTCUT: &str = "⌫";
#[cfg(not(target_os = "macos"))]
const DELETE_SHORTCUT: &str = "Del";

struct MoreMenuItem {
    id: &'static str,
    label: &'static str,
    icon: &'static str,
    shortcut: Option<&'static str>,
    action: EdgelessElementAction,
    destructive: bool,
}

fn menu_separator(border_col: Hsla) -> ui::Div {
    div()
        .w_full()
        .flex_none()
        .h(px(SEP_H))
        .flex()
        .items_center()
        .child(div().w_full().h(px(0.5)).bg(border_col))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_more_menu<V: EdgelessElementToolbarHost>(
    summary: &ElementToolbarSummary,
    trigger_rect: FlowRect,
    viewport_width: f32,
    viewport_height: f32,
    palette: &Palette,
    theme: PlaygroundTheme,
    cx: &mut Context<V>,
) -> (AnyElement, FlowRect) {
    let (panel_bg, border_col, shadows) = toolbar_chrome_tokens(palette, theme);
    let hover_bg = palette.hover;
    let danger_fg = theme
        .css_color("--affine-error-color")
        .unwrap_or(palette.text_primary);
    let danger_bg = theme
        .css_color("--affine-background-error-color")
        .unwrap_or(danger_fg.opacity(0.12));

    let mut sections: Vec<Vec<MoreMenuItem>> = Vec::new();

    let mut selection_section = Vec::new();
    if summary.can_frame_section {
        selection_section.push(MoreMenuItem {
            id: "frame_section",
            label: "Frame section",
            icon: "FrameIcon",
            shortcut: None,
            action: EdgelessElementAction::WrapInFrame,
            destructive: false,
        });
    }
    if summary.can_group_section {
        selection_section.push(MoreMenuItem {
            id: "group_section",
            label: "Group section",
            icon: "",
            shortcut: None,
            action: EdgelessElementAction::GroupSection,
            destructive: false,
        });
    }
    if summary.has_group_actions || summary.has_frame_actions {
        selection_section.push(MoreMenuItem {
            id: "ungroup",
            label: "Ungroup",
            icon: "",
            shortcut: None,
            action: EdgelessElementAction::Ungroup,
            destructive: false,
        });
    }
    selection_section.push(MoreMenuItem {
        id: "lock",
        label: "Lock",
        icon: "LockIcon",
        shortcut: None,
        action: EdgelessElementAction::ToggleLock,
        destructive: false,
    });
    sections.push(selection_section);

    if summary.has_frame_actions {
        sections.push(vec![MoreMenuItem {
            id: "insert_page",
            label: "Insert into Page",
            icon: "PageIcon",
            shortcut: None,
            action: EdgelessElementAction::InsertFrameIntoPage,
            destructive: false,
        }]);
    } else if summary.has_group_actions {
        sections.push(vec![MoreMenuItem {
            id: "insert_group_page",
            label: "Insert into Page",
            icon: "PageIcon",
            shortcut: None,
            action: EdgelessElementAction::InsertGroupIntoPage,
            destructive: false,
        }]);
    }

    sections.push(vec![
        MoreMenuItem {
            id: "bring_to_front",
            label: "Bring to front",
            icon: "ArrowUpBigTopIcon",
            shortcut: None,
            action: EdgelessElementAction::BringToFront,
            destructive: false,
        },
        MoreMenuItem {
            id: "bring_forward",
            label: "Bring forward",
            icon: "ArrowUpBigIcon",
            shortcut: None,
            action: EdgelessElementAction::BringForward,
            destructive: false,
        },
        MoreMenuItem {
            id: "send_backward",
            label: "Send backward",
            icon: "ArrowDownBigIcon",
            shortcut: None,
            action: EdgelessElementAction::SendBackward,
            destructive: false,
        },
        MoreMenuItem {
            id: "send_to_back",
            label: "Send to back",
            icon: "ArrowDownBigBottomIcon",
            shortcut: None,
            action: EdgelessElementAction::SendToBack,
            destructive: false,
        },
    ]);

    let mut clip_section = vec![
        MoreMenuItem {
            id: "copy",
            label: "Copy",
            icon: "CopyIcon",
            shortcut: Some(COPY_SHORTCUT),
            action: EdgelessElementAction::Copy,
            destructive: false,
        },
        MoreMenuItem {
            id: "duplicate",
            label: "Duplicate",
            icon: "DuplicateIcon",
            shortcut: Some(DUPLICATE_SHORTCUT),
            action: EdgelessElementAction::Duplicate,
            destructive: false,
        },
    ];
    clip_section.push(MoreMenuItem {
        id: "copy_element_link",
        label: "Copy link to element",
        icon: "LinkIcon",
        shortcut: None,
        action: EdgelessElementAction::CopyElementLink,
        destructive: false,
    });
    if summary.can_copy_markdown {
        clip_section.push(MoreMenuItem {
            id: "copy_as_markdown",
            label: "Copy as Markdown",
            icon: "TextIcon",
            shortcut: None,
            action: EdgelessElementAction::CopyAsMarkdown,
            destructive: false,
        });
    }
    if let Some(sb) = &summary.surface_block {
        if matches!(
            sb.kind,
            SurfaceBlockKind::Bookmark
                | SurfaceBlockKind::EmbedLinkedDoc
                | SurfaceBlockKind::EmbedSyncedDoc
                | SurfaceBlockKind::ExternalEmbed
        ) {
            clip_section.push(MoreMenuItem {
                id: "reload",
                label: "Reload",
                icon: "RedoIcon",
                shortcut: None,
                action: EdgelessElementAction::MediaReload,
                destructive: false,
            });
        }
        clip_section.push(MoreMenuItem {
            id: "info",
            label: "Info",
            icon: "InformationIcon",
            shortcut: None,
            action: EdgelessElementAction::MediaInfo,
            destructive: false,
        });
    }
    sections.push(clip_section);

    sections.push(vec![MoreMenuItem {
        id: "delete",
        label: "Delete",
        icon: "DeleteIcon",
        shortcut: Some(DELETE_SHORTCUT),
        action: EdgelessElementAction::Delete,
        destructive: true,
    }]);

    let total_rows: usize = sections.iter().map(Vec::len).sum();
    let sep_count = sections.len().saturating_sub(1);
    let menu_h = total_rows as f32 * ROW_H
        + (total_rows + sep_count).saturating_sub(1) as f32 * ROW_GAP
        + sep_count as f32 * SEP_H
        + 2.0 * MENU_PAD
        + 1.0;

    let max_height = (viewport_height - 16.0).max(ROW_H);
    let scroll = menu_h > max_height;
    let menu_h = menu_h.min(max_height);
    let vp_rect = FlowRect::new(0.0, 0.0, viewport_width, viewport_height);
    let placed = place_popover(
        trigger_rect,
        (MENU_MIN_W, menu_h),
        vp_rect,
        Placement::BelowStart,
        8.0,
        10.0,
    );

    let mut menu = isolate_floating_chrome(
        div()
            .absolute()
            .left(px(placed.rect.x))
            .top(px(placed.rect.y))
            .w(px(MENU_MIN_W))
            .h(px(menu_h))
            .p(px(MENU_PAD))
            .rounded(px(8.0))
            .bg(panel_bg)
            .border(px(0.5))
            .border_color(border_col)
            .flex()
            .flex_col()
            .gap(px(ROW_GAP)),
    )
    .id("el-tb-more-menu")
    .when(scroll, |mut menu| {
        menu.style().overflow.y = Some(ui::Overflow::Scroll);
        menu
    })
    .snapshot(
        "chrome.edgeless_element_toolbar.more_menu",
        Some(EDGELESS_VIEWPORT_ID),
    );

    for (sec_idx, section) in sections.into_iter().enumerate() {
        if sec_idx > 0 {
            menu = menu.child(menu_separator(border_col));
        }
        for item in section {
            let icon_col = palette.icon;
            let text_col = palette.text_primary;
            let action = item.action.clone();
            let icon_name = item.icon;
            let destructive = item.destructive;
            let mut row = div()
                .id(SharedString::from(format!("el-tb-more-{}", item.id)))
                .w_full()
                .flex_none()
                .h(px(ROW_H))
                .px(px(8.0))
                .rounded(px(4.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(TYPOGRAPHY.font_xs_px))
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_col)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.edgeless_element_action(action.clone(), window, cx);
                }))
                .snapshot(
                    format_args!("chrome.edgeless_element_toolbar.more.{}", item.id),
                    Some("chrome.edgeless_element_toolbar.more_menu"),
                )
                .snapshot_text(item.label)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            if !paint_group_action_icon(&item.action, bounds, icon_col, window) {
                                IconPaint::named(icon_name).paint(bounds, icon_col, window, cx);
                            }
                        },
                    )
                    .w(px(18.0))
                    .h(px(18.0)),
                )
                .child(div().flex_1().child(item.label))
                .when_some(item.shortcut, |row, sc| {
                    row.child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(palette.text_secondary)
                            .child(sc),
                    )
                });
            if destructive {
                row = row.hover(move |s| s.bg(danger_bg).text_color(danger_fg));
            } else {
                row = row.hover(move |s| s.bg(hover_bg));
            }
            menu = menu.child(row);
        }
    }

    if !shadows.is_empty() {
        menu = menu.shadow(shadows.into());
    }
    (menu.into_any_element(), placed.rect)
}
