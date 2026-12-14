//! Themes: a window material plus an accent, from which `tone` derives every
//! color Margin paints. Colors only: no radius or spacing knobs.

use gpui_kit::{Hsla, rgba};
use serde::{Deserialize, Serialize};

/// How the window background is made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaterialMode {
    /// macOS 26 clear glass.
    Clear,
    /// An opaque background in the material color.
    Solid,
    /// macOS 26 regular glass (blur before macOS 26). Also what an unknown
    /// mode (a typo, or one from a newer Margin) reads as; serde wants this
    /// fallback last.
    #[default]
    #[serde(other)]
    Regular,
}

/// A color as HSL in degrees / percent; `[h, s, l]` in `settings.json`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hsl(pub f32, pub f32, pub f32);

impl Hsl {
    pub fn to_hsla(self, alpha: f32) -> Hsla {
        hsl(self.0, self.1, self.2, alpha)
    }
    pub fn from_hsla(color: Hsla) -> Self {
        Self(color.h * 360., color.s * 100., color.l * 100.)
    }
    /// `0xRRGGBB`.
    pub fn from_rgb(rgb: u32) -> Self {
        Self::from_hsla(rgba((rgb << 8) | 0xff).into())
    }
    /// Every channel inside its range (non-finite → 0).
    pub fn clamped(self) -> Self {
        let fix = |v: f32, max: f32| if v.is_finite() { v.clamp(0., max) } else { 0. };
        Self(fix(self.0, 360.), fix(self.1, 100.), fix(self.2, 100.))
    }
}

/// `#rrggbb` (lowercase) for a color.
pub fn format_hex(color: Hsl) -> String {
    let c = color.clamped().to_hsla(1.).to_rgb();
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

/// Parses `#rrggbb`, `rrggbb`, `#rgb` or `rgb` (any case, surrounding
/// spaces ignored).
pub fn parse_hex(text: &str) -> Option<Hsl> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let rgb = match digits.len() {
        6 => value,
        3 => {
            let (r, g, b) = ((value >> 8) & 0xf, (value >> 4) & 0xf, value & 0xf);
            ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11)
        }
        _ => return None,
    };
    Some(Hsl::from_rgb(rgb))
}

/// A color a theme sets. The material, accent and results are always set;
/// the others are optional overrides of what `tone` derives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorRole {
    Material,
    Text,
    TextDim,
    Accent,
    Result,
    CodeBg,
    CodeText,
    Task,
}

impl ColorRole {
    pub const ALL: [ColorRole; 8] = [
        ColorRole::Material,
        ColorRole::Text,
        ColorRole::TextDim,
        ColorRole::Accent,
        ColorRole::Result,
        ColorRole::CodeBg,
        ColorRole::CodeText,
        ColorRole::Task,
    ];
    /// Unset, the color is derived from the material and accent.
    pub fn optional(self) -> bool {
        !matches!(
            self,
            ColorRole::Material | ColorRole::Accent | ColorRole::Result
        )
    }

    /// A few ready colors (`0xRRGGBB`) offered beside the color picker:
    /// Margin's own first, then macOS system colors and common neutrals.
    pub fn presets(self) -> &'static [u32] {
        match self {
            ColorRole::Material => &[0x1c1c1e, 0x1e1e2e, 0x2e3440, 0xf4f6fa, 0xf6f0e3],
            ColorRole::Text => &[0xe8e8e8, 0xffffff, 0xcdd6f4, 0x1d1d1f, 0x3a3a3c],
            ColorRole::TextDim => &[0x8a8a8a, 0xa1a1a6, 0x6e6e73, 0x908caa],
            ColorRole::Accent => &[0x5fd4ae, 0x0a84ff, 0xbf5af2, 0xff375f, 0xff9f0a],
            ColorRole::Result => &[0x7fd1b9, 0x64d2ff, 0xffd60a, 0xff9f0a, 0xa6e3a1],
            ColorRole::CodeBg => &[0x282829, 0x313244, 0x3b4252, 0xe5e5ea, 0xece4d4],
            ColorRole::CodeText => &[0xe8e8e8, 0xcdd6f4, 0xf5c2e7, 0x1d1d1f],
            ColorRole::Task => &[0x5fd4ae, 0x30d158, 0x0a84ff, 0xff9f0a, 0xff375f],
        }
    }
}

