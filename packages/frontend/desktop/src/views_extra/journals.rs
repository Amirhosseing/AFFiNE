use std::collections::BTreeMap;

use blocksuite_editor::{block_flow::civil_from_days, database::parse_date_input_ms};
use ui::{
    App, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Stateful, StatefulInteractiveElement, Styled, Window, div, px, svg,
};
use ui_tokens::FONT_SANS;

use super::{PaneLocation, button, button_with_fill, max_width, menu_button, vertical_scroll};
use crate::{
    DesktopDocMeta, DesktopFlexExt, DesktopPalette, JOURNAL_ICON_SVG, workbench::DesktopShellView,
};

const DAY_MS: i64 = 86_400_000;
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub(crate) fn render_journals(
    pane_idx: usize,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    ui::ViewElement::new(JournalView {
        pane_idx,
        palette,
        shell: cx.entity(),
    })
}

fn iso_date(day: i64) -> String {
    let (year, month, date) = civil_from_days(day);
    format!("{year:04}-{month:02}-{date:02}")
}

fn parse_day(date: &str) -> Option<i64> {
    let day = parse_date_input_ms(date, &|_| 0)?.div_euclid(DAY_MS);
    (iso_date(day) == date).then_some(day)
}

fn week_start(day: i64) -> i64 {
    day - (day + 4).rem_euclid(7)
}

fn month_start(day: i64) -> i64 {
    day - i64::from(civil_from_days(day).2) + 1
}

fn next_month(day: i64) -> i64 {
    month_start(month_start(day) + 32)
}

struct Calendar {
    day: i64,
    month: bool,
}

struct JournalView {
    pane_idx: usize,
    palette: DesktopPalette,
    shell: Entity<DesktopShellView>,
}

impl RenderOnce for JournalView {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let shell = self.shell.read(app);
        let Some(location) = PaneLocation::read(shell, self.pane_idx) else {
            return div().into_any_element();
        };
        let scroll_key = location.key("desktop.journals.scroll");
        let Some(today) = parse_day(&shell.state.today_date) else {
            return div().child("Journal date unavailable.").into_any_element();
        };
        let calendar =
            window.use_keyed_state(location.key("desktop.journals.calendar"), app, |_, _| {
                Calendar {
                    day: today,
                    month: false,
                }
            });
        let shell = self.shell.read(app);
        let docs = journal_docs_by_day(shell.state.store.docs.values().map(|entry| &entry.meta));
        let Calendar { day, month } = *calendar.read(app);
        let (year, month_number, date) = civil_from_days(day);
        let title = format!("{} {year}", MONTHS[month_number as usize - 1]);
        let palette = self.palette;
        let previous = if month {
            month_start(month_start(day) - 1)
        } else {
            day - 7
        };
        let next = if month { next_month(day) } else { day + 7 };

