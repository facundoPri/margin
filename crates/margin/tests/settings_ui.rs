//! Settings: the sheet (⌘,), the live global hotkey and switching the
//! notes folder, against temp dirs.
//!
//! Tests that open the sheet render the theme swatches, so they need the
//! themes slice (`builtin_themes`, `Knob::meta`, `theme::set_active`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use global_hotkey::hotkey::HotKey;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext};
use margin::appearance::System;
use margin::hotkey::{self, HotkeyError, Registrar};
use margin::material::{ColorRole, Hsl, format_hex, parse_hex};
use margin::settings::{AccentSource, Appearance, Slot};
use margin::settings_view::{FolderSwitch, SettingsEvent, SettingsView};
use margin::workspace::{Workspace, WorkspaceOptions};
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

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        margin::editor::init(cx);
        margin::workspace::init(cx);
    });
}

/// A workspace over `<tmp>/a` holding `texts`, persisting settings to
/// `<tmp>/settings.json`.
fn setup<'a>(
    cx: &'a mut TestAppContext,
    texts: &[&str],
) -> (
    TempDir,
    Vec<NoteId>,
    Entity<Workspace>,
    &'a mut VisualTestContext,
) {
    init(cx);
    let dir = TempDir::new().unwrap();
    let mut store = Store::open(dir.path().join("a")).unwrap();
    let mut ids: Vec<NoteId> = Vec::new();
    for text in texts {
        ids.push(store.create(ids.last(), text).unwrap());
    }
    let settings_file = dir.path().join("settings.json");
    std::fs::write(&settings_file, r#"{"font_size": 14, "future": true}"#).unwrap();
    let options = WorkspaceOptions {
        settings_file: Some(settings_file),
        ..WorkspaceOptions::ephemeral()
    };
    let (ws, vcx) =
        cx.add_window_view(|window, cx| Workspace::with_store(store, calc(), options, window, cx));
    (dir, ids, ws, vcx)
}

fn disk_settings(dir: &TempDir) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(dir.path().join("settings.json")).unwrap())
        .unwrap()
}

fn titles(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |ws, _| {
        ws.notes().iter().map(|meta| meta.title.clone()).collect()
    })
}

fn current_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |ws, cx| ws.current_editor().read(cx).text().to_owned())
}

fn editor_focused(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.update_in(cx, |ws, window, cx| {
        ws.current_editor()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    })
}

fn switch(
    ws: &Entity<Workspace>,
    to: &std::path::Path,
    mode: FolderSwitch,
    cx: &mut VisualTestContext,
) -> Result<String, String> {
    ws.update_in(cx, |ws, window, cx| {
        ws.switch_notes_dir(to.to_path_buf(), mode, window, cx)
    })
}

// ---- Notes folder ------------------------------------------------------------

