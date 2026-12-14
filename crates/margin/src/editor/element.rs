//! The custom element that paints the editor: styled lines, decorations,
//! selection, caret and margin results. It also registers the platform input
//! handler so IME, dead keys and emoji reach the editor.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AvailableSpace, BorderStyle, Bounds, ContentMask, Corners, CursorStyle,
    DispatchPhase, Element, ElementId, ElementInputHandler, Entity, GlobalElementId, Hitbox,
    HitboxBehavior, Hsla, ImageCacheError, ImgResourceLoader, InspectorElementId, IntoElement,
    LayoutId, MouseMoveEvent, ParentElement, PathBuilder, Pixels, Point, RenderImage, Resource,
    ShapedLine, Size, Style, Styled, TextAlign, Window, canvas, div, fill, font, point, px, quad,
    relative, size, transparent_black,
};

use super::layout::{self, Decoration};
use super::{
    DocLayout, DropIndicator, Editor, PaintState, code_block_bounds, copy_button_bounds, fade_bands,
};
use crate::{squircle, theme};

/// Corner radius of the wash behind a hovered drag handle.
const GRIP_WASH_RADIUS: f32 = 5.;

pub(crate) struct EditorElement {
    editor: Entity<Editor>,
}

impl EditorElement {
    pub fn new(editor: Entity<Editor>) -> Self {
        Self { editor }
    }
}

/// What the document is painted from; shared by the edge fade bands.
struct Scene {
    layout: Rc<DocLayout>,
    state: PaintState,
    placeholder: Option<ShapedLine>,
    /// Decoded images of visible image lines (missing while loading).
    images: HashMap<usize, Result<Arc<RenderImage>, ImageCacheError>>,
}

/// A band of the editor at full opacity and the lines in it.
struct Band {
    bounds: Bounds<Pixels>,
    lines: Range<usize>,
}

pub(crate) struct Prepaint {
    scene: Rc<Scene>,
    /// The whole editor: hover state goes once the pointer is off it.
    area: Hitbox,
    /// Bands painted directly, at full opacity.
    full: Vec<Band>,
    /// Every pass inside the edge fades, at its own opacity.
    faded: Option<AnyElement>,
    /// Checkboxes and results: pointer cursor.
    hitboxes: Vec<Hitbox>,
    /// The drag handle: open-hand cursor.
    grip: Option<Hitbox>,
    /// An image's resize handle: diagonal resize cursor.
    image_handle: Option<Hitbox>,
    /// The live width shown while an image is resized.
    resize_label: Option<ShapedLine>,
}