        let select_date = |target, open_existing| {
            let shell = self.shell.clone();
            let location = location.clone();
            let calendar = calendar.clone();
            move |_: &ui::ClickEvent, _: &mut Window, app: &mut App| {
                calendar.update(app, |calendar, cx| {
                    calendar.day = target;
                    cx.notify();
                });
                if open_existing {
                    open_journal(&shell, &location, target, None, false, app);
                }
            }
        };
        let toggle_month = calendar.clone();
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .child(
                div()
                    .flex_1()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                button("desktop.journals.previous", "‹", palette, true)
                    .on_click(select_date(previous, false)),
            )
            .child(
                button("desktop.journals.next", "›", palette, true)
                    .on_click(select_date(next, false)),
            )
            .child(
                button("desktop.journals.today", "Today", palette, true)
                    .on_click(select_date(today, true)),
            )
            .child(
                menu_button(
                    "desktop.journals.period",
                    if month { "Month" } else { "Week" },
                    palette,
                    true,
                )
                .on_click(move |_, _, app| {
                    toggle_month.update(app, |calendar, cx| {
                        calendar.month = !calendar.month;
                        cx.notify();
                    });
                }),
            );
        let start = week_start(if month { month_start(day) } else { day });
        let end = if month {
            week_start(next_month(day) - 1) + 7
        } else {
            start + 7
        };
        let mut dates =
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().flex().gap(px(4.0)).children(WEEKDAYS.map(|label| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_center()
                        .text_size(px(11.0))
                        .text_color(palette.text_muted)
                        .child(label)
                })));
        for week in (start..end).step_by(7) {
            dates = dates.child(div().flex().gap(px(4.0)).children((week..week + 7).map(
                |target| {
                    let (_, target_month, target_date) = civil_from_days(target);
                    day_button(
                        target,
                        target_date,
                        (target == day, target == today, target_month == month_number),
                        docs.contains_key(&target),
                        palette,
                    )
                    .on_click(select_date(target, true))
                },
            )));
        }

        let mut body = max_width(div().w_full(), px(720.0))
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(header)
            .child(dates)
            .child(div().w_full().h(px(1.0)).bg(palette.border))
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!(
                        "{}, {} {date}",
                        WEEKDAYS[(day + 4).rem_euclid(7) as usize],
                        MONTHS[month_number as usize - 1]
                    )),
            );
        if let Some(doc) = docs.get(&day) {
            let doc_id = doc.id.clone();
            let shell = self.shell.clone();
            let location = location.clone();
            body = body.child(
                button("desktop.journals.open", doc.title.clone(), palette, true)
                    .snapshot("desktop.journals.open", Some("desktop.journals.view"))
                    .snapshot_text(doc.title.clone())
                    .on_click(move |_, _, app| {
                        open_journal(&shell, &location, day, Some(&doc_id), false, app);
                    }),
            );
        } else {
            let writable = !shell.state.store.is_readonly_sqlite();
            let create = button_with_fill(
                "desktop.journals.create",
                if day == today {
                    "Create today's journal"
                } else {
                    "Create journal"
                },
                palette,
                writable,
                Some(palette.accent),
            );
            let create = if writable {
                create.on_click(move |_, _, app| {
                    open_journal(&self.shell, &location, day, None, true, app)
                })
            } else {
                create
            };
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .py(px(44.0))
                    .child(
                        svg()
                            .data(JOURNAL_ICON_SVG)
                            .size(px(28.0))
                            .text_color(palette.text_muted),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .text_color(palette.text_muted)
                            .child("No journal for this day"),
                    )
                    .child(create),
            );
        }
        div()
            .id("desktop.journals.view")
            .snapshot("desktop.journals.view", Some("desktop.workbench"))
            .flex()
            .flex_col()
            .size_full()
            .font_family(FONT_SANS)
            .text_color(palette.text_primary)
            .child(vertical_scroll(
                scroll_key,
                div().flex().justify_center().w_full().child(body),
            ))
            .into_any_element()
    }
}

fn preferred_journal_doc<'a>(
    docs: impl IntoIterator<Item = &'a DesktopDocMeta>,
    day: i64,
) -> Option<&'a DesktopDocMeta> {
    let date = iso_date(day);
    docs.into_iter()
        .filter(|doc| !doc.trashed && doc.journal_date.as_deref() == Some(date.as_str()))
        .min_by(|a, b| a.id.cmp(&b.id))
}

fn journal_docs_by_day<'a>(
    docs: impl IntoIterator<Item = &'a DesktopDocMeta>,
) -> BTreeMap<i64, &'a DesktopDocMeta> {
    let mut by_day: BTreeMap<i64, &'a DesktopDocMeta> = BTreeMap::new();
    for doc in docs {
        if doc.trashed {
            continue;
        }
        let Some(day) = doc.journal_date.as_deref().and_then(parse_day) else {
            continue;
        };
        by_day
            .entry(day)
            .and_modify(|current| {
                if doc.id < current.id {
                    *current = doc;
                }
            })
            .or_insert(doc);
    }
    by_day
}

fn day_button(
    day: i64,
    date: u32,
    (selected, today, in_month): (bool, bool, bool),
    has_doc: bool,
    palette: DesktopPalette,
) -> Stateful<Div> {
    div()
        .id(("desk-journal-day", day.cast_unsigned()))
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h(px(40.0))
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_hover))
        .bg(if selected {
            palette.bg_active
        } else {
            ui::transparent_black()
        })
        .text_size(px(13.0))
        .text_color(if today || selected {
            palette.accent
        } else if in_month {
            palette.text_primary
        } else {
            palette.text_muted
        })
        .child(date.to_string())
        .child(div().size(px(4.0)).rounded(px(2.0)).bg(if has_doc {
            palette.accent
        } else {
            ui::transparent_black()
        }))
}