#[gpui_kit::test]
fn just_use_lists_the_new_folder_and_leaves_the_old_one_alone(cx: &mut TestAppContext) {
    let (dir, ids, ws, cx) = setup(cx, &["# Old one", "# Old two"]);
    let b = dir.path().join("b");
    let mut other = Store::open(&b).unwrap();
    other.create(None, "# Elsewhere").unwrap();
    // An unsaved edit is written to the old folder before switching.
    cx.simulate_input("!");
    let old_files = |dir: &TempDir| {
        let mut names: Vec<_> = std::fs::read_dir(dir.path().join("a"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = old_files(&dir);

    switch(&ws, &b, FolderSwitch::Use, cx).unwrap();

    assert_eq!(titles(&ws, cx), ["Elsewhere"]);
    assert_eq!(current_text(&ws, cx), "# Elsewhere");
    assert!(editor_focused(&ws, cx));
    assert_eq!(ws.read_with(cx, |ws, _| ws.store().dir().to_path_buf()), b);
    assert_eq!(old_files(&dir), before, "nothing moved");
    let saved =
        std::fs::read_to_string(dir.path().join("a").join(format!("{}.md", ids[0].0))).unwrap();
    assert_eq!(saved, "!# Old one", "the edit was saved first");
    let disk = disk_settings(&dir);
    assert_eq!(disk["notes_dir"], b.to_str().unwrap());
    assert_eq!(disk["future"], true, "other fields untouched");
    assert_eq!(disk["font_size"], 14);
}

#[gpui_kit::test]
fn an_empty_folder_gets_a_first_note(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# Old"]);
    let empty = dir.path().join("empty");
    switch(&ws, &empty, FolderSwitch::Use, cx).unwrap();
    assert_eq!(ws.read_with(cx, |ws, _| ws.notes().len()), 1);
    assert_eq!(current_text(&ws, cx), "");
    assert_eq!(Store::open(&empty).unwrap().list().unwrap().len(), 1);
}

#[gpui_kit::test]
fn move_brings_the_notes_and_keeps_the_current_one(cx: &mut TestAppContext) {
    let (dir, ids, ws, cx) = setup(cx, &["# One", "# Two"]);
    cx.simulate_keystrokes("cmd-]");
    let b = dir.path().join("b");
    let status = switch(&ws, &b, FolderSwitch::Move, cx).unwrap();
    assert_eq!(status, "Moved 2 notes.");
    assert_eq!(titles(&ws, cx), ["One", "Two"]);
    assert_eq!(ws.read_with(cx, |ws, _| ws.current_note().clone()), ids[1]);
    assert!(
        Store::open(dir.path().join("a"))
            .unwrap()
            .list()
            .unwrap()
            .is_empty(),
        "the originals are gone"
    );
    // Editing after the switch writes into the new folder.
    cx.simulate_input("x");
    ws.update(cx, |ws, cx| ws.save_dirty(cx));
    assert_eq!(
        std::fs::read_to_string(b.join(format!("{}.md", ids[1].0))).unwrap(),
        "x# Two"
    );
}

#[gpui_kit::test]
fn a_failed_move_changes_nothing(cx: &mut TestAppContext) {
    let (dir, ids, ws, cx) = setup(cx, &["# One"]);
    let a = dir.path().join("a");
    let err = switch(&ws, &a, FolderSwitch::Move, cx).unwrap_err();
    assert!(err.starts_with("Couldn’t move the notes"), "{err}");
    assert_eq!(ws.read_with(cx, |ws, _| ws.store().dir().to_path_buf()), a);
    assert_eq!(ws.read_with(cx, |ws, _| ws.current_note().clone()), ids[0]);
    assert!(disk_settings(&dir).get("notes_dir").is_none());
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_edit_that_cannot_be_saved_blocks_the_switch(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;

    let (dir, ids, ws, cx) = setup(cx, &["# One"]);
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    cx.simulate_input("!");
    // The old folder went read-only: the edit cannot be written there.
    std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o555)).unwrap();
    let use_it = switch(&ws, &b, FolderSwitch::Use, cx);
    let move_them = switch(&ws, &b, FolderSwitch::Move, cx);
    std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o755)).unwrap();

    for result in [use_it, move_them] {
        let err = result.unwrap_err();
        assert!(err.starts_with("Couldn’t save your notes"), "{err}");
    }
    assert_eq!(ws.read_with(cx, |ws, _| ws.store().dir().to_path_buf()), a);
    assert_eq!(ws.read_with(cx, |ws, _| ws.current_note().clone()), ids[0]);
    assert_eq!(current_text(&ws, cx), "!# One", "the edit is still there");
    assert!(!b.exists() || Store::open(&b).unwrap().list().unwrap().is_empty());
    assert!(disk_settings(&dir).get("notes_dir").is_none());
    // Writable again: the next save lands.
    ws.update(cx, |ws, cx| ws.save_dirty(cx));
    assert_eq!(
        std::fs::read_to_string(a.join(format!("{}.md", ids[0].0))).unwrap(),
        "!# One"
    );
}

#[gpui_kit::test]
fn a_move_whose_folder_cannot_be_remembered_keeps_the_originals(cx: &mut TestAppContext) {
    let (dir, ids, ws, cx) = setup(cx, &["# One", "# Two"]);
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    let settings_file = dir.path().join("settings.json");
    std::fs::write(&settings_file, "{ broken").unwrap();

    let err = switch(&ws, &b, FolderSwitch::Move, cx).unwrap_err();
    assert!(err.starts_with("Couldn’t remember the folder"), "{err}");
    assert_eq!(std::fs::read_to_string(&settings_file).unwrap(), "{ broken");
    assert_eq!(
        Store::open(&a).unwrap().list().unwrap().len(),
        2,
        "originals kept"
    );
    assert!(
        Store::open(&b).unwrap().list().unwrap().is_empty(),
        "the copies were removed"
    );
    assert_eq!(ws.read_with(cx, |ws, _| ws.store().dir().to_path_buf()), a);
    assert_eq!(titles(&ws, cx), ["One", "Two"]);

    // Fixed: the same move goes through.
    std::fs::write(&settings_file, "{}").unwrap();
    switch(&ws, &b, FolderSwitch::Move, cx).unwrap();
    assert_eq!(disk_settings(&dir)["notes_dir"], b.to_str().unwrap());
    assert!(Store::open(&a).unwrap().list().unwrap().is_empty());
    assert_eq!(ws.read_with(cx, |ws, _| ws.current_note().clone()), ids[0]);
}

// ---- Global hotkey ---------------------------------------------------------------

/// Registers anything but the chords in `taken`, logging calls.
#[derive(Clone, Default)]
struct FakeRegistrar {
    log: Rc<RefCell<Vec<String>>>,
    taken: Vec<HotKey>,
}

