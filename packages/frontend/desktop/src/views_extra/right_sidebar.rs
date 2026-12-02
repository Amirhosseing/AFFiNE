use std::rc::Rc;

use ui::{
    App, Context, Div, ElementId, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    div, px, svg,
};
use ui_tokens::{DARK_THEME, FONT_SANS, LIGHT_THEME, Rgba, ThemeMode, icons::BULLETED_LIST};

use super::{button, created_at, display_time, max_width, tag_chip, update_tag, vertical_scroll};
use crate::{
    CLOSE_ICON_SVG, DOC_ICON_SVG, DesktopFlexExt, DesktopPalette, INFO_ICON_SVG,
    doc_store::{DesktopDocMeta, DesktopDocStore, OutlineHeading},
    workbench::{DesktopShellView, DocInspectorTab},
};

pub const WORKBENCH_SIDEBAR_WIDTH: f32 = 320.0;

pub(crate) fn render_doc_inspector(
    tab: DocInspectorTab,
    doc_id: Option<&str>,
    store: &DesktopDocStore,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    let mut body = div().flex().flex_col().gap(px(10.0)).w_full();
    match (tab, doc_id) {
        (DocInspectorTab::Outline, Some(id)) => {
            body = body.child(ui::ViewElement::new(OutlinePanel {
                shell: cx.entity(),
                doc: id.to_owned(),
                workspace: store.active_workspace().id.clone(),
                palette,
            }));
        }
        (DocInspectorTab::Info, Some(id)) => {
            body = body.child(ui::ViewElement::new(Properties {
                shell: cx.entity(),
                doc: id.to_owned(),
                workspace: store.active_workspace().id.clone(),
                palette,
            }));
        }
        (_, None) => {}
    }
    let key = format!(
        "desktop.inspector.scroll.{}.{doc_id:?}.{tab:?}",
        store.active_workspace().id
    );
    max_width(div().id("desktop.inspector"), ui::relative(1.0))
        .snapshot("desktop.inspector", Some("desktop.shell.root"))
        .w(px(WORKBENCH_SIDEBAR_WIDTH))
        .h_full()
        .flex_shrink(0.0)
        .bg(palette.bg_canvas)
        .border_l_1()
        .border_color(palette.border)
        .font_family(FONT_SANS)
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(12.0))
                .h(px(52.0))
                .flex_shrink(0.0)
                .border_b_1()
                .border_color(palette.border)
                .child(inspector_tab_btn(
                    "desktop.inspector.tab.outline",
                    "Outline",
                    BULLETED_LIST.svg.as_bytes(),
                    tab,
                    DocInspectorTab::Outline,
                    palette,
                    cx,
                ))
                .child(inspector_tab_btn(
                    "desktop.inspector.tab.info",
                    "Properties",
                    INFO_ICON_SVG,
                    tab,
                    DocInspectorTab::Info,
                    palette,
                    cx,
                ))
                .child(div().flex_1())
                .child(
                    button("desktop.inspector.close", "", palette, true)
                        .child(
                            svg()
                                .data(CLOSE_ICON_SVG)
                                .size(px(16.0))
                                .text_color(palette.text_secondary),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.inspector_tab = None;
                            cx.notify();
                        })),
                ),
        )
        .child(vertical_scroll(key, body.p(px(16.0))))
}

fn inspector_tab_btn(
    id: &'static str,
    label: &'static str,
    icon: &'static [u8],
    current: DocInspectorTab,
    target: DocInspectorTab,
    palette: DesktopPalette,
    cx: &mut Context<DesktopShellView>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.0))
        .h(px(32.0))
        .px(px(7.0))
        .rounded(px(6.0))
        .text_size(px(13.0))
        .bg(if current == target {
            palette.bg_pill
        } else {
            ui::transparent_black()
        })
        .text_color(if current == target {
            palette.text_primary
        } else {
            palette.text_secondary
        })
        .cursor_pointer()
        .hover(move |style| style.bg(palette.bg_hover))
        .child(
            svg()
                .data(icon)
                .size(px(16.0))
                .text_color(palette.text_secondary),
        )
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.state.inspector_tab = Some(target);
            cx.notify();
        }))
}

