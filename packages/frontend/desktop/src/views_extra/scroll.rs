use std::{cell::Cell, rc::Rc};

use blocksuite_editor::scroll::{ScrollAxis, wheel_delta};
use ui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled,
    Window, canvas, div, px,
};

pub(super) fn vertical_scroll(
    id: impl Into<ElementId>,
    content: impl IntoElement,
) -> impl IntoElement {
    ui::ViewElement::new(ScrollView {
        id: id.into(),
        content: content.into_any_element(),
    })
}

struct ScrollView {
    id: ElementId,
    content: AnyElement,
}

impl RenderOnce for ScrollView {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let scroll = window.use_keyed_state(self.id.clone(), app, |_, _| 0.0_f32);
        let offset = *scroll.read(app);
        let measured = Rc::new(Cell::new(0.0_f32));
        let wheel_scroll = scroll.clone();
        let wheel_limit = Rc::clone(&measured);
        let measure = canvas(
            move |bounds, window, app| {
                let visible_height: f32 = window.content_mask().bounds.size.height.into();
                let content_height: f32 = bounds.size.height.into();
                let limit = (content_height - visible_height).max(0.0);
                measured.set(limit);
                if offset > limit {
                    window.defer(app, move |_, app| {
                        scroll.update(app, |offset, cx| {
                            if *offset > limit {
                                *offset = limit;
                                cx.notify();
                            }
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();

        div()
            .id(self.id)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .overflow_hidden()
            .on_scroll(move |event, _, app| {
                wheel_scroll.update(app, |offset, cx| {
                    let (_, dy) = wheel_delta(event, 0.0);
                    let mut axis = ScrollAxis::new(*offset, wheel_limit.get());
                    if axis.apply(dy) {
                        *offset = axis.offset;
                        cx.stop_propagation();
                        cx.notify();
                    }
                });
            })
            .child(
                div()
                    .relative()
                    .top(px(-offset))
                    .flex_shrink(0.0)
                    .w_full()
                    .child(self.content)
                    .child(measure),
            )
    }
}
