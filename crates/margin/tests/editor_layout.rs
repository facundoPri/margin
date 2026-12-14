//! GPUI tests for the editor's geometry: task toggles that move nothing,
//! hanging indents, nesting, line pitch, hidden heading markers, inline
//! images, image paste/drop and the formatting commands. (The formatting
//! pill and its menus live in the workspace: `workspace_ui.rs`.)

use std::path::Path;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, ClipboardItem, Context, Entity, ExternalPaths,
    FileDropEvent, Focusable, Image, ImageFormat, InputEvent, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, Styled,
    TestAppContext, VisualTestContext, Window, WindowBounds, WindowOptions, div, point, px, size,
};
use margin::editor::{Editor, EditorEvent};
use margin_calc::{Calculator, Rates};
use margin_notes::NoteAssets;

const FIXTURE: &str = include_str!("fixtures/todo.md");

struct Host {
    editor: Entity<Editor>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.editor.clone())
    }
}

struct Fixture {
    window: AnyWindowHandle,
    editor: Entity<Editor>,
}

/// An editor in a Raycast-sized window (396 pt wide).
fn open(cx: &mut TestAppContext, text: &str) -> Fixture {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
    });
    let text = text.to_owned();
    let (window, editor) = cx.update(|cx| {
        let mut editor = None;
        let (window, _) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(396.), px(433.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| {
                let calc = Arc::new(Calculator::new(Rates {
                    base: "EUR".into(),
                    date: String::new(),
                    rates: Default::default(),
                }));
                let e = cx.new(|cx| Editor::new(&text, calc, window, cx));
                editor = Some(e.clone());
                cx.new(|_| Host { editor: e })
            },
        )
        .expect("open window");
        (window, editor.expect("editor built"))
    });
    let f = Fixture { window, editor };
    f.with(cx, |window, cx| {
        window.focus(&f.editor.focus_handle(cx), cx);
        window.render_frame(cx);
    });
    f
}

impl Fixture {
    fn with<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Window, &mut gpui_kit::App) -> R,
    ) -> R {
        cx.update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap()
    }

    fn frame(&self, cx: &mut TestAppContext) {
        self.with(cx, |window, cx| window.render_frame(cx));
    }

    fn text(&self, cx: &mut TestAppContext) -> String {
        self.editor
            .read_with(cx, |editor, _| editor.text().to_owned())
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        self.with(cx, |window, cx| window.press(key, cx));
    }

    fn set_caret(&self, cx: &mut TestAppContext, offset: usize) {
        self.editor
            .update(cx, |editor, cx| editor.set_selection(offset, offset, cx));
        self.frame(cx);
    }

    fn select(&self, cx: &mut TestAppContext, anchor: usize, head: usize) {
        self.editor
            .update(cx, |editor, cx| editor.set_selection(anchor, head, cx));
        self.frame(cx);
    }

    /// Window-space caret rect at a byte offset.
    fn at(&self, cx: &mut TestAppContext, offset: usize) -> Bounds<Pixels> {
        self.editor
            .read_with(cx, |editor, _| editor.offset_bounds(offset))
            .expect("laid out")
    }

    fn checkbox(&self, cx: &mut TestAppContext, line: usize) -> Bounds<Pixels> {
        self.editor
            .read_with(cx, |editor, _| editor.task_checkbox_bounds(line))
            .expect("task line has a checkbox")
    }

    /// Left edge of the text column (window space).
    fn column(&self, cx: &mut TestAppContext) -> Pixels {
        self.with(cx, |window, _| window.find("editor").bounds().origin.x) + px(24.)
    }

    fn assets(&self, cx: &mut TestAppContext, dir: &Path) {
        let assets = NoteAssets {
            notes_dir: dir.to_path_buf(),
            id: margin_notes::NoteId("n".into()),
        };
        self.editor
            .update(cx, |editor, cx| editor.set_assets(assets, cx));
        self.frame(cx);
    }
}

/// Byte offset of `needle` in `text`.
fn find(text: &str, needle: &str) -> usize {
    text.find(needle).expect("needle in text")
}

fn close(a: Pixels, b: Pixels) -> bool {
    (f32::from(a) - f32::from(b)).abs() < 0.01
}

// ---- tasks ------------------------------------------------------------------

