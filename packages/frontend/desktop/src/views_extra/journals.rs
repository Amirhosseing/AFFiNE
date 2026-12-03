use std::collections::BTreeSet;

use affine_client::nav::{LocationChoice, LocationRef};
use blocksuite_editor::{block_flow::civil_from_days, database::parse_date_input_ms};
use ui::{
    App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, SnapshotId, Stateful, StatefulInteractiveElement,
    Styled, Window, div, px, svg,
};
use ui_tokens::FONT_SANS;

use super::{PaneLocation, button, button_with_fill, max_width, vertical_scroll};
use crate::{
    DesktopAppState, DesktopFlexExt, DesktopPalette, JOURNAL_ICON_SVG,
    split_view::{DesktopRoute, PaneState},
    workbench::DesktopShellView,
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
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

pub(crate) fn render_journals(
    pane_idx: usize,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    ui::ViewElement::new(JournalPlaceholder {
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

fn weekday(day: i64) -> usize {
    (day + 4).rem_euclid(7) as usize
}

fn week_start(day: i64) -> i64 {
    day - weekday(day) as i64
}

fn month_start(day: i64) -> i64 {
    day - i64::from(civil_from_days(day).2) + 1
}

fn next_month(day: i64) -> i64 {
    month_start(month_start(day) + 32)
}

struct JournalPlaceholder {
    pane_idx: usize,
    palette: DesktopPalette,
    shell: Entity<DesktopShellView>,
}

impl RenderOnce for JournalPlaceholder {
    fn render(self, _: &mut Window, app: &mut App) -> impl IntoElement {
        let shell = self.shell.read(app);
        let Some(location) = PaneLocation::read(shell, self.pane_idx) else {
            return div().into_any_element();
        };
        let date = shell
            .state
            .journal_date(&shell.state.split.panes[self.pane_idx]);
        let Some(day) = parse_day(date) else {
            return div().child("Journal date unavailable.").into_any_element();
        };
        let palette = self.palette;
        let writable = !shell.state.store.is_readonly_sqlite();
        let create = button_with_fill(
            "desktop.journals.create",
            if date == shell.state.today_date {
                "Create today's journal"
            } else {
                "Create journal"
            },
            palette,
            writable,
            Some(palette.accent),
        )
        .snapshot("desktop.journals.create", Some("desktop.journals.view"));
        let create = if writable {
            let date = date.to_owned();
            create.on_click(journal_action(&self.shell, &location, move |state| {
                state.create_journal(&date);
            }))
        } else {
            create
        };
        let (year, month, number) = civil_from_days(day);
        let scroll_key = location.key("desktop.journals.scroll");
        let mut placeholder = div()
            .h(px(200.0))
            .border_1()
            .border_color(palette.border)
            .rounded(px(8.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .child(
                div()
                    .size(px(36.0))
                    .rounded(px(18.0))
                    .bg(palette.bg_pill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .data(JOURNAL_ICON_SVG)
                            .size(px(20.0))
                            .text_color(palette.text_secondary),
                    ),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(palette.text_muted)
                    .child("No journal for this day"),
            )
            .child(create);
        placeholder.style().border_style = Some(ui::BorderStyle::Dashed);
        let body = max_width(div().w_full(), px(944.0))
            .p(px(32.0))
            .flex()
            .flex_col()
            .gap(px(28.0))
            .child(
                div()
                    .text_size(px(40.0))
                    .font_weight(FontWeight::BOLD)
                    .child(format!(
                        "{}, {} {number}, {year}",
                        WEEKDAYS[weekday(day)],
                        MONTHS[month as usize - 1],
                    )),
            )
            .child(placeholder);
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

fn journal_action<F: Fn(&mut DesktopAppState) + 'static>(
    shell: &Entity<DesktopShellView>,
    location: &PaneLocation,
    action: F,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<F> {
    let shell = shell.clone();
    let location = location.clone();
    move |_, _, app| {
        shell.update(app, |shell, cx| {
            if let Some(pane) = location.pane_index(shell) {
                shell.sync_editors(cx);
                shell.state.split.focus_pane(pane);
                action(&mut shell.state);
                cx.notify();
            }
        });
    }
}

impl DesktopAppState {
    pub(crate) fn journal_date<'a>(&'a self, pane: &'a PaneState) -> &'a str {
        if let Some(id) = pane.active_route().doc_id()
            && let Some(date) = self
                .store
                .get_doc(id)
                .and_then(|e| e.meta.journal_date.as_deref())
        {
            return date;
        }
        if pane.active_route() == &DesktopRoute::Journals
            && let Some(LocationChoice::Location(LocationRef::JournalDate(date))) =
                pane.history.current().and_then(|entry| entry.pick.as_ref())
        {
            return date;
        }
        &self.today_date
    }
}

impl DesktopShellView {
    pub(crate) fn journal_week_picker(
        pane_idx: usize,
        width: f32,
        show_doc_today: bool,
        split_visible: bool,
        palette: DesktopPalette,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        // Keep one pixel between the split indicator and the calendar after layout snapping.
        div()
            .min_w_0()
            .pt(px(if split_visible { 2.0 } else { 0.0 }))
            .overflow_hidden()
            .child(ui::ViewElement::new(CalendarView {
                kind: CalendarKind::Week {
                    pane_idx,
                    width,
                    show_doc_today,
                },
                palette,
                shell: cx.entity(),
            }))
    }
}

pub(super) fn journal_month_picker(
    palette: DesktopPalette,
    cx: &Context<DesktopShellView>,
) -> impl IntoElement + use<> {
    ui::ViewElement::new(CalendarView {
        kind: CalendarKind::Month,
        palette,
        shell: cx.entity(),
    })
}

enum CalendarKind {
    Week {
        pane_idx: usize,
        width: f32,
        show_doc_today: bool,
    },
    Month,
}

struct CalendarView {
    kind: CalendarKind,
    palette: DesktopPalette,
    shell: Entity<DesktopShellView>,
}

impl RenderOnce for CalendarView {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let shell = self.shell.read(app);
        let (index, width, prefix) = match self.kind {
            CalendarKind::Week {
                pane_idx, width, ..
            } => {
                let prefix = if pane_idx == 0 {
                    String::from("desktop.topbar")
                } else {
                    format!("desktop.pane.{pane_idx}.topbar")
                };
                (pane_idx, width, prefix)
            }
            CalendarKind::Month => (
                shell.state.split.active_pane,
                0.0,
                "desktop.inspector.journal".into(),
            ),
        };
        let Some(location) = PaneLocation::read(shell, index) else {
            return div().into_any_element();
        };
        let pane = &shell.state.split.panes[index];
        let Some(today) = parse_day(&shell.state.today_date) else {
            return div().into_any_element();
        };
        let placeholder = pane.active_route() == &DesktopRoute::Journals;
        let selected = parse_day(shell.state.journal_date(pane)).unwrap_or(today);
        let key: SharedString = format!("{}.{selected}", location.key(&prefix)).into();
        let cursor = window.use_keyed_state(key, app, |_, _| selected);
        let day = *cursor.read(app);
        let shell = self.shell.read(app);
        let palette = self.palette;
        let (_, month_number, _) = civil_from_days(day);
        let select = |target| {
            journal_action(&self.shell, &location, move |state| {
                state.select_journal_date(&iso_date(target))
            })
        };
        let browse = |target| {
            let cursor = cursor.clone();
            move |_: &ClickEvent, _: &mut Window, app: &mut App| {
                cursor.update(app, |cursor, cx| {
                    *cursor = target;
                    cx.notify();
                });
            }
        };
        let control = |id: ElementId, snapshot: SnapshotId, label, enabled| {
            button(id, label, palette, enabled).snapshot(snapshot, None)
        };
        if let CalendarKind::Week { show_doc_today, .. } = self.kind {
            let show_today = if placeholder {
                selected != today && width >= 120.0
            } else {
                show_doc_today
            };
            let size_factor = ((width - 180.0) / 180.0).clamp(0.0, 1.0);
            let cell_width = (20.0 + 14.0 * size_factor).floor();
            let arrow_width = (14.0 + 10.0 * size_factor).floor();
            let today_width = (46.0 + 8.0 * size_factor).floor();
            let gap = 2.0;
            let reserve =
                2.0 * arrow_width + gap + if show_today { today_width + gap } else { 0.0 };
            let count = (((width - reserve) / (cell_width + gap)) as i64).clamp(1, 7);
            let start = week_start(day);
            let first = (day - count / 2).clamp(start, start + 7 - count);
            let browse_step = |direction: i64| {
                if count == 7 {
                    day + 7 * direction
                } else if direction < 0 && first == start {
                    start - count + count / 2
                } else if direction > 0 && first + count == start + 7 {
                    start + 7 + count / 2
                } else {
                    (day + count * direction).clamp(start, start + 6)
                }
            };
            let week = div()
                .id(("calendar-week", index))
                .snapshot(ui::snap_id!("{prefix}.journal_week"), None)
                .flex()
                .items_center()
                .gap(px(gap))
                .child(
                    control(
                        "calendar-back".into(),
                        ui::snap_id!("{prefix}.journal_previous"),
                        "‹",
                        true,
                    )
                    .px(px(0.0))
                    .w(px(arrow_width))
                    .on_click(browse(browse_step(-1))),
                )
                .children((first..first + count).map(|target| {
                    let label =
                        &WEEKDAYS[weekday(target)][..if cell_width >= 30.0 { 3 } else { 1 }];
                    let date = civil_from_days(target).2;
                    day_button(
                        ui::snap_id!("{prefix}.day.{}", iso_date(target)),
                        target,
                        selected,
                        today,
                        true,
                        palette,
                    )
                    .w(px(cell_width))
                    .h(px(38.0))
                    .child(div().text_size(px(10.0)).child(label))
                    .child(date.to_string())
                    .on_click(select(target))
                }))
                .child(
                    control(
                        "calendar-forward".into(),
                        ui::snap_id!("{prefix}.journal_next"),
                        "›",
                        true,
                    )
                    .px(px(0.0))
                    .w(px(arrow_width))
                    .on_click(browse(browse_step(1))),
                );
            let mut row = div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(gap))
                .child(week);
            if show_today {
                let enabled = placeholder
                    || !shell.state.store.is_readonly_sqlite()
                    || shell
                        .state
                        .journal_doc_id(&shell.state.today_date)
                        .is_some();
                let today_button = control(
                    ("calendar-week-today", index).into(),
                    ui::snap_id!("{prefix}.today"),
                    "Today",
                    enabled,
                )
                .px(px(0.0))
                .w(px(today_width));
                row = row.child(if enabled {
                    today_button.on_click(journal_action(&self.shell, &location, move |state| {
                        if placeholder {
                            state.select_journal_date(&state.today_date.clone());
                        } else {
                            state.replace_with_today_journal();
                        }
                    }))
                } else {
                    today_button
                });
            }
            return row.into_any_element();
        }

        let (year, _, _) = civil_from_days(day);
        let title = format!("{} {year}", MONTHS[month_number as usize - 1]);
        let dates: BTreeSet<&str> = shell
            .state
            .store
            .docs
            .values()
            .filter(|entry| !entry.meta.trashed)
            .filter_map(|entry| entry.meta.journal_date.as_deref())
            .collect();
        let reset_month = browse(today);
        let select_today = select(today);
        let previous = month_start(month_start(day) - 1);
        let next = next_month(day);
        let start = week_start(month_start(day));
        let end = week_start(next - 1) + 7;
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .text_color(palette.text_primary)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        control(
                            "calendar-month-back".into(),
                            ui::snap_id!("desktop.inspector.journal.previous"),
                            "‹",
                            true,
                        )
                        .on_click(browse(previous)),
                    )
                    .child(
                        control(
                            "calendar-month-today".into(),
                            ui::snap_id!("desktop.inspector.journal.today"),
                            "Today",
                            true,
                        )
                        .on_click(move |event, window, app| {
                            reset_month(event, window, app);
                            select_today(event, window, app);
                        }),
                    )
                    .child(
                        control(
                            "calendar-month-forward".into(),
                            ui::snap_id!("desktop.inspector.journal.next"),
                            "›",
                            true,
                        )
                        .on_click(browse(next)),
                    ),
            )
            .child(div().flex().gap(px(4.0)).children(WEEKDAYS.map(|label| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .text_size(px(11.0))
                    .text_color(palette.text_secondary)
                    .child(&label[..3])
            })))
            .children((start..end).step_by(7).map(|week| {
                div()
                    .flex()
                    .gap(px(4.0))
                    .children((week..week + 7).map(|target| {
                        let (_, target_month, number) = civil_from_days(target);
                        let in_month = target_month == month_number;
                        let date = iso_date(target);
                        let has_doc = dates.contains(date.as_str());
                        day_button(
                            ui::snap_id!("desktop.inspector.journal.day.{date}"),
                            target,
                            selected,
                            today,
                            in_month,
                            palette,
                        )
                        .flex_1()
                        .min_w_0()
                        .h(px(36.0))
                        .child(number.to_string())
                        .gap(px(2.0))
                        .child(div().size(px(4.0)).rounded(px(2.0)).bg(if !has_doc {
                            ui::transparent_black()
                        } else if target == selected {
                            ui::white()
                        } else {
                            palette.accent
                        }))
                        .on_click(select(target))
                    }))
            }))
            .into_any_element()
    }
}

fn day_button(
    snapshot: SnapshotId,
    day: i64,
    selected: i64,
    today: i64,
    in_month: bool,
    palette: DesktopPalette,
) -> Stateful<Div> {
    div()
        .id(("calendar-date", day as u64))
        .snapshot(snapshot, None)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .rounded(px(6.0))
        .tab_stop(true)
        .cursor_pointer()
        .hover(move |style| {
            style.bg(if day == selected {
                palette.accent
            } else {
                palette.hover_color
            })
        })
        .focus_visible(move |style| style.border_1().border_color(palette.accent))
        .bg(if day == selected {
            palette.accent
        } else {
            ui::transparent_black()
        })
        .text_size(px(13.0))
        .text_color(if day == selected {
            ui::white()
        } else if day == today {
            palette.accent
        } else if in_month {
            palette.text_primary
        } else {
            palette.text_muted
        })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use affine_store::directory::DocMode;
    use ui::{
        AppContext, Application, ApplicationHandle, Bounds, FrameSnapshot, HeadlessPlatform,
        HeadlessWindow, WindowBounds, WindowHandle, WindowOptions, point, size,
    };
    use ui_tokens::ThemeMode;

    use super::*;
    use crate::{register_desktop_fonts, sqlite_loader::SqliteLazyBacking};

    const TODAY: &str = "2026-12-02";
    const YESTERDAY: &str = "2026-12-01";

    struct TestShell {
        app: ApplicationHandle,
        platform: std::rc::Rc<HeadlessPlatform>,
        window: HeadlessWindow,
        handle: WindowHandle<DesktopShellView>,
    }

    impl TestShell {
        fn open(mut state: DesktopAppState, width: u32) -> Self {
            state.web_chrome = true;
            let platform = HeadlessPlatform::new(width, 800, 1.0);
            let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
            let handle = app.update(|cx| {
                register_desktop_fonts(cx).unwrap();
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.0), px(0.0)),
                            size(px(width as f32), px(800.0)),
                        ))),
                        ..WindowOptions::default()
                    },
                    |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
                )
                .unwrap()
            });
            let window = platform.windows().pop().unwrap();
            Self {
                app,
                platform,
                window,
                handle,
            }
        }

        fn resize(&self, width: u32, height: u32) {
            let mut window = self.window.clone();
            ui::PlatformWindow::resize(&mut window, size(px(width as f32), px(height as f32)));
        }

        fn split_journal(&self) {
            self.click("desktop.topbar.more");
            self.click("desktop.header.menu.split");
            self.state(|state| assert_eq!(state.split.panes.len(), 2));
        }

        fn frame(&self) -> FrameSnapshot {
            self.platform.run_until_parked();
            self.app.update(|cx| {
                self.handle
                    .update(cx, |_, window, _| window.refresh())
                    .unwrap()
            });
            self.window.request_frame();
            self.app.update(|cx| {
                self.handle
                    .update(cx, |_, window, _| window.frame_snapshot().clone())
                    .unwrap()
            })
        }

        #[track_caller]
        fn click(&self, id: &str) {
            let snapshot = self.frame();
            let button = snapshot.elements.get(id).unwrap_or_else(|| {
                panic!(
                    "missing {id}, available elements: {:?}",
                    snapshot.elements.keys()
                )
            });
            assert!(button.interactive, "{id} must accept clicks");
            let bounds = button.bounds;
            self.window.simulate_click(point(
                px(bounds.x + bounds.width * 0.5),
                px(bounds.y + bounds.height * 0.5),
            ));
            self.frame();
        }

        fn state<R>(&self, action: impl FnOnce(&mut DesktopAppState) -> R) -> R {
            self.app.update(|cx| {
                self.handle
                    .update(cx, |shell, _, cx| {
                        let result = action(&mut shell.state);
                        cx.notify();
                        result
                    })
                    .unwrap()
            })
        }
    }

    fn seeded(readonly: bool) -> DesktopAppState {
        let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, TODAY);
        if readonly {
            mark_readonly(&mut state);
        }
        state
    }

    fn mark_readonly(state: &mut DesktopAppState) {
        state.store.sqlite_backing = Some(SqliteLazyBacking::new(
            PathBuf::from("readonly.affine"),
            "ws-ro",
            0,
        ));
    }

    fn assert_doc(shell: &TestShell, id: &str) {
        shell.state(|state| assert_eq!(state.split.active().active_route().doc_id(), Some(id)));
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
    fn journal_entry_points_open_the_same_existing_document_in_writable_and_readonly_workspaces() {
        for readonly in [false, true] {
            let mut state = seeded(false);
            let yesterday =
                state
                    .store
                    .create_doc("Yesterday", DocMode::Page, Some(YESTERDAY.into()), 1_000);
            let first = state
                .store
                .create_doc("Today", DocMode::Page, Some(TODAY.into()), 1_001);
            assert!(first.as_str() < "doc-journal-today");
            if readonly {
                mark_readonly(&mut state);
            }
            state.navigate_active_pane(DesktopRoute::AllDocs);
            let shell = TestShell::open(state, 1280);

            shell.click("desktop.sidebar.journals");
            assert_doc(&shell, &first);
            shell.state(|state| {
                assert!(state.split.active_mut().go_back());
                assert_eq!(state.split.active().active_route(), &DesktopRoute::AllDocs);
                state.navigate_active_pane(DesktopRoute::Doc(yesterday.clone()));
            });
            shell.click("desktop.topbar.day.2026-12-02");
            assert_doc(&shell, &first);

            shell.state(|state| state.navigate_active_pane(DesktopRoute::Doc(yesterday.clone())));
            shell.click("desktop.topbar.today");
            assert_doc(&shell, &first);

            shell.state(|state| state.navigate_active_pane(DesktopRoute::AllDocs));
            shell.click("desktop.topbar.inspector_toggle");
            shell.click("desktop.inspector.tab.journal");
            shell.click("desktop.inspector.journal.day.2026-12-02");
            assert_doc(&shell, &first);
        }
    }

    #[test]
    fn empty_journal_waits_for_create_and_never_writes_on_readonly() {
        for readonly in [false, true] {
            let mut state = seeded(readonly);
            state.store.docs.remove("doc-journal-today");
            state.navigate_active_pane(DesktopRoute::AllDocs);
            let count = state.store.docs.len();
            let clock = state.logical_clock_ms;
            let shell = TestShell::open(state, 1280);
            shell.click("desktop.sidebar.journals");
            assert!(
                shell
                    .frame()
                    .elements
                    .contains_key("desktop.topbar.journal_week")
            );
            shell.state(|state| {
                assert_eq!(state.split.active().active_route(), &DesktopRoute::Journals);
                assert_eq!(state.store.docs.len(), count);
                assert_eq!(state.logical_clock_ms, clock);
            });

            shell.click("desktop.topbar.inspector_toggle");
            shell.click("desktop.inspector.tab.journal");
            shell.click("desktop.inspector.journal.next");
            assert!(
                shell
                    .frame()
                    .elements
                    .contains_key("desktop.inspector.journal.day.2027-01-01")
            );
            shell.click("desktop.inspector.journal.previous");
            shell.click("desktop.inspector.journal.day.2026-12-03");
            shell.state(|state| {
                assert_eq!(state.journal_date(state.split.active()), "2026-12-03");
                assert!(state.split.active_mut().go_back());
                assert_eq!(state.journal_date(state.split.active()), TODAY);
            });

            shell.click("desktop.topbar.journal_previous");
            assert!(
                shell
                    .frame()
                    .elements
                    .contains_key("desktop.topbar.day.2026-11-25")
            );
            shell.click("desktop.topbar.journal_next");
            shell.click("desktop.topbar.day.2026-12-01");
            assert_eq!(
                shell.state(|state| state.journal_date(state.split.active()).to_owned()),
                YESTERDAY
            );
            assert!(shell.frame().elements["desktop.topbar.today"].interactive);
            shell.click("desktop.topbar.today");
            shell.state(|state| {
                let pane = state.split.active();
                assert_eq!(pane.active_route(), &DesktopRoute::Journals);
                assert_eq!(state.journal_date(pane), TODAY);
                assert_eq!(state.store.docs.len(), count);
            });
            assert_eq!(
                shell.frame().elements["desktop.journals.create"].interactive,
                !readonly
            );
            if readonly {
                shell.state(|state| {
                    assert!(state.open_today_journal().is_empty());
                    assert_eq!(state.store.docs.len(), count);
                });
            } else {
                shell.click("desktop.journals.create");
                shell.state(|state| {
                    assert_eq!(state.store.docs.len(), count + 1);
                    assert_eq!(
                        state.split.active().active_route().doc_id(),
                        state.journal_doc_id(TODAY),
                    );
                    assert!(state.journal_doc_id(TODAY).is_some());
                    assert!(state.split.active_mut().go_back());
                    assert_eq!(state.journal_date(state.split.active()), YESTERDAY);
                });
            }
        }
    }

    #[test]
    fn document_header_today_replaces_history_and_respects_readonly() {
        for (readonly, today_exists) in [(false, false), (true, false), (true, true)] {
            let mut state = seeded(false);
            if !today_exists {
                state.store.docs.remove("doc-journal-today");
            }
            let yesterday =
                state
                    .store
                    .create_doc("Yesterday", DocMode::Page, Some(YESTERDAY.into()), 1_000);
            if readonly {
                mark_readonly(&mut state);
            }
            state.navigate_active_pane(DesktopRoute::AllDocs);
            state.navigate_active_pane(DesktopRoute::Doc(yesterday.clone()));
            let count = state.store.docs.len();
            let shell = TestShell::open(state, 1280);
            let enabled = !readonly || today_exists;
            assert_eq!(
                shell.frame().elements["desktop.topbar.today"].interactive,
                enabled
            );
            if enabled {
                shell.click("desktop.topbar.today");
                shell.state(|state| {
                    let today = state.journal_doc_id(TODAY).unwrap();
                    assert_eq!(state.split.active().active_route().doc_id(), Some(today));
                    assert_eq!(state.store.docs.len(), count + usize::from(!today_exists));
                    assert!(state.split.active_mut().go_back());
                    assert_eq!(state.split.active().active_route(), &DesktopRoute::AllDocs);
                });
            } else {
                assert_doc(&shell, &yesterday);
            }
        }
    }

    #[test]
    fn readonly_journal_split_indicator_focuses_the_right_pane_without_navigation() {
        let mut state = seeded(false);
        let yesterday =
            state
                .store
                .create_doc("Yesterday", DocMode::Page, Some(YESTERDAY.into()), 1_000);
        mark_readonly(&mut state);
        state.navigate_active_pane(DesktopRoute::Doc(yesterday.clone()));
        let shell = TestShell::open(state, 1280);
        shell.state(|state| state.web_chrome = false);
        shell.split_journal();
        shell.resize(768, 800);
        let frame = shell.frame();
        let pane = frame.elements["desktop.pane.1"].bounds;
        let dot = frame.elements["desktop.pane.1.topbar.split_indicator"].bounds;
        assert_eq!((pane.x, pane.width), (508.0, 260.0));
        let x = dot.x + dot.width / 2.0;
        assert_eq!((x, dot.y), (638.0, 40.0));

        for start in [0, 1] {
            for y in [dot.y + dot.height / 2.0, 46.0] {
                let history = shell.state(|state| {
                    state.split.focus_pane(start);
                    state.split.panes[1].history.clone()
                });
                shell.frame();
                shell.window.simulate_click(point(px(x), px(y)));
                shell.frame();
                shell.state(|state| {
                    assert_eq!(state.split.active_pane, 1, "start={start}, y={y}");
                    assert_eq!(
                        state.split.active().active_route().doc_id(),
                        Some(yesterday.as_str())
                    );
                    assert_eq!(state.split.panes[1].history, history);
                });
            }
        }
    }

    #[test]
    fn journal_header_controls_fit_the_pane_and_keep_actions_available() {
        for readonly in [false, true] {
            for split_open in [false, true] {
                for (width, sidebar_width) in [
                    (299, 0),
                    (300, 0),
                    (310, 0),
                    (320, 0),
                    (340, 0),
                    (359, 0),
                    (360, 0),
                    (390, 0),
                    (399, 0),
                    (400, 0),
                    (459, 0),
                    (460, 0),
                    (499, 0),
                    (500, 0),
                    (504, 0),
                    (524, 0),
                    (639, 0),
                    (640, 0),
                    (768, 0),
                    (768, 240),
                    (768, 248),
                    (1280, 0),
                    (1280, 248),
                ] {
                    let case = format!(
                        "window {width}px, sidebar {sidebar_width}px, readonly {readonly}, split {split_open}"
                    );
                    let mut state = seeded(false);
                    state.sidebar.open = sidebar_width > 0;
                    if sidebar_width > 0 {
                        state.sidebar.width = sidebar_width as f32;
                    }
                    let yesterday = state.store.create_doc(
                        "Yesterday",
                        DocMode::Page,
                        Some(YESTERDAY.into()),
                        1_000,
                    );
                    if readonly {
                        mark_readonly(&mut state);
                    }
                    state.navigate_active_pane(DesktopRoute::Doc(yesterday.clone()));
                    let shell = TestShell::open(state, 1280);
                    if split_open {
                        shell.split_journal();
                    }
                    shell.resize(width, 800);
                    assert_doc(&shell, &yesterday);
                    let active = shell.state(|state| state.split.active_pane);
                    let frame = shell.frame();
                    assert_eq!(
                        frame.elements.contains_key("desktop.topbar.sidebar_toggle"),
                        sidebar_width == 0,
                        "{case}"
                    );
                    let visible: Vec<_> = (0..=usize::from(split_open))
                        .filter(|index| {
                            frame
                                .elements
                                .contains_key(&format!("desktop.pane.{index}"))
                        })
                        .collect();
                    let folded = width < 640;
                    assert_eq!(
                        visible.len(),
                        1 + usize::from(split_open && !folded),
                        "{case}"
                    );

                    for (position, &index) in visible.iter().enumerate() {
                        let prefix = if index == 0 {
                            "desktop.topbar".into()
                        } else {
                            format!("desktop.pane.{index}.topbar")
                        };
                        let pane = frame.elements[&format!("desktop.pane.{index}")].bounds;
                        let pane_width = (width - sidebar_width) as f32 / visible.len() as f32;
                        assert_eq!(
                            pane.x,
                            sidebar_width as f32 + position as f32 * pane_width,
                            "{case}"
                        );
                        assert_eq!(pane.width, pane_width, "{case}");
                        assert_journal_header(
                            &frame,
                            &prefix,
                            pane,
                            [
                                ("today", pane.width >= 300.0),
                                ("more", true),
                                ("inspector_toggle", position + 1 == visible.len()),
                                ("close_split", split_open),
                                ("share", !split_open && pane.width >= 500.0),
                            ],
                            position == 0 && sidebar_width == 0,
                            readonly,
                            &case,
                        );
                        if split_open {
                            let indicator =
                                frame.elements[&format!("{prefix}.split_indicator")].bounds;
                            assert_eq!(indicator.height, 6.0, "{case}");
                            let scope = format!("{prefix}.");
                            for (id, element) in &frame.elements {
                                let Some(name) = id.strip_prefix(scope.as_str()) else {
                                    continue;
                                };
                                if name.starts_with("day.")
                                    || matches!(
                                        name,
                                        "journal_week"
                                            | "journal_previous"
                                            | "journal_next"
                                            | "today"
                                    )
                                {
                                    let bounds = element.bounds;
                                    assert!(
                                        indicator.right() <= bounds.x
                                            || bounds.right() <= indicator.x
                                            || indicator.bottom() <= bounds.y
                                            || bounds.bottom() <= indicator.y,
                                        "{id} overlaps the split indicator: {case}"
                                    );
                                }
                            }
                        }
                    }

                    let prefix = if active == 0 {
                        "desktop.topbar".into()
                    } else {
                        format!("desktop.pane.{active}.topbar")
                    };
                    if frame.elements.contains_key(&format!("{prefix}.today")) {
                        shell.click(&format!("{prefix}.today"));
                        assert!(
                            !shell.frame().elements.contains_key("desktop.header.menu"),
                            "Today opened More: {case}"
                        );
                        shell.state(|state| {
                            assert_eq!(state.split.active_pane, active, "{case}");
                            assert_eq!(
                                state.split.active().active_route().doc_id(),
                                Some("doc-journal-today"),
                                "{case}"
                            );
                        });
                    }
                    shell.click(&format!("{prefix}.more"));
                    let menu = shell.frame();
                    assert!(
                        menu.elements.contains_key("desktop.header.menu.favorite"),
                        "{case}"
                    );
                    assert!(
                        menu.elements.contains_key("desktop.header.menu.doc_info"),
                        "{case}"
                    );
                }
            }
        }
    }

    fn assert_journal_header(
        frame: &FrameSnapshot,
        prefix: &str,
        pane: ui::SnapshotRect,
        actions: [(&str, bool); 5],
        sidebar_toggle: bool,
        readonly: bool,
        case: &str,
    ) {
        let elements = &frame.elements;
        for (name, visible) in actions.into_iter().chain([
            ("journal_previous", true),
            ("journal_next", true),
            ("mode.page", true),
            ("mode.edgeless", true),
        ]) {
            let id = format!("{prefix}.{name}");
            assert_eq!(
                elements.get(&id).map(|el| el.interactive),
                visible.then_some(true),
                "{id}: {case}"
            );
        }
        let sidebar = "desktop.topbar.sidebar_toggle";
        if sidebar_toggle {
            assert!(elements[sidebar].interactive, "{case}");
        }
        assert_eq!(
            elements.contains_key(&format!("{prefix}.readonly_sqlite_badge")),
            readonly,
            "{case}"
        );
        for name in ["favorite", "doc_info"] {
            assert!(
                !elements.contains_key(&format!("{prefix}.{name}")),
                "{name}: {case}"
            );
        }

        let fits = |outer: ui::SnapshotRect, inner: ui::SnapshotRect| {
            inner.x >= outer.x - 0.5
                && inner.right() <= outer.right() + 0.5
                && inner.y >= outer.y - 0.5
                && inner.bottom() <= outer.bottom() + 0.5
        };
        let week = elements[&format!("{prefix}.journal_week")].bounds;
        let mode = elements[&format!("{prefix}.mode_switch")].bounds;
        let mut controls = Vec::new();
        let mut days = 0;
        for el in elements.values() {
            let name = if el.id == sidebar {
                if !sidebar_toggle {
                    continue;
                }
                "sidebar_toggle"
            } else if let Some(name) = el
                .id
                .strip_prefix(prefix)
                .and_then(|id| id.strip_prefix('.'))
            {
                name
            } else {
                continue;
            };
            assert!(
                fits(pane, el.bounds),
                "{} {:?} outside {pane:?}: {case}",
                el.id,
                el.bounds
            );
            assert!(
                fits(el.content_mask, el.bounds),
                "{} {:?} clipped by {:?}: {case}",
                el.id,
                el.bounds,
                el.content_mask
            );
            if name.starts_with("day.") {
                days += 1;
                assert!(el.interactive && fits(week, el.bounds), "{}: {case}", el.id);
            }
            if name.starts_with("mode.") {
                assert!(fits(mode, el.bounds), "{}: {case}", el.id);
            }
            if !matches!(name, "mode_switch" | "journal_week" | "split_indicator") {
                controls.push(el);
            }
        }
        assert!((1..=7).contains(&days), "{case}");
        controls.sort_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x));
        for pair in controls.windows(2) {
            assert!(
                pair[0].bounds.right() <= pair[1].bounds.x + 0.5,
                "{} overlaps {}: {case}",
                pair[0].id,
                pair[1].id,
            );
        }
    }

    #[test]
    fn today_opens_the_first_journal_from_another_document_on_the_same_date() {
        for readonly in [false, true] {
            let mut state = seeded(false);
            let other =
                state
                    .store
                    .create_doc("Another journal", DocMode::Page, Some(TODAY.into()), 1_000);
            let mut ids = ["doc-journal-today", &other];
            ids.sort_unstable();
            assert_eq!(state.journal_doc_id(TODAY), Some(ids[0]));
            if readonly {
                mark_readonly(&mut state);
            }
            state.navigate_active_pane(DesktopRoute::AllDocs);
            state.navigate_active_pane(DesktopRoute::Doc(ids[1].into()));
            let shell = TestShell::open(state, 500);
            shell.click("desktop.topbar.today");
            assert_doc(&shell, ids[0]);
            shell.click("desktop.topbar.today");
            assert_doc(&shell, ids[0]);
            shell.state(|state| {
                assert!(state.split.active_mut().go_back());
                assert_eq!(state.split.active().active_route(), &DesktopRoute::AllDocs);
            });
        }
    }

    #[test]
    fn picking_an_existing_journal_preserves_the_empty_date_in_single_and_split_history() {
        for split in [false, true] {
            let mut state = seeded(false);
            state.store.docs.remove("doc-journal-today");
            let yesterday =
                state
                    .store
                    .create_doc("Yesterday", DocMode::Page, Some(YESTERDAY.into()), 1_000);
            if split {
                state.open_split_edgeless_for_active_doc();
                assert_eq!(state.split.active_pane, 1);
            }
            state.navigate_active_pane(DesktopRoute::AllDocs);
            state.select_journal_date(TODAY);
            let shell = TestShell::open(state, 1280);
            let topbar = if split {
                "desktop.pane.1.topbar"
            } else {
                "desktop.topbar"
            };

            shell.click(&format!("{topbar}.inspector_toggle"));
            shell.click("desktop.inspector.tab.journal");
            shell.click("desktop.inspector.journal.day.2026-12-01");
            assert_doc(&shell, &yesterday);
            shell.state(|state| {
                assert_eq!(state.split.active_pane, usize::from(split));
                assert!(state.split.active_mut().go_back());
                let pane = state.split.active();
                assert_eq!(pane.active_route(), &DesktopRoute::Journals);
                assert_eq!(state.journal_date(pane), TODAY);
            });
        }
    }

    #[test]
    fn a_new_journal_replaces_the_placeholder_for_the_same_date() {
        for reconcile in [false, true] {
            let mut state = seeded(false);
            state.store.docs.remove("doc-journal-today");
            state.navigate_active_pane(DesktopRoute::AllDocs);
            state.select_journal_date(TODAY);
            let id =
                state
                    .store
                    .create_doc("Synced journal", DocMode::Page, Some(TODAY.into()), 1_000);
            if reconcile {
                state.reconcile_doc_routes();
            } else {
                state.select_journal_date(TODAY);
            }
            assert_eq!(
                state.split.active().active_route().doc_id(),
                Some(id.as_str())
            );
            assert!(state.split.active_mut().go_back());
            assert_eq!(state.split.active().active_route(), &DesktopRoute::AllDocs);
        }
    }

    #[test]
    fn sqlite_readonly_badge_covers_document_and_non_document_topbars() {
        for readonly in [false, true] {
            let shell = TestShell::open(seeded(readonly), 1280);
            for route in [
                DesktopRoute::Doc("doc-arch".into()),
                DesktopRoute::Doc("doc-journal-today".into()),
                DesktopRoute::AllDocs,
                DesktopRoute::Trash,
                DesktopRoute::Journals,
                DesktopRoute::Collection("col-rust-core".into()),
                DesktopRoute::Tag("rust".into()),
                DesktopRoute::Favorites,
            ] {
                shell.state(|state| {
                    if route == DesktopRoute::Journals {
                        state.select_journal_date(YESTERDAY);
                    } else {
                        state.navigate_active_pane(route.clone());
                    }
                    assert_eq!(state.split.active().active_route(), &route);
                });
                let frame = shell.frame();
                let badge = frame.elements.get("desktop.topbar.readonly_sqlite_badge");
                assert_eq!(badge.is_some(), readonly, "{route:?}");
                if let Some(badge) = badge {
                    assert!(!badge.interactive, "{route:?}");
                }
            }
        }
    }

    #[test]
    fn topbar_document_actions_follow_pane_width_and_remain_available_in_more() {
        for (width, split, show_share, show_doc_actions) in [
            (299, false, false, false),
            (300, false, false, true),
            (499, false, false, true),
            (500, false, true, true),
            (1280, true, false, true),
        ] {
            let mut state = seeded(false);
            state.navigate_active_pane(DesktopRoute::Doc("doc-arch".into()));
            if split {
                state.open_split_edgeless_for_active_doc();
                state
                    .split
                    .active_mut()
                    .set_mode(crate::split_view::DocViewMode::Page);
            }
            let shell = TestShell::open(state, width);
            let frame = shell.frame();
            for (id, expected) in [
                ("desktop.topbar.share", show_share),
                ("desktop.topbar.favorite", show_doc_actions),
                ("desktop.topbar.doc_info", show_doc_actions),
            ] {
                assert_eq!(
                    frame.elements.contains_key(id),
                    expected,
                    "{id} at {width}px"
                );
            }
            shell.click("desktop.topbar.more");
            let menu = shell.frame();
            assert_eq!(
                menu.elements.contains_key("desktop.header.menu.share"),
                !show_share
            );
            assert!(menu.elements.contains_key("desktop.header.menu.favorite"));
            if !show_doc_actions {
                shell.click("desktop.header.menu.doc_info");
                assert!(shell.frame().elements.contains_key("desktop.header.dialog"));
            } else if split {
                shell.click("desktop.header.menu.share");
                assert!(
                    shell
                        .frame()
                        .elements
                        .contains_key("desktop.header.share.copy")
                );
            }
        }
    }
}
