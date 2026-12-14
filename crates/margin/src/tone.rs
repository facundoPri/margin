//! One tone for the whole window, derived from a theme: light or dark follows
//! the surface the material produces, neutrals carry a trace of the material
//! hue, and text, results and the accent are pushed away from that surface
//! until they meet their contrast minimums.
//!
//! The surface is an estimate: the material veil composed over a nominal
//! glass color. AppKit composes the real desktop behind the glass, which the
//! app cannot read, so contrast is guaranteed against this estimate only.

use gpui_kit::{Hsla, Rgba, hsla};

use crate::material::{ColorRole, Hsl, MaterialMode, ThemeSpec};

/// Contrast minimums against the estimated surface (WCAG ratios).
pub const MIN_TEXT: f32 = 7.;
pub const MIN_DIM: f32 = 4.5;
pub const MIN_RESULT: f32 = 4.5;
/// The accent also colors links and inline text, so it is held to text AA.
pub const MIN_ACCENT: f32 = 4.5;
/// Icons and placeholders (non-text UI, WCAG 1.4.11).
pub const MIN_ICON: f32 = 3.;
/// Markdown markers and disabled labels: deliberately quiet, never lost.
pub const MIN_QUIET: f32 = 2.2;

/// Every color Margin paints; `theme::*()` read the active one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Light text on a dark surface.
    pub dark: bool,
    /// Estimated opaque color behind the text.
    pub surface_estimate: Rgba,
    pub text: Rgba,
    pub text_dim: Rgba,
    /// The word count on the formatting pill: `text_dim`, darkened or
    /// lightened until it meets [`MIN_DIM`] on the pill's translucent fill.
    pub pill_meta: Rgba,
    pub text_disabled: Rgba,
    pub marker: Rgba,
    pub accent: Rgba,
    /// Task checkboxes: the accent unless the theme sets a task color.
    pub checkbox: Rgba,
    pub checkbox_stroke: Rgba,
    pub check_mark: Rgba,
    pub bullet: Rgba,
    pub accent_wash: Rgba,
    pub selection: Rgba,
    pub result: Rgba,
    pub code_bg: Rgba,
    /// Text inside fenced code blocks and inline code.
    pub code_text: Rgba,
    /// The pill behind inline code.
    pub inline_code_bg: Rgba,
    /// Outline of code blocks.
    pub code_border: Rgba,
    pub border: Rgba,
    pub hairline: Rgba,
    pub hover: Rgba,
    pub pressed: Rgba,
    pub surface: Rgba,
    pub window_tint: Rgba,
    pub format_icon: Rgba,
    pub title_rest: Rgba,
    pub title_hover: Rgba,
    pub title_icon: Rgba,
    /// Translucent over glass (the window shows through), opaque in Solid.
    pub popover_bg: Rgba,
    /// Panels that hold many controls (Settings): the popover color, denser
    /// over glass, opaque in Solid.
    pub sheet_bg: Rgba,
    pub popover_border: Rgba,
    pub popover_placeholder: Rgba,
    pub popover_shadow: Rgba,
}

/// Lightness of a neutral role on a dark and on a light surface.
struct Level {
    dark: f32,
    light: f32,
}

impl Level {
    fn pick(&self, dark: bool) -> f32 {
        if dark { self.dark } else { self.light }
    }
}

// Dark values are Margin's v0.2 tokens (text #e8e8e8, dim #8a8a8a, …).
const TEXT: Level = Level {
    dark: 0.910,
    light: 0.12,
};
const TEXT_DIM: Level = Level {
    dark: 0.541,
    light: 0.42,
};
const TEXT_DISABLED: Level = Level {
    dark: 0.376,
    light: 0.62,
};
const MARKER: Level = Level {
    dark: 0.361,
    light: 0.64,
};
const PLACEHOLDER: Level = Level {
    dark: 0.476,
    light: 0.50,
};
const FORMAT_ICON: Level = Level {
    dark: 0.604,
    light: 0.40,
};
const TITLE_ICON: Level = Level {
    dark: 0.773,
    light: 0.30,
};