fn section_title(label: &'static str, palette: DesktopPalette) -> Div {
    div()
        .text_size(px(14.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette.text_primary)
        .child(label)
}

#[derive(Default)]
struct OutlineCache {
    workspace: String,
    doc: String,
    rev: Option<u64>,
    headings: Rc<[OutlineHeading]>,
}

struct OutlinePanel {
    shell: Entity<DesktopShellView>,
    doc: String,
    workspace: String,
    palette: DesktopPalette,
}

impl RenderOnce for OutlinePanel {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let cache = window.use_keyed_state(
            ElementId::NamedInteger(
                SharedString::new_static("inspector-outline-cache"),
                ui::hash(&(&self.workspace, &self.doc)),
            ),
            app,
            |_, _| OutlineCache::default(),
        );
        let doc_rev = self
            .shell
            .read(app)
            .state
            .store
            .get_doc(&self.doc)
            .map(|entry| entry.revision);
        let headings = {
            let cached = cache.read(app);
            if doc_rev.is_some()
                && cached.workspace == self.workspace
                && cached.doc == self.doc
                && cached.rev == doc_rev
            {
                Rc::clone(&cached.headings)
            } else {
                let shell = &self.shell;
                let doc = &self.doc;
                cache.update(app, |cache, cx| {
                    let store = &shell.read(cx).state.store;
                    store.sync_outline_headings(
                        doc,
                        &mut cache.workspace,
                        &mut cache.doc,
                        &mut cache.rev,
                        &mut cache.headings,
                    );
                    Rc::clone(&cache.headings)
                })
            }
        };
        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w_full()
            .child(section_title("Table of Contents", palette));
        if headings.is_empty() {
            return body.child(div().text_color(palette.text_muted).child("No headings"));
        }
        let mut rows = Vec::with_capacity(headings.len());
        for h in headings.iter() {
            let shell = self.shell.clone();
            let doc_id = self.doc.clone();
            let workspace_id = self.workspace.clone();
            let block_id = h.block_id.clone();
            let indent = (h.level.saturating_sub(1) as f32) * 12.0;
            rows.push(
                div()
                    .id(ElementId::NamedInteger(
                        SharedString::new_static("inspector-heading"),
                        ui::hash(&block_id),
                    ))
                    .snapshot(
                        ui::snap_id!("desktop.inspector.heading.{block_id}"),
                        Some("desktop.inspector"),
                    )
                    .h(px(28.0))
                    .flex_shrink(0.0)
                    .flex()
                    .items_center()
                    .pl(px(indent))
                    .truncate()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(palette.bg_hover))
                    .text_size(px(12.5))
                    .font_weight(if h.level == 1 {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(palette.text_primary)
                    .on_click(move |_, _, app| {
                        shell.update(app, |this, cx| {
                            let pane = this.state.split.active();
                            if pane.active_route().doc_id() != Some(doc_id.as_str())
                                || this.state.store.active_workspace().id != workspace_id
                            {
                                return;
                            }
                            let origin = this
                                .editor_host()
                                .workspace_origins
                                .get(&workspace_id)
                                .cloned()
                                .unwrap_or_else(playground::default_block_link_origin);
                            this.open_block_link(
                                playground::BlockLink {
                                    origin,
                                    workspace_id: workspace_id.clone(),
                                    doc_id: doc_id.clone(),
                                    block_id: block_id.clone(),
                                },
                                cx,
                            );
                        });
                    })
                    .child(h.text.clone())
                    .into_any_element(),
            );
        }
        body.children(rows)
    }
}

struct Properties {
    shell: Entity<DesktopShellView>,
    doc: String,
    workspace: String,
    palette: DesktopPalette,
}

#[derive(Default)]
struct Tags {
    open: bool,
    error: bool,
}

impl RenderOnce for Properties {
    fn render(self, window: &mut Window, app: &mut App) -> impl IntoElement {
        let picker = window.use_keyed_state(
            format!("desktop.properties.tags.{}/{}", self.workspace, self.doc),
            app,
            |_, _| Tags::default(),
        );
        let palette = self.palette;
        let state_ref = self.shell.read(app);
        let theme = state_ref.state.theme;
        let store = &state_ref.state.store;
        let Some(entry) = store.get_doc(&self.doc) else {
            return div();
        };
        let meta = &entry.meta;
        let writable = !store.is_readonly_sqlite() && !meta.trashed;
        let mut tags = div().flex().flex_wrap().items_center().gap(px(4.0));
        let change = |tag: String, add: bool| {
            let shell = self.shell.clone();
            let picker = picker.clone();
            let doc = self.doc.clone();
            let workspace = self.workspace.clone();
            move |_: &ui::ClickEvent, _: &mut Window, app: &mut App| {
                shell.update(app, |shell, cx| {
                    if shell.state.store.active_workspace().id != workspace {
                        return;
                    }
                    let success = update_tag(&mut shell.state, &doc, &tag, add);
                    picker.update(cx, |picker, cx| {
                        picker.error = !success;
                        if success {
                            picker.open = false;
                        }
                        cx.notify();
                    });
                    cx.notify();
                });
            }
        };
        for tag in &meta.tags {
            let chip = tag_chip(tag, resolve_tag_color(tag, store, theme), palette);
            tags = tags.child(if writable {
                chip.child(
                    button(
                        ElementId::NamedInteger(
                            SharedString::new_static("inspector-tag-remove"),
                            ui::hash(&tag),
                        ),
                        "×",
                        palette,
                        true,
                    )
                    .min_h(px(24.0))
                    .px(px(4.0))
                    .on_click(change(tag.clone(), false)),
                )
            } else {
                chip
            });
        }
        if writable {
            let picker = picker.clone();
            tags = tags.child(
                button("desktop.inspector.tag.add", "Add tag", palette, true).on_click(
                    move |_, _, app| {
                        picker.update(app, |picker, cx| {
                            picker.open = !picker.open;
                            picker.error = false;
                            cx.notify();
                        });
                    },
                ),
            );
        }
        if meta.tags.is_empty() && !writable {
            tags = tags.child(div().text_color(palette.text_muted).child("Empty"));
        }
        let mut properties = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(section_title("Workspace properties", palette))
            .child(property(
                "Created",
                div().child(display_time(created_at(store, &self.doc))),
                palette,
            ))
            .child(property(
                "Updated",
                div().child(display_time(Some(meta.updated_at_ms))),
                palette,
            ))
            .child(property("Tags", tags, palette));
        let state = picker.read(app);
        if writable && state.open {
            let mut options = div().flex().flex_wrap().gap(px(4.0)).p(px(4.0));
            let mut has_options = false;
            for (tag, _, _) in store.all_tags_with_counts() {
                if !meta.tags.contains(&tag) {
                    has_options = true;
                    let color = resolve_tag_color(&tag, store, theme);
                    let mut option = button(
                        ElementId::NamedInteger(
                            SharedString::new_static("inspector-tag-option"),
                            ui::hash(&tag),
                        ),
                        "",
                        palette,
                        true,
                    )
                    .gap(px(5.0));
                    if let Some(rgb) = color {
                        option = option.child(
                            div()
                                .size(px(6.0))
                                .flex_shrink(0.0)
                                .rounded(px(3.0))
                                .bg(ui::rgb(rgb & 0x00ff_ffff)),
                        );
                    }
                    options = options.child(option.child(tag.clone()).on_click(change(tag, true)));
                }
            }
            if !has_options {
                options = options.child(
                    div()
                        .text_color(palette.text_muted)
                        .child("No other workspace tags"),
                );
            }
            properties = properties.child(options);
        }
        if state.error {
            properties = properties.child(
                div()
                    .text_color(palette.danger)
                    .child("Could not update tags."),
            );
        }
        let outgoing = meta
            .outgoing_refs
            .iter()
            .filter_map(|id| store.get_doc(id).map(|entry| &entry.meta));
        properties
            .child(self.links("Outgoing links", outgoing, palette))
            .child(self.links(
                "Backlinks",
                store.backlinks_for(&self.doc).into_iter(),
                palette,
            ))
    }
}

impl Properties {
    fn links<'a>(
        &self,
        title: &'static str,
        docs: impl Iterator<Item = &'a DesktopDocMeta>,
        palette: DesktopPalette,
    ) -> Div {
        let mut links = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .pt(px(12.0))
            .border_t_1()
            .border_color(palette.border)
            .child(section_title(title, palette));
        let mut empty = true;
        for doc in docs.filter(|doc| !doc.trashed) {
            empty = false;
            let shell = self.shell.clone();
            let workspace = self.workspace.clone();
            let id = doc.id.clone();
            links = links.child(
                div()
                    .id(ElementId::NamedInteger(
                        SharedString::new_static("inspector-link"),
                        ui::hash(&(title, id.as_str())),
                    ))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .min_h(px(28.0))
                    .px(px(6.0))
                    .rounded(px(6.0))
                    .text_size(px(13.0))
                    .text_color(palette.text_primary)
                    .cursor_pointer()
                    .hover(move |style| style.bg(palette.bg_hover))
                    .child(
                        svg()
                            .data(DOC_ICON_SVG)
                            .size(px(16.0))
                            .flex_shrink(0.0)
                            .text_color(palette.text_muted),
                    )
                    .child(div().min_w_0().truncate().child(doc.title.clone()))
                    .on_click(move |_, _, app| {
                        shell.update(app, |shell, cx| {
                            if shell.state.store.active_workspace().id == workspace {
                                shell.state.open_doc_in_active_pane(&id);
                                cx.notify();
                            }
                        });
                    }),
            );
        }
        if empty {
            links = links.child(
                div()
                    .text_size(px(12.0))
                    .text_color(palette.text_muted)
                    .child("None"),
            );
        }
        links
    }
}

