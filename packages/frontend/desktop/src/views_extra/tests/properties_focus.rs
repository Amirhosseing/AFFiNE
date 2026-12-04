use ui::{Focusable, point, px};
use ui_tokens::ThemeMode;

use super::{Shell, trash_and_tags::inspector_shell};
use crate::{DesktopAppState, DocInspectorTab, DocViewMode};

const DOC: &str = "doc-sync";

fn properties(dialog: bool) -> (&'static str, Shell) {
    let app = inspector_shell(DOC);
    if dialog {
        app.open_page_information();
        ("desktop.header.info", app)
    } else {
        ("desktop.inspector", app)
    }
}

#[test]
fn properties_focus_cycles_in_both_directions_from_each_entry() {
    for dialog in [false, true] {
        for (key, order) in [
            (
                "tab",
                [
                    Some("tag.add"),
                    Some("links.outgoing"),
                    Some("links.backlink"),
                    None,
                ],
            ),
            (
                "shift-tab",
                [
                    Some("links.backlink"),
                    Some("links.outgoing"),
                    Some("tag.add"),
                    None,
                ],
            ),
        ] {
            let (prefix, app) = properties(dialog);
            let mut anchor = None;
            let steps = if dialog { 10 } else { 4 };
            for expected in order.into_iter().cycle().take(steps) {
                app.key(key);
                for stop in order.into_iter().flatten() {
                    assert_eq!(
                        app.is_highlighted(&format!("{prefix}.{stop}")),
                        expected == Some(stop),
                        "{prefix}: {key} should focus {expected:?}, checked {stop}"
                    );
                }
                if expected.is_none() {
                    let focused = app.update(|_, window, cx| window.focused(cx));
                    if dialog {
                        let anchor =
                            anchor.get_or_insert_with(|| focused.clone().expect("dialog anchor"));
                        assert_eq!(focused.as_ref(), Some(&*anchor), "{prefix}");
                    } else {
                        let shell = app.update(|shell, _, cx| shell.focus_handle(cx));
                        assert!(focused.is_some_and(|focus| focus != shell), "{prefix}");
                    }
                }
            }
        }
    }
}

#[test]
fn app_tabs_and_properties_share_the_workbench_focus_order() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    state.open_doc_in_active_pane(DOC);
    while state.split.panes[0].tabs.len() < 4 {
        state.open_app_tab(DocViewMode::Page);
    }
    state.open_doc_in_active_pane(DOC);
    assert_eq!(state.split.panes[0].tabs.len(), 4);
    state.inspector_tab = Some(DocInspectorTab::Info);
    let app = Shell::with_state(1280, state);
    let tab = |index| format!("desktop.app_tabs.tab.{index}");
    let new = "desktop.app_tabs.new";
    for _ in 0..32 {
        app.update(|_, window, cx| window.focus_next(cx));
        app.window.request_frame();
        if app.is_highlighted(&tab(0)) {
            break;
        }
    }
    assert!(app.is_highlighted(&tab(0)));

    for next in [tab(1), tab(2), tab(3), new.to_owned()] {
        app.key("tab");
        assert!(!app.is_highlighted("desktop.inspector.tag.add"));
        app.key("tab");
        assert!(app.is_highlighted(&next), "{next}");
    }
    for index in (0..4).rev() {
        app.key("shift-tab");
        assert!(!app.is_highlighted("desktop.inspector.links.backlink"));
        app.key("shift-tab");
        assert!(app.is_highlighted(&tab(index)), "tab {index}");
    }

    let mut stops = Vec::new();
    for _ in 0..64 {
        app.key("tab");
        for suffix in ["tag.add", "links.outgoing", "links.backlink"] {
            if app.is_highlighted(&format!("desktop.inspector.{suffix}")) {
                stops.push(suffix);
            }
        }
        if app.is_highlighted(&tab(0)) {
            break;
        }
    }
    assert_eq!(stops, ["tag.add", "links.outgoing", "links.backlink"]);
    assert!(app.is_highlighted(&tab(0)));
}