impl IntoElement for EditorElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let layout = self
            .editor
            .update(cx, |editor, _| editor.prepare_layout(bounds, window));
        let state = self.editor.read(cx).paint_state(window);
        let visible = layout.visible_lines(
            bounds.top() - state.origin.y,
            bounds.bottom() - state.origin.y,
        );
        let mut images = HashMap::new();
        for line in visible.clone() {
            if let Some(image) = &layout.lines[line].image {
                let source = Resource::Path(image.path.clone());
                // Re-renders the editor once the image is decoded.
                if let Some(result) = window.use_asset::<ImgResourceLoader>(&source, cx) {
                    images.insert(line, result);
                }
            }
        }
        let editor = self.editor.read(cx);
        let area = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let grip = state
            .grip
            .map(|bounds| window.insert_hitbox(bounds.dilate(px(3.)), HitboxBehavior::Normal));
        let image_handle = state
            .image_handle
            .map(|bounds| window.insert_hitbox(bounds.dilate(px(4.)), HitboxBehavior::Normal));
        let mut hitboxes = Vec::new();
        for line in visible.clone() {
            let targets = [
                editor.task_checkbox_bounds(line),
                editor.result_bounds(line),
            ];
            for target in targets.into_iter().flatten() {
                hitboxes.push(window.insert_hitbox(target, HitboxBehavior::Normal));
            }
        }
        if let Some(open) = state.hovered_code
            && let Some(button) = editor.code_copy_bounds(open)
        {
            hitboxes.push(window.insert_hitbox(button, HitboxBehavior::Normal));
        }
        if state.grip_alpha < 1. {
            // The handle is fading in.
            window.request_animation_frame();
        }
        let placeholder = editor.placeholder().map(|text| {
            layout::shape_plain(
                text,
                font(layout::BODY_FONT),
                theme::marker().into(),
                state.font_size,
                window,
            )
        });
        let resize_label = state.image_resize.map(|(_, width)| {
            layout::shape_plain(
                &format!("{} px", f32::from(width).round() as i32),
                layout::result_font(),
                theme::text().into(),
                layout::scaled(RESIZE_LABEL_SIZE, state.font_size),
                window,
            )
        });
        let scene = Rc::new(Scene {
            layout,
            state,
            placeholder,
            images,
        });
        let (full, faded) = prepaint_fades(&scene, visible, bounds, window, cx);
        Prepaint {
            scene,
            area,
            full,
            faded,
            hitboxes,
            grip,
            image_handle,
            resize_label,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        for hitbox in &prepaint.hitboxes {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        }
        if let Some(hitbox) = &prepaint.grip {
            window.set_cursor_style(CursorStyle::OpenHand, hitbox);
        }
        if let Some(hitbox) = &prepaint.image_handle {
            window.set_cursor_style(CursorStyle::ResizeUpLeftDownRight, hitbox);
        }
        // The editor hears no moves once the pointer is on the title bar or
        // the pill (they block the mouse) or a popup's backdrop, so its
        // hover would stay; drop it as the pointer leaves the editor.
        let area = prepaint.area.clone();
        let editor = self.editor.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && !area.is_hovered(window) {
                editor.update(cx, |editor, cx| editor.clear_hover(cx));
            }
        });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for band in &prepaint.full {
                window.with_content_mask(
                    Some(ContentMask {
                        bounds: band.bounds,
                    }),
                    |window| {
                        paint_document(
                            &prepaint.scene,
                            band.lines.clone(),
                            Layer::All,
                            band.bounds,
                            window,
                            cx,
                        )
                    },
                );
            }
            if let Some(faded) = &mut prepaint.faded {
                faded.paint(window, cx);
            }
            paint_overlays(prepaint, window, cx);
        });
    }
}

/// Text size of the live width badge shown while resizing an image.
const RESIZE_LABEL_SIZE: f32 = 11.5;

/// What a pass of [`paint_document`] draws.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    /// Everything (the band at full opacity).
    All,
    /// Everything but text: images, code blocks, washes, selection, caret.
    Back,
    /// Text rows: glyphs, list markers, results.
    Text,
}

