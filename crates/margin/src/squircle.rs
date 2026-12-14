//! Apple-style continuous-corner ("squircle") rounded rectangles.
//!
//! iOS 7+ `UIBezierPath(roundedRect:cornerRadius:)` and
//! `CALayer.cornerCurve = .continuous` do not draw a circular arc per corner:
//! the curvature ramps up from the straight edge, so each corner starts
//! ≈1.528665 × r from the vertex and is built from three cubic Béziers. The
//! coefficients below are the
//! published reverse-engineering of that path by PaintCode, "Code for iOS 7
//! rounded rectangles" (<https://www.paintcodeapp.com/news/code-for-ios-7-rounded-rectangles>),
//! also discussed in Figma's "Desperately seeking squircles"
//! (<https://www.figma.com/blog/desperately-seeking-squircles/>). Like UIKit,
//! the radius is clamped so a corner never spans more than half a side.
//!
//! [`segments`] is pure geometry (unit-tested); [`paint`] draws it with GPUI.

use gpui_kit::{Background, Bounds, PathBuilder, Pixels, Window, point, px};

/// Distance from the vertex, in radii, where a continuous corner starts.
pub const CORNER_EXTENT: f32 = 1.528_664_8;

/// One corner in unit-radius coordinates, measured from the vertex: `x` along
/// the edge the path arrives on, `y` along the edge it leaves on, as
/// `(ctrl1, ctrl2, to)` cubics from the start of the corner to its end. The
/// published path also has a ≈0.04 r straight piece at one end only; it is
/// dropped here so every corner is exactly mirror-symmetric.
const CORNER: [[(f32, f32); 3]; 3] = [
    [
        (1.088_493_2, 0.0),
        (0.868_406_9, 0.0),
        (0.631_494, 0.074_911),
    ],
    [
        (0.372_823_9, 0.169_059),
        (0.169_059, 0.372_823_9),
        (0.074_911, 0.631_494),
    ],
    [(0.0, 0.868_406_9), (0.0, 1.088_493_2), (0.0, CORNER_EXTENT)],
];

/// A path command in plain `f32` coordinates (y down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    MoveTo((f32, f32)),
    LineTo((f32, f32)),
    CubicTo {
        ctrl1: (f32, f32),
        ctrl2: (f32, f32),
        to: (f32, f32),
    },
    Close,
}

/// The radius actually drawn for a `width`×`height` rect: never negative and
/// small enough that two corners meet at most in the middle of a side.
pub fn clamp_radius(width: f32, height: f32, radius: f32) -> f32 {
    let limit = width.min(height).max(0.) / 2. / CORNER_EXTENT;
    radius.clamp(0., limit)
}

