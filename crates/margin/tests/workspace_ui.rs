//! Workspace GPUI tests against a temp-dir notes store.
//!
//! They need the real `margin_notes::Store`/`search` and the real editor, so
//! they are ignored until those slices land.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, Focusable, ScrollDelta, ScrollWheelEvent,
    TestAppContext, TouchPhase, VisualTestContext, Window, point, px,
};
use margin::actions::{Command, Level};
use margin::format_bar::Menu;
use margin::settings::{self, Settings};
use margin::workspace::{Workspace, WorkspaceEvent, WorkspaceOptions};
use margin_calc::{Calculator, Rates};
use margin_notes::{NoteId, Store};
use tempfile::TempDir;

fn calc() -> Arc<Calculator> {
    Arc::new(Calculator::new(Rates {
        base: "EUR".into(),
        date: String::new(),
        rates: Default::default(),
    }))
}

/// A store with `texts` as notes (in order) and the workspace on note 0.
fn setup<'a>(
    cx: &'a mut TestAppContext,
    texts: &[&str],
) -> (
    TempDir,
    Vec<NoteId>,
    Entity<Workspace>,
    &'a mut VisualTestContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        margin::workspace::init(cx);
    });
    let dir = TempDir::new().unwrap();
    let mut store = Store::open(dir.path().join("notes")).unwrap();
    let mut ids: Vec<NoteId> = Vec::new();
    for text in texts {
        ids.push(store.create(ids.last(), text).unwrap());
    }
    let (ws, vcx) = cx.add_window_view(|window, cx| {
        Workspace::with_store(store, calc(), WorkspaceOptions::ephemeral(), window, cx)
    });
    (dir, ids, ws, vcx)
}

fn current(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> NoteId {
    ws.read_with(cx, |ws, _| ws.current_note().clone())
}

#[gpui_kit::test]
fn cmd_n_creates_and_focuses_a_new_note(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# One", "# Two"]);
    assert_eq!(current(&ws, cx), ids[0]);

    cx.simulate_keystrokes("cmd-n");

    let (count, new_id, focused) = ws.update_in(cx, |ws, window, cx| {
        let editor = ws.current_editor();
        let focused = editor.read(cx).focus_handle(cx).is_focused(window);
        (ws.notes().len(), ws.current_note().clone(), focused)
    });
    assert_eq!(count, 3);
    assert!(!ids.contains(&new_id));
    assert!(focused, "the new note's editor has focus");
    // Placed right after the note it was created from.
    let order: Vec<NoteId> = ws.read_with(cx, |ws, _| {
        ws.notes().iter().map(|meta| meta.id.clone()).collect()
    });
    assert_eq!(order, vec![ids[0].clone(), new_id, ids[1].clone()]);
}

#[gpui_kit::test]
fn brackets_switch_notes_without_wrapping(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# A", "# B", "# C"]);
    cx.simulate_keystrokes("cmd-]");
    assert_eq!(current(&ws, cx), ids[1]);
    cx.simulate_keystrokes("cmd-] cmd-]");
    assert_eq!(current(&ws, cx), ids[2], "no wrap past the last note");
    cx.simulate_keystrokes("cmd-[");
    assert_eq!(current(&ws, cx), ids[1]);
    cx.simulate_keystrokes("cmd-[ cmd-[");
    assert_eq!(current(&ws, cx), ids[0], "no wrap before the first note");
}

#[gpui_kit::test]
fn typing_autosaves_after_the_debounce(cx: &mut TestAppContext) {
    let (dir, ids, ws, cx) = setup(cx, &["# Draft"]);
    let path = dir.path().join("notes").join(format!("{}.md", ids[0].0));
    cx.simulate_input(" plus");
    let typed = ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).text().to_owned());
    assert_ne!(typed, "# Draft");

    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "# Draft",
        "still debouncing"
    );

    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), typed);
}

#[gpui_kit::test]
fn switcher_filters_and_enter_opens_the_hit(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# Groceries", "# Taxes 2026", "# Trip"]);
    cx.simulate_keystrokes("cmd-p");
    let switcher = ws
        .read_with(cx, |ws, _| ws.notes_browser().cloned())
        .expect("switcher open");
    assert_eq!(switcher.read_with(cx, |s, _| s.delegate.matches().len()), 3);

    popup_input(&ws, cx, "taxes");
    let matches = switcher.read_with(cx, |s, _| s.delegate.matches());
    assert_eq!(switcher.read_with(cx, |s, _| s.query().to_owned()), "taxes");
    assert_eq!(matches.first(), Some(&ids[1]));
    assert!(!matches.contains(&ids[0]));

    popup_keys(&ws, cx, "enter");
    assert_eq!(current(&ws, cx), ids[1]);
    assert!(ws.read_with(cx, |ws, _| ws.notes_browser().is_none()));
}

#[gpui_kit::test]
fn escape_closes_the_switcher_before_hiding(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A", "# B"]);
    let hidden = Rc::new(Cell::new(0));
    let _sub = cx.update(|_, cx| {
        let hidden = hidden.clone();
        cx.subscribe(&ws, move |_, event: &WorkspaceEvent, _| match event {
            WorkspaceEvent::Hidden => hidden.set(hidden.get() + 1),
        })
    });

    cx.simulate_keystrokes("cmd-p");
    assert!(ws.read_with(cx, |ws, _| ws.notes_browser().is_some()));
    popup_keys(&ws, cx, "escape");
    assert!(ws.read_with(cx, |ws, _| ws.notes_browser().is_none()));
    assert_eq!(hidden.get(), 0, "first escape only closes the switcher");

    cx.simulate_keystrokes("escape");
    assert_eq!(hidden.get(), 1);
}

#[gpui_kit::test]
fn delete_shows_the_neighbour_and_never_leaves_zero_notes(cx: &mut TestAppContext) {
    let (dir, ids, ws, cx) = setup(cx, &["# A", "# B"]);
    cx.simulate_keystrokes("cmd-shift-backspace");
    assert_eq!(current(&ws, cx), ids[1], "the next note takes its place");
    assert!(dir.path().join("notes").join(".trash").exists());

    cx.simulate_keystrokes("cmd-shift-backspace");
    let (count, now) = ws.read_with(cx, |ws, _| (ws.notes().len(), ws.current_note().clone()));
    assert_eq!(count, 1, "an empty note replaces the last one");
    assert!(!ids.contains(&now));
}

#[gpui_kit::test]
fn switcher_cmd_backspace_deletes_the_selected_row(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# A", "# B", "# C"]);
    cx.simulate_keystrokes("cmd-p");
    popup_keys(&ws, cx, "down cmd-backspace");
    let notes: Vec<NoteId> = ws.read_with(cx, |ws, _| {
        ws.notes().iter().map(|meta| meta.id.clone()).collect()
    });
    assert_eq!(notes, vec![ids[0].clone(), ids[2].clone()]);
    assert_eq!(current(&ws, cx), ids[0]);
    let switcher = ws
        .read_with(cx, |ws, _| ws.notes_browser().cloned())
        .expect("still open");
    assert_eq!(switcher.read_with(cx, |s, _| s.delegate.matches().len()), 2);
}

#[gpui_kit::test]
fn switcher_cmd_shift_backspace_deletes_the_selected_row_not_the_current_note(
    cx: &mut TestAppContext,
) {
    let (_dir, ids, ws, cx) = setup(cx, &["# A", "# B", "# C"]);
    cx.simulate_keystrokes("cmd-p");
    popup_keys(&ws, cx, "down cmd-shift-backspace");
    let notes: Vec<NoteId> = ws.read_with(cx, |ws, _| {
        ws.notes().iter().map(|meta| meta.id.clone()).collect()
    });
    assert_eq!(notes, vec![ids[0].clone(), ids[2].clone()]);
    assert_eq!(current(&ws, cx), ids[0]);
    assert!(ws.read_with(cx, |ws, _| ws.notes_browser().is_some()));
}

#[gpui_kit::test]
fn autosave_does_not_mark_external_edits_to_other_notes_as_seen(cx: &mut TestAppContext) {
    let (dir, ids, ws, cx) = setup(cx, &["# A", "# B"]);
    // Open B, then go back to A: both editors are cached and clean.
    cx.simulate_keystrokes("cmd-] cmd-[");
    assert_eq!(current(&ws, cx), ids[0]);

    let b_path = dir.path().join("notes").join(format!("{}.md", ids[1].0));
    std::fs::write(&b_path, "# B edited elsewhere").unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(10);
    std::fs::File::options()
        .write(true)
        .open(&b_path)
        .unwrap()
        .set_modified(later)
        .unwrap();

    // A autosaves while B's file has the external edit.
    cx.simulate_input(" more");
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();

    ws.update_in(cx, |ws, window, cx| ws.show(window, cx));
    cx.simulate_keystrokes("cmd-]");
    assert_eq!(current(&ws, cx), ids[1]);
    let text = ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).text().to_owned());
    assert_eq!(text, "# B edited elsewhere");
}

#[gpui_kit::test]
fn zoom_rewrites_only_the_font_size_in_settings(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        margin::workspace::init(cx);
    });
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("notes")).unwrap();
    let settings_file = dir.path().join("settings.json");
    std::fs::write(
        &settings_file,
        r#"{"hotkey": "alt+Space", "font_size": 14}"#,
    )
    .unwrap();
    let options = WorkspaceOptions {
        settings_file: Some(settings_file.clone()),
        ..WorkspaceOptions::ephemeral()
    };
    let (ws, cx) =
        cx.add_window_view(|window, cx| Workspace::with_store(store, calc(), options, window, cx));
    // ⇧⌘= as macOS delivers it.
    cx.simulate_keystrokes("cmd-+");
    let size = ws.read_with(cx, |ws, _| ws.font_size());
    let disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_file).unwrap()).unwrap();
    assert_eq!(disk["hotkey"], "alt+Space");
    assert_eq!(disk["font_size"].as_f64(), Some(size as f64));

    std::fs::write(&settings_file, "{ broken").unwrap();
    cx.simulate_keystrokes("cmd--");
    assert_eq!(
        std::fs::read_to_string(&settings_file).unwrap(),
        "{ broken",
        "an unparsable file is left for the user to fix"
    );
}