/// A named theme. Built-in themes are read-only; custom ones live in
/// `settings.json` (`custom_themes`) and the active name in `theme`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeSpec {
    pub name: String,
    pub mode: MaterialMode,
    /// Percent alpha of the color veil over the glass (0–100).
    pub opacity: f32,
    /// Percent tint of the native glass (0–100).
    pub tint: f32,
    /// Material color, HSL in degrees / percent.
    pub hue: f32,
    pub saturation: f32,
    pub lightness: f32,
    /// Accent (caret, checkboxes, selection, active states), HSL.
    pub accent_hue: f32,
    pub accent_saturation: f32,
    pub accent_lightness: f32,
    /// Math results in the margin, HSL.
    pub result_hue: f32,
    pub result_saturation: f32,
    pub result_lightness: f32,
    /// Optional overrides; unset, `tone` derives them. Contrast minimums
    /// still apply to a set color.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Hsl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_dim: Option<Hsl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_bg: Option<Hsl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code_text: Option<Hsl>,
    /// Task checkboxes (the accent when unset).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<Hsl>,
}

impl Default for ThemeSpec {
    /// "Margin": a near-black veil (#1c1c1e at 50 %) over regular glass, so
    /// the blurred desktop clearly shows through (like Raycast's notes);
    /// mint accent #5fd4ae and results #7fd1b9.
    fn default() -> Self {
        Self {
            name: DEFAULT_THEME.into(),
            mode: MaterialMode::Regular,
            opacity: 50.,
            tint: 0.,
            hue: 240.,
            saturation: 3.45,
            lightness: 11.37,
            accent_hue: 160.51,
            accent_saturation: 57.64,
            accent_lightness: 60.2,
            result_hue: 162.44,
            result_saturation: 47.13,
            result_lightness: 65.88,
            text: None,
            text_dim: None,
            code_bg: None,
            code_text: None,
            task: None,
        }
    }
}

/// Name of the default theme, as persisted in `settings.json`.
pub const DEFAULT_THEME: &str = "Margin";

/// A scalar of a theme's window, for the settings UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    /// Percent alpha of the color veil over the glass.
    Opacity,
    /// Percent tint of the native glass.
    Tint,
}

