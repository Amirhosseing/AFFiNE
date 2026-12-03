//! Shared settings navigation, scroll viewport, and form controls.

use std::{cell::Cell, rc::Rc};

use blocksuite_editor::scroll::{ScrollAxis, wheel_delta};
use ui::{
    App, Div, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, px, svg,
};

use super::{MODAL_ID, Page, SIDEBAR_WIDTH};
use crate::{
    DesktopAppState, DesktopFlexExt, DesktopPalette, doc_store::PageWidth,
    workbench::DesktopShellView,
};

pub(super) fn scroll_area(
    id: &'static str,
    state_id: &'static str,
    body: Div,
    window: &mut Window,
    app: &mut App,
) -> Stateful<Div> {
    let state = window.use_keyed_state(state_id, app, |_, _| {
        Rc::new(Cell::new(ScrollAxis::default()))
    });
    let axis = state.read(app).clone();
    let scroll = axis.clone();
    div()
        .id(id)
        .snapshot(id, Some(MODAL_ID))
        .flex()
        .flex_col()
        .min_h_0()
        .overflow_hidden()
        .on_scroll(move |event, window, app| {
            let mut scroll = axis.get();
            let (_, dy) = wheel_delta(event, 0.0);
            if scroll.apply(dy) {
                axis.set(scroll);
                window.refresh();
            }
            app.stop_propagation();
        })
        .child(ScrollBody {
            body: body.into_any_element(),
            axis: scroll,
        })
}

struct ScrollBody {
    body: ui::AnyElement,
    axis: Rc<Cell<ScrollAxis>>,
}

impl ui::Element for ScrollBody {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&ui::GlobalElementId>,
        _: Option<&ui::InspectorElementId>,
        window: &mut Window,
        app: &mut App,
    ) -> (ui::LayoutId, ()) {
        (self.body.request_layout(window, app), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&ui::GlobalElementId>,
        _: Option<&ui::InspectorElementId>,
        bounds: ui::Bounds<ui::Pixels>,
        _: &mut (),
        window: &mut Window,
        app: &mut App,
    ) {
        let max = f32::from(bounds.size.height - window.content_mask().bounds.size.height);
        let axis = ScrollAxis::new(self.axis.get().offset, max);
        self.axis.set(axis);
        window.with_element_offset(ui::point(px(0.0), px(-axis.offset)), |window| {
            self.body.prepaint(window, app);
        });
    }

    fn paint(
        &mut self,
        _: Option<&ui::GlobalElementId>,
        _: Option<&ui::InspectorElementId>,
        _: ui::Bounds<ui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        app: &mut App,
    ) {
        self.body.paint(window, app);
    }
}

pub(super) fn navigation(
    compact: bool,
    page: Page,
    selection: &Entity<Page>,
    palette: DesktopPalette,
    window: &mut Window,
    app: &mut App,
) -> impl IntoElement {
    let item = |tab: Page| {
        let selection = selection.clone();
        let button = button(tab.id())
            .bg(if page == tab {
                palette.bg_pill
            } else {
                ui::transparent_black()
            })
            .hover(move |style| style.bg(palette.bg_pill))
            .px(px(if compact { 6.0 } else { 8.0 }))
            .h(px(30.0))
            .flex_shrink(0.0)
            .text_size(px(if compact { 13.0 } else { 14.0 }))
            .gap(px(10.0))
            .on_click(move |_, _, app| {
                selection.update(app, |selection, cx| {
                    if *selection != tab {
                        *selection = tab;
                        cx.notify();
                    }
                });
            });
        (if compact {
            button
        } else {
            let icon = tab.icon();
            button.child(
                svg()
                    .data(icon.svg.as_bytes())
                    .size(px(16.0))
                    .text_color(palette.text_muted),
            )
        })
        .child(tab.labels().0)
    };
    let title = div()
        .px(px(8.0))
        .text_size(px(18.0))
        .line_height(px(26.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child("Settings");
    let nav = div()
        .flex()
        .flex_col()
        .flex_shrink(0.0)
        .bg(palette.bg_surface)
        .p(px(12.0));
    if compact {
        nav.gap(px(6.0))
            .child(title)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(4.0))
                    .children(Page::ALL.into_iter().map(item)),
            )
            .into_any_element()
    } else {
        let group = |label, tabs: &[Page]| {
            div()
                .flex()
                .flex_col()
                .flex_shrink(0.0)
                .gap(px(4.0))
                .child(
                    div()
                        .px(px(8.0))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(palette.text_muted)
                        .child(label),
                )
                .children(tabs.iter().copied().map(item))
        };
        let body = nav
            .min_h(ui::relative(1.0))
            .pt(px(18.0))
            .gap(px(16.0))
            .child(title)
            .child(group("General", &Page::GENERAL))
            .child(group("Workspace", &Page::WORKSPACE))
            .child(div().flex_1())
            .child(item(Page::About));
        scroll_area(
            "desktop.settings.navigation",
            "desktop.settings.navigation.state",
            body,
            window,
            app,
        )
        .w(px(SIDEBAR_WIDTH))
        .flex_shrink(0.0)
        .into_any_element()
    }
}

pub(super) fn button(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .snapshot(id, Some(MODAL_ID))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .cursor_pointer()
}

