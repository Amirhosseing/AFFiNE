use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

use blocksuite_editor::{
    database::format_database_created_time,
    inline_input::{Utf16ImeBuffer, utf16_to_byte},
    match_exact_substring_utf16,
};
use ui::{
    App, Context, CursorStyle, ElementId, FocusHandle, FontWeight, HighlightStyle,
    InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, StyledText, Window, div, px, svg,
};
use ui_tokens::FONT_SANS;

use crate::{
    COLLECTION_ICON_SVG, DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, EDGELESS_ICON_SVG,
    JOURNAL_ICON_SVG, PLUS_ICON_SVG, SIDEBAR_TOGGLE_SVG, SPLIT_ICON_SVG, TAG_ICON_SVG,
    doc_store::DesktopDocStore,
    rgba_to_hsla,
    workbench::{DesktopShellView, search_input_handler},
};

use super::{
    INPUT_HEIGHT, LIST_PAD, QuickCommandId, QuickSearchItem, QuickSearchState, RESULT_ROW,
    SECTION_HEADER, list_height, modal_top, row_ends,
};

/// Render the desktop command palette.
pub(crate) fn render_quick_search_modal(
    _qs: &QuickSearchState,
    _store: &DesktopDocStore,
    focus: &FocusHandle,
    input: &Utf16ImeBuffer,
    (width, height): (f32, f32),
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    ui::ViewElement::new(QuickSearchModal {
        width,
        height,
        focus: focus.clone(),
        input: input.clone(),
        palette,
        shell: cx.entity(),
    })
}

struct QuickSearchModal {
    width: f32,
    height: f32,
    focus: FocusHandle,
    input: Utf16ImeBuffer,
    palette: DesktopPalette,
    shell: ui::Entity<DesktopShellView>,
}

