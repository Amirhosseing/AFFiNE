//! Theme color palette of the mobile shell, resolved from the `ui-tokens` light and dark themes.

use ui::{Hsla, hsla};
use ui_tokens::{DARK_THEME, LIGHT_THEME, Rgba, ThemeMode};

/// Resolved theme color palette for the mobile shell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MobilePalette {
    pub bg_canvas: Hsla,
    pub bg_surface: Hsla,
    pub bg_elevated: Hsla,
    pub bg_pill: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_subtle: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub scrim: Hsla,
}

fn rgba_to_hsla(c: Rgba) -> Hsla {
    ui::Rgba {
        r: f32::from(c.r) / 255.0,
        g: f32::from(c.g) / 255.0,
        b: f32::from(c.b) / 255.0,
        a: f32::from(c.a) / 255.0,
    }
    .into()
}

pub(crate) fn palette_for(mode: ThemeMode) -> MobilePalette {
    let tokens = match mode {
        ThemeMode::Light => &LIGHT_THEME,
        ThemeMode::Dark => &DARK_THEME,
    };
    let color =
        |name: &str, fallback: Hsla| tokens.color(name).map(rgba_to_hsla).unwrap_or(fallback);
    let primary_bg = color(
        "--affine-background-primary-color",
        hsla(0.0, 0.0, 1.0, 1.0),
    );
    let secondary_bg = color(
        "--affine-background-secondary-color",
        hsla(0.0, 0.0, 0.96, 1.0),
    );
    let primary_text = color("--affine-text-primary-color", hsla(0.0, 0.0, 0.1, 1.0));
    let secondary_text = color("--affine-text-secondary-color", hsla(0.0, 0.0, 0.45, 1.0));
    let border = color("--affine-border-color", hsla(0.0, 0.0, 0.88, 1.0));
    let accent = hsla(0.58, 0.85, 0.52, 1.0);
    let (bg_canvas, bg_surface, bg_elevated, bg_pill, accent_soft, danger, danger_soft, scrim) =
        match mode {
            ThemeMode::Light => (
                secondary_bg,
                primary_bg,
                primary_bg,
                hsla(0.0, 0.0, 0.93, 1.0),
                hsla(0.58, 0.85, 0.52, 0.12),
                hsla(0.0, 0.78, 0.52, 1.0),
                hsla(0.0, 0.78, 0.52, 0.12),
                hsla(0.0, 0.0, 0.0, 0.36),
            ),
            ThemeMode::Dark => (
                hsla(0.62, 0.08, 0.09, 1.0),
                hsla(0.62, 0.07, 0.13, 1.0),
                hsla(0.62, 0.07, 0.16, 1.0),
                hsla(0.62, 0.07, 0.21, 1.0),
                hsla(0.58, 0.85, 0.60, 0.18),
                hsla(0.0, 0.78, 0.62, 1.0),
                hsla(0.0, 0.78, 0.62, 0.18),
                hsla(0.0, 0.0, 0.0, 0.55),
            ),
        };
    let text_subtle = match mode {
        ThemeMode::Light => hsla(0.69, 0.04, 0.39, 1.0),
        ThemeMode::Dark => hsla(0.62, 0.05, 0.66, 1.0),
    };
    MobilePalette {
        bg_canvas,
        bg_surface,
        bg_elevated,
        bg_pill,
        text_primary: primary_text,
        text_secondary: secondary_text,
        text_muted: secondary_text,
        text_subtle,
        border,
        accent,
        accent_soft,
        danger,
        danger_soft,
        scrim,
    }
}
