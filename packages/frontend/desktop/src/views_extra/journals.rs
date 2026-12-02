use std::collections::BTreeMap;

use blocksuite_editor::{block_flow::civil_from_days, database::parse_date_input_ms};
use ui::{
    App, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Stateful, StatefulInteractiveElement, Styled, Window, div, px, svg,
};
use ui_tokens::FONT_SANS;

use super::{PaneLocation, button, button_with_fill, max_width, menu_button, vertical_scroll};
use crate::{DesktopFlexExt, DesktopPalette, JOURNAL_ICON_SVG, workbench::DesktopShellView};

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
        let docs: BTreeMap<_, _> = shell
            .state
            .store
            .journal_docs()
            .into_iter()
            .filter_map(|doc| Some((parse_day(doc.journal_date.as_deref()?)?, doc)))
            .collect();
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
                    open_journal(&shell, &location, target, false, app);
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
            body = body.child(
                button("desktop.journals.open", doc.title.clone(), palette, true)
                    .on_click(select_date(day, true)),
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
                create
                    .on_click(move |_, _, app| open_journal(&self.shell, &location, day, true, app))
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

fn day_button(
    day: i64,
    date: u32,
    (selected, today, in_month): (bool, bool, bool),
    has_doc: bool,
    palette: DesktopPalette,
) -> Stateful<Div> {
    div()
        .id(format!("desktop.journals.date.{}", iso_date(day)))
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
    create: bool,
    app: &mut App,
) {
    shell.update(app, |shell, cx| {
        let Some(pane) = location.pane_index(shell) else {
            return;
        };
        let date = iso_date(day);
        let state = &mut shell.state;
        let existing = state
            .store
            .journal_docs()
            .into_iter()
            .find(|doc| doc.journal_date.as_deref() == Some(&date))
            .map(|doc| doc.id.clone());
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
    use super::*;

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
}