impl RenderOnce for QuickSearchModal {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let state = self.shell.read(app).state();
        let qs = &state.quick_search;
        let store = &state.store;
        let items = qs.items_with_split(store, &state.split);
        let palette = self.palette;
        let mode = state.theme;
        let tokens = crate::theme_tokens_for(mode);
        let selected_bg = rgba_to_hsla(tokens.background_secondary);
        let keycap_bg = rgba_to_hsla(tokens.background_tertiary);
        let selected = qs.selected_index.min(items.len().saturating_sub(1));
        let is_mac = app.platform_info().is_mac();
        let command_modifier = if is_mac { "⌘" } else { "Ctrl+" };
        let viewport = window.viewport_size();
        let vp_w = f32::from(viewport.width);
        let vp_h = f32::from(viewport.height);
        let compact = vp_w < 640.0;
        let query = qs.query.trim();
        let needle = query.strip_prefix('#').unwrap_or(query).trim();
        let mut rows = Vec::new();
        let ends = row_ends(&items);
        let content_height = ends.last().copied().unwrap_or(LIST_PAD + RESULT_ROW);
        let mut last_group = "";
        for (index, item) in items.into_iter().enumerate() {
            let group = item.group();
            let offset = ends[index] - RESULT_ROW;
            if group != last_group {
                rows.push((
                    offset - SECTION_HEADER,
                    SECTION_HEADER,
                    div()
                        .h(px(SECTION_HEADER))
                        .flex_shrink(0.0)
                        .flex()
                        .items_center()
                        .px(px(8.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text_muted)
                        .child(group)
                        .into_any_element(),
                ));
                last_group = group;
            }
            let (id, snapshot, icon, title, subtitle, detail) = match &item {
                QuickSearchItem::Doc {
                    doc_id,
                    title,
                    summary,
                    is_edgeless,
                    ..
                } => {
                    let mut hasher = DefaultHasher::new();
                    doc_id.hash(&mut hasher);
                    (
                        ElementId::from(("quick-search-document", hasher.finish())),
                        ui::snap_id!("desktop.qs.doc.{doc_id}"),
                        if *is_edgeless {
                            EDGELESS_ICON_SVG
                        } else {
                            DOC_ICON_SVG
                        },
                        if title.is_empty() {
                            "Untitled".into()
                        } else {
                            title.clone()
                        },
                        if query.is_empty() {
                            String::new()
                        } else {
                            summary.clone()
                        },
                        store
                            .get_doc(doc_id)
                            .map(|entry| updated_time(entry.meta.updated_at_ms))
                            .unwrap_or_default(),
                    )
                }
                QuickSearchItem::Collection {
                    collection_id,
                    name,
                    doc_count,
                } => (
                    ElementId::from(("quick-search-collection", index)),
                    ui::snap_id!("desktop.qs.collection.{collection_id}"),
                    COLLECTION_ICON_SVG,
                    name.clone(),
                    String::new(),
                    doc_count_label(*doc_count),
                ),
                QuickSearchItem::Tag {
                    tag_name,
                    doc_count,
                } => (
                    ElementId::from(("quick-search-tag", index)),
                    ui::snap_id!("desktop.qs.tag.{tag_name}"),
                    TAG_ICON_SVG,
                    store.tag_label(tag_name),
                    String::new(),
                    doc_count_label(*doc_count),
                ),
                QuickSearchItem::Command(cmd) => {
                    let mode = match cmd {
                        QuickCommandId::NewPage => "Page",
                        QuickCommandId::NewEdgeless => "Edgeless",
                        _ => "",
                    };
                    let title = if !mode.is_empty() && !query.is_empty() {
                        format!("Create \"{query}\" as {mode}")
                    } else {
                        cmd.label().into()
                    };
                    (
                        ElementId::from(("quick-search-command", index)),
                        ui::snap_id!("desktop.qs.cmd.{index}"),
                        command_icon(*cmd),
                        title,
                        String::new(),
                        if mode.is_empty() || query.is_empty() {
                            cmd.shortcut().replace('⌘', command_modifier)
                        } else {
                            String::new()
                        },
                    )
                }
            };
            let title = highlighted(title, needle, palette);
            let subtitle = (!subtitle.is_empty()).then(|| highlighted(subtitle, needle, palette));
            let is_command = matches!(item, QuickSearchItem::Command(_));
            let show_doc_keys = index == selected && matches!(item, QuickSearchItem::Doc { .. });
            let shell = self.shell.clone();
            rows.push((
                offset,
                RESULT_ROW,
                div()
                    .id(id)
                    .snapshot(snapshot, Some("desktop.qs.modal"))
                    .w_full()
                    .h(px(RESULT_ROW))
                    .flex_shrink(0.0)
                    .flex()
                    .items_center()
                    .px(px(12.0))
                    .gap(px(12.0))
                    .rounded(px(4.0))
                    .bg(if index == selected {
                        selected_bg
                    } else {
                        ui::transparent_black()
                    })
                    .cursor_pointer()
                    .hover(move |s| s.bg(selected_bg))
                    .on_click(move |event, window, app| {
                        shell.update(app, |shell, cx| {
                            shell.submit_search_item(item.clone(), event.modifiers(), window, cx);
                        });
                    })
                    .child(
                        svg()
                            .data(icon)
                            .size(px(20.0))
                            .flex_shrink(0.0)
                            .text_color(palette.text_secondary),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .line_height(px(20.0))
                                    .text_color(palette.text_primary)
                                    .text_ellipsis()
                                    .child(title),
                            )
                            .children(subtitle.map(|text| {
                                div()
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .text_color(palette.text_secondary)
                                    .text_ellipsis()
                                    .child(text)
                            })),
                    )
                    .children((!show_doc_keys && !detail.is_empty()).then(|| {
                        let detail = div()
                            .flex_shrink(0.0)
                            .text_size(px(11.0))
                            .text_color(palette.text_secondary)
                            .child(detail);
                        if is_command {
                            detail.bg(keycap_bg).px(px(4.0)).rounded(px(4.0))
                        } else {
                            detail
                        }
                    }))
                    .children(show_doc_keys.then(|| {
                        let keycap = |label| {
                            div()
                                .bg(keycap_bg)
                                .px(px(4.0))
                                .rounded(px(4.0))
                                .text_size(px(11.0))
                                .text_color(palette.text_secondary)
                                .child(label)
                        };
                        let peek = match (is_mac, !compact) {
                            (true, true) => "⌥↵ Peek",
                            (false, true) => "Alt+↵ Peek",
                            (true, false) => "⌥↵",
                            (false, false) => "Alt+↵",
                        };
                        div()
                            .flex()
                            .flex_shrink(0.0)
                            .gap(px(4.0))
                            .children((!compact).then(|| keycap("⇧↵ Split")))
                            .child(keycap(peek))
                    }))
                    .into_any_element(),
            ));
        }

        if rows.is_empty() {
            rows.push((
                LIST_PAD,
                RESULT_ROW,
                div()
                    .h(px(RESULT_ROW))
                    .flex()
                    .items_center()
                    .px(px(12.0))
                    .text_size(px(14.0))
                    .text_color(palette.text_secondary)
                    .child("No matches")
                    .into_any_element(),
            ));
        }

