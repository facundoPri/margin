//! The Settings panel (⌘,): appearance (System / Light / Dark, a theme for
//! each, the accent source, the theme editor), the formatting bar, the
//! global shortcut and the notes folder. It is the root of its own floating
//! panel over the note and fills it; Esc returns to the note.
//!
//! The view keeps the values it edits and reports every change as a
//! [`SettingsEvent`]; the workspace persists them and switches folders.
//! Appearance changes apply live through [`appearance::apply`], the hotkey
//! through [`hotkey::change`]. Colors are picked with the native color
//! panel ([`appearance::pick_color`]), presets or a hex field.

use std::path::{Path, PathBuf};

use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Context, DispatchPhase, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    KeyBinding, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Render, Rgba, ScrollHandle, SharedString, Subscription, Window, actions, canvas, div, fill,
    point, px, relative, size,
};

use crate::appearance;
use crate::icons::{Icon, icon};
use crate::material::{
    ColorRole, Hsl, Knob, MaterialMode, ThemeSpec, builtin_themes, format_hex, parse_hex,
};
use crate::settings::{AccentSource, Appearance, Look, Slot};
use crate::text_field::{TextField, TextFieldEvent};
use crate::tone::{Palette, shown_color};
use crate::{hotkey, theme, theme_list};

actions!(settings_panel, [Dismiss, FocusNext, FocusPrevious]);

pub const KEY_CONTEXT: &str = "SettingsPanel";

/// Registers the panel's key bindings; call once at startup.
pub fn init(cx: &mut App) {
    crate::text_field::init(cx);
    let c = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("escape", Dismiss, c),
        KeyBinding::new("cmd-,", Dismiss, c),
        KeyBinding::new("cmd-w", Dismiss, c),
        KeyBinding::new("tab", FocusNext, c),
        KeyBinding::new("shift-tab", FocusPrevious, c),
    ]);
}

// Metrics of the panel (theme.rs holds the shared ones).
const PAD_X: f32 = 16.;
const HEADER_HEIGHT: f32 = 40.;
const SECTION_GAP: f32 = 20.;
/// Line pitch of the panel's text: compact, like system settings.
const LINE_HEIGHT: f32 = 1.25;
const TEXT: f32 = 13.;
const SMALL_TEXT: f32 = 12.;
const VALUE_WIDTH: f32 = 40.;
const HINT_TEXT: f32 = 11.;
const HEX_FIELD_WIDTH: f32 = 80.;
const COLOR_SWATCH: f32 = 24.;
const PRESET_SWATCH: f32 = 16.;
const TOGGLE_WIDTH: f32 = 32.;
const TOGGLE_HEIGHT: f32 = 18.;
const PREVIEW_RADIUS: f32 = 10.;
const ROW_HEIGHT: f32 = 28.;
const BUTTON_HEIGHT: f32 = 24.;
const BUTTON_RADIUS: f32 = 6.;
const SWATCH_WIDTH: f32 = 60.;
const SWATCH_HEIGHT: f32 = 30.;
const CHIP_TEXT: f32 = 11.;
const SWATCH_RADIUS: f32 = 8.;
const SLIDER_HEIGHT: f32 = 20.;
const TRACK_HEIGHT: f32 = 4.;
const THUMB: f32 = 14.;
/// A knob's step for ← / → (⇧ for ten).
const KNOB_STEP: f32 = 1.;

/// How the editor names a color and what it says the color affects.
pub fn color_meta(role: ColorRole) -> (&'static str, &'static str) {
    match role {
        ColorRole::Material => ("Background", "The window and every surface on it"),
        ColorRole::Text => ("Text", "Body text and headings"),
        ColorRole::TextDim => ("Secondary", "Hints, meta text and the title"),
        ColorRole::Accent => ("Accent", "Caret, selection, links and bullets"),
        ColorRole::Result => ("Results", "The answers in the right margin"),
        ColorRole::CodeBg => ("Background", "Code blocks and inline code"),
        ColorRole::CodeText => ("Text", "Text inside code"),
        ColorRole::Task => ("Checkbox", "Task boxes and their check marks"),
    }
}

/// What to do with the notes when switching folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderSwitch {
    /// Move every note into the new folder, then use it.
    Move,
    /// Use the new folder as it is; the old notes stay where they are.
    Use,
}

pub enum SettingsEvent {
    /// The appearance, a slot's theme or the accent source changed (already
    /// applied).
    LookChanged(Look),
    /// The custom themes changed, and maybe the look with them (a theme
    /// created, renamed or deleted). `debounce`: a control is moving, so
    /// save once it settles.
    ThemesEdited {
        custom: Vec<ThemeSpec>,
        look: Look,
        debounce: bool,
    },
    /// The global hotkey is now this spec (already registered).
    HotkeyChanged(String),
    /// Ask for a folder (the workspace owns the open panel).
    PickNotesDir,
    /// Switch the notes to this folder.
    SwitchNotesDir {
        to: PathBuf,
        mode: FolderSwitch,
    },
    /// The formatting bar setting changed (persisted, applied live).
    FormatBarChanged(bool),
    /// The color panel closed: it may have had the keyboard.
    ColorPanelClosed,
    /// The color panel gave up the keyboard, maybe to another app: who has
    /// it now needs checking.
    ColorPanelResignedKey,
    OpenSettingsFile,
    Dismiss,
}

/// The values the panel opens with.
pub struct SettingsInit {
    pub look: Look,
    pub custom_themes: Vec<ThemeSpec>,
    pub hotkey: String,
    pub notes_dir: PathBuf,
    pub default_notes_dir: PathBuf,
    pub show_format_bar: bool,
}

pub struct SettingsView {
    builtins: Vec<ThemeSpec>,
    custom: Vec<ThemeSpec>,
    look: Look,
    /// The slot the theme tiles choose for and the editor edits.
    slot: Slot,
    /// Each custom theme as it was when the panel opened (or when it was
    /// created here): what a color's Restore goes back to.
    originals: Vec<ThemeSpec>,
    hotkey: String,
    /// Recording a shortcut: the keystroke interceptor.
    recording: Option<Subscription>,
    hotkey_error: Option<String>,
    notes_dir: PathBuf,
    default_notes_dir: PathBuf,
    /// A folder picked (or the default) waiting for Move / Just use.
    pending_dir: Option<PathBuf>,
    folder_status: Option<String>,
    /// The last change that could not be written to `settings.json`.
    save_error: Option<String>,
    renaming: Option<(Entity<TextField>, Subscription)>,
    rename_error: Option<String>,
    /// One hex field per color of the editor.
    hex_fields: Vec<(ColorRole, Entity<TextField>, Subscription)>,
    /// The color whose hex field holds text that is not a color.
    hex_error: Option<ColorRole>,
    /// The color the macOS color panel edits.
    picking: Option<ColorRole>,
    /// The color row under the pointer: the preview marks what it changes.
    hovered: Option<ColorRole>,
    show_format_bar: bool,
    dragging: Option<Knob>,
    scroll: ScrollHandle,
    focus_handle: FocusHandle,
    _release: Subscription,
}

