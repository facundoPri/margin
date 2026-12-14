//! Which theme shows: the appearance chosen in Settings (System, Light or
//! Dark, a theme for each, the accent source) resolved against what macOS
//! says now (dark or light, the accent color, Reduce Transparency).
//!
//! [`resolve`] is pure. The live state (the last choice applied and the
//! system values) lives here: every Settings change goes through [`apply`],
//! every system change through [`set_system`], and both re-resolve into
//! [`theme::set_active`]. On macOS, [`observe_system`] keeps the system
//! values live: AppKit callbacks → an `async_channel` → a `cx.spawn` task
//! (the `hotkey.rs` pattern). The read happens in that task, on a later
//! main-loop turn, after macOS has updated the defaults behind the change.
//!
//! The shared `NSColorPanel` is bridged here too ([`pick_color`]).
//!
//! The system is read from `NSApp`, never from a window: `apply_material`
//! forces each window's appearance to its palette's darkness.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::App;

use crate::material::{ColorRole, Hsl, MaterialMode, ThemeSpec, builtin_themes};
use crate::settings::{AccentSource, Look, Slot};
use crate::{theme, theme_list};

/// What macOS says now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct System {
    /// The system appearance is dark (Dark, or Auto at night).
    pub dark: bool,
    /// The macOS accent color in sRGB; `None` when it cannot be read.
    pub accent: Option<Hsl>,
    /// Accessibility → Display → Reduce Transparency.
    pub reduce_transparency: bool,
}

impl Default for System {
    /// Without AppKit (tests): dark, so the default theme is Margin's.
    fn default() -> Self {
        Self {
            dark: true,
            accent: None,
            reduce_transparency: false,
        }
    }
}

/// The theme stored in `slot`, else that slot's default built-in (a theme
/// deleted by hand from `settings.json`).
pub fn slot_theme(
    look: &Look,
    slot: Slot,
    builtins: &[ThemeSpec],
    custom: &[ThemeSpec],
) -> ThemeSpec {
    theme_list::find(look.theme(slot), builtins, custom)
        .cloned()
        .unwrap_or_else(|| theme_list::resolve(slot.default_theme(), builtins, custom))
}

/// The theme to paint: the slot the appearance picks for `system`, with the
/// macOS accent when chosen (and known) and an opaque material under
/// Reduce Transparency. The result is only painted; it is never saved, so
/// switching mode or accent never rewrites a theme.
pub fn resolve(
    look: &Look,
    custom: &[ThemeSpec],
    system: System,
    builtins: &[ThemeSpec],
) -> ThemeSpec {
    let slot = look.appearance.slot(system.dark);
    painted(
        slot_theme(look, slot, builtins, custom),
        look.accent,
        system,
    )
}

/// `spec` as painted now: with the macOS accent when `accent` asks for it
/// (and it is known), Solid under Reduce Transparency.
pub fn painted(mut spec: ThemeSpec, accent: AccentSource, system: System) -> ThemeSpec {
    // The palette holds the accent to its contrast minimum (≥4.5:1 on the
    // surface), so any macOS accent stays readable.
    if accent == AccentSource::System
        && let Some(color) = system.accent
    {
        spec.set_color(ColorRole::Accent, color);
    }
    if system.reduce_transparency {
        spec.mode = MaterialMode::Solid;
    }
    spec
}

// ---- Live state ----------------------------------------------------------------

#[derive(Default)]
struct State {
    look: Look,
    custom: Vec<ThemeSpec>,
    /// `MARGIN_THEME` (QA and captures): shown in both slots.
    theme_override: Option<String>,
    system: System,
    /// The color panel's current client.
    picker: Option<Picker>,
    /// Tests: stands in for AppKit's "the color panel is key".
    panel_key_stand_in: bool,
}

impl State {
    fn resolved(&self) -> ThemeSpec {
        let mut look = self.look.clone();
        if let Some(name) = &self.theme_override {
            for slot in Slot::ALL {
                *look.theme_mut(slot) = name.clone();
            }
        }
        resolve(&look, &self.custom, self.system, &builtin_themes())
    }
}

