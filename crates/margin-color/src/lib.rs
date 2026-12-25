//! The few color types of GPUI that Margin's theme modules use, without GPUI.
//!
//! `margin-android` compiles the desktop app's `tone.rs` and `material.rs`
//! as they are and depends on this crate under the name `gpui_kit`, so both
//! apps derive the same colors from the same source.

/// Hue, saturation, lightness and alpha, each 0–1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsla {
    pub h: f32,
    pub s: f32,
    pub l: f32,
    pub a: f32,
}

/// Red, green, blue and alpha, each 0–1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

pub fn hsla(h: f32, s: f32, l: f32, a: f32) -> Hsla {
    Hsla {
        h: h.clamp(0., 1.),
        s: s.clamp(0., 1.),
        l: l.clamp(0., 1.),
        a: a.clamp(0., 1.),
    }
}

/// `0xRRGGBBAA`.
pub fn rgba(hex: u32) -> Rgba {
    let [r, g, b, a] = hex.to_be_bytes().map(|byte| f32::from(byte) / 255.);
    Rgba { r, g, b, a }
}

impl Hsla {
    pub fn to_rgb(self) -> Rgba {
        self.into()
    }

    /// The same color with its alpha multiplied by `factor`.
    pub fn opacity(self, factor: f32) -> Self {
        Self {
            a: self.a * factor.clamp(0., 1.),
            ..self
        }
    }
}

impl From<Hsla> for Rgba {
    fn from(color: Hsla) -> Self {
        let Hsla { h, s, l, a } = color;
        let c = (1. - (2. * l - 1.).abs()) * s;
        let x = c * (1. - ((h * 6.) % 2. - 1.).abs());
        let m = l - c / 2.;
        let (r, g, b) = match (h * 6.).floor() as i32 {
            0 | 6 => (c, x, 0.),
            1 => (x, c, 0.),
            2 => (0., c, x),
            3 => (0., x, c),
            4 => (x, 0., c),
            _ => (c, 0., x),
        };
        let channel = |v: f32| (v + m).clamp(0., 1.);
        Rgba {
            r: channel(r),
            g: channel(g),
            b: channel(b),
            a,
        }
    }
}

impl From<Rgba> for Hsla {
    fn from(color: Rgba) -> Self {
        let Rgba { r, g, b, a } = color;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let l = (max + min) / 2.;
        let s = if l == 0. || l == 1. || delta == 0. {
            0.
        } else if l < 0.5 {
            delta / (2. * l)
        } else {
            delta / (2. - 2. * l)
        };
        let h = if delta == 0. {
            0.
        } else if max == r {
            ((g - b) / delta).rem_euclid(6.) / 6.
        } else if max == g {
            ((b - r) / delta + 2.) / 6.
        } else {
            ((r - g) / delta + 4.) / 6.
        };
        Hsla { h, s, l, a }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_survives_a_round_trip_through_hsl() {
        for hex in [0x5fd4aeff, 0x1c1c1eff, 0xffffffff, 0x000000ff, 0xcba6f780] {
            let color = rgba(hex);
            let back = Hsla::from(color).to_rgb();
            for (a, b) in [
                (color.r, back.r),
                (color.g, back.g),
                (color.b, back.b),
                (color.a, back.a),
            ] {
                assert!((a - b).abs() < 0.002, "{hex:08x}: {color:?} != {back:?}");
            }
        }
    }
}