/// Splits the editor by edge fade opacity (see [`super::fade_bands`]).
/// Content scrolled under the title bar or the pill fades by itself, on any
/// window material and with no overlay color: inside a fade, each
/// one-device-pixel band paints what is behind the text (images, code
/// blocks, washes) at its own opacity, and each text row paints once at the
/// opacity of its middle. Returns the bands at full opacity and one element
/// holding every faded pass (one layout pass for all of them).
fn prepaint_fades(
    scene: &Rc<Scene>,
    visible: Range<usize>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> (Vec<Band>, Option<AnyElement>) {
    let state = &scene.state;
    let lines_in = |top: Pixels, bottom: Pixels| {
        let lines = scene
            .layout
            .visible_lines(top - state.origin.y, bottom - state.origin.y);
        let start = lines.start.max(visible.start);
        start..lines.end.min(visible.end).max(start)
    };
    let band_at = |top: f32, bottom: f32| {
        Bounds::new(
            point(bounds.left(), px(top)),
            size(bounds.size.width, px(bottom - top)),
        )
    };
    let mut full = Vec::new();
    let mut passes = Vec::new();
    // Runs of faded bands, where text rows fade.
    let mut zones: Vec<(f32, f32)> = Vec::new();
    for (top, bottom, alpha) in fade_bands(
        &state.fade,
        f32::from(bounds.top()),
        f32::from(bounds.bottom()),
        window.scale_factor(),
    ) {
        let band = band_at(top, bottom);
        let lines = lines_in(band.top(), band.bottom());
        if alpha >= 1. {
            full.push(Band {
                bounds: band,
                lines,
            });
            continue;
        }
        match zones.last_mut() {
            Some(zone) if zone.1 == top => zone.1 = bottom,
            _ => zones.push((top, bottom)),
        }
        passes.push(faded_pass(scene, lines, Layer::Back, band, alpha, bounds));
    }
    for (zone_top, zone_bottom) in zones {
        for index in lines_in(px(zone_top), px(zone_bottom)) {
            let line = &scene.layout.lines[index];
            if line.text_hidden {
                continue;
            }
            let line_top = f32::from(state.origin.y + line.y);
            let row_height = f32::from(line.row_height);
            for row in 0..line.shaped.rows() {
                let row_top = (line_top + row_height * row as f32).max(zone_top);
                let row_bottom = (line_top + row_height * (row + 1) as f32).min(zone_bottom);
                if row_bottom <= row_top {
                    continue;
                }
                let alpha = state.fade.alpha((row_top + row_bottom) / 2.);
                let band = band_at(row_top, row_bottom);
                passes.push(faded_pass(
                    scene,
                    index..index + 1,
                    Layer::Text,
                    band,
                    alpha,
                    bounds,
                ));
            }
        }
    }
    let faded = (!passes.is_empty()).then(|| {
        let mut element = div().size_full().children(passes).into_any_element();
        element.prepaint_as_root(
            bounds.origin,
            bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        element
    });
    (full, faded)
}

/// `layer` of `lines` painted at `alpha`, clipped to `band`.
fn faded_pass(
    scene: &Rc<Scene>,
    lines: Range<usize>,
    layer: Layer,
    band: Bounds<Pixels>,
    alpha: f32,
    bounds: Bounds<Pixels>,
) -> AnyElement {
    let scene = scene.clone();
    div()
        .absolute()
        .left(band.left() - bounds.left())
        .top(band.top() - bounds.top())
        .w(band.size.width)
        .h(band.size.height)
        .overflow_hidden()
        .opacity(alpha)
        .child(
            canvas(
                |_, _, _| {},
                move |_, _, window, cx| paint_document(&scene, lines, layer, band, window, cx),
            )
            .size_full(),
        )
        .into_any_element()
}

/// Rounds a y coordinate to whole device pixels, so text and boxes stay
/// crisp while line pitch stays fractional.
fn snap(value: Pixels, scale: f32) -> Pixels {
    px((f32::from(value) * scale).round() / scale)
}

/// `layer` of the document's `lines` and of what is drawn with them (code
/// blocks, hover washes, the caret) that reaches into `band`; the caller
/// clips to it.
fn paint_document(
    scene: &Scene,
    lines: Range<usize>,
    layer: Layer,
    band: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let layout = &scene.layout;
    let state = &scene.state;
    let selection = &state.selection;
    let scale = window.scale_factor();
    let back = layer != Layer::Text;
    let text = layer != Layer::Back;
    let hits = |rect: Bounds<Pixels>| rect.bottom() > band.top() && rect.top() < band.bottom();

    if layer == Layer::All
        && let Some(placeholder) = &scene.placeholder
    {
        let row = layout::row_height(state.font_size);
        let origin = point(state.origin.x, snap(state.origin.y, scale));
        placeholder
            .paint(origin, row, TextAlign::Left, None, window, cx)
            .ok();
    }

    if back {
        for block in &layout.code_blocks {
            let rect = code_block_bounds(block, state.origin, layout.text_width);
            if !hits(rect) {
                continue;
            }
            let rect = Bounds::new(point(rect.left(), snap(rect.top(), scale)), rect.size);
            window.paint_quad(quad(
                rect,
                px(layout::CODE_RADIUS),
                theme::code_bg(),
                px(1.),
                theme::code_border(),
                BorderStyle::default(),
            ));
        }
        let washes = [
            state
                .grip_wash
                .map(|wash| (wash, Hsla::from(theme::hover()), px(GRIP_WASH_RADIUS))),
            match state.drop {
                Some(DropIndicator::Row(row)) => Some((row, theme::accent_wash().into(), px(6.))),
                _ => None,
            },
        ];
        for (row, color, radius) in washes.into_iter().flatten() {
            if hits(row) {
                window.paint_quad(quad(
                    row,
                    radius,
                    color,
                    px(0.),
                    transparent_black(),
                    BorderStyle::default(),
                ));
            }
        }
    }

    for index in lines.clone() {
        let line = &layout.lines[index];
        let shaped = &line.shaped;
        let origin = point(state.origin.x, snap(state.origin.y + line.y, scale));
        let line_start = layout.line_starts[index];
        let line_end = line_start + shaped.len();

        if back && let Some(image) = &line.image {
            let bounds = Bounds::new(point(origin.x, origin.y + line.image_top()), image.size);
            match scene.images.get(&index) {
                Some(Ok(data)) => {
                    // The layout sizes images from their file header; if the
                    // decoded picture disagrees, fit it inside, never stretch.
                    let bounds = contain(bounds, data.size(0).width.0, data.size(0).height.0);
                    window
                        .paint_image(
                            bounds,
                            bounds,
                            Corners::all(px(theme::IMAGE_RADIUS)),
                            data.clone(),
                            0,
                            false,
                        )
                        .ok();
                }
                // Loading or undecodable: hold the space with a quiet tile.
                _ => window.paint_quad(quad(
                    bounds,
                    px(theme::IMAGE_RADIUS),
                    theme::code_bg(),
                    px(0.),
                    transparent_black(),
                    BorderStyle::default(),
                )),
            }
            // A selected image is tinted like selected text.
            if selection.start < line_end && selection.end > line_start {
                window.paint_quad(quad(
                    bounds,
                    px(theme::IMAGE_RADIUS),
                    theme::selection(),
                    px(0.),
                    transparent_black(),
                    BorderStyle::default(),
                ));
            }
        }
        if line.text_hidden {
            continue;
        }

        if back {
            for decoration in &shaped.decorations {
                paint_background_decoration(decoration, origin, window);
            }
        }

        if back
            && !selection.is_empty()
            && selection.start <= line_end
            && selection.end > line_start
        {
            let start = selection.start.max(line_start) - line_start;
            let end = selection.end.min(line_end) - line_start;
            let mut rects = shaped.range_rects(start..end, line.row_height);
            if selection.end > line_end {
                // The newline is selected too: show it as a sliver past the text.
                let row = shaped.rows() - 1;
                let x = shaped.x_in_row(shaped.len(), row);
                let width = (line.font_size * 0.4).round();
                let y = line.row_height * row as f32;
                match rects.last_mut() {
                    Some(last) if last.origin.y == y => last.size.width += width,
                    _ => rects.push(Bounds::new(point(x, y), size(width, line.row_height))),
                }
            }
            for rect in rects {
                window.paint_quad(fill(offset(rect, origin), theme::selection()));
            }
        }

        if !text {
            continue;
        }
        shaped
            .wrapped
            .paint(
                point(origin.x + shaped.indent, origin.y),
                line.row_height,
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .ok();

        paint_markers(
            &shaped.decorations,
            origin,
            line.row_height,
            scale,
            window,
            cx,
        );

        if let Some(result) = &line.result {
            let x = origin.x + layout.text_width - result.width;
            let highlighted = state.hovered_result == Some(index) || state.copied == Some(index);
            if highlighted {
                let height = (line.row_height - px(4.)).max(px(0.));
                let pill = Bounds::new(
                    point(x - px(6.), origin.y + (line.row_height - height) / 2.),
                    size(result.width + px(12.), height),
                );
                let color = Hsla::from(theme::result()).opacity(0.14);
                window.paint_quad(quad(
                    pill,
                    px(6.),
                    color,
                    px(0.),
                    transparent_black(),
                    BorderStyle::default(),
                ));
            }
            result
                .line
                .paint(
                    point(x, origin.y),
                    line.row_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .ok();
        }
    }

    if !back {
        return;
    }
    for block in &layout.code_blocks {
        let button = copy_button_bounds(block, state.origin, layout.text_width, state.font_size);
        if hits(button) {
            paint_code_header(block, scene, window, cx);
        }
    }
    if let Some(bounds) = state.grip
        && hits(bounds)
    {
        paint_grip(bounds, state.grip_alpha, window);
    }

    if state.show_caret && !layout.lines.is_empty() {
        let (_, caret) = layout.caret_bounds(state.cursor);
        let caret = Bounds::new(
            point(
                state.origin.x + caret.left(),
                snap(state.origin.y + caret.top(), scale),
            ),
            caret.size,
        );
        if hits(caret) {
            window.paint_quad(fill(caret, theme::cursor()));
        }
    }
}

/// What floats over the document while the pointer works on it (drop
/// line, image resize handle and width badge, dragged item), unfaded.
fn paint_overlays(prepaint: &Prepaint, window: &mut Window, cx: &mut App) {
    let layout = &prepaint.scene.layout;
    let state = &prepaint.scene.state;
    let scale = window.scale_factor();
    if let Some(DropIndicator::Line(line)) = state.drop {
        let line = Bounds::new(point(line.left(), snap(line.top(), scale)), line.size);
        window.paint_quad(quad(
            line,
            px(1.),
            theme::accent(),
            px(0.),
            transparent_black(),
            BorderStyle::default(),
        ));
    }
    if let Some(handle) = state.image_handle {
        window.paint_quad(quad(
            handle,
            px(3.),
            theme::surface(),
            px(1.5),
            theme::accent(),
            BorderStyle::default(),
        ));
        if let (Some(label), Some((image, _))) = (&prepaint.resize_label, state.image_resize) {
            paint_resize_badge(label, image, handle, state.font_size, window, cx);
        }
    }
    if let Some((line, at)) = state.ghost
        && let Some(row) = layout.lines.get(line)
    {
        paint_ghost(row, at, layout.text_width, scale, window, cx);
    }
}

/// The live width of an image being resized, in a pill left of its resize
/// handle at the image's bottom-right (inside the image when it fits).
fn paint_resize_badge(
    label: &ShapedLine,
    image: Bounds<Pixels>,
    handle: Bounds<Pixels>,
    base: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let pad_x = layout::scaled(7., base);
    let height = layout::scaled(20., base);
    let width = label.width + pad_x * 2.;
    let right = handle.left() - layout::scaled(5., base);
    let pill = Bounds::new(
        point(
            (right - width).max(image.left() + layout::scaled(5., base)),
            handle.bottom() - height,
        ),
        size(width, height),
    );
    window.paint_quad(quad(
        Bounds::new(pill.origin + point(px(0.), px(1.)), pill.size),
        height / 2.,
        theme::popover_shadow(),
        px(0.),
        transparent_black(),
        BorderStyle::default(),
    ));
    window.paint_quad(quad(
        pill,
        height / 2.,
        theme::surface(),
        px(1.),
        theme::border(),
        BorderStyle::default(),
    ));
    label
        .paint(
            point(pill.left() + pad_x, pill.top()),
            height,
            TextAlign::Left,
            None,
            window,
            cx,
        )
        .ok();
}

fn paint_background_decoration(
    decoration: &Decoration,
    origin: Point<Pixels>,
    window: &mut Window,
) {
    match decoration {
        Decoration::InlineCode { bounds } => window.paint_quad(quad(
            offset(*bounds, origin),
            px(layout::INLINE_CODE_RADIUS),
            theme::inline_code_bg(),
            px(0.),
            transparent_black(),
            BorderStyle::default(),
        )),
        Decoration::QuoteBar { height } => window.paint_quad(quad(
            Bounds::new(
                point(origin.x - px(10.), origin.y + px(3.)),
                size(px(3.), *height - px(6.)),
            ),
            px(1.5),
            theme::marker(),
            px(0.),
            transparent_black(),
            BorderStyle::default(),
        )),
        Decoration::Rule { y, width } => window.paint_quad(fill(
            Bounds::new(point(origin.x, origin.y + *y), size(*width, px(1.))),
            theme::border(),
        )),
        Decoration::Checkbox { .. } | Decoration::Bullet { .. } | Decoration::Number { .. } => {}
    }
}

/// A continuous-corner box. Open: a muted accent stroke. Done: a filled
/// accent box with a dark check mark, like a native checkbox, dimmed with
/// the rest of the row (the text too, see `layout::line_runs`); nothing moves.
fn paint_checkbox(bounds: Bounds<Pixels>, checked: bool, scale: f32, window: &mut Window) {
    let bounds = Bounds::new(
        point(snap(bounds.left(), scale), snap(bounds.top(), scale)),
        bounds.size,
    );
    let zoom = f32::from(bounds.size.width) / theme::CHECKBOX_SIZE;
    let radius = px(theme::CHECKBOX_RADIUS * zoom);
    if !checked {
        squircle::paint(
            window,
            bounds,
            radius,
            None,
            Some((
                px(theme::CHECKBOX_STROKE * zoom),
                theme::checkbox_stroke().into(),
            )),
        );
        return;
    }
    let fill = Hsla::from(theme::checkbox()).opacity(theme::CHECKED_OPACITY);
    squircle::paint(window, bounds, radius, Some(fill.into()), None);
    let mut mark = PathBuilder::stroke(px(theme::CHECK_MARK_STROKE * zoom));
    for (ix, (x, y)) in theme::CHECK_MARK.into_iter().enumerate() {
        let at = bounds.origin + point(px(x * zoom), px(y * zoom));
        if ix == 0 {
            mark.move_to(at);
        } else {
            mark.line_to(at);
        }
    }
    if let Ok(path) = mark.build() {
        window.paint_path(path, theme::check_mark());
    }
}

/// The checkbox, dot or number drawn in a list line's marker column.
fn paint_markers(
    decorations: &[Decoration],
    origin: Point<Pixels>,
    row_height: Pixels,
    scale: f32,
    window: &mut Window,
    cx: &mut App,
) {
    for decoration in decorations {
        match decoration {
            Decoration::Checkbox { bounds, checked } => {
                paint_checkbox(offset(*bounds, origin), *checked, scale, window);
            }
            Decoration::Bullet { center, radius } => window.paint_quad(quad(
                Bounds::new(
                    point(origin.x + center.x - *radius, origin.y + center.y - *radius),
                    size(*radius * 2., *radius * 2.),
                ),
                *radius,
                theme::bullet(),
                px(0.),
                transparent_black(),
                BorderStyle::default(),
            )),
            Decoration::Number {
                origin: at,
                line: number,
            } => {
                number
                    .paint(origin + *at, row_height, TextAlign::Left, None, window, cx)
                    .ok();
            }
            _ => {}
        }
    }
}

/// A code block's language label in its top-right corner, and the copy
/// button beside it while the pointer is over the block.
fn paint_code_header(
    block: &super::CodeBlockLayout,
    scene: &Scene,
    window: &mut Window,
    cx: &mut App,
) {
    let state = &scene.state;
    let button = copy_button_bounds(
        block,
        state.origin,
        scene.layout.text_width,
        state.font_size,
    );
    let show_copy = state.hovered_code == Some(block.lines.start);
    let mut right = button.right();
    if show_copy {
        window.paint_quad(quad(
            button,
            px(6.),
            theme::hover(),
            px(0.),
            transparent_black(),
            BorderStyle::default(),
        ));
        let x = button.left() + (button.size.width - block.copy.width) / 2.;
        block
            .copy
            .paint(
                point(x, button.top()),
                button.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .ok();
        right = button.left() - layout::scaled(2., state.font_size);
    }
    if let Some(label) = &block.label {
        let x = right - label.width - layout::scaled(7., state.font_size);
        label
            .paint(
                point(x, button.top()),
                button.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .ok();
    }
}

/// The dragged list item's row, floating under the pointer at `at` (the
/// row's origin) on a raised card.
fn paint_ghost(
    row: &super::LineLayout,
    at: Point<Pixels>,
    text_width: Pixels,
    scale: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let shaped = &row.shaped;
    let first = shaped.row_range(0);
    let text_right = shaped.x_in_row(first.end, 0);
    let left = shaped.marker_x - px(8.);
    let card = Bounds::new(
        point(at.x + left, at.y - px(4.)),
        size(
            (text_right + px(12.) - left).min(text_width - left),
            row.row_height + px(8.),
        ),
    );
    window.paint_quad(quad(
        Bounds::new(card.origin + point(px(0.), px(2.)), card.size),
        px(8.),
        theme::popover_shadow(),
        px(0.),
        transparent_black(),
        BorderStyle::default(),
    ));
    window.paint_quad(quad(
        card,
        px(8.),
        theme::surface(),
        px(1.),
        theme::border(),
        BorderStyle::default(),
    ));
    window.with_content_mask(Some(ContentMask { bounds: card }), |window| {
        shaped
            .wrapped
            .paint(
                point(at.x + shaped.indent, at.y),
                row.row_height,
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .ok();
        paint_markers(&shaped.decorations, at, row.row_height, scale, window, cx);
    });
}

/// `bounds` shrunk and centered to the aspect ratio of a `width`×`height`
/// picture; unchanged when they already agree.
pub(crate) fn contain(bounds: Bounds<Pixels>, width: i32, height: i32) -> Bounds<Pixels> {
    if width <= 0 || height <= 0 || bounds.size.height <= px(0.) {
        return bounds;
    }
    let aspect = width as f32 / height as f32;
    let current = bounds.size.width / bounds.size.height;
    if (aspect - current).abs() <= current * 0.01 {
        return bounds;
    }
    let fitted: Size<Pixels> = if aspect > current {
        size(bounds.size.width, bounds.size.width / aspect)
    } else {
        size(bounds.size.height * aspect, bounds.size.height)
    };
    Bounds::new(
        point(
            bounds.left() + (bounds.size.width - fitted.width) / 2.,
            bounds.top() + (bounds.size.height - fitted.height) / 2.,
        ),
        fitted,
    )
}

/// The ⠿ drag handle (the shape of `Icon::Grip`): two columns of three
/// dots, centered in `bounds`, at `alpha` while it fades in.
fn paint_grip(bounds: Bounds<Pixels>, alpha: f32, window: &mut Window) {
    let unit = bounds.size.height / 14.;
    let radius = unit * 1.35;
    let center = bounds.center();
    let color = Hsla::from(theme::text_dim()).opacity(alpha);
    for column in [-1., 1.] {
        for row in [-1., 0., 1.] {
            let dot = point(center.x + unit * 2.6 * column, center.y + unit * 4.4 * row);
            window.paint_quad(quad(
                Bounds::new(dot - point(radius, radius), size(radius * 2., radius * 2.)),
                radius,
                color,
                px(0.),
                transparent_black(),
                BorderStyle::default(),
            ));
        }
    }
}

fn offset(bounds: Bounds<Pixels>, by: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(bounds.origin + by, bounds.size)
}