impl Registrar for FakeRegistrar {
    fn register(&mut self, hotkey: HotKey) -> anyhow::Result<()> {
        if self.taken.contains(&hotkey) {
            anyhow::bail!("taken");
        }
        self.log
            .borrow_mut()
            .push(format!("+{}", hotkey::canonical(hotkey)));
        Ok(())
    }
    fn unregister(&mut self, hotkey: HotKey) -> anyhow::Result<()> {
        self.log
            .borrow_mut()
            .push(format!("-{}", hotkey::canonical(hotkey)));
        Ok(())
    }
}

fn install_fake(cx: &mut TestAppContext, taken: &[&str]) -> Rc<RefCell<Vec<String>>> {
    let fake = FakeRegistrar {
        taken: taken.iter().map(|s| hotkey::parse(s).unwrap()).collect(),
        ..Default::default()
    };
    let log = fake.log.clone();
    cx.update(|cx| {
        hotkey::install_with(Box::new(fake), cx);
        hotkey::change("ctrl+cmd+KeyN", cx).unwrap();
    });
    log.borrow_mut().clear();
    log
}

#[gpui_kit::test]
fn changing_the_hotkey_swaps_the_registration_live(cx: &mut TestAppContext) {
    init(cx);
    let log = install_fake(cx, &["ctrl+alt+KeyT"]);
    cx.update(|cx| {
        assert_eq!(hotkey::change("option+space", cx), Ok("alt+Space".into()));
        assert_eq!(hotkey::current(cx).as_deref(), Some("alt+Space"));
        assert_eq!(*log.borrow(), ["+alt+Space", "-ctrl+cmd+KeyN"]);
        log.borrow_mut().clear();

        // Margin's own bindings, system chords and failed registrations
        // keep the old hotkey.
        assert_eq!(
            hotkey::change("cmd+KeyK", cx),
            Err(HotkeyError::UsedByMargin("⌘K".into()))
        );
        assert_eq!(
            hotkey::change("cmd+Space", cx),
            Err(HotkeyError::UsedBySystem("⌘Space".into()))
        );
        assert!(matches!(
            hotkey::change("ctrl+alt+KeyT", cx),
            Err(HotkeyError::Unavailable(_))
        ));
        assert_eq!(hotkey::current(cx).as_deref(), Some("alt+Space"));
        assert!(log.borrow().is_empty());
    });
}

#[gpui_kit::test]
fn without_a_registrar_changes_fail_cleanly(cx: &mut TestAppContext) {
    init(cx);
    cx.update(|cx| {
        assert!(matches!(
            hotkey::change("alt+Space", cx),
            Err(HotkeyError::Unavailable(_))
        ));
        assert_eq!(hotkey::current(cx), None);
    });
}

// ---- The panel -------------------------------------------------------------------

fn panel_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.read_with(cx, |ws, _| ws.settings_panel().is_some())
}

/// Opens Settings with ⌘, and returns its view and a context on its own
/// window (keys typed there reach the panel).
fn open_panel(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (Entity<SettingsView>, VisualTestContext) {
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    let (panel, window) = ws.read_with(cx, |ws, _| {
        (
            ws.settings_panel().cloned().expect("Settings is open"),
            ws.popup_window().expect("Settings has its own window"),
        )
    });
    let pcx = VisualTestContext::from_window(window, cx);
    pcx.run_until_parked();
    (panel, pcx)
}

fn disk_text(dir: &TempDir) -> String {
    std::fs::read_to_string(dir.path().join("settings.json")).unwrap()
}

fn settle(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
}

const LIGHT: System = System {
    dark: false,
    accent: None,
    reduce_transparency: false,
};
const DARK: System = System {
    dark: true,
    ..LIGHT
};

#[gpui_kit::test]
fn cmd_comma_opens_settings_and_escape_returns_to_the_note(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (_panel, mut pcx) = open_panel(&ws, cx);
    assert!(panel_open(&ws, cx));
    pcx.simulate_input("typed");
    assert_eq!(
        current_text(&ws, cx),
        "# A",
        "typing never reaches the note"
    );
    pcx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!panel_open(&ws, cx));
    assert!(editor_focused(&ws, cx));
    // The action panel's row opens it too, and ⌘, in the panel closes it.
    cx.simulate_keystrokes("cmd-k");
    cx.run_until_parked();
    let window = ws.read_with(cx, |ws, _| ws.popup_window()).unwrap();
    let mut actions = VisualTestContext::from_window(window, cx);
    actions.simulate_input("settings");
    actions.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(panel_open(&ws, cx));
    let window = ws.read_with(cx, |ws, _| ws.popup_window()).unwrap();
    VisualTestContext::from_window(window, cx).simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    assert!(!panel_open(&ws, cx), "⌘, toggles");
}