impl EventEmitter<SettingsEvent> for SettingsView {}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SettingsView {
    /// What the panel asks its window for: compact; it adapts down to the
    /// note's minimum width and short heights (everything scrolls).
    pub const PREFERRED_SIZE: (f32, f32) = (440., 560.);

    pub fn new(init: SettingsInit, cx: &mut Context<Self>) -> Self {
        let builtins = builtin_themes();
        let slot = init.look.appearance.slot(appearance::system().dark);
        let spec = appearance::slot_theme(&init.look, slot, &builtins, &init.custom_themes);
        let hex_fields = ColorRole::ALL
            .into_iter()
            .map(|role| {
                let field = cx.new(|cx| TextField::new(&format_hex(shown_color(&spec, role)), cx));
                let subscription = cx.subscribe(&field, move |this, _, event, cx| match event {
                    TextFieldEvent::Changed(text) => this.set_hex(role, text, cx),
                    TextFieldEvent::Submit(_) | TextFieldEvent::Cancel => {
                        this.hex_error = None;
                        this.sync_hex_fields(cx);
                    }
                });
                (role, field, subscription)
            })
            .collect();
        // The shared color panel must not outlive its client.
        let release = cx.on_release(|this, cx| {
            if this.picking.is_some() {
                appearance::close_color_panel(cx);
            }
        });
        Self {
            hex_fields,
            hex_error: None,
            picking: None,
            hovered: None,
            show_format_bar: init.show_format_bar,
            builtins,
            originals: init.custom_themes.clone(),
            custom: init.custom_themes,
            look: init.look,
            slot,
            hotkey: init.hotkey,
            recording: None,
            hotkey_error: None,
            notes_dir: init.notes_dir,
            default_notes_dir: init.default_notes_dir,
            pending_dir: None,
            folder_status: None,
            save_error: None,
            renaming: None,
            rename_error: None,
            dragging: None,
            scroll: ScrollHandle::new(),
            focus_handle: cx.focus_handle(),
            _release: release,
        }
    }

    // ---- Queries ---------------------------------------------------------

    pub fn look(&self) -> &Look {
        &self.look
    }

    /// The slot the tiles and the editor work on.
    pub fn slot(&self) -> Slot {
        self.slot
    }

    /// The name of the theme in the edited slot.
    pub fn edited_theme(&self) -> &str {
        self.look.theme(self.slot)
    }

    pub fn custom_themes(&self) -> &[ThemeSpec] {
        &self.custom
    }

    /// The theme the editor shows, as stored (no macOS accent).
    pub fn edited_spec(&self) -> ThemeSpec {
        appearance::slot_theme(&self.look, self.slot, &self.builtins, &self.custom)
    }

    fn edited_is_builtin(&self) -> bool {
        theme_list::is_builtin(self.edited_theme(), &self.builtins)
    }

    /// The hex field of `role`'s color.
    pub fn hex_field(&self, role: ColorRole) -> Option<Entity<TextField>> {
        self.hex_fields
            .iter()
            .find(|(r, _, _)| *r == role)
            .map(|(_, field, _)| field.clone())
    }

    /// The color whose hex field holds something that is not a color.
    pub fn hex_error(&self) -> Option<ColorRole> {
        self.hex_error
    }

    /// The color the macOS color panel is editing.
    pub fn picking(&self) -> Option<ColorRole> {
        self.picking
    }

    pub fn show_format_bar(&self) -> bool {
        self.show_format_bar
    }

    pub fn hotkey(&self) -> &str {
        &self.hotkey
    }