        let input_shell = self.shell.clone();
        let focus = self.focus;
        let empty = qs.query.is_empty();
        let input = div()
            .id("desktop.qs.input")
            .snapshot("desktop.qs.input", Some("desktop.qs.modal"))
            .snapshot_text(qs.query.clone())
            .snapshot_focused(true)
            .track_focus(&focus)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, move |event, window, app| {
                input_shell.update(app, |shell, cx| shell.click_search_input(event, window, cx));
            })
            .flex()
            .items_center()
            .px(px(16.0))
            .h(px(INPUT_HEIGHT))
            .flex_shrink(0.0)
            .border_b_1()
            .border_color(palette.border)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(28.0))
                    .overflow_hidden()
                    .children(empty.then(|| {
                        div()
                            .absolute()
                            .inset_0()
                            .text_color(palette.text_muted)
                            .text_ellipsis()
                            .text_size(px(18.0))
                            .line_height(px(28.0))
                            .child("Search docs, tags, or commands…")
                    }))
                    .child(search_input_handler(
                        &self.input,
                        focus,
                        palette,
                        self.shell.clone(),
                    )),
            )
            .into_any_element();

        let width = if compact {
            self.width
        } else {
            self.width.min(vp_w - 50.0)
        };
        let height = list_height(&ends, content_height, vp_w, vp_h, self.height);
        let top = if compact {
            ((vp_h - INPUT_HEIGHT - height - LIST_PAD - 2.0) * 0.5).max(0.0)
        } else {
            modal_top(vp_h)
        };
        let max_scroll = (content_height - height).max(0.0);
        let panel = rgba_to_hsla(tokens.background_overlay_panel);
        let scroll_y = qs.scroll_y.clamp(0.0, max_scroll);
        let row_origin = scroll_y.round();
        let scroll_shell = self.shell.clone();
        let shell = self.shell;
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(top))
            .child(
                div()
                    .id("desktop.qs.backdrop")
                    .snapshot("desktop.qs.backdrop", Some("desktop.shell.root"))
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(move |_, window, app| {
                        shell.update(app, |shell, cx| shell.dismiss_modal(window, cx));
                    }),
            )
            .child(
                div()
                    .id("desktop.qs.modal")
                    .snapshot("desktop.qs.modal", Some("desktop.shell.root"))
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .occlude()
                    .rounded(px(12.0))
                    .bg(panel)
                    .border_1()
                    .border_color(palette.border)
                    .shadow(crate::theme_shadow(mode, "--affine-cmd-shadow"))
                    .font_family(FONT_SANS)
                    .child(input)
                    .child(
                        div()
                            .id("desktop.qs.results")
                            .relative()
                            .mx(px(6.0))
                            .mb(px(LIST_PAD))
                            .h(px(height))
                            .overflow_hidden()
                            .on_scroll(move |event: &ui::ScrollEvent, _, app| {
                                let delta = f32::from(event.delta.pixel_delta(px(20.0)).y);
                                let next = (scroll_y - delta).clamp(0.0, max_scroll);
                                if next != scroll_y {
                                    scroll_shell.update(app, |shell, cx| {
                                        shell.state.quick_search.scroll_y = next;
                                        cx.notify();
                                    });
                                }
                                app.stop_propagation();
                            })
                            .children(
                                rows.into_iter()
                                    .filter(|(offset, row_height, _)| {
                                        let top = offset - row_origin;
                                        top + row_height > 0.0 && top < height
                                    })
                                    .map(|(offset, _, row)| {
                                        div()
                                            .absolute()
                                            .top(px(offset - row_origin))
                                            .w_full()
                                            .pr(px(6.0))
                                            .child(row)
                                    }),
                            )
                            .children((max_scroll > 0.0 && height > 0.0).then(|| {
                                let thumb = (height * height / content_height)
                                    .clamp(16.0_f32.min(height), height);
                                div()
                                    .absolute()
                                    .right(px(0.0))
                                    .top(px((height - thumb) * scroll_y / max_scroll))
                                    .w(px(4.0))
                                    .h(px(thumb))
                                    .rounded(px(2.0))
                                    .bg(palette.border_strong)
                            })),
                    ),
            )
    }
}

fn updated_time(timestamp_ms: i64) -> String {
    // Some older local documents store Unix seconds in the millisecond field.
    let timestamp_ms = if (1_000_000_000..=4_102_444_800).contains(&timestamp_ms) {
        timestamp_ms * 1_000
    } else {
        timestamp_ms
    };
    format_database_created_time(timestamp_ms, 0)
}

