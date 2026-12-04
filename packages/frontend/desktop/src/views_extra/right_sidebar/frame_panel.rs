use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

use blocksuite_editor::{
    block_flow::FormFactor,
    edgeless::{
        EdgelessCamera, EdgelessCanvasState, EdgelessRenderInput, NavigatorMode,
        PreparedEdgelessScene, PresentationFrame, WorldRect, parse_xywh, prepare_edgeless_scene,
        presentation_frames,
    },
    scroll::{ScrollAxis, wheel_delta},
};
use blocksuite_playground_doc::read::{BlockContent, PageSnapshot};
use playground::{PlaygroundMode, PlaygroundView, edgeless::PRESENTATION_ICON};
use ui::{
    App, Bounds, ContentMask, Context, ElementId, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, RenderOnce, ScaledPixels, SharedString, StatefulInteractiveElement,
    Styled, TransformationMatrix, Window, canvas, div, point, px, size, svg,
};
use ui_kit::VirtualList;
use ui_tokens::ThemeMode;

use crate::{
    DesktopFlexExt, DesktopPalette, DocViewMode, playground_theme_for, split_view::PaneId,
    workbench::DesktopShellView,
};

const PRESENT_ID: &str = "desktop.inspector.frame.present";
const EMPTY_ID: &str = "desktop.inspector.frame.empty";
const LIST_ID: &str = "desktop.inspector.frame.list";
const PREVIEW_HEIGHT: f32 = 170.0;
const ROW_HEIGHT: f32 = 198.0;
const ROW_STRIDE: f32 = ROW_HEIGHT + 16.0;
const FIT_PADDING: f32 = 20.0;

#[derive(Default)]
struct PanelState {
    revision: Option<(u64, ThemeMode)>,
    frames: Vec<PresentationFrame>,
    preview: Option<Rc<PreparedEdgelessScene>>,
    scroll: f32,
    viewport_height: Option<f32>,
}

fn prepare_thumbnail(
    snapshot: &PageSnapshot,
    theme: ThemeMode,
    window: &Window,
) -> Rc<PreparedEdgelessScene> {
    let theme = playground_theme_for(theme);
    Rc::new(prepare_edgeless_scene(
        &mut EdgelessCanvasState::new(),
        &EdgelessRenderInput {
            snapshot,
            doc_rev: 0,
            env_rev: 0,
            preview_rev: 0,
            preedit_nonce: 0,
            theme,
            palette: &theme.palette(),
            page_titles: &BTreeMap::new(),
            images: &HashMap::new(),
            pdf_previews: None,
            doc_directory: None,
            viewport_width: 0.0,
            viewport_height: 0.0,
            direction: window.layout_direction(),
            form_factor: FormFactor::Desktop,
            utc_offset_minutes: 0,
            utc_offset_at: None,
            editing_selection: None,
            local_collapsed: None,
        },
        window,
    ))
}

pub(super) struct FramePanel {
    pub(super) shell: Entity<DesktopShellView>,
    pub(super) doc: String,
    pub(super) workspace: String,
    pub(super) scroll_key: ElementId,
    pub(super) palette: DesktopPalette,
}

#[derive(Clone)]
struct Target {
    workspace: String,
    doc: String,
    pane: PaneId,
    tab: u64,
}

impl Target {
    fn active_editor(&self, shell: &DesktopShellView, app: &App) -> Option<Entity<PlaygroundView>> {
        let pane = shell.state.split.active();
        if shell.state.store.active_workspace().id != self.workspace
            || pane.id != self.pane
            || pane.active_tab().id != self.tab
            || pane.active_route().doc_id() != Some(self.doc.as_str())
            || !shell.state.is_openable_doc(&self.doc)
        {
            return None;
        }
        let editor = shell.editor_host().pane_entity(self.pane)?;
        (editor.read(app).active_doc_id() == Some(self.doc.as_str())).then_some(editor)
    }

    fn switch_mode(
        shell: &mut DesktopShellView,
        editor: &Entity<PlaygroundView>,
        cx: &mut Context<DesktopShellView>,
    ) {
        let pane = shell.state.split.active_mut();
        if pane.active_mode() != DocViewMode::Edgeless {
            pane.set_mode(DocViewMode::Edgeless);
            cx.notify();
        }
        editor.update(cx, |editor, cx| {
            editor.set_mode_immediate(PlaygroundMode::Edgeless, cx);
        });
    }
}

