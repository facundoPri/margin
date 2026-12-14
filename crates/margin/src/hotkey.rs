//! The global toggle shortcut via `global-hotkey` (Carbon; no permissions
//! needed): registration, live replacement from Settings, and the pure
//! rules a recorded shortcut must pass ([`validate`]).

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::str::FromStr;

use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use gpui_kit::{App, Global, Keystroke, Task};

/// Parses a `global-hotkey` spec such as `"ctrl+cmd+KeyN"` or `"alt+Space"`.
pub fn parse(spec: &str) -> anyhow::Result<HotKey> {
    HotKey::from_str(spec).map_err(|e| anyhow::anyhow!("invalid hotkey {spec:?}: {e}"))
}

/// A hotkey as menus show it: modifier flags plus an AppKit key equivalent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuShortcut {
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
    /// `NSMenuItem.keyEquivalent`: lowercase character, or an AppKit function-key code.
    pub key_equivalent: String,
    /// Human-readable key, e.g. `"N"`, `"Space"`, `"F5"`, `"↩"`.
    pub key_label: String,
}

impl MenuShortcut {
    /// The macOS glyph form, e.g. `"⌃⌘N"` (modifiers in ⌃⌥⇧⌘ order).
    pub fn label(&self) -> String {
        let mut s = String::new();
        for (on, glyph) in [
            (self.control, '⌃'),
            (self.option, '⌥'),
            (self.shift, '⇧'),
            (self.command, '⌘'),
        ] {
            if on {
                s.push(glyph);
            }
        }
        s.push_str(&self.key_label);
        s
    }
}

/// Converts a hotkey spec into its menu form; `None` when the spec is invalid
/// or its key has no AppKit key equivalent.
pub fn menu_shortcut(spec: &str) -> Option<MenuShortcut> {
    let hotkey = parse(spec).ok()?;
    let (key_equivalent, key_label) = key_equivalent(hotkey.key)?;
    let mods = hotkey.mods;
    Some(MenuShortcut {
        control: mods.contains(Modifiers::CONTROL),
        option: mods.contains(Modifiers::ALT),
        shift: mods.contains(Modifiers::SHIFT),
        command: mods.contains(Modifiers::META),
        key_equivalent,
        key_label,
    })
}

/// `(NSMenuItem key equivalent, display label)` for a physical key.
fn key_equivalent(code: Code) -> Option<(String, String)> {
    let name = code.to_string();
    if let Some(letter) = name.strip_prefix("Key") {
        return Some((letter.to_ascii_lowercase(), letter.to_owned()));
    }
    if let Some(digit) = name.strip_prefix("Digit") {
        return Some((digit.to_owned(), digit.to_owned()));
    }
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
        && (1..=35).contains(&n)
    {
        // NSF1FunctionKey = 0xF704, consecutive through F35.
        let ch = char::from_u32(0xF704 + n - 1)?;
        return Some((ch.to_string(), name));
    }
    let (equivalent, label): (&str, &str) = match code {
        Code::Space => (" ", "Space"),
        Code::Enter => ("\r", "↩"),
        Code::Tab => ("\t", "⇥"),
        Code::Escape => ("\u{1b}", "⎋"),
        Code::Backspace => ("\u{8}", "⌫"),
        Code::Delete => ("\u{7f}", "⌦"),
        Code::ArrowUp => ("\u{F700}", "↑"),
        Code::ArrowDown => ("\u{F701}", "↓"),
        Code::ArrowLeft => ("\u{F702}", "←"),
        Code::ArrowRight => ("\u{F703}", "→"),
        Code::Minus => ("-", "-"),
        Code::Equal => ("=", "="),
        Code::BracketLeft => ("[", "["),
        Code::BracketRight => ("]", "]"),
        Code::Backslash => ("\\", "\\"),
        Code::Semicolon => (";", ";"),
        Code::Quote => ("'", "'"),
        Code::Comma => (",", ","),
        Code::Period => (".", "."),
        Code::Slash => ("/", "/"),
        Code::Backquote => ("`", "`"),
        _ => return None,
    };
    Some((equivalent.to_owned(), label.to_owned()))
}

