//! Root view: the current note, switching (keys, swipe, notes browser),
//! the floating title bar and formatting pill, the popups over the note
//! (action panel, notes browser, pill menus, Settings), autosave.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::prelude::*;
use gpui_kit::{
    Action, AnyElement, AnyView, AnyWindowHandle, App, Bounds, Context, DispatchPhase, Div, Entity,
    EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton, PathPromptOptions, Pixels,
    Render, ScrollDelta, ScrollWheelEvent, SharedString, Stateful, Subscription, Task,
    TestSupportExt as _, TouchPhase, WeakEntity, Window, actions, canvas, div, px, relative, size,
};
use margin_calc::Calculator;
use margin_notes::{NoteId, NoteMeta, Store, title_of};

use crate::actions::{ActionList, ActionPanelEvent, ActionState};
use crate::autosize::{self, AutoSize};
use crate::chrome::{self, ChromeInputs};
use crate::editor::{Editor, EditorEvent, Insets};
use crate::format_bar::{FormatMenu, FormatMenuEvent, Menu, MenuButton};
use crate::icons::{Icon, icon};
use crate::picker::Picker;
use crate::popup::{Placement, Popup, PopupHost};
use crate::settings::{self, Settings, UiState};
use crate::settings_view::{FolderSwitch, SettingsEvent, SettingsInit, SettingsView};
use crate::swipe::{Phase, SwipeDirection, SwipeTracker};
use crate::switcher::{NotesBrowser, SwitcherEvent, SwitcherItem, browser_height};
use crate::{macos, paths, theme};

actions!(
    workspace,
    [
        NewNote,
        DuplicateNote,
        TogglePin,
        NextNote,
        PreviousNote,
        DeleteNote,
        ToggleSwitcher,
        ToggleActions,
        ToggleFormatBar,
        ToggleAutoSize,
        Hide,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        OpenSettings,
        OpenSettingsFile,
        Quit,
    ]
);

pub const KEY_CONTEXT: &str = "Workspace";
pub const MIN_FONT_SIZE: f32 = 10.;
pub const MAX_FONT_SIZE: f32 = 28.;
const BUMP_MS: u64 = 260;
const BUMP_PX: f32 = 14.;

/// One list of the workspace actions and their handlers, so the note and
/// its popups never disagree on them.
macro_rules! workspace_actions {
    ($($action:ident => $handler:ident),* $(,)?) => {
        /// Every workspace action, for a popup to run on the note while it
        /// has the keyboard (`popup::PopupRoot`).
        pub(crate) fn note_actions() -> Vec<Box<dyn Action>> {
            vec![$(Box::new($action)),*]
        }

        impl Workspace {
            /// `root` handling every workspace action.
            fn on_workspace_actions(root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
                root$(.on_action(cx.listener(Self::$handler)))*
            }
        }
    };
}

workspace_actions! {
    NewNote => on_new_note,
    DuplicateNote => on_duplicate,
    TogglePin => on_toggle_pin,
    NextNote => on_next,
    PreviousNote => on_previous,
    DeleteNote => on_delete,
    ToggleSwitcher => on_toggle_switcher,
    ToggleActions => on_toggle_actions,
    ToggleFormatBar => on_toggle_format_bar,
    ToggleAutoSize => on_toggle_auto_size,
    Hide => on_hide,
    ZoomIn => on_zoom_in,
    ZoomOut => on_zoom_out,
    ZoomReset => on_zoom_reset,
    OpenSettings => on_open_settings,
    OpenSettingsFile => on_open_settings_file,
    Quit => on_quit,
}

/// What a change of key window means for the note and its popup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyChange {
    pub close_popup: bool,
    pub hide: bool,
}

/// Decides what to do once key status settled, from whether the note
/// window is key, whether the popup (if open) is, `hide_on_blur`, and
/// whether a system modal (a file or color panel) has the keyboard. Key
/// moving between the note and its own popup never hides the note; the
/// popup closes once it loses key (to the note: a click on it; to another
/// app: then the note hides too, with `hide_on_blur`).
pub fn key_change(
    note_active: bool,
    popup_active: Option<bool>,
    hide_on_blur: bool,
    modal: bool,
) -> KeyChange {
    if modal {
        return KeyChange::default();
    }
    match popup_active {
        Some(true) => KeyChange::default(),
        Some(false) => KeyChange {
            close_popup: true,
            hide: !note_active && hide_on_blur,
        },
        None => KeyChange {
            close_popup: false,
            hide: !note_active && hide_on_blur,
        },
    }
}

/// Re-checks key status on a later turn: GPUI reports each window's key
/// change separately, so the note's resign and its popup's becoming key (or
/// the reverse) are only both known after both callbacks ran.
fn check_key_later(workspace: WeakEntity<Workspace>, note: AnyWindowHandle, cx: &mut App) {
    cx.spawn(async move |cx| {
        note.update(cx, |_, window, cx| {
            workspace
                .update(cx, |this, cx| this.check_key(window, cx))
                .ok();
        })
        .ok();
    })
    .detach();
}

/// Registers workspace, picker and notes browser key bindings; call once at startup.
pub fn init(cx: &mut App) {
    crate::picker::init(cx);
    crate::format_bar::init(cx);
    crate::switcher::init(cx);
    crate::settings_view::init(cx);
    let ctx = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-n", NewNote, ctx),
        KeyBinding::new("cmd-d", DuplicateNote, ctx),
        KeyBinding::new("cmd-shift-p", TogglePin, ctx),
        KeyBinding::new("cmd-k", ToggleActions, ctx),
        KeyBinding::new("cmd-shift-f", ToggleFormatBar, ctx),
        KeyBinding::new("cmd-shift-/", ToggleAutoSize, ctx),
        // macOS reports ⇧ with a symbol key as the shifted symbol.
        KeyBinding::new("cmd-?", ToggleAutoSize, ctx),
        KeyBinding::new("cmd-]", NextNote, ctx),
        KeyBinding::new("cmd-[", PreviousNote, ctx),
        KeyBinding::new("cmd-shift-backspace", DeleteNote, ctx),
        KeyBinding::new("cmd-p", ToggleSwitcher, ctx),
        KeyBinding::new("escape", Hide, ctx),
        KeyBinding::new("cmd-w", Hide, ctx),
        KeyBinding::new("cmd-=", ZoomIn, ctx),
        KeyBinding::new("cmd-+", ZoomIn, ctx),
        KeyBinding::new("cmd-shift-=", ZoomIn, ctx),
        KeyBinding::new("cmd--", ZoomOut, ctx),
        KeyBinding::new("cmd-0", ZoomReset, ctx),
        KeyBinding::new("cmd-,", OpenSettings, ctx),
        KeyBinding::new("cmd-q", Quit, ctx),
    ]);
}

/// What the workspace starts from and where it persists its state.
pub struct WorkspaceOptions {
    pub settings: Settings,
    pub state: UiState,
    /// `settings.json`; `None` keeps settings in memory (tests).
    pub settings_file: Option<PathBuf>,
    /// `state.json`; `None` keeps UI state in memory (tests).
    pub state_file: Option<PathBuf>,
}

impl WorkspaceOptions {
    /// In-memory defaults: nothing is written outside the notes store.
    pub fn ephemeral() -> Self {
        Self {
            settings: Settings::default(),
            state: UiState::default(),
            settings_file: None,
            state_file: None,
        }
    }

    /// Reads `settings.json` and `state.json` from the support dir.
    pub fn from_disk() -> Self {
        let settings_file = paths::settings_file();
        let state_file = paths::state_file();
        Self {
            settings: Settings::load_from(&settings_file),
            state: settings::load(&state_file),
            settings_file: Some(settings_file),
            state_file: Some(state_file),
        }
    }
}

pub enum WorkspaceEvent {
    /// The window was ordered out (Esc, ⌘W, the red button, the hotkey, blur).
    Hidden,
}

/// The popup open over the note, if any (one at a time).
enum Popover {
    Browser(Popup<Picker<NotesBrowser>>),
    Actions(Popup<Picker<ActionList>>),
    Menu(Popup<FormatMenu>),
    Settings(Popup<SettingsView>),
}

impl Popover {
    fn host(&self) -> &PopupHost {
        match self {
            Popover::Browser(popup) => popup,
            Popover::Actions(popup) => popup,
            Popover::Menu(popup) => popup,
            Popover::Settings(popup) => popup,
        }
    }
}

struct OpenNote {
    editor: Entity<Editor>,
    /// Text as last loaded from / written to disk; dirty when it differs.
    saved: String,
    /// File mtime when `saved` was taken, to spot external edits.
    modified: Option<SystemTime>,
    _changed: Subscription,
}

/// The slide between two notes, driven per frame so it can be interrupted.
struct Slide {
    start: Instant,
    outgoing: Entity<Editor>,
    /// Where the outgoing editor started, as a fraction of the width.
    outgoing_from: f32,
    /// +1: the new note enters from the right (next); -1: from the left.
    sign: f32,
}

struct Bump {
    start: Instant,
    sign: f32,
}