impl ThemeSpec {
    pub fn value(&self, knob: Knob) -> f32 {
        match knob {
            Knob::Opacity => self.opacity,
            Knob::Tint => self.tint,
        }
    }
    /// Sets a knob, clamped to 0–100; a non-finite value is ignored.
    pub fn set(&mut self, knob: Knob, value: f32) {
        if value.is_finite() {
            let value = value.clamp(0., 100.);
            match knob {
                Knob::Opacity => self.opacity = value,
                Knob::Tint => self.tint = value,
            }
        }
    }
    /// The color set for `role`; `None` for an unset override.
    pub fn color_of(&self, role: ColorRole) -> Option<Hsl> {
        match role {
            ColorRole::Material => Some(Hsl(self.hue, self.saturation, self.lightness)),
            ColorRole::Accent => Some(Hsl(
                self.accent_hue,
                self.accent_saturation,
                self.accent_lightness,
            )),
            ColorRole::Result => Some(Hsl(
                self.result_hue,
                self.result_saturation,
                self.result_lightness,
            )),
            ColorRole::Text => self.text,
            ColorRole::TextDim => self.text_dim,
            ColorRole::CodeBg => self.code_bg,
            ColorRole::CodeText => self.code_text,
            ColorRole::Task => self.task,
        }
    }
    /// Sets the color of `role`, clamped to the HSL ranges.
    pub fn set_color(&mut self, role: ColorRole, color: Hsl) {
        let Hsl(h, s, l) = color.clamped();
        match role {
            ColorRole::Material => (self.hue, self.saturation, self.lightness) = (h, s, l),
            ColorRole::Accent => {
                (
                    self.accent_hue,
                    self.accent_saturation,
                    self.accent_lightness,
                ) = (h, s, l)
            }
            ColorRole::Result => {
                (
                    self.result_hue,
                    self.result_saturation,
                    self.result_lightness,
                ) = (h, s, l)
            }
            _ => *self.override_mut(role) = Some(Hsl(h, s, l)),
        }
    }
    /// Unsets an override so `tone` derives it again; no-op for the
    /// material, accent and results.
    pub fn clear_color(&mut self, role: ColorRole) {
        if role.optional() {
            *self.override_mut(role) = None;
        }
    }
    fn override_mut(&mut self, role: ColorRole) -> &mut Option<Hsl> {
        match role {
            ColorRole::Text => &mut self.text,
            ColorRole::TextDim => &mut self.text_dim,
            ColorRole::CodeBg => &mut self.code_bg,
            ColorRole::CodeText => &mut self.code_text,
            ColorRole::Task => &mut self.task,
            ColorRole::Material | ColorRole::Accent | ColorRole::Result => {
                unreachable!("{role:?} is not an override")
            }
        }
    }
    /// The same theme with every value inside its range (a hand-edited
    /// `settings.json` can hold anything).
    pub fn clamped(&self) -> Self {
        let mut spec = self.clone();
        let fix = |v: f32| if v.is_finite() { v.clamp(0., 100.) } else { 0. };
        spec.opacity = fix(spec.opacity);
        spec.tint = fix(spec.tint);
        for role in ColorRole::ALL {
            if let Some(color) = spec.color_of(role) {
                spec.set_color(role, color);
            }
        }
        spec
    }
    /// The accent as chosen, before any contrast correction.
    pub fn accent(&self) -> Hsla {
        hsl(
            self.accent_hue,
            self.accent_saturation,
            self.accent_lightness,
            1.,
        )
    }
    /// The results color as chosen, before any contrast correction.
    pub fn result(&self) -> Hsla {
        hsl(
            self.result_hue,
            self.result_saturation,
            self.result_lightness,
            1.,
        )
    }
    /// The material color at `alpha` (0–1).
    pub fn color(&self, alpha: f32) -> Hsla {
        hsl(self.hue, self.saturation, self.lightness, alpha)
    }
    /// The veil GPUI paints over the glass: the material color at the
    /// background opacity, opaque in Solid mode.
    pub fn background(&self) -> Hsla {
        self.color(if self.glass() {
            self.opacity / 100.
        } else {
            1.
        })
    }
    /// The native glass tint, `None` at zero tint or without glass.
    pub fn glass_tint(&self) -> Option<Hsla> {
        (self.glass() && self.tint > 0.).then(|| self.color(self.tint / 100.))
    }
    pub fn glass(&self) -> bool {
        self.mode != MaterialMode::Solid
    }
}

/// HSL in degrees / percent, as the knobs hold it.
fn hsl(hue: f32, saturation: f32, lightness: f32, alpha: f32) -> Hsla {
    Hsla {
        h: (hue / 360.).rem_euclid(1.),
        s: saturation / 100.,
        l: lightness / 100.,
        a: alpha,
    }
}

