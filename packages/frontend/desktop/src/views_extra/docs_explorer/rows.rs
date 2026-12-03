use affine_store::directory::DocMode;
use ui::{
    AnyElement, App, BoxShadow, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, hsla, prelude::FluentBuilder as _, px,
    svg,
};
use ui_tokens::{ThemeMode, icons::MORE_HORIZONTAL};

use super::{Controls, DocAction, Menu};
use crate::{
    DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, EDGELESS_ICON_SVG,
    doc_store::DesktopDocMeta,
    theme_color, theme_tokens_for,
    views_extra::{
        display_time, resolve_tag_color,
        scroll::{DocRowKey, doc_identity},
        selection_icon, tag_chip,
    },
};

pub(super) fn doc_row(
    keys: &[DocRowKey],
    grid: bool,
    writable: bool,
    palette: DesktopPalette,
    controls: &Controls,
    app: &App,
) -> AnyElement {
    let shell = controls.shell.read(app);
    let store = &shell.state.store;
    let theme = shell.state.theme;
    let tag_color = |tag: &str| resolve_tag_color(tag, store, theme);
    let tag_label = |tag: &str| store.tag_label(tag);
    let state = controls.state.read(app);
    let mut cards = keys.iter().filter_map(|key| {
        let doc = &store.get_doc(&key.id)?.meta;
        Some(doc_item(
            doc,
            (&tag_label, &tag_color),
            grid,
            (
                state.selecting && writable,
                state.selected.contains(&doc.id),
            ),
            palette,
            theme,
            controls,
        ))
    });
    let Some(first) = cards.next() else {
        return div().into_any_element();
    };
    if grid {
        div()
            .flex()
            .w_full()
            .gap(px(12.0))
            .pb(px(12.0))
            .child(first)
            .child(
                cards
                    .next()
                    .unwrap_or_else(|| div().flex_1().into_any_element()),
            )
            .into_any_element()
    } else {
        first
    }
}

pub(super) fn empty(label: &'static str, palette: DesktopPalette) -> Div {
    div()
        .flex()
        .justify_center()
        .py(px(64.0))
        .text_color(palette.text_muted)
        .child(label)
}