fn rgba_to_rgb_u32(rgba: Rgba) -> u32 {
    (u32::from(rgba.r) << 16) | (u32::from(rgba.g) << 8) | u32::from(rgba.b)
}

fn theme_tag_color(rgb: u32, theme: ThemeMode) -> u32 {
    if theme == ThemeMode::Dark {
        for &(name, light_rgba) in LIGHT_THEME.colors {
            if name.starts_with("--affine-tag-")
                && rgba_to_rgb_u32(light_rgba) == rgb
                && let Some(dark_rgba) = DARK_THEME.color(name)
            {
                return rgba_to_rgb_u32(dark_rgba);
            }
        }
    }
    rgb
}

fn resolve_tag_color(tag: &str, store: &DesktopDocStore, theme: ThemeMode) -> Option<u32> {
    let rgb = store.tag_colors.get(tag).copied()?;
    Some(theme_tag_color(rgb, theme))
}

fn property(label: &'static str, value: Div, palette: DesktopPalette) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.0))
        .w_full()
        .text_size(px(13.0))
        .child(
            div()
                .w(px(60.0))
                .flex_shrink(0.0)
                .text_color(palette.text_muted)
                .child(label),
        )
        .child(value.flex_1().min_w_0().text_color(palette.text_primary))
}

/// Render the standalone document information dialog at the workbench root.
pub fn render_doc_info_dialog(
    doc_id: &str,
    store: &DesktopDocStore,
    palette: DesktopPalette,
    viewport_height: f32,
    dismiss: impl Fn(&ui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut Context<DesktopShellView>,
) -> impl IntoElement {
    let dismiss = Rc::new(dismiss);
    let dismiss_backdrop = Rc::clone(&dismiss);
    let title = store.get_doc(doc_id).map_or_else(
        || "Document information".to_owned(),
        |entry| entry.meta.title.clone(),
    );
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .child(crate::workbench::backdrop(
            "desktop.doc_info.backdrop",
            palette,
            move |event, window, app| dismiss_backdrop(event, window, app),
        ))
        .child(
            max_width(div().id("desktop.doc_info.dialog").occlude(), px(480.0))
                .relative()
                .w_full()
                .h(px((viewport_height - 32.0).clamp(0.0, 560.0)))
                .flex()
                .flex_col()
                .p(px(24.0))
                .gap(px(14.0))
                .rounded(px(12.0))
                .bg(palette.bg_elevated)
                .font_family(FONT_SANS)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(18.0))
                                .text_color(palette.text_primary)
                                .child(title),
                        )
                        .child(
                            button("desktop.doc_info.close", "", palette, true)
                                .child(
                                    svg()
                                        .data(CLOSE_ICON_SVG)
                                        .size(px(16.0))
                                        .text_color(palette.text_secondary),
                                )
                                .on_click(move |event, window, app| dismiss(event, window, app)),
                        ),
                )
                .child(vertical_scroll(
                    "desktop.doc_info.scroll",
                    ui::ViewElement::new(Properties {
                        shell: cx.entity(),
                        doc: doc_id.to_owned(),
                        workspace: store.active_workspace().id.clone(),
                        palette,
                    }),
                )),
        )
}