/// Opaque fills relative to the surface lightness (dark) or absolute (light):
/// code chips and rules step away from the surface, menus sit above it.
const CODE_BG: (f32, f32) = (0.032, -0.045);
const BORDER: (f32, f32) = (0.048, -0.13);
const MENU_DARK: f32 = 0.0047;
const MENU_LIGHT: f32 = 0.985;
const POPOVER_DARK: f32 = 0.036;
const POPOVER_LIGHT: f32 = 0.975;
/// Alpha of popovers over glass: the material shows through, text holds.
const POPOVER_GLASS_ALPHA: f32 = 0.8;
/// Alpha of the Settings panel over its glass: the blur still shows, but
/// rows of small controls read as on a sheet.
const SHEET_GLASS_ALPHA: f32 = 0.9;
/// A set code background's outline: this far from its lightness.
const CODE_BORDER_STEP: f32 = 0.06;

/// Alpha of a wash of the "over" color (white on dark, ink on light).
struct Wash {
    dark: f32,
    light: f32,
}

const HAIRLINE: Wash = Wash {
    dark: 0.063,
    light: 0.09,
};
const HOVER: Wash = Wash {
    dark: 0.07,
    light: 0.06,
};
const PRESSED: Wash = Wash {
    dark: 0.12,
    light: 0.10,
};
const POPOVER_BORDER: Wash = Wash {
    dark: 0.10,
    light: 0.12,
};
const TITLE_REST: Wash = Wash {
    dark: 0.28,
    light: 0.40,
};
const TITLE_HOVER: Wash = Wash {
    dark: 0.55,
    light: 0.66,
};
const SHADOW: Wash = Wash {
    dark: 0.40,
    light: 0.18,
};

/// Alpha of the accent's derived roles (open box, bullet, wash, selection).
const CHECKBOX_STROKE_ALPHA: f32 = 140. / 255.;
const BULLET_ALPHA: f32 = 128. / 255.;
const ACCENT_WASH_ALPHA: f32 = 31. / 255.;
const SELECTION_ALPHA: f32 = 61. / 255.;