#[gpui_kit::test]
fn toggling_a_task_moves_no_glyph_and_no_box(cx: &mut TestAppContext) {
    let f = open(cx, FIXTURE);
    // Keep the caret off the task lines (raw markers would show there).
    f.set_caret(cx, FIXTURE.len());
    let snapshot = |f: &Fixture, cx: &mut TestAppContext| {
        let offsets: Vec<Bounds<Pixels>> = (0..=FIXTURE.len())
            .filter(|&i| FIXTURE.is_char_boundary(i))
            .map(|i| f.at(cx, i))
            .collect();
        let boxes: Vec<Bounds<Pixels>> = [1, 2, 3, 4, 5, 6].map(|l| f.checkbox(cx, l)).to_vec();
        (offsets, boxes)
    };
    let before = snapshot(&f, cx);
    for line in [1, 3, 6] {
        let center = f.checkbox(cx, line).center();
        let origin = f.with(cx, |window, _| window.find("editor").bounds().origin);
        f.with(cx, |window, cx| {
            window.click_at("editor", center - origin, cx)
        });
        f.frame(cx);
    }
    let text = f.text(cx);
    assert!(text.contains("- [x] Finish") && text.contains("  - [ ] Think"));
    assert!(text.contains("- [ ] Renew"));
    // `[x]` and `[ ]` have different widths, but the marker is not laid out:
    // every caret position, row and box is exactly where it was.
    assert_eq!(snapshot(&f, cx), before);
}

#[gpui_kit::test]
fn checkbox_sits_in_the_marker_column_centered_on_the_first_row(cx: &mut TestAppContext) {
    let text = "- [ ] one\n  - [x] two\n- [ ] three";
    let f = open(cx, text);
    f.set_caret(cx, text.len());
    let column = f.column(cx);
    let top = f.checkbox(cx, 0);
    assert!(close(top.left(), column));
    assert_eq!(top.size, size(px(14.), px(14.)));
    // Text starts 8.5 pt after the box.
    assert!(close(f.at(cx, find(text, "one")).left(), column + px(22.5)));
    // Nested: +22 pt per level, box and text alike.
    let nested = f.checkbox(cx, 1);
    assert!(close(nested.left(), column + px(22.)));
    assert!(close(f.at(cx, find(text, "two")).left(), column + px(44.5)));
    // Every box sits at the same height relative to its first row.
    let offset = |f: &Fixture, cx: &mut TestAppContext, line: usize, needle: &str| {
        f.checkbox(cx, line).top() - f.at(cx, find(text, needle)).top()
    };
    assert_eq!(offset(&f, cx, 0, "one"), offset(&f, cx, 1, "two"));
    assert_eq!(offset(&f, cx, 0, "one"), offset(&f, cx, 2, "three"));
}

/// The test text system with CoreText's line metrics: a line without glyph
/// runs (empty text) has zero ascent and descent, and descent is positive.
struct CoreTextMetrics(gpui_kit::NoopTextSystem);

impl gpui_kit::PlatformTextSystem for CoreTextMetrics {
    fn add_fonts(&self, fonts: Vec<std::borrow::Cow<'static, [u8]>>) -> gpui_kit::Result<()> {
        self.0.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        self.0.all_font_names()
    }
    fn font_id(&self, descriptor: &gpui_kit::Font) -> gpui_kit::Result<gpui_kit::FontId> {
        self.0.font_id(descriptor)
    }
    fn font_metrics(&self, font_id: gpui_kit::FontId) -> gpui_kit::FontMetrics {
        self.0.font_metrics(font_id)
    }
    fn typographic_bounds(
        &self,
        font_id: gpui_kit::FontId,
        glyph_id: gpui_kit::GlyphId,
    ) -> gpui_kit::Result<Bounds<f32>> {
        self.0.typographic_bounds(font_id, glyph_id)
    }
    fn advance(
        &self,
        font_id: gpui_kit::FontId,
        glyph_id: gpui_kit::GlyphId,
    ) -> gpui_kit::Result<gpui_kit::Size<f32>> {
        self.0.advance(font_id, glyph_id)
    }
    fn glyph_for_char(&self, font_id: gpui_kit::FontId, ch: char) -> Option<gpui_kit::GlyphId> {
        self.0.glyph_for_char(font_id, ch)
    }
    fn glyph_raster_bounds(
        &self,
        params: &gpui_kit::RenderGlyphParams,
    ) -> gpui_kit::Result<Bounds<gpui_kit::DevicePixels>> {
        self.0.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &gpui_kit::RenderGlyphParams,
        raster_bounds: Bounds<gpui_kit::DevicePixels>,
    ) -> gpui_kit::Result<(gpui_kit::Size<gpui_kit::DevicePixels>, Vec<u8>)> {
        self.0.rasterize_glyph(params, raster_bounds)
    }
    fn layout_line(
        &self,
        text: &str,
        font_size: Pixels,
        runs: &[gpui_kit::FontRun],
    ) -> gpui_kit::LineLayout {
        let mut layout = self.0.layout_line(text, font_size, runs);
        if layout.runs.is_empty() {
            layout.ascent = px(0.);
            layout.descent = px(0.);
        } else {
            layout.descent = -layout.descent;
        }
        layout
    }
    fn recommended_rendering_mode(
        &self,
        font_id: gpui_kit::FontId,
        font_size: Pixels,
    ) -> gpui_kit::TextRenderingMode {
        self.0.recommended_rendering_mode(font_id, font_size)
    }
}