pub struct Workspace {
    store: Store,
    notes: Vec<NoteMeta>,
    current: NoteId,
    editors: HashMap<NoteId, OpenNote>,
    calc: Arc<Calculator>,
    settings: Settings,
    settings_file: Option<PathBuf>,
    state_file: Option<PathBuf>,
    /// Last known window frame (x, y, w, h), for `state.json`.
    frame: Option<[f32; 4]>,
    /// With the subscription to its events.
    popover: Option<(Popover, Subscription)>,
    /// The note's own window.
    note_window: AnyWindowHandle,
    /// The pointer is inside the window.
    pointer_inside: bool,
    /// Checks the pointer against AppKit while it alone shows the chrome
    /// (see [`chrome::checks_pointer`]); real app only.
    pointer_check: Option<Task<()>>,
    /// Keyboard focus of the formatting pill's corner button ("T" / "×").
    corner_focus: FocusHandle,
    /// Chrome visibility of the last frame, to re-place the traffic lights.
    chrome_drawn: Option<bool>,
    /// A title bar drag moving the window, while the button is down.
    window_drag: Option<macos::DragStart>,
    /// Window auto-size: the mode, the note's last measured fit and the
    /// height asked for (see `autosize`).
    auto: AutoSize,
    /// The frame change auto-size queued; dropping it cancels it.
    pending_resize: Option<Task<()>>,
    /// The editor auto-size last measured and its text edit count then, to
    /// tell a text edit from any other height change and spot a note switch.
    measured: Option<(gpui_kit::EntityId, u64)>,
    /// The window size last seen, to classify the next size change.
    window_size: [f32; 2],
    /// How many heights auto-size asked for, and the last one.
    resize_requests: (usize, Option<f32>),
    /// A system modal (the image or folder picker) is up; blur must not
    /// hide the panel.
    modal_in_flight: bool,
    autosave: Option<Task<()>>,
    /// Settings fields changed but not yet written (a slider is moving).
    unsaved_settings: Vec<&'static str>,
    settings_save: Option<Task<()>>,
    swipe: SwipeTracker,
    slide: Option<Slide>,
    bump: Option<Bump>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for Workspace {}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Workspace {
    /// Opens the notes store and settings under the support dir.
    pub fn new(calc: Arc<Calculator>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let options = WorkspaceOptions::from_disk();
        let store = Store::open(options.settings.notes_dir()).expect("open the notes directory");
        Self::with_store(store, calc, options, window, cx)
    }

    pub fn with_store(
        mut store: Store,
        calc: Arc<Calculator>,
        options: WorkspaceOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut notes = list_notes(&store);
        if notes.is_empty() {
            match store.create(None, "") {
                Ok(_) => notes = list_notes(&store),
                Err(err) => eprintln!("margin: cannot create a note: {err}"),
            }
        }
        let current = options
            .state
            .last_note
            .as_ref()
            .and_then(|last| notes.iter().find(|meta| meta.id.0 == *last))
            .or(notes.first())
            .map(|meta| meta.id.clone())
            .expect("the notes store holds at least one note");

        // The red traffic light hides the panel instead of closing it.
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.hide(window, cx)).ok();
            false
        });
        let mut subscriptions = vec![
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.seed_pointer_inside(window, cx);
                }
                // Key changes re-lay the traffic lights out: render puts them back.
                cx.notify();
                check_key_later(cx.weak_entity(), window.window_handle(), cx);
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.remember_frame(window);
                this.window_resized(
                    Self::window_size_of(window),
                    macos::in_live_resize(window),
                    window,
                    cx,
                );
                // A pill menu follows its button, anchored to the corner.
                if let Some((popover, _)) = &this.popover {
                    popover.host().reposition(window, cx);
                }
            }),
        ];
        subscriptions.push(cx.on_app_quit(|this, cx| {
            this.save_dirty(cx);
            this.save_ui_state();
            this.flush_settings(cx);
            async {}
        }));

        let auto = AutoSize::new(options.settings.auto_size);
        let mut this = Self {
            store,
            notes,
            current: current.clone(),
            editors: HashMap::new(),
            calc,
            settings: options.settings,
            settings_file: options.settings_file,
            state_file: options.state_file,
            frame: options.state.frame,
            popover: None,
            note_window: window.window_handle(),
            pointer_inside: false,
            pointer_check: None,
            corner_focus: cx.focus_handle().tab_stop(true),
            chrome_drawn: None,
            window_drag: None,
            auto,
            pending_resize: None,
            measured: None,
            window_size: Self::window_size_of(window),
            resize_requests: (0, None),
            modal_in_flight: false,
            autosave: None,
            unsaved_settings: Vec::new(),
            settings_save: None,
            swipe: SwipeTracker::default(),
            slide: None,
            bump: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        let editor = this.editor_for(&current, window, cx);
        window.focus(&editor.focus_handle(cx), cx);
        this
    }

    // ---- Queries -------------------------------------------------------

    pub fn current_note(&self) -> &NoteId {
        &self.current
    }

    /// Notes in store order.
    pub fn notes(&self) -> &[NoteMeta] {
        &self.notes
    }

    pub fn current_editor(&self) -> Entity<Editor> {
        self.editors[&self.current].editor.clone()
    }

    /// The notes browser popup (⌘P), when open.
    pub fn notes_browser(&self) -> Option<&Entity<Picker<NotesBrowser>>> {
        match &self.popover {
            Some((Popover::Browser(popup), _)) => Some(popup.view()),
            _ => None,
        }
    }

    /// The action panel popup (⌘K), when open.
    pub fn action_panel(&self) -> Option<&Entity<Picker<ActionList>>> {
        match &self.popover {
            Some((Popover::Actions(popup), _)) => Some(popup.view()),
            _ => None,
        }
    }

    /// The formatting pill's open menu, when one is.
    pub fn format_menu(&self) -> Option<&Entity<FormatMenu>> {
        match &self.popover {
            Some((Popover::Menu(popup), _)) => Some(popup.view()),
            _ => None,
        }
    }

    /// The Settings panel (⌘,), when open.
    pub fn settings_panel(&self) -> Option<&Entity<SettingsView>> {
        match &self.popover {
            Some((Popover::Settings(popup), _)) => Some(popup.view()),
            _ => None,
        }
    }

    /// The open popup's window (tests drive keys into it).
    pub fn popup_window(&self) -> Option<AnyWindowHandle> {
        self.popover
            .as_ref()
            .map(|(popover, _)| popover.host().window())
    }

    /// Where the open popup is placed over the note.
    pub fn popup_placement(&self) -> Option<Placement> {
        self.popover
            .as_ref()
            .map(|(popover, _)| popover.host().placement())
    }

    pub fn is_pinned(&self, id: &NoteId) -> bool {
        self.notes.iter().any(|meta| meta.id == *id && meta.pinned)
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn font_size(&self) -> f32 {
        self.settings.font_size
    }

    pub fn format_bar_visible(&self) -> bool {
        self.settings.show_format_bar
    }

    /// The formatting pill is folded down to its toggle.
    pub fn format_bar_collapsed(&self) -> bool {
        self.settings.format_bar_collapsed
    }

    /// The window height follows the note.
    pub fn auto_size(&self) -> bool {
        self.auto.on
    }

    /// How many window heights auto-size asked for, and the last one.
    pub fn auto_size_requests(&self) -> (usize, Option<f32>) {
        self.resize_requests
    }

    /// An auto-size frame change is queued and not yet applied.
    pub fn auto_size_pending(&self) -> bool {
        self.pending_resize.is_some()
    }

    fn current_index(&self) -> Option<usize> {
        self.index_of(&self.current)
    }

    fn index_of(&self, id: &NoteId) -> Option<usize> {
        self.notes.iter().position(|meta| meta.id == *id)
    }

    // ---- Window lifecycle ---------------------------------------------

    /// Hotkey / status item: show when hidden, hide when shown.
    pub fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if macos::is_window_visible(window) {
            self.hide(window, cx);
        } else {
            self.show(window, cx);
        }
    }

    /// Picks up external edits, focuses the note, then orders the window in,
    /// so the first frame shown is already current.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_from_disk(window, cx);
        self.focus_active(window, cx);
        self.seed_pointer_inside(window, cx);
        cx.notify();
        macos::show_window_fresh(window, cx);
    }

    /// Closes popovers, drops transient motion, saves everything and orders
    /// the window out, so the next show starts clean.
    pub fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_popover_silently(window, cx) {
            self.focus_active(window, cx);
        }
        self.swipe = SwipeTracker::default();
        self.slide = None;
        self.bump = None;
        self.set_pointer_inside(false, cx);
        self.window_drag = None;
        self.auto_size_event(autosize::Event::Hidden, window, cx);
        self.save_dirty(cx);
        self.remember_frame(window);
        self.save_ui_state();
        self.flush_settings(cx);
        cx.notify();
        macos::hide_window(window);
        cx.emit(WorkspaceEvent::Hidden);
    }

    /// New rates arrived: every cached editor re-evaluates.
    pub fn set_calculator(&mut self, calc: Arc<Calculator>, cx: &mut Context<Self>) {
        self.calc = calc;
        for open in self.editors.values() {
            let calc = self.calc.clone();
            open.editor
                .update(cx, |editor, cx| editor.set_calculator(calc, cx));
        }
    }

    /// Opens `settings.json` in the default editor (writing defaults first).
    pub fn open_settings_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.settings_file.clone() else {
            return;
        };
        self.flush_settings(cx);
        if !path.exists()
            && let Err(err) = settings::save(&path, &self.settings)
        {
            eprintln!("margin: cannot write {}: {err}", path.display());
            return;
        }
        self.hide(window, cx);
        cx.open_with_system(&path);
    }

    /// Shows the Settings sheet over the note (⌘,, the status menu).
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_panel().is_some() {
            return;
        }
        self.close_popover_silently(window, cx);
        let init = SettingsInit {
            look: self.settings.look(),
            custom_themes: self.settings.custom_themes.clone(),
            hotkey: self.settings.hotkey.clone(),
            notes_dir: self.store.dir().to_path_buf(),
            default_notes_dir: paths::notes_dir(),
            show_format_bar: self.settings.show_format_bar,
        };
        let popup = Popup::open(
            window,
            Placement::Below,
            size(
                px(SettingsView::PREFERRED_SIZE.0),
                px(SettingsView::PREFERRED_SIZE.1),
            ),
            |_, cx| cx.new(|cx| SettingsView::new(init, cx)),
            cx,
        );
        let subscription = cx.subscribe_in(popup.view(), window, Self::on_settings_event);
        self.set_popover(Popover::Settings(popup), subscription, cx);
    }

    fn on_settings_event(
        &mut self,
        view: &Entity<SettingsView>,
        event: &SettingsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SettingsEvent::LookChanged(look) => {
                for key in self.settings.set_look(look) {
                    self.persist_setting(key, cx);
                }
            }
            SettingsEvent::ThemesEdited {
                custom,
                look,
                debounce,
            } => {
                self.settings.custom_themes = custom.clone();
                for key in self.settings.set_look(look) {
                    self.persist_setting(key, cx);
                }
                if *debounce {
                    self.persist_setting_later("custom_themes", cx);
                } else {
                    self.persist_setting("custom_themes", cx);
                }
            }
            SettingsEvent::HotkeyChanged(spec) => {
                self.settings.hotkey = spec.clone();
                self.persist_setting("hotkey", cx);
                macos::set_status_hotkey(spec);
            }
            SettingsEvent::PickNotesDir => self.pick_notes_dir(window, cx),
            SettingsEvent::SwitchNotesDir { to, mode } => {
                let result = self
                    .switch_notes_dir(to.clone(), *mode, window, cx)
                    .map(|status| (self.store.dir().to_path_buf(), status));
                view.update(cx, |view, cx| view.notes_dir_switched(result, cx));
            }
            SettingsEvent::FormatBarChanged(show) => {
                if self.settings.show_format_bar != *show {
                    self.toggle_format_bar(cx);
                }
            }
            SettingsEvent::OpenSettingsFile => self.open_settings_file(window, cx),
            // It may have had the keyboard: back to Settings (open, as it
            // sent this).
            SettingsEvent::ColorPanelClosed => {
                if let Some((popover, _)) = &self.popover {
                    popover.host().make_key(cx);
                }
            }
            // It held Settings open (see `check_key`); no window of ours
            // reports it going to another app.
            SettingsEvent::ColorPanelResignedKey => {
                check_key_later(cx.weak_entity(), self.note_window, cx);
            }
            SettingsEvent::Dismiss => self.close_popover(window, cx),
        }
    }

    /// Writes one field of `settings.json` now (keeping the rest of the
    /// file). A failure is logged and shown in the Settings sheet if open.
    fn persist_setting(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if let Err(err) = self.write_setting(key) {
            let message = format!("Couldn’t update settings.json: {err}");
            eprintln!("margin: {message}");
            if let Some(view) = self.settings_panel().cloned() {
                view.update(cx, |view, cx| view.settings_save_failed(message, cx));
            }
        }
    }

    /// Writes one field of `settings.json` (nothing without a file).
    fn write_setting(&mut self, key: &'static str) -> io::Result<()> {
        self.unsaved_settings.retain(|unsaved| *unsaved != key);
        match &self.settings_file {
            Some(path) => settings::save_setting(path, &self.settings, key),
            None => Ok(()),
        }
    }

    /// Writes `key` once changes to it pause (slider drags).
    fn persist_setting_later(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if !self.unsaved_settings.contains(&key) {
            self.unsaved_settings.push(key);
        }
        // Replacing the task cancels the previous timer: a debounce.
        self.settings_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(theme::AUTOSAVE_MS))
                .await;
            this.update(cx, |this, cx| this.flush_settings(cx)).ok();
        }));
    }

    /// Writes every settings field still waiting for its debounce.
    pub fn flush_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_save = None;
        for key in std::mem::take(&mut self.unsaved_settings) {
            self.persist_setting(key, cx);
        }
    }

    /// Asks for a folder and offers it to the Settings sheet.
    pub fn pick_notes_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_in_flight {
            return;
        }
        self.modal_in_flight = true;
        // An accessory app must be active for the open panel to come forward.
        cx.activate(true);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use Folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await.ok().and_then(Result::ok).flatten();
            this.update_in(cx, |this, window, cx| {
                this.modal_in_flight = false;
                this.take_key_back(window, cx);
                let Some(dir) = picked.and_then(|paths| paths.into_iter().next()) else {
                    return;
                };
                if let Some(view) = this.settings_panel().cloned() {
                    view.update(cx, |view, cx| view.offer_notes_dir(dir, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    /// Makes `to` the notes folder: saves the open notes, copies them there
    /// for [`FolderSwitch::Move`], opens the store at `to`, remembers the
    /// folder in `settings.json`, and only then deletes the originals and
    /// shows the new folder's notes (creating one when it has none). Returns
    /// a short status for the user; on error (a note that won't save, a
    /// failed copy, a folder that won't open, settings that can't be
    /// written) nothing changed.
    pub fn switch_notes_dir(
        &mut self,
        to: PathBuf,
        mode: FolderSwitch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        self.save_dirty(cx);
        if self
            .editors
            .values()
            .any(|open| open.editor.read(cx).text() != open.saved)
        {
            return Err(
                "Couldn’t save your notes in the current folder, so nothing was switched."
                    .to_owned(),
            );
        }
        let from = self.store.dir().to_path_buf();
        let pending = match mode {
            FolderSwitch::Move => Some(
                margin_notes::move_notes(&from, &to)
                    .map_err(|err| format!("Couldn’t move the notes: {err}"))?,
            ),
            FolderSwitch::Use => None,
        };
        // Until `pending` is committed, any early return drops it, which
        // removes the copies.
        let store = Store::open(&to).map_err(|err| format!("Couldn’t open that folder: {err}"))?;
        let previous_dir = std::mem::replace(
            &mut self.settings.notes_dir,
            (to != paths::notes_dir()).then_some(to),
        );
        if let Err(err) = self.write_setting("notes_dir") {
            self.settings.notes_dir = previous_dir;
            return Err(format!(
                "Couldn’t remember the folder in settings.json, so nothing was switched: {err}"
            ));
        }
        let (status, current) = match pending {
            Some(pending) => {
                let report = pending.commit();
                let mut status = match report.moved.len() {
                    0 => "There were no notes to move.".to_owned(),
                    1 => "Moved 1 note.".to_owned(),
                    n => format!("Moved {n} notes."),
                };
                match report.renamed() {
                    0 => {}
                    1 => status.push_str(" One got a new id: the folder already used its id."),
                    n => status.push_str(&format!(
                        " {n} got new ids: the folder already used theirs."
                    )),
                }
                if !report.leftovers.is_empty() {
                    status.push_str(" Some originals couldn’t be removed from the old folder.");
                }
                (status, report.new_id(&self.current).cloned())
            }
            None => (
                "Using this folder. Your other notes stay in the old one.".to_owned(),
                None,
            ),
        };
        self.store = store;
        self.editors.clear();
        self.slide = None;
        self.bump = None;
        self.swipe = SwipeTracker::default();
        self.notes = list_notes(&self.store);
        if self.notes.is_empty() {
            match self.store.create(None, "") {
                Ok(_) => self.notes = list_notes(&self.store),
                Err(err) => eprintln!("margin: cannot create a note: {err}"),
            }
        }
        if let Some(id) = current
            .filter(|id| self.index_of(id).is_some())
            .or_else(|| self.notes.first().map(|meta| meta.id.clone()))
        {
            self.current = id;
        }
        let editor = self.editor_for(&self.current.clone(), window, cx);
        window.focus(&editor.focus_handle(cx), cx);
        self.save_ui_state();
        cx.notify();
        Ok(status)
    }

    /// Focuses the note's editor (a popup has its own window and focus).
    fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.current_editor().focus_handle(cx), cx);
    }

    /// A system modal (an open panel) took key status: gives it back to the
    /// popup if one is open, else to the note, unless the window was hidden
    /// meanwhile (it stays hidden).
    fn take_key_back(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !macos::is_window_visible(window) {
            return;
        }
        match &self.popover {
            Some((popover, _)) => popover.host().make_key(cx),
            None => {
                macos::show_window(window);
                self.focus_active(window, cx);
            }
        }
    }

    // ---- Notes ---------------------------------------------------------

    /// Creates an empty note after the current one and shows it.
    pub fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popover_silently(window, cx);
        self.save_dirty(cx);
        let id = match self.store.create(Some(&self.current), "") {
            Ok(id) => id,
            Err(err) => {
                eprintln!("margin: cannot create a note: {err}");
                return;
            }
        };
        self.notes = list_notes(&self.store);
        let outgoing = self.current_editor();
        self.show_note(id, Some(outgoing), Some(SwipeDirection::Next), window, cx);
    }

    /// Copies the current note (text and images) into a new unpinned note
    /// right after it and shows the copy.
    pub fn duplicate_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popover_silently(window, cx);
        self.save_dirty(cx);
        let id = match self.store.duplicate(&self.current) {
            Ok(id) => id,
            Err(err) => {
                eprintln!("margin: cannot duplicate note {}: {err}", self.current.0);
                return;
            }
        };
        self.notes = list_notes(&self.store);
        let outgoing = self.current_editor();
        self.show_note(id, Some(outgoing), Some(SwipeDirection::Next), window, cx);
    }

    /// Pins or unpins `id`. Pinned notes lead the order; the current note
    /// stays on screen (no slide).
    pub fn toggle_pin(&mut self, id: &NoteId, cx: &mut Context<Self>) {
        let pinned = !self.is_pinned(id);
        if let Err(err) = self.store.set_pinned(id, pinned) {
            eprintln!("margin: cannot pin note {}: {err}", id.0);
            return;
        }
        self.notes = list_notes(&self.store);
        self.refresh_browser(cx);
        cx.notify();
    }

    /// Asks for an image file and inserts it into the current note.
    pub fn pick_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal_in_flight {
            return;
        }
        self.close_popover(window, cx);
        self.modal_in_flight = true;
        let editor = self.current_editor();
        // An accessory app must be active for the open panel to come forward.
        cx.activate(true);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Insert".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await.ok().and_then(Result::ok).flatten();
            this.update_in(cx, |this, window, cx| {
                this.modal_in_flight = false;
                this.take_key_back(window, cx);
                let Some(path) = picked.and_then(|paths| paths.into_iter().next()) else {
                    return;
                };
                if !is_image_path(&path) {
                    eprintln!("margin: not an image: {}", path.display());
                    return;
                }
                editor.update(cx, |editor, cx| editor.insert_image_file(&path, cx));
            })
            .ok();
        })
        .detach();
    }

    /// Previous/next note in store order; bumps at either end (no wrap).
    pub fn navigate(
        &mut self,
        direction: SwipeDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.current_index() else {
            return;
        };
        let target = match direction {
            SwipeDirection::Next => ix + 1,
            SwipeDirection::Previous => ix.wrapping_sub(1),
        };
        match self.notes.get(target) {
            Some(meta) => {
                let id = meta.id.clone();
                let outgoing = self.current_editor();
                self.show_note(id, Some(outgoing), Some(direction), window, cx);
            }
            None => {
                if !cx.reduce_motion() {
                    self.bump = Some(Bump {
                        start: Instant::now(),
                        sign: direction_sign(direction),
                    });
                }
                cx.notify();
            }
        }
    }

    /// Moves `id` to the trash. When it was the current note its neighbour
    /// (the next one, else the previous) is shown. Never leaves zero notes.
    pub fn delete_note(&mut self, id: &NoteId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.index_of(id) else {
            return;
        };
        // Flush pending edits so the trashed copy is the latest text.
        self.save_note(id, cx);
        if let Err(err) = self.store.delete(id) {
            eprintln!("margin: cannot delete note {}: {err}", id.0);
            return;
        }
        let removed = self.editors.remove(id).map(|open| open.editor);
        self.notes = list_notes(&self.store);
        if self.notes.is_empty() {
            match self.store.create(None, "") {
                Ok(_) => self.notes = list_notes(&self.store),
                Err(err) => eprintln!("margin: cannot create a note: {err}"),
            }
        }
        if *id == self.current {
            let (target, direction) = if ix < self.notes.len() {
                (ix, SwipeDirection::Next)
            } else {
                (self.notes.len().saturating_sub(1), SwipeDirection::Previous)
            };
            if let Some(meta) = self.notes.get(target) {
                let target = meta.id.clone();
                let direction = (self.popover.is_none()).then_some(direction);
                self.show_note(target, removed, direction, window, cx);
            }
        }
        self.refresh_browser(cx);
        cx.notify();
    }

    /// Makes `id` current. `outgoing` slides out in `direction` when given.
    fn show_note(
        &mut self,
        id: NoteId,
        outgoing: Option<Entity<Editor>>,
        direction: Option<SwipeDirection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_dirty(cx);
        // A swipe that fired keeps its tracker: the rest of that gesture is
        // swallowed until it ends instead of scrolling the incoming note.
        if !self.swipe.has_fired() {
            self.swipe = SwipeTracker::default();
        }
        let incoming = self.editor_for(&id, window, cx);
        self.current = id;
        self.bump = None;
        self.slide = match (outgoing, direction) {
            (Some(outgoing), Some(direction)) if outgoing != incoming && !cx.reduce_motion() => {
                // Interrupting a slide: the old incoming leaves from where it is.
                let outgoing_from = self
                    .slide
                    .as_ref()
                    .map_or(0., |slide| slide_positions(slide, Instant::now()).0);
                Some(Slide {
                    start: Instant::now(),
                    outgoing,
                    outgoing_from,
                    sign: direction_sign(direction),
                })
            }
            _ => None,
        };
        window.focus(&incoming.focus_handle(cx), cx);
        self.remember_frame(window);
        self.save_ui_state();
        cx.notify();
    }

    fn editor_for(
        &mut self,
        id: &NoteId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Editor> {
        if let Some(open) = self.editors.get(id) {
            return open.editor.clone();
        }
        let text = self.store.load(id).unwrap_or_else(|err| {
            eprintln!("margin: cannot read note {}: {err}", id.0);
            String::new()
        });
        let calc = self.calc.clone();
        let font_size = self.settings.font_size;
        let assets = self.store.note_assets(id);
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(&text, calc, window, cx);
            editor.set_font_size(font_size, cx);
            editor.set_assets(assets, cx);
            editor.set_insets(EDITOR_INSETS, cx);
            editor
        });
        let changed = cx.subscribe_in(
            &editor,
            window,
            |this, _, event: &EditorEvent, window, cx| match event {
                EditorEvent::Changed => this.schedule_autosave(cx),
                EditorEvent::PickImage => this.pick_image(window, cx),
                EditorEvent::DragStarted => {
                    this.auto_size_event(autosize::Event::DragStarted, window, cx)
                }
            },
        );
        let modified = self
            .notes
            .iter()
            .find(|meta| meta.id == *id)
            .map(|meta| meta.modified);
        self.editors.insert(
            id.clone(),
            OpenNote {
                editor: editor.clone(),
                saved: text,
                modified,
                _changed: changed,
            },
        );
        editor
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        // Replacing the task cancels the previous timer: a debounce.
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(theme::AUTOSAVE_MS))
                .await;
            this.update(cx, |this, cx| {
                this.save_dirty(cx);
                cx.notify();
            })
            .ok();
        }));
        // The title in the top bar follows the text.
        cx.notify();
    }

    /// Writes every open note whose text differs from disk (autosave, hide,
    /// switch, quit).
    pub fn save_dirty(&mut self, cx: &App) {
        self.autosave = None;
        let open: Vec<NoteId> = self.editors.keys().cloned().collect();
        let written: Vec<NoteId> = open
            .into_iter()
            .filter(|id| self.save_note(id, cx))
            .collect();
        if !written.is_empty() {
            self.refresh_notes(&written);
        }
    }

    /// Writes one note if dirty; true when it wrote.
    fn save_note(&mut self, id: &NoteId, cx: &App) -> bool {
        let Some(open) = self.editors.get_mut(id) else {
            return false;
        };
        let text = open.editor.read(cx).text();
        if text == open.saved {
            return false;
        }
        let text = text.to_owned();
        match self.store.save(id, &text) {
            Ok(()) => {
                open.saved = text;
                true
            }
            Err(err) => {
                eprintln!("margin: cannot save note {}: {err}", id.0);
                false
            }
        }
    }

    /// Re-lists notes and records the new mtime of the notes just `written`.
    /// Other open notes keep theirs, so an external edit to one of them is
    /// still picked up by the next [`Self::reload_from_disk`].
    fn refresh_notes(&mut self, written: &[NoteId]) {
        self.notes = list_notes(&self.store);
        for meta in &self.notes {
            if written.contains(&meta.id)
                && let Some(open) = self.editors.get_mut(&meta.id)
            {
                open.modified = Some(meta.modified);
            }
        }
    }

    /// Picks up notes added, removed or edited outside the app. A clean
    /// buffer whose file changed is reloaded; a dirty buffer wins.
    fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notes = list_notes(&self.store);
        let gone: Vec<NoteId> = self
            .editors
            .keys()
            .filter(|id| !self.notes.iter().any(|meta| meta.id == **id))
            .cloned()
            .collect();
        let mut resaved = false;
        for id in gone {
            let open = &self.editors[&id];
            if open.editor.read(cx).text() != open.saved {
                // Unsaved work for a file deleted elsewhere: write it back.
                resaved |= self.save_note(&id, cx);
            } else if id != self.current {
                self.editors.remove(&id);
            }
        }
        if resaved {
            self.notes = list_notes(&self.store);
        }
        for meta in &self.notes {
            let Some(open) = self.editors.get_mut(&meta.id) else {
                continue;
            };
            if open.modified == Some(meta.modified) || open.editor.read(cx).text() != open.saved {
                continue;
            }
            match self.store.load(&meta.id) {
                Ok(text) => {
                    if text != open.saved {
                        open.editor
                            .update(cx, |editor, cx| editor.set_text(&text, cx));
                        open.saved = text;
                    }
                    open.modified = Some(meta.modified);
                }
                Err(err) => eprintln!("margin: cannot read note {}: {err}", meta.id.0),
            }
        }
        if self.notes.is_empty() {
            match self.store.create(None, "") {
                Ok(_) => self.notes = list_notes(&self.store),
                Err(err) => eprintln!("margin: cannot create a note: {err}"),
            }
        }
        if self.current_index().is_none()
            && let Some(first) = self.notes.first()
        {
            let first = first.id.clone();
            let stale = self.current.clone();
            self.show_note(first, None, None, window, cx);
            self.editors.remove(&stale);
        }
        self.refresh_browser(cx);
    }

    /// Records the window's AppKit frame for `state.json`. GPUI's
    /// `window.bounds()` is relative to the window's current screen and is
    /// meaningless while the panel is ordered out, so it is not used here.
    fn remember_frame(&mut self, window: &Window) {
        if let Some(frame) = macos::window_frame(window) {
            self.frame = Some(frame);
        }
    }

    fn save_ui_state(&self) {
        let Some(path) = &self.state_file else {
            return;
        };
        let state = UiState {
            last_note: Some(self.current.0.clone()),
            frame: self.frame,
        };
        if let Err(err) = settings::save(path, &state) {
            eprintln!("margin: cannot write {}: {err}", path.display());
        }
    }

    fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        if size == self.settings.font_size {
            return;
        }
        self.settings.font_size = size;
        for open in self.editors.values() {
            open.editor
                .update(cx, |editor, cx| editor.set_font_size(size, cx));
        }
        self.persist_setting("font_size", cx);
        cx.notify();
    }

    /// Shows or hides the formatting bar (⇧⌘F, the corner button) and
    /// remembers it in `settings.json`.
    pub fn toggle_format_bar(&mut self, cx: &mut Context<Self>) {
        self.settings.show_format_bar = !self.settings.show_format_bar;
        self.persist_setting("show_format_bar", cx);
        if let Some(view) = self.settings_panel().cloned() {
            let show = self.settings.show_format_bar;
            view.update(cx, |view, cx| view.format_bar_shown(show, cx));
        }
        cx.notify();
    }

    /// Folds the formatting pill down to its "Aa" toggle, or opens it, and
    /// remembers it in `settings.json`.
    pub fn toggle_format_bar_collapsed(&mut self, cx: &mut Context<Self>) {
        self.settings.format_bar_collapsed = !self.settings.format_bar_collapsed;
        self.persist_setting("format_bar_collapsed", cx);
        cx.notify();
    }

    /// Turns window auto-size on (fitting the window at once) or off and
    /// remembers it in `settings.json`.
    pub fn toggle_auto_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.auto_size_event(autosize::Event::Toggle, window, cx);
    }

    /// Runs an auto-size event: persists a mode change, asks for the new
    /// window height or cancels the one queued.
    fn auto_size_event(
        &mut self,
        event: autosize::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (next, action) = self.auto.step(event);
        let toggled = next.on != self.auto.on;
        self.auto = next;
        if toggled {
            self.settings.auto_size = next.on;
            self.persist_setting("auto_size", cx);
            cx.notify();
        }
        match action {
            autosize::Action::Resize(height) => {
                self.resize_requests = (self.resize_requests.0 + 1, Some(height));
                let frame = macos::set_window_height(window, height, cx);
                // Replacing a queued resize drops (cancels) it.
                self.pending_resize = Some(cx.spawn(async move |this, cx| {
                    frame.await;
                    this.update(cx, |this, _| this.pending_resize = None).ok();
                }));
            }
            autosize::Action::Cancel => self.pending_resize = None,
            autosize::Action::None => {}
        }
    }

    /// The saved frame was restored at startup, after the first frame may
    /// already have fitted the window: the note counts as unmeasured, so
    /// the next frame fits the restored frame (with auto-size on).
    pub fn frame_restored(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.measured = None;
        cx.notify();
    }

    /// The window's size changed (or it moved), to `size` (width, height):
    /// a manual height resize turns auto-size off. `live` is AppKit's live
    /// resize state, `None` without AppKit (tests call this in its place).
    pub fn window_resized(
        &mut self,
        size: [f32; 2],
        live: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev = std::mem::replace(&mut self.window_size, size);
        if let Some(event) = autosize::classify_resize(prev, size, live, self.auto.requested()) {
            self.auto_size_event(event, window, cx);
        }
    }

    /// The window's size in points: its AppKit frame, GPUI's bounds without
    /// AppKit.
    fn window_size_of(window: &Window) -> [f32; 2] {
        match macos::window_frame(window) {
            Some([_, _, width, height]) => [width, height],
            None => {
                let size = window.bounds().size;
                [size.width.as_f32(), size.height.as_f32()]
            }
        }
    }

    /// Each frame, once the editor is laid out: compares the note's height
    /// with the last measurement and tells auto-size whether a text edit, a
    /// note switch or anything else changed it.
    fn measure_note(
        &mut self,
        editor: gpui_kit::EntityId,
        edits: u64,
        content: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fit = macos::clamp_height(auto_height(content), macos::screen_height(window));
        let event = match self.measured.replace((editor, edits)) {
            Some((seen, seen_edits)) if seen == editor && seen_edits != edits => {
                autosize::Event::Edited { fit }
            }
            Some((seen, _)) if seen == editor => autosize::Event::Reflowed { fit },
            _ => autosize::Event::Opened { fit },
        };
        self.auto_size_event(event, window, cx);
    }

    // ---- Popups ---------------------------------------------------------

    pub fn open_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.notes_browser().is_some() {
            return;
        }
        self.close_popover_silently(window, cx);
        let items = self.switcher_items(cx);
        let picker = cx.new(|cx| Picker::new(NotesBrowser::new(items), cx));
        let height = browser_height(picker.read(cx).entries());
        let popup = Popup::open(
            window,
            Placement::Below,
            size(px(theme::BROWSER_SIZE.0), px(height)),
            |_, _| picker,
            cx,
        );
        let events = cx.subscribe_in(popup.view(), window, Self::on_switcher_event);
        // Any change to the list (a query, a pin, a delete) refits the height.
        let fit = cx.observe_in(popup.view(), window, Self::fit_browser);
        self.set_popover(Popover::Browser(popup), Subscription::join(events, fit), cx);
    }

    /// Makes the notes browser as tall as its list, up to its cap; it keeps
    /// its top and width.
    fn fit_browser(
        &mut self,
        picker: Entity<Picker<NotesBrowser>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let height = browser_height(picker.read(cx).entries());
        if let Some((Popover::Browser(popup), _)) = &mut self.popover {
            let fit = size(popup.size().width, px(height));
            popup.set_size(fit, window, cx);
        }
    }

    pub fn open_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.action_panel().is_some() {
            return;
        }
        let ix = self.current_index();
        let state = ActionState {
            pinned: self.is_pinned(&self.current),
            format_bar_hidden: !self.settings.show_format_bar,
            auto_size: self.auto.on,
            has_previous: ix.is_some_and(|ix| ix > 0),
            has_next: ix.is_some_and(|ix| ix + 1 < self.notes.len()),
        };
        self.close_popover_silently(window, cx);
        // The field and eight rows, then the list scrolls.
        let height = theme::POPOVER_FIELD_HEIGHT
            + 2. * theme::POPOVER_ROW_INSET
            + theme::ACTIONS_ROWS * theme::POPOVER_ROW_HEIGHT;
        let popup = Popup::open(
            window,
            Placement::Below,
            size(px(theme::ACTIONS_WIDTH), px(height)),
            |_, cx| cx.new(|cx| Picker::new(ActionList::new(state), cx)),
            cx,
        );
        let subscription = cx.subscribe_in(popup.view(), window, Self::on_action_panel_event);
        self.set_popover(Popover::Actions(popup), subscription, cx);
    }

    /// Opens the pill's `menu` over its button (`button`, window bounds), or
    /// closes it when it is the open one.
    pub fn toggle_format_menu(
        &mut self,
        menu: Menu,
        button: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = self
            .format_menu()
            .is_some_and(|open| open.read(cx).menu() == menu);
        self.close_popover(window, cx);
        if same {
            return;
        }
        let state = self.current_editor().read(cx).format_state();
        let (width, height) = crate::format_bar::menu_size(menu);
        let popup = Popup::open(
            window,
            menu_placement(button, window),
            size(px(width), px(height)),
            |_, cx| cx.new(|cx| FormatMenu::new(menu, state, cx)),
            cx,
        );
        let subscription = cx.subscribe_in(popup.view(), window, Self::on_format_menu_event);
        self.set_popover(Popover::Menu(popup), subscription, cx);
    }

    /// Moves the open pill menu over its button, painted at `button` (window
    /// bounds), when the button moved without the note's corner: the word
    /// count came or went with the note's width.
    fn follow_format_menu_button(
        &mut self,
        button: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((Popover::Menu(popup), _)) = &mut self.popover else {
            return;
        };
        let placement = menu_placement(button, window);
        if popup.placement() != placement {
            popup.set_placement(placement, window, cx);
        }
    }

    /// Makes `popover` the open popup; it closes on its own once it loses
    /// key status (see [`key_change`]).
    fn set_popover(
        &mut self,
        popover: Popover,
        subscription: Subscription,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.weak_entity();
        let note = self.note_window;
        popover.host().on_key_change(cx, move |cx| {
            check_key_later(workspace.clone(), note, cx);
        });
        self.popover = Some((popover, subscription));
        self.swipe = SwipeTracker::default();
        // The backdrop covers the note: no move will reach the editor.
        self.current_editor()
            .update(cx, |editor, cx| editor.clear_hover(cx));
        cx.notify();
    }

    /// Acts on settled key status (see [`key_change`]).
    fn check_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let popup_active = self
            .popover
            .as_ref()
            .map(|(popover, _)| popover.host().holds_key(cx));
        let change = key_change(
            window.is_window_active(),
            popup_active,
            self.settings.hide_on_blur,
            // The color panel may take key from Settings: it stays then
            // (only then: merely on screen, it holds nothing open).
            self.modal_in_flight || crate::appearance::color_panel_is_key(),
        );
        if change.hide && macos::is_window_visible(window) {
            self.hide(window, cx);
        } else if change.close_popup {
            self.close_popover(window, cx);
        }
    }

    /// Closes the popup, if any, and gives focus back to the note.
    pub fn close_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_popover_silently(window, cx) {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// Closes the popup, if any, leaving focus alone; true when one was open.
    fn close_popover_silently(&mut self, window: &mut Window, cx: &mut App) -> bool {
        match self.popover.take() {
            Some((popover, _)) => {
                popover.host().close(window, cx);
                true
            }
            None => false,
        }
    }

    /// Relists the notes browser after the notes changed.
    fn refresh_browser(&self, cx: &mut Context<Self>) {
        if let Some(browser) = self.notes_browser() {
            let items = self.switcher_items(cx);
            browser.update(cx, |picker, cx| {
                // Rows are positions, which move when a note is pinned: keep
                // the same note selected.
                let selected = picker
                    .selected_row()
                    .map(|row| picker.delegate.item(row).id.clone());
                picker.delegate.set_items(items);
                picker.refresh(cx);
                if let Some(row) = selected.and_then(|id| picker.delegate.row_of(&id)) {
                    picker.select_row(row, cx);
                }
            });
        }
    }

    fn switcher_items(&self, cx: &App) -> Vec<SwitcherItem> {
        self.notes
            .iter()
            .map(|meta| {
                let (title, body) = match self.editors.get(&meta.id) {
                    Some(open) => {
                        let body: String = open.editor.read(cx).text().to_owned();
                        (title_of(&body), body)
                    }
                    None => (
                        meta.title.clone(),
                        self.store.load(&meta.id).unwrap_or_default(),
                    ),
                };
                SwitcherItem {
                    id: meta.id.clone(),
                    title,
                    body,
                    modified: meta.modified,
                    current: meta.id == self.current,
                    pinned: meta.pinned,
                }
            })
            .collect()
    }

    fn on_switcher_event(
        &mut self,
        _: &Entity<Picker<NotesBrowser>>,
        event: &SwitcherEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SwitcherEvent::Open(id) => {
                self.close_popover_silently(window, cx);
                if *id == self.current {
                    self.focus_active(window, cx);
                    cx.notify();
                } else {
                    self.show_note(id.clone(), None, None, window, cx);
                }
            }
            SwitcherEvent::Dismiss => self.close_popover(window, cx),
            SwitcherEvent::Delete(id) => self.delete_note(&id.clone(), window, cx),
            SwitcherEvent::TogglePin(id) => self.toggle_pin(&id.clone(), cx),
        }
    }

    fn on_action_panel_event(
        &mut self,
        _: &Entity<Picker<ActionList>>,
        event: &ActionPanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ActionPanelEvent::Run(action) => {
                self.close_popover(window, cx);
                // Dispatched from the note's editor, as if its shortcut was pressed.
                window.dispatch_action(action.boxed_clone(), cx);
            }
            ActionPanelEvent::Dismiss => self.close_popover(window, cx),
        }
    }

    fn on_format_menu_event(
        &mut self,
        _: &Entity<FormatMenu>,
        event: &FormatMenuEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FormatMenuEvent::Run(action) => {
                self.close_popover(window, cx);
                window.dispatch_action(action.boxed_clone(), cx);
            }
            FormatMenuEvent::Dismiss => self.close_popover(window, cx),
        }
    }

    // ---- Swipe ---------------------------------------------------------

    /// Capture-phase scroll handler; true when the event belongs to a swipe
    /// and must not reach the editor.
    fn on_scroll(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.popover.is_some() {
            return false;
        }
        // Mouse wheels report lines and no gesture phases: never a swipe.
        let ScrollDelta::Pixels(delta) = event.delta else {
            return false;
        };
        let phase = match event.touch_phase {
            TouchPhase::Started => Phase::Started,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended | TouchPhase::Cancelled => Phase::Ended,
        };
        let owned_before = self.swipe.is_horizontal() || self.swipe.has_fired();
        let hint_before = self.swipe.offset();
        let fired = self
            .swipe
            .on_scroll(delta.x.as_f32(), delta.y.as_f32(), phase);
        let owned = owned_before || self.swipe.is_horizontal() || self.swipe.has_fired();
        if let Some(direction) = fired {
            self.navigate(direction, window, cx);
        } else if self.swipe.offset() != hint_before {
            cx.notify();
        }
        owned
    }

    // ---- Actions -------------------------------------------------------

    fn on_new_note(&mut self, _: &NewNote, window: &mut Window, cx: &mut Context<Self>) {
        self.new_note(window, cx);
    }

    fn on_duplicate(&mut self, _: &DuplicateNote, window: &mut Window, cx: &mut Context<Self>) {
        self.duplicate_note(window, cx);
    }

    fn on_toggle_pin(&mut self, _: &TogglePin, window: &mut Window, cx: &mut Context<Self>) {
        // The notes browser pins its selected row instead (`TogglePinSelected`).
        self.close_popover(window, cx);
        let id = self.current.clone();
        self.toggle_pin(&id, cx);
    }

    fn on_next(&mut self, _: &NextNote, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popover(window, cx);
        self.navigate(SwipeDirection::Next, window, cx);
    }

    fn on_previous(&mut self, _: &PreviousNote, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popover(window, cx);
        self.navigate(SwipeDirection::Previous, window, cx);
    }

    fn on_delete(&mut self, _: &DeleteNote, window: &mut Window, cx: &mut Context<Self>) {
        // The notes browser deletes its selected row instead (`DeleteSelected`).
        self.close_popover(window, cx);
        let id = self.current.clone();
        self.delete_note(&id, window, cx);
    }

    fn on_toggle_switcher(
        &mut self,
        _: &ToggleSwitcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.notes_browser().is_some() {
            self.close_popover(window, cx);
        } else {
            self.close_popover_silently(window, cx);
            self.open_switcher(window, cx);
        }
    }

    fn on_toggle_actions(
        &mut self,
        _: &ToggleActions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.action_panel().is_some() {
            self.close_popover(window, cx);
        } else {
            self.close_popover_silently(window, cx);
            self.open_actions(window, cx);
        }
    }

    fn on_toggle_format_bar(
        &mut self,
        _: &ToggleFormatBar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popover(window, cx);
        self.toggle_format_bar(cx);
    }

    fn on_toggle_auto_size(
        &mut self,
        _: &ToggleAutoSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_popover(window, cx);
        self.toggle_auto_size(window, cx);
    }

    fn on_hide(&mut self, _: &Hide, window: &mut Window, cx: &mut Context<Self>) {
        if self.popover.is_some() {
            self.close_popover(window, cx);
        } else {
            self.hide(window, cx);
        }
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(self.settings.font_size + 1., cx);
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(self.settings.font_size - 1., cx);
    }

    fn on_zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(theme::BODY_FONT_SIZE, cx);
    }

    fn on_open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_panel().is_some() {
            self.close_popover(window, cx);
        } else {
            self.open_settings(window, cx);
        }
    }

    fn on_open_settings_file(
        &mut self,
        _: &OpenSettingsFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_file(window, cx);
    }

    fn on_quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.save_dirty(cx);
        self.remember_frame(window);
        self.save_ui_state();
        cx.quit();
    }

    // ---- Rendering -----------------------------------------------------

    /// The title bar, floating over the top of the note (text scrolls under
    /// it); `chrome` shows its buttons (the same state that shows the close
    /// button). The close button, the title's line box and the 28 pt buttons
    /// all center on the bar's center line.
    fn render_title_bar(&self, chrome: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.current_editor().read(cx).text().to_owned();
        let title = match title_of(&text) {
            t if t.trim().is_empty() => "Untitled".to_owned(),
            t => t,
        };
        let pinned = self.is_pinned(&self.current);
        let title_color = if chrome {
            theme::title_hover()
        } else {
            theme::title_rest()
        };
        let side = title_side_inset();
        div()
            .id("title-bar")
            // Clicks stop at the bar (they drag the window); the wheel
            // scrolls the note under it.
            .block_mouse_except_scroll()
            .absolute()
            .top_0()
            .left_0()
            .h(px(theme::TITLE_BAR_HEIGHT))
            .w_full()
            // Drag the empty bar to move the window (moved by Margin, so it
            // never tiles); a double-click does nothing.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui_kit::MouseDownEvent, window, _| {
                    if event.click_count == 1 {
                        this.window_drag = macos::begin_window_drag(window);
                    }
                }),
            )
            .child(
                // Centred over the whole bar, kept clear of the traffic
                // lights and the buttons by the same inset on both sides; it
                // never moves when they show or hide.
                div()
                    .absolute()
                    .inset_0()
                    .px(px(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(5.))
                    .text_size(px(theme::TITLE_TEXT))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(title_color)
                    .child(div().id("note-title").min_w_0().truncate().child(title))
                    .when(pinned, |bar| {
                        bar.child(
                            icon(Icon::Pin)
                                .id("title-pin")
                                .flex_none()
                                .size(px(12.))
                                .text_color(title_color),
                        )
                    }),
            )
    }

    /// Actions, notes and new note at the right of the title bar, a layer
    /// of their own above the popup backdrop: with a panel open, one press
    /// switches to another panel or closes its own.
    fn render_title_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let stop =
            |_: &gpui_kit::MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation();
        // The panel buttons act on press, like the pill's menu buttons: the
        // press also gives the note the keyboard, which closes the open
        // panel before a click would land, so a click would reopen it.
        let on_press = |toggle: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            cx.listener(move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                if event.button == MouseButton::Left {
                    cx.stop_propagation();
                    toggle(this, window, cx);
                }
            })
        };
        div()
            .id("title-buttons")
            .absolute()
            .top_0()
            .right(px(theme::TITLE_BUTTONS_INSET))
            .h(px(theme::TITLE_BAR_HEIGHT))
            .flex()
            .items_center()
            .gap(px(theme::TITLE_BUTTON_GAP))
            .on_mouse_down(MouseButton::Left, stop)
            .child(
                icon_button("actions-button", Icon::Command, "Actions", Some("⌘K"))
                    .capture_any_mouse_down(on_press(|this, window, cx| {
                        this.on_toggle_actions(&ToggleActions, window, cx)
                    }))
                    .test_support(),
            )
            .child(
                icon_button("switcher-button", Icon::Notes, "Browse Notes", Some("⌘P"))
                    .capture_any_mouse_down(on_press(|this, window, cx| {
                        this.on_toggle_switcher(&ToggleSwitcher, window, cx)
                    }))
                    .test_support(),
            )
            .child(
                icon_button("new-note-button", Icon::Plus, "New Note", Some("⌘N"))
                    .on_click(cx.listener(|this, _, window, cx| this.new_note(window, cx)))
                    .test_support(),
            )
            .test_support()
    }

    /// Whether the chrome (close button, title bar buttons, the pill's "T"
    /// button) shows: see [`chrome::visible`].
    pub fn chrome_visible(&self, window: &Window) -> bool {
        chrome::visible(self.chrome_inputs(window))
    }

    fn chrome_inputs(&self, window: &Window) -> ChromeInputs {
        ChromeInputs {
            pointer_inside: self.pointer_inside,
            popup_open: self.popover.is_some(),
            chrome_focused: self.corner_focus.is_focused(window),
            dragging: self.window_drag.is_some(),
        }
    }

    fn set_pointer_inside(&mut self, inside: bool, cx: &mut Context<Self>) {
        if self.pointer_inside != inside {
            self.pointer_inside = inside;
            if !inside {
                // No mouse move inside the editor will clear its hover now.
                self.current_editor()
                    .update(cx, |editor, cx| editor.clear_hover(cx));
            }
            cx.notify();
        }
    }

    /// Shown or made key with the pointer already resting over the window:
    /// no mouse move comes to show the chrome, so ask AppKit where it is.
    fn seed_pointer_inside(&mut self, window: &Window, cx: &mut Context<Self>) {
        if macos::pointer_in_window(window) == Some(true) {
            self.set_pointer_inside(true, cx);
        }
    }

    /// AppKit reported the pointer leaving. It also does so while the
    /// pointer is still over the window (the bar's window drag, the close
    /// button's own tracking, re-laid tracking areas), which used to hide
    /// the chrome under the pointer: trust the pointer's actual location.
    /// While it is inside, the pointer check catches the real exit (no
    /// further exit event comes for a missed one).
    fn pointer_exited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if macos::pointer_in_window(window) != Some(true) {
            self.set_pointer_inside(false, cx);
        }
    }

    /// Where AppKit has the pointer: `None` without AppKit (tests), outside
    /// while the window is hidden.
    fn appkit_pointer(window: &Window) -> Option<bool> {
        macos::pointer_in_window(window).map(|inside| inside && macos::is_window_visible(window))
    }

    /// Each frame: starts the pointer check when the pointer alone shows
    /// the chrome, in the real app; it stops itself (see
    /// [`Self::check_pointer`]).
    fn sync_pointer_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pointer_check.is_some()
            || !chrome::checks_pointer(self.chrome_inputs(window))
            || macos::pointer_in_window(window).is_none()
        {
            return;
        }
        self.pointer_check = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(chrome::POINTER_CHECK).await;
                let go_on = this
                    .update_in(cx, |this, window, cx| this.check_pointer(window, cx))
                    .unwrap_or(false);
                if !go_on {
                    break;
                }
            }
        }));
    }

    /// One pointer check: hides the chrome at once when AppKit has the
    /// pointer outside. False (and the check forgotten) once there is
    /// nothing left to check.
    fn check_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let inputs = self.chrome_inputs(window);
        if chrome::checks_pointer(inputs) {
            let inside = chrome::pointer_inside_after_check(
                inputs.pointer_inside,
                Self::appkit_pointer(window),
            );
            self.set_pointer_inside(inside, cx);
            if inside {
                return true;
            }
        }
        self.pointer_check = None;
        false
    }

    /// Tracks whether the pointer is over the window from the raw mouse
    /// events (any move inside the viewport, or leaving it), independent of
    /// which element is hovered.
    fn pointer_tracker(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity().downgrade();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event({
                    let entity = entity.clone();
                    move |event: &gpui_kit::MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            let size = window.viewport_size();
                            let p = event.position;
                            let inside = p.x >= px(0.)
                                && p.y >= px(0.)
                                && p.x < size.width
                                && p.y < size.height;
                            entity
                                .update(cx, |this, cx| {
                                    if let Some(start) = this.window_drag {
                                        if event.pressed_button == Some(MouseButton::Left) {
                                            macos::drag_window(window, start, cx);
                                        } else {
                                            this.window_drag = None;
                                        }
                                    }
                                    this.set_pointer_inside(inside, cx)
                                })
                                .ok();
                        }
                    }
                });
                window.on_mouse_event({
                    let entity = entity.clone();
                    move |_: &gpui_kit::MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            entity.update(cx, |this, _| this.window_drag = None).ok();
                        }
                    }
                });
                window.on_mouse_event(move |_: &gpui_kit::MouseExitEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        entity
                            .update(cx, |this, cx| this.pointer_exited(window, cx))
                            .ok();
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// Measures the note for auto-size ([`Self::measure_note`]) after the
    /// editor laid this frame out; a resize it asks for is applied once the
    /// frame is done (outside it, so GPUI's viewport follows the new frame).
    fn auto_size_probe(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity().downgrade();
        let editor = self.current_editor();
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                let id = editor.entity_id();
                let (edits, content) = {
                    let editor = editor.read(cx);
                    (editor.text_edits(), editor.content_height().as_f32())
                };
                entity
                    .update(cx, |this, cx| {
                        this.measure_note(id, edits, content, window, cx)
                    })
                    .ok();
            },
        )
        .absolute()
        .size_0()
    }

    /// The formatting pill in the bottom-right corner of the note, when
    /// shown, then the corner button that shows and hides it (while the pill
    /// is hidden, with the rest of the chrome: `chrome`).
    fn render_format_pill(
        &self,
        chrome: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let entity = cx.entity().downgrade();
        let toggle = move |keyboard: bool, window: &mut Window, cx: &mut App| {
            entity
                .update(cx, |this, cx| {
                    // An open pill menu goes with the pill.
                    this.close_popover_silently(window, cx);
                    this.toggle_format_bar(cx);
                    // A click leaves typing in the note; Space or Enter keeps
                    // the keyboard on the button, to press it again.
                    if !keyboard {
                        this.focus_active(window, cx);
                    }
                })
                .ok();
        };
        let shown = self.settings.show_format_bar;
        // A panel over the note: a press on a pill button only closes it,
        // as anywhere on the note, except the menu buttons, which switch to
        // their menu in one press.
        let dismiss = self
            .popover
            .as_ref()
            .is_some_and(|(popover, _)| !matches!(popover, Popover::Menu(_)))
            .then(|| {
                let entity = cx.entity().downgrade();
                Rc::new(move |window: &mut Window, cx: &mut App| {
                    entity
                        .update(cx, |this, cx| this.close_popover(window, cx))
                        .ok();
                }) as crate::format_bar::OnDismiss
            });
        let corner = crate::format_bar::corner_button(
            shown,
            chrome,
            &self.corner_focus,
            dismiss.clone(),
            toggle,
        )
        .into_any_element();
        if !shown {
            return vec![corner];
        }
        let entity = cx.entity().downgrade();
        let menus = cx.entity().downgrade();
        let editor = self.current_editor();
        let collapsed = self.settings.format_bar_collapsed;
        let show_words =
            crate::format_bar::shows_word_count(collapsed, window.viewport_size().width.as_f32());
        let open = self.format_menu().map(|menu| menu.read(cx).menu());
        let pill = crate::format_bar::format_pill(
            &editor,
            collapsed,
            show_words,
            open,
            Rc::new(move |event, button, window, cx| {
                menus
                    .update(cx, |this, cx| match event {
                        MenuButton::Pressed(menu) => {
                            this.toggle_format_menu(menu, button, window, cx)
                        }
                        MenuButton::Painted => this.follow_format_menu_button(button, window, cx),
                    })
                    .ok();
            }),
            move |window, cx| {
                entity
                    .update(cx, |this, cx| {
                        // Its menu buttons fold away with an open menu.
                        this.close_popover(window, cx);
                        this.toggle_format_bar_collapsed(cx)
                    })
                    .ok();
            },
            dismiss,
            cx,
        );
        // The corner button over the pill's last slot.
        vec![pill.into_any_element(), corner]
    }

    /// While a popup is open: a layer over the whole note (the title bar
    /// included; the title buttons and the pill sit above it) whose press
    /// closes the popup and goes no further, so the dismissing click never
    /// reaches the editor; the note underneath neither scrolls nor hovers.
    fn render_backdrop(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.popover.as_ref()?;
        Some(
            div()
                .id("popover-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_popover(window, cx);
                    }),
                ),
        )
    }

    fn render_editor_area(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let now = Instant::now();
        let mut animating = false;

        let slide = match &self.slide {
            Some(slide) if now < slide.start + Duration::from_millis(theme::SLIDE_MS) => {
                animating = true;
                let (out_x, in_x) = slide_positions(slide, now);
                Some((slide.outgoing.clone(), out_x, in_x))
            }
            _ => None,
        };
        if slide.is_none() {
            self.slide = None;
        }

        let bump_x = match &self.bump {
            Some(bump) => {
                let t = now.duration_since(bump.start).as_secs_f32() * 1000. / BUMP_MS as f32;
                if t < 1. {
                    animating = true;
                    // A short nudge toward the wall and back.
                    -bump.sign * BUMP_PX * (PI * t).sin() * (1. - t)
                } else {
                    self.bump = None;
                    0.
                }
            }
            None => 0.,
        };
        if animating {
            window.request_animation_frame();
        }

        let entity = cx.entity().downgrade();
        let scroll_capture = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !bounds.contains(&event.position) {
                        return;
                    }
                    let owned = entity
                        .update(cx, |this, cx| this.on_scroll(event, window, cx))
                        .unwrap_or(false);
                    if owned {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full();

        let current = self.current_editor();
        let (in_x, outgoing) = match slide {
            Some((outgoing, out_x, in_x)) => (in_x, Some((outgoing, out_x))),
            None => (0., None),
        };
        let offset = px(self.swipe.offset() + bump_x);

        // The whole window: text scrolls under the floating bar and pill.
        div()
            .id("editor-area")
            .absolute()
            .inset_0()
            .overflow_hidden()
            .when_some(outgoing, |area, (outgoing, out_x)| {
                area.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w_full()
                        .left(relative(out_x))
                        .child(outgoing),
                )
            })
            .child(
                // The current editor keeps the same element path whether or
                // not it is sliding, so its element state survives.
                div()
                    .id("current-note")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w_full()
                    .left(relative(in_x))
                    .child(div().relative().size_full().left(offset).child(current)),
            )
            .child(scroll_capture)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Re-applied every frame: AppKit lays the buttons out again on
        // resize, key changes and ordering in; one more frame after a change
        // catches a layout pass that AppKit runs later.
        // The one place the chrome state is applied: the close button here,
        // the title bar buttons and the pill's show button in the same frame
        // below.
        self.sync_pointer_check(window, cx);
        let chrome = self.chrome_visible(window);
        macos::layout_traffic_lights(window, chrome);
        if self.chrome_drawn != Some(chrome) {
            self.chrome_drawn = Some(chrome);
            window.request_animation_frame();
        }
        let editor_area = self.render_editor_area(window, cx);
        let backdrop = self.render_backdrop(cx);
        let root = div()
            .id("workspace")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle);
        Self::on_workspace_actions(root, cx)
            .size_full()
            .overflow_hidden()
            .relative()
            .bg(theme::window_tint())
            .text_color(theme::text())
            .child(editor_area)
            // Both float over the note, which keeps its first and last
            // lines clear of them at rest (`EDITOR_INSETS`).
            .child(self.render_title_bar(chrome, cx))
            .children(backdrop)
            .when(chrome, |root| root.child(self.render_title_buttons(cx)))
            .children(self.render_format_pill(chrome, window, cx))
            .child(self.pointer_tracker(cx))
            .child(self.auto_size_probe(cx))
    }
}