    pub fn hotkey_error(&self) -> Option<&str> {
        self.hotkey_error.as_deref()
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn notes_dir(&self) -> &Path {
        &self.notes_dir
    }

    pub fn pending_notes_dir(&self) -> Option<&Path> {
        self.pending_dir.as_deref()
    }

    pub fn folder_status(&self) -> Option<&str> {
        self.folder_status.as_deref()
    }

    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    /// The workspace could not write a change to `settings.json`.
    pub fn settings_save_failed(&mut self, message: String, cx: &mut Context<Self>) {
        self.save_error = Some(message);
        cx.notify();
    }

    // ---- Appearance ------------------------------------------------------

    /// System, Light or Dark; the editor moves to the slot now showing.
    pub fn set_appearance(&mut self, value: Appearance, cx: &mut Context<Self>) {
        self.look.appearance = value;
        self.slot = value.slot(appearance::system().dark);
        self.look_changed(cx);
    }

    /// The accent from the theme or from macOS.
    pub fn set_accent_source(&mut self, source: AccentSource, cx: &mut Context<Self>) {
        self.look.accent = source;
        self.look_changed(cx);
    }

    /// Chooses which slot (the light or the dark theme) the tiles and the
    /// editor work on.
    pub fn set_slot(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if self.slot != slot {
            self.end_rename();
            self.slot = slot;
            self.hex_error = None;
            self.sync_hex_fields(cx);
            cx.notify();
        }
    }

    /// Puts `name` in the edited slot, live.
    pub fn select_theme(&mut self, name: &str, cx: &mut Context<Self>) {
        if theme_list::find(name, &self.builtins, &self.custom).is_none() {
            return;
        }
        self.end_rename();
        *self.look.theme_mut(self.slot) = name.to_owned();
        self.look_changed(cx);
    }

    fn look_changed(&mut self, cx: &mut Context<Self>) {
        self.cancel_recording(cx);
        appearance::apply(&self.look, &self.custom, cx);
        self.hex_error = None;
        self.sync_hex_fields(cx);
        cx.emit(SettingsEvent::LookChanged(self.look.clone()));
        cx.notify();
    }

    /// Duplicates the edited theme into a new custom theme in its slot.
    pub fn new_theme(&mut self, cx: &mut Context<Self>) {
        self.cancel_recording(cx);
        self.end_rename();
        let source = self.edited_spec();
        let name = theme_list::duplicate(&source, &self.builtins, &mut self.custom);
        self.originals.extend(self.custom.last().cloned());
        *self.look.theme_mut(self.slot) = name;
        self.themes_edited(false, cx);
    }

    /// Deletes a custom theme; a slot holding it gets its default back.
    pub fn delete_theme(&mut self, name: &str, cx: &mut Context<Self>) {
        if !theme_list::delete(name, &mut self.custom) {
            return;
        }
        self.cancel_recording(cx);
        self.end_rename();
        self.look
            .rename_theme(name, |slot| slot.default_theme().to_owned());
        self.themes_edited(false, cx);
    }

    /// Opens the name field for the edited (custom) theme.
    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edited_is_builtin() {
            return;
        }
        // The recording interceptor would swallow every key typed in the field.
        self.cancel_recording(cx);
        let field = cx.new(|cx| TextField::new(self.edited_theme(), cx));
        let subscription =
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Submit(name) => this.rename_edited(&name.clone(), window, cx),
                TextFieldEvent::Changed(_) => {}
                TextFieldEvent::Cancel => {
                    this.end_rename();
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }
            });
        window.focus(&field.focus_handle(cx), cx);
        self.renaming = Some((field, subscription));
        self.rename_error = None;
        cx.notify();
    }

    /// Renames the edited custom theme (both slots follow); on an invalid
    /// name the field stays open with the reason.
    pub fn rename_edited(&mut self, to: &str, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.edited_theme().to_owned();
        match theme_list::rename(&from, to, &self.builtins, &mut self.custom) {
            Ok(name) => {
                self.look.rename_theme(&from, |_| name.clone());
                if let Some(original) = self.originals.iter_mut().find(|t| t.name == from) {
                    original.name = name;
                }
                self.end_rename();
                window.focus(&self.focus_handle, cx);
                self.themes_edited(false, cx);
            }
            Err(err) => {
                self.rename_error = Some(err.to_string());
                cx.notify();
            }
        }
    }

    fn end_rename(&mut self) {
        self.renaming = None;
        self.rename_error = None;
    }

    /// Edits the edited custom theme and shows it live; `debounce` saves
    /// once a moving control settles. Built-in themes are read-only.
    fn edit_theme(
        &mut self,
        debounce: bool,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut ThemeSpec),
    ) {
        self.cancel_recording(cx);
        let name = self.edited_theme().to_owned();
        let Some(spec) = self.custom.iter_mut().find(|spec| spec.name == name) else {
            return;
        };
        let before = spec.clone();
        edit(spec);
        if *spec != before {
            self.themes_edited(debounce, cx);
        }
    }

    /// Sets the opacity or glass tint of the edited custom theme.
    pub fn set_knob(&mut self, knob: Knob, value: f32, cx: &mut Context<Self>) {
        self.edit_theme(true, cx, |spec| spec.set(knob, value));
    }

    /// Sets a color of the edited custom theme.
    pub fn set_color(&mut self, role: ColorRole, color: Hsl, cx: &mut Context<Self>) {
        self.edit_theme(true, cx, |spec| spec.set_color(role, color));
    }

    /// Makes an optional color automatic (derived from the background and
    /// the accent) again.
    pub fn set_automatic(&mut self, role: ColorRole, cx: &mut Context<Self>) {
        self.edit_theme(false, cx, |spec| spec.clear_color(role));
    }

    /// The color `role` had when the panel opened (or the theme was
    /// created): what Restore goes back to; `None` when it was automatic.
    pub fn original_color(&self, role: ColorRole) -> Option<Hsl> {
        self.originals
            .iter()
            .find(|t| t.name == self.edited_theme())
            .and_then(|t| t.color_of(role))
    }

    /// Puts `role` back to its color when the panel opened.
    pub fn restore_color(&mut self, role: ColorRole, cx: &mut Context<Self>) {
        let original = self.original_color(role);
        self.edit_theme(false, cx, |spec| match original {
            Some(color) => spec.set_color(role, color),
            None => spec.clear_color(role),
        });
    }

    /// Text typed in `role`'s hex field: a color applies live, anything else
    /// is flagged and changes nothing.
    pub fn set_hex(&mut self, role: ColorRole, text: &str, cx: &mut Context<Self>) {
        match parse_hex(text) {
            Some(color) => {
                if self.hex_error == Some(role) {
                    self.hex_error = None;
                }
                self.set_color(role, color, cx);
            }
            None => self.hex_error = Some(role),
        }
        cx.notify();
    }

    /// Opens the macOS color panel on `role`'s color; what is picked there
    /// applies live, like typing a hex.
    pub fn pick_color(&mut self, role: ColorRole, cx: &mut Context<Self>) {
        self.cancel_recording(cx);
        let color = shown_color(&self.edited_spec(), role);
        let view = cx.entity().downgrade();
        let closed = view.clone();
        let resigned = view.clone();
        // A swatch picked while the panel is open takes it over: no close
        // callback runs for the previous one, `picking` moves here.
        self.picking = Some(role);
        appearance::pick_color(
            color,
            move |color, cx| {
                view.update(cx, |this, cx| this.set_color(role, color, cx))
                    .ok();
            },
            move |cx| {
                closed
                    .update(cx, |this, cx| {
                        if this.picking == Some(role) {
                            this.picking = None;
                            cx.emit(SettingsEvent::ColorPanelClosed);
                            cx.notify();
                        }
                    })
                    .ok();
            },
            move |cx| {
                resigned
                    .update(cx, |_, cx| cx.emit(SettingsEvent::ColorPanelResignedKey))
                    .ok();
            },
        );
        cx.notify();
    }

    /// Shows the edited theme's colors in the hex fields. A field already
    /// spelling its color (`#f38` for `#ff3388`, mid-typing) is left alone.
    fn sync_hex_fields(&mut self, cx: &mut Context<Self>) {
        let spec = self.edited_spec();
        for (role, field, _) in &self.hex_fields {
            let hex = format_hex(shown_color(&spec, *role));
            field.update(cx, |field, cx| {
                if parse_hex(field.text()).map(format_hex) != Some(hex.clone()) {
                    field.set_text(&hex, cx);
                }
            });
        }
    }

    pub fn set_mode(&mut self, mode: MaterialMode, cx: &mut Context<Self>) {
        self.edit_theme(false, cx, |spec| spec.mode = mode);
    }

    /// The "Show formatting bar" switch.
    pub fn set_show_format_bar(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_format_bar != show {
            self.show_format_bar = show;
            cx.emit(SettingsEvent::FormatBarChanged(show));
            cx.notify();
        }
    }

    /// The formatting bar was shown or hidden elsewhere (⌘K).
    pub fn format_bar_shown(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_format_bar = show;
        cx.notify();
    }

    fn themes_edited(&mut self, debounce: bool, cx: &mut Context<Self>) {
        appearance::apply(&self.look, &self.custom, cx);
        self.sync_hex_fields(cx);
        cx.emit(SettingsEvent::ThemesEdited {
            custom: self.custom.clone(),
            look: self.look.clone(),
            debounce,
        });
        cx.notify();
    }

    // ---- Shortcut ----------------------------------------------------------

    /// Captures the next chord typed in the window as the global hotkey.
    pub fn start_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recording.is_some() {
            return;
        }
        self.end_rename();
        let view = cx.entity().downgrade();
        // Before any binding: the chord must not run a Margin command.
        let interceptor = cx.intercept_keystrokes(move |event, _window, cx| {
            let keystroke = event.keystroke.clone();
            if view
                .update(cx, |this, cx| this.record(&keystroke, cx))
                .is_ok()
            {
                cx.stop_propagation();
            }
        });
        self.recording = Some(interceptor);
        self.hotkey_error = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    pub fn cancel_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording.take().is_some() {
            self.hotkey_error = None;
            cx.notify();
        }
    }

    /// A keystroke while recording: Esc cancels, bare modifiers wait for a
    /// key, anything else is validated and registered live. A rejected chord
    /// shows why and keeps recording.
    pub fn record(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        if self.recording.is_none() {
            return;
        }
        let key = keystroke.key.as_str();
        if key == "escape" && !keystroke.modifiers.modified() {
            self.cancel_recording(cx);
            return;
        }
        if matches!(
            key,
            "shift" | "control" | "alt" | "platform" | "function" | "fn" | "capslock"
        ) {
            return;
        }
        let result = match hotkey::keystroke_spec(keystroke) {
            Some(spec) => hotkey::change(&spec, cx),
            None => Err(hotkey::HotkeyError::Unsupported),
        };
        match result {
            Ok(spec) => {
                self.recording = None;
                self.hotkey_error = None;
                self.hotkey = spec.clone();
                cx.emit(SettingsEvent::HotkeyChanged(spec));
            }
            Err(err) => self.hotkey_error = Some(err.to_string()),
        }
        cx.notify();
    }

    // ---- Notes folder ------------------------------------------------------

    /// A folder was picked: ask whether to move the notes there.
    pub fn offer_notes_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.cancel_recording(cx);
        self.folder_status = None;
        self.pending_dir = if same_dir(&dir, &self.notes_dir) {
            self.folder_status = Some("Margin already uses that folder.".into());
            None
        } else {
            Some(dir)
        };
        cx.notify();
    }

    pub fn reset_notes_dir(&mut self, cx: &mut Context<Self>) {
        self.offer_notes_dir(self.default_notes_dir.clone(), cx);
    }

    /// Answers the pending question.
    pub fn confirm_notes_dir(&mut self, mode: FolderSwitch, cx: &mut Context<Self>) {
        self.cancel_recording(cx);
        if let Some(to) = self.pending_dir.take() {
            cx.emit(SettingsEvent::SwitchNotesDir { to, mode });
            cx.notify();
        }
    }

    pub fn cancel_notes_dir(&mut self, cx: &mut Context<Self>) {
        self.cancel_recording(cx);
        self.pending_dir = None;
        cx.notify();
    }

    /// The workspace finished a switch (or failed, with the reason).
    pub fn notes_dir_switched(
        &mut self,
        result: Result<(PathBuf, String), String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok((dir, status)) => {
                self.notes_dir = dir;
                self.folder_status = Some(status);
            }
            Err(err) => self.folder_status = Some(err),
        }
        cx.notify();
    }

    // ---- Actions -----------------------------------------------------------

    fn dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::Dismiss);
    }

    fn focus_next(&mut self, _: &FocusNext, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_next(cx);
    }

    fn focus_previous(&mut self, _: &FocusPrevious, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_prev(cx);
    }

    // ---- Rendering ---------------------------------------------------------

    fn render_header(&self) -> impl IntoElement {
        div()
            .flex_none()
            .h(px(HEADER_HEIGHT))
            .pl(px(PAD_X))
            .pr(px(PAD_X - 8.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(theme::hairline())
            .child(
                div()
                    .text_size(px(theme::POPOVER_FIELD_TEXT))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child("Settings"),
            )
            .child(
                crate::workspace::icon_button(
                    "settings-close",
                    Icon::CircleX,
                    "Close",
                    Some("esc"),
                )
                .tab_index(0)
                .focus_visible(|s| s.bg(theme::pressed()))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Dismiss), cx)),
            )
    }

    /// Appearance, the two theme slots and the accent; then the tiles for
    /// the edited slot, the preview and the editor.
    fn render_appearance(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let appearance = segmented(
            "appearance",
            [
                (Appearance::System, "System"),
                (Appearance::Light, "Light"),
                (Appearance::Dark, "Dark"),
            ],
            self.look.appearance,
            cx,
            |this, value, cx| this.set_appearance(value, cx),
        );
        let accent = segmented(
            "accent",
            [
                (AccentSource::Theme, "Theme"),
                (AccentSource::System, "macOS"),
            ],
            self.look.accent,
            cx,
            |this, value, cx| this.set_accent_source(value, cx),
        );
        let showing = self.look.appearance.slot(appearance::system().dark);
        let slots = segmented(
            "slot",
            Slot::ALL.map(|slot| {
                let mark = if slot == showing { " ·" } else { "" };
                let name = self.look.theme(slot);
                let text: SharedString = match slot {
                    Slot::Light => format!("☀ {name}{mark}"),
                    Slot::Dark => format!("☾ {name}{mark}"),
                }
                .into();
                (slot, text)
            }),
            self.slot,
            cx,
            |this, slot, cx| this.set_slot(slot, cx),
        );
        section("Appearance")
            .child(control_row(
                "Appearance",
                "System follows macOS, Auto included",
                appearance,
            ))
            .child(control_row(
                "Accent",
                "The theme’s accent, or the macOS one",
                accent,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(label_with_hint(
                        "Themes",
                        "Choose a slot, then a theme for it (· is showing now)",
                    ))
                    .child(slots),
            )
            .child(self.render_theme_tiles(cx))
            .children(self.render_name_row(cx))
            .child(render_preview(&self.preview_palette(), self.marked_role()))
            .child(self.render_editor(cx))
    }

    /// The edited theme as it would be painted now (macOS accent, Reduce
    /// Transparency), for the preview.
    fn preview_palette(&self) -> Palette {
        Palette::derive(&appearance::painted(
            self.edited_spec(),
            self.look.accent,
            appearance::system(),
        ))
    }

    /// The color the preview marks: the one being picked, else the row
    /// under the pointer.
    fn marked_role(&self) -> Option<ColorRole> {
        self.picking.or(self.hovered)
    }

    fn render_theme_tiles(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let edited = self.edited_theme();
        let chips = self
            .builtins
            .iter()
            .chain(&self.custom)
            .enumerate()
            .map(|(ix, spec)| {
                let name = spec.name.clone();
                theme_chip(ix, spec, spec.name == edited)
                    .on_click(cx.listener(move |this, _, _, cx| this.select_theme(&name, cx)))
            });
        let new_chip = div()
            .id("new-theme")
            .tab_index(0)
            .flex_none()
            .w(px(SWATCH_WIDTH))
            .flex()
            .flex_col()
            .gap(px(5.))
            .cursor_pointer()
            .child(
                div()
                    .h(px(SWATCH_HEIGHT))
                    .rounded(px(SWATCH_RADIUS))
                    .border_1()
                    .border_dashed()
                    .border_color(theme::popover_border())
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(theme::hover()))
                    .child(icon(Icon::Plus).size(px(14.)).text_color(theme::text_dim())),
            )
            .child(chip_caption("New Theme", false))
            .focus_visible(|s| s.bg(theme::pressed()))
            .rounded(px(SWATCH_RADIUS))
            .on_click(cx.listener(|this, _, _, cx| this.new_theme(cx)));
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(chips)
            .child(new_chip)
    }

    /// The custom theme's name with Rename and Delete, or the rename field;
    /// `None` for a built-in.
    fn render_name_row(&self, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        if self.edited_is_builtin() {
            return None;
        }
        let row =
            match &self.renaming {
                Some((field, _)) => {
                    let field = field.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().min_w_0().flex().child(field.clone()))
                        .child(button("rename-save", "Save", true).on_click(cx.listener(
                            move |this, _, window, cx| {
                                let text = field.read(cx).text().to_owned();
                                this.rename_edited(&text, window, cx)
                            },
                        )))
                }
                None => {
                    let name = self.edited_theme().to_owned();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(TEXT))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .child(name.clone()),
                        )
                        .child(button("rename-theme", "Rename", false).on_click(
                            cx.listener(|this, _, window, cx| this.start_rename(window, cx)),
                        ))
                        .child(button("delete-theme", "Delete", false).on_click(
                            cx.listener(move |this, _, _, cx| this.delete_theme(&name, cx)),
                        ))
                }
            };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(row)
                .children(self.rename_error.clone().map(error_line)),
        )
    }

    fn render_editor_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.show_format_bar;
        let toggle = div()
            .id("format-bar-toggle")
            .tab_index(0)
            .flex_none()
            .w(px(TOGGLE_WIDTH))
            .h(px(TOGGLE_HEIGHT))
            .p(px(2.))
            .flex()
            .when(on, |t| t.justify_end())
            .rounded_full()
            .cursor_pointer()
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .focus_visible(|s| s.border_color(theme::text()))
            .bg(if on {
                theme::accent()
            } else {
                theme::pressed()
            })
            .child(div().size(px(TOGGLE_HEIGHT - 6.)).rounded_full().bg(if on {
                theme::check_mark()
            } else {
                theme::text_dim()
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.set_show_format_bar(!on, cx)));
        section("Editor").child(control_row(
            "Show formatting bar",
            "The formatting buttons over the note; ⌘K toggles it too",
            toggle,
        ))
    }

    /// The color controls of a custom theme; for a built-in, the offer to
    /// duplicate it.
    fn render_editor(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        if self.edited_is_builtin() {
            return div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(note(format!(
                    "{} is built in. Duplicate it to change its colors.",
                    self.edited_theme()
                )))
                .child(
                    button("duplicate-theme", "Duplicate to Edit", false)
                        .on_click(cx.listener(|this, _, _, cx| this.new_theme(cx))),
                )
                .into_any_element();
        }
        let spec = self.edited_spec();
        let colors = |roles: &[ColorRole], cx: &mut Context<Self>| -> Vec<gpui_kit::AnyElement> {
            roles
                .iter()
                .map(|&role| self.render_color(&spec, role, cx))
                .collect()
        };
        let mode = segmented(
            "mode",
            [
                (MaterialMode::Clear, "Clear"),
                (MaterialMode::Regular, "Regular"),
                (MaterialMode::Solid, "Solid"),
            ],
            spec.mode,
            cx,
            |this, mode, cx| this.set_mode(mode, cx),
        );
        let mut window_group = vec![
            control_row("Material", "How the window background is made", mode).into_any_element(),
        ];
        window_group.extend(colors(&[ColorRole::Material], cx));
        let glass_group = spec.glass().then(|| {
            group(
                "Glass",
                vec![
                    self.render_knob(
                        &spec,
                        Knob::Opacity,
                        ("Opacity", "How much of the desktop shows through"),
                        cx,
                    ),
                    self.render_knob(
                        &spec,
                        Knob::Tint,
                        ("Glass tint", "The color of the native glass"),
                        cx,
                    ),
                ],
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(group("Window", window_group))
            .children(glass_group)
            .child(group(
                "Text",
                colors(&[ColorRole::Text, ColorRole::TextDim], cx),
            ))
            .child(group("Accent", colors(&[ColorRole::Accent], cx)))
            .child(group("Math results", colors(&[ColorRole::Result], cx)))
            .child(group(
                "Code",
                colors(&[ColorRole::CodeBg, ColorRole::CodeText], cx),
            ))
            .child(group("Tasks", colors(&[ColorRole::Task], cx)))
            .child(note(
                "Restore puts a color back to what it was when Settings opened.",
            ))
            .into_any_element()
    }

    /// Opacity or glass tint: a labelled slider with its value; ← / → step
    /// it once focused.
    fn render_knob(
        &self,
        spec: &ThemeSpec,
        knob: Knob,
        (name, hint): (&'static str, &'static str),
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let value = spec.value(knob);
        div()
            .flex()
            .flex_col()
            .child(label_with_hint(name, hint))
            .child(
                div()
                    .id(SharedString::from(format!("knob-{knob:?}")))
                    .tab_index(0)
                    .rounded(px(BUTTON_RADIUS))
                    .border_1()
                    .border_color(gpui_kit::transparent_black())
                    .focus_visible(|s| s.border_color(theme::accent()))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        let step = if event.keystroke.modifiers.shift {
                            10. * KNOB_STEP
                        } else {
                            KNOB_STEP
                        };
                        let delta = match event.keystroke.key.as_str() {
                            "left" | "down" => -step,
                            "right" | "up" => step,
                            _ => return,
                        };
                        let value = this.edited_spec().value(knob) + delta;
                        this.set_knob(knob, value, cx);
                        cx.stop_propagation();
                    }))
                    .flex()
                    .items_center()
                    .h(px(SLIDER_HEIGHT + 4.))
                    .child(self.slider(knob, value, cx))
                    .child(
                        div()
                            .flex_none()
                            .w(px(VALUE_WIDTH))
                            .text_right()
                            .text_size(px(SMALL_TEXT))
                            .text_color(theme::text_dim())
                            .child(format!("{value:.0}%")),
                    ),
            )
            .into_any_element()
    }

    /// A color: its name and what it affects, a swatch that opens the macOS
    /// color panel, the hex field (applies live), Restore when it changed,
    /// and a row of presets (plus Automatic for the optional ones).
    fn render_color(
        &self,
        spec: &ThemeSpec,
        role: ColorRole,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let (name, hint) = color_meta(role);
        let shown = shown_color(spec, role);
        let automatic = spec.color_of(role).is_none();
        let changed = spec.color_of(role) != self.original_color(role);
        let picking = self.picking == Some(role);
        let swatch = div()
            .id(SharedString::from(format!("pick-{role:?}")))
            .tab_index(0)
            .flex_none()
            .size(px(COLOR_SWATCH))
            .rounded(px(6.))
            .bg(shown.to_hsla(1.))
            .border_1()
            .border_color(if picking {
                theme::accent()
            } else {
                theme::popover_border()
            })
            .cursor_pointer()
            .focus_visible(|s| s.border_2().border_color(theme::accent()))
            .on_click(cx.listener(move |this, _, _, cx| this.pick_color(role, cx)));
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(label_with_hint(name, hint).flex_1().min_w_0())
            .child(swatch)
            .children(
                self.hex_field(role)
                    .map(|field| div().flex_none().w(px(HEX_FIELD_WIDTH)).flex().child(field)),
            )
            .when(changed, |row| {
                row.child(
                    button_id(
                        SharedString::from(format!("restore-{role:?}")),
                        "Restore",
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.restore_color(role, cx))),
                )
            });
        let presets = role.presets().iter().map(|&rgb| {
            let color = Hsl::from_rgb(rgb);
            let selected = !automatic && format_hex(color) == format_hex(shown);
            div()
                .id(SharedString::from(format!("preset-{role:?}-{rgb:06x}")))
                .tab_index(0)
                .flex_none()
                .size(px(PRESET_SWATCH))
                .rounded_full()
                .bg(color.to_hsla(1.))
                .border_1()
                .border_color(if selected {
                    theme::text()
                } else {
                    theme::popover_border()
                })
                .cursor_pointer()
                .focus_visible(|s| s.border_2().border_color(theme::accent()))
                .on_click(cx.listener(move |this, _, _, cx| this.set_color(role, color, cx)))
        });
        let auto_chip = role.optional().then(|| {
            div()
                .id(SharedString::from(format!("auto-{role:?}")))
                .tab_index(0)
                .flex_none()
                .h(px(PRESET_SWATCH + 2.))
                .px(px(7.))
                .flex()
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(if automatic {
                    theme::text()
                } else {
                    theme::popover_border()
                })
                .text_size(px(HINT_TEXT))
                .text_color(if automatic {
                    theme::text()
                } else {
                    theme::text_dim()
                })
                .cursor_pointer()
                .focus_visible(|s| s.border_color(theme::accent()))
                .child("Auto")
                .on_click(cx.listener(move |this, _, _, cx| this.set_automatic(role, cx)))
        });
        div()
            .id(SharedString::from(format!("color-{role:?}")))
            .flex()
            .flex_col()
            .gap(px(5.))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let now = if *hovered {
                    Some(role)
                } else if this.hovered == Some(role) {
                    None
                } else {
                    this.hovered
                };
                if this.hovered != now {
                    this.hovered = now;
                    cx.notify();
                }
            }))
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .children(presets)
                    .children(auto_chip),
            )
            .when(self.hex_error == Some(role), |el| {
                el.child(error_line("Not a color: type a hex like #5fd4ae.".into()))
            })
            .into_any_element()
    }

    /// A track with an accent fill and a round thumb; press or drag anywhere
    /// on it to set the value (0–100).
    fn slider(&self, knob: Knob, value: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity().downgrade();
        let fraction = (value / 100.).clamp(0., 1.);
        let track_color: Hsla = theme::hover().into();
        let fill_color: Hsla = theme::accent().into();
        let thumb_color: Hsla = theme::text().into();
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<gpui_kit::Pixels>, _, window, _| {
                let left = bounds.left().as_f32();
                let width = bounds.size.width.as_f32();
                let mid = bounds.center().y.as_f32();
                let track = Bounds::new(
                    point(px(left), px(mid - TRACK_HEIGHT / 2.)),
                    size(px(width), px(TRACK_HEIGHT)),
                );
                window.paint_quad(fill(track, track_color).corner_radii(px(TRACK_HEIGHT / 2.)));
                let thumb_x = left + THUMB / 2. + fraction * (width - THUMB).max(0.);
                let filled = Bounds::new(track.origin, size(px(thumb_x - left), px(TRACK_HEIGHT)));
                window.paint_quad(fill(filled, fill_color).corner_radii(px(TRACK_HEIGHT / 2.)));
                let thumb = Bounds::new(
                    point(px(thumb_x - THUMB / 2.), px(mid - THUMB / 2.)),
                    size(px(THUMB), px(THUMB)),
                );
                window.paint_quad(fill(thumb, thumb_color).corner_radii(px(THUMB / 2.)));

                let value_at = move |x: f32| slider_value(x, left, width, 100.);
                window.on_mouse_event({
                    let view = view.clone();
                    move |event: &MouseDownEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && event.button == MouseButton::Left
                            && bounds.contains(&event.position)
                        {
                            view.update(cx, |this, cx| {
                                this.dragging = Some(knob);
                                this.set_knob(knob, value_at(event.position.x.as_f32()), cx);
                            })
                            .ok();
                            cx.stop_propagation();
                        }
                    }
                });
                window.on_mouse_event({
                    let view = view.clone();
                    move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble
                            && event.pressed_button == Some(MouseButton::Left)
                        {
                            view.update(cx, |this, cx| {
                                if this.dragging == Some(knob) {
                                    this.set_knob(knob, value_at(event.position.x.as_f32()), cx);
                                }
                            })
                            .ok();
                        }
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        view.update(cx, |this, _| {
                            if this.dragging == Some(knob) {
                                this.dragging = None;
                            }
                        })
                        .ok();
                    }
                });
            },
        )
        .flex_1()
        .min_w_0()
        .h(px(SLIDER_HEIGHT))
        .cursor_pointer()
    }

    fn render_shortcut(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let recording = self.is_recording();
        let registered = hotkey::current(cx);
        let chord = div()
            .id("hotkey-chord")
            .flex_none()
            .h(px(BUTTON_HEIGHT))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(BUTTON_RADIUS))
            .border_1()
            .text_size(px(TEXT))
            .when(recording, |chord| {
                chord
                    .border_color(theme::accent())
                    .bg(theme::accent_wash())
                    .text_color(theme::accent())
                    .child("Type a shortcut…")
            })
            .when(!recording, |chord| {
                chord
                    .border_color(theme::hairline())
                    .bg(theme::hover())
                    .text_color(theme::text())
                    .child(hotkey::label(&self.hotkey))
            });
        let action = if recording {
            button("hotkey-cancel", "Cancel", false)
                .on_click(cx.listener(|this, _, _, cx| this.cancel_recording(cx)))
        } else {
            button("hotkey-record", "Record", false)
                .on_click(cx.listener(|this, _, window, cx| this.start_recording(window, cx)))
        };
        let hint = if let Some(err) = &self.hotkey_error {
            Some(error_line(err.clone()).into_any_element())
        } else if recording {
            Some(note("Press ⌘, ⌃ or ⌥ with a key. Esc cancels.").into_any_element())
        } else if registered.is_none() {
            Some(
                error_line("Not active: another app may use it. Record a new one.".into())
                    .into_any_element(),
            )
        } else {
            None
        };
        section("Shortcut")
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(TEXT))
                            .child("Show and hide Margin"),
                    )
                    .child(chord)
                    .child(action),
            )
            .children(hint)
    }

    fn render_folder(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_default = same_dir(&self.notes_dir, &self.default_notes_dir);
        let path = div()
            .id("notes-dir")
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis_start()
            .text_size(px(TEXT))
            .child(display_path(&self.notes_dir));
        let mut body = section("Notes Folder").child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(path)
                .child(
                    button("choose-notes-dir", "Choose…", false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.cancel_recording(cx);
                            this.folder_status = None;
                            cx.emit(SettingsEvent::PickNotesDir);
                        },
                    )),
                )
                .when(!is_default, |row| {
                    row.child(
                        button("reset-notes-dir", "Use Default", false)
                            .on_click(cx.listener(|this, _, _, cx| this.reset_notes_dir(cx))),
                    )
                }),
        );
        if let Some(pending) = &self.pending_dir {
            body = body.child(
                div()
                    .id("notes-dir-question")
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(10.))
                    .rounded(px(SWATCH_RADIUS))
                    .bg(theme::accent_wash())
                    .border_1()
                    .border_color(theme::hairline())
                    .child(
                        div()
                            .text_size(px(TEXT))
                            .child(format!("Switch to {}?", display_path(pending))),
                    )
                    .child(note(
                        "Move your notes there, or use the folder as it is and leave them here.",
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(button("move-notes", "Move My Notes", true).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.confirm_notes_dir(FolderSwitch::Move, cx)
                                }),
                            ))
                            .child(button("use-notes-dir", "Just Use It", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.confirm_notes_dir(FolderSwitch::Use, cx)
                                }),
                            ))
                            .child(
                                button("cancel-notes-dir", "Cancel", false).on_click(
                                    cx.listener(|this, _, _, cx| this.cancel_notes_dir(cx)),
                                ),
                            ),
                    ),
            );
        }
        body.children(self.folder_status.clone().map(note))
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let link = div()
            .id("open-settings-file")
            .tab_index(0)
            .flex_none()
            .text_size(px(SMALL_TEXT))
            .text_color(theme::text_dim())
            .cursor_pointer()
            .hover(|s| s.text_color(theme::text()))
            .focus_visible(|s| s.text_color(theme::accent()).underline())
            .child("Open settings.json")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenSettingsFile)));
        // The panel's window is all Settings: the fill covers it, over the
        // window's glass (opaque in Solid and under Reduce Transparency).
        div()
            .id("settings")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::focus_next))
            .on_action(cx.listener(Self::focus_previous))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::sheet_bg())
            .line_height(relative(LINE_HEIGHT))
            .text_color(theme::text())
            .child(self.render_header())
            .child(
                div()
                    .id("settings-scroll")
                    .debug_selector(|| "settings-scroll".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .px(px(PAD_X))
                            .pt(px(12.))
                            .pb(px(16.))
                            .flex()
                            .flex_col()
                            .gap(px(SECTION_GAP))
                            .child(self.render_appearance(cx))
                            .child(self.render_editor_settings(cx))
                            .child(self.render_shortcut(cx))
                            .child(self.render_folder(cx))
                            .children(self.save_error.clone().map(error_line))
                            .child(link),
                    ),
            )
    }
}