#[gpui_kit::test]
fn the_rest_of_a_fired_swipe_is_swallowed_until_it_ends(cx: &mut TestAppContext) {
    let long: String = (0..200).map(|i| format!("line {i}\n")).collect();
    let (_dir, ids, ws, cx) = setup(cx, &[&long, &long]);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let position = cx.update(|window, cx| {
        window.render_frame(cx);
        let size = window.viewport_size();
        point(size.width / 2., size.height / 2.)
    });
    let scroll = |dx: f32, dy: f32, phase: TouchPhase, cx: &mut VisualTestContext| {
        cx.simulate_event(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            touch_phase: phase,
            ..Default::default()
        });
    };
    let offset = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).scroll_offset())
    };

    scroll(0., 0., TouchPhase::Started, cx);
    scroll(-130., 0., TouchPhase::Moved, cx);
    assert_eq!(current(&ws, cx), ids[1], "the swipe fired");
    scroll(0., -200., TouchPhase::Moved, cx);
    scroll(-300., 0., TouchPhase::Moved, cx);
    assert_eq!(
        offset(&ws, cx),
        px(0.),
        "the rest of the gesture is swallowed"
    );
    assert_eq!(current(&ws, cx), ids[1], "one note per gesture");
    scroll(0., 0., TouchPhase::Ended, cx);

    // The next gesture scrolls normally.
    scroll(0., 0., TouchPhase::Started, cx);
    scroll(0., -120., TouchPhase::Moved, cx);
    scroll(0., 0., TouchPhase::Ended, cx);
    assert!(offset(&ws, cx) > px(0.));
}

fn order(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<NoteId> {
    ws.read_with(cx, |ws, _| {
        ws.notes().iter().map(|meta| meta.id.clone()).collect()
    })
}

fn editor_focused(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.update_in(cx, |ws, window, cx| {
        ws.current_editor()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    })
}

/// The open popup's own window (it has the keyboard while open).
fn popup(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> AnyWindowHandle {
    cx.run_until_parked();
    ws.read_with(cx, |ws, _| ws.popup_window())
        .expect("a popup is open")
}

/// Space-separated keystrokes into the open popup.
fn popup_keys(ws: &Entity<Workspace>, cx: &mut VisualTestContext, keys: &str) {
    let window = popup(ws, cx);
    cx.cx.simulate_keystrokes(window, keys);
    cx.run_until_parked();
}

/// Text typed into the open popup.
fn popup_input(ws: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str) {
    let window = popup(ws, cx);
    cx.cx.simulate_input(window, text);
    cx.run_until_parked();
}

/// Runs `f` on the open popup's window after a fresh frame.
fn in_popup<R>(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Window, &mut gpui_kit::App) -> R,
) -> R {
    let window = popup(ws, cx);
    let result = cx
        .cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            f(window, cx)
        })
        .unwrap();
    cx.run_until_parked();
    result
}

fn popup_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    ws.read_with(cx, |ws, _| ws.popup_window().is_some())
}

#[gpui_kit::test]
fn cmd_d_duplicates_the_current_note_right_after_it(cx: &mut TestAppContext) {
    let (dir, ids, ws, cx) = setup(cx, &["# A", "# B"]);
    cx.simulate_input(" copy me");
    cx.simulate_keystrokes("cmd-d");
    let copy = current(&ws, cx);
    assert!(!ids.contains(&copy));
    assert_eq!(
        order(&ws, cx),
        vec![ids[0].clone(), copy.clone(), ids[1].clone()]
    );
    let on_disk = std::fs::read_to_string(dir.path().join("notes").join(format!("{}.md", copy.0)));
    let source = ws.read_with(cx, |ws, _| ws.store().load(&ids[0]).unwrap());
    assert_eq!(
        on_disk.unwrap(),
        source,
        "the unsaved edit is part of the copy"
    );
    assert!(source.contains("copy me"));
    assert!(editor_focused(&ws, cx));
    assert!(!ws.read_with(cx, |ws, _| ws.is_pinned(&copy)));
}

#[gpui_kit::test]
fn cmd_shift_p_pins_first_without_leaving_the_note(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# A", "# B", "# C"]);
    cx.simulate_keystrokes("cmd-] cmd-]");
    assert_eq!(current(&ws, cx), ids[2]);

    cx.simulate_keystrokes("cmd-shift-p");
    assert_eq!(current(&ws, cx), ids[2], "pinning does not switch notes");
    assert!(ws.read_with(cx, |ws, _| ws.is_pinned(&ids[2])));
    assert_eq!(
        order(&ws, cx),
        vec![ids[2].clone(), ids[0].clone(), ids[1].clone()]
    );

    // Navigation follows the pinned-first order.
    cx.simulate_keystrokes("cmd-[");
    assert_eq!(current(&ws, cx), ids[2], "the pinned note is now first");
    cx.simulate_keystrokes("cmd-]");
    assert_eq!(current(&ws, cx), ids[0]);

    // Unpinning from the browser: ⇧⌘P on the selected row.
    cx.simulate_keystrokes("cmd-p");
    popup_keys(&ws, cx, "up cmd-shift-p");
    assert!(!ws.read_with(cx, |ws, _| ws.is_pinned(&ids[2])));
    assert_eq!(current(&ws, cx), ids[0]);
    assert_eq!(
        order(&ws, cx),
        vec![ids[2].clone(), ids[0].clone(), ids[1].clone()]
    );

    // Pinning B moves it from the last row to the first.
    popup_keys(&ws, cx, "escape");
    cx.simulate_keystrokes("cmd-p");
    popup_keys(&ws, cx, "down cmd-shift-p");
    assert_eq!(
        order(&ws, cx),
        vec![ids[1].clone(), ids[2].clone(), ids[0].clone()]
    );
    let browser = ws
        .read_with(cx, |ws, _| ws.notes_browser().cloned())
        .expect("still open");
    let selected = browser.read_with(cx, |p, _| {
        p.selected_row().map(|r| p.delegate.item(r).id.clone())
    });
    assert_eq!(
        selected,
        Some(ids[1].clone()),
        "the selection follows the moved note"
    );
}

#[gpui_kit::test]
fn cmd_k_opens_the_action_panel_and_escape_returns_to_the_note(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# A", "# B"]);
    let hidden = Rc::new(Cell::new(0));
    let _sub = cx.update(|_, cx| {
        let hidden = hidden.clone();
        cx.subscribe(&ws, move |_, event: &WorkspaceEvent, _| match event {
            WorkspaceEvent::Hidden => hidden.set(hidden.get() + 1),
        })
    });

    cx.simulate_keystrokes("cmd-k");
    let panel = ws
        .read_with(cx, |ws, _| ws.action_panel().cloned())
        .expect("panel open");
    let field = panel.read_with(cx, |p, cx| p.focus_handle(cx));
    assert!(
        in_popup(&ws, cx, |window, _| field.is_focused(window)),
        "the panel's field has focus, in the panel's own window"
    );
    popup_keys(&ws, cx, "cmd-k");
    assert!(
        ws.read_with(cx, |ws, _| ws.action_panel().is_none()),
        "⌘K toggles from the panel too"
    );

    cx.simulate_keystrokes("cmd-k");
    popup_input(&ws, cx, "xyz");
    popup_keys(&ws, cx, "escape");
    assert!(ws.read_with(cx, |ws, _| ws.action_panel().is_none()));
    assert!(!popup_open(&ws, cx), "the panel's window is gone");
    assert_eq!(hidden.get(), 0, "escape only closes the panel");
    assert!(editor_focused(&ws, cx));
    assert_eq!(current(&ws, cx), ids[0]);
    let text = ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).text().to_owned());
    assert_eq!(text, "# A", "typing in the panel never reaches the note");
}

#[gpui_kit::test]
fn action_panel_runs_the_chosen_action(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# A", "# B"]);
    cx.simulate_keystrokes("cmd-k");
    popup_input(&ws, cx, "next note");
    popup_keys(&ws, cx, "enter");
    assert!(ws.read_with(cx, |ws, _| ws.action_panel().is_none()));
    assert_eq!(current(&ws, cx), ids[1]);
    assert!(editor_focused(&ws, cx));

    // Editor actions run on the note, as if their shortcut was pressed.
    cx.simulate_keystrokes("cmd-k");
    popup_input(&ws, cx, "heading 2");
    popup_keys(&ws, cx, "enter");
    cx.run_until_parked();
    let text = ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).text().to_owned());
    assert_eq!(text, "## B");
}

#[gpui_kit::test]
fn disabled_actions_do_not_run(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# A", "# B"]);
    cx.simulate_keystrokes("cmd-k");
    popup_input(&ws, cx, "previous note");
    popup_keys(&ws, cx, "enter");
    assert_eq!(current(&ws, cx), ids[0]);
    let panel = ws
        .read_with(cx, |ws, _| ws.action_panel().cloned())
        .expect("still open: the row is disabled on the first note");
    assert_eq!(panel.read_with(cx, |p, _| p.selected_row()), None);
}

#[gpui_kit::test]
fn browser_opens_over_the_note_and_escape_returns_unchanged(cx: &mut TestAppContext) {
    let (_dir, ids, ws, cx) = setup(cx, &["# A", "# B", "# C"]);
    cx.simulate_keystrokes("cmd-] cmd-p");
    let browser = ws
        .read_with(cx, |ws, _| ws.notes_browser().cloned())
        .expect("browser open");
    // The current note is preselected; its editor stays underneath.
    let selected = browser.read_with(cx, |p, _| {
        p.selected_row().map(|r| p.delegate.item(r).id.clone())
    });
    assert_eq!(selected, Some(ids[1].clone()));
    popup_keys(&ws, cx, "down down escape");
    assert!(ws.read_with(cx, |ws, _| ws.notes_browser().is_none()));
    assert_eq!(current(&ws, cx), ids[1], "escape never switches notes");
    assert!(editor_focused(&ws, cx));
}

#[gpui_kit::test]
fn red_close_button_hides_instead_of_closing(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let hidden = Rc::new(Cell::new(0));
    let _sub = cx.update(|_, cx| {
        let hidden = hidden.clone();
        cx.subscribe(&ws, move |_, event: &WorkspaceEvent, _| match event {
            WorkspaceEvent::Hidden => hidden.set(hidden.get() + 1),
        })
    });
    cx.simulate_keystrokes("cmd-p");
    assert!(!cx.simulate_close(), "the window stays open");
    assert_eq!(hidden.get(), 1);
    assert!(
        ws.read_with(cx, |ws, _| ws.notes_browser().is_none()),
        "hiding closes popovers"
    );
}