/// What floats over every editor: the title bar above, the formatting pill
/// below. One constant, whatever the pill's state, so showing, hiding or
/// collapsing it never moves the text.
pub const EDITOR_INSETS: Insets = Insets {
    top: px(theme::TITLE_BAR_HEIGHT),
    bottom: px(crate::format_bar::PILL_CLEARANCE),
};

/// A pill menu over its button at `button` (window bounds), measured from
/// the note's bottom-right corner, where the pill is anchored: the menu
/// follows its button on any resize.
fn menu_placement(button: Bounds<Pixels>, window: &Window) -> Placement {
    let corner = window.viewport_size();
    Placement::Around {
        button: [
            (button.origin.x - corner.width).as_f32(),
            (button.origin.y - corner.height).as_f32(),
            button.size.width.as_f32(),
            button.size.height.as_f32(),
        ],
    }
}

/// The window height auto-size asks for a note whose text needs
/// `content` points: the text between the two insets.
pub fn auto_height(content: f32) -> f32 {
    (EDITOR_INSETS.top.as_f32() + content + EDITOR_INSETS.bottom.as_f32()).ceil()
}

/// The space kept on each side of the centred title: the wider of the
/// close button and the title bar buttons.
fn title_side_inset() -> f32 {
    let buttons =
        3. * theme::TITLE_BUTTON + 2. * theme::TITLE_BUTTON_GAP + theme::TITLE_BUTTONS_INSET;
    theme::TITLE_X.max(buttons) + theme::TITLE_BUTTON_GAP * 4.
}

fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            margin_notes::IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
        })
}

/// (outgoing x, incoming x) as fractions of the width, at `now`.
fn slide_positions(slide: &Slide, now: Instant) -> (f32, f32) {
    let t = (now.duration_since(slide.start).as_secs_f32() * 1000. / theme::SLIDE_MS as f32)
        .clamp(0., 1.);
    let p = ease_out_cubic(t);
    let out_to = -slide.sign;
    (
        slide.outgoing_from + (out_to - slide.outgoing_from) * p,
        slide.sign * (1. - p),
    )
}

fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

fn direction_sign(direction: SwipeDirection) -> f32 {
    match direction {
        SwipeDirection::Next => 1.,
        SwipeDirection::Previous => -1.,
    }
}

fn list_notes(store: &Store) -> Vec<NoteMeta> {
    store.list().unwrap_or_else(|err| {
        eprintln!("margin: cannot list notes: {err}");
        Vec::new()
    })
}

// ---- Shared chrome --------------------------------------------------------

/// A plain icon button with a continuous-corner hover wash and a tooltip
/// (title bar, notes browser rows).
pub(crate) fn icon_button(
    id: &'static str,
    glyph: Icon,
    label: &'static str,
    keys: Option<&'static str>,
) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex_none()
        .size(px(theme::TITLE_BUTTON))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .rounded(px(theme::TITLE_BUTTON_RADIUS))
        // One hover and pressed wash for every chrome button.
        .hover(|style| style.bg(theme::hover()))
        .active(|style| style.bg(theme::pressed()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            icon(glyph)
                .size(px(theme::TITLE_ICON))
                .text_color(theme::title_icon()),
        )
        .tooltip(move |_, cx| -> AnyView {
            cx.new(|_| Tip {
                label: label.into(),
                keys: keys.map(SharedString::from),
            })
            .into()
        })
}