#[test]
fn an_empty_task_draws_its_box_where_a_filled_one_does() {
    let cx = &mut TestAppContext::build_with_text_system(
        gpui_kit::TestDispatcher::new(0),
        None,
        Arc::new(CoreTextMetrics(gpui_kit::NoopTextSystem::new())),
    );
    let text = "- [ ] \n- [ ] x\nend";
    let f = open(cx, text);
    f.set_caret(cx, text.len());
    let offset = |f: &Fixture, cx: &mut TestAppContext, line: usize, start: usize| {
        f.checkbox(cx, line).top() - f.at(cx, start).top()
    };
    assert_eq!(
        offset(&f, cx, 0, 0),
        offset(&f, cx, 1, find(text, "- [ ] x")),
        "typing the first character moves no box"
    );
}

#[gpui_kit::test]
fn wrapped_items_hang_under_their_text(cx: &mut TestAppContext) {
    let long = "words that keep going ".repeat(6);
    let text = format!("- [ ] {long}\n  - {long}\n1. {long}");
    let f = open(cx, &text);
    f.set_caret(cx, text.len());
    let column = f.column(cx);
    assert!(close(f.at(cx, 6).left(), column + px(22.5)));
    assert!(close(
        f.at(cx, find(&text, "\n  - ") + 5).left(),
        column + px(44.5)
    ));
    for (line_start, content) in [
        (0, 6),
        (find(&text, "\n  - ") + 1, 4),
        (find(&text, "\n1. ") + 1, 3),
    ] {
        let text_x = f.at(cx, line_start + content).left();
        let line_end = line_start
            + text[line_start..]
                .find('\n')
                .unwrap_or(text.len() - line_start);
        let first = f.at(cx, line_start).top();
        let wrapped: Vec<_> = (line_start..line_end)
            .map(|i| f.at(cx, i))
            .filter(|rect| rect.top() > first)
            .collect();
        assert!(!wrapped.is_empty(), "the item wraps");
        // The first glyph of every continuation row lines up with the text.
        let mut rows: Vec<Pixels> = wrapped.iter().map(|r| r.top()).collect();
        rows.dedup();
        for row in rows {
            let x = wrapped
                .iter()
                .filter(|r| r.top() == row)
                .map(|r| r.left())
                .fold(px(f32::MAX), |a, b| if b < a { b } else { a });
            assert!(
                close(x, text_x),
                "row at {row:?} starts at {x:?}, want {text_x:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn prose_and_list_pitch_match_raycast(cx: &mut TestAppContext) {
    let text = "rent = 1200\nfood = 450\n- [ ] a\n- [ ] b\n- c\nafter";
    let f = open(cx, text);
    f.set_caret(cx, text.len());
    let top =
        |f: &Fixture, cx: &mut TestAppContext, needle: &str| f.at(cx, find(text, needle)).top();
    assert!(close(top(&f, cx, "food") - top(&f, cx, "rent"), px(20.25)));
    // A paragraph has no space below; an item has 4 pt above and below.
    assert!(close(top(&f, cx, "a\n") - top(&f, cx, "food"), px(24.25)));
    assert!(close(top(&f, cx, "b\n") - top(&f, cx, "a\n"), px(28.25)));
    assert!(close(top(&f, cx, "c\n") - top(&f, cx, "b\n"), px(28.25)));
    assert!(close(top(&f, cx, "after") - top(&f, cx, "c\n"), px(24.25)));
}

// ---- headings ---------------------------------------------------------------

#[gpui_kit::test]
fn heading_markers_hide_off_the_caret_line(cx: &mut TestAppContext) {
    let text = "## Title\nbody";
    let f = open(cx, text);
    let column = f.column(cx);
    f.set_caret(cx, text.len());
    assert!(close(f.at(cx, 3).left(), column), "`## ` takes no room");
    f.set_caret(cx, 5);
    assert!(
        f.at(cx, 3).left() > column + px(10.),
        "shown on the caret line"
    );
    // The body line does not move either way.
    let body = f.at(cx, find(text, "body"));
    f.set_caret(cx, text.len());
    assert_eq!(f.at(cx, find(text, "body")), body);
}

// ---- images -----------------------------------------------------------------

/// A valid `width`×`height` RGBA PNG (stored, uncompressed).
fn png(width: u32, height: u32) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    // Each scanline: filter byte 0, then coral RGBA pixels.
    let row: Vec<u8> = std::iter::once(0)
        .chain([255, 99, 99, 255].repeat(width as usize))
        .collect();
    let raw = row.repeat(height as usize);
    let mut zlib = vec![0x78, 0x01];
    for (i, block) in raw.chunks(65535).enumerate() {
        let last = (i + 1) * 65535 >= raw.len();
        zlib.push(last as u8);
        zlib.extend((block.len() as u16).to_le_bytes());
        zlib.extend((!(block.len() as u16)).to_le_bytes());
        zlib.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[gpui_kit::test]
fn image_lines_reserve_their_height_before_the_image_loads(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("n.assets")).unwrap();
    std::fs::write(dir.path().join("n.assets/wide.png"), png(1392, 696)).unwrap();
    let text = "above\n![](n.assets/wide.png)\nbelow";
    let f = open(cx, text);
    f.assets(cx, dir.path());
    f.set_caret(cx, 0);
    let image = f
        .editor
        .read_with(cx, |editor, _| editor.image_bounds(1))
        .expect("the image line shows an image");
    // Scaled to the 348 pt text column, aspect kept.
    assert!(close(image.size.width, px(348.)) && close(image.size.height, px(174.)));
    assert!(close(image.left(), f.column(cx)));
    let below = f.at(cx, find(text, "below"));
    assert!(below.top() >= image.bottom());
    cx.run_until_parked();
    f.frame(cx);
    assert_eq!(
        f.at(cx, find(text, "below")),
        below,
        "nothing moves when it loads"
    );
}

#[gpui_kit::test]
fn a_stored_width_keeps_the_aspect_and_the_corner_resizes_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("n.assets")).unwrap();
    std::fs::write(dir.path().join("n.assets/wide.png"), png(400, 100)).unwrap();
    let text = "above\n![](n.assets/wide.png){width=200}\nbelow";
    let f = open(cx, text);
    f.assets(cx, dir.path());
    f.set_caret(cx, 0);
    let image = |f: &Fixture, cx: &mut TestAppContext| {
        f.editor
            .read_with(cx, |editor, _| editor.image_bounds(1))
            .expect("the image line shows an image")
    };
    let shown = image(&f, cx);
    assert!(close(shown.size.width, px(200.)) && close(shown.size.height, px(50.)));
    // The raw reference stays hidden while the caret is elsewhere.
    assert!(f.at(cx, find(text, "below")).top() - shown.bottom() < px(10.));

    // Hovering shows the corner handle; dragging it scales, ratio locked.
    let handle = f
        .editor
        .read_with(cx, |editor, _| editor.image_handle_bounds(1))
        .expect("image lines have a handle");
    assert!(shown.contains(&handle.center()));
    let to = point(shown.left() + px(300.), handle.center().y + px(80.));
    f.with(cx, |window, cx| window.drag(handle.center(), to, cx));
    f.frame(cx);
    let text = f.text(cx);
    let width: u32 = margin_markdown::image_width(text.lines().nth(1).unwrap()).expect("stored");
    assert!((295..=305).contains(&width), "width {width}");
    let resized = image(&f, cx);
    let aspect = resized.size.width / resized.size.height;
    assert!((aspect - 4.).abs() < 0.01, "aspect {aspect}");
    // Never wider than the text column (here: dragged to the window edge).
    let to = point(shown.left() + px(370.), handle.center().y);
    let handle = f
        .editor
        .read_with(cx, |editor, _| editor.image_handle_bounds(1))
        .unwrap();
    f.with(cx, |window, cx| window.drag(handle.center(), to, cx));
    f.frame(cx);
    assert!(close(image(&f, cx).size.width, px(348.)));
    f.press(cx, "cmd-z");
    f.frame(cx);
    assert!(
        f.text(cx).contains(&format!("{{width={width}}}")),
        "one undo step"
    );
}

#[gpui_kit::test]
fn clicking_the_resize_handle_without_dragging_leaves_the_note_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("n.assets")).unwrap();
    std::fs::write(dir.path().join("n.assets/wide.png"), png(400, 100)).unwrap();
    let text = "above\n![](n.assets/wide.png)\nbelow";
    let f = open(cx, text);
    f.assets(cx, dir.path());
    f.set_caret(cx, 0);
    let handle = f
        .editor
        .read_with(cx, |editor, _| editor.image_handle_bounds(1))
        .expect("image lines have a handle");
    let origin = f.with(cx, |window, _| window.find("editor").bounds().origin);
    f.with(cx, |window, cx| {
        window.click_at("editor", handle.center() - origin, cx);
        window.render_frame(cx);
    });
    assert_eq!(f.text(cx), text, "no {{width=}} written");
}