#[gpui_kit::test]
fn every_action_shortcut_is_bound(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        margin::workspace::init(cx);
    });
    cx.update(|cx| {
        for spec in margin::actions::ACTIONS {
            let (Some(keystroke), Command::Run(action)) = (spec.keystroke, spec.command) else {
                continue;
            };
            let action = action();
            let expected = gpui_kit::KeyBinding::new(keystroke, margin::workspace::Hide, None);
            let bound = cx
                .key_bindings()
                .borrow()
                .bindings_for_action(&*action)
                .any(|binding| binding.keystrokes() == expected.keystrokes());
            assert!(bound, "{} is not bound to {keystroke}", spec.label);
        }
    });
}

/// macOS reports ⇧ with a digit or symbol key as the shifted symbol without
/// shift (⇧⌘/ arrives as cmd-?), while `simulate_keystrokes` skips that
/// translation. So every `shift-<symbol>` binding needs its shifted twin, or
/// it passes in tests and never fires on a real keyboard (US layout).
#[gpui_kit::test]
fn every_shifted_symbol_binding_has_its_shifted_twin(cx: &mut TestAppContext) {
    const SHIFTED: &[(&str, &str)] = &[
        ("1", "!"),
        ("2", "@"),
        ("3", "#"),
        ("4", "$"),
        ("5", "%"),
        ("6", "^"),
        ("7", "&"),
        ("8", "*"),
        ("9", "("),
        ("0", ")"),
        ("-", "_"),
        ("=", "+"),
        ("[", "{"),
        ("]", "}"),
        ("\\", "|"),
        (";", ":"),
        ("'", "\""),
        (",", "<"),
        (".", ">"),
        ("/", "?"),
        ("`", "~"),
    ];
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        margin::workspace::init(cx);
    });
    cx.update(|cx| {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let bindings: Vec<_> = keymap.bindings().collect();
        let mut checked = 0;
        for binding in &bindings {
            let [stroke] = binding.keystrokes() else {
                continue;
            };
            let modifiers = *stroke.modifiers();
            let Some(&(_, shifted)) = SHIFTED.iter().find(|(key, _)| *key == stroke.key()) else {
                continue;
            };
            if !modifiers.shift {
                continue;
            }
            checked += 1;
            let twin = bindings.iter().any(|other| {
                let [other_stroke] = other.keystrokes() else {
                    return false;
                };
                let mut want = modifiers;
                want.shift = false;
                other_stroke.key() == shifted
                    && *other_stroke.modifiers() == want
                    && other.action().partial_eq(binding.action())
                    && other.predicate() == binding.predicate()
            });
            assert!(
                twin,
                "{:?} on {} needs the twin binding without shift on {shifted:?}",
                binding.action().name(),
                stroke.key(),
            );
        }
        assert!(checked > 0, "the app binds shifted symbols (⇧⌘7, ⇧⌘/)");
    });
}

/// Bindings that are motion or editing primitives (or open the panel
/// itself), so the action panel does not list them.
const UNLISTED_ACTIONS: &[&str] = &[
    "workspace::ToggleActions",
    "editor::MoveLeft",
    "editor::MoveRight",
    "editor::MoveUp",
    "editor::MoveDown",
    "editor::SelectLeft",
    "editor::SelectRight",
    "editor::SelectUp",
    "editor::SelectDown",
    "editor::MoveWordLeft",
    "editor::MoveWordRight",
    "editor::SelectWordLeft",
    "editor::SelectWordRight",
    "editor::MoveLineStart",
    "editor::MoveLineEnd",
    "editor::SelectLineStart",
    "editor::SelectLineEnd",
    "editor::MoveDocStart",
    "editor::MoveDocEnd",
    "editor::SelectDocStart",
    "editor::SelectDocEnd",
    "editor::Backspace",
    "editor::Delete",
    "editor::DeleteWordBackward",
    "editor::DeleteToLineStart",
    "editor::Newline",
    "editor::Indent",
    "editor::Outdent",
    "editor::SelectAll",
    "editor::Copy",
    "editor::Cut",
    "editor::Paste",
    "editor::Undo",
    "editor::Redo",
    "editor::Cancel",
    "editor::ShowCharacterPalette",
];

#[gpui_kit::test]
fn every_bound_command_is_in_the_action_panel(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        margin::workspace::init(cx);
    });
    cx.update(|cx| {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        for binding in keymap.bindings() {
            let action = binding.action();
            let name = action.name();
            if !(name.starts_with("workspace::") || name.starts_with("editor::"))
                || UNLISTED_ACTIONS.contains(&name)
            {
                continue;
            }
            let listed = margin::actions::ACTIONS
                .iter()
                .find(|spec| matches!(spec.command, Command::Run(run) if run().partial_eq(action)));
            assert!(
                listed.is_some_and(|spec| spec.keystroke.is_some()),
                "{name} is bound but missing from the action panel (or listed without a shortcut)"
            );
        }
    });
}

#[gpui_kit::test]
fn the_note_under_a_popover_does_not_scroll(cx: &mut TestAppContext) {
    let long: String = (0..200).map(|i| format!("line {i}\n")).collect();
    let (_dir, _ids, ws, cx) = setup(cx, &[&long, "# B"]);
    let size = cx.update(|window, cx| {
        window.render_frame(cx);
        window.viewport_size()
    });
    let offset = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).scroll_offset())
    };
    let scroll_at = |x: f32, y: f32, cx: &mut VisualTestContext| {
        for (dy, phase) in [
            (0., TouchPhase::Started),
            (-120., TouchPhase::Moved),
            (0., TouchPhase::Ended),
        ] {
            cx.simulate_event(ScrollWheelEvent {
                position: point(px(x), px(y)),
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                touch_phase: phase,
                ..Default::default()
            });
        }
    };
    let center = size.width.as_f32() / 2.;
    let points = [
        // Under the popup, over the title bar, at the bottom edge.
        (center, size.height.as_f32() / 3.),
        (center, 10.),
        (center, size.height.as_f32() - 2.),
    ];

    cx.simulate_keystrokes("cmd-p");
    cx.update(|window, cx| window.render_frame(cx));
    for (x, y) in points {
        scroll_at(x, y, cx);
        assert_eq!(offset(cx), px(0.), "the note at ({x}, {y}) stays put");
    }

    // Without the popup the same gesture scrolls the note, over the title
    // bar too (it blocks clicks, not the wheel).
    popup_keys(&ws, cx, "escape");
    cx.update(|window, cx| window.render_frame(cx));
    scroll_at(points[1].0, points[1].1, cx);
    assert!(offset(cx) > px(0.));
}

#[gpui_kit::test]
fn cancelling_the_image_picker_leaves_a_hidden_window_alone(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    cx.simulate_keystrokes("cmd-shift-i");
    assert!(cx.did_prompt_for_paths());
    // The hotkey hides Margin while the open panel is up; nothing is key.
    ws.update_in(cx, |ws, window, cx| ws.hide(window, cx));
    cx.update(|window, cx| window.blur(cx));
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert!(
        !editor_focused(&ws, cx),
        "the hidden window does not take focus back"
    );
    // The picker is usable again.
    ws.update_in(cx, |ws, window, cx| ws.pick_image(window, cx));
    assert!(cx.did_prompt_for_paths());
}

#[gpui_kit::test]
fn the_formatting_bar_floats_over_the_note_hides_and_persists(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        margin::workspace::init(cx);
    });
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("notes")).unwrap();
    let settings_file = dir.path().join("settings.json");
    std::fs::write(&settings_file, r#"{"hotkey": "alt+Space"}"#).unwrap();
    let options = WorkspaceOptions {
        settings_file: Some(settings_file.clone()),
        ..WorkspaceOptions::ephemeral()
    };
    let (ws, cx) =
        cx.add_window_view(|window, cx| Workspace::with_store(store, calc(), options, window, cx));
    let editor_height = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("editor").bounds().size.height
        })
    };
    let bar_shown =
        |cx: &mut VisualTestContext| cx.update(|window, _| window.try_find("format-bar").is_some());
    let disk = |path: &std::path::Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };

    assert!(ws.read_with(cx, |ws, _| ws.format_bar_visible()));
    let with_bar = editor_height(cx);
    assert!(bar_shown(cx));

    cx.simulate_keystrokes("cmd-shift-f");
    assert!(!ws.read_with(cx, |ws, _| ws.format_bar_visible()));
    let without_bar = editor_height(cx);
    assert!(!bar_shown(cx));
    assert_eq!(without_bar, with_bar, "the pill floats over the note");
    let settings = disk(&settings_file);
    assert_eq!(settings["show_format_bar"], false);
    assert_eq!(settings["hotkey"], "alt+Space", "other settings untouched");

    // The action panel offers the way back, and it persists too.
    cx.simulate_keystrokes("cmd-k");
    popup_input(&ws, cx, "show formatting");
    popup_keys(&ws, cx, "enter");
    assert!(ws.read_with(cx, |ws, _| ws.format_bar_visible()));
    assert_eq!(editor_height(cx), with_bar);
    assert_eq!(disk(&settings_file)["show_format_bar"], true);
}

/// A workspace reading and writing `settings_file` (its notes under `dir`).
fn open_with_settings(
    cx: &mut TestAppContext,
    dir: &TempDir,
    settings_file: &std::path::Path,
) -> (Entity<Workspace>, VisualTestContext) {
    let store = Store::open(dir.path().join("notes")).unwrap();
    let options = WorkspaceOptions {
        settings: settings::load::<Settings>(settings_file),
        settings_file: Some(settings_file.to_owned()),
        ..WorkspaceOptions::ephemeral()
    };
    let (ws, vcx) =
        cx.add_window_view(|window, cx| Workspace::with_store(store, calc(), options, window, cx));
    // Owned, so a second window (the reload) can be opened beside it.
    (ws, vcx.clone())
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        margin::workspace::init(cx);
    });
}