/// The spec Margin writes for `hotkey`: modifiers in macOS order
/// (`ctrl+alt+shift+cmd+`) and the key's `Code` name, e.g. `"ctrl+cmd+KeyN"`.
pub fn canonical(hotkey: HotKey) -> String {
    let mut spec = String::new();
    for (flag, name) in [
        (Modifiers::CONTROL, "ctrl+"),
        (Modifiers::ALT, "alt+"),
        (Modifiers::SHIFT, "shift+"),
        (Modifiers::META, "cmd+"),
    ] {
        if hotkey.mods.contains(flag) {
            spec.push_str(name);
        }
    }
    spec.push_str(&hotkey.key.to_string());
    spec
}

/// `spec` as macOS shows it (`"⌃⌘N"`); the spec itself when it has no
/// menu form.
pub fn label(spec: &str) -> String {
    match menu_shortcut(spec) {
        Some(shortcut) => shortcut.label(),
        None => crate::hotkey_label(spec),
    }
}

/// The `global-hotkey` spec of a GPUI keystroke (a key pressed in the
/// window, or a key binding), e.g. `cmd-shift-p` → `"shift+cmd+KeyP"`.
/// `None` for a bare modifier or a key `global-hotkey` cannot register.
/// Shifted symbols are mapped back to their US-layout key (`+` → ⇧=).
pub fn keystroke_spec(keystroke: &Keystroke) -> Option<String> {
    let key = keystroke.key.as_str();
    let mut shift = keystroke.modifiers.shift;
    let code = match key {
        "shift" | "control" | "alt" | "platform" | "function" | "fn" | "capslock" => return None,
        _ if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => {
            format!("Key{}", key.to_ascii_uppercase())
        }
        _ if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() => format!("Digit{key}"),
        _ => {
            let (code, shifted) = match key {
                "space" => ("Space", false),
                "enter" => ("Enter", false),
                "tab" => ("Tab", false),
                "backspace" => ("Backspace", false),
                "delete" => ("Delete", false),
                "escape" => ("Escape", false),
                "up" => ("ArrowUp", false),
                "down" => ("ArrowDown", false),
                "left" => ("ArrowLeft", false),
                "right" => ("ArrowRight", false),
                "home" => ("Home", false),
                "end" => ("End", false),
                "pageup" => ("PageUp", false),
                "pagedown" => ("PageDown", false),
                "-" => ("Minus", false),
                "=" => ("Equal", false),
                "[" => ("BracketLeft", false),
                "]" => ("BracketRight", false),
                "\\" => ("Backslash", false),
                ";" => ("Semicolon", false),
                "'" => ("Quote", false),
                "," => ("Comma", false),
                "." => ("Period", false),
                "/" => ("Slash", false),
                "`" => ("Backquote", false),
                "~" => ("Backquote", true),
                "!" => ("Digit1", true),
                "@" => ("Digit2", true),
                "#" => ("Digit3", true),
                "$" => ("Digit4", true),
                "%" => ("Digit5", true),
                "^" => ("Digit6", true),
                "&" => ("Digit7", true),
                "*" => ("Digit8", true),
                "(" => ("Digit9", true),
                ")" => ("Digit0", true),
                "_" => ("Minus", true),
                "+" => ("Equal", true),
                "{" => ("BracketLeft", true),
                "}" => ("BracketRight", true),
                "|" => ("Backslash", true),
                ":" => ("Semicolon", true),
                "\"" => ("Quote", true),
                "<" => ("Comma", true),
                ">" => ("Period", true),
                "?" => ("Slash", true),
                _ => match key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
                    Some(n @ 1..=20) => {
                        let mut spec = keystroke_modifiers(keystroke, shift);
                        spec.push_str(&format!("F{n}"));
                        return Some(spec);
                    }
                    _ => return None,
                },
            };
            shift |= shifted;
            code.to_owned()
        }
    };
    let mut spec = keystroke_modifiers(keystroke, shift);
    spec.push_str(&code);
    parse(&spec).ok().map(canonical)
}

fn keystroke_modifiers(keystroke: &Keystroke, shift: bool) -> String {
    let m = &keystroke.modifiers;
    let mut spec = String::new();
    for (on, name) in [
        (m.control, "ctrl+"),
        (m.alt, "alt+"),
        (shift, "shift+"),
        (m.platform, "cmd+"),
    ] {
        if on {
            spec.push_str(name);
        }
    }
    spec
}