fn open_journal(
    shell: &Entity<DesktopShellView>,
    location: &PaneLocation,
    day: i64,
    preferred_id: Option<&str>,
    create: bool,
    app: &mut App,
) {
    shell.update(app, |shell, cx| {
        let Some(pane) = location.pane_index(shell) else {
            return;
        };
        let date = iso_date(day);
        let state = &mut shell.state;
        let existing = preferred_id
            .filter(|id| {
                state
                    .store
                    .get_doc(id)
                    .is_some_and(|entry| !entry.meta.trashed)
            })
            .map(str::to_owned)
            .or_else(|| {
                preferred_journal_doc(state.store.docs.values().map(|entry| &entry.meta), day)
                    .map(|doc| doc.id.clone())
            });
        let id = if let Some(id) = existing {
            id
        } else if create && !state.store.is_readonly_sqlite() {
            state.logical_clock_ms += 10;
            state
                .store
                .open_or_create_journal(&date, state.logical_clock_ms)
        } else {
            return;
        };
        if !id.is_empty() {
            state.split.focus_pane(pane);
            state.open_doc_in_active_pane(&id);
            cx.notify();
        }
    });
}

#[cfg(test)]
mod tests {
    use affine_store::directory::DocMode;
    use ui::{
        AppContext, Application, ApplicationHandle, Bounds, HeadlessPlatform, HeadlessWindow,
        WindowBounds, WindowHandle, WindowOptions, point, px, size,
    };
    use ui_tokens::ThemeMode;

    use super::*;
    use crate::{DesktopAppState, DesktopRoute, register_desktop_fonts};

    fn test_doc_meta(id: &str, title: &str, date: &str, updated_at_ms: i64) -> DesktopDocMeta {
        DesktopDocMeta {
            id: id.to_owned(),
            title: title.to_owned(),
            summary: String::new(),
            default_mode: DocMode::Page,
            tags: Vec::new(),
            is_favorite: false,
            trashed: false,
            journal_date: Some(date.to_owned()),
            updated_at_ms,
            outgoing_refs: Vec::new(),
        }
    }

    #[test]
    fn calendar_crosses_leap_days_and_years() {
        for (date, week, next) in [
            ("2024-02-29", "2024-02-25", "2024-03-01"),
            ("2027-01-01", "2026-12-27", "2027-02-01"),
        ] {
            let day = parse_day(date).unwrap();
            assert_eq!(iso_date(week_start(day)), week);
            assert_eq!(iso_date(next_month(day)), next);
        }
        assert!(parse_day("2026-02-29").is_none());
    }

    #[test]
    fn same_day_multiple_journals_select_smallest_id_independent_of_order() {
        let day = parse_day("2026-12-02").unwrap();
        let mut trashed_earliest = test_doc_meta("doc-0", "Trashed", "2026-12-02", 9_000);
        trashed_earliest.trashed = true;
        let older = test_doc_meta("doc-a", "Morning", "2026-12-02", 1_000);
        let middle = test_doc_meta("doc-m", "Noon", "2026-12-02", 2_000);
        let newest = test_doc_meta("doc-z", "Evening", "2026-12-02", 3_000);

        for order in [
            vec![&trashed_earliest, &older, &middle, &newest],
            vec![&newest, &middle, &older, &trashed_earliest],
            vec![&middle, &older, &trashed_earliest, &newest],
        ] {
            let by_day = journal_docs_by_day(order.iter().copied());
            let selected = preferred_journal_doc(order.iter().copied(), day).unwrap();
            assert_eq!(by_day[&day].id, "doc-a");
            assert_eq!(selected.id, "doc-a");
            assert_eq!(by_day[&day].title, selected.title);
        }

        // Smaller doc ID still wins when it also has the newest updated_at_ms.
        let low_newer = test_doc_meta("doc-1", "First", "2026-12-02", 9_000);
        let high_older = test_doc_meta("doc-2", "Second", "2026-12-02", 5_000);
        for order in [vec![&low_newer, &high_older], vec![&high_older, &low_newer]] {
            let by_day = journal_docs_by_day(order.iter().copied());
            let selected = preferred_journal_doc(order.iter().copied(), day).unwrap();
            assert_eq!(by_day[&day].id, "doc-1");
            assert_eq!(selected.id, "doc-1");
        }
    }

