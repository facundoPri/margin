pub mod actions;
pub mod appearance;
pub mod autosize;
pub mod chrome;
pub mod editor;
pub mod format_bar;
pub mod hotkey;
pub mod icons;
pub mod macos;
pub mod material;
pub mod paths;
pub mod picker;
pub mod popup;
pub mod rates;
pub mod settings;
pub mod settings_view;
pub mod squircle;
pub mod swipe;
pub mod switcher;
pub mod text_field;
pub mod theme;
pub mod theme_list;
pub mod tone;
pub mod updater;
pub mod workspace;

use std::sync::Arc;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, px, size,
};
use margin_calc::Calculator;
use margin_notes::Store;

use crate::workspace::{Workspace, WorkspaceOptions};

pub fn run() {
    gpui_kit::application()
        .with_assets(icons::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            editor::init(cx);
            workspace::init(cx);
            macos::configure_app(cx);
            appearance::observe_system(cx);

            let options = WorkspaceOptions::from_disk();
            let mut store = open_notes(&options.settings);
            ensure_welcome(&mut store, &options.settings.hotkey);
            let hotkey_spec = options.settings.hotkey.clone();
            // QA and captures: `MARGIN_THEME=<name>` shows that theme
            // whatever the appearance.
            let theme = appearance::install(
                &options.settings.look(),
                &options.settings.custom_themes,
                std::env::var("MARGIN_THEME").ok(),
            );

            let calc = Arc::new(Calculator::new(rates::load_cached()));
            let frame = options.state.frame;
            let (min_w, min_h) = macos::MIN_WINDOW_SIZE;
            let (window, workspace) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(initial_bounds(frame, cx))),
                    kind: WindowKind::PopUp,
                    titlebar: Some(gpui_kit::TitlebarOptions {
                        title: Some("Margin".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(gpui_kit::point(
                            px(theme::TRAFFIC_LIGHT_POSITION.0),
                            px(theme::TRAFFIC_LIGHT_POSITION.1),
                        )),
                    }),
                    is_resizable: true,
                    is_minimizable: false,
                    app_owns_titlebar_drag: true,
                    window_min_size: Some(size(px(min_w), px(min_h))),
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| Workspace::with_store(store, calc.clone(), options, window, cx))
                },
            )
            .expect("open window");
            // The saved frame is in AppKit screen coordinates; GPUI bounds are
            // relative to a display, so restore through AppKit.
            window
                .update(cx, |_, window, _| {
                    macos::configure_window(window);
                    debug_assert_eq!(macos::window_animates(window), Some(false));
                    macos::apply_material(window, &theme::active_spec(), theme::is_dark())
                })
                .ok();
            if let Some(restore) = frame.and_then(|frame| {
                window
                    .update(cx, |_, window, cx| {
                        macos::set_window_frame(window, frame, cx)
                    })
                    .ok()
            }) {
                // Lands after the first frame: auto-size fits the restored
                // frame again.
                let workspace = workspace.clone();
                cx.spawn(async move |cx| {
                    restore.await;
                    cx.update(|cx| {
                        with_workspace(window, &workspace, cx, Workspace::frame_restored)
                    });
                })
                .detach();
            }
            // Over the glass installed above, before the first show.
            theme::set_active(&theme, cx);

            // A failure leaves the listener installed: Settings can record
            // another shortcut.
            if let Err(err) = hotkey::install(&hotkey_spec, cx, {
                let workspace = workspace.clone();
                move |cx| with_workspace(window, &workspace, cx, Workspace::toggle)
            }) {
                eprintln!("margin: global hotkey unavailable: {err}");
            }

            macos::install_status_item(cx, updater::is_bundled(), {
                let workspace = workspace.clone();
                move |action, cx| match action {
                    macos::StatusAction::Toggle => {
                        with_workspace(window, &workspace, cx, Workspace::toggle)
                    }
                    macos::StatusAction::NewNote => {
                        with_workspace(window, &workspace, cx, |ws, window, cx| {
                            if !macos::is_window_visible(window) {
                                ws.show(window, cx);
                            }
                            ws.new_note(window, cx);
                        })
                    }
                    macos::StatusAction::OpenSettings => {
                        with_workspace(window, &workspace, cx, |ws, window, cx| {
                            if !macos::is_window_visible(window) {
                                ws.show(window, cx);
                            }
                            ws.open_settings(window, cx);
                        })
                    }
                    macos::StatusAction::CheckForUpdates => {
                        // Sparkle's windows sit at the normal level, under
                        // the floating panel; hiding also saves edits.
                        with_workspace(window, &workspace, cx, |ws, window, cx| {
                            if macos::is_window_visible(window) {
                                ws.hide(window, cx);
                            }
                        });
                        updater::check_for_updates();
                    }
                    macos::StatusAction::Quit => cx.quit(),
                }
            });
            macos::set_status_hotkey(&hotkey_spec);
            // Launching opens the panel key so typing works right away.
            with_workspace(window, &workspace, cx, Workspace::show);

            if rates::needs_refresh() {
                let fetch = cx.background_spawn(async { rates::fetch_and_cache() });
                cx.spawn(async move |cx| match fetch.await {
                    Ok(rates) => {
                        let calc = Arc::new(Calculator::new(rates));
                        cx.update(|cx| {
                            workspace.update(cx, |ws, cx| ws.set_calculator(calc, cx));
                        });
                    }
                    Err(err) => eprintln!("margin: rates refresh failed: {err}"),
                })
                .detach();
            }
        });
}