#[gpui_kit::test]
fn tab_and_enter_drive_the_controls(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, mut pcx) = open_panel(&ws, cx);
    // Close, then System, Light: Enter (key down and up) chooses the
    // focused segment.
    let press = |pcx: &mut VisualTestContext, key: &str| {
        pcx.update(|window, cx| window.press(key, cx));
        pcx.run_until_parked();
    };
    for key in ["tab", "tab", "tab", "enter"] {
        press(&mut pcx, key);
    }
    assert_eq!(
        panel.read_with(cx, |v, _| v.look().appearance),
        Appearance::Light
    );
    // Shift-Tab walks back: System.
    press(&mut pcx, "shift-tab");
    press(&mut pcx, "enter");
    assert_eq!(
        panel.read_with(cx, |v, _| v.look().appearance),
        Appearance::System
    );
    // Tab reaches the hex fields of a custom theme too.
    panel.update(cx, |view, cx| view.new_theme(cx));
    pcx.run_until_parked();
    let field = panel
        .read_with(cx, |v, _| v.hex_field(ColorRole::Material))
        .unwrap();
    let mut reached = false;
    for _ in 0..80 {
        pcx.simulate_keystrokes("tab");
        if pcx.update(|window, cx| field.focus_handle(cx).is_focused(window)) {
            reached = true;
            break;
        }
    }
    assert!(reached, "the background's hex field is a tab stop");
}

#[gpui_kit::test]
fn recording_a_shortcut_registers_and_saves_it(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let log = install_fake(cx, &[]);
    let (panel, mut pcx) = open_panel(&ws, cx);
    panel.update_in(&mut pcx, |view, window, cx| {
        view.start_recording(window, cx)
    });

    // A Margin chord is refused and does not run (no new note).
    pcx.simulate_keystrokes("cmd-n");
    assert_eq!(ws.read_with(cx, |ws, _| ws.notes().len()), 1);
    let (recording, error) = panel.read_with(cx, |v, _| {
        (v.is_recording(), v.hotkey_error().map(str::to_owned))
    });
    assert!(recording, "still recording after a refused chord");
    assert_eq!(error.as_deref(), Some("⌘N is already a Margin shortcut."));
    pcx.simulate_keystrokes("j");
    assert_eq!(
        panel
            .read_with(cx, |v, _| v.hotkey_error().map(str::to_owned))
            .as_deref(),
        Some("Use ⌘, ⌃ or ⌥ with a key.")
    );

    pcx.simulate_keystrokes("ctrl-alt-m");
    assert!(!panel.read_with(cx, |v, _| v.is_recording()));
    assert_eq!(
        panel.read_with(cx, |v, _| v.hotkey().to_owned()),
        "ctrl+alt+KeyM"
    );
    assert_eq!(*log.borrow(), ["+ctrl+alt+KeyM", "-ctrl+cmd+KeyN"]);
    assert_eq!(disk_settings(&dir)["hotkey"], "ctrl+alt+KeyM");
    assert!(panel_open(&ws, cx), "the panel stays open");

    // Esc cancels a recording without closing the panel.
    panel.update_in(&mut pcx, |view, window, cx| {
        view.start_recording(window, cx)
    });
    pcx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!panel.read_with(cx, |v, _| v.is_recording()));
    assert!(panel_open(&ws, cx));
    assert_eq!(disk_settings(&dir)["hotkey"], "ctrl+alt+KeyM");
}

#[gpui_kit::test]
fn themes_apply_and_persist(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, _pcx) = open_panel(&ws, cx);
    // macOS is dark (the test default): the dark slot is edited.
    assert_eq!(panel.read_with(cx, |v, _| v.slot()), Slot::Dark);

    panel.update(cx, |view, cx| view.select_theme("Nord", cx));
    assert_eq!(margin::theme::active_spec().name, "Nord");
    assert_eq!(disk_settings(&dir)["dark_theme"], "Nord");
    assert!(
        disk_settings(&dir).get("theme").is_none(),
        "the pre-v0.5 key is never written"
    );

    // New theme: a copy of the edited one, in its slot, saved.
    panel.update(cx, |view, cx| view.new_theme(cx));
    assert_eq!(
        panel.read_with(cx, |v, _| v.edited_theme().to_owned()),
        "Nord copy"
    );
    assert_eq!(disk_settings(&dir)["dark_theme"], "Nord copy");
    assert_eq!(disk_settings(&dir)["custom_themes"][0]["name"], "Nord copy");

    // Color edits preview live and are saved once they settle.
    panel.update(cx, |view, cx| {
        view.set_color(ColorRole::Material, Hsl(42., 20., 15.), cx)
    });
    assert_eq!(margin::theme::active_spec().hue, 42.);
    assert_ne!(disk_settings(&dir)["custom_themes"][0]["hue"], 42.0);
    settle(cx);
    assert_eq!(disk_settings(&dir)["custom_themes"][0]["hue"], 42.0);

    // Rename (the slot follows), then delete: the slot's default returns.
    panel.update_in(cx, |view, window, cx| {
        view.rename_edited("Dusk", window, cx)
    });
    assert_eq!(disk_settings(&dir)["custom_themes"][0]["name"], "Dusk");
    assert_eq!(disk_settings(&dir)["dark_theme"], "Dusk");
    panel.update(cx, |view, cx| view.delete_theme("Dusk", cx));
    assert_eq!(disk_settings(&dir)["custom_themes"], serde_json::json!([]));
    assert_eq!(disk_settings(&dir)["dark_theme"], "Margin");
    assert_eq!(margin::theme::active_spec().name, "Margin");
}