impl Palette {
    pub fn derive(spec: &ThemeSpec) -> Self {
        let spec = spec.clamped();
        let natural = spec.lightness < 50.;
        // The most contrast text can reach on the surface of a side (dark or
        // light glass): white ink at best when light, black when not.
        let reachable = |side: bool, light_ink: bool| {
            let ink = hsla(0., 0., if light_ink { 1. } else { 0. }, 1.);
            contrast(ink, estimate_surface(&spec, side))
        };
        // Light ink when white can beat black on this side's surface.
        let wants_dark = |side: bool| reachable(side, true) > reachable(side, false);
        // Flip only when the surface still prefers the other ink once the
        // glass itself has flipped; when neither side agrees with itself, the
        // side whose ink reaches more contrast wins (the material's own on a
        // tie).
        let dark = if wants_dark(natural) == natural {
            natural
        } else if wants_dark(!natural) == !natural
            || reachable(!natural, !natural) > reachable(natural, natural)
        {
            !natural
        } else {
            natural
        };
        let surface = estimate_surface(&spec, dark);
        let surface_l = surface.l;
        let h = spec.hue / 360.;
        // Neutrals carry a trace of the material hue.
        let chroma = (spec.saturation / 100. * 0.4).min(0.2);
        let neutral = |l: f32| hsla(h, chroma, l, 1.);
        let level =
            |level: Level, target: f32| reach(neutral(level.pick(dark)), surface, target, dark);
        let over_color = if dark {
            hsla(h, chroma, 1., 1.)
        } else {
            hsla(h, chroma.max(0.1), 0.10, 1.)
        };
        let wash = |wash: Wash| over_color.opacity(if dark { wash.dark } else { wash.light });
        let step = |(on_dark, on_light): (f32, f32)| {
            neutral((surface_l + if dark { on_dark } else { on_light }).clamp(0., 1.))
        };

        let popover_color = neutral(if dark {
            (surface_l + POPOVER_DARK).min(1.)
        } else {
            POPOVER_LIGHT
        });
        let over_glass = |alpha: f32| popover_color.opacity(if spec.glass() { alpha } else { 1. });
        let popover_bg = over_glass(POPOVER_GLASS_ALPHA);
        let sheet_bg = over_glass(SHEET_GLASS_ALPHA);
        // What popover text sits on: the translucent fill over the surface.
        let popover_under: Hsla = over(popover_bg, surface.to_rgb()).into();
        let accent = reach(spec.accent(), surface, MIN_ACCENT, dark);
        let result = reach(spec.result(), surface, MIN_RESULT, dark);
        let set = |role: ColorRole| spec.color_of(role).map(|c: Hsl| c.to_hsla(1.));
        // A set text color keeps its hue but still meets the minimums, on
        // the window and in popovers.
        let menu = neutral(if dark {
            (surface_l + MENU_DARK).min(1.)
        } else {
            MENU_LIGHT
        });
        // A set text color keeps its hue but still meets the minimums
        // everywhere text sits: the window, popovers (a selected row too)
        // and menus.
        let text = match set(ColorRole::Text) {
            Some(text) => {
                let selected_row: Hsla =
                    over(accent.opacity(ACCENT_WASH_ALPHA), popover_under.to_rgb()).into();
                [surface, popover_under, selected_row, menu]
                    .into_iter()
                    .fold(text, |text, on| reach(text, on, MIN_TEXT, dark))
            }
            None => level(TEXT, MIN_TEXT),
        };
        let text_dim = match set(ColorRole::TextDim) {
            Some(dim) => reach(dim, surface, MIN_DIM, dark),
            None => level(TEXT_DIM, MIN_DIM),
        };
        let task = set(ColorRole::Task).map_or(accent, |task| reach(task, surface, MIN_ICON, dark));
        // Code: a set background is the block and the inline pill; its text
        // and outline are measured against it.
        let (code_bg, inline_code_bg, code_border, code_text) = match set(ColorRole::CodeBg) {
            Some(bg) => {
                let text = set(ColorRole::CodeText).unwrap_or(text);
                let border = shift(
                    bg,
                    if dark {
                        CODE_BORDER_STEP
                    } else {
                        -CODE_BORDER_STEP
                    },
                );
                (bg, bg, border, reach(text, bg, MIN_TEXT, dark))
            }
            None => {
                let bg = step(CODE_BG);
                let text = set(ColorRole::CodeText).map_or(text, |t| reach(t, bg, MIN_TEXT, dark));
                (bg, wash(PRESSED), wash(HAIRLINE), text)
            }
        };

        // Task-tinted dark ink on the checked box (Margin's identity) when
        // it holds 3:1 on the half-transparent fill; else the better of it
        // and white.
        let fill: Hsla = over(
            task.opacity(crate::theme::CHECKED_OPACITY),
            surface.to_rgb(),
        )
        .into();
        let ink = hsla(task.h, task.s.min(0.49), 0.10, 1.);
        let white = hsla(0., 0., 1., 1.);
        let check_mark = if contrast(ink, fill) >= contrast(white, fill).min(3.) {
            ink
        } else {
            white
        };

        Self {
            dark,
            surface_estimate: surface.to_rgb(),
            text: text.to_rgb(),
            text_dim: text_dim.to_rgb(),
            pill_meta: reach(text_dim, popover_under, MIN_DIM, dark).to_rgb(),
            text_disabled: level(TEXT_DISABLED, MIN_QUIET).to_rgb(),
            marker: level(MARKER, MIN_QUIET).to_rgb(),
            accent: accent.to_rgb(),
            checkbox: task.to_rgb(),
            checkbox_stroke: task.opacity(CHECKBOX_STROKE_ALPHA).to_rgb(),
            check_mark: check_mark.to_rgb(),
            bullet: accent.opacity(BULLET_ALPHA).to_rgb(),
            accent_wash: accent.opacity(ACCENT_WASH_ALPHA).to_rgb(),
            selection: accent.opacity(SELECTION_ALPHA).to_rgb(),
            result: result.to_rgb(),
            code_bg: code_bg.to_rgb(),
            code_text: code_text.to_rgb(),
            inline_code_bg: inline_code_bg.to_rgb(),
            code_border: code_border.to_rgb(),
            border: step(BORDER).to_rgb(),
            hairline: wash(HAIRLINE).to_rgb(),
            hover: wash(HOVER).to_rgb(),
            pressed: wash(PRESSED).to_rgb(),
            surface: menu.to_rgb(),
            window_tint: spec.background().to_rgb(),
            format_icon: level(FORMAT_ICON, MIN_ICON).to_rgb(),
            title_rest: wash(TITLE_REST).to_rgb(),
            title_hover: wash(TITLE_HOVER).to_rgb(),
            title_icon: level(TITLE_ICON, MIN_ICON).to_rgb(),
            popover_bg: popover_bg.to_rgb(),
            sheet_bg: sheet_bg.to_rgb(),
            popover_border: wash(POPOVER_BORDER).to_rgb(),
            popover_placeholder: reach(
                neutral(PLACEHOLDER.pick(dark)),
                popover_under,
                MIN_ICON,
                dark,
            )
            .to_rgb(),
            popover_shadow: hsla(0., 0., 0., if dark { SHADOW.dark } else { SHADOW.light })
                .to_rgb(),
        }
    }
}