#[gpui_kit::test]
fn content_height_ignores_what_the_caret_reveals(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("n.assets")).unwrap();
    std::fs::write(dir.path().join("n.assets/wide.png"), png(400, 100)).unwrap();
    let text = "intro\n```\nlet x = 1;\n```\n![](n.assets/wide.png)\nafter";
    let f = open(cx, text);
    f.assets(cx, dir.path());
    f.set_caret(cx, 0);
    let height = |f: &Fixture, cx: &mut TestAppContext| {
        f.editor.read_with(cx, |editor, _| editor.content_height())
    };
    let resting = height(&f, cx);
    let after = f.at(cx, find(text, "after"));

    // In the code block the fences show; an image line never shows its
    // source, so nothing moves with the caret on it.
    f.set_caret(cx, find(text, "let x"));
    assert!(f.at(cx, find(text, "after")).top() > after.top());
    assert_eq!(height(&f, cx), resting, "fences revealed");
    for at in [find(text, "![]"), find(text, "\nafter")] {
        f.set_caret(cx, at);
        assert_eq!(f.at(cx, find(text, "after")), after, "image line");
        assert_eq!(height(&f, cx), resting, "image line");
    }

    f.set_caret(cx, find(text, "let x"));
    f.with(cx, |window, cx| {
        window.blur(cx);
        window.render_frame(cx);
    });
    assert_eq!(height(&f, cx), resting, "focus left");
}