/// Closed outline of a continuous-corner rect at (`x`, `y`) sized
/// `width`×`height`, clockwise from the top edge.
pub fn segments(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Vec<Segment> {
    let r = clamp_radius(width, height, radius);
    let (left, top, right, bottom) = (x, y, x + width, y + height);
    // Each corner maps (along, across) unit offsets from its vertex to a point.
    // The path arrives along `a` and leaves along `b`.
    type Map = Box<dyn Fn((f32, f32)) -> (f32, f32)>;
    let corners: [Map; 4] = [
        // Top-right: arrives going right on the top edge, leaves down the right edge.
        Box::new(move |(a, b)| (right - a * r, top + b * r)),
        // Bottom-right: arrives down the right edge, leaves left along the bottom.
        Box::new(move |(a, b)| (right - b * r, bottom - a * r)),
        // Bottom-left: arrives going left, leaves up the left edge.
        Box::new(move |(a, b)| (left + a * r, bottom - b * r)),
        // Top-left: arrives going up, leaves right along the top.
        Box::new(move |(a, b)| (left + b * r, top + a * r)),
    ];
    let mut out = Vec::with_capacity(18);
    out.push(Segment::MoveTo((left + CORNER_EXTENT * r, top)));
    for map in &corners {
        out.push(Segment::LineTo(map((CORNER_EXTENT, 0.))));
        if r == 0. {
            continue;
        }
        for [ctrl1, ctrl2, to] in CORNER {
            out.push(Segment::CubicTo {
                ctrl1: map(ctrl1),
                ctrl2: map(ctrl2),
                to: map(to),
            });
        }
    }
    out.push(Segment::Close);
    out
}

/// Fills and/or strokes a continuous-corner rect. A stroke is drawn inside
/// `bounds`, so its outer edge lands exactly on them (like a CSS border).
pub fn paint(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: Pixels,
    fill: Option<Background>,
    stroke: Option<(Pixels, Background)>,
) {
    let rect = |inset: f32| {
        segments(
            f32::from(bounds.left()) + inset,
            f32::from(bounds.top()) + inset,
            f32::from(bounds.size.width) - inset * 2.,
            f32::from(bounds.size.height) - inset * 2.,
            f32::from(radius) - inset,
        )
    };
    if let Some(color) = fill {
        let mut builder = PathBuilder::fill();
        build(&mut builder, &rect(0.));
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }
    if let Some((width, color)) = stroke {
        let mut builder = PathBuilder::stroke(width);
        build(&mut builder, &rect(f32::from(width) / 2.));
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }
}

fn build(builder: &mut PathBuilder, segments: &[Segment]) {
    let p = |(x, y): (f32, f32)| point(px(x), px(y));
    for segment in segments {
        match *segment {
            Segment::MoveTo(to) => builder.move_to(p(to)),
            Segment::LineTo(to) => builder.line_to(p(to)),
            Segment::CubicTo { ctrl1, ctrl2, to } => {
                builder.cubic_bezier_to(p(to), p(ctrl1), p(ctrl2))
            }
            Segment::Close => builder.close(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(segments: &[Segment]) -> Vec<(f32, f32)> {
        segments
            .iter()
            .flat_map(|s| match *s {
                Segment::MoveTo(p) | Segment::LineTo(p) => vec![p],
                Segment::CubicTo { ctrl1, ctrl2, to } => vec![ctrl1, ctrl2, to],
                Segment::Close => vec![],
            })
            .collect()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn outline_stays_inside_and_touches_every_edge() {
        let pts = points(&segments(10., 20., 14., 14., 4.));
        let min_x = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
        let max_x = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max);
        let min_y = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        let max_y = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        assert!(close(min_x, 10.) && close(max_x, 24.));
        assert!(close(min_y, 20.) && close(max_y, 34.));
    }

    #[test]
    fn outline_is_symmetric_about_both_axes() {
        let pts = points(&segments(0., 0., 30., 20., 5.));
        for &(x, y) in &pts {
            for mirrored in [(30. - x, y), (x, 20. - y)] {
                assert!(
                    pts.iter()
                        .any(|&(mx, my)| close(mx, mirrored.0) && close(my, mirrored.1)),
                    "({x}, {y}) has no mirror {mirrored:?}"
                );
            }
        }
    }

    #[test]
    fn corners_span_the_continuous_extent() {
        let segs = segments(0., 0., 100., 100., 10.);
        assert_eq!(segs[0], Segment::MoveTo((CORNER_EXTENT * 10., 0.)));
        assert_eq!(segs[1], Segment::LineTo((100. - CORNER_EXTENT * 10., 0.)));
        // The top-right corner ends on the right edge, extent below the top.
        let Segment::CubicTo { to, .. } = segs[4] else {
            panic!("corner ends with a cubic");
        };
        assert!(close(to.0, 100.) && close(to.1, CORNER_EXTENT * 10.));
        let cubics = segs
            .iter()
            .filter(|s| matches!(s, Segment::CubicTo { .. }))
            .count();
        assert_eq!(cubics, 12, "three cubics per corner");
        assert_eq!(segs.last(), Some(&Segment::Close));
    }

    #[test]
    fn degenerate_radii_clamp() {
        assert_eq!(clamp_radius(14., 14., -3.), 0.);
        assert!(close(clamp_radius(14., 10., 100.), 5. / CORNER_EXTENT));
        assert_eq!(clamp_radius(0., 10., 4.), 0.);
        // Radius 0 is a plain rectangle: four corners, four edges.
        let square = segments(0., 0., 8., 8., 0.);
        assert!(square.iter().all(|s| !matches!(s, Segment::CubicTo { .. })));
        assert_eq!(points(&square).len(), 5);
        // A huge radius makes corners meet in the middle of the short side.
        let pill = segments(0., 0., 40., 10., 1000.);
        let Segment::MoveTo(start) = pill[0] else {
            panic!()
        };
        assert!(close(start.0, 5.));
        for (x, y) in points(&pill) {
            assert!((-1e-3..=40.001).contains(&x) && (-1e-3..=10.001).contains(&y));
        }
    }
}