impl RenderOnce for FramePanel {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let shell = self.shell.read(app);
        let pane = shell.state.split.active();
        let target = Target {
            workspace: self.workspace,
            doc: self.doc,
            pane: pane.id,
            tab: pane.active_tab().id,
        };
        let theme = shell.state.theme;
        let state = window.use_keyed_state(self.scroll_key, app, |_, _| PanelState::default());
        state.update(app, |state, cx| {
            let shell = self.shell.read(cx);
            let entry = shell.state.store.get_doc(&target.doc);
            let revision = entry.map(|entry| (entry.revision, theme));
            if revision != state.revision {
                state.revision = revision;
                state.frames = entry
                    .map(|entry| presentation_frames(&entry.snapshot))
                    .unwrap_or_default();
                state.preview = entry
                    .filter(|_| !state.frames.is_empty())
                    .map(|entry| prepare_thumbnail(&entry.snapshot, theme, window));
            }
        });
        let palette = self.palette;
        let present_target = target.clone();
        let shell = self.shell.clone();
        let header = div()
            .h(px(36.0))
            .px(px(8.0))
            .flex()
            .flex_shrink(0.0)
            .items_center()
            .justify_between()
            .gap(px(4.0))
            .text_size(px(12.0))
            .text_color(palette.text_secondary)
            .child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child("All frames"),
            )
            .child(
                div()
                    .id(PRESENT_ID)
                    .snapshot(PRESENT_ID, Some("desktop.inspector"))
                    .tab_stop(true)
                    .cursor_pointer()
                    .flex()
                    .flex_shrink(0.0)
                    .items_center()
                    .justify_center()
                    .gap(px(4.0))
                    .w(px(117.0))
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(palette.border)
                    .hover(move |style| style.bg(palette.hover_color))
                    .text_color(palette.text_primary)
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        svg()
                            .data(PRESENTATION_ICON)
                            .size(px(16.0))
                            .text_color(palette.text_secondary),
                    )
                    .child("Presentation")
                    .on_click(move |_, window, app| {
                        shell.update(app, |shell, cx| {
                            if let Some(editor) = present_target.active_editor(shell, cx) {
                                Target::switch_mode(shell, &editor, cx);
                                shell.editor_host().toggle_pane_presentation(
                                    present_target.pane,
                                    &present_target.doc,
                                    window,
                                    cx,
                                );
                            }
                        });
                    }),
            );
        let body = if state.read(app).frames.is_empty() {
            div()
                .id(EMPTY_ID)
                .snapshot(EMPTY_ID, Some("desktop.inspector"))
                .snapshot_text("No frames in this document.")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .px(px(8.0))
                .text_size(px(15.0))
                .text_color(palette.text_secondary)
                .child("Empty")
                .child("No frames in this document.")
                .into_any_element()
        } else {
            frame_list(&state, &target, &self.shell, palette, window, app).into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(body)
    }
}