#[gpui_kit::test]
fn the_caret_sits_beside_an_image_and_steps_over_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("n.assets")).unwrap();
    std::fs::write(dir.path().join("n.assets/wide.png"), png(400, 100)).unwrap();
    let text = "above\n![](n.assets/wide.png){width=200}\nbelow";
    let f = open(cx, text);
    f.assets(cx, dir.path());
    f.set_caret(cx, 0);
    let image = f.editor.read_with(cx, |e, _| e.image_bounds(1)).unwrap();
    let below = f.at(cx, find(text, "below"));
    let line = find(text, "![]")..find(text, "\nbelow");
    let caret = |f: &Fixture, cx: &mut TestAppContext| {
        f.editor
            .read_with(cx, |e, _| (e.selection(), e.caret_bounds().unwrap()))
    };
    let origin = f.with(cx, |window, _| window.find("editor").bounds().origin);

    // A click on the picture's left part: the caret left of it, as tall as
    // it; the right part: right of it. Nothing moves either way.
    for (x, offset) in [
        (image.left() + px(20.), line.start),
        (image.right() - px(20.), line.end),
    ] {
        f.with(cx, |window, cx| {
            window.click_at("editor", point(x, image.center().y) - origin, cx);
            window.render_frame(cx);
        });
        let ((anchor, head), bounds) = caret(&f, cx);
        assert_eq!((anchor, head), (offset, offset));
        assert!(close(bounds.size.height, image.size.height));
        assert!(close(bounds.top(), image.top()));
        if offset == line.start {
            assert!(bounds.right() < image.left());
        } else {
            assert!(bounds.left() > image.right());
        }
        assert_eq!(
            f.editor.read_with(cx, |e, _| e.image_bounds(1)),
            Some(image)
        );
        assert_eq!(f.at(cx, find(text, "below")), below, "source never shows");
    }

    // Arrows move over the picture as one unit, up and down too.
    f.press(cx, "right");
    assert_eq!(caret(&f, cx).0.1, find(text, "below"));
    f.press(cx, "left");
    assert_eq!(caret(&f, cx).0.1, line.end);
    f.press(cx, "left");
    assert_eq!(caret(&f, cx).0.1, line.start);
    f.press(cx, "up");
    assert_eq!(caret(&f, cx).0.1, 0);
    f.press(cx, "down");
    assert_eq!(caret(&f, cx).0.1, line.start);

    // Typing beside it opens a new line; ⌫ from its edge deletes it whole.
    f.set_caret(cx, line.end);
    f.with(cx, |window, cx| window.input("x", cx));
    assert_eq!(
        f.text(cx),
        "above\n![](n.assets/wide.png){width=200}\nx\nbelow"
    );
    f.press(cx, "cmd-z");
    f.set_caret(cx, line.end);
    f.press(cx, "backspace");
    assert_eq!(f.text(cx), "above\nbelow");
}