#[gpui_kit::test]
fn the_collapsed_formatting_pill_persists_across_a_reload(cx: &mut TestAppContext) {
    init(cx);
    let dir = TempDir::new().unwrap();
    let settings_file = dir.path().join("settings.json");
    let (ws, mut vcx) = open_with_settings(cx, &dir, &settings_file);
    let vcx = &mut vcx;
    let shown = |id: &'static str, vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
    };
    assert!(!ws.read_with(vcx, |ws, _| ws.format_bar_collapsed()));
    assert!(shown("format-code", vcx));

    vcx.update(|window, cx| window.click("format-toggle", cx));
    assert!(ws.read_with(vcx, |ws, _| ws.format_bar_collapsed()));
    assert!(shown("format-toggle", vcx), "the toggle stays");
    assert!(!shown("format-code", vcx), "the buttons fold away");

    let (ws, mut vcx) = open_with_settings(cx, &dir, &settings_file);
    let vcx = &mut vcx;
    assert!(ws.read_with(vcx, |ws, _| ws.format_bar_collapsed()));
    assert!(!shown("format-code", vcx));
    vcx.update(|window, cx| window.click("format-toggle", cx));
    assert!(shown("format-code", vcx));
}

#[gpui_kit::test]
fn fit_to_content_is_opt_in_and_persists(cx: &mut TestAppContext) {
    init(cx);
    let dir = TempDir::new().unwrap();
    let settings_file = dir.path().join("settings.json");
    let (ws, mut vcx) = open_with_settings(cx, &dir, &settings_file);
    let vcx = &mut vcx;
    assert!(!ws.read_with(vcx, |ws, _| ws.auto_size()));

    // macOS reports ⇧⌘/ as cmd-? (the shifted symbol, no shift).
    vcx.simulate_keystrokes("cmd-?");
    assert!(ws.read_with(vcx, |ws, _| ws.auto_size()));
    vcx.simulate_keystrokes("cmd-shift-/");
    assert!(!ws.read_with(vcx, |ws, _| ws.auto_size()));
    vcx.simulate_keystrokes("cmd-shift-/");
    assert!(ws.read_with(vcx, |ws, _| ws.auto_size()));
    vcx.update(|window, cx| window.render_frame(cx));

    let (ws, mut vcx) = open_with_settings(cx, &dir, &settings_file);
    let vcx = &mut vcx;
    assert!(ws.read_with(vcx, |ws, _| ws.auto_size()));
    // ⌘K offers to turn it off again.
    vcx.simulate_keystrokes("cmd-k");
    popup_input(&ws, vcx, "fit to");
    let panel = ws
        .read_with(vcx, |ws, _| ws.action_panel().cloned())
        .expect("panel open");
    let labels = panel.read_with(vcx, |p, _| p.delegate.labels(p.entries()));
    assert_eq!(labels, ["Disable Fit to Content"]);
    popup_keys(&ws, vcx, "enter");
    assert!(!ws.read_with(vcx, |ws, _| ws.auto_size()));
    let disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_file).unwrap()).unwrap();
    assert_eq!(disk["auto_size"], false);
}

// ---- auto-size ------------------------------------------------------------------

/// How many window heights auto-size asked for, and the last one.
fn requests(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (usize, Option<f32>) {
    ws.read_with(cx, |ws, _| ws.auto_size_requests())
}

/// The window height the current note fits in (no screen in tests: only
/// the minimum height clamps it).
fn fit_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> f32 {
    ws.read_with(cx, |ws, cx| {
        let content = ws.current_editor().read(cx).content_height().as_f32();
        margin::macos::clamp_height(margin::workspace::auto_height(content), None)
    })
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.render_frame(cx));
}

fn set_auto_size(ws: &Entity<Workspace>, cx: &mut VisualTestContext, on: bool) {
    if ws.read_with(cx, |ws, _| ws.auto_size()) != on {
        ws.update_in(cx, |ws, window, cx| ws.toggle_auto_size(window, cx));
    }
    draw(cx);
}

fn caret_to_end(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    editor.update(cx, |editor, cx| {
        let end = editor.text().len();
        editor.set_selection(end, end, cx)
    });
    draw(cx);
}

fn pointer_to(cx: &mut VisualTestContext, x: f32, y: f32) {
    cx.simulate_event(gpui_kit::MouseMoveEvent {
        position: point(px(x), px(y)),
        pressed_button: None,
        modifiers: Default::default(),
    });
    draw(cx);
}

#[gpui_kit::test]
fn typing_a_new_line_with_auto_size_on_grows_the_window_once(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# Note\none\ntwo\nthree\nfour\nfive\nsix"]);
    set_auto_size(&ws, cx, true);
    caret_to_end(&ws, cx);
    let (asked, _) = requests(&ws, cx);
    let before = fit_of(&ws, cx);

    cx.update(|window, cx| window.press("enter", cx));
    let fit = fit_of(&ws, cx);
    assert!(fit > before, "the note grew");
    assert_eq!(requests(&ws, cx), (asked + 1, Some(fit)));
    draw(cx);
    draw(cx);
    assert_eq!(requests(&ws, cx).0, asked + 1, "once");
    // Typing on the same line keeps the height: nothing to ask.
    cx.update(|window, cx| window.input("seven", cx));
    assert_eq!(requests(&ws, cx).0, asked + 1);

    // Off, a new line never asks.
    set_auto_size(&ws, cx, false);
    let (asked, _) = requests(&ws, cx);
    cx.update(|window, cx| window.press("enter", cx));
    draw(cx);
    assert_eq!(requests(&ws, cx).0, asked);
}

#[gpui_kit::test]
fn dragging_a_task_never_resizes_or_changes_auto_size(cx: &mut TestAppContext) {
    let text = "- [ ] a\n  - [ ] a1\n- [ ] b\n- [ ] c\nend";
    let (_dir, _ids, ws, cx) = setup(cx, &[text]);
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    let grip = |line: usize, cx: &mut VisualTestContext| {
        editor
            .read_with(cx, |e, _| e.grip_bounds(line))
            .expect("list items have a handle")
    };
    let at = |needle: &str, cx: &mut VisualTestContext| {
        let offset = editor.read_with(cx, |e, _| e.text().find(needle).unwrap());
        editor
            .read_with(cx, |e, _| e.offset_bounds(offset))
            .expect("laid out")
    };
    for on in [false, true] {
        editor.update(cx, |e, cx| e.set_text(text, cx));
        set_auto_size(&ws, cx, on);
        caret_to_end(&ws, cx);
        let (asked, _) = requests(&ws, cx);
        let start = fit_of(&ws, cx);

        // Reorder: `a` and its child below `end`, out of the list.
        let (from, end) = (grip(0, cx).center(), at("end", cx));
        cx.update(|window, cx| window.drag(from, point(end.left(), end.bottom() + px(40.)), cx));
        assert_eq!(
            editor.read_with(cx, |e, _| e.text().to_owned()),
            "- [ ] b\n- [ ] c\nend\n- [ ] a\n  - [ ] a1"
        );
        draw(cx);
        assert_ne!(fit_of(&ws, cx), start, "the drop moved the note's height");
        // Nest: `b` onto the middle of `a`.
        let (from, a) = (grip(0, cx).center(), at("a\n", cx));
        cx.update(|window, cx| window.drag(from, point(a.left() - px(30.), a.center().y), cx));
        assert!(
            editor.read_with(cx, |e, _| e.text().contains("  - [ ] b")),
            "nested"
        );
        draw(cx);
        // Cancel: let go where it started.
        let from = grip(0, cx).center();
        let before = editor.read_with(cx, |e, _| e.text().to_owned());
        cx.update(|window, cx| window.drag(from, from + point(px(1.), px(1.)), cx));
        assert_eq!(editor.read_with(cx, |e, _| e.text().to_owned()), before);
        // The note loses the keyboard and gets it back.
        cx.update(|window, cx| {
            window.blur(cx);
            window.render_frame(cx);
            window.focus(&editor.focus_handle(cx), cx);
            window.render_frame(cx);
        });
        draw(cx);

        assert_eq!(requests(&ws, cx).0, asked, "auto-size on: {on}");
        assert_eq!(
            ws.read_with(cx, |ws, _| ws.auto_size()),
            on,
            "the mode stays"
        );
        assert!(!ws.read_with(cx, |ws, _| ws.auto_size_pending()));

        // After the drops, a typed line follows the mode.
        caret_to_end(&ws, cx);
        cx.update(|window, cx| window.press("enter", cx));
        draw(cx);
        let expected = if on {
            (asked + 1, Some(fit_of(&ws, cx)))
        } else {
            (asked, requests(&ws, cx).1)
        };
        assert_eq!(
            requests(&ws, cx),
            expected,
            "typed after the drops, on: {on}"
        );
    }
}

#[gpui_kit::test]
fn a_manual_height_resize_turns_auto_size_off_and_cancels_its_request(cx: &mut TestAppContext) {
    init(cx);
    let dir = TempDir::new().unwrap();
    let settings_file = dir.path().join("settings.json");
    let (ws, mut vcx) = open_with_settings(cx, &dir, &settings_file);
    let cx = &mut vcx;
    cx.simulate_input("# Note\none\ntwo\nthree\nfour\nfive");
    set_auto_size(&ws, cx, true);
    let disk = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&settings_file).unwrap()).unwrap()
    };
    assert_eq!(disk()["auto_size"], true);

    // A typed line queues a resize; the user grabs the bottom edge before
    // it lands: the request is dropped and auto-size turns off.
    cx.update(|window, cx| {
        window.press("enter", cx);
        assert!(ws.read(cx).auto_size_pending(), "a resize is queued");
        let size = window.bounds().size;
        let height = ws.read(cx).auto_size_requests().1.unwrap() + 40.;
        ws.update(cx, |ws, cx| {
            ws.window_resized([size.width.as_f32(), height], Some(true), window, cx)
        });
        assert!(!ws.read(cx).auto_size_pending(), "cancelled");
    });
    assert!(!ws.read_with(cx, |ws, _| ws.auto_size()));
    assert_eq!(disk()["auto_size"], false);
    // It stays off: a typed line asks nothing.
    let (asked, _) = requests(&ws, cx);
    cx.update(|window, cx| window.press("enter", cx));
    draw(cx);
    assert_eq!(requests(&ws, cx).0, asked);

    // Through the window's bounds: a width-only resize keeps it on, a
    // height resize turns it off.
    set_auto_size(&ws, cx, true);
    let (asked, Some(height)) = requests(&ws, cx) else {
        panic!("turning it on fits the window");
    };
    cx.simulate_resize(gpui_kit::size(px(520.), px(height)));
    draw(cx);
    assert!(ws.read_with(cx, |ws, _| ws.auto_size()), "width only");
    assert_eq!(requests(&ws, cx).0, asked, "a rewrap is not an edit");
    cx.simulate_resize(gpui_kit::size(px(520.), px(height + 60.)));
    draw(cx);
    assert!(!ws.read_with(cx, |ws, _| ws.auto_size()), "height changed");
    assert_eq!(disk()["auto_size"], false);

    // Margin's own resize landing is never taken for the user's.
    set_auto_size(&ws, cx, true);
    let height = requests(&ws, cx).1.unwrap();
    ws.update_in(cx, |ws, window, cx| {
        ws.window_resized([520., height], None, window, cx)
    });
    assert!(ws.read_with(cx, |ws, _| ws.auto_size()));
}