thread_local! {
    // GPUI runs on one thread; each test thread gets its own state.
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// What macOS says now (as last read).
pub fn system() -> System {
    STATE.with_borrow(|state| state.system)
}

/// Startup, before any window: records the choice and makes the resolved
/// theme the palette source ([`theme::install`]). `theme_override` names a
/// theme shown whatever the appearance (`MARGIN_THEME`).
pub fn install(look: &Look, custom: &[ThemeSpec], theme_override: Option<String>) -> ThemeSpec {
    let spec = STATE.with_borrow_mut(|state| {
        state.look = look.clone();
        state.custom = custom.to_vec();
        state.theme_override = theme_override;
        state.resolved()
    });
    theme::install(&spec);
    spec
}

/// A Settings change: records the choice and shows the resolved theme live.
/// The first one ends `MARGIN_THEME`'s override, so what is chosen shows.
pub fn apply(look: &Look, custom: &[ThemeSpec], cx: &mut App) {
    STATE.with_borrow_mut(|state| {
        state.look = look.clone();
        state.custom = custom.to_vec();
        state.theme_override = None;
    });
    reapply(cx);
}

/// A system change (and tests flipping the system): re-resolves live when
/// anything changed. `settings.json` is not touched.
pub fn set_system(system: System, cx: &mut App) {
    let changed =
        STATE.with_borrow_mut(|state| std::mem::replace(&mut state.system, system) != system);
    if changed {
        reapply(cx);
    }
}

fn reapply(cx: &mut App) {
    let spec = STATE.with_borrow(State::resolved);
    theme::set_active(&spec, cx);
}

// ---- Color panel -------------------------------------------------------------

type OnPick = Rc<dyn Fn(Hsl, &mut App)>;

struct Picker {
    on_pick: OnPick,
    on_close: Rc<dyn Fn(&mut App)>,
    on_resign_key: Rc<dyn Fn(&mut App)>,
}

/// Opens the shared macOS color panel on `color`; every change the user
/// makes calls `on_pick` (continuously, while dragging), `on_resign_key`
/// runs each time the panel gives up the keyboard (it may have gone to
/// another app), and `on_close` once when the panel closes. A new call
/// while the panel is open takes it over without calling the previous
/// client back: the caller is that client (Settings, the one color panel
/// user), often inside its own update.
pub fn pick_color(
    color: Hsl,
    on_pick: impl Fn(Hsl, &mut App) + 'static,
    on_close: impl Fn(&mut App) + 'static,
    on_resign_key: impl Fn(&mut App) + 'static,
) {
    STATE.with_borrow_mut(|state| {
        state.picker = Some(Picker {
            on_pick: Rc::new(on_pick),
            on_close: Rc::new(on_close),
            on_resign_key: Rc::new(on_resign_key),
        })
    });
    #[cfg(target_os = "macos")]
    native::show_color_panel(color);
    #[cfg(not(target_os = "macos"))]
    let _ = color;
}

/// The color panel is open for a client.
pub fn color_panel_open() -> bool {
    STATE.with_borrow(|state| state.picker.is_some())
}

/// The color panel has the keyboard now (its own field was clicked); never
/// without AppKit.
pub fn color_panel_is_key() -> bool {
    #[cfg(target_os = "macos")]
    let key = native::color_panel_is_key();
    #[cfg(not(target_os = "macos"))]
    let key = false;
    key || STATE.with_borrow(|state| state.panel_key_stand_in)
}

/// Tests: stands in for AppKit's key state of the color panel (no panel
/// exists without AppKit), as [`color_panel_is_key`] reports it.
pub fn set_color_panel_key_stand_in(key: bool) {
    STATE.with_borrow_mut(|state| state.panel_key_stand_in = key);
}

/// The color panel gave up the keyboard: what its resign-key notification
/// delivers (tests call it to stand in for the panel). Its client re-checks
/// who has the keyboard; nothing else would when it went to another app.
pub fn color_panel_resigned_key(cx: &mut App) {
    let on_resign_key =
        STATE.with_borrow(|state| state.picker.as_ref().map(|p| p.on_resign_key.clone()));
    if let Some(on_resign_key) = on_resign_key {
        on_resign_key(cx);
    }
}

/// A color chosen in the panel: what its action delivers (tests call it to
/// stand in for the panel).
pub fn color_picked(color: Hsl, cx: &mut App) {
    let on_pick = STATE.with_borrow(|state| state.picker.as_ref().map(|p| p.on_pick.clone()));
    if let Some(on_pick) = on_pick {
        on_pick(color, cx);
    }
}

/// Closes the color panel (if open) and forgets its client.
pub fn close_color_panel(cx: &mut App) {
    #[cfg(target_os = "macos")]
    native::hide_color_panel();
    color_panel_closed(cx);
}

fn color_panel_closed(cx: &mut App) {
    #[cfg(target_os = "macos")]
    native::clear_color_panel_target();
    let picker = STATE.with_borrow_mut(|state| state.picker.take());
    if let Some(picker) = picker {
        (picker.on_close)(cx);
    }
}

// ---- AppKit ----------------------------------------------------------------------

/// Something AppKit reported, forwarded to the foreground task.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum Event {
    SystemChanged,
    ColorPicked(Hsl),
    ColorPanelClosed,
    ColorPanelResignedKey,
}