#[cfg(test)]
mod tests {
    use affine_store::workspace_db::{NavigationEdit, WorkspaceTag};
    use ui::{
        AppContext as _, Application, Bounds, HeadlessPlatform, PlatformInput, ScrollDelta,
        ScrollEvent, WindowBounds, WindowOptions, point, px, size,
    };

    use super::*;
    use crate::{DesktopAppState, register_desktop_fonts};

    #[test]
    fn resolve_tag_color_tracks_light_and_dark_theme_tokens() {
        let mut store = DesktopDocStore::seed_showcase("2026-12-02");
        let now = 1_764_300_950;
        let _ = store.directory.db_mut().edit_navigation(
            &NavigationEdit::CreateTag(WorkspaceTag {
                id: "tag-semantic".into(),
                name: "Semantic".into(),
                color: "var(--affine-tag-blue)".into(),
            }),
            now,
        );
        let _ = store.directory.db_mut().edit_navigation(
            &NavigationEdit::CreateTag(WorkspaceTag {
                id: "tag-custom".into(),
                name: "Custom".into(),
                color: "#336699".into(),
            }),
            now + 1,
        );
        store.load_navigation();

        let light_blue = rgba_to_rgb_u32(
            LIGHT_THEME
                .color("--affine-tag-blue")
                .expect("light tag blue"),
        );
        let dark_blue = rgba_to_rgb_u32(
            DARK_THEME
                .color("--affine-tag-blue")
                .expect("dark tag blue"),
        );
        assert_ne!(light_blue, dark_blue);
        assert_eq!(
            resolve_tag_color("tag-semantic", &store, ThemeMode::Light),
            Some(light_blue)
        );
        assert_eq!(
            resolve_tag_color("tag-semantic", &store, ThemeMode::Dark),
            Some(dark_blue)
        );
        assert_eq!(
            resolve_tag_color("tag-custom", &store, ThemeMode::Light),
            Some(0x336699)
        );
        assert_eq!(
            resolve_tag_color("tag-custom", &store, ThemeMode::Dark),
            Some(0x336699)
        );
        assert_eq!(resolve_tag_color("missing", &store, ThemeMode::Dark), None);

        // Verify bare `--affine-tag-*` light RGB values map directly in O(1).
        for token in ["--affine-tag-blue", "--affine-tag-red"] {
            let light = rgba_to_rgb_u32(LIGHT_THEME.color(token).expect("light token"));
            let dark = rgba_to_rgb_u32(DARK_THEME.color(token).expect("dark token"));
            assert_eq!(theme_tag_color(light, ThemeMode::Light), light);
            assert_eq!(theme_tag_color(light, ThemeMode::Dark), dark);
        }
        assert_eq!(theme_tag_color(0x336699, ThemeMode::Dark), 0x336699);
        assert_eq!(theme_tag_color(0x1e96eb, ThemeMode::Dark), 0x1e96eb);
    }