fn command_icon(command: QuickCommandId) -> &'static [u8] {
    match command {
        QuickCommandId::NewPage | QuickCommandId::NewEdgeless => PLUS_ICON_SVG,
        QuickCommandId::OpenTodayJournal => JOURNAL_ICON_SVG,
        QuickCommandId::ToggleSidebar => SIDEBAR_TOGGLE_SVG,
        QuickCommandId::SplitView => SPLIT_ICON_SVG,
        QuickCommandId::ToggleTheme => ui_tokens::icons::BRUSH.svg.as_bytes(),
    }
}

fn doc_count_label(count: usize) -> String {
    if count == 1 {
        "1 doc".into()
    } else {
        format!("{count} docs")
    }
}

fn highlighted(text: String, query: &str, palette: DesktopPalette) -> StyledText {
    let spans = if query.is_empty() {
        Vec::new()
    } else {
        match_exact_substring_utf16(&text, query).map_or_else(Vec::new, |(_, spans)| spans)
    };
    let highlights: Vec<_> = spans
        .into_iter()
        .map(|span| {
            (
                utf16_to_byte(&text, span.start)..utf16_to_byte(&text, span.end),
                HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    color: Some(palette.accent),
                    ..HighlightStyle::default()
                },
            )
        })
        .collect();
    StyledText::new(text).with_highlights(highlights)
}

#[cfg(test)]
mod tests {
    use affine_store::directory::DocMode;
    use ui::{
        AppContext, Application, ApplicationHandle, Bounds, HeadlessPlatform, HeadlessWindow,
        WindowBounds, WindowHandle, WindowOptions, point, size,
    };
    use ui_tokens::ThemeMode;

    use crate::{DesktopAppState, register_desktop_fonts};

    use super::*;

    #[test]
    fn toggle_theme_uses_the_appearance_brush() {
        let icon = command_icon(QuickCommandId::ToggleTheme);
        assert_eq!(icon, ui_tokens::icons::BRUSH.svg.as_bytes());
        assert_ne!(icon, crate::SEARCH_ICON_SVG);
    }

    #[test]
    fn quick_search_restricts_tag_queries_and_appends_named_create_actions() {
        let store = DesktopDocStore::seed_showcase("2026-12-02");
        let mut qs = QuickSearchState::default();
        for query in ["#architecture", "tags."] {
            qs.set_query(query);
            let items = qs.items(&store);
            assert!(items.ends_with(&[
                QuickSearchItem::Command(QuickCommandId::NewPage),
                QuickSearchItem::Command(QuickCommandId::NewEdgeless),
            ]));
            if query.starts_with('#') {
                assert!(items[..items.len() - 2].iter().any(|item| {
                    matches!(item, QuickSearchItem::Doc { summary, .. } if summary.contains(query))
                }));
            }
        }
    }

    #[test]
    fn quick_search_formats_legacy_and_current_update_times_consistently() {
        assert_eq!(updated_time(1_764_300_950), updated_time(1_764_300_950_000));
    }