pub(super) fn picker<T: Copy + PartialEq + 'static>(
    shell: &Entity<DesktopShellView>,
    palette: DesktopPalette,
    choices: impl IntoIterator<Item = (&'static str, &'static str, T)>,
    selected: T,
    apply: impl Fn(&mut DesktopAppState, T) + Copy + 'static,
) -> Div {
    segmented(
        choices.into_iter().map(|(id, label, value)| {
            let shell: WeakEntity<DesktopShellView> = shell.downgrade();
            segment(id, label, selected == value, true, palette).on_click(move |_, _, app| {
                let _ = shell.update(app, |view, cx| {
                    let before = (view.state.default_doc_mode, view.state.theme_preference);
                    let before_full_width = view.state.full_width_layout();
                    apply(&mut view.state, value);
                    view.save_preferences(before);
                    view.save_full_width_preference(before_full_width);
                    cx.notify();
                });
            })
        }),
        palette,
    )
}

pub(crate) fn page_width_picker(
    shell: &Entity<DesktopShellView>,
    doc_id: &str,
    workspace: &str,
    ids: ([&'static str; 2], Option<&'static str>),
    full_width: bool,
    writable: bool,
    palette: DesktopPalette,
) -> Div {
    let ([standard, full], parent) = ids;
    segmented(
        [
            (standard, "Standard", PageWidth::Standard),
            (full, "Full width", PageWidth::Full),
        ]
        .map(|(id, label, width)| {
            let selected = (width == PageWidth::Full) == full_width;
            let item = segment(id, label, selected, writable, palette).snapshot(id, parent);
            if !writable {
                return item;
            }
            let shell = shell.downgrade();
            let doc_id = doc_id.to_owned();
            let workspace = workspace.to_owned();
            item.on_click(move |_, _, app| {
                let _ = shell.update(app, |shell, cx| {
                    if shell.state.store.active_workspace().id == workspace {
                        shell.apply_doc_page_width(&doc_id, width, cx);
                    }
                });
            })
        }),
        palette,
    )
}

pub(super) fn description_text(text: &'static str, palette: DesktopPalette) -> Div {
    div()
        .text_size(px(12.0))
        .line_height(px(20.0))
        .text_color(palette.text_muted)
        .child(text)
}

pub(super) fn section(
    title: Option<&'static str>,
    rows: impl IntoIterator<Item = Div>,
    palette: DesktopPalette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .border_t_1()
        .border_color(palette.border)
        .pt(px(20.0))
        .children(title.map(|title| {
            div()
                .text_size(px(14.0))
                .line_height(px(22.0))
                .text_color(palette.text_muted)
                .font_weight(FontWeight::MEDIUM)
                .child(title)
        }))
        .children(rows)
}

pub(super) fn value_row(
    label: &'static str,
    value: impl Into<ui::SharedString>,
    palette: DesktopPalette,
) -> Div {
    let mut value = div()
        .min_w_0()
        .text_color(palette.text_muted)
        .child(value.into());
    value.style().max_size.width = Some(ui::relative(1.0).into());
    div()
        .flex()
        .flex_wrap()
        .justify_between()
        .items_start()
        .gap(px(8.0))
        .child(div().font_weight(FontWeight::MEDIUM).child(label))
        .child(value)
}

pub(super) fn control_row(
    label: &'static str,
    description: &'static str,
    control: impl IntoElement,
    stacked: bool,
    palette: DesktopPalette,
) -> Div {
    let row = div().flex().gap(px(8.0));
    (if stacked {
        row.flex_col().items_start()
    } else {
        row.items_start().justify_between()
    })
    .child(
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(4.0))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(description_text(description, palette)),
    )
    .child(control)
}

pub(super) fn control_section(
    title: &'static str,
    label: &'static str,
    description: &'static str,
    control: impl IntoElement,
    stacked: bool,
    palette: DesktopPalette,
) -> Div {
    section(
        Some(title),
        [control_row(label, description, control, stacked, palette)],
        palette,
    )
}

pub(super) fn readonly_select(
    id: &'static str,
    value: &'static str,
    palette: DesktopPalette,
) -> Div {
    let mut capsule = div().w(px(250.0));
    capsule.style().max_size.width = Some(ui::relative(1.0).into());
    capsule
        .snapshot(id, Some(MODAL_ID))
        .flex()
        .flex_shrink(0.0)
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .h(px(32.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(palette.bg_elevated)
        .border_1()
        .border_color(palette.border)
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette.text_primary)
        .child(div().min_w_0().child(value))
        .child(
            svg()
                .data(ui_tokens::icons::ARROW_DOWN_SMALL.svg.as_bytes())
                .size(px(16.0))
                .flex_shrink(0.0)
                .text_color(palette.text_muted),
        )
}

fn segmented(children: impl IntoIterator<Item = Stateful<Div>>, palette: DesktopPalette) -> Div {
    let mut track = div().w(px(250.0));
    track.style().max_size.width = Some(ui::relative(1.0).into());
    track
        .flex()
        .flex_shrink(0.0)
        .rounded(px(10.0))
        .bg(palette.bg_pill)
        .p(px(2.0))
        .gap(px(2.0))
        .children(children)
}

fn segment(
    id: &'static str,
    label: &'static str,
    selected: bool,
    writable: bool,
    palette: DesktopPalette,
) -> Stateful<Div> {
    let fill = palette
        .bg_elevated
        .opacity(if selected { 1.0 } else { 0.0 });
    let item = button(id)
        .flex_1()
        .justify_center()
        .bg(fill)
        .h(px(28.0))
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette.text_primary)
        .child(label);
    if writable {
        item.hover(move |style| style.bg(if selected { fill } else { palette.bg_hover }))
    } else {
        item.cursor(ui::CursorStyle::Arrow).opacity(0.6)
    }
}