    #[test]
    fn journal_view_displays_and_opens_same_doc_with_multiple_entries_for_same_day() {
        let day = parse_day("2026-12-02").unwrap();
        let day_btn = day_button(
            day,
            2,
            (true, true, true),
            true,
            crate::palette_for(ThemeMode::Light),
        );
        assert_eq!(
            ui::Element::id(&day_btn),
            Some(ui::ElementId::NamedInteger(
                ui::SharedString::new_static("desk-journal-day"),
                day.cast_unsigned(),
            ))
        );

        for newer_is_later_id in [true, false] {
            let platform = HeadlessPlatform::new(1100, 760, 1.0);
            let app: ApplicationHandle =
                Application::with_platform(platform.clone()).run_embedded(|_| {});
            let handle: WindowHandle<DesktopShellView> = app.update(|cx| {
                register_desktop_fonts(cx).expect("desktop fonts");
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(1100.0), px(760.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| {
                        cx.new(|cx| {
                            let mut state =
                                DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
                            let existing_today = state
                                .store
                                .journal_docs()
                                .into_iter()
                                .find(|doc| doc.journal_date.as_deref() == Some("2026-12-02"))
                                .expect("seeded today journal")
                                .id
                                .clone();
                            let second = state.store.create_doc(
                                "Journal 2026-12-02 Second",
                                DocMode::Page,
                                Some("2026-12-02".to_owned()),
                                2_000,
                            );
                            // Showcase seeded ID is "doc-journal-today"; created ID is "doc-<seq>".
                            let (newer_id, older_id) =
                                if (second > existing_today) == newer_is_later_id {
                                    (second.clone(), existing_today.clone())
                                } else {
                                    (existing_today.clone(), second.clone())
                                };
                            state
                                .store
                                .docs
                                .get_mut(&older_id)
                                .unwrap()
                                .meta
                                .updated_at_ms = 1_000;
                            state
                                .store
                                .docs
                                .get_mut(&newer_id)
                                .unwrap()
                                .meta
                                .updated_at_ms = 9_999_999_999_000;
                            state.navigate_active_pane(DesktopRoute::Journals);
                            DesktopShellView::new(state, cx)
                        })
                    },
                )
                .expect("desktop window")
            });
            let window: HeadlessWindow = platform
                .windows()
                .into_iter()
                .next()
                .expect("headless window");
            window.request_frame();

            let (shell_entity, expected_id, open_center) = app.update(|cx| {
                handle
                    .update(cx, |shell, window, cx| {
                        assert!(!window.rendered_scene().monochrome_sprites.is_empty());
                        let by_day =
                            journal_docs_by_day(shell.state.store.docs.values().map(|e| &e.meta));
                        let expected = by_day[&day].id.clone();
                        let smallest_id = shell
                            .state
                            .store
                            .docs
                            .values()
                            .filter(|e| {
                                !e.meta.trashed
                                    && e.meta.journal_date.as_deref() == Some("2026-12-02")
                            })
                            .map(|e| e.meta.id.as_str())
                            .min()
                            .expect("today journal")
                            .to_owned();
                        assert_eq!(expected, smallest_id);
                        let open_btn = &window.frame_snapshot().elements["desktop.journals.open"];
                        assert_eq!(
                            open_btn.text.as_deref(),
                            Some(shell.state.store.docs[&expected].meta.title.as_str())
                        );
                        let bounds = open_btn.bounds;
                        (
                            cx.entity(),
                            expected,
                            point(
                                px(bounds.x + bounds.width * 0.5),
                                px(bounds.y + bounds.height * 0.5),
                            ),
                        )
                    })
                    .expect("view")
            });
            window.simulate_click(open_center);
            window.request_frame();
            app.update(|cx| {
                assert_eq!(
                    shell_entity
                        .read(cx)
                        .state
                        .split
                        .active()
                        .active_route()
                        .doc_id(),
                    Some(expected_id.as_str())
                );
                let location = shell_entity.update(cx, |shell, _| {
                    shell.state.navigate_active_pane(DesktopRoute::Journals);
                    PaneLocation::read(shell, 0).expect("pane 0 location")
                });
                open_journal(&shell_entity, &location, day, None, false, cx);
                assert_eq!(
                    shell_entity
                        .read(cx)
                        .state
                        .split
                        .active()
                        .active_route()
                        .doc_id(),
                    Some(expected_id.as_str())
                );
                let topbar_target =
                    shell_entity.update(cx, |shell, _| shell.state.open_today_journal());
                assert_eq!(topbar_target, expected_id);
            });
        }
    }