fn doc_item(
    doc: &DesktopDocMeta,
    (tag_label, tag_color): (&impl Fn(&str) -> String, &impl Fn(&str) -> u32),
    grid: bool,
    (selecting, selected): (bool, bool),
    palette: DesktopPalette,
    theme: ThemeMode,
    controls: &Controls,
) -> AnyElement {
    let id = doc.id.clone();
    let menu_id = id.clone();
    let check_id = id.clone();
    let aux_id = id.clone();
    let identity = doc_identity(&id);
    let group: SharedString = format!("desktop.explorer.hover.{identity}").into();
    let icon = if doc.default_mode == DocMode::Edgeless {
        EDGELESS_ICON_SVG
    } else {
        DOC_ICON_SVG
    };
    let base = div()
        .id(("DesktopExplorerRow", identity))
        .snapshot(
            ui::snap_id!("desktop.list.doc.{id}"),
            Some("desktop.workbench"),
        )
        .group(group.clone())
        .min_w_0()
        .cursor_pointer();
    let mut base = if selecting {
        base.on_click(controls.change(move |state, _| {
            if !state.selected.remove(&check_id) {
                state.selected.insert(check_id.clone());
            }
        }))
    } else {
        base.on_click(controls.doc_action(vec![id.clone()], DocAction::Open))
    };
    base.interactivity()
        .on_aux_click(controls.open_popup(move || Menu::Row(aux_id.clone())));
    let more = div()
        .id(("DesktopExplorerMenu", identity))
        .snapshot(
            ui::snap_id!("desktop.explorer.doc_menu.{id}"),
            Some("desktop.workbench"),
        )
        .size(px(28.0))
        .flex_shrink(0.0)
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_pill))
        .group_hover(group, |mut style| {
            style.visibility = Some(ui::Visibility::Visible);
            style
        })
        .on_click(controls.open_popup(move || Menu::Row(menu_id.clone())))
        .child(
            svg()
                .data(MORE_HORIZONTAL.svg.as_bytes())
                .size(px(18.0))
                .text_color(palette.text_secondary),
        );
    let mut more = more;
    more.style().visibility = Some(ui::Visibility::Hidden);
    let title = if doc.title.is_empty() {
        "Untitled".to_string()
    } else {
        doc.title.clone()
    };
    let title_row = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_w_0()
        .when(selecting, |row| {
            row.child(selection_icon(selected, palette))
        })
        .child(
            svg()
                .data(icon)
                .size(px(18.0))
                .flex_shrink(0.0)
                .text_color(palette.text_secondary),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        );
    let tags = div().flex().flex_wrap().gap(px(4.0)).min_w_0().children(
        doc.tags
            .iter()
            .map(|tag| tag_chip(&tag_label(tag), tag_color(tag), palette)),
    );
    let timestamp = div()
        .flex_shrink(0.0)
        .text_size(px(12.0))
        .text_color(palette.text_muted)
        .child(display_time(Some(doc.updated_at_ms)));
    if grid {
        let tokens = theme_tokens_for(theme);
        let card_bg = theme_color(
            tokens,
            "--affine-v2-layer-background-mobile-secondary",
            tokens.background_secondary,
        );
        let (border, hover_border) = if selected {
            let primary = theme_color(
                tokens,
                "--affine-v2-layer-insideBorder-primaryBorder",
                tokens.primary,
            );
            (primary, primary)
        } else {
            (
                theme_color(
                    tokens,
                    "--affine-v2-layer-insideBorder-border",
                    tokens.border,
                ),
                theme_color(tokens, "--affine-v2-pagelist-hoverBorder", tokens.border),
            )
        };
        let shadow =
            BoxShadow::new(px(0.0), px(2.0), hsla(0.0, 0.0, 0.0, 0.05)).blur_radius(px(3.0));
        let hover_shadow =
            BoxShadow::new(px(0.0), px(4.0), hsla(0.0, 0.0, 0.0, 0.10)).blur_radius(px(6.0));
        base.flex()
            .flex_1()
            .flex_col()
            .min_h(px(148.0))
            .p(px(16.0))
            .gap(px(8.0))
            .rounded(px(12.0))
            .bg(card_bg)
            .border_1()
            .border_color(border)
            .shadow([shadow].into_iter().collect())
            .hover(move |style| {
                style
                    .border_color(hover_border)
                    .shadow([hover_shadow].into_iter().collect())
            })
            .child(title_row.child(more))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(palette.text_muted)
                    .child(doc.summary.clone()),
            )
            .child(tags)
            .child(timestamp)
    } else {
        base.flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .min_h(px(38.0))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .bg(if selected {
                palette.bg_active
            } else {
                ui::transparent_black()
            })
            .hover(move |style| style.bg(palette.hover_overlay))
            .child(title_row.flex_1().min_w(px(96.0)))
            .child(tags)
            .child(timestamp)
            .child(more)
    }
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use affine_store::workspace_db::{NavigationEdit, WorkspaceTag};
    use anyhow::{Context as _, Result};
    use ui::{
        AppContext, Application, Background, Bounds, HeadlessPlatform, WindowBounds, WindowOptions,
        point, px, size,
    };
    use ui_tokens::ThemeMode;

    use crate::{DesktopAppState, DesktopRoute, DesktopShellView, register_desktop_fonts};

    #[test]
    fn all_docs_list_and_grid_use_theme_tag_colors_and_keep_literal_rgb() -> Result<()> {
        for (mode, semantic) in [(ThemeMode::Light, 0xe1eeff), (ThemeMode::Dark, 0x084388)] {
            let mut state = DesktopAppState::seed_showcase(mode, "2026-12-02");
            let store = &mut state.store;
            for (id, color) in [
                ("semantic", "var(--affine-tag-blue)"),
                ("literal", "#D04796"),
            ] {
                store
                    .directory
                    .db_mut()
                    .edit_navigation(
                        &NavigationEdit::CreateTag(WorkspaceTag {
                            id: id.into(),
                            name: id.into(),
                            color: color.into(),
                        }),
                        1_764_300_950,
                    )?
                    .context("create the tag")?;
            }
            store.load_navigation();
            store
                .docs
                .get_mut("doc-sync")
                .context("get the showcase document")?
                .meta
                .tags
                .extend(["semantic".into(), "literal".into()]);
            store.touch_meta();
            state.navigate_active_pane(DesktopRoute::AllDocs);

            let platform = HeadlessPlatform::new(1440, 900, 1.0);
            let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
            let handle = app.update(|cx| {
                register_desktop_fonts(cx)?;
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1440.0), px(900.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
                )
            })?;
            let headless = platform
                .windows()
                .into_iter()
                .next()
                .context("get the window")?;

            for grid in [false, true] {
                headless.request_frame();
                let toggle = app.update(|cx| {
                    handle.update(cx, |_, window, _| {
                        let frame = window.frame_snapshot();
                        let row = &frame.elements["desktop.list.doc.doc-sync"].bounds;
                        assert!(if grid {
                            row.height >= 148.0
                        } else {
                            row.height < 148.0
                        });
                        for rgb in [semantic, 0xd04796] {
                            let color = Background::from(ui::rgb(rgb));
                            assert!(
                                window.rendered_scene().quads.iter().any(|quad| {
                                    let bounds = quad.bounds;
                                    bounds.size.width.0 == 6.0
                                        && bounds.size.height.0 == 6.0
                                        && bounds.origin.x.0 >= row.x
                                        && bounds.origin.x.0 < row.x + row.width
                                        && bounds.origin.y.0 >= row.y
                                        && bounds.origin.y.0 < row.y + row.height
                                        && quad.background == color
                                }),
                                "{mode:?}, grid={grid}: missing tag dot {rgb:06x}"
                            );
                        }
                        let bounds = &frame.elements["desktop.explorer.grid"].bounds;
                        point(
                            px(bounds.x + bounds.width / 2.0),
                            px(bounds.y + bounds.height / 2.0),
                        )
                    })
                })?;
                if !grid {
                    headless.simulate_click(toggle);
                }
            }
        }
        Ok(())
    }
}