#[gpui_kit::test]
fn appearance_round_trips_and_reopens_the_same_after_a_restart(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, _pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| {
        view.set_slot(Slot::Light, cx);
        view.select_theme("Paper", cx);
        view.set_slot(Slot::Dark, cx);
        view.select_theme("Dracula", cx);
    });
    assert_eq!(
        margin::theme::active_spec().name,
        "Dracula",
        "System, macOS dark"
    );
    for (value, name, shown) in [
        (Appearance::Light, "Light", "Paper"),
        (Appearance::Dark, "Dark", "Dracula"),
        (Appearance::System, "System", "Dracula"),
    ] {
        panel.update(cx, |view, cx| view.set_appearance(value, cx));
        assert_eq!(disk_settings(&dir)["appearance"], name);
        assert_eq!(margin::theme::active_spec().name, shown, "{name}");
    }
    panel.update(cx, |view, cx| {
        view.set_appearance(Appearance::Light, cx);
        view.set_accent_source(AccentSource::System, cx);
    });
    let look = panel.read_with(cx, |v, _| v.look().clone());
    assert_eq!(
        disk_settings(&dir)["light_theme"],
        "Paper",
        "{}",
        disk_text(&dir)
    );

    // A fresh start from the same file opens Settings on the same values.
    let settings_file = dir.path().join("settings.json");
    let options = WorkspaceOptions {
        settings: margin::settings::Settings::load_from(&settings_file),
        settings_file: Some(settings_file),
        ..WorkspaceOptions::ephemeral()
    };
    assert_eq!(options.settings.look(), look);
    let store = Store::open(dir.path().join("a")).unwrap();
    let (ws2, cx2) =
        cx.add_window_view(|window, cx| Workspace::with_store(store, calc(), options, window, cx));
    let (panel2, _pcx2) = open_panel(&ws2, cx2);
    assert_eq!(panel2.read_with(cx2, |v, _| v.look().clone()), look);
    assert_eq!(panel2.read_with(cx2, |v, _| v.slot()), Slot::Light);
}

#[gpui_kit::test]
fn a_system_flip_re_resolves_live_without_touching_settings(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, _pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| {
        view.set_slot(Slot::Light, cx);
        view.select_theme("Catppuccin Latte", cx);
        view.set_slot(Slot::Dark, cx);
        view.select_theme("Catppuccin Mocha", cx);
    });
    let before = disk_text(&dir);
    assert_eq!(margin::theme::active_spec().name, "Catppuccin Mocha");
    cx.update(|_, cx| margin::appearance::set_system(LIGHT, cx));
    cx.run_until_parked();
    assert_eq!(margin::theme::active_spec().name, "Catppuccin Latte");
    assert!(!margin::theme::is_dark(), "the palette follows");
    cx.update(|_, cx| margin::appearance::set_system(DARK, cx));
    cx.run_until_parked();
    assert_eq!(margin::theme::active_spec().name, "Catppuccin Mocha");
    assert_eq!(disk_text(&dir), before, "settings.json untouched");

    // Pinned: the system no longer matters.
    panel.update(cx, |view, cx| view.set_appearance(Appearance::Dark, cx));
    cx.update(|_, cx| margin::appearance::set_system(LIGHT, cx));
    assert_eq!(margin::theme::active_spec().name, "Catppuccin Mocha");

    // Reduce Transparency: everything opaque, live, nothing saved.
    let before = disk_text(&dir);
    cx.update(|_, cx| {
        margin::appearance::set_system(
            System {
                reduce_transparency: true,
                ..LIGHT
            },
            cx,
        )
    });
    assert!(margin::theme::reduce_transparency());
    assert_eq!(margin::theme::sheet_bg().a, 1.);
    assert_eq!(margin::theme::popover_bg().a, 1.);
    assert_eq!(margin::theme::window_tint().a, 1.);
    assert_eq!(disk_text(&dir), before);
}