struct Tip {
    label: SharedString,
    keys: Option<SharedString>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(theme::surface())
            .border_1()
            .border_color(theme::border())
            .text_size(px(11.))
            .text_color(theme::text())
            .child(self.label.clone())
            .children(
                self.keys
                    .clone()
                    .map(|keys| div().text_color(theme::text_dim()).child(keys)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_moving_between_the_note_and_its_popup_never_hides() {
        // The popup took key from the note, or is still on its way to it.
        assert_eq!(
            key_change(false, Some(true), true, false),
            KeyChange::default()
        );
        // A click on the note took key back: only the popup closes.
        assert_eq!(
            key_change(true, Some(false), true, false),
            KeyChange {
                close_popup: true,
                hide: false
            }
        );
        // The note alone, key or not, without hide-on-blur: nothing.
        assert_eq!(key_change(true, None, true, false), KeyChange::default());
        assert_eq!(key_change(false, None, false, false), KeyChange::default());
    }

    #[test]
    fn another_app_taking_key_closes_the_popup_and_hides_on_blur() {
        assert_eq!(
            key_change(false, Some(false), true, false),
            KeyChange {
                close_popup: true,
                hide: true
            }
        );
        assert_eq!(
            key_change(false, Some(false), false, false),
            KeyChange {
                close_popup: true,
                hide: false
            }
        );
        assert_eq!(
            key_change(false, None, true, false),
            KeyChange {
                close_popup: false,
                hide: true
            }
        );
        // A system modal (open panel, color panel) has key: nothing moves.
        assert_eq!(
            key_change(false, Some(false), true, true),
            KeyChange::default()
        );
        assert_eq!(key_change(false, None, true, true), KeyChange::default());
    }

    #[test]
    fn image_paths_are_recognized_by_extension() {
        assert!(is_image_path(Path::new("/tmp/a.PNG")));
        assert!(is_image_path(Path::new("b.jpeg")));
        assert!(!is_image_path(Path::new("notes.md")));
        assert!(!is_image_path(Path::new("png")));
    }
}