#[gpui_kit::test]
fn resizing_an_image_tracks_the_pointer_before_the_release(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("n.assets")).unwrap();
    std::fs::write(dir.path().join("n.assets/wide.png"), png(400, 100)).unwrap();
    let text = "above\n![](n.assets/wide.png){width=200}\nbelow";
    let f = open(cx, text);
    f.assets(cx, dir.path());
    f.set_caret(cx, 0);
    let image = f.editor.read_with(cx, |e, _| e.image_bounds(1)).unwrap();
    let handle = f
        .editor
        .read_with(cx, |e, _| e.image_handle_bounds(1))
        .unwrap();
    let to = point(image.left() + px(260.), handle.center().y);
    f.with(cx, |window, cx| {
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: handle.center(),
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    let live = f.editor.read_with(cx, |e, _| e.image_bounds(1)).unwrap();
    assert!(close(live.size.width, px(260.)), "{:?}", live.size);
    assert_eq!(f.text(cx), text, "written only on release");
    f.with(cx, |window, cx| {
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: to,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
    });
    assert!(f.text(cx).contains("{width=260}"), "{}", f.text(cx));
}

#[gpui_kit::test]
fn no_caret_while_another_app_is_active(cx: &mut TestAppContext) {
    let f = open(cx, "text");
    let shown = |f: &Fixture, cx: &mut TestAppContext| {
        f.with(cx, |window, cx| f.editor.read(cx).caret_shown(window))
    };
    f.with(cx, |window, _| window.activate_window());
    cx.run_until_parked();
    assert!(shown(&f, cx));
    VisualTestContext::from_window(f.window, cx).deactivate_window();
    f.frame(cx);
    assert!(!shown(&f, cx));
    f.with(cx, |window, _| window.activate_window());
    cx.run_until_parked();
    assert!(shown(&f, cx));
}

#[gpui_kit::test]
fn missing_images_show_their_markdown(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let text = "![](n.assets/gone.png)\nnext";
    let f = open(cx, text);
    f.assets(cx, dir.path());
    f.set_caret(cx, text.len());
    assert!(f.editor.read_with(cx, |e, _| e.image_bounds(0)).is_none());
    // A plain text row: the next line is one row below.
    let first = f.at(cx, 0);
    assert!(close(first.left(), f.column(cx)));
    assert!(close(
        f.at(cx, find(text, "next")).top() - first.top(),
        px(20.25)
    ));
    // Not a picture, so its path edits as text (a typo can be fixed).
    f.set_caret(cx, 5);
    f.with(cx, |window, cx| window.input("x", cx));
    f.press(cx, "backspace");
    f.press(cx, "backspace");
    assert_eq!(f.text(cx), "![](.assets/gone.png)\nnext");
}

#[gpui_kit::test]
fn an_image_that_appears_later_shows_on_the_next_layout(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let text = "![](n.assets/late.png)\nnext";
    let f = open(cx, text);
    f.assets(cx, dir.path());
    f.set_caret(cx, text.len());
    assert!(f.editor.read_with(cx, |e, _| e.image_bounds(0)).is_none());
    std::fs::create_dir_all(dir.path().join("n.assets")).unwrap();
    std::fs::write(dir.path().join("n.assets/late.png"), png(4, 2)).unwrap();
    f.with(cx, |window, cx| window.input("!", cx));
    f.frame(cx);
    assert!(
        f.editor.read_with(cx, |e, _| e.image_bounds(0)).is_some(),
        "the missing file is not remembered as missing"
    );
}

#[gpui_kit::test]
fn pasting_image_data_saves_it_beside_the_note(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let f = open(cx, "shot:");
    f.assets(cx, dir.path());
    f.set_caret(cx, 5);
    let bytes = png(4, 2);
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
        ImageFormat::Png,
        bytes.clone(),
    )));
    f.press(cx, "cmd-v");
    let text = f.text(cx);
    let line = text.lines().nth(1).expect("image on its own line");
    let path = line
        .strip_prefix("![](")
        .and_then(|l| l.strip_suffix(')'))
        .expect("an image reference");
    assert!(
        path.starts_with("n.assets/image-") && path.ends_with(".png"),
        "{path}"
    );
    assert_eq!(std::fs::read(dir.path().join(path)).unwrap(), bytes);
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), "shot:", "one undo step");
}

#[gpui_kit::test]
fn picking_or_dropping_an_image_file_imports_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Holiday.PNG");
    std::fs::write(&source, png(2, 2)).unwrap();
    let notes = dir.path().join("notes");
    let f = open(cx, "");
    f.assets(cx, &notes);
    let picks = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = picks.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&f.editor, move |_, event: &EditorEvent, _| {
            if let EditorEvent::PickImage = event {
                seen.set(seen.get() + 1);
            }
        })
    });
    f.press(cx, "cmd-shift-i");
    assert_eq!(picks.get(), 1, "the owner shows the picker");
    f.editor
        .update(cx, |editor, cx| editor.insert_image_file(&source, cx));
    let text = f.text(cx);
    assert!(
        text.starts_with("![](n.assets/image-") && !text.contains("Holiday"),
        "{text}"
    );

    // Dropping files: images are imported, other files ignored.
    let other = dir.path().join("notes.txt");
    std::fs::write(&other, "x").unwrap();
    let position = f.with(cx, |window, _| window.find("editor").bounds().center());
    f.with(cx, |window, cx| {
        let paths = ExternalPaths(vec![source.clone(), other.clone()].into());
        // The pointer arrives (the last input was the ⇧⌘I keystroke).
        window.dispatch_event(
            MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            FileDropEvent::Entered { position, paths }.to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(FileDropEvent::Pending { position }.to_platform_input(), cx);
        window.render_frame(cx);
        window.dispatch_event(FileDropEvent::Submit { position }.to_platform_input(), cx);
    });
    let text = f.text(cx);
    assert_eq!(text.matches("![](n.assets/image-").count(), 2, "{text}");
}

// ---- formatting commands ------------------------------------------------------

#[gpui_kit::test]
fn formatting_shortcuts(cx: &mut TestAppContext) {
    let f = open(cx, "see docs");
    f.select(cx, 4, 8);
    f.press(cx, "cmd-l");
    assert_eq!(f.text(cx), "see [docs]()");
    assert_eq!(f.editor.read_with(cx, |e, _| e.selection()), (11, 11));

    let f = open(cx, "a\nb");
    f.select(cx, 0, 3);
    f.press(cx, "cmd-alt-c");
    assert_eq!(f.text(cx), "```\na\nb\n```");

    let f = open(cx, "line");
    f.press(cx, "cmd->");
    assert_eq!(f.text(cx), "> line");

    let f = open(cx, "## Title");
    f.press(cx, "cmd-alt-0");
    assert_eq!(f.text(cx), "Title");
}