#[gpui_kit::test]
fn the_macos_accent_paints_without_rewriting_any_theme(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, _pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.new_theme(cx));
    settle(cx);
    let themes = disk_settings(&dir)["custom_themes"].clone();
    let theme_accent = margin::theme::accent();
    let orange = Hsl::from_rgb(0xff9f0a);
    cx.update(|_, cx| {
        margin::appearance::set_system(
            System {
                accent: Some(orange),
                ..DARK
            },
            cx,
        )
    });
    assert_eq!(margin::theme::accent(), theme_accent, "Theme: unchanged");

    panel.update(cx, |view, cx| {
        view.set_accent_source(AccentSource::System, cx)
    });
    assert_eq!(disk_settings(&dir)["accent"], "System");
    let hex = |c: gpui_kit::Rgba| format_hex(Hsl::from_hsla(c.into()));
    assert_eq!(hex(margin::theme::accent()), "#ff9f0a");
    // A new macOS accent shows live.
    let pink = Hsl::from_rgb(0xff375f);
    cx.update(|_, cx| {
        margin::appearance::set_system(
            System {
                accent: Some(pink),
                ..DARK
            },
            cx,
        )
    });
    assert_eq!(hex(margin::theme::accent()), "#ff375f");
    // Switching mode or accent never rewrites a theme.
    panel.update(cx, |view, cx| {
        view.set_appearance(Appearance::Light, cx);
        view.set_appearance(Appearance::System, cx);
        view.set_accent_source(AccentSource::Theme, cx);
    });
    settle(cx);
    assert_eq!(disk_settings(&dir)["custom_themes"], themes);
    assert_eq!(margin::theme::accent(), theme_accent);
}

#[gpui_kit::test]
fn a_theme_list_that_cannot_be_saved_says_so(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let text = r#"{"custom_themes": [{"name": "Broken", "hue": "red"}]}"#;
    std::fs::write(dir.path().join("settings.json"), text).unwrap();
    let (panel, _pcx) = open_panel(&ws, cx);
    assert!(panel.read_with(cx, |v, _| v.save_error().is_none()));
    panel.update(cx, |view, cx| view.new_theme(cx));
    let error = panel.read_with(cx, |v, _| v.save_error().map(str::to_owned));
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.contains("settings.json") && e.contains("custom_themes")),
        "{error:?}"
    );
    let disk = disk_settings(&dir);
    assert_eq!(
        disk["custom_themes"][0]["name"], "Broken",
        "nothing deleted"
    );
}

#[gpui_kit::test]
fn choosing_a_folder_asks_then_switches(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# Here"]);
    let b = dir.path().join("b");
    Store::open(&b).unwrap().create(None, "# There").unwrap();
    let (panel, _pcx) = open_panel(&ws, cx);
    ws.update_in(cx, |ws, window, cx| ws.pick_notes_dir(window, cx));
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![b.clone()]));
    cx.run_until_parked();
    assert_eq!(
        panel.read_with(cx, |v, _| v.pending_notes_dir().map(|p| p.to_path_buf())),
        Some(b.clone())
    );
    assert_eq!(
        titles(&ws, cx),
        ["Here"],
        "nothing switches before the answer"
    );

    panel.update(cx, |view, cx| view.confirm_notes_dir(FolderSwitch::Use, cx));
    assert_eq!(titles(&ws, cx), ["There"]);
    assert_eq!(panel.read_with(cx, |v, _| v.notes_dir().to_path_buf()), b);
    assert!(panel.read_with(cx, |v, _| v.folder_status().is_some()));
    assert_eq!(disk_settings(&dir)["notes_dir"], b.to_str().unwrap());
}

#[gpui_kit::test]
fn the_format_bar_switch_reports_and_persists(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, _pcx) = open_panel(&ws, cx);
    let shown = panel.read_with(cx, |v, _| v.show_format_bar());
    let events = Rc::new(RefCell::new(Vec::new()));
    let _subscription = cx.update(|_, cx| {
        let events = events.clone();
        cx.subscribe(&panel, move |_, event, _| {
            if let SettingsEvent::FormatBarChanged(show) = event {
                events.borrow_mut().push(*show);
            }
        })
    });
    panel.update(cx, |view, cx| view.set_show_format_bar(!shown, cx));
    panel.update(cx, |view, cx| view.set_show_format_bar(!shown, cx));
    assert_eq!(*events.borrow(), vec![!shown], "one event per change");
    assert!(panel.read_with(cx, |v, _| v.show_format_bar() != shown));
    assert_eq!(disk_settings(&dir)["show_format_bar"], !shown);
}