/// The color the theme editor shows for `role`: the one set, else the one
/// derived (so the color panel starts from what the window paints).
pub fn shown_color(spec: &ThemeSpec, role: ColorRole) -> Hsl {
    spec.color_of(role).unwrap_or_else(|| {
        let p = Palette::derive(spec);
        let rgb = match role {
            ColorRole::Text => p.text,
            ColorRole::TextDim => p.text_dim,
            ColorRole::CodeBg => p.code_bg,
            ColorRole::CodeText => p.code_text,
            _ => p.checkbox,
        };
        Hsl::from_hsla(Rgba { a: 1., ..rgb }.into())
    })
}

/// The veil over a nominal glass for this side (light or dark), or the
/// material itself when opaque.
pub fn estimate_surface(spec: &ThemeSpec, dark: bool) -> Hsla {
    let lightness = match (spec.mode, dark) {
        (MaterialMode::Solid, _) => return spec.color(1.),
        (MaterialMode::Regular, false) => 0.84,
        (MaterialMode::Regular, true) => 0.14,
        (MaterialMode::Clear, false) => 0.76,
        (MaterialMode::Clear, true) => 0.10,
    };
    let mut surface: Rgba = hsla(spec.hue / 360., 0.06, lightness, 1.).to_rgb();
    // The native tint is shader-mixed, not a plain overlay; half-weight.
    surface = over(spec.color(spec.tint / 200.), surface);
    surface = over(spec.background(), surface);
    surface.into()
}

/// Moves lightness away from the surface until the contrast target is met.
fn reach(mut color: Hsla, surface: Hsla, target: f32, lighter: bool) -> Hsla {
    for _ in 0..50 {
        if contrast(color, surface) >= target {
            break;
        }
        color = shift(color, if lighter { 0.02 } else { -0.02 });
    }
    color
}

fn shift(color: Hsla, by: f32) -> Hsla {
    Hsla {
        l: (color.l + by).clamp(0., 1.),
        ..color
    }
}

/// `top` composed over an opaque `bottom`.
pub fn over(top: Hsla, bottom: Rgba) -> Rgba {
    let t = top.to_rgb();
    let mix = |a: f32, b: f32| a * t.a + b * (1. - t.a);
    Rgba {
        r: mix(t.r, bottom.r),
        g: mix(t.g, bottom.g),
        b: mix(t.b, bottom.b),
        a: 1.,
    }
}

/// WCAG relative luminance of an opaque sRGB color.
pub fn luminance(color: Hsla) -> f32 {
    let c = color.to_rgb();
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}