    fn open_test_shell(
        theme: ThemeMode,
    ) -> (
        ApplicationHandle,
        WindowHandle<DesktopShellView>,
        HeadlessWindow,
    ) {
        let platform = HeadlessPlatform::new(1280, 800, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            register_desktop_fonts(cx).expect("desktop fonts");
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(1280.0), px(800.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        let state = DesktopAppState::seed_showcase(theme, "2026-12-02");
                        DesktopShellView::new(state, cx)
                    })
                },
            )
            .expect("desktop window")
        });
        let window = platform
            .windows()
            .into_iter()
            .next()
            .expect("headless window");
        (app, handle, window)
    }

    #[test]
    fn quick_search_desktop_modal_uses_640_pixels_and_13_percent_top_inset() {
        let (app, handle, window) = open_test_shell(ThemeMode::Light);
        app.update(|cx| {
            handle
                .update(cx, |shell, window, cx| shell.open_search(window, cx))
                .expect("desktop view");
        });
        window.request_frame();
        app.update(|cx| {
            handle
                .update(cx, |_, window, _| {
                    let modal = window.frame_snapshot().elements["desktop.qs.modal"].bounds;
                    assert_eq!(modal.width, 640.0);
                    assert_eq!(modal.y, 104.0);
                })
                .expect("desktop view");
        });
    }

    #[test]
    fn quick_search_selected_row_and_keycaps_use_secondary_and_tertiary_backgrounds() {
        use ui::Background;
        use ui_tokens::Rgba;

        for (theme, selected, keycap) in [
            (
                ThemeMode::Light,
                Rgba::new(244, 244, 245, 255),
                Rgba::new(238, 238, 238, 255),
            ),
            (
                ThemeMode::Dark,
                Rgba::new(37, 37, 37, 255),
                Rgba::new(48, 48, 48, 255),
            ),
        ] {
            let (app, handle, window) = open_test_shell(theme);
            app.update(|cx| {
                handle
                    .update(cx, |shell, window, cx| {
                        shell.open_search(window, cx);
                        shell.state.quick_search.set_query("Toggle Sidebar");
                    })
                    .expect("desktop view");
            });
            window.request_frame();
            app.update(|cx| {
                handle
                    .update(cx, |shell, window, _| {
                        let state = shell.state();
                        let items = state
                            .quick_search
                            .items_with_split(&state.store, &state.split);
                        let index = state.quick_search.selected_index;
                        let id = match &items[index] {
                            QuickSearchItem::Doc { doc_id, .. } => {
                                format!("desktop.qs.doc.{doc_id}")
                            }
                            QuickSearchItem::Command(_) => format!("desktop.qs.cmd.{index}"),
                            other => panic!("unexpected result for Toggle Sidebar: {other:?}"),
                        };
                        let elements = &window.frame_snapshot().elements;
                        let scaled = |id: &str| {
                            let b = elements[id].bounds;
                            Bounds::new(point(px(b.x), px(b.y)), size(px(b.width), px(b.height)))
                                .scale(1.0)
                        };
                        let quads = &window.rendered_scene().quads;
                        let row = scaled(&id);
                        let selected = Background::from(rgba_to_hsla(selected));
                        assert!(
                            quads
                                .iter()
                                .any(|quad| quad.bounds == row && quad.background == selected),
                            "{theme:?}: the selected row must paint the secondary background"
                        );
                        let command_rows: Vec<_> = elements
                            .keys()
                            .filter(|id| id.starts_with("desktop.qs.cmd."))
                            .map(|id| scaled(id))
                            .collect();
                        let keycap = Background::from(rgba_to_hsla(keycap));
                        assert!(
                            quads.iter().any(|quad| {
                                quad.background == keycap
                                    && command_rows
                                        .iter()
                                        .any(|row| row.contains(&quad.bounds.center()))
                            }),
                            "{theme:?}: command keycaps must paint the tertiary background"
                        );
                    })
                    .expect("desktop view");
            });
        }
    }

    #[test]
    fn quick_search_submit_and_click_persist_the_query_as_document_title() {
        let (app, handle, window) = open_test_shell(ThemeMode::Light);
        for (click, command, mode) in [
            (false, QuickCommandId::NewPage, DocMode::Page),
            (true, QuickCommandId::NewEdgeless, DocMode::Edgeless),
        ] {
            let row = app.update(|cx| {
                handle
                    .update(cx, |shell, window, cx| {
                        shell.open_search(window, cx);
                        shell.state.quick_search.set_query("  tags.  ");
                        if click {
                            let items = shell.state.quick_search.items(&shell.state.store);
                            Some(
                                items
                                    .iter()
                                    .position(|item| *item == QuickSearchItem::Command(command))
                                    .expect("create action"),
                            )
                        } else {
                            shell.submit_search_command(command, window, cx);
                            None
                        }
                    })
                    .expect("desktop view")
            });
            if let Some(row) = row {
                window.request_frame();
                let click_at = app.update(|cx| {
                    handle
                        .update(cx, |_, window, _| {
                            let id = format!("desktop.qs.cmd.{row}");
                            let bounds = window.frame_snapshot().elements[id.as_str()].bounds;
                            point(
                                px(bounds.x + bounds.width * 0.5),
                                px(bounds.y + bounds.height * 0.5),
                            )
                        })
                        .expect("desktop view")
                });
                window.simulate_click(click_at);
                window.request_frame();
            }

            app.update(|cx| {
                handle
                    .update(cx, |shell, _, _| {
                        let route = shell.state.split.active().active_route();
                        let id = route.doc_id().expect("new document route");
                        let entry = shell.state.store.get_doc(id).expect("new document");
                        assert_eq!(entry.meta.title, "tags.");
                        assert_eq!(entry.meta.default_mode, mode);
                        assert_eq!(
                            entry
                                .session
                                .read_page_snapshot()
                                .expect("document snapshot")
                                .title(),
                            "tags."
                        );
                        assert!(!shell.state.quick_search.open);
                    })
                    .expect("desktop view");
            });
        }
    }
}