    #[test]
    fn rendered_journal_open_button_keeps_drawn_doc_id_when_smaller_id_is_added_before_click() {
        let platform = HeadlessPlatform::new(1100, 760, 1.0);
        let app: ApplicationHandle =
            Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle: WindowHandle<DesktopShellView> = app.update(|cx| {
            register_desktop_fonts(cx).expect("desktop fonts");
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(1100.0), px(760.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| {
                    cx.new(|cx| {
                        let mut state =
                            DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
                        state.navigate_active_pane(DesktopRoute::Journals);
                        DesktopShellView::new(state, cx)
                    })
                },
            )
            .expect("desktop window")
        });
        let window: HeadlessWindow = platform
            .windows()
            .into_iter()
            .next()
            .expect("headless window");
        window.request_frame();

        let (shell_entity, drawn_id, open_center) = app.update(|cx| {
            handle
                .update(cx, |shell, window, cx| {
                    let open_btn = &window.frame_snapshot().elements["desktop.journals.open"];
                    let bounds = open_btn.bounds;
                    let drawn_id = shell
                        .state
                        .store
                        .journal_docs()
                        .into_iter()
                        .find(|doc| doc.journal_date.as_deref() == Some("2026-12-02"))
                        .expect("seeded today journal")
                        .id
                        .clone();
                    assert_eq!(drawn_id, "doc-journal-today");
                    assert_eq!(
                        open_btn.text.as_deref(),
                        Some(shell.state.store.docs[&drawn_id].meta.title.as_str())
                    );
                    (
                        cx.entity(),
                        drawn_id,
                        point(
                            px(bounds.x + bounds.width * 0.5),
                            px(bounds.y + bounds.height * 0.5),
                        ),
                    )
                })
                .expect("view")
        });

        let smaller_id = app.update(|cx| {
            shell_entity.update(cx, |shell, _| {
                let inserted = shell.state.store.create_doc(
                    "Journal 2026-12-02 Earlier ID",
                    DocMode::Page,
                    Some("2026-12-02".to_owned()),
                    1_000,
                );
                assert!(inserted < drawn_id);
                inserted
            })
        });

        // Click the button drawn for `drawn_id` before any re-render: it must still open `drawn_id`.
        window.simulate_click(open_center);
        window.request_frame();
        app.update(|cx| {
            assert_eq!(
                shell_entity
                    .read(cx)
                    .state
                    .split
                    .active()
                    .active_route()
                    .doc_id(),
                Some(drawn_id.as_str())
            );
        });

        // After re-rendering Journals and trashing `drawn_id`, fallback still picks `smaller_id`.
        app.update(|cx| {
            shell_entity.update(cx, |shell, cx| {
                shell.state.navigate_active_pane(DesktopRoute::Journals);
                cx.notify();
            });
        });
        window.request_frame();
        let next_center = app.update(|cx| {
            handle
                .update(cx, |shell, window, _| {
                    let open_btn = &window.frame_snapshot().elements["desktop.journals.open"];
                    assert_eq!(
                        open_btn.text.as_deref(),
                        Some(shell.state.store.docs[&smaller_id].meta.title.as_str())
                    );
                    let bounds = open_btn.bounds;
                    point(
                        px(bounds.x + bounds.width * 0.5),
                        px(bounds.y + bounds.height * 0.5),
                    )
                })
                .expect("view")
        });
        app.update(|cx| {
            shell_entity.update(cx, |shell, _| {
                assert!(shell.state.trash_doc(&smaller_id));
            });
        });
        window.simulate_click(next_center);
        window.request_frame();
        app.update(|cx| {
            assert_eq!(
                shell_entity
                    .read(cx)
                    .state
                    .split
                    .active()
                    .active_route()
                    .doc_id(),
                Some(drawn_id.as_str())
            );
        });
    }
}