/// Reads the system values now and keeps them live (macOS): the app's
/// effective appearance (KVO) with `AppleInterfaceThemeChangedNotification`
/// as a backstop, the accent color, and Reduce Transparency. Also routes the
/// color panel. Call once at startup, before [`install`].
pub fn observe_system(cx: &mut App) {
    let (tx, rx) = async_channel::unbounded::<Event>();
    #[cfg(target_os = "macos")]
    {
        if let Some(system) = native::read_system() {
            STATE.with_borrow_mut(|state| state.system = system);
        }
        native::install(tx);
    }
    #[cfg(not(target_os = "macos"))]
    drop(tx);
    cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv().await {
            cx.update(|cx| match event {
                Event::SystemChanged =>
                {
                    #[cfg(target_os = "macos")]
                    if let Some(system) = native::read_system() {
                        set_system(system, cx);
                    }
                }
                Event::ColorPicked(color) => color_picked(color, cx),
                Event::ColorPanelClosed => color_panel_closed(cx),
                Event::ColorPanelResignedKey => color_panel_resigned_key(cx),
            });
        }
    })
    .detach();
}

#[cfg(target_os = "macos")]
mod native {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;

    use async_channel::Sender;
    use gpui_kit::Rgba;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSColor, NSColorPanel,
        NSColorSpace, NSPopUpMenuWindowLevel, NSSystemColorsDidChangeNotification,
        NSWindowCollectionBehavior, NSWindowDidResignKeyNotification,
        NSWindowWillCloseNotification, NSWorkspace,
    };
    use objc2_foundation::{
        MainThreadMarker, NSArray, NSDistributedNotificationCenter, NSKeyValueObservingOptions,
        NSNotification, NSNotificationCenter, NSObjectNSKeyValueObserverRegistration,
        NSObjectProtocol, NSString, ns_string,
    };

    use super::{Event, System};
    use crate::material::Hsl;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and `Observer`
        // does not implement `Drop`.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        #[ivars = Sender<Event>]
        struct Observer;

        unsafe impl NSObjectProtocol for Observer {}

        impl Observer {
            // SAFETY: notification selectors take the NSNotification and
            // return void.
            #[unsafe(method(systemChanged:))]
            fn system_changed(&self, _notification: &NSNotification) {
                self.send(Event::SystemChanged);
            }

            // SAFETY: NSKeyValueObserving's
            // `observeValueForKeyPath:ofObject:change:context:` signature.
            #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
            fn observe_value(
                &self,
                _key_path: Option<&NSString>,
                _object: Option<&AnyObject>,
                _change: Option<&AnyObject>,
                _context: *mut c_void,
            ) {
                self.send(Event::SystemChanged);
            }

            // SAFETY: an `action:` selector: one object argument (the
            // panel), void.
            #[unsafe(method(changeColor:))]
            fn change_color(&self, _sender: Option<&AnyObject>) {
                let mtm = self.mtm();
                if let Some(color) = srgb(&NSColorPanel::sharedColorPanel(mtm).color()) {
                    self.send(Event::ColorPicked(color));
                }
            }

            #[unsafe(method(colorPanelWillClose:))]
            fn color_panel_will_close(&self, _notification: &NSNotification) {
                self.send(Event::ColorPanelClosed);
            }

            #[unsafe(method(colorPanelDidResignKey:))]
            fn color_panel_did_resign_key(&self, _notification: &NSNotification) {
                self.send(Event::ColorPanelResignedKey);
            }
        }
    );

    impl Observer {
        fn new(mtm: MainThreadMarker, tx: Sender<Event>) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(tx);
            // SAFETY: NSObject's designated initializer.
            unsafe { msg_send![super(this), init] }
        }

        fn send(&self, event: Event) {
            // Unbounded: fails only once the draining task is gone.
            let _ = self.ivars().try_send(event);
        }
    }

    thread_local! {
        // Lives for the app: observers and the panel target are never removed.
        static OBSERVER: RefCell<Option<Retained<Observer>>> = const { RefCell::new(None) };
        // The panel's will-close and resign-key observers are registered (on
        // first show: the panel is never created before the user asks for
        // it).
        static PANEL_OBSERVED: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn install(tx: Sender<Event>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let observer = Observer::new(mtm, tx);
        let app = NSApplication::sharedApplication(mtm);
        let target: &AnyObject = &observer;
        // SAFETY: `observer` implements each selector with the signature
        // registered, and lives for the rest of the app (`OBSERVER`).
        unsafe {
            app.addObserver_forKeyPath_options_context(
                &observer,
                ns_string!("effectiveAppearance"),
                NSKeyValueObservingOptions::New,
                std::ptr::null_mut(),
            );
            // Not documented, but what macOS posts when the appearance flips
            // (Auto included): a backstop for the KVO above.
            NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object(
                target,
                sel!(systemChanged:),
                Some(ns_string!("AppleInterfaceThemeChangedNotification")),
                None,
            );
            let center = NSNotificationCenter::defaultCenter();
            center.addObserver_selector_name_object(
                target,
                sel!(systemChanged:),
                Some(NSSystemColorsDidChangeNotification),
                None,
            );
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .addObserver_selector_name_object(
                    target,
                    sel!(systemChanged:),
                    Some(ns_string!(
                        "NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification"
                    )),
                    None,
                );
        }
        OBSERVER.set(Some(observer));
    }

    pub(super) fn read_system() -> Option<System> {
        let mtm = MainThreadMarker::new()?;
        // SAFETY: framework constants, read on the main thread.
        let (aqua, dark_aqua) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
        let names = NSArray::from_slice(&[aqua, dark_aqua]);
        let dark = NSApplication::sharedApplication(mtm)
            .effectiveAppearance()
            .bestMatchFromAppearancesWithNames(&names)
            .is_some_and(|name| &*name == dark_aqua);
        let workspace = NSWorkspace::sharedWorkspace();
        // SAFETY: `- (BOOL)accessibilityDisplayShouldReduceTransparency`
        // (NSWorkspace, macOS 10.10+).
        let reduce_transparency: bool =
            unsafe { msg_send![&workspace, accessibilityDisplayShouldReduceTransparency] };
        Some(System {
            dark,
            accent: srgb(&NSColor::controlAccentColor()),
            reduce_transparency,
        })
    }

    /// A color in sRGB, whatever space it came in.
    fn srgb(color: &NSColor) -> Option<Hsl> {
        let c = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
        let rgb = Rgba {
            r: c.redComponent() as f32,
            g: c.greenComponent() as f32,
            b: c.blueComponent() as f32,
            a: 1.,
        };
        Some(Hsl::from_hsla(rgb.into()))
    }

    pub(super) fn show_color_panel(color: Hsl) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let panel = NSColorPanel::sharedColorPanel(mtm);
        let c = color.clamped().to_hsla(1.).to_rgb();
        // Before the target is set: setting the color must not echo back as
        // an edit (that would round the saved color).
        clear_color_panel_target();
        panel.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
            c.r as f64, c.g as f64, c.b as f64, 1.,
        ));
        panel.setShowsAlpha(false);
        panel.setContinuous(true);
        // Above Margin's pop-up-level panels, on every Space, and never
        // taking key unless its own field is clicked, so the Settings panel
        // keeps it.
        panel.setLevel(NSPopUpMenuWindowLevel + 1);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setHidesOnDeactivate(false);
        OBSERVER.with_borrow(|observer| {
            if let Some(observer) = observer {
                if !PANEL_OBSERVED.replace(true) {
                    let target: &AnyObject = observer;
                    // SAFETY: `Observer` implements `colorPanelWillClose:`
                    // and `colorPanelDidResignKey:`, and lives for the rest
                    // of the app, like the panel.
                    unsafe {
                        let center = NSNotificationCenter::defaultCenter();
                        center.addObserver_selector_name_object(
                            target,
                            sel!(colorPanelWillClose:),
                            Some(NSWindowWillCloseNotification),
                            Some(&panel),
                        );
                        center.addObserver_selector_name_object(
                            target,
                            sel!(colorPanelDidResignKey:),
                            Some(NSWindowDidResignKeyNotification),
                            Some(&panel),
                        );
                    }
                }
                // SAFETY: `Observer` implements `changeColor:`; it lives for
                // the app, and the target is cleared on close anyway.
                unsafe {
                    panel.setTarget(Some(observer));
                    panel.setAction(Some(sel!(changeColor:)));
                }
            }
        });
        panel.orderFront(None);
    }

    pub(super) fn color_panel_is_key() -> bool {
        MainThreadMarker::new().is_some_and(|mtm| {
            NSColorPanel::sharedColorPanelExists(mtm)
                && NSColorPanel::sharedColorPanel(mtm).isKeyWindow()
        })
    }

    pub(super) fn clear_color_panel_target() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if NSColorPanel::sharedColorPanelExists(mtm) {
            let panel = NSColorPanel::sharedColorPanel(mtm);
            // SAFETY: clearing target and action is always valid.
            unsafe {
                panel.setTarget(None);
                panel.setAction(None);
            }
        }
    }

    pub(super) fn hide_color_panel() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if NSColorPanel::sharedColorPanelExists(mtm) {
            clear_color_panel_target();
            NSColorPanel::sharedColorPanel(mtm).orderOut(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Appearance, Settings};
    use crate::tone::Palette;

    const LIGHT: System = System {
        dark: false,
        accent: None,
        reduce_transparency: false,
    };
    const DARK: System = System {
        dark: true,
        ..LIGHT
    };

    fn look(appearance: Appearance, light: &str, dark: &str) -> Look {
        Look {
            appearance,
            light_theme: light.into(),
            dark_theme: dark.into(),
            accent: AccentSource::Theme,
        }
    }

    #[test]
    fn system_follows_macos_and_light_or_dark_pin_it() {
        let builtins = builtin_themes();
        let name = |look: &Look, system| resolve(look, &[], system, &builtins).name;
        let system = look(Appearance::System, "Paper", "Nord");
        assert_eq!(name(&system, LIGHT), "Paper");
        assert_eq!(name(&system, DARK), "Nord");
        for sys in [LIGHT, DARK] {
            assert_eq!(
                name(&look(Appearance::Light, "Paper", "Nord"), sys),
                "Paper"
            );
            assert_eq!(name(&look(Appearance::Dark, "Paper", "Nord"), sys), "Nord");
        }
        // A slot naming a theme that is gone shows that slot's default.
        let gone = look(Appearance::System, "Gone", "Gone");
        assert_eq!(name(&gone, LIGHT), "Daylight");
        assert_eq!(name(&gone, DARK), "Margin");
    }

    #[test]
    fn a_fresh_install_follows_the_system_with_a_light_and_a_dark_theme() {
        let builtins = builtin_themes();
        let fresh = Settings::default().look();
        assert_eq!(fresh.appearance, Appearance::System);
        let light = resolve(&fresh, &[], LIGHT, &builtins);
        let dark = resolve(&fresh, &[], DARK, &builtins);
        assert!(
            !Palette::derive(&light).dark,
            "{} reads as light",
            light.name
        );
        assert!(Palette::derive(&dark).dark, "{} reads as dark", dark.name);
        assert_eq!(dark, ThemeSpec::default());
    }

    #[test]
    fn every_builtin_in_a_pre_v05_file_shows_the_same_under_both_systems() {
        let builtins = builtin_themes();
        let mine = ThemeSpec {
            name: "Mine".into(),
            lightness: 92.,
            ..ThemeSpec::default()
        };
        let names = builtins
            .iter()
            .map(|t| t.name.clone())
            .chain(["Mine".into()]);
        for name in names {
            let mut settings = Settings {
                theme: name.clone(),
                custom_themes: vec![mine.clone()],
                ..Settings::default()
            };
            settings.migrate_single_theme(&builtins);
            let expected = theme_list::resolve(&name, &builtins, &settings.custom_themes);
            for system in [LIGHT, DARK] {
                let shown = resolve(&settings.look(), &settings.custom_themes, system, &builtins);
                assert_eq!(shown, expected, "{name} under {system:?}");
            }
            assert_eq!(settings.theme, name, "the old key is kept as it was");
            assert_ne!(settings.appearance, Appearance::System, "{name} is pinned");
        }
    }

    #[test]
    fn the_macos_accent_is_painted_but_never_saved_into_the_theme() {
        let builtins = builtin_themes();
        let blue = Hsl(211., 100., 50.);
        let custom = vec![ThemeSpec {
            name: "Mine".into(),
            ..ThemeSpec::default()
        }];
        let mut look = look(Appearance::Dark, "Daylight", "Mine");
        let system = System {
            accent: Some(blue),
            ..DARK
        };
        assert_eq!(
            resolve(&look, &custom, system, &builtins).color_of(ColorRole::Accent),
            ThemeSpec::default().color_of(ColorRole::Accent),
            "the theme's accent by default"
        );
        look.accent = AccentSource::System;
        let shown = resolve(&look, &custom, system, &builtins);
        assert_eq!(shown.color_of(ColorRole::Accent), Some(blue));
        assert_eq!(
            custom[0],
            ThemeSpec {
                name: "Mine".into(),
                ..ThemeSpec::default()
            }
        );
        // Unknown accent (no AppKit): the theme's.
        let shown = resolve(&look, &custom, DARK, &builtins);
        assert_eq!(
            shown.color_of(ColorRole::Accent),
            custom[0].color_of(ColorRole::Accent)
        );
        // Held to the accent minimum on the surface (≥3:1 asked, 4.5 kept),
        // even for a dark accent on a dark theme.
        let navy = System {
            accent: Some(Hsl(230., 80., 15.)),
            ..DARK
        };
        let p = Palette::derive(&resolve(&look, &custom, navy, &builtins));
        let ratio = crate::tone::contrast(p.accent.into(), p.surface_estimate.into());
        assert!(ratio >= 3., "{ratio}");
    }

    #[test]
    fn reduce_transparency_makes_every_surface_opaque() {
        let builtins = builtin_themes();
        let look = Settings::default().look();
        for system in [LIGHT, DARK] {
            let system = System {
                reduce_transparency: true,
                ..system
            };
            let spec = resolve(&look, &[], system, &builtins);
            assert_eq!(spec.mode, MaterialMode::Solid);
            let p = Palette::derive(&spec);
            assert_eq!(p.popover_bg.a, 1.);
            assert_eq!(p.sheet_bg.a, 1.);
            assert_eq!(p.window_tint.a, 1.);
        }
    }

    #[gpui_kit::test]
    fn a_system_flip_re_resolves_live(cx: &mut gpui_kit::TestAppContext) {
        let look = look(Appearance::System, "Paper", "Nord");
        install(&look, &[], None);
        assert_eq!(theme::active_spec().name, "Nord");
        cx.update(|cx| set_system(LIGHT, cx));
        assert_eq!(theme::active_spec().name, "Paper");
        assert!(!theme::is_dark());
        cx.update(|cx| set_system(DARK, cx));
        assert_eq!(theme::active_spec().name, "Nord");
        // The override shows one theme whatever the system.
        install(&look, &[], Some("Dracula".into()));
        cx.update(|cx| set_system(LIGHT, cx));
        assert_eq!(theme::active_spec().name, "Dracula");
        // Until a theme is chosen in Settings: then that shows.
        let chosen = self::look(Appearance::Light, "Nord", "Nord");
        cx.update(|cx| apply(&chosen, &[], cx));
        assert_eq!(theme::active_spec().name, "Nord");
        cx.update(|cx| set_system(DARK, cx));
        assert_eq!(theme::active_spec().name, "Nord");
    }
}