/// A port of an editor theme from its published hex colors:
/// [base, text, subtext, code surface], accent, results, tasks.
type Port = (&'static str, [u32; 4], u32, u32, Option<u32>);

/// The read-only built-in themes; the first is the default ("Margin").
/// Names are persisted in `settings.json`: never rename one.
pub fn builtin_themes() -> Vec<ThemeSpec> {
    // Margin's own: (name, mode, opacity, tint, material HSL, accent HSL,
    // results HSL).
    type Own = (
        &'static str,
        MaterialMode,
        f32,
        f32,
        [f32; 3],
        [f32; 3],
        [f32; 3],
    );
    const OWN: [Own; 5] = [
        // Cool daylight glass with a deep green accent.
        (
            "Daylight",
            MaterialMode::Regular,
            62.,
            0.,
            [220., 14., 97.],
            [161., 78., 30.],
            [168., 62., 27.],
        ),
        // Neutral grey glass, silver accent, amber results.
        (
            "Graphite",
            MaterialMode::Regular,
            80.,
            0.,
            [220., 6., 17.],
            [214., 14., 74.],
            [38., 78., 68.],
        ),
        // Deep blue glass, a bright system-blue accent.
        (
            "Midnight",
            MaterialMode::Regular,
            80.,
            30.,
            [226., 48., 12.],
            [212., 100., 68.],
            [188., 72., 68.],
        ),
        // Warm opaque paper, terracotta accent, ink-blue results.
        (
            "Paper",
            MaterialMode::Solid,
            100.,
            0.,
            [40., 38., 94.],
            [16., 68., 44.],
            [208., 56., 34.],
        ),
        // Clear glass with a light veil: the desktop shows through.
        (
            "Clear",
            MaterialMode::Clear,
            42.,
            0.,
            [240., 6., 8.],
            [186., 86., 64.],
            [168., 64., 72.],
        ),
    ];
    // Over nearly opaque regular glass, so the colors stay the project's.
    const PORTS: [Port; 9] = [
        (
            "Catppuccin Mocha",
            [0x1e1e2e, 0xcdd6f4, 0xa6adc8, 0x313244],
            0xcba6f7,
            0x94e2d5,
            Some(0xa6e3a1),
        ),
        (
            "Catppuccin Macchiato",
            [0x24273a, 0xcad3f5, 0xa5adcb, 0x363a4f],
            0xc6a0f6,
            0x8bd5ca,
            Some(0xa6da95),
        ),
        (
            "Catppuccin Frappé",
            [0x303446, 0xc6d0f5, 0xa5adce, 0x414559],
            0xca9ee6,
            0x81c8be,
            Some(0xa6d189),
        ),
        (
            "Catppuccin Latte",
            [0xeff1f5, 0x4c4f69, 0x6c6f85, 0xccd0da],
            0x8839ef,
            0x179299,
            Some(0x40a02b),
        ),
        (
            "Tokyo Night",
            [0x1a1b26, 0xc0caf5, 0xa9b1d6, 0x292e42],
            0x7aa2f7,
            0x9ece6a,
            Some(0x73daca),
        ),
        (
            "Nord",
            [0x2e3440, 0xeceff4, 0xd8dee9, 0x3b4252],
            0x88c0d0,
            0xa3be8c,
            None,
        ),
        (
            "Dracula",
            [0x282a36, 0xf8f8f2, 0x6272a4, 0x44475a],
            0xbd93f9,
            0x50fa7b,
            Some(0xff79c6),
        ),
        (
            "Gruvbox Dark",
            [0x282828, 0xebdbb2, 0xa89984, 0x3c3836],
            0xfe8019,
            0x8ec07c,
            Some(0xb8bb26),
        ),
        (
            "Rosé Pine",
            [0x191724, 0xe0def4, 0x908caa, 0x26233a],
            0xc4a7e7,
            0x9ccfd8,
            Some(0xebbcba),
        ),
    ];
    let mut themes = vec![ThemeSpec::default()];
    themes.extend(OWN.into_iter().map(|(name, mode, opacity, tint, m, a, r)| {
        let mut spec = ThemeSpec {
            name: name.into(),
            mode,
            opacity,
            tint,
            ..ThemeSpec::default()
        };
        spec.set_color(ColorRole::Material, Hsl(m[0], m[1], m[2]));
        spec.set_color(ColorRole::Accent, Hsl(a[0], a[1], a[2]));
        spec.set_color(ColorRole::Result, Hsl(r[0], r[1], r[2]));
        spec
    }));
    themes.extend(PORTS.into_iter().map(
        |(name, [base, text, dim, code_bg], accent, result, task)| {
            let mut spec = ThemeSpec {
                name: name.into(),
                mode: MaterialMode::Regular,
                opacity: 94.,
                tint: 0.,
                ..ThemeSpec::default()
            };
            for (role, rgb) in [
                (ColorRole::Material, Some(base)),
                (ColorRole::Text, Some(text)),
                (ColorRole::TextDim, Some(dim)),
                (ColorRole::CodeBg, Some(code_bg)),
                (ColorRole::Accent, Some(accent)),
                (ColorRole::Result, Some(result)),
                (ColorRole::Task, task),
            ] {
                if let Some(rgb) = rgb {
                    spec.set_color(role, Hsl::from_rgb(rgb));
                }
            }
            spec
        },
    ));
    themes
}

/// The theme named `name`: a built-in, else a custom one, else the default.
pub fn find_theme(name: &str, custom: &[ThemeSpec]) -> ThemeSpec {
    builtin_themes()
        .into_iter()
        .chain(custom.iter().cloned())
        .find(|theme| theme.name == name)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knobs_and_colors_clamp_to_their_range() {
        let mut spec = ThemeSpec::default();
        for knob in [Knob::Opacity, Knob::Tint] {
            spec.set(knob, 30.);
            assert_eq!(spec.value(knob), 30., "{knob:?}");
            spec.set(knob, 150.);
            assert_eq!(spec.value(knob), 100., "{knob:?} clamps high");
            spec.set(knob, f32::NAN);
            assert_eq!(spec.value(knob), 100., "{knob:?} ignores NaN");
        }
        for role in ColorRole::ALL {
            spec.set_color(role, Hsl(400., -3., 50.));
            assert_eq!(spec.color_of(role), Some(Hsl(360., 0., 50.)), "{role:?}");
        }
        spec.clear_color(ColorRole::Text);
        spec.clear_color(ColorRole::Accent);
        assert_eq!(spec.color_of(ColorRole::Text), None);
        assert!(spec.color_of(ColorRole::Accent).is_some(), "always set");
    }

    #[test]
    fn every_preset_is_a_distinct_color_that_round_trips_its_hex() {
        for role in ColorRole::ALL {
            let presets = role.presets();
            assert!((3..=6).contains(&presets.len()), "{role:?}");
            let mut hexes: Vec<_> = presets
                .iter()
                .map(|&rgb| format_hex(Hsl::from_rgb(rgb)))
                .collect();
            for (hex, rgb) in hexes.iter().zip(presets) {
                assert_eq!(*hex, format!("#{rgb:06x}"));
            }
            hexes.sort();
            hexes.dedup();
            assert_eq!(hexes.len(), presets.len(), "{role:?}");
        }
    }

    #[test]
    fn clamped_repairs_hand_edited_values() {
        let spec = ThemeSpec {
            opacity: 400.,
            hue: f32::INFINITY,
            lightness: -3.,
            text: Some(Hsl(10., 200., f32::NAN)),
            ..ThemeSpec::default()
        }
        .clamped();
        assert_eq!((spec.opacity, spec.hue, spec.lightness), (100., 0., 0.));
        assert_eq!(spec.text, Some(Hsl(10., 100., 0.)));
    }

    #[test]
    fn hex_parses_formats_and_round_trips() {
        for hex in [
            "#1e1e2e", "#cdd6f4", "#000000", "#ffffff", "#8839ef", "#ff0000",
        ] {
            assert_eq!(format_hex(parse_hex(hex).unwrap()), hex);
        }
        assert_eq!(format_hex(parse_hex(" CBA6F7 ").unwrap()), "#cba6f7");
        assert_eq!(format_hex(parse_hex("#f0a").unwrap()), "#ff00aa");
        for bad in ["", "#", "#12345", "#1234567", "#gg0000", "red", "#+12345"] {
            assert_eq!(parse_hex(bad), None, "{bad:?}");
        }
        // Every built-in color survives a trip through its hex.
        for spec in builtin_themes() {
            for role in ColorRole::ALL {
                if let Some(color) = spec.color_of(role) {
                    let hex = format_hex(color);
                    assert_eq!(format_hex(parse_hex(&hex).unwrap()), hex);
                }
            }
        }
    }

    #[test]
    fn serde_round_trips_and_fills_missing_fields_from_the_default() {
        let themes = builtin_themes();
        let json = serde_json::to_string(&themes).unwrap();
        let back: Vec<ThemeSpec> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, themes);

        let partial: ThemeSpec =
            serde_json::from_str(r#"{"name":"Mine","mode":"Solid","accent_hue":30}"#).unwrap();
        assert_eq!(
            partial,
            ThemeSpec {
                name: "Mine".into(),
                mode: MaterialMode::Solid,
                accent_hue: 30.,
                ..ThemeSpec::default()
            }
        );
        // A v0.2 theme (no overrides) loads, and the default writes none.
        let v02 = r#"{"name":"Old","mode":"Regular","opacity":80,"tint":0,"hue":220,
            "saturation":6,"lightness":17,"accent_hue":214,"accent_saturation":14,
            "accent_lightness":74,"result_hue":38,"result_saturation":78,
            "result_lightness":68}"#;
        let old: ThemeSpec = serde_json::from_str(v02).unwrap();
        assert_eq!((old.text, old.code_bg, old.task), (None, None, None));
        assert_eq!(old.hue, 220.);
        let json = serde_json::to_value(ThemeSpec::default()).unwrap();
        assert!(json.get("text").is_none());
        let with: ThemeSpec = serde_json::from_str(r#"{"text":[10,20,30]}"#).unwrap();
        assert_eq!(with.text, Some(Hsl(10., 20., 30.)));
    }

    #[test]
    fn builtins_start_with_the_default_and_have_unique_names() {
        let themes = builtin_themes();
        assert_eq!(themes[0], ThemeSpec::default());
        assert_eq!(themes[0].name, DEFAULT_THEME);
        let mut names: Vec<_> = themes.iter().map(|t| t.name.as_str()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), themes.len());
        for name in [
            "Daylight",
            "Graphite",
            "Midnight",
            "Paper",
            "Clear",
            "Catppuccin Mocha",
            "Catppuccin Macchiato",
            "Catppuccin Frappé",
            "Catppuccin Latte",
            "Tokyo Night",
            "Nord",
            "Dracula",
            "Gruvbox Dark",
            "Rosé Pine",
        ] {
            assert!(names.contains(&name), "{name}");
        }
        assert!(themes.iter().any(|t| t.mode == MaterialMode::Solid));
        assert!(themes.iter().any(|t| t.mode == MaterialMode::Clear));
        let mocha = find_theme("Catppuccin Mocha", &[]);
        assert_eq!(
            format_hex(mocha.color_of(ColorRole::Material).unwrap()),
            "#1e1e2e"
        );
        assert_eq!(
            format_hex(mocha.color_of(ColorRole::Accent).unwrap()),
            "#cba6f7"
        );
        assert_eq!(format_hex(mocha.text.unwrap()), "#cdd6f4");
        // Midnight keeps its v0.2 values (users may have it selected).
        let midnight = find_theme("Midnight", &[]);
        assert_eq!((midnight.opacity, midnight.tint), (80., 30.));
        assert_eq!(
            midnight.color_of(ColorRole::Accent),
            Some(Hsl(212., 100., 68.))
        );
    }

    #[test]
    fn find_theme_prefers_builtins_then_custom_then_the_default() {
        let custom = ThemeSpec {
            name: "Mine".into(),
            hue: 10.,
            ..ThemeSpec::default()
        };
        assert_eq!(find_theme("Paper", &[]).name, "Paper");
        assert_eq!(find_theme("Mine", std::slice::from_ref(&custom)), custom);
        assert_eq!(find_theme("Gone", &[custom]), ThemeSpec::default());
    }

    #[test]
    fn glass_tint_and_background_follow_the_mode() {
        let mut spec = ThemeSpec {
            tint: 40.,
            opacity: 30.,
            ..ThemeSpec::default()
        };
        assert_eq!(spec.glass_tint().map(|t| t.a), Some(0.4));
        assert_eq!(spec.background().a, 0.3);
        spec.mode = MaterialMode::Solid;
        assert_eq!(spec.glass_tint(), None);
        assert_eq!(spec.background().a, 1.);
    }
}