// ---- Pieces ------------------------------------------------------------------

/// The value under `x` on a slider spanning `left..left + width`: the thumb's
/// center travels from `left + THUMB/2` to `left + width - THUMB/2`. Whole
/// units, clamped to `0..=max`.
pub fn slider_value(x: f32, left: f32, width: f32, max: f32) -> f32 {
    let travel = (width - THUMB).max(1.);
    let fraction = ((x - left - THUMB / 2.) / travel).clamp(0., 1.);
    (fraction * max).round()
}

/// `~/…` for paths in the home folder.
fn display_path(path: &Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

fn section(title: &'static str) -> gpui_kit::Div {
    div().flex().flex_col().gap(px(10.)).child(
        div()
            .text_size(px(theme::POPOVER_HEADER_TEXT))
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(theme::text_dim())
            .child(title.to_uppercase()),
    )
}

/// A control's name with one line on what it affects.
fn label_with_hint(name: &'static str, hint: &'static str) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .text_size(px(SMALL_TEXT + 0.5))
                .text_color(theme::text())
                .child(name),
        )
        .child(
            div()
                .text_size(px(HINT_TEXT))
                .text_color(theme::text_dim())
                .truncate()
                .child(hint),
        )
}

/// A labelled row: name and hint on the left, the control on the right;
/// the control wraps under the label when the panel is narrow.
fn control_row(name: &'static str, hint: &'static str, control: impl IntoElement) -> gpui_kit::Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .min_h(px(ROW_HEIGHT))
        .child(label_with_hint(name, hint).flex_1().min_w(px(140.)))
        .child(control)
}