/// Chords macOS (or nearly every app) already uses; a global hotkey would
/// take them away everywhere.
pub const SYSTEM_CHORDS: &[&str] = &[
    "cmd+Space",
    "ctrl+Space",
    "alt+cmd+Space",
    "ctrl+cmd+Space",
    "cmd+Tab",
    "shift+cmd+Tab",
    "cmd+Backquote",
    "cmd+KeyQ",
    "cmd+KeyW",
    "cmd+KeyH",
    "alt+cmd+KeyH",
    "cmd+KeyM",
    "alt+cmd+Escape",
    "ctrl+cmd+KeyQ",
    "shift+cmd+KeyQ",
    "shift+cmd+Digit3",
    "shift+cmd+Digit4",
    "shift+cmd+Digit5",
    "ctrl+shift+cmd+Digit3",
    "ctrl+shift+cmd+Digit4",
    "ctrl+ArrowUp",
    "ctrl+ArrowDown",
    "ctrl+ArrowLeft",
    "ctrl+ArrowRight",
    "alt+cmd+KeyD",
    "ctrl+cmd+KeyF",
    "cmd+KeyA",
    "cmd+KeyC",
    "cmd+KeyV",
    "cmd+KeyX",
    "cmd+KeyZ",
    "shift+cmd+KeyZ",
    "cmd+KeyS",
    "cmd+KeyO",
    "cmd+KeyN",
    "cmd+KeyT",
    "cmd+KeyF",
    "cmd+KeyP",
    "cmd+Comma",
];

/// Why a shortcut cannot become the global hotkey.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyError {
    /// A key `global-hotkey` cannot register.
    Unsupported,
    /// Needs ⌘, ⌃ or ⌥ (⇧ alone would eat a typed character).
    NeedsModifier,
    /// Margin uses this chord inside its window (its label).
    UsedByMargin(String),
    /// macOS or every app uses this chord (its label).
    UsedBySystem(String),
    /// Registration failed, e.g. another app holds the chord.
    Unavailable(String),
}

impl fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HotkeyError::Unsupported => write!(f, "That key can’t be a global shortcut."),
            HotkeyError::NeedsModifier => write!(f, "Use ⌘, ⌃ or ⌥ with a key."),
            HotkeyError::UsedByMargin(chord) => write!(f, "{chord} is already a Margin shortcut."),
            HotkeyError::UsedBySystem(chord) => write!(f, "{chord} is taken by macOS."),
            HotkeyError::Unavailable(reason) => {
                write!(
                    f,
                    "Couldn’t register it ({reason}). Another app may use it."
                )
            }
        }
    }
}

/// Checks that `spec` can be the global hotkey: it parses, uses ⌘, ⌃ or ⌥,
/// and is neither one of Margin's own bindings (`in_app`) nor a system chord.
pub fn validate(spec: &str, in_app: &[HotKey]) -> Result<HotKey, HotkeyError> {
    let hotkey = parse(spec).map_err(|_| HotkeyError::Unsupported)?;
    if !hotkey
        .mods
        .intersects(Modifiers::META | Modifiers::CONTROL | Modifiers::ALT)
    {
        return Err(HotkeyError::NeedsModifier);
    }
    let same = |other: &HotKey| other.mods == hotkey.mods && other.key == hotkey.key;
    let chord = || label(&canonical(hotkey));
    if in_app.iter().any(same) {
        return Err(HotkeyError::UsedByMargin(chord()));
    }
    if SYSTEM_CHORDS
        .iter()
        .filter_map(|spec| parse(spec).ok())
        .any(|system| same(&system))
    {
        return Err(HotkeyError::UsedBySystem(chord()));
    }
    Ok(hotkey)
}

/// Every single-keystroke binding in the app's keymap, as hotkeys.
pub fn in_app_hotkeys(cx: &App) -> Vec<HotKey> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    keymap
        .bindings()
        .filter_map(|binding| match binding.keystrokes() {
            [keystroke] => keystroke_spec(keystroke.inner()),
            _ => None,
        })
        .filter_map(|spec| parse(&spec).ok())
        .collect()
}