#[gpui_kit::test]
fn fit_to_content_is_the_cmd_k_toggle_and_the_bottom_edge_has_no_button(cx: &mut TestAppContext) {
    init(cx);
    let dir = TempDir::new().unwrap();
    let settings_file = dir.path().join("settings.json");
    let long: String = (0..60).map(|i| format!("line {i}\n")).collect();
    let mut store = Store::open(dir.path().join("notes")).unwrap();
    store.create(None, &long).unwrap();
    let (ws, mut vcx) = open_with_settings(cx, &dir, &settings_file);
    let cx = &mut vcx;
    let (width, height) = (400., 440.);
    cx.simulate_resize(gpui_kit::size(px(width), px(height)));
    draw(cx);
    assert!(!ws.read_with(cx, |ws, _| ws.auto_size()));

    // An overflowing note with the pointer along the bottom edge: no button,
    // and a click where the old one sat lands in the note.
    let (asked, _) = requests(&ws, cx);
    for y in [height - 70., height - 61., height - 40.] {
        pointer_to(cx, 25., y);
        assert!(cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("fit-to-content").is_none()
        }));
    }
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    let before = editor.read_with(cx, |editor, _| editor.selection());
    cx.simulate_click(point(px(25.), px(height - 61.)), Default::default());
    assert_ne!(
        editor.read_with(cx, |editor, _| editor.selection()),
        before,
        "the click reached the note"
    );
    assert!(
        !ws.read_with(cx, |ws, _| ws.auto_size()),
        "no hidden toggle"
    );
    assert_eq!(
        requests(&ws, cx).0,
        asked,
        "hovering or clicking the edge resizes nothing"
    );

    // ⌘K "Enable Fit to Content" turns it on and fits at once.
    cx.simulate_keystrokes("cmd-k");
    popup_input(&ws, cx, "fit to");
    let panel = ws
        .read_with(cx, |ws, _| ws.action_panel().cloned())
        .expect("panel open");
    let labels = panel.read_with(cx, |p, _| p.delegate.labels(p.entries()));
    assert_eq!(labels, ["Enable Fit to Content"]);
    popup_keys(&ws, cx, "enter");
    draw(cx);
    assert!(ws.read_with(cx, |ws, _| ws.auto_size()));
    assert_eq!(requests(&ws, cx), (asked + 1, Some(fit_of(&ws, cx))));
    let disk: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_file).unwrap()).unwrap();
    assert_eq!(disk["auto_size"], true);
}

#[gpui_kit::test]
fn the_saved_frame_restored_after_the_first_fit_is_fitted_again(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# Note\none\ntwo\nthree"]);
    set_auto_size(&ws, cx, true);
    let (asked, _) = requests(&ws, cx);
    // The restore lands after the first frame fitted the window: Margin's
    // own frame change, not the user's.
    ws.update_in(cx, |ws, window, cx| {
        ws.window_resized([520., 700.], Some(false), window, cx);
        ws.frame_restored(window, cx);
    });
    draw(cx);
    assert!(ws.read_with(cx, |ws, _| ws.auto_size()), "still on");
    assert_eq!(requests(&ws, cx), (asked + 1, Some(fit_of(&ws, cx))));
    draw(cx);
    assert_eq!(requests(&ws, cx).0, asked + 1, "once");
}

#[gpui_kit::test]
fn hover_selection_the_pill_menus_and_scroll_never_resize(cx: &mut TestAppContext) {
    let mut text = String::from("# Title\n- [ ] a\n- [ ] b\n");
    text.extend((0..40).map(|i| format!("line {i}\n")));
    let (_dir, _ids, ws, cx) = setup(cx, &[&text]);
    set_auto_size(&ws, cx, true);
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    caret_to_end(&ws, cx);
    let (asked, _) = requests(&ws, cx);

    // Hover rows and a handle.
    let grip = editor.read_with(cx, |e, _| e.grip_bounds(1)).unwrap();
    pointer_to(cx, 200., grip.center().y.as_f32());
    pointer_to(cx, grip.center().x.as_f32(), grip.center().y.as_f32());
    // Select, put the caret in the heading marker and a list marker.
    for (anchor, head) in [(0, 0), (9, 9), (3, 20)] {
        editor.update(cx, |e, cx| e.set_selection(anchor, head, cx));
        draw(cx);
    }
    // Hide and show the pill, open and close panels.
    cx.simulate_keystrokes("cmd-shift-f");
    draw(cx);
    cx.simulate_keystrokes("cmd-shift-f");
    draw(cx);
    cx.simulate_keystrokes("cmd-k");
    draw(cx);
    popup_keys(&ws, cx, "escape");
    cx.simulate_keystrokes("cmd-p");
    draw(cx);
    popup_keys(&ws, cx, "escape");
    // Scroll.
    cx.update(|window, cx| {
        window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(-200.))), cx)
    });
    draw(cx);

    assert_eq!(requests(&ws, cx).0, asked);
    assert!(ws.read_with(cx, |ws, _| ws.auto_size()));
}

#[gpui_kit::test]
fn the_row_hover_goes_when_the_pointer_leaves_the_note(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["- [ ] a\n- [ ] b\nend"]);
    caret_to_end(&ws, cx);
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    let hovered =
        |cx: &mut VisualTestContext| editor.read_with(cx, |e, _| e.hover_paint().grip.is_some());
    let row = editor
        .read_with(cx, |e, _| e.grip_bounds(0))
        .unwrap()
        .center()
        .y;
    pointer_to(cx, 200., row.as_f32());
    assert!(hovered(cx));
    // Onto the title bar, which takes the pointer.
    pointer_to(cx, 200., 20.);
    assert!(!hovered(cx), "the title bar");
    // A popup opens over the note.
    pointer_to(cx, 200., row.as_f32());
    assert!(hovered(cx));
    cx.simulate_keystrokes("cmd-k");
    draw(cx);
    assert!(!hovered(cx), "a popup");
}

#[gpui_kit::test]
fn the_action_panel_nests_format_commands(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["Plain"]);
    cx.simulate_keystrokes("cmd-k");
    let panel = ws
        .read_with(cx, |ws, _| ws.action_panel().cloned())
        .expect("panel open");
    let labels =
        |cx: &mut VisualTestContext| panel.read_with(cx, |p, _| p.delegate.labels(p.entries()));
    let level = |cx: &mut VisualTestContext| panel.read_with(cx, |p, _| p.delegate.level());

    let top = labels(cx);
    for label in [
        "New Note",
        "Browse Notes",
        "Settings",
        "Format…",
        "Hide Formatting Bar",
    ] {
        assert!(top.contains(&label), "{label} at the top level");
    }
    assert!(!top.contains(&"Bold"), "format commands are nested");

    // Enter on Format… pushes the list with an empty field.
    popup_input(&ws, cx, "format");
    let selected = panel.read_with(cx, |p, _| p.selected_row());
    assert_eq!(
        selected.map(|row| margin::actions::ACTIONS[row].label),
        Some("Format…")
    );
    popup_keys(&ws, cx, "enter");
    assert_eq!(level(cx), Level::Format);
    assert_eq!(panel.read_with(cx, |p, _| p.query().to_owned()), "");
    let nested = labels(cx);
    assert!(nested.contains(&"Bold") && nested.contains(&"Heading 1"));
    assert!(!nested.contains(&"New Note"));

    // ⌫ in the empty field pops; so does ←.
    popup_keys(&ws, cx, "backspace");
    assert_eq!(level(cx), Level::Top);
    assert!(ws.read_with(cx, |ws, _| ws.action_panel().is_some()));
    popup_input(&ws, cx, "format");
    popup_keys(&ws, cx, "enter left");
    assert_eq!(level(cx), Level::Top);

    // A typed query is edited, not popped.
    popup_input(&ws, cx, "format");
    popup_keys(&ws, cx, "enter");
    popup_input(&ws, cx, "b");
    popup_keys(&ws, cx, "backspace");
    assert_eq!(level(cx), Level::Format);

    // Esc in the nested list goes back to the top level (a query typed
    // there goes with it); Esc at the top level closes the panel.
    popup_input(&ws, cx, "b");
    popup_keys(&ws, cx, "escape");
    assert_eq!(level(cx), Level::Top);
    assert_eq!(panel.read_with(cx, |p, _| p.query().to_owned()), "");
    assert_eq!(labels(cx), top);
    assert!(ws.read_with(cx, |ws, _| ws.action_panel().is_some()));
    popup_keys(&ws, cx, "escape");
    assert!(ws.read_with(cx, |ws, _| ws.action_panel().is_none()));

    // Top-level search finds format commands and runs them on the note.
    cx.simulate_keystrokes("cmd-k");
    popup_input(&ws, cx, "heading 1");
    popup_keys(&ws, cx, "enter");
    let text = ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).text().to_owned());
    assert_eq!(text, "# Plain");
}

#[gpui_kit::test]
fn chrome_follows_the_pointer_at_once_and_a_popup_holds_it(cx: &mut TestAppContext) {
    use gpui_kit::{MouseExitEvent, MouseMoveEvent};
    let (_dir, _ids, ws, cx) = setup(cx, &["# Chrome"]);
    let chrome = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            (
                ws.read(cx).chrome_visible(window),
                window.try_find("title-buttons").is_some(),
            )
        })
    };
    let enter = |cx: &mut VisualTestContext| {
        cx.simulate_event(MouseMoveEvent {
            position: point(px(40.), px(10.)),
            pressed_button: None,
            modifiers: Default::default(),
        })
    };
    let leave = |cx: &mut VisualTestContext| {
        cx.simulate_event(MouseExitEvent {
            position: point(px(-5.), px(-5.)),
            pressed_button: None,
            modifiers: Default::default(),
        })
    };
    assert_eq!(chrome(cx), (false, false));
    enter(cx);
    assert_eq!(chrome(cx), (true, true), "shown at once on entry");
    leave(cx);
    assert_eq!(
        chrome(cx),
        (false, false),
        "hidden at once on exit, no timer"
    );

    // Keys work with the chrome hidden.
    cx.simulate_keystrokes("cmd-k");
    assert_eq!(chrome(cx), (true, true), "held while a popup is open");
    // The pointer moves onto the popup (outside the note): still held.
    enter(cx);
    leave(cx);
    assert_eq!(chrome(cx), (true, true));
    popup_keys(&ws, cx, "escape");
    assert_eq!(chrome(cx), (false, false), "released with the popup");
}