fn with_workspace(
    window: AnyWindowHandle,
    workspace: &Entity<Workspace>,
    cx: &mut App,
    f: impl FnOnce(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>),
) {
    window
        .update(cx, |_, window, cx| {
            workspace.update(cx, |ws, cx| f(ws, window, cx))
        })
        .ok();
}

/// The chosen notes folder, or the default one when it cannot be opened
/// (an unplugged drive, say), so Margin always starts.
fn open_notes(settings: &settings::Settings) -> Store {
    let dir = settings.notes_dir();
    Store::open(&dir).unwrap_or_else(|err| {
        eprintln!(
            "margin: cannot open {}: {err}; using the default folder",
            dir.display()
        );
        Store::open(paths::notes_dir()).expect("open the notes directory")
    })
}

/// Centered on the primary display at the saved size (else the default);
/// [`macos::set_window_frame`] then moves it to the saved position.
fn initial_bounds(frame: Option<[f32; 4]>, cx: &App) -> Bounds<gpui_kit::Pixels> {
    let (w, h) = match frame {
        Some([_, _, w, h]) if w.is_finite() && h.is_finite() => (w, h),
        _ => theme::DEFAULT_WINDOW_SIZE,
    };
    let (min_w, min_h) = macos::MIN_WINDOW_SIZE;
    Bounds::centered(None, size(px(w.max(min_w)), px(h.max(min_h))), cx)
}

/// First run (an empty notes dir): a short tour of markdown and math.
pub fn ensure_welcome(store: &mut Store, hotkey_spec: &str) {
    if store.list().map(|notes| notes.is_empty()).unwrap_or(false)
        && let Err(err) = store.create(None, &welcome_text(hotkey_spec))
    {
        eprintln!("margin: cannot create the welcome note: {err}");
    }
}

pub fn welcome_text(hotkey_spec: &str) -> String {
    format!(
        "# Welcome to Margin

A floating scratchpad. Markdown styles as you type; math answers in the margin.

## Try it
- [x] Press {} anywhere to show or hide Margin
- [ ] Press ⌘N for a new note, ⌘[ and ⌘] (or swipe) to flip notes
- [ ] Press ⌘P to search every note

## Math
price = 1200
price * 12
20% of 150
sum

## Units and money
5 km in miles
100 USD in EUR
",
        hotkey_label(hotkey_spec)
    )
}

/// `"ctrl+cmd+KeyN"` → `"⌃⌘N"`.
pub fn hotkey_label(spec: &str) -> String {
    spec.split('+')
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "⌃".to_owned(),
            "cmd" | "super" | "command" | "meta" => "⌘".to_owned(),
            "alt" | "option" => "⌥".to_owned(),
            "shift" => "⇧".to_owned(),
            "space" => "Space".to_owned(),
            _ => part
                .strip_prefix("Key")
                .or_else(|| part.strip_prefix("Digit"))
                .unwrap_or(part)
                .to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_labels() {
        assert_eq!(hotkey_label("ctrl+cmd+KeyN"), "⌃⌘N");
        assert_eq!(hotkey_label("shift+alt+Digit1"), "⇧⌥1");
        assert!(welcome_text("ctrl+cmd+KeyN").contains("⌃⌘N"));
    }
}
