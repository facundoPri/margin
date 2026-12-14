//! User settings (`settings.json`) and UI state (`state.json`).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::material::ThemeSpec;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Global toggle shortcut, `global-hotkey` syntax (e.g. `"ctrl+cmd+KeyN"`).
    pub hotkey: String,
    pub font_size: f32,
    /// Hide the window when it loses focus (another app is clicked).
    pub hide_on_blur: bool,
    /// Show the formatting pill over the bottom of the note (⇧⌘F toggles it).
    pub show_format_bar: bool,
    /// The formatting pill is folded down to its "Aa" button.
    pub format_bar_collapsed: bool,
    /// The window height follows the note's content (⇧⌘/ toggles it).
    pub auto_size: bool,
    /// The single theme name of Margin before 0.4.0-beta.4. Read once to migrate
    /// into `appearance` and the two theme slots, then never written again,
    /// so going back to an older version still shows the theme it had.
    pub theme: String,
    /// Light, Dark, or follow macOS (System).
    pub appearance: Appearance,
    /// The theme shown while the appearance is light: a built-in one or one
    /// of `custom_themes`.
    pub light_theme: String,
    /// The theme shown while the appearance is dark.
    pub dark_theme: String,
    /// Where the accent comes from: the theme, or the macOS accent color.
    pub accent: AccentSource,
    /// Themes made in Settings (built-ins are not stored).
    pub custom_themes: Vec<ThemeSpec>,
    /// Where the notes live; `None` is the default folder under the support dir.
    pub notes_dir: Option<PathBuf>,
}

/// The name of the default theme (the first built-in), the dark default.
pub const DEFAULT_THEME: &str = "Margin";
/// The default light theme: daylight glass with Margin's green accent.
pub const DEFAULT_LIGHT_THEME: &str = "Daylight";

/// Which appearance Margin shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Appearance {
    /// Follow macOS, live (Auto included).
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    /// The theme slot shown when macOS is (`system_dark`) or is not dark.
    pub fn slot(self, system_dark: bool) -> Slot {
        match self {
            Appearance::Light => Slot::Light,
            Appearance::Dark => Slot::Dark,
            Appearance::System if system_dark => Slot::Dark,
            Appearance::System => Slot::Light,
        }
    }
}

/// One of the two theme slots: the theme for light, the theme for dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Light,
    Dark,
}

impl Slot {
    pub const ALL: [Slot; 2] = [Slot::Light, Slot::Dark];

    /// The built-in a slot falls back to.
    pub fn default_theme(self) -> &'static str {
        match self {
            Slot::Light => DEFAULT_LIGHT_THEME,
            Slot::Dark => DEFAULT_THEME,
        }
    }

    /// The `settings.json` key holding the slot's theme name.
    pub fn key(self) -> &'static str {
        match self {
            Slot::Light => "light_theme",
            Slot::Dark => "dark_theme",
        }
    }
}

/// Where the accent color comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentSource {
    /// The theme's own accent.
    #[default]
    Theme,
    /// The macOS accent color (System Settings → Appearance), live.
    System,
}

/// How Margin looks, as chosen in Settings: everything but the themes
/// themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub appearance: Appearance,
    pub light_theme: String,
    pub dark_theme: String,
    pub accent: AccentSource,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            light_theme: DEFAULT_LIGHT_THEME.into(),
            dark_theme: DEFAULT_THEME.into(),
            accent: AccentSource::Theme,
        }
    }
}

impl Look {
    pub fn theme(&self, slot: Slot) -> &str {
        match slot {
            Slot::Light => &self.light_theme,
            Slot::Dark => &self.dark_theme,
        }
    }

    pub fn theme_mut(&mut self, slot: Slot) -> &mut String {
        match slot {
            Slot::Light => &mut self.light_theme,
            Slot::Dark => &mut self.dark_theme,
        }
    }