#[gpui_kit::test]
fn the_hidden_pills_corner_button_hides_with_the_chrome_unless_it_has_focus(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{MouseExitEvent, MouseMoveEvent};
    let (_dir, _ids, ws, cx) = setup(cx, &["# T"]);
    ws.update(cx, |ws, cx| ws.toggle_format_bar(cx));
    // Always there to click while the pill is hidden; drawn with the chrome.
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("format-bar-corner").is_some());
            ws.read(cx).chrome_visible(window)
        })
    };
    let pointer = |inside: bool, cx: &mut VisualTestContext| {
        if inside {
            cx.simulate_event(MouseMoveEvent {
                position: point(px(200.), px(200.)),
                pressed_button: None,
                modifiers: Default::default(),
            })
        } else {
            cx.simulate_event(MouseExitEvent {
                position: point(px(-5.), px(-5.)),
                pressed_button: None,
                modifiers: Default::default(),
            })
        }
    };
    assert!(!shown(cx), "hidden with the chrome at rest");
    pointer(true, cx);
    assert!(shown(cx));
    pointer(false, cx);
    assert!(!shown(cx), "hides with the title bar buttons");

    // Focused by the keyboard (it is a tab stop), it stays while the
    // pointer is away.
    pointer(true, cx);
    assert!(shown(cx));
    cx.update(|window, cx| window.focus_next(cx));
    assert!(!editor_focused(&ws, cx), "the corner button has focus");
    pointer(false, cx);
    assert!(shown(cx), "kept while it has focus");
    // Space or Enter toggles the pill and keeps the keyboard on the button,
    // so it can be pressed again.
    let visible = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.format_bar_visible());
    press(cx, "space");
    assert!(visible(cx), "Space showed the pill");
    assert!(!editor_focused(&ws, cx), "focus stayed on the button");
    press(cx, "enter");
    assert!(!visible(cx), "Enter hid it again");
    assert!(shown(cx), "still focused, still shown");
    // A click shows the pill and gives typing back to the note.
    cx.update(|window, cx| window.click("format-bar-corner", cx));
    assert!(visible(cx));
    assert!(editor_focused(&ws, cx));
}

/// Presses and releases `key` (a key's click fires on release).
fn press(cx: &mut VisualTestContext, key: &str) {
    use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke};
    let keystroke = Keystroke::parse(key).unwrap();
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_click_on_the_hidden_corner_button_shows_the_pill_and_never_reaches_the_note(
    cx: &mut TestAppContext,
) {
    let long: String = (0..120).map(|i| format!("line {i}\n")).collect();
    let (_dir, _ids, ws, cx) = setup(cx, &[&long]);
    ws.update(cx, |ws, cx| ws.toggle_format_bar(cx));
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    editor.update(cx, |editor, cx| editor.set_selection(3, 7, cx));
    let (spot, editor_bounds) = cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(!ws.read(cx).chrome_visible(window), "pointer outside");
        (
            window.find("format-bar-corner").bounds().center(),
            window.find("editor").bounds(),
        )
    });
    assert!(
        editor_bounds.contains(&spot),
        "the note is under the button"
    );
    // The pointer comes back right onto the button and clicks before a
    // frame shows the chrome (no move in between).
    cx.simulate_click(spot, Default::default());
    assert!(ws.read_with(cx, |ws, _| ws.format_bar_visible()));
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selection()),
        (3, 7),
        "the click never reached the note"
    );
    assert!(editor_focused(&ws, cx));
    // It takes no room: the note's layout is the same with it hidden.
    ws.update(cx, |ws, cx| ws.toggle_format_bar(cx));
    let bounds = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("editor").bounds()
    });
    assert_eq!(bounds, editor_bounds);
}

#[gpui_kit::test]
fn two_clicks_in_place_on_the_corner_open_and_close_the_pill(cx: &mut TestAppContext) {
    use margin::format_bar::{CORNER_CENTER, PILL_RIGHT};
    let long: String = (0..120).map(|i| format!("line {i}\n")).collect();
    let (_dir, _ids, ws, cx) = setup(cx, &[&long]);
    let height = 440.;
    for width in [320., 900.] {
        cx.simulate_resize(gpui_kit::size(px(width), px(height)));
        let corner = point(px(width - CORNER_CENTER), px(height - CORNER_CENTER));
        for auto_size in [false, true] {
            if ws.read_with(cx, |ws, _| ws.auto_size()) != auto_size {
                ws.update_in(cx, |ws, window, cx| ws.toggle_auto_size(window, cx));
            }
            for collapsed in [false, true] {
                if ws.read_with(cx, |ws, _| ws.format_bar_collapsed()) != collapsed {
                    ws.update(cx, |ws, cx| ws.toggle_format_bar_collapsed(cx));
                }
                if ws.read_with(cx, |ws, _| ws.format_bar_visible()) {
                    ws.update(cx, |ws, cx| ws.toggle_format_bar(cx));
                }
                let case = format!("{width} pt, auto-size {auto_size}, collapsed {collapsed}");
                let editor = ws.read_with(cx, |ws, _| ws.current_editor());
                editor.update(cx, |editor, cx| editor.set_selection(30, 34, cx));
                cx.update(|window, cx| {
                    window.render_frame(cx);
                    window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(-200.))), cx);
                });
                let snapshot = |cx: &mut VisualTestContext| {
                    cx.update(|window, cx| {
                        window.render_frame(cx);
                        let editor = ws.read(cx).current_editor();
                        let editor = editor.read(cx);
                        (
                            window.find("editor").bounds(),
                            editor.scroll_offset(),
                            editor.selection(),
                            editor.offset_bounds(30),
                            margin::workspace::auto_height(editor.content_height().as_f32()),
                            window.viewport_size(),
                        )
                    })
                };
                // The button's one spot, whatever the pill's state.
                let spot = |cx: &mut VisualTestContext| {
                    cx.update(|window, cx| {
                        window.render_frame(cx);
                        window.find("format-bar-corner").bounds().center()
                    })
                };
                let before = snapshot(cx);
                assert!(before.1 > px(0.), "scrolled");
                assert_eq!(spot(cx), corner, "the T in the corner, {case}");

                // Two clicks at the same point, no move in between.
                cx.simulate_click(corner, Default::default());
                assert!(ws.read_with(cx, |ws, _| ws.format_bar_visible()), "{case}");
                assert_eq!(spot(cx), corner, "the × where the T was, {case}");
                let (pill, slot) = cx.update(|window, cx| {
                    window.render_frame(cx);
                    (
                        window.find("format-bar").bounds(),
                        window.find("format-bar-corner").bounds(),
                    )
                });
                assert_eq!(
                    pill.right(),
                    px(width - PILL_RIGHT),
                    "right-anchored, {case}"
                );
                assert_eq!(pill.center().y, corner.y, "{case}");
                assert!(
                    pill.left() + px(5.) <= slot.left() && slot.right() <= pill.right(),
                    "the × is the pill's last slot, {case}"
                );
                assert!(pill.left() >= px(12.), "the pill fits, {case}: {pill:?}");
                assert_eq!(snapshot(cx), before, "shown, {case}");
                assert!(editor_focused(&ws, cx), "{case}");

                cx.simulate_click(corner, Default::default());
                assert!(!ws.read_with(cx, |ws, _| ws.format_bar_visible()), "{case}");
                assert_eq!(spot(cx), corner, "{case}");
                assert_eq!(snapshot(cx), before, "hidden again, {case}");
                assert!(editor_focused(&ws, cx), "{case}");
            }
        }
    }
}

#[gpui_kit::test]
fn the_pill_never_moves_the_text_scroll_caret_or_window_height(cx: &mut TestAppContext) {
    let long: String = (0..120).map(|i| format!("line {i}\n")).collect();
    let (_dir, _ids, ws, cx) = setup(cx, &[&long]);
    for width in [320., 720.] {
        cx.simulate_resize(gpui_kit::size(px(width), px(440.)));
        for auto_size in [false, true] {
            if ws.read_with(cx, |ws, _| ws.auto_size()) != auto_size {
                ws.update_in(cx, |ws, window, cx| ws.toggle_auto_size(window, cx));
            }
            let editor = ws.read_with(cx, |ws, _| ws.current_editor());
            editor.update(cx, |editor, cx| editor.set_selection(30, 34, cx));
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(-200.))), cx);
            });
            let snapshot = |cx: &mut VisualTestContext| {
                cx.update(|window, cx| {
                    window.render_frame(cx);
                    let editor = ws.read(cx).current_editor();
                    let editor = editor.read(cx);
                    (
                        window.find("editor").bounds(),
                        editor.scroll_offset(),
                        editor.selection(),
                        editor.offset_bounds(30),
                        margin::workspace::auto_height(editor.content_height().as_f32()),
                    )
                })
            };
            let before = snapshot(cx);
            assert!(before.1 > px(0.), "scrolled");
            // Collapse and expand by click, hide and show by keys.
            cx.update(|window, cx| window.click("format-toggle", cx));
            assert_eq!(snapshot(cx), before, "collapsed at {width}");
            cx.update(|window, cx| window.click("format-toggle", cx));
            cx.simulate_keystrokes("cmd-shift-f");
            assert_eq!(snapshot(cx), before, "hidden at {width}");
            cx.simulate_keystrokes("cmd-shift-f");
            assert_eq!(snapshot(cx), before, "shown again at {width}");
        }
    }
}