#[gpui_kit::test]
fn typing_a_hex_color_recolors_the_custom_theme_live(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, mut pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.new_theme(cx));
    let field = panel
        .read_with(cx, |v, _| v.hex_field(ColorRole::Accent))
        .unwrap();
    assert_eq!(
        field.read_with(cx, |f, _| f.text().to_owned()),
        format_hex(
            margin::theme::active_spec()
                .color_of(ColorRole::Accent)
                .unwrap()
        )
    );
    pcx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    pcx.simulate_keystrokes("cmd-a");
    pcx.simulate_input("#f38ba8");
    let accent = || {
        format_hex(
            margin::theme::active_spec()
                .color_of(ColorRole::Accent)
                .unwrap(),
        )
    };
    assert_eq!(accent(), "#f38ba8", "applies while typing");
    assert_eq!(
        margin::theme::accent(),
        margin::tone::Palette::derive(&margin::theme::active_spec()).accent
    );
    assert!(panel.read_with(cx, |v, _| v.hex_error().is_none()));

    // Not a color: flagged inline, the theme keeps its accent.
    pcx.simulate_keystrokes("cmd-a");
    pcx.simulate_input("#zz");
    assert_eq!(
        panel.read_with(cx, |v, _| v.hex_error()),
        Some(ColorRole::Accent)
    );
    assert_eq!(accent(), "#f38ba8");

    // Esc puts the color back.
    pcx.simulate_keystrokes("escape");
    assert!(panel.read_with(cx, |v, _| v.hex_error().is_none()));
    assert_eq!(field.read_with(cx, |f, _| f.text().to_owned()), "#f38ba8");
    assert!(
        panel_open(&ws, cx),
        "Esc in a field does not close the panel"
    );

    // An optional color starts automatic and is saved once set.
    let text = panel
        .read_with(cx, |v, _| v.hex_field(ColorRole::Text))
        .unwrap();
    pcx.update(|window, cx| window.focus(&text.focus_handle(cx), cx));
    pcx.simulate_keystrokes("cmd-a");
    pcx.simulate_input("#cdd6f4");
    assert_eq!(margin::theme::active_spec().text, parse_hex("#cdd6f4"));
    settle(cx);
    let saved = &disk_settings(&dir)["custom_themes"][0];
    assert!(saved["text"].is_array(), "{saved}");
    panel.update(cx, |view, cx| view.set_automatic(ColorRole::Text, cx));
    assert_eq!(margin::theme::active_spec().text, None);
}

#[gpui_kit::test]
fn the_color_panel_edits_live_and_restore_puts_colors_back(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, mut pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.new_theme(cx));
    let original = margin::theme::active_spec();

    // The swatch opens the color panel; what is picked there applies live
    // and is saved once it settles.
    panel.update(cx, |view, cx| view.pick_color(ColorRole::Accent, cx));
    assert_eq!(
        panel.read_with(cx, |v, _| v.picking()),
        Some(ColorRole::Accent)
    );
    assert!(margin::appearance::color_panel_open());
    let blue = Hsl::from_rgb(0x0a84ff);
    cx.update(|_, cx| margin::appearance::color_picked(blue, cx));
    assert_eq!(
        margin::theme::active_spec().color_of(ColorRole::Accent),
        Some(blue)
    );
    let field = panel
        .read_with(cx, |v, _| v.hex_field(ColorRole::Accent))
        .unwrap();
    assert_eq!(field.read_with(cx, |f, _| f.text().to_owned()), "#0a84ff");
    settle(cx);
    let saved = &disk_settings(&dir)["custom_themes"][0];
    let hue = saved["accent_hue"].as_f64().unwrap() as f32;
    assert!((hue - blue.0).abs() < 1e-3, "{saved}");
    // Closing the panel ends picking; later deliveries go nowhere.
    cx.update(|_, cx| margin::appearance::close_color_panel(cx));
    assert_eq!(panel.read_with(cx, |v, _| v.picking()), None);
    cx.update(|_, cx| margin::appearance::color_picked(Hsl::from_rgb(0xff0000), cx));
    assert_eq!(
        margin::theme::active_spec().color_of(ColorRole::Accent),
        Some(blue)
    );

    // Restore: the accent and an optional color go back to how they were
    // when Settings opened (the text was automatic).
    panel.update(cx, |view, cx| {
        view.set_color(ColorRole::Text, Hsl::from_rgb(0xffffff), cx)
    });
    panel.update(cx, |view, cx| {
        view.restore_color(ColorRole::Accent, cx);
        view.restore_color(ColorRole::Text, cx);
    });
    assert_eq!(margin::theme::active_spec(), original);

    // Closing Settings while picking closes the color panel too.
    panel.update(cx, |view, cx| view.pick_color(ColorRole::Task, cx));
    drop(panel);
    pcx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!panel_open(&ws, cx));
    assert!(!margin::appearance::color_panel_open());
}

#[gpui_kit::test]
fn an_open_color_panel_without_the_keyboard_never_holds_settings_open(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (panel, mut pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.pick_color(ColorRole::Accent, cx));
    assert!(margin::appearance::color_panel_open());
    drop(panel);
    // Another app takes the keyboard from Settings (the color panel is
    // only on screen, it does not have it): Settings closes, its color
    // panel with it.
    pcx.deactivate_window();
    assert!(!panel_open(&ws, cx));
    assert!(!margin::appearance::color_panel_open());
}