/// A titled group of the theme editor.
fn group(title: &'static str, rows: Vec<gpui_kit::AnyElement>) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .pt(px(6.))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(theme::text_dim())
                .child(title),
        )
        .children(rows)
}

/// A segmented control: one segment per value, the chosen one raised;
/// each segment is a tab stop (Enter / Space choose it).
fn segmented<T: Copy + PartialEq + std::fmt::Debug + 'static>(
    id: &'static str,
    options: impl IntoIterator<Item = (T, impl Into<SharedString>)>,
    chosen: T,
    cx: &mut Context<SettingsView>,
    choose: impl Fn(&mut SettingsView, T, &mut Context<SettingsView>) + Copy + 'static,
) -> gpui_kit::Div {
    div()
        .flex()
        .flex_none()
        .max_w_full()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(BUTTON_RADIUS + 2.))
        .bg(theme::hover())
        .children(options.into_iter().map(|(value, text)| {
            let selected = value == chosen;
            div()
                .id(SharedString::from(format!("{id}-{value:?}").to_lowercase()))
                .tab_index(0)
                .min_w_0()
                .h(px(BUTTON_HEIGHT - 2.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(px(BUTTON_RADIUS))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .text_size(px(SMALL_TEXT))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .cursor_pointer()
                .focus_visible(|s| s.border_color(theme::accent()))
                .when(selected, |b| {
                    b.bg(theme::pressed()).text_color(theme::text())
                })
                .when(!selected, |b| {
                    b.text_color(theme::text_dim())
                        .hover(|s| s.text_color(theme::text()))
                })
                .child(text.into())
                .on_click(cx.listener(move |this, _, _, cx| choose(this, value, cx)))
        }))
}

/// Outlines a part of the preview while its color is being edited.
fn marked(el: gpui_kit::Div, on: bool, p: &Palette) -> gpui_kit::Div {
    el.border_1().rounded(px(4.)).border_color(if on {
        p.text
    } else {
        gpui_kit::transparent_black().into()
    })
}

/// A short sample note in `p` (the edited theme): heading, meta line, a
/// done task, an open one with a link, inline code, a selection and the
/// caret, a math line and a code block. `mark` outlines what that color
/// changes.
fn render_preview(p: &Palette, mark: Option<ColorRole>) -> gpui_kit::Stateful<gpui_kit::Div> {
    let is = |role| mark == Some(role);
    let box_size = px(theme::CHECKBOX_SIZE);
    let task = |done: bool, text: gpui_kit::AnyElement| {
        let check = div()
            .flex_none()
            .size(box_size)
            .rounded(px(theme::CHECKBOX_RADIUS))
            .flex()
            .items_center()
            .justify_center()
            .when(done, |b| {
                b.bg(Hsla::from(p.checkbox).opacity(theme::CHECKED_OPACITY))
                    .text_size(px(10.))
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .text_color(p.check_mark)
                    .child("✓")
            })
            .when(!done, |b| {
                b.border(px(theme::CHECKBOX_STROKE))
                    .border_color(p.checkbox_stroke)
            });
        div()
            .flex()
            .items_center()
            .gap(px(theme::LIST_MARKER_GAP))
            .child(marked(div().p(px(1.)), is(ColorRole::Task), p).child(check))
            .child(
                div()
                    .when(done, |t| t.opacity(theme::CHECKED_OPACITY))
                    .child(text),
            )
    };
    let mono = |el: gpui_kit::Div| {
        el.font_family(theme::MONO_FONT)
            .text_size(px(12.))
            .text_color(p.code_text)
    };
    let accent_marked = is(ColorRole::Accent);
    let run = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .child("Run")
        .child(
            marked(
                mono(div()),
                is(ColorRole::CodeBg) || is(ColorRole::CodeText),
                p,
            )
            .px(px(4.))
            .bg(p.inline_code_bg)
            .child("trip.sh"),
        )
        .child(
            marked(div(), accent_marked, p)
                .flex()
                .items_center()
                .child(div().rounded(px(2.)).bg(p.selection).child("first"))
                .child(div().w(px(1.5)).h(px(15.)).bg(p.accent)),
        );
    let book = div().flex().gap(px(4.)).child("Book").child(
        marked(div(), accent_marked, p)
            .text_color(p.accent)
            .child("the cabin"),
    );
    let surface: Rgba = p.surface_estimate;
    div()
        .id("theme-preview")
        .debug_selector(|| "theme-preview".into())
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(PREVIEW_RADIUS))
        .bg(surface)
        .border_1()
        .border_color(if is(ColorRole::Material) {
            p.text
        } else {
            p.hairline
        })
        .text_size(px(TEXT))
        .text_color(p.text)
        .child(
            marked(div(), is(ColorRole::Text), p)
                .text_size(px(15.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child("Weekend"),
        )
        .child(
            marked(div(), is(ColorRole::TextDim), p)
                .text_size(px(SMALL_TEXT))
                .text_color(p.text_dim)
                .child("Saturday · 3 things"),
        )
        .child(task(true, book.into_any_element()))
        .child(task(false, run.into_any_element()))
        .child(
            div()
                .flex()
                .justify_between()
                .child("Fuel 3 × 42.50")
                .child(
                    marked(div(), is(ColorRole::Result), p)
                        .text_color(p.result)
                        .child("127.50"),
                ),
        )
        .child(
            marked(
                mono(div()),
                is(ColorRole::CodeBg) || is(ColorRole::CodeText),
                p,
            )
            .px(px(8.))
            .py(px(5.))
            .rounded(px(6.))
            .bg(p.code_bg)
            .when(!is(ColorRole::CodeBg) && !is(ColorRole::CodeText), |el| {
                el.border_color(p.code_border)
            })
            .truncate()
            .child("let fuel = 3 * 42.5;"),
        )
}

fn note(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_size(px(SMALL_TEXT))
        .text_color(theme::text_dim())
        .child(text.into())
}

fn error_line(text: String) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(SMALL_TEXT))
        .text_color(theme::text())
        .child(
            icon(Icon::CircleX)
                .flex_none()
                .size(px(13.))
                .text_color(theme::accent()),
        )
        .child(text)
}