#[gpui_kit::test]
fn opening_and_closing_popups_returns_typing_to_the_note(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["x"]);
    ws.update(cx, |ws, cx| {
        let editor = ws.current_editor();
        editor.update(cx, |editor, cx| editor.set_selection(1, 1, cx));
    });
    for i in 0..20 {
        let open = if i % 2 == 0 { "cmd-k" } else { "cmd-p" };
        cx.simulate_keystrokes(open);
        assert!(popup_open(&ws, cx), "open #{i}");
        popup_keys(&ws, cx, "escape");
        assert!(!popup_open(&ws, cx), "closed #{i}");
    }
    cx.simulate_input("y");
    let text = ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).text().to_owned());
    assert_eq!(text, "xy", "typing goes to the note");
    assert!(editor_focused(&ws, cx));
    assert_eq!(cx.windows().len(), 1, "no popup window is left behind");
}

#[gpui_kit::test]
fn a_click_on_the_note_closes_the_popup_and_goes_no_further(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["first line\nsecond line"]);
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    editor.update(cx, |editor, cx| editor.set_selection(0, 0, cx));
    cx.simulate_keystrokes("cmd-p");
    assert!(popup_open(&ws, cx));
    // On the second line, where a click would move the caret.
    let target = cx.update(|window, cx| {
        window.render_frame(cx);
        let line = editor.read(cx).offset_bounds(15).expect("laid out");
        let origin = window.find("editor").bounds().origin;
        line.center() - origin
    });
    cx.update(|window, cx| window.click_at("editor", target, cx));
    assert!(!popup_open(&ws, cx), "the click closed the popup");
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.selection()),
        (0, 0),
        "the click never reached the editor"
    );
    assert!(editor_focused(&ws, cx));
    // The next click is the note's.
    cx.update(|window, cx| window.click_at("editor", target, cx));
    assert_ne!(editor.read_with(cx, |editor, _| editor.selection()), (0, 0));
}

#[gpui_kit::test]
fn key_moving_to_the_popup_keeps_it_and_another_app_closes_it(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-k");
    let window = popup(&ws, cx);
    assert!(
        cx.cx
            .update_window(window, |_, window, _| window.is_window_active())
            .unwrap(),
        "the popup took key"
    );
    assert!(popup_open(&ws, cx), "the note resigning key kept the popup");

    // Key goes to another app: the popup closes.
    VisualTestContext::from_window(window, &cx.cx).deactivate_window();
    assert!(!popup_open(&ws, cx));
}

#[gpui_kit::test]
fn pill_menus_open_over_their_button_and_run_on_the_note(cx: &mut TestAppContext) {
    use margin::popup::Placement;
    let (_dir, _ids, ws, cx) = setup(cx, &["plain words"]);
    cx.simulate_resize(gpui_kit::size(px(320.), px(420.)));
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    let button = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("format-heading").bounds()
    });
    cx.update(|window, cx| window.click("format-heading", cx));
    let placement = ws.read_with(cx, |ws, _| ws.popup_placement());
    let Some(Placement::Around {
        button: [x, y, w, h],
    }) = placement
    else {
        panic!("a pill menu is open over its button: {placement:?}");
    };
    // From the note's bottom-right corner.
    assert_eq!(
        (px(x + 320.), px(y + 420.), px(w), px(h)),
        (
            button.origin.x,
            button.origin.y,
            button.size.width,
            button.size.height
        )
    );
    assert!(
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("format-menu").is_none()
        }),
        "not painted inside the note"
    );

    in_popup(&ws, cx, |window, cx| window.click("Heading 2", cx));
    assert!(!popup_open(&ws, cx), "picking a row closes the menu");
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.text().to_owned()),
        "## plain words"
    );
    assert!(editor_focused(&ws, cx));

    // Esc closes a menu without running anything.
    cx.update(|window, cx| window.click("format-list", cx));
    assert!(in_popup(&ws, cx, |window, _| window
        .try_find("Task List")
        .is_some()));
    popup_keys(&ws, cx, "escape");
    assert!(!popup_open(&ws, cx));
    // A press on the open menu's trigger closes it, it does not reopen it.
    cx.update(|window, cx| window.click("format-list", cx));
    assert!(popup_open(&ws, cx));
    cx.update(|window, cx| window.click("format-list", cx));
    assert!(!popup_open(&ws, cx));
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.text().to_owned()),
        "## plain words"
    );
}

fn open_menu(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<Menu> {
    cx.run_until_parked();
    ws.read_with(cx, |ws, cx| {
        ws.format_menu().map(|menu| menu.read(cx).menu())
    })
}

#[gpui_kit::test]
fn title_buttons_and_pill_menus_switch_popups_in_one_click(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["plain words"]);
    cx.simulate_resize(gpui_kit::size(px(320.), px(420.)));
    let click = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        });
        cx.run_until_parked();
    };
    let browser =
        |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.notes_browser().is_some());
    let actions =
        |cx: &mut VisualTestContext| ws.read_with(cx, |ws, _| ws.action_panel().is_some());

    // ⌘K open: the ⌘P button switches to the notes browser, and pressing
    // it again closes it.
    cx.simulate_keystrokes("cmd-k");
    click("switcher-button", cx);
    assert!(browser(cx) && !actions(cx), "one click switched panels");
    click("actions-button", cx);
    assert!(actions(cx) && !browser(cx));
    click("actions-button", cx);
    assert!(!popup_open(&ws, cx), "its own button closes it");

    // One pill menu to another in one click.
    click("format-heading", cx);
    assert_eq!(open_menu(&ws, cx), Some(Menu::Heading));
    click("format-list", cx);
    assert_eq!(open_menu(&ws, cx), Some(Menu::List));
    click("format-list", cx);
    assert!(!popup_open(&ws, cx));

    // Anywhere else on the note (the empty title bar included) only closes.
    cx.simulate_keystrokes("cmd-k");
    cx.update(|window, cx| window.render_frame(cx));
    cx.simulate_click(point(px(100.), px(10.)), Default::default());
    assert!(!popup_open(&ws, cx), "the bar's press closed the popup");
    assert_eq!(
        ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).text().to_owned()),
        "plain words"
    );
}

#[gpui_kit::test]
fn with_a_panel_open_pill_buttons_only_close_it_but_menu_buttons_switch(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["plain words"]);
    cx.simulate_resize(gpui_kit::size(px(480.), px(420.)));
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    editor.update(cx, |editor, cx| editor.set_selection(0, 5, cx));
    let click = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        });
        cx.run_until_parked();
    };
    let text =
        |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.text().to_owned());
    for (open, id) in [
        ("cmd-k", "format-link"),
        ("cmd-p", "format-code"),
        ("cmd-,", "format-quote"),
        ("cmd-k", "format-bar-corner"),
        ("cmd-,", "format-toggle"),
    ] {
        cx.simulate_keystrokes(open);
        cx.run_until_parked();
        assert!(popup_open(&ws, cx), "{open} opened");
        click(id, cx);
        assert!(!popup_open(&ws, cx), "{id} closed the {open} panel");
        assert_eq!(text(cx), "plain words", "{id} did nothing to the note");
        assert!(ws.read_with(cx, |ws, _| ws.format_bar_visible()), "{id}");
        assert!(!ws.read_with(cx, |ws, _| ws.format_bar_collapsed()), "{id}");
        assert!(editor_focused(&ws, cx), "{id}");
    }
    // The next press is the button's.
    click("format-code", cx);
    assert_eq!(text(cx), "`plain` words");

    // Menu buttons switch to their menu in one press.
    cx.simulate_keystrokes("cmd-k");
    click("format-heading", cx);
    assert_eq!(open_menu(&ws, cx), Some(Menu::Heading));
    assert!(ws.read_with(cx, |ws, _| ws.action_panel().is_none()));
}

#[gpui_kit::test]
fn a_pill_menu_stays_over_its_button_when_the_note_resizes(cx: &mut TestAppContext) {
    use margin::popup::Placement;
    let (_dir, _ids, ws, cx) = setup(cx, &["plain words"]);
    cx.simulate_resize(gpui_kit::size(px(320.), px(420.)));
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("format-heading", cx);
    });
    assert_eq!(open_menu(&ws, cx), Some(Menu::Heading));
    // Wider and taller (auto-size grows the note downwards): the button
    // moves with the corner, and the menu with it.
    for (width, height) in [(480., 420.), (900., 600.), (320., 300.)] {
        cx.simulate_resize(gpui_kit::size(px(width), px(height)));
        assert_eq!(open_menu(&ws, cx), Some(Menu::Heading), "{width}×{height}");
        let Some(Placement::Around {
            button: [x, y, w, h],
        }) = ws.read_with(cx, |ws, _| ws.popup_placement())
        else {
            panic!("a pill menu is open");
        };
        let button = cx.update(|window, cx| {
            window.render_frame(cx);
            window.find("format-heading").bounds()
        });
        assert_eq!(
            (px(x + width), px(y + height), px(w), px(h)),
            (
                button.origin.x,
                button.origin.y,
                button.size.width,
                button.size.height
            ),
            "over its button at {width}×{height}"
        );
    }
    popup_keys(&ws, cx, "escape");
    assert!(!popup_open(&ws, cx));

    // A panel below the bar only follows the note.
    cx.simulate_keystrokes("cmd-k");
    cx.simulate_resize(gpui_kit::size(px(360.), px(500.)));
    assert!(popup_open(&ws, cx));
}

#[gpui_kit::test]
fn the_pill_hides_from_anywhere_on_its_x_even_with_a_menu_open(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["plain words"]);
    cx.simulate_resize(gpui_kit::size(px(320.), px(420.)));
    let size = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("format-bar-corner").bounds().size
    });
    let (w, h) = (size.width.as_f32(), size.height.as_f32());
    for (i, (x, y)) in [
        (1., 1.),
        (w - 1., 1.),
        (1., h - 1.),
        (w - 1., h - 1.),
        (w / 2., h / 2.),
    ]
    .into_iter()
    .enumerate()
    {
        // Every other time with a pill menu open.
        if i % 2 == 1 {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.click("format-heading", cx);
            });
            assert!(popup_open(&ws, cx));
        }
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click_at("format-bar-corner", point(px(x), px(y)), cx);
        });
        assert!(
            !ws.read_with(cx, |ws, _| ws.format_bar_visible()),
            "a click at ({x}, {y}) hid the pill"
        );
        assert!(!popup_open(&ws, cx), "and closed the menu");
        ws.update(cx, |ws, cx| ws.toggle_format_bar(cx));
    }
}

