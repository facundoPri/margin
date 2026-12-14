# macOS and Rust API facts

Researched 2026-12-11 and checked against the crate sources.

## GPUI (`gpui-kit = "=0.7.1"`, i.e. `gpui-pre 0.3.8`)
- `WindowKind::PopUp` in `gpui-pre-macos/src/window.rs` (around lines 1019 and 1228) creates a `GPUIPanel` (an `NSPanel` subclass) with:
  - `NSWindowStyleMaskNonactivatingPanel`;
  - level `NSPopUpWindowLevel` (101);
  - collection behavior `CanJoinAllSpaces | FullScreenAuxiliary`.
  
  That is exactly the recipe that floats above other apps' full-screen Spaces ([ultravires](https://www.ultravires.me/back-end/macos-window-above-fullscreen), [tauri-nspanel notes](https://tinyforge.store/blog/tauri-nspanel-fullscreen-overlay)). `canBecomeKeyWindow` returns YES, so the panel takes keyboard focus without activating the app.
- `App::set_activation_policy(ActivationPolicy::Accessory)` gives an app with no Dock icon.
- `ScrollWheelEvent { delta, touch_phase, .. }` carries `TouchPhase::{Started, Moved, Ended}` for trackpad gestures.
- `gpui_kit::test::TestWindowExt` provides `find`, `click`, `press`, `input` and `scroll` on test windows. Use `#[gpui_kit::test]`.

## global-hotkey ([docs.rs](https://docs.rs/global-hotkey/latest/global_hotkey/), [README](https://github.com/tauri-apps/global-hotkey/blob/dev/README.md))
- Latest version is 0.11. Use `GlobalHotKeyManager::new()` and `manager.register(HotKey::new(Some(Modifiers::META | Modifiers::CONTROL), Code::KeyN))`, then read `GlobalHotKeyEvent::receiver()` (a crossbeam channel).
- Create the manager on the main thread while the NSApp event loop runs.
- It uses Carbon `RegisterEventHotKey`, which needs no Accessibility permission.
- `HotKey::from_str("ctrl+cmd+KeyN")` parses. Modifiers come first. The modifier tokens are `alt`/`option`, `ctrl`/`control`, `cmd`/`super`/`meta`, and `shift`.

## Currency rates ([frankfurter.dev](https://frankfurter.dev/))
- Keyless and free, with no quota; caching is encouraged. The landing page says 219 currencies.
- Endpoints: `https://api.frankfurter.dev/v1/latest?base=EUR` (v1 is deprecated but kept) and `GET https://api.frankfurter.dev/v2/rates?base=EUR`. v2 returns `[{"date","base","quote","rate"}]`.
- Rates update once to a few times a day, so a 12-hour refresh is enough.

## objc2-app-kit 0.3
- `NSWindow`: `orderOut`, `orderFrontRegardless`, `makeKeyAndOrderFront`, `setCollectionBehavior`, `setLevel`, `setHidesOnDeactivate`.
- `NSStatusBar::systemStatusBar().statusItemWithLength(-1.0)`, then `item.button(mtm)` and `setMenu`. Menu actions need an objc2 `define_class!` target.
- Get the window from GPUI through `raw_window_handle::HasWindowHandle` on `Window`. That yields `ns_view`, and `view.window()` gives the `NSWindow`.