#[gpui_kit::test]
fn empty_notes_show_a_plain_placeholder(cx: &mut TestAppContext) {
    let f = open(cx, "");
    assert_eq!(
        f.editor.read_with(cx, |e, _| e.placeholder()),
        Some("Start writing…")
    );
    f.with(cx, |window, cx| window.input("x", cx));
    assert_eq!(f.editor.read_with(cx, |e, _| e.placeholder()), None);
}

#[gpui_kit::test]
fn checkbox_click_target_is_generous(cx: &mut TestAppContext) {
    let f = open(cx, "- [ ] task");
    f.set_caret(cx, 10);
    let checkbox = f.checkbox(cx, 0);
    let origin = f.with(cx, |window, _| window.find("editor").bounds().origin);
    // Just outside the drawn box still toggles.
    let near = point(checkbox.left() - px(3.), checkbox.top() - px(3.));
    f.with(cx, |window, cx| {
        window.click_at("editor", near - origin, cx)
    });
    assert_eq!(f.text(cx), "- [x] task");
}

// ---- drag to reorder ----------------------------------------------------------

#[gpui_kit::test]
fn dropping_on_the_middle_of_a_task_nests_it(cx: &mut TestAppContext) {
    let text = "- [ ] a\n- [ ] b\n- [ ] c\nend";
    let f = open(cx, text);
    f.set_caret(cx, text.len());
    let grip = f
        .editor
        .read_with(cx, |e, _| e.grip_bounds(2))
        .expect("list items have a handle");
    let a = f.at(cx, 0);
    let to = point(a.left() - px(30.), a.center().y);
    f.with(cx, |window, cx| window.drag(grip.center(), to, cx));
    assert_eq!(f.text(cx), "- [ ] a\n  - [ ] c\n- [ ] b\nend");
    // Right of the text start, the lower part of a row nests too: `b`
    // becomes `a`'s first child, above `c`.
    let grip = f.editor.read_with(cx, |e, _| e.grip_bounds(2)).unwrap();
    let a = f.at(cx, 0);
    let to = point(a.left() + px(40.), a.bottom() - px(2.));
    f.with(cx, |window, cx| window.drag(grip.center(), to, cx));
    assert_eq!(f.text(cx), "- [ ] a\n  - [ ] b\n  - [ ] c\nend");
}

// ---- code -----------------------------------------------------------------------

#[gpui_kit::test]
fn a_code_block_hides_its_fences_until_the_caret_enters(cx: &mut TestAppContext) {
    let text = "intro\n```rust\nlet x = 1;\nlet y = 2;\n```\nafter";
    let f = open(cx, text);
    f.set_caret(cx, 0);
    let first = f.at(cx, find(text, "let x"));
    let second = f.at(cx, find(text, "let y"));
    // Monospace at 13.5 pt on a 1.5 pitch, inset into the block.
    assert!(close(second.top() - first.top(), px(13.5 * 1.5)));
    assert!(close(first.left(), f.column(cx) + px(12.)));
    let intro = f.at(cx, 0);
    let after = f.at(cx, find(text, "after"));
    // Collapsed fences: just the block's padding and margins around the code.
    assert!(close(first.top() - intro.bottom(), px(4. + 10.)));
    assert!(close(after.top() - second.bottom(), px(10. + 4.)));

    f.set_caret(cx, find(text, "let y"));
    let open = f.at(cx, find(text, "let x"));
    assert!(
        close(open.top() - first.top(), px(13.5 * 1.5)),
        "the fence shows"
    );

    // The copy button copies the body, without fences.
    f.set_caret(cx, 0);
    let pointer = point(f.column(cx) + px(100.), first.center().y);
    f.with(cx, |window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position: pointer,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    let button = f
        .editor
        .read_with(cx, |e, _| e.code_copy_bounds(1))
        .expect("the block has a copy button");
    let origin = f.with(cx, |window, _| window.find("editor").bounds().origin);
    f.with(cx, |window, cx| {
        window.click_at("editor", button.center() - origin, cx)
    });
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("let x = 1;\nlet y = 2;"));
    assert_eq!(f.text(cx), text);
}

#[gpui_kit::test]
fn dragging_the_handle_moves_an_item_with_its_children(cx: &mut TestAppContext) {
    let text = "- [ ] a\n  - [ ] a1\n- [ ] b\n- [ ] c\nend";
    let f = open(cx, text);
    f.set_caret(cx, text.len());
    let grip = f
        .editor
        .read_with(cx, |e, _| e.grip_bounds(0))
        .expect("list items have a handle");
    assert!(grip.right() < f.checkbox(cx, 0).left(), "left of the box");
    assert!(f.editor.read_with(cx, |e, _| e.grip_bounds(4)).is_none());
    // Drop below `c`: between `c` and `end`.
    let c = f.at(cx, find(text, "c\n"));
    let to = point(c.left(), c.bottom() + px(6.));
    f.with(cx, |window, cx| window.drag(grip.center(), to, cx));
    assert_eq!(f.text(cx), "- [ ] b\n- [ ] c\n- [ ] a\n  - [ ] a1\nend");
    f.press(cx, "cmd-z");
    assert_eq!(f.text(cx), text, "one undo step");
}