/// Registers and unregisters system-wide hotkeys; a fake in tests.
pub trait Registrar {
    fn register(&mut self, hotkey: HotKey) -> anyhow::Result<()>;
    fn unregister(&mut self, hotkey: HotKey) -> anyhow::Result<()>;
}

impl Registrar for GlobalHotKeyManager {
    fn register(&mut self, hotkey: HotKey) -> anyhow::Result<()> {
        Ok(GlobalHotKeyManager::register(self, hotkey)?)
    }
    fn unregister(&mut self, hotkey: HotKey) -> anyhow::Result<()> {
        Ok(GlobalHotKeyManager::unregister(self, hotkey)?)
    }
}

/// The one global hotkey: replacing it registers the new chord first and
/// drops the old one only once that worked.
pub struct HotkeySlot<R> {
    registrar: R,
    current: Option<HotKey>,
}

impl<R: Registrar> HotkeySlot<R> {
    pub fn new(registrar: R) -> Self {
        Self {
            registrar,
            current: None,
        }
    }

    pub fn current(&self) -> Option<HotKey> {
        self.current
    }

    pub fn registrar(&self) -> &R {
        &self.registrar
    }

    /// Makes `hotkey` the global hotkey. On failure the current one stays
    /// registered.
    pub fn replace(&mut self, hotkey: HotKey) -> Result<(), HotkeyError> {
        if self.current == Some(hotkey) {
            return Ok(());
        }
        self.registrar
            .register(hotkey)
            .map_err(|err| HotkeyError::Unavailable(err.to_string()))?;
        if let Some(old) = self.current.replace(hotkey)
            && let Err(err) = self.registrar.unregister(old)
        {
            eprintln!("margin: cannot unregister the old hotkey: {err}");
        }
        Ok(())
    }
}

/// The app's global hotkey, swapped live by [`change`].
pub struct GlobalHotkey {
    slot: HotkeySlot<Box<dyn Registrar>>,
    /// Id of the registered hotkey, read by the press listener.
    current_id: Rc<Cell<Option<u32>>>,
    _listener: Option<Task<()>>,
}

impl Global for GlobalHotkey {}

impl Registrar for Box<dyn Registrar> {
    fn register(&mut self, hotkey: HotKey) -> anyhow::Result<()> {
        (**self).register(hotkey)
    }
    fn unregister(&mut self, hotkey: HotKey) -> anyhow::Result<()> {
        (**self).unregister(hotkey)
    }
}

/// Starts listening for the global hotkey (calling `on_press` on the main
/// thread for each press) and registers `spec`. A spec that cannot be
/// registered is an error, but the listener stays installed so
/// [`change`] can register another one.
pub fn install(
    spec: &str,
    cx: &mut App,
    on_press: impl Fn(&mut App) + 'static,
) -> anyhow::Result<()> {
    let manager = GlobalHotKeyManager::new()?;
    let current_id: Rc<Cell<Option<u32>>> = Rc::default();
    let (tx, rx) = async_channel::unbounded::<u32>();
    // The crate delivers every hotkey on one global channel: a single
    // thread forwards presses to the GPUI foreground, which keeps those of
    // the hotkey registered now.
    std::thread::Builder::new()
        .name("margin-hotkey".into())
        .spawn(move || {
            while let Ok(event) = GlobalHotKeyEvent::receiver().recv() {
                if event.state == HotKeyState::Pressed && tx.send_blocking(event.id).is_err() {
                    break;
                }
            }
        })?;
    let listener = cx.spawn({
        let current_id = current_id.clone();
        async move |cx| {
            while let Ok(id) = rx.recv().await {
                if current_id.get() == Some(id) {
                    cx.update(|cx| on_press(cx));
                }
            }
        }
    });
    install_registrar(Box::new(manager), current_id, Some(listener), cx);
    set(&parse(spec)?, cx).map_err(|err| anyhow::anyhow!("{err}"))
}

/// Installs a registrar without listening for presses (tests).
pub fn install_with(registrar: Box<dyn Registrar>, cx: &mut App) {
    install_registrar(registrar, Rc::default(), None, cx);
}