    #[test]
    fn inspector_outline_and_rail_preserve_snapshots_across_scroll_and_body_edits() {
        let platform = HeadlessPlatform::new(1280, 800, 1.0);
        let app = Application::with_platform(platform.clone()).run_embedded(|_| {});
        let handle = app.update(|cx| {
            register_desktop_fonts(cx).expect("fonts");
            let mut state = DesktopAppState::seed_showcase(ThemeMode::Light, "2026-12-02");
            state.inspector_tab = Some(DocInspectorTab::Outline);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(1280.0), px(800.0)),
                    ))),
                    ..WindowOptions::default()
                },
                |_, cx| cx.new(|cx| DesktopShellView::new(state, cx)),
            )
            .expect("window")
        });
        let win = platform.windows().into_iter().next().expect("window");
        win.request_frame();
        platform.run_until_parked();

        app.update(|cx| {
            handle
                .update(cx, |_, window, _| {
                    let elements = &window.frame_snapshot().elements;
                    assert!(elements.contains_key("desktop.inspector"));
                    assert!(elements.contains_key("desktop.inspector.heading.h1-1"));
                    assert!(elements.contains_key("desktop.inspector.heading.h2-1"));
                })
                .expect("view")
        });

        // Scroll inspector outline and re-render.
        win.dispatch_input(PlatformInput::Scroll(ScrollEvent {
            position: point(px(1160.0), px(300.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
            modifiers: ui::Modifiers::default(),
            touch_phase: ui::TouchPhase::Moved,
            source: ui::ScrollSource::Pointer,
        }));
        win.request_frame();
        platform.run_until_parked();

        // Pure body edit without touching headings.
        app.update(|cx| {
            handle
                .update(cx, |shell, _, cx| {
                    let doc_id = shell
                        .state
                        .split
                        .active()
                        .active_route()
                        .doc_id()
                        .expect("doc")
                        .to_owned();
                    let now = shell.state.logical_clock_ms + 10;
                    shell
                        .state
                        .store
                        .append_paragraph(&doc_id, "Body paragraph edit", now);
                    cx.notify();
                })
                .expect("update")
        });
        win.request_frame();
        platform.run_until_parked();

        app.update(|cx| {
            handle
                .update(cx, |_, window, _| {
                    let elements = &window.frame_snapshot().elements;
                    assert!(elements.contains_key("desktop.inspector.heading.h1-1"));
                    assert!(elements.contains_key("desktop.inspector.heading.h2-1"));
                })
                .expect("view")
        });
    }
}