    /// Points every slot naming `from` at `to` (a renamed or deleted theme).
    pub fn rename_theme(&mut self, from: &str, to: impl Fn(Slot) -> String) {
        for slot in Slot::ALL {
            if self.theme(slot) == from {
                *self.theme_mut(slot) = to(slot);
            }
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: "ctrl+cmd+KeyN".into(),
            font_size: crate::theme::BODY_FONT_SIZE,
            hide_on_blur: false,
            show_format_bar: true,
            format_bar_collapsed: false,
            auto_size: false,
            theme: DEFAULT_THEME.into(),
            appearance: Appearance::System,
            light_theme: DEFAULT_LIGHT_THEME.into(),
            dark_theme: DEFAULT_THEME.into(),
            accent: AccentSource::Theme,
            custom_themes: Vec::new(),
            notes_dir: None,
        }
    }
}

impl Settings {
    /// Reads `settings.json` ([`load`]), renames custom themes a newer
    /// built-in now shadows ([`Settings::rename_shadowed_themes`]), migrates
    /// a file from before 0.4.0-beta.4 ([`Settings::migrate_single_theme`]) and saves
    /// what changed, key by key (never `theme`).
    pub fn load_from(path: &Path) -> Self {
        let mut settings: Self = load(path);
        let builtins = crate::material::builtin_themes();
        let before = settings.look();
        let mut keys = Vec::new();
        if settings.rename_shadowed_themes(&builtins) {
            keys.push("custom_themes");
        }
        let on_disk = fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let has = |key: &str| on_disk.as_ref().is_some_and(|file| file.get(key).is_some());
        if has("theme") && !LOOK_KEYS.into_iter().any(has) {
            settings.migrate_single_theme(&builtins);
            keys.extend(LOOK_KEYS);
        } else {
            let after = settings.look();
            keys.extend(
                Slot::ALL
                    .into_iter()
                    .filter(|&slot| before.theme(slot) != after.theme(slot))
                    .map(Slot::key),
            );
        }
        for key in keys {
            if let Err(e) = save_setting(path, &settings, key) {
                eprintln!("margin: cannot save `{key}` to {}: {e}", path.display());
            }
        }
        settings
    }

    /// Renames every custom theme whose name a built-in now uses (themes added
    /// in a later version, e.g. "Nord") to a free name ("Nord copy"), so it
    /// stays selectable and editable; the theme names that meant it (both
    /// slots and the pre-0.4.0-beta.4 `theme`) follow its rename. True when anything
    /// was renamed.
    pub fn rename_shadowed_themes(&mut self, builtins: &[ThemeSpec]) -> bool {
        let mut renames: Vec<(String, String)> = Vec::new();
        for i in 0..self.custom_themes.len() {
            let old = &self.custom_themes[i].name;
            if !crate::theme_list::is_builtin(old, builtins) {
                continue;
            }
            let new = crate::theme_list::unique_name(old, builtins, &self.custom_themes);
            renames.push((old.clone(), new.clone()));
            self.custom_themes[i].name = new;
        }
        // A saved name meant the first custom theme so named: the built-in
        // did not exist when it was chosen.
        for name in [&mut self.theme, &mut self.light_theme, &mut self.dark_theme] {
            if let Some((_, new)) = renames.iter().find(|(old, _)| old == name) {
                *name = new.clone();
            }
        }
        !renames.is_empty()
    }

    /// A file from before 0.4.0-beta.4 names one theme (`theme`): pin `appearance`
    /// to that theme's darkness and put it in the matching slot, the default
    /// built-in in the other, so upgrading never changes what the note looks
    /// like. `theme` itself is left as it was.
    pub fn migrate_single_theme(&mut self, builtins: &[ThemeSpec]) {
        let spec = crate::theme_list::resolve(&self.theme, builtins, &self.custom_themes);
        let dark = crate::tone::Palette::derive(&spec).dark;
        let slot = if dark { Slot::Dark } else { Slot::Light };
        self.appearance = if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        for other in Slot::ALL {
            *self.look_theme_mut(other) = if other == slot {
                spec.name.clone()
            } else {
                other.default_theme().into()
            };
        }
    }