/// Moves the pointer to `to` (window space) and draws the frame.
fn move_pointer(f: &Fixture, cx: &mut TestAppContext, to: Point<Pixels>) {
    f.with(cx, |window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position: to,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn hovering_a_row_shows_its_handle_and_only_the_handle_gets_a_wash(cx: &mut TestAppContext) {
    let text = "- [ ] a\n- [ ] b\nend";
    let f = open(cx, text);
    f.set_caret(cx, text.len());
    let hover = |cx: &mut TestAppContext| f.editor.read_with(cx, |e, _| e.hover_paint());
    let grip = f.editor.read_with(cx, |e, _| e.grip_bounds(1)).unwrap();
    assert_eq!(hover(cx), Default::default());

    // Over the row's text: the handle shows, nothing is washed.
    let b = f.at(cx, find(text, "b\n"));
    move_pointer(&f, cx, b.center());
    assert_eq!(hover(cx).grip, Some(grip));
    assert_eq!(hover(cx).grip_wash, None, "no row highlight");

    // On the handle: a small wash behind it alone.
    move_pointer(&f, cx, grip.center());
    let wash = hover(cx).grip_wash.expect("the handle is washed");
    assert!(wash.contains(&grip.origin) && wash.contains(&grip.bottom_right()));
    assert!(
        wash.size.width < grip.size.width + px(8.),
        "the handle's area, not the row"
    );

    // Off the list: nothing.
    let end = f.at(cx, find(text, "end"));
    move_pointer(&f, cx, end.center());
    assert_eq!(hover(cx), Default::default());
}

#[gpui_kit::test]
fn scrolling_drops_the_row_hover(cx: &mut TestAppContext) {
    let text: String = (0..60).map(|i| format!("- item {i}\n")).collect();
    let f = open(cx, &text);
    f.set_caret(cx, 0);
    let row = f.at(cx, find(&text, "item 3\n"));
    move_pointer(&f, cx, row.center());
    assert!(
        f.editor
            .read_with(cx, |e, _| e.hover_paint().grip.is_some())
    );
    f.with(cx, |window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollWheelEvent {
                position: row.center(),
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-120.))),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    assert!(f.editor.read_with(cx, |e, _| e.scroll_offset() > px(0.)));
    assert_eq!(
        f.editor.read_with(cx, |e, _| e.hover_paint()),
        Default::default(),
        "the rows moved under the pointer"
    );
}

#[gpui_kit::test]
fn dragging_an_item_below_the_last_line_keeps_one_trailing_newline(cx: &mut TestAppContext) {
    let text = "- [ ] a\n- [ ] b\n";
    let f = open(cx, text);
    f.set_caret(cx, text.len());
    let grip = f
        .editor
        .read_with(cx, |e, _| e.grip_bounds(0))
        .expect("list items have a handle");
    let last = f.at(cx, text.len());
    let to = point(last.left(), last.bottom() + px(40.));
    f.with(cx, |window, cx| window.drag(grip.center(), to, cx));
    assert_eq!(f.text(cx), "- [ ] b\n- [ ] a\n");
}

#[gpui_kit::test]
fn dropping_above_a_child_makes_a_sibling_of_it(cx: &mut TestAppContext) {
    let text = "- [ ] a\n  - [ ] a1\n- [ ] b\n- [ ] c\nend";
    let f = open(cx, text);
    f.set_caret(cx, text.len());
    let grip = f
        .editor
        .read_with(cx, |e, _| e.grip_bounds(3))
        .expect("list items have a handle");
    // In the gap between `a` and `a1`: `c` joins `a1` as `a`'s first child.
    let a = f.at(cx, find(text, "a\n"));
    let to = point(a.left(), a.bottom() + px(2.));
    f.with(cx, |window, cx| window.drag(grip.center(), to, cx));
    assert_eq!(f.text(cx), "- [ ] a\n  - [ ] c\n  - [ ] a1\n- [ ] b\nend");
}

#[gpui_kit::test]
fn the_caret_stays_inside_a_short_blank_row(cx: &mut TestAppContext) {
    let text = "above\n\nbelow";
    let f = open(cx, text);
    f.set_caret(cx, 6);
    let row = f.at(cx, 6);
    let caret = f
        .editor
        .read_with(cx, |e, _| e.caret_bounds())
        .expect("laid out");
    assert!(
        caret.top() >= row.top() && caret.bottom() <= row.bottom(),
        "caret {caret:?} spills out of row {row:?}"
    );
}