/// WCAG contrast ratio between two opaque colors.
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::builtin_themes;
    use gpui_kit::rgba;

    fn c(color: Rgba) -> Hsla {
        color.into()
    }

    fn assert_near(name: &str, actual: Rgba, expected: u32) {
        let expected = rgba(expected);
        let channels = [
            (actual.r, expected.r),
            (actual.g, expected.g),
            (actual.b, expected.b),
            (actual.a, expected.a),
        ];
        for (a, e) in channels {
            assert!(
                (a - e).abs() * 255. <= 2.,
                "{name}: {actual:?} is not ≈ {expected:?}"
            );
        }
    }

    #[test]
    fn default_theme_keeps_the_v02_ink_over_a_clearer_veil() {
        let p = Palette::derive(&ThemeSpec::default());
        assert!(p.dark);
        for (name, actual, expected) in [
            ("text", p.text, 0xe8e8e8ff),
            ("text_dim", p.text_dim, 0x8a8a8aff),
            ("text_disabled", p.text_disabled, 0x5e5f62ff),
            ("marker", p.marker, 0x5c5c5cff),
            ("accent", p.accent, 0x5fd4aeff),
            ("checkbox_stroke", p.checkbox_stroke, 0x5fd4ae8c),
            ("check_mark", p.check_mark, 0x0d261eff),
            ("bullet", p.bullet, 0x5fd4ae80),
            ("accent_wash", p.accent_wash, 0x5fd4ae1f),
            ("selection", p.selection, 0x5fd4ae3d),
            ("result", p.result, 0x7fd1b9ff),
            ("code_bg", p.code_bg, 0x282829ff),
            ("border", p.border, 0x2c2c2dff),
            ("hairline", p.hairline, 0xffffff10),
            ("hover", p.hover, 0xffffff12),
            ("pressed", p.pressed, 0xffffff1f),
            ("surface", p.surface, 0x212122ff),
            ("window_tint", p.window_tint, 0x1c1c1e80),
            ("format_icon", p.format_icon, 0x9a9a9aff),
            ("title_rest", p.title_rest, 0xffffff47),
            ("title_hover", p.title_hover, 0xffffff8c),
            ("title_icon", p.title_icon, 0xc4c4c6ff),
            ("popover_bg", p.popover_bg, 0x29292acc),
            ("popover_border", p.popover_border, 0xffffff1a),
            ("popover_placeholder", p.popover_placeholder, 0x77787bff),
            ("popover_shadow", p.popover_shadow, 0x00000066),
        ] {
            assert_near(name, actual, expected);
        }
    }

    #[test]
    fn every_builtin_theme_meets_the_contrast_minimums() {
        for spec in builtin_themes() {
            let p = Palette::derive(&spec);
            let s = c(p.surface_estimate);
            let name = &spec.name;
            let ratio = |color: Rgba, on: Hsla| contrast(c(color), on);
            assert!(ratio(p.text, s) >= MIN_TEXT, "{name} text");
            assert!(ratio(p.text_dim, s) >= MIN_DIM, "{name} text_dim");
            assert!(ratio(p.result, s) >= MIN_RESULT, "{name} result");
            assert!(ratio(p.accent, s) >= MIN_ACCENT, "{name} accent");
            assert!(ratio(p.marker, s) >= MIN_QUIET, "{name} marker");
            assert!(ratio(p.text_disabled, s) >= MIN_QUIET, "{name} disabled");
            assert!(ratio(p.format_icon, s) >= MIN_ICON, "{name} format icon");
            assert!(ratio(p.title_icon, s) >= MIN_ICON, "{name} title icon");
            // Popovers keep their text legible over the surface, selected
            // too; opaque without glass.
            let popover = over(c(p.popover_bg), p.surface_estimate).into();
            assert_eq!(p.popover_bg.a == 1., !spec.glass(), "{name} popover alpha");
            assert!(ratio(p.text, popover) >= MIN_TEXT, "{name} popover text");
            assert!(ratio(p.text_dim, popover) >= 4., "{name} popover dim");
            assert!(ratio(p.pill_meta, popover) >= MIN_DIM, "{name} pill meta");
            // The Settings panel: denser than a popover, opaque in Solid.
            let sheet = over(c(p.sheet_bg), p.surface_estimate).into();
            assert_eq!(p.sheet_bg.a == 1., !spec.glass(), "{name} sheet alpha");
            assert!(p.sheet_bg.a >= p.popover_bg.a, "{name} sheet density");
            assert!(ratio(p.text, sheet) >= MIN_TEXT, "{name} sheet text");
            assert!(ratio(p.text_dim, sheet) >= 4., "{name} sheet dim");
            assert!(
                ratio(p.popover_placeholder, popover) >= MIN_ICON,
                "{name} placeholder"
            );
            let selected = over(c(p.accent_wash), over(c(p.popover_bg), p.surface_estimate)).into();
            assert!(ratio(p.text, selected) >= MIN_TEXT, "{name} selected row");
            let menu = c(p.surface);
            assert!(ratio(p.text, menu) >= MIN_TEXT, "{name} menu text");
            // Tasks and code.
            assert!(ratio(p.checkbox, s) >= MIN_ICON, "{name} checkbox");
            let code = over(c(p.code_bg), p.surface_estimate).into();
            assert!(ratio(p.code_text, code) >= MIN_TEXT, "{name} code text");
            // The check mark on a checked box.
            let fill = over(
                c(p.checkbox).opacity(crate::theme::CHECKED_OPACITY),
                p.surface_estimate,
            )
            .into();
            assert!(ratio(p.check_mark, fill) >= 3., "{name} check mark");
            // The selection stays visible over the text's surface.
            let selection = over(c(p.selection), p.surface_estimate).into();
            assert!(ratio(p.text, selection) >= 4.5, "{name} selected text");
        }
    }

    #[test]
    fn overrides_are_used_but_held_to_the_minimums() {
        let set = |hex: &str| crate::material::parse_hex(hex);
        let spec = ThemeSpec {
            text: set("#cdd6f4"),
            code_bg: set("#313244"),
            task: set("#a6e3a1"),
            text_dim: set("#2a2a2a"),
            ..ThemeSpec::default()
        };
        let p = Palette::derive(&spec);
        assert_near("text", p.text, 0xcdd6f4ff);
        assert_near("code_bg", p.code_bg, 0x313244ff);
        assert_eq!(p.inline_code_bg, p.code_bg);
        assert_near("checkbox", p.checkbox, 0xa6e3a1ff);
        assert_eq!(
            Rgba {
                a: 1.,
                ..p.checkbox_stroke
            },
            p.checkbox
        );
        assert_near("accent", p.accent, 0x5fd4aeff);
        // Too dark on dark: pushed lighter until it reads.
        let s = c(p.surface_estimate);
        assert!(contrast(c(p.text_dim), s) >= MIN_DIM);
        assert!(contrast(c(p.code_text), c(p.code_bg)) >= MIN_TEXT);
        // The editor starts a slider from the derived color when unset.
        let shown = shown_color(&ThemeSpec::default(), ColorRole::Text);
        assert_eq!(crate::material::format_hex(shown), "#e8e8e8");
    }

    #[test]
    fn a_custom_accent_recolors_every_accent_role() {
        let spec = ThemeSpec {
            accent_hue: 30.,
            accent_saturation: 90.,
            accent_lightness: 60.,
            ..ThemeSpec::default()
        };
        let p = Palette::derive(&spec);
        let accent = c(p.accent);
        assert!((accent.h * 360. - 30.).abs() < 1.);
        for (name, role) in [
            ("checkbox", p.checkbox_stroke),
            ("bullet", p.bullet),
            ("wash", p.accent_wash),
            ("selection", p.selection),
        ] {
            let role = Rgba { a: 1., ..role };
            assert_eq!(role, p.accent, "{name} follows the accent");
        }
        assert!(
            (c(p.check_mark).h * 360. - 30.).abs() < 1.,
            "check mark ink"
        );
    }

    #[test]
    fn colors_too_close_to_the_surface_are_pushed_away() {
        let spec = ThemeSpec {
            accent_lightness: 12.,
            result_lightness: 15.,
            ..ThemeSpec::default()
        };
        let p = Palette::derive(&spec);
        let s = c(p.surface_estimate);
        assert!(contrast(c(p.accent), s) >= MIN_ACCENT);
        assert!(contrast(c(p.result), s) >= MIN_RESULT);
        assert!(c(p.accent).l > 0.12, "lighter on a dark surface");
    }

    #[test]
    fn a_light_material_flips_to_dark_text() {
        let paper = ThemeSpec {
            lightness: 94.,
            opacity: 90.,
            ..ThemeSpec::default()
        };
        let p = Palette::derive(&paper);
        assert!(!p.dark);
        assert!(contrast(c(p.text), c(p.surface_estimate)) >= MIN_TEXT);
        assert!(c(p.text).l < 0.5);
    }

    #[test]
    fn solid_text_reaches_min_text_or_the_most_any_ink_can() {
        let white = hsla(0., 0., 1., 1.);
        let black = hsla(0., 0., 0., 1.);
        for (hue, saturation) in [(0., 0.), (60., 100.), (220., 40.), (300., 70.)] {
            for lightness in 0..=100 {
                let spec = ThemeSpec {
                    mode: MaterialMode::Solid,
                    hue,
                    saturation,
                    lightness: lightness as f32,
                    ..ThemeSpec::default()
                };
                let p = Palette::derive(&spec);
                let s = c(p.surface_estimate);
                let best = contrast(white, s).max(contrast(black, s));
                let text = contrast(c(p.text), s);
                assert!(
                    text >= MIN_TEXT.min(best) - 0.01,
                    "hue {hue}, saturation {saturation}, lightness {lightness}: \
                     text {text:.2}, reachable {best:.2}"
                );
            }
        }
    }

    #[test]
    fn solid_paints_the_material_and_glass_lets_it_through() {
        let solid = ThemeSpec {
            mode: MaterialMode::Solid,
            ..ThemeSpec::default()
        };
        assert_eq!(Palette::derive(&solid).window_tint.a, 1.);
        assert!(Palette::derive(&ThemeSpec::default()).window_tint.a < 1.);
    }
}