    /// The appearance choices (everything Settings shows but the themes).
    pub fn look(&self) -> Look {
        Look {
            appearance: self.appearance,
            light_theme: self.light_theme.clone(),
            dark_theme: self.dark_theme.clone(),
            accent: self.accent,
        }
    }

    /// Takes `look`; returns the `settings.json` keys that changed.
    pub fn set_look(&mut self, look: &Look) -> Vec<&'static str> {
        let mut changed = Vec::new();
        if self.appearance != look.appearance {
            self.appearance = look.appearance;
            changed.push("appearance");
        }
        for slot in Slot::ALL {
            if self.look_theme_mut(slot) != look.theme(slot) {
                *self.look_theme_mut(slot) = look.theme(slot).to_owned();
                changed.push(slot.key());
            }
        }
        if self.accent != look.accent {
            self.accent = look.accent;
            changed.push("accent");
        }
        changed
    }

    fn look_theme_mut(&mut self, slot: Slot) -> &mut String {
        match slot {
            Slot::Light => &mut self.light_theme,
            Slot::Dark => &mut self.dark_theme,
        }
    }

    /// The notes folder in use: the chosen one, else the default.
    pub fn notes_dir(&self) -> PathBuf {
        self.notes_dir
            .clone()
            .unwrap_or_else(crate::paths::notes_dir)
    }
}

/// The keys of [`Look`] in `settings.json`, all absent from a file written
/// before 0.4.0-beta.4.
const LOOK_KEYS: [&str; 4] = ["appearance", "light_theme", "dark_theme", "accent"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub last_note: Option<String>,
    /// x, y, width, height in AppKit screen points (origin at the bottom-left
    /// of the primary screen, y up), as returned by
    /// [`crate::macos::window_frame`] and restored by
    /// [`crate::macos::set_window_frame`].
    pub frame: Option<[f32; 4]>,
}

/// Reads a JSON object field by field; a missing or unreadable file, or one
/// that is not a JSON object, gives the default.
///
/// Missing fields take their defaults and unknown fields are ignored, so files
/// written by older or newer versions still load. A field that does not load
/// takes its default without costing the others; in a list (the custom
/// themes) only the entries that do not load are skipped.
pub fn load<T: Serialize + DeserializeOwned + Default>(path: &Path) -> T {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                eprintln!("margin: cannot read {}: {e}", path.display());
            }
            return T::default();
        }
    };
    let file = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(file)) => file,
        Ok(_) => {
            eprintln!("margin: ignoring {}: not a JSON object", path.display());
            return T::default();
        }
        Err(e) => {
            eprintln!("margin: ignoring invalid {}: {e}", path.display());
            return T::default();
        }
    };
    let loads = |value: &Value| T::deserialize(value).is_ok();
    // The defaults as JSON, then each field of the file laid over them in
    // turn, kept only if the whole still loads.
    let mut merged = match serde_json::to_value(T::default()) {
        Ok(value @ Value::Object(_)) => value,
        _ => return T::default(),
    };
    for (key, field) in file {
        let Some(slot) = merged.get_mut(&key) else {
            continue;
        };
        let default = std::mem::replace(slot, field);
        if loads(&merged) {
            continue;
        }
        let Value::Array(items) = merged[&key].take() else {
            eprintln!("margin: ignoring invalid `{key}` in {}", path.display());
            merged[&key] = default;
            continue;
        };
        let mut kept = Vec::with_capacity(items.len());
        for item in items {
            merged[&key] = Value::Array(vec![item]);
            if loads(&merged) {
                if let Value::Array(mut one) = merged[&key].take() {
                    kept.extend(one.pop());
                }
            } else {
                eprintln!(
                    "margin: skipping an invalid entry of `{key}` in {}",
                    path.display()
                );
            }
        }
        merged[&key] = Value::Array(kept);
    }
    T::deserialize(&merged).unwrap_or_default()
}