#[gpui_kit::test]
fn closing_the_color_panel_gives_the_keyboard_back_to_settings(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (panel, mut pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.pick_color(ColorRole::Accent, cx));
    // Settings lost the keyboard (to the color panel's own field) and the
    // panel closes in the same turn: the keyboard goes back to Settings.
    cx.update(|window, cx| {
        window.activate_window();
        margin::appearance::close_color_panel(cx);
    });
    cx.run_until_parked();
    assert!(panel_open(&ws, cx), "Settings stays open");
    assert!(
        pcx.update(|window, _| window.is_window_active()),
        "Settings has the keyboard"
    );
}

#[gpui_kit::test]
fn the_color_panel_giving_the_keyboard_to_another_app_closes_settings(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let (panel, mut pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.pick_color(ColorRole::Accent, cx));
    // The panel's own field takes the keyboard from Settings: it stays.
    margin::appearance::set_color_panel_key_stand_in(true);
    drop(panel);
    pcx.deactivate_window();
    assert!(panel_open(&ws, cx), "the color panel holds Settings open");
    // The panel gives the keyboard to another app: no window of ours says
    // so, the panel's resign does, and Settings closes with its panel.
    margin::appearance::set_color_panel_key_stand_in(false);
    cx.update(|_, cx| margin::appearance::color_panel_resigned_key(cx));
    cx.run_until_parked();
    assert!(!panel_open(&ws, cx));
    assert!(!margin::appearance::color_panel_open());
}

#[gpui_kit::test]
fn a_second_swatch_takes_the_open_color_panel_over(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, _pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.new_theme(cx));
    let task = margin::theme::active_spec().color_of(ColorRole::Task);
    // Two swatches in a row, the panel never closing in between (each
    // click runs inside the view's own update), the same one again too.
    for role in [ColorRole::Accent, ColorRole::Task, ColorRole::Accent] {
        panel.update(cx, |view, cx| view.pick_color(role, cx));
        assert_eq!(panel.read_with(cx, |v, _| v.picking()), Some(role));
        assert!(margin::appearance::color_panel_open());
    }
    // What is picked now goes to the last swatch only.
    let blue = Hsl::from_rgb(0x0a84ff);
    cx.update(|_, cx| margin::appearance::color_picked(blue, cx));
    let spec = margin::theme::active_spec();
    assert_eq!(spec.color_of(ColorRole::Accent), Some(blue));
    assert_eq!(spec.color_of(ColorRole::Task), task);
    cx.update(|_, cx| margin::appearance::close_color_panel(cx));
    assert_eq!(panel.read_with(cx, |v, _| v.picking()), None);
}

#[gpui_kit::test]
fn choosing_catppuccin_mocha_applies_its_palette(cx: &mut TestAppContext) {
    let (dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, _pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.select_theme("Catppuccin Mocha", cx));
    let spec = margin::theme::active_spec();
    assert_eq!(spec.name, "Catppuccin Mocha");
    assert_eq!(disk_settings(&dir)["dark_theme"], "Catppuccin Mocha");
    let palette = margin::tone::Palette::derive(&spec);
    assert_eq!(margin::theme::text(), palette.text);
    assert_eq!(margin::theme::code_bg(), palette.code_bg);
    let hex = |c: gpui_kit::Rgba| format_hex(Hsl::from_hsla(c.into()));
    assert_eq!(hex(margin::theme::text()), "#cdd6f4");
    assert_eq!(hex(margin::theme::accent()), "#cba6f7");
    assert_eq!(hex(margin::theme::result()), "#94e2d5");
    assert_eq!(hex(margin::theme::checkbox()), "#a6e3a1");
}

#[gpui_kit::test]
fn the_panel_fits_a_small_window_with_nothing_under_its_title(cx: &mut TestAppContext) {
    let (_dir, _ids, ws, cx) = setup(cx, &["# A"]);
    let (panel, mut pcx) = open_panel(&ws, cx);
    panel.update(cx, |view, cx| view.new_theme(cx));
    for (w, h) in [(440., 560.), (320., 260.)] {
        pcx.simulate_resize(gpui_kit::size(gpui_kit::px(w), gpui_kit::px(h)));
        pcx.run_until_parked();
        let bounds = |pcx: &mut VisualTestContext, selector| {
            pcx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} not drawn"))
        };
        let viewport = bounds(&mut pcx, "settings-scroll");
        let preview = bounds(&mut pcx, "theme-preview");
        let w = gpui_kit::px(w);
        assert!(
            viewport.top().as_f32() >= 40.,
            "below the title: {viewport:?}"
        );
        assert!(viewport.bottom() <= gpui_kit::px(h), "{viewport:?}");
        assert!(viewport.right() <= w, "{viewport:?}");
        assert!(preview.right() <= w, "preview fits: {preview:?}");
        assert!(
            preview.size.height.as_f32() <= 170.,
            "compact preview: {preview:?}"
        );
    }
}