fn frame_list(
    state: &Entity<PanelState>,
    target: &Target,
    shell: &Entity<DesktopShellView>,
    palette: DesktopPalette,
    window: &Window,
    app: &App,
) -> impl IntoElement {
    let data = state.read(app);
    let editor = target.active_editor(shell.read(app), app);
    let selection = editor.as_ref().and_then(|editor| {
        let editor = editor.read(app);
        (editor.mode() == PlaygroundMode::Edgeless).then(|| editor.edgeless_selection())
    });
    let measured_height = data.viewport_height;
    let viewport = measured_height.unwrap_or_else(|| f32::from(window.viewport_size().height));
    let list = VirtualList::fixed(data.frames.len(), ROW_STRIDE);
    let offset = ScrollAxis::new(data.scroll, list.total_height() - viewport).offset;
    let slice = list.window(viewport, offset, ROW_STRIDE);
    let mut rows = div()
        .w_full()
        .relative()
        .top(px(slice.leading_spacer - offset))
        .flex_shrink(0.0)
        .px(px(8.0))
        .flex()
        .flex_col();
    for index in slice.visible_range {
        let frame = &data.frames[index];
        rows = rows.child(div().h(px(ROW_STRIDE)).flex_shrink(0.0).child(frame_card(
            frame,
            index,
            selection.is_some_and(|selection| selection.contains(&frame.id)),
            data.preview.clone(),
            palette,
            target.clone(),
            shell.clone(),
        )));
    }
    let measure_state = state.clone();
    let scroll_state = state.clone();
    let total_height = list.total_height();
    div()
        .id(LIST_ID)
        .snapshot(LIST_ID, Some("desktop.inspector"))
        .relative()
        .w_full()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .on_scroll(move |event, _, app| {
            scroll_state.update(app, |data, cx| {
                let (_, dy) = wheel_delta(event, 0.0);
                let mut axis = ScrollAxis::new(
                    data.scroll,
                    total_height - data.viewport_height.unwrap_or(viewport),
                );
                if axis.apply(dy) {
                    data.scroll = axis.offset;
                    cx.stop_propagation();
                    cx.notify();
                }
            });
        })
        .child(rows)
        .child(
            canvas(
                move |bounds, window, _| {
                    let height = f32::from(bounds.size.height);
                    if measured_height != Some(height) {
                        window.on_next_frame(move |_, app| {
                            measure_state.update(app, |data, cx| {
                                data.viewport_height = Some(height);
                                data.scroll =
                                    ScrollAxis::new(data.scroll, total_height - height).offset;
                                cx.notify();
                            });
                        });
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
}

fn frame_card(
    frame: &PresentationFrame,
    index: usize,
    selected: bool,
    preview: Option<Rc<PreparedEdgelessScene>>,
    palette: DesktopPalette,
    target: Target,
    shell: Entity<DesktopShellView>,
) -> impl IntoElement {
    let id = frame.id.clone();
    let key = ui::snap_id!("desktop.inspector.frame.item.{id}");
    let title = if frame.title.is_empty() {
        SharedString::new_static("Frame")
    } else {
        SharedString::new(&frame.title)
    };
    super::max_width(div(), px(284.0))
        .id(SharedString::from(format!("frame-item-{id}")))
        .snapshot(key, Some(LIST_ID))
        .snapshot_text(title.clone())
        .tab_stop(true)
        .cursor_pointer()
        .w_full()
        .h(px(ROW_HEIGHT))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .h(px(20.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(14.0))
                .text_color(palette.text_primary)
                .child(
                    div()
                        .h(px(18.0))
                        .min_w(px(18.0))
                        .px(px(3.0))
                        .flex()
                        .flex_shrink(0.0)
                        .items_center()
                        .justify_center()
                        .rounded(px(2.0))
                        .bg(palette.text_primary)
                        .text_color(palette.bg_canvas)
                        .font_weight(FontWeight::MEDIUM)
                        .child((index + 1).to_string()),
                )
                .child(div().min_w_0().text_ellipsis().child(title)),
        )
        .child(
            div()
                .h(px(PREVIEW_HEIGHT))
                .w_full()
                .flex_shrink(0.0)
                .relative()
                .overflow_hidden()
                .rounded(px(8.0))
                .bg(palette.bg_surface)
                .border(px(if selected { 2.0 } else { 1.0 }))
                .border_color(if selected {
                    palette.accent
                } else {
                    palette.border
                })
                .children(
                    frame
                        .bounds
                        .zip(preview)
                        .map(|(frame, scene)| thumbnail(frame, scene, palette)),
                ),
        )
        .on_click(move |_, window, app| {
            shell.update(app, |shell, cx| {
                let Some(editor) = target.active_editor(shell, cx) else {
                    return;
                };
                let Some(BlockContent::Frame { xywh, .. }) = editor
                    .read(cx)
                    .page_snapshot()
                    .and_then(|snapshot| snapshot.block(&id))
                    .map(|block| &block.content)
                else {
                    return;
                };
                let bounds = parse_xywh(xywh);
                Target::switch_mode(shell, &editor, cx);
                editor.update(cx, |editor, cx| {
                    editor.edgeless_commit_inline_edit(window, cx);
                    editor.edgeless_set_selection([id.clone()], cx);
                    if let Some(camera) =
                        bounds.and_then(|frame| fit_frame(frame, editor.canvas_rect(window).1))
                    {
                        editor.set_edgeless_camera(camera.pan_x, camera.pan_y, camera.zoom, cx);
                    }
                });
            });
        })
}

fn thumbnail(
    frame: WorldRect,
    scene: Rc<PreparedEdgelessScene>,
    palette: DesktopPalette,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let zoom = (f32::from(bounds.size.width) / frame.w)
                .min(f32::from(bounds.size.height) / frame.h);
            if !zoom.is_finite() || zoom <= 0.0 {
                return;
            }
            let viewport = size(px(frame.w * zoom), px(frame.h * zoom));
            let origin = point(
                bounds.origin.x + (bounds.size.width - viewport.width) / 2.0,
                bounds.origin.y + (bounds.size.height - viewport.height) / 2.0,
            );
            let clip = Bounds::new(origin, viewport);
            let world = Bounds::new(
                point(px(frame.x), px(frame.y)),
                size(px(frame.w), px(frame.h)),
            );
            let transform = TransformationMatrix::unit()
                .translate(point(
                    ScaledPixels(origin.x.into()),
                    ScaledPixels(origin.y.into()),
                ))
                .scale(size(zoom, zoom))
                .translate(point(ScaledPixels(-frame.x), ScaledPixels(-frame.y)));
            window.paint_quad(ui::fill(clip, palette.bg_canvas));
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                window.with_paint_transformation(transform, |window| {
                    scene.paint_frame_contents(world, window, cx);
                });
            });
        },
    )
    .absolute()
    .inset(px(2.0))
}

fn fit_frame(frame: WorldRect, viewport: ui::Size<ui::Pixels>) -> Option<EdgelessCamera> {
    let padding = px(2.0 * FIT_PADDING);
    let padded = size(viewport.width - padding, viewport.height - padding);
    let mut camera = NavigatorMode::Fit.camera(frame, padded)?;
    let inset = FIT_PADDING / camera.zoom;
    camera.pan_x -= inset;
    camera.pan_y -= inset;
    Some(camera)
}
