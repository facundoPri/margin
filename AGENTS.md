# Margin: notes for agents

Margin is a floating macOS notes scratchpad written in Rust with GPUI (`gpui-kit = "=0.7.1"`, which is `gpui-pre 0.3.8`). It has live markdown styling and Numi-style math results in the right margin. Start with `docs/ARCHITECTURE.md` for the architecture, contracts and decisions.

## Layout
- `crates/margin-calc`: the math engine. Pure (no UI or I/O). `Calculator::evaluate(&[LineInput]) -> Vec<Option<LineResult>>`.
- `crates/margin-markdown`: the line classifier and inline spans (`parse_document`). Pure.
- `crates/margin-notes`: the `.md` note store and fuzzy `search`. Filesystem only.
- `crates/margin`: the app (lib + bin).
  - `editor/` holds the custom text editor: `buffer.rs` is the pure model, and the element and view render it.
  - `workspace.rs` is the root view, `switcher.rs` is the ⌘P notes browser, `swipe.rs` detects swipe gestures, and `macos.rs` is the AppKit boundary.
  - `settings_view.rs` is the ⌘, Settings panel. Its logic lives in pure modules: `theme_list.rs` (theme names), `hotkey.rs` (shortcut validation and live re-registration) and `margin_notes::move_notes` (moving the notes folder).

- `android/`: the Android app (Kotlin and Compose), over `crates/margin-android`, which compiles the desktop's `editor/buffer.rs`, `material.rs` and `tone.rs` by path: keep those three free of GPUI beyond its color types. See `android/README.md`.

## Commands
```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # all tests; GPUI UI tests live in crates/margin/tests
cargo test -p margin-calc         # engine only (fast)
cargo run -p margin               # run the app (MARGIN_HOME=/tmp/m to use a scratch data dir)
scripts/bundle.sh                 # dist/Margin.app + zip
```

## Conventions
- Keep the logic in the pure crates and the pure modules (`buffer.rs`, `swipe.rs`), where it is unit-testable. Views stay thin.
- The calculator never shows noise. A line that does not fully parse returns `None`.
- Note ids are immutable creation timestamps, and the title is derived from the first line. Writes are atomic.
- Data lives under `~/Library/Application Support/Margin/` (`MARGIN_HOME` overrides it). Tests must never touch the real directory.
- The repository is public. Feedback captures and recordings stay out of it; product captures are retaken with invented content as `docs/screenshots/v<version>/margin-<version>-<shot>.png`. `scripts/check-tree.sh` (run in CI) enforces where images go and rejects home-directory paths.
- The window is `WindowKind::PopUp`, a non-activating `NSPanel` that floats over full-screen Spaces. Show and hide go through `macos::{show_window_fresh, hide_window}`.
- Views read colors and metrics from `theme.rs` only. Colors come from the active theme (`material::ThemeSpec`) through `tone::Palette::derive`; `theme::set_active` switches them live.
- AppKit callbacks reach GPUI through an `async_channel` drained by a `cx.spawn` task (see `hotkey.rs`).
- Updates are Sparkle 2, only on "Check for Updates…": `updater.rs` loads the bundled framework on the first check, `scripts/bundle.sh` writes the Sparkle Info.plist keys, and `scripts/release/` builds, signs and publishes to the public `facundoPri/margin-releases` (see docs/releasing.md). Never add a launch-time or background check.