#[test]
fn link_headers_toggle_by_pointer_and_keyboard_with_bidirectional_focus() {
    for dialog in [false, true] {
        let (prefix, app) = properties(dialog);
        let outgoing = format!("{prefix}.links.outgoing");
        let backlinks = format!("{prefix}.links.backlink");
        app.click(&outgoing);
        app.key("tab");
        assert!(app.is_highlighted(&backlinks), "{prefix}");
        app.key("space");
        assert!(
            !app.contains(&format!("{prefix}.backlink.doc-arch")),
            "{prefix}"
        );
        app.key("shift-tab");
        assert!(app.is_highlighted(&outgoing), "{prefix}");
        assert!(!app.is_highlighted(&backlinks), "{prefix}");
        app.key("space");
        assert!(
            app.contains(&format!("{prefix}.outgoing.doc-arch")),
            "{prefix}"
        );
        app.key("enter");
        assert!(
            !app.contains(&format!("{prefix}.outgoing.doc-arch")),
            "{prefix}"
        );
    }
}

#[test]
fn properties_leaves_tab_with_the_focused_writable_editor() {
    let app = inspector_shell(DOC);
    let body = app.bounds("page.block.p-sync");
    app.window
        .simulate_click(point(px(body.x + 12.0), px(body.y + 8.0)));
    app.window.request_frame();
    let editor_focused = || {
        app.update(|shell, window, cx| {
            shell
                .editor_host()
                .pane_entity(shell.state.split.active().id)
                .is_some_and(|editor| editor.read(cx).editor_input_is_focused(window))
        })
    };
    assert!(editor_focused());
    for key in ["tab", "shift-tab"] {
        app.key(key);
        assert!(editor_focused(), "{key}");
    }
}

#[test]
fn short_page_information_scrolls_the_input_and_both_headers_into_view() {
    let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
    state.open_doc_in_active_pane(DOC);
    let app = Shell::with_size(640, 400, state);
    app.open_page_information();
    let assert_visible = |stop| {
        let id = format!("desktop.header.info.{stop}");
        assert!(app.is_highlighted(&id), "{id}");
        app.update(|_, window, _| {
            let row = &window.frame_snapshot().elements[&id];
            assert!(
                row.bounds.y >= row.content_mask.y - 0.5
                    && row.bounds.bottom() <= row.content_mask.bottom() + 0.5,
                "{id}: {:?} outside {:?}",
                row.bounds,
                row.content_mask,
            );
        });
    };
    app.key("tab");
    assert_visible("tag.add");
    app.key("enter");
    assert_visible("tag.input");
    for (key, stop) in [
        ("tab", "links.outgoing"),
        ("tab", "links.backlink"),
        ("shift-tab", "links.outgoing"),
        ("shift-tab", "tag.input"),
    ] {
        app.key(key);
        assert_visible(stop);
    }
}

#[test]
fn filtering_keeps_a_chosen_index_and_does_not_choose_a_row_on_its_own() {
    for (query, downs, selected) in [("ru", 1, false), ("ru", 2, false), ("", 0, true)] {
        let app = inspector_shell(DOC);
        app.click("desktop.inspector.tag.add");
        app.set_query("", query);
        for _ in 0..downs {
            app.key("down");
        }
        if downs == 1 {
            assert!(app.is_highlighted("desktop.inspector.tag.create"));
        }
        app.input(|input| {
            input.replace_text_in_range(None, if query.is_empty() { "rust" } else { "st" })
        });
        assert_eq!(
            app.is_highlighted("desktop.inspector.tag.option.rust"),
            downs > 0
        );
        app.key("enter");
        assert_eq!(app.doc_tags(DOC).iter().any(|tag| tag == "rust"), selected);
    }
}

#[test]
fn clearing_the_query_restores_the_explicit_tag_index_in_both_views() {
    for dialog in [false, true] {
        let (prefix, app) = properties(dialog);
        let id = |tag| format!("{prefix}.tag.option.{tag}");
        app.click(&format!("{prefix}.tag.add"));
        for _ in 0..4 {
            app.key("down");
        }
        assert!(app.is_highlighted(&id("release")), "{prefix}");
        app.set_query("", "rust");
        assert!(app.is_highlighted(&id("rust")), "{prefix}");
        app.set_query("rust", "");
        assert!(app.is_highlighted(&id("release")), "{prefix}");
        app.key("enter");
        assert_eq!(app.doc_tags(DOC), ["rust"], "{prefix}");
    }
}