#[gpui_kit::test]
fn text_scrolls_under_the_bar_and_rests_clear_of_the_pill(cx: &mut TestAppContext) {
    let long: String = (0..120).map(|i| format!("line {i}\n")).collect();
    let (_dir, _ids, ws, cx) = setup(cx, &[&long]);
    cx.simulate_resize(gpui_kit::size(px(396.), px(452.)));
    let editor = ws.read_with(cx, |ws, _| ws.current_editor());
    let scroll = |dy: f32, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.scroll("editor", ScrollDelta::Pixels(point(px(0.), px(dy))), cx);
            window.render_frame(cx);
        })
    };
    let bar = px(margin::theme::TITLE_BAR_HEIGHT);
    // Mid-note: a line sits under the title bar, inside the window.
    scroll(-300., cx);
    let under_bar = editor.read_with(cx, |editor, _| {
        (0..long.len()).step_by(7).any(|offset| {
            let line = editor.offset_bounds(offset).unwrap();
            line.top() >= px(0.) && line.bottom() <= bar
        })
    });
    assert!(under_bar, "text scrolls under the bar, it is not cut at it");
    // At the end, the last line shows fully, above the pill.
    scroll(-90000., cx);
    let last = editor.read_with(cx, |editor, _| editor.offset_bounds(long.len()).unwrap());
    let bottom = px(452. - margin::format_bar::PILL_CLEARANCE);
    assert!(last.bottom() <= bottom, "{last:?}");
}

#[gpui_kit::test]
fn the_corner_button_shows_the_hidden_pill_and_the_pill_hides_itself(cx: &mut TestAppContext) {
    init(cx);
    let dir = TempDir::new().unwrap();
    let settings_file = dir.path().join("settings.json");
    let (ws, mut vcx) = open_with_settings(cx, &dir, &settings_file);
    let vcx = &mut vcx;
    let shown = |id: &'static str, vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
    };
    let disk = |path: &std::path::Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    assert!(shown("format-bar", vcx));
    assert!(shown("format-bar-corner", vcx), "the pill's ×");

    vcx.update(|window, cx| window.click("format-bar-corner", cx));
    assert!(!ws.read_with(vcx, |ws, _| ws.format_bar_visible()));
    assert!(!shown("format-bar", vcx));
    assert!(shown("format-bar-corner", vcx), "the T");
    assert_eq!(disk(&settings_file)["show_format_bar"], false);

    vcx.update(|window, cx| window.click("format-bar-corner", cx));
    assert!(ws.read_with(vcx, |ws, _| ws.format_bar_visible()));
    assert!(shown("format-bar", vcx));
    assert_eq!(disk(&settings_file)["show_format_bar"], true);
}

#[gpui_kit::test]
fn the_word_count_shows_with_room_and_never_pushes_the_pill_out(cx: &mut TestAppContext) {
    let words = vec!["word"; 12_345].join(" ");
    let (_dir, _ids, ws, cx) = setup(cx, &[&words]);
    let shown = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
    };
    let inside = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let viewport = window.viewport_size();
            let pill = window.find("format-bar").bounds();
            pill.left() >= px(12.) && pill.right() <= viewport.width
        })
    };

    let threshold = margin::format_bar::WORD_COUNT_MIN_WINDOW_WIDTH;
    cx.simulate_resize(gpui_kit::size(px(threshold), px(420.)));
    assert!(shown("format-word-count", cx));
    assert!(inside(cx), "the pill and a five-digit count fit");

    // At the minimum width the buttons keep the room.
    cx.simulate_resize(gpui_kit::size(px(320.), px(420.)));
    assert!(!shown("format-word-count", cx));
    assert!(shown("format-list", cx) && inside(cx));

    // Collapsed, the pill is short: the count comes back.
    cx.update(|window, cx| window.click("format-toggle", cx));
    assert!(shown("format-word-count", cx) && inside(cx));

    // Hidden with the pill; back with it.
    ws.update(cx, |ws, cx| ws.toggle_format_bar(cx));
    assert!(!shown("format-word-count", cx));
    ws.update(cx, |ws, cx| ws.toggle_format_bar(cx));
    assert!(shown("format-word-count", cx));
}

/// The notes browser's window height, after AppKit would have applied the
/// frame the workspace asked for (the test window only records it).
fn browser_height(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> f32 {
    let window = popup(ws, cx);
    let size = cx
        .cx
        .update_window(window, |_, window, _| window.bounds().size)
        .unwrap();
    cx.cx.simulate_window_resize(window, size);
    cx.run_until_parked();
    size.height.as_f32()
}

/// Whether entry `ix` of the browser's list lies fully inside the window
/// (not scrolled away or cut off).
fn browser_entry_visible(ws: &Entity<Workspace>, cx: &mut VisualTestContext, ix: usize) -> bool {
    in_popup(ws, cx, |window, _| {
        let row = window.find(("picker-row", ix)).bounds();
        let list = window.find("picker-list").bounds();
        row.top() >= list.top() && row.bottom() <= list.bottom()
    })
}

fn browser_selected(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<NoteId> {
    let browser = ws
        .read_with(cx, |ws, _| ws.notes_browser().cloned())
        .expect("browser open");
    browser.read_with(cx, |p, _| {
        p.selected_row().map(|r| p.delegate.item(r).id.clone())
    })
}

fn browser_focused(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let browser = ws
        .read_with(cx, |ws, _| ws.notes_browser().cloned())
        .expect("browser open");
    in_popup(ws, cx, |window, cx| {
        browser.read(cx).focus_handle(cx).is_focused(window)
    })
}

#[gpui_kit::test]
fn the_notes_browser_is_as_tall_as_its_list(cx: &mut TestAppContext) {
    use margin::theme::{
        BROWSER_SIZE, NOTE_ROW_HEIGHT as ROW, POPOVER_FIELD_HEIGHT as FIELD,
        POPOVER_HEADER_HEIGHT as HEADER, POPOVER_ROW_HEIGHT, POPOVER_ROW_INSET as INSET,
    };
    let (_dir, ids, ws, cx) = setup(cx, &["# Groceries", "# Taxes 2026", "# Trip"]);
    // One pinned note and two others.
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_keystrokes("cmd-p");
    let full = FIELD + 2. * INSET + 2. * HEADER + 3. * ROW;
    assert_eq!(browser_height(&ws, cx), full);
    let width = in_popup(&ws, cx, |window, _| window.bounds().size.width);
    assert_eq!(width, px(BROWSER_SIZE.0), "the width is unchanged");
    // No blank space: the last row ends one list inset above the bottom.
    let (last, height) = in_popup(&ws, cx, |window, _| {
        (
            window.find(("picker-row", 4usize)).bounds().bottom(),
            window.viewport_size().height,
        )
    });
    assert_eq!(last + px(INSET), height);

    // Shrinks while typing, to the compact "no results" state, and grows
    // back when the query is cleared; focus and keys survive each resize.
    popup_input(&ws, cx, "taxes");
    assert_eq!(browser_height(&ws, cx), FIELD + 2. * INSET + ROW);
    assert_eq!(browser_selected(&ws, cx), Some(ids[1].clone()));
    popup_input(&ws, cx, "zzzz");
    assert_eq!(browser_height(&ws, cx), FIELD + 2. * POPOVER_ROW_HEIGHT);
    popup_keys(&ws, cx, "ctrl-u");
    assert_eq!(browser_height(&ws, cx), full);
    assert!(browser_focused(&ws, cx));

    // Unpinning drops the "Pinned" header; the selection follows the note.
    popup_keys(&ws, cx, "down");
    assert_eq!(browser_selected(&ws, cx), Some(ids[1].clone()));
    popup_keys(&ws, cx, "up cmd-shift-p");
    assert!(!ws.read_with(cx, |ws, _| ws.is_pinned(&ids[0])));
    assert_eq!(
        browser_height(&ws, cx),
        FIELD + 2. * INSET + HEADER + 3. * ROW
    );
    assert_eq!(browser_selected(&ws, cx), Some(ids[0].clone()));
    assert!(browser_focused(&ws, cx));
    // Pinning another one brings it back.
    popup_keys(&ws, cx, "down cmd-shift-p");
    assert_eq!(browser_height(&ws, cx), full);
    assert_eq!(browser_selected(&ws, cx), Some(ids[1].clone()));

    // A delete shrinks it; the keyboard still drives the list.
    popup_keys(&ws, cx, "cmd-backspace");
    assert_eq!(
        browser_height(&ws, cx),
        FIELD + 2. * INSET + HEADER + 2. * ROW
    );
    assert!(browser_focused(&ws, cx));
    popup_keys(&ws, cx, "down");
    assert!(browser_selected(&ws, cx).is_some());
    popup_keys(&ws, cx, "escape");
    assert!(!popup_open(&ws, cx));
}

#[gpui_kit::test]
fn a_long_notes_browser_stops_at_its_cap_and_scrolls_to_the_last_note(cx: &mut TestAppContext) {
    use margin::theme::BROWSER_SIZE;
    let texts: Vec<String> = (0..14).map(|i| format!("# Note {i}")).collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let (_dir, ids, ws, cx) = setup(cx, &texts);
    cx.simulate_keystrokes("cmd-p");
    assert_eq!(browser_height(&ws, cx), BROWSER_SIZE.1);
    // Entry 0 is the "Notes" header; the last note is entry 14.
    assert!(!browser_entry_visible(&ws, cx, 14), "the list overflows");

    // The keyboard reaches the last note and scrolls it into view.
    popup_keys(&ws, cx, &["down"; 13].join(" "));
    assert_eq!(browser_selected(&ws, cx), Some(ids[13].clone()));
    assert!(browser_entry_visible(&ws, cx, 14));

    // So does the wheel, from the top.
    popup_input(&ws, cx, "n");
    popup_keys(&ws, cx, "ctrl-u");
    assert!(!browser_entry_visible(&ws, cx, 14));
    in_popup(&ws, cx, |window, cx| {
        window.scroll(
            "picker-list",
            ScrollDelta::Pixels(point(px(0.), px(-2000.))),
            cx,
        )
    });
    assert!(browser_entry_visible(&ws, cx, 14));
    assert_eq!(browser_height(&ws, cx), BROWSER_SIZE.1);

    // A query with no hits shrinks the capped panel.
    popup_input(&ws, cx, "zzzz");
    assert!(browser_height(&ws, cx) < BROWSER_SIZE.1);
}