fn install_registrar(
    registrar: Box<dyn Registrar>,
    current_id: Rc<Cell<Option<u32>>>,
    listener: Option<Task<()>>,
    cx: &mut App,
) {
    cx.set_global(GlobalHotkey {
        slot: HotkeySlot::new(registrar),
        current_id,
        _listener: listener,
    });
}

/// The registered global hotkey's spec, if any.
pub fn current(cx: &App) -> Option<String> {
    cx.try_global::<GlobalHotkey>()?
        .slot
        .current()
        .map(canonical)
}

/// Validates `spec` against the keymap and the system chords, then
/// registers it in place of the current hotkey. Returns the canonical spec
/// to persist. On any error the current hotkey stays.
pub fn change(spec: &str, cx: &mut App) -> Result<String, HotkeyError> {
    let hotkey = validate(spec, &in_app_hotkeys(cx))?;
    set(&hotkey, cx)?;
    Ok(canonical(hotkey))
}

fn set(hotkey: &HotKey, cx: &mut App) -> Result<(), HotkeyError> {
    if !cx.has_global::<GlobalHotkey>() {
        return Err(HotkeyError::Unavailable(
            "global shortcuts are unavailable".into(),
        ));
    }
    let global = cx.global_mut::<GlobalHotkey>();
    global.slot.replace(*hotkey)?;
    global.current_id.set(Some(hotkey.id()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_and_common_specs() {
        for spec in [
            "ctrl+cmd+KeyN",
            "alt+Space",
            "shift+alt+KeyM",
            "cmd+shift+Semicolon",
        ] {
            assert!(parse(spec).is_ok(), "{spec}");
        }
        assert!(parse("ctrl+cmd+KeyN").unwrap() != parse("ctrl+alt+KeyN").unwrap());
    }

    #[test]
    fn menu_shortcut_for_default_hotkey() {
        let s = menu_shortcut("ctrl+cmd+KeyN").unwrap();
        assert_eq!(s.label(), "⌃⌘N");
        assert_eq!(s.key_equivalent, "n");
        assert!(s.control && s.command && !s.option && !s.shift);
    }

    #[test]
    fn menu_shortcut_orders_modifiers_like_macos() {
        // Spec order must not leak into the label: macOS uses ⌃⌥⇧⌘.
        assert_eq!(
            menu_shortcut("cmd+shift+alt+ctrl+Digit7").unwrap().label(),
            "⌃⌥⇧⌘7"
        );
        assert_eq!(menu_shortcut("alt+Space").unwrap().label(), "⌥Space");
        assert_eq!(menu_shortcut("alt+Space").unwrap().key_equivalent, " ");
        assert_eq!(menu_shortcut("cmd+shift+Semicolon").unwrap().label(), "⇧⌘;");
    }

    #[test]
    fn menu_shortcut_function_keys_use_appkit_codes() {
        let s = menu_shortcut("cmd+F5").unwrap();
        assert_eq!(s.label(), "⌘F5");
        assert_eq!(s.key_equivalent, "\u{F708}");
    }

    #[test]
    fn menu_shortcut_rejects_invalid_spec() {
        assert_eq!(menu_shortcut("cmd+NotAKey"), None);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("").is_err());
        assert!(parse("cmd+NotAKey").is_err());
    }

    fn keystroke(s: &str) -> Keystroke {
        Keystroke::parse(s).unwrap()
    }

    #[test]
    fn keystrokes_map_to_canonical_specs() {
        for (keystroke_text, spec) in [
            ("cmd-ctrl-n", Some("ctrl+cmd+KeyN")),
            ("cmd-shift-p", Some("shift+cmd+KeyP")),
            ("alt-space", Some("alt+Space")),
            ("cmd-alt-1", Some("alt+cmd+Digit1")),
            ("cmd-,", Some("cmd+Comma")),
            ("ctrl-up", Some("ctrl+ArrowUp")),
            ("cmd-f5", Some("cmd+F5")),
            // macOS delivers ⇧⌘= as `+`: the physical key is `=`.
            ("cmd-+", Some("shift+cmd+Equal")),
            ("cmd-shift-=", Some("shift+cmd+Equal")),
            ("cmd-?", Some("shift+cmd+Slash")),
            ("n", Some("KeyN")),
            ("shift", None),
            ("cmd-ü", None),
        ] {
            assert_eq!(
                keystroke_spec(&keystroke(keystroke_text)).as_deref(),
                spec,
                "{keystroke_text}"
            );
        }
        assert_eq!(canonical(parse("cmd+ctrl+KeyN").unwrap()), "ctrl+cmd+KeyN");
    }

    #[test]
    fn validation_table() {
        let in_app: Vec<HotKey> = ["cmd+KeyK", "shift+cmd+KeyP", "ctrl+KeyN"]
            .iter()
            .map(|spec| parse(spec).unwrap())
            .collect();
        let check = |spec: &str| validate(spec, &in_app).map(canonical);
        assert_eq!(check("ctrl+cmd+KeyN"), Ok("ctrl+cmd+KeyN".into()));
        assert_eq!(check("alt+Space"), Ok("alt+Space".into()));
        assert_eq!(check("ctrl+alt+KeyM"), Ok("ctrl+alt+KeyM".into()));
        assert_eq!(check("shift+F5"), Err(HotkeyError::NeedsModifier));
        assert_eq!(check("KeyN"), Err(HotkeyError::NeedsModifier));
        assert_eq!(check("cmd+NotAKey"), Err(HotkeyError::Unsupported));
        assert_eq!(check(""), Err(HotkeyError::Unsupported));
        assert_eq!(
            check("cmd+KeyK"),
            Err(HotkeyError::UsedByMargin("⌘K".into()))
        );
        assert_eq!(
            check("cmd+shift+KeyP"),
            Err(HotkeyError::UsedByMargin("⇧⌘P".into())),
            "spec order does not matter"
        );
        assert_eq!(
            check("ctrl+KeyN"),
            Err(HotkeyError::UsedByMargin("⌃N".into()))
        );
        for (spec, chord) in [
            ("cmd+Space", "⌘Space"),
            ("cmd+Tab", "⌘⇥"),
            ("cmd+KeyQ", "⌘Q"),
            ("shift+cmd+Digit4", "⇧⌘4"),
            ("ctrl+ArrowLeft", "⌃←"),
        ] {
            assert_eq!(
                check(spec),
                Err(HotkeyError::UsedBySystem(chord.into())),
                "{spec}"
            );
        }
        // Every listed system chord parses (a typo would silently allow it).
        for spec in SYSTEM_CHORDS {
            assert!(parse(spec).is_ok(), "{spec}");
        }
    }

    /// Records calls; fails to register the chords in `taken`.
    #[derive(Default)]
    struct FakeRegistrar {
        registered: Vec<HotKey>,
        taken: Vec<HotKey>,
    }

    impl Registrar for FakeRegistrar {
        fn register(&mut self, hotkey: HotKey) -> anyhow::Result<()> {
            if self.taken.contains(&hotkey) {
                anyhow::bail!("already registered");
            }
            self.registered.push(hotkey);
            Ok(())
        }
        fn unregister(&mut self, hotkey: HotKey) -> anyhow::Result<()> {
            self.registered.retain(|other| *other != hotkey);
            Ok(())
        }
    }

    #[test]
    fn replacing_registers_the_new_chord_before_dropping_the_old_one() {
        let a = parse("ctrl+cmd+KeyN").unwrap();
        let b = parse("alt+Space").unwrap();
        let taken = parse("ctrl+alt+KeyT").unwrap();
        let mut slot = HotkeySlot::new(FakeRegistrar {
            taken: vec![taken],
            ..Default::default()
        });
        slot.replace(a).unwrap();
        assert_eq!(slot.registrar().registered, [a]);

        slot.replace(b).unwrap();
        assert_eq!(slot.current(), Some(b));
        assert_eq!(
            slot.registrar().registered,
            [b],
            "the old chord is released"
        );

        let err = slot.replace(taken).unwrap_err();
        assert!(matches!(err, HotkeyError::Unavailable(_)));
        assert_eq!(slot.current(), Some(b), "a failed swap keeps the old one");
        assert_eq!(slot.registrar().registered, [b]);

        slot.replace(b).unwrap();
        assert_eq!(slot.registrar().registered, [b], "re-setting is a no-op");
    }
}