/// Writes JSON atomically (temp file + rename), creating parent dirs.
pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut json = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    json.push(b'\n');
    write_atomic(path, &json)
}

/// Sets the field `key` of the settings file at `path` to its value in
/// `settings`, keeping every other field (including ones edited by hand since
/// launch) as it is on disk. A missing file is written from `settings`.
///
/// `InvalidData` is returned, and the file left untouched for the user to
/// fix, when it does not parse as a JSON object, or when `key` holds a list
/// that does not load whole: [`load`] skipped some of its entries, so
/// writing the list back would delete them.
pub fn save_setting(path: &Path, settings: &Settings, key: &str) -> io::Result<()> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return save(path, settings),
        Err(e) => return Err(e),
    };
    let mut value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let object = value.as_object_mut().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "settings are not a JSON object")
    })?;
    let mut ours = serde_json::to_value(settings).map_err(io::Error::other)?;
    let field = ours
        .get_mut(key)
        .map(Value::take)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no such setting"))?;
    if let Some(on_disk @ Value::Array(_)) = object.get(key) {
        ours[key] = on_disk.clone();
        if let Err(e) = Settings::deserialize(&ours) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("`{key}` has an entry Margin can’t read ({e}); fix or remove it"),
            ));
        }
    }
    object.insert(key.into(), field);
    let mut json = serde_json::to_vec_pretty(&value).map_err(io::Error::other)?;
    json.push(b'\n');
    write_atomic(path, &json)
}

/// Writes `bytes` to a temp file next to `path`, syncs it, then renames it over
/// `path`, so readers never observe a partially written file. Creates parent dirs.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(format!(".tmp-{}", std::process::id()));
    let tmp = dir.join(tmp_name);
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Writes default settings to `path` when it does not exist yet; an existing
/// file (even a corrupt one) is left untouched for the user to fix.
pub fn ensure_settings_file(path: &Path) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    save(path, &Settings::default())
}