/// A small text button; `primary` ones wear the accent.
fn button(
    id: &'static str,
    text: &'static str,
    primary: bool,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    button_id(id.into(), text, primary)
}

fn button_id(
    id: SharedString,
    text: &'static str,
    primary: bool,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .tab_index(0)
        .flex_none()
        .h(px(BUTTON_HEIGHT))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(px(BUTTON_RADIUS))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(|s| s.border_color(theme::accent()))
        .text_size(px(SMALL_TEXT))
        .cursor_pointer()
        .when(primary, |b| {
            b.bg(theme::accent_wash())
                .text_color(theme::accent())
                .hover(|s| s.bg(theme::selection()))
        })
        .when(!primary, |b| {
            b.bg(theme::hover())
                .text_color(theme::text())
                .hover(|s| s.bg(theme::pressed()))
        })
        .child(text)
}

/// A theme as a swatch of its material with its accent and result colors,
/// and its name; the chosen one is ringed in the accent.
fn theme_chip(ix: usize, spec: &ThemeSpec, selected: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    let material = spec.color(1.);
    let dot = |color: Hsla| div().size(px(9.)).rounded_full().bg(color);
    div()
        .id(("theme", ix))
        .tab_index(0)
        .flex_none()
        .w(px(SWATCH_WIDTH))
        .flex()
        .flex_col()
        .gap(px(5.))
        .cursor_pointer()
        .rounded(px(SWATCH_RADIUS))
        .focus_visible(|s| s.bg(theme::pressed()))
        .child(
            div()
                .relative()
                .h(px(SWATCH_HEIGHT))
                .rounded(px(SWATCH_RADIUS))
                .bg(material)
                .border_1()
                .border_color(theme::popover_border())
                .when(selected, |swatch| {
                    swatch.child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .left(px(-3.))
                            .right(px(-3.))
                            .bottom(px(-3.))
                            .rounded(px(SWATCH_RADIUS + 3.))
                            .border_2()
                            .border_color(theme::accent()),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .left(px(7.))
                        .bottom(px(7.))
                        .flex()
                        .gap(px(4.))
                        .child(dot(spec.accent()))
                        .child(dot(spec.result())),
                ),
        )
        .child(chip_caption(&spec.name, selected))
}

/// A tile's name on up to two lines: the first word, then the rest
/// ("Catppuccin" / "Macchiato"), so built-in names show whole.
pub fn chip_lines(name: &str) -> (&str, Option<&str>) {
    match name.trim().split_once(' ') {
        Some((first, rest)) => (first, Some(rest.trim_start())),
        None => (name.trim(), None),
    }
}

fn chip_caption(name: &str, selected: bool) -> gpui_kit::Div {
    let (first, rest) = chip_lines(name);
    let line = |text: &str| div().truncate().child(SharedString::from(text.to_owned()));
    div()
        .flex()
        .flex_col()
        .text_size(px(CHIP_TEXT))
        .text_color(if selected {
            theme::text()
        } else {
            theme::text_dim()
        })
        .child(line(first))
        .children(rest.map(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_maps_the_thumb_travel_to_whole_values() {
        // 100 pt wide at x = 10: the thumb center runs 17..103.
        assert_eq!(slider_value(0., 10., 100., 360.), 0.);
        assert_eq!(slider_value(17., 10., 100., 360.), 0.);
        assert_eq!(slider_value(60., 10., 100., 360.), 180.);
        assert_eq!(slider_value(103., 10., 100., 360.), 360.);
        assert_eq!(slider_value(500., 10., 100., 360.), 360.);
        assert_eq!(slider_value(38.5, 10., 100., 100.), 25.);
    }

    #[test]
    fn tile_names_break_after_the_first_word() {
        assert_eq!(
            chip_lines("Catppuccin Macchiato"),
            ("Catppuccin", Some("Macchiato"))
        );
        assert_eq!(chip_lines("Ocean copy 2"), ("Ocean", Some("copy 2")));
        assert_eq!(chip_lines("Nord"), ("Nord", None));
        // Every built-in line is a single short word: none needs an ellipsis
        // in a 60 pt tile at 11 pt (≈ 6 pt a letter).
        for spec in builtin_themes() {
            let (first, rest) = chip_lines(&spec.name);
            for line in std::iter::once(first).chain(rest) {
                assert!(
                    !line.contains(' ') && line.chars().count() <= 10,
                    "{line:?}"
                );
            }
        }
    }

    #[test]
    fn paths_in_home_are_abbreviated() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(display_path(&home.join("Notes")), "~/Notes");
        assert_eq!(display_path(&home), "~");
        assert_eq!(display_path(Path::new("/Volumes/x")), "/Volumes/x");
    }
}