/// Opens `path` in the user's default text editor (`open -t`), creating it with
/// the default settings first if missing.
pub fn open_in_editor(path: &Path) -> io::Result<()> {
    ensure_settings_file(path)?;
    let mut child = Command::new("open").arg("-t").arg(path).spawn()?;
    // Reap `open` (it exits as soon as the editor is launched) off the main thread.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, hue: f32) -> ThemeSpec {
        ThemeSpec {
            name: name.into(),
            hue,
            ..ThemeSpec::default()
        }
    }

    #[test]
    fn custom_themes_shadowed_by_a_builtin_are_renamed_and_stay_active() {
        let builtins = crate::material::builtin_themes();
        let mut settings = Settings {
            theme: "Nord".into(),
            custom_themes: vec![named("Nord", 1.), named("Mine", 2.), named("Dracula", 3.)],
            ..Settings::default()
        };
        assert!(settings.rename_shadowed_themes(&builtins));
        let names: Vec<_> = settings
            .custom_themes
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(names, ["Nord copy", "Mine", "Dracula copy"]);
        assert_eq!(settings.theme, "Nord copy");
        let active =
            crate::theme_list::resolve(&settings.theme, &builtins, &settings.custom_themes);
        assert_eq!(active.hue, 1., "the user's own theme stays applied");
        assert!(!settings.rename_shadowed_themes(&builtins), "idempotent");
    }

    #[test]
    fn load_from_renames_shadowed_themes_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let v02 = serde_json::json!({
            "theme": "Tokyo Night",
            "custom_themes": [named("Tokyo Night", 7.), named("Tokyo Night copy", 8.)],
        });
        fs::write(&path, v02.to_string()).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.theme, "Tokyo Night copy 2");
        assert_eq!(loaded.dark_theme, "Tokyo Night copy 2", "migrated renamed");
        assert_eq!(loaded.custom_themes[0].name, "Tokyo Night copy 2");
        assert_eq!(loaded.custom_themes[0].hue, 7.);
        let disk = load::<Settings>(&path);
        assert_eq!(
            Settings {
                theme: loaded.theme.clone(),
                ..disk.clone()
            },
            loaded,
            "the renames are saved"
        );
        assert_eq!(disk.theme, "Tokyo Night", "the old key is never rewritten");
        // A renamed slot is saved too.
        let mut file: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        file["custom_themes"][0]["name"] = "Nord".into();
        file["light_theme"] = "Nord".into();
        fs::write(&path, file.to_string()).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.light_theme, "Nord copy");
        assert_eq!(load::<Settings>(&path).light_theme, "Nord copy");
        // A built-in Nord chosen in v0.3 stays the built-in.
        let mut builtin = Settings {
            theme: "Nord".into(),
            ..Settings::default()
        };
        assert!(!builtin.rename_shadowed_themes(&crate::material::builtin_themes()));
        assert_eq!(builtin.theme, "Nord");
    }

    fn disk(path: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn a_pre_v05_file_is_migrated_once_and_keeps_its_theme_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for (theme, appearance, light, dark) in [
            ("Paper", "Light", "Paper", "Margin"),
            ("Nord", "Dark", "Daylight", "Nord"),
            ("Mine", "Light", "Mine", "Margin"),
        ] {
            let text = format!(
                r#"{{"theme": "{theme}", "font_size": 12, "future": {{"x": 1}},
                   "custom_themes": [{{"name": "Mine", "mode": "Solid", "lightness": 96}}]}}"#
            );
            fs::write(&path, &text).unwrap();
            let loaded = Settings::load_from(&path);
            let file = disk(&path);
            assert_eq!(file["appearance"], appearance, "{theme}");
            assert_eq!(file["light_theme"], light, "{theme}");
            assert_eq!(file["dark_theme"], dark, "{theme}");
            assert_eq!(file["accent"], "Theme");
            assert_eq!(file["theme"], theme, "frozen");
            assert_eq!(
                file["future"],
                serde_json::json!({"x": 1}),
                "unknown keys survive"
            );
            assert_eq!(file["font_size"], 12);
            let before: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(
                file["custom_themes"], before["custom_themes"],
                "no theme is rewritten"
            );
            // Once: a later load changes nothing, even after a choice.
            let mut chosen = loaded.clone();
            chosen.appearance = Appearance::System;
            save_setting(&path, &chosen, "appearance").unwrap();
            assert_eq!(Settings::load_from(&path), chosen);
        }
    }

    #[test]
    fn a_fresh_file_follows_the_system_and_the_look_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let fresh = Settings::load_from(&path);
        assert_eq!(fresh, Settings::default());
        assert_eq!(fresh.appearance, Appearance::System);
        assert!(!path.exists(), "nothing written for a missing file");
        // A file without `theme` is not a pre-0.4.0-beta.4 choice.
        fs::write(&path, r#"{"font_size": 14}"#).unwrap();
        assert_eq!(Settings::load_from(&path).appearance, Appearance::System);
        assert!(disk(&path).get("appearance").is_none());

        let mut settings = fresh;
        let look = Look {
            appearance: Appearance::Dark,
            light_theme: "Paper".into(),
            dark_theme: "Nord".into(),
            accent: AccentSource::System,
        };
        let keys = settings.set_look(&look);
        assert_eq!(keys, ["appearance", "light_theme", "dark_theme", "accent"]);
        assert!(settings.set_look(&look).is_empty());
        for key in keys {
            save_setting(&path, &settings, key).unwrap();
        }
        let back = Settings::load_from(&path);
        assert_eq!(back.look(), look);
        assert_eq!(disk(&path)["font_size"], 14);
        assert!(disk(&path).get("theme").is_none(), "never written");
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let s: Settings = load(&dir.path().join("settings.json"));
        assert_eq!(s, Settings::default());
        let st: UiState = load(&dir.path().join("state.json"));
        assert_eq!(st, UiState::default());
    }

    #[test]
    fn corrupt_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for junk in ["", "{", "not json", "[1,2]", r#"{"font_size": "big"}"#] {
            fs::write(&path, junk).unwrap();
            assert_eq!(load::<Settings>(&path), Settings::default(), "{junk:?}");
        }
    }

    #[test]
    fn partial_file_keeps_given_fields_and_ignores_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{ "hotkey": "alt+Space", "theme": "light", "future": {"x": 1} }"#,
        )
        .unwrap();
        let s: Settings = load(&path);
        assert_eq!(s.hotkey, "alt+Space");
        assert_eq!(s.font_size, Settings::default().font_size);
        assert!(!s.hide_on_blur);
        assert!(s.show_format_bar, "the bar shows unless turned off");
        assert!(!s.format_bar_collapsed);
        assert!(!s.auto_size, "auto-size is opt-in");
    }

    #[test]
    fn save_then_load_round_trips_and_creates_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b/state.json");
        let state = UiState {
            last_note: Some("20261211-101500".into()),
            frame: Some([10.0, 20.5, 720.0, 440.0]),
        };
        save(&path, &state).unwrap();
        assert_eq!(load::<UiState>(&path), state);

        let settings = Settings {
            hotkey: "shift+alt+KeyM".into(),
            font_size: 16.0,
            hide_on_blur: true,
            show_format_bar: false,
            format_bar_collapsed: true,
            auto_size: true,
            theme: "Paper".into(),
            notes_dir: Some("/tmp/elsewhere/notes".into()),
            ..Settings::default()
        };
        let path = dir.path().join("settings.json");
        save(&path, &settings).unwrap();
        assert_eq!(load::<Settings>(&path), settings);
    }

    #[test]
    fn save_replaces_existing_file_and_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{ old and corrupt").unwrap();
        save(&path, &Settings::default()).unwrap();
        assert_eq!(load::<Settings>(&path), Settings::default());
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.json"]);
    }

    #[test]
    fn save_setting_changes_only_that_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let ours = Settings {
            font_size: 17.,
            ..Settings::default()
        };

        // Missing: written in full.
        save_setting(&path, &ours, "font_size").unwrap();
        assert_eq!(load::<Settings>(&path), ours);

        // Edited by hand since launch: those edits and unknown keys survive.
        fs::write(
            &path,
            r#"{"hotkey": "alt+Space", "font_size": 12, "future": [1]}"#,
        )
        .unwrap();
        save_setting(&path, &ours, "font_size").unwrap();
        let disk: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            disk,
            serde_json::json!({"hotkey": "alt+Space", "font_size": 17.0, "future": [1]})
        );
        let hidden = Settings {
            show_format_bar: false,
            ..ours.clone()
        };
        save_setting(&path, &hidden, "show_format_bar").unwrap();
        let disk: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(disk["show_format_bar"], false);
        assert_eq!(disk["font_size"], 17.0, "other fields untouched");

        // Broken: not rewritten.
        for junk in ["{ half", "[1, 2]"] {
            fs::write(&path, junk).unwrap();
            let err = save_setting(&path, &ours, "font_size").unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData, "{junk:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), junk);
        }
    }

    #[test]
    fn new_fields_default_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"hotkey": "alt+Space"}"#).unwrap();
        let s: Settings = load(&path);
        assert_eq!(s.theme, DEFAULT_THEME);
        assert!(s.custom_themes.is_empty());
        assert_eq!(s.notes_dir, None);
        assert_eq!(s.notes_dir(), crate::paths::notes_dir());
        let chosen = Settings {
            notes_dir: Some("/x/notes".into()),
            ..s
        };
        assert_eq!(chosen.notes_dir(), PathBuf::from("/x/notes"));
    }

    #[test]
    fn theme_hotkey_and_notes_dir_are_rewritten_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{"hotkey": "alt+Space", "theme": "Margin", "font_size": 12, "future": {"a": 1}}"#,
        )
        .unwrap();
        let mut ours = Settings {
            theme: "Paper".into(),
            hotkey: "ctrl+alt+KeyM".into(),
            notes_dir: Some("/tmp/n".into()),
            font_size: 20.,
            ..Settings::default()
        };
        let disk = || -> serde_json::Value {
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap()
        };

        save_setting(&path, &ours, "theme").unwrap();
        assert_eq!(
            disk(),
            serde_json::json!({"hotkey": "alt+Space", "theme": "Paper", "font_size": 12, "future": {"a": 1}})
        );
        save_setting(&path, &ours, "hotkey").unwrap();
        assert_eq!(disk()["hotkey"], "ctrl+alt+KeyM");
        assert_eq!(disk()["font_size"], 12, "untouched");
        save_setting(&path, &ours, "notes_dir").unwrap();
        assert_eq!(disk()["notes_dir"], "/tmp/n");
        ours.notes_dir = None;
        save_setting(&path, &ours, "notes_dir").unwrap();
        assert_eq!(disk()["notes_dir"], serde_json::Value::Null);
        assert_eq!(load::<Settings>(&path).notes_dir, None, "reset reads back");
        save_setting(&path, &ours, "custom_themes").unwrap();
        assert_eq!(disk()["custom_themes"], serde_json::json!([]));
        assert_eq!(disk()["future"], serde_json::json!({"a": 1}));
    }

    #[test]
    fn custom_themes_round_trip_and_rewrite_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"theme": "Mine", "future": 1}"#).unwrap();
        let mut theme = crate::material::builtin_themes().remove(0);
        theme.name = "Mine".into();
        theme.hue = 123.;
        let ours = Settings {
            theme: "Mine".into(),
            custom_themes: vec![theme.clone()],
            ..Settings::default()
        };
        save_setting(&path, &ours, "custom_themes").unwrap();
        let loaded: Settings = load(&path);
        assert_eq!(loaded.custom_themes, vec![theme]);
        assert_eq!(loaded.theme, "Mine");
        let disk: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(disk["future"], 1);
        assert!(disk.get("hotkey").is_none(), "only custom_themes was added");
    }

    #[test]
    fn one_bad_field_or_theme_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let text = r#"{
            "hotkey": 5,
            "font_size": 18,
            "theme": "Mine",
            "notes_dir": "/x/notes",
            "custom_themes": [
                {"name": "Mine", "hue": 10},
                {"name": "Broken", "hue": "red"},
                {"name": "Future", "mode": "Hologram"}
            ]
        }"#;
        fs::write(&path, text).unwrap();
        let s: Settings = load(&path);
        assert_eq!(s.hotkey, Settings::default().hotkey, "bad field: default");
        assert_eq!(s.font_size, 18.);
        assert_eq!(s.theme, "Mine");
        assert_eq!(s.notes_dir, Some(PathBuf::from("/x/notes")));
        let names: Vec<_> = s.custom_themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            ["Mine", "Future"],
            "only the broken theme is skipped"
        );
        assert_eq!(s.custom_themes[0].hue, 10.);
        assert_eq!(
            s.custom_themes[1].mode,
            crate::material::MaterialMode::Regular,
            "an unknown mode falls back"
        );

        // Writing the themes back would delete "Broken": refused, untouched.
        let err = save_setting(&path, &s, "custom_themes").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("custom_themes"), "{err}");
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        // A bad scalar holds nothing else: setting it replaces it.
        save_setting(&path, &s, "hotkey").unwrap();
        let disk: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(disk["hotkey"], "ctrl+cmd+KeyN");
        assert_eq!(disk["custom_themes"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn ensure_settings_file_writes_defaults_only_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Margin/settings.json");
        ensure_settings_file(&path).unwrap();
        assert_eq!(load::<Settings>(&path), Settings::default());
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"hotkey\""), "{text}");

        fs::write(&path, r#"{"font_size": 18}"#).unwrap();
        ensure_settings_file(&path).unwrap();
        assert_eq!(load::<Settings>(&path).font_size, 18.0);
    }
}
