# Margin architecture

Margin is a floating macOS notes scratchpad written in Rust with GPUI (`gpui-kit = "=0.7.1"`, published as `gpui-pre 0.3.8`, `default-features = false`). Notes are plain markdown files with live styling, and Numi-style math results appear in the right margin. This document covers the crates, the contracts between them, the decisions behind them and how they are tested.

## Crates
The workspace splits pure logic from the app. The three library crates have no UI dependency.

- **`crates/margin-calc`**: the math engine. Pure: no UI, no I/O; the app passes rates in.
  - `Calculator::new(Rates)` and `Calculator::evaluate(&[LineInput]) -> Vec<Option<LineResult>>`, one entry per input line. `evaluate_text` (where `#` lines are headings) is a convenience for tests.
  - `LineInput { text, kind: InputKind::{Math, Heading, Ignore} }`; `LineResult { display, copy }`, where `copy` is the display text without grouping separators.
  - `Rates` (EUR-based, frankfurter.dev JSON) with an embedded snapshot as `Rates::fallback()`.
  - The crate docs in `src/lib.rs` are the syntax reference (numbers, units, currencies, percentages, conversions, blocks, formatting).
- **`crates/margin-markdown`**: the line classifier and inline spans. Pure.
  - `parse_document(text) -> Vec<LineInfo>`, one per `\n`-separated line, tracking ``` fences. `LineInfo` carries the `LineKind`, the indent, the marker and content ranges and the inline spans. All ranges are byte offsets into the line.
  - Helpers for editing commands: `toggle_task`, `continuation` (what Enter does on a list line), `list_levels`, `code_blocks`, `image_ref` and image widths.
- **`crates/margin-notes`**: the note store. Filesystem only.
  - `Store::{open, list, load, save, create, delete, move_note, set_pinned, duplicate}`, `title_of`, fuzzy `search` over titles and bodies.
  - `assets.rs`: images beside a note in `<id>.assets/`; `relocate.rs`: `move_notes` moves every note to a new folder (Settings → Notes folder); `stamp.rs`: note ids.
- **`crates/margin`**: the app (lib + bin). `lib.rs::run()` bootstraps GPUI, opens the window, installs the hotkey and the status item, and refreshes rates.

### App modules
- **`editor/`**: the custom note editor.
  - `buffer.rs` is the pure text model: a `String` plus a selection in byte offsets, markdown editing commands, UTF-16 mapping for the platform input handler, drop resolution for dragged list items, and grouped undo/redo. No GPUI types.
  - `layout.rs` styles, shapes and soft-wraps lines and caches shaped lines; `element.rs` paints text, decorations, selection, caret and margin results and registers the input handler; `mod.rs` is the `Editor` entity (`new`, `text`, `set_text`, `set_calculator`, `results`, `line_infos`, `toggle_task`, `set_font_size`, …), which emits `EditorEvent` and maps each line to a `LineInput`.
- **`workspace.rs`**: the root view. It holds the current note and one cached `Editor` per open note, switching (⌘[ / ⌘], swipe, notes browser) with a 180 ms slide, the title bar and formatting pill, the popups, autosave and show/hide.
- **`popup.rs`**: one child GPUI window per popup (⌘K actions, ⌘P notes browser, the pill's menus, Settings), so it can leave the note's bounds. Placement is the pure `place`.
- **`picker.rs`** (search field over a filtered list), **`actions.rs`** (the ⌘K command table, pure filtering and shortcut labels), **`switcher.rs`** (the ⌘P notes browser), **`format_bar.rs`** (the floating formatting pill; every button dispatches an editor action).
- **`swipe.rs`**: pure `SwipeTracker` for two-finger horizontal swipes. **`chrome.rs`**: pure state for when the close button, title-bar buttons and pill toggle show. **`autosize.rs`**: pure "Fit to Content" window height logic.
- **`macos.rs`**: the AppKit boundary (main thread only): activation policy, window configuration, show/hide, frames, material, popups, the status item.
- **`settings.rs`**: `Settings` (`settings.json`) and `UiState` (`state.json`). **`settings_view.rs`**: the ⌘, panel; it holds the values it edits and reports each change as a `SettingsEvent` that the workspace persists. Its logic lives in pure modules: `theme_list.rs` (built-in and custom themes by name), `appearance.rs` (`resolve`: System/Light/Dark and the accent source against the live system values), `hotkey.rs` (`validate` and live re-registration) and `margin_notes::move_notes`. `text_field.rs` is its one-line input.
- **`theme.rs`**, **`material.rs`**, **`tone.rs`**: a `material::ThemeSpec` (window material plus accent) is turned into a `tone::Palette` by `Palette::derive`, which pushes text, results and accent to their contrast minimums. `theme.rs` exposes the active palette's colors and the shared metrics (paddings, `AUTOSAVE_MS`, `SLIDE_MS`, …).
- **`hotkey.rs`** (global toggle via `global-hotkey`), **`rates.rs`** (rate cache and fetch), **`paths.rs`** (data locations), **`icons.rs`** (embedded Lucide SVGs), **`squircle.rs`** (continuous-corner paths for checkboxes), **`updater.rs`** (Sparkle 2).

## Contracts and invariants
- **The calculator never shows noise.** A line gets a result only when all of it parses as a calculation and yields a value. Prose, comments, empty lines and errors (unknown words, division by zero, unit mismatch) give `None`. An optional `Label:` prefix and `//` or `"quoted"` comments are allowed; no words are stripped, so `buy 2 eggs` stays prose. Bare numbers show a result.
- **Evaluation is per document.** Lines run top to bottom with one shared scope. A block ends at an empty line or a heading; `sum`/`avg`/`count` cover the results above in the block (percentages and aggregate lines excluded); `prev`/`ans` is the last result across blocks. User variables shadow units, constants and currencies, longest name first.
- **Line mapping belongs to the editor** (`calc_input` in `editor/mod.rs`): code, fence and separator lines map to `Ignore`, headings to `Heading`, blank lines to `Math` with empty text (which ends the block), everything else to `Math` with the content after list, quote and task markers.
- **Note ids are immutable creation timestamps** (`YYYYMMDD-HHMMSS[-n]`, local time). Saving never renames a file. The title is derived: the first non-empty line without markdown markers, at most 80 characters, else "Untitled".
- **Writes are atomic**: a hidden temp file in the same directory, synced, then renamed over the target. Unchanged text is not rewritten, so a note's mtime moves only on real edits. Settings and state use the same pattern (`settings::write_atomic`).
- **Store layout** in the notes folder: `<id>.md`, `<id>.assets/` (images, referenced as `![](<id>.assets/<name>.png)` so the file stays portable), `.order.json` (user order), `.pinned.json` (pinned ids; pinned notes are always a prefix of the order) and `.trash/` (deleted notes with their assets, under unique names).
- **Data dir**: `~/Library/Application Support/Margin/` holds `notes/`, `settings.json`, `state.json` (last note, window frame) and `rates.json`. `MARGIN_HOME` overrides the root; tests never touch the real directory. The notes folder can be moved in Settings (`notes_dir`).
- **External edits**: on show the workspace re-lists the notes and reloads a clean buffer whose file mtime changed; a dirty buffer wins. Autosave runs 400 ms after a change and on hide.
- **The window is `WindowKind::PopUp`**: a non-activating `NSPanel` at pop-up level that joins all Spaces as a full-screen auxiliary, so it floats over full-screen apps while the app stays an accessory (no Dock icon). It has a transparent titlebar, which gives it the system corner radius, edge resizing and a real close button that hides it. Minimum size 320×200 pt.
- **Show and hide go through `macos`**: `Workspace::show` reloads, focuses and calls `macos::show_window_fresh`, which draws the first frame while the panel is still ordered out and then orders it in and makes it key; `macos::show_window` takes key back; `Workspace::hide` closes popups, saves and calls `macos::hide_window`. Window animation is off: no fade, no stale frame.
- **Popups** open hidden, get their material, draw their first frame, and only then are attached with `addChildWindow` (they follow the note) and made key. Closing one makes the note key again and refocuses the editor.
- **AppKit callbacks reach GPUI through an `async_channel`** drained by a `cx.spawn` task (`hotkey.rs`, the status item in `macos.rs`, the system observers in `appearance.rs`). Never touch GPUI state from an AppKit callback directly.
- **Colors come only from `theme.rs`.** Views never hard-code a color: the active theme is resolved by `appearance` and applied with `theme::set_active`, which derives the palette and re-applies `macos::apply_material` to every window on the next effect cycle. Material is `NSGlassEffectView` on macOS 26, `NSVisualEffectView` blur before it, and solid under Reduce Transparency.
- **Sparkle runs only on "Check for Updates…"** in the status menu. `updater.rs` loads the bundled framework on the first check; `scripts/bundle.sh` writes Info.plist keys that turn automatic checks and installs off. Never add a launch-time or background check. Releasing is described in `docs/releasing.md`.

## Decisions
- **GPUI through `gpui-kit`**: it has headless test support (`gpui_kit::test`) and a `PopUp` window kind that is the non-activating panel a floating scratchpad needs.
- **A custom line-based editor** instead of a component input: per-line font sizes, clickable checkboxes, inline images and a per-line result column need control of layout and paint. It implements `EntityInputHandler`, so IME, dead keys and emoji use the platform input path; Esc first cancels IME composition, then hides.
- **The markdown file is the source of truth.** Markers stay in the text. List and heading markers are not laid out while the caret is off their line (the checkbox, dot or number is drawn in the marker column, giving hanging indents); with the caret inside they are shown dimmed so they stay editable. Toggling a task changes only its opacity, so nothing moves.
- **Strict math over guessing**: a wrong number in the margin is worse than none, so partial parses never show.
- **Units beat currency codes**, and codes that are English words (`ALL`, `TRY`, `PEN`, `CUP`) must be upper case, so prose does not turn into money.
- **Hotkey via `global-hotkey`** (Carbon): no Accessibility permission. The default is ⌃⌘N, configurable in Settings.
- **Currency rates from frankfurter.dev** (ECB, about 30 currencies), cached in `rates.json`. At launch a cache older than 12 hours triggers a background fetch; the new `Arc<Calculator>` is handed to every cached editor. No cache and no network means the embedded snapshot.
- **Swipe in the capture phase**: once a gesture locks horizontal, the workspace stops propagation so the editor never scrolls sideways. Only gestures with a `Started` phase count, so mouse wheels and momentum never switch notes. A swipe fires once, past 120 px.
- **Per-note asset folders** keep a note and its images together in Finder; deleting or duplicating a note moves or copies its folder.
- **Popups as separate child windows**: GPUI draws only inside its own window, and menus need to overhang the note and get system blur and shadow.

## Tests
- **Pure crates**: `margin-calc` is covered by table-driven cases in `crates/margin-calc/tests/engine.rs`; `margin-markdown` and `margin-notes` have unit tests in `src/tests.rs` (the store against temp dirs).
- **Pure app modules** (`editor/buffer.rs`, `swipe.rs`, `chrome.rs`, `autosize.rs`, `settings.rs`, `hotkey.rs`, `appearance.rs`, `popup.rs` placement, `actions.rs`, `rates.rs`, `tone.rs`, …): unit tests beside the code.
- **GPUI UI tests** in `crates/margin/tests/` drive real key and mouse dispatch through test windows: `editor_ui.rs` (editing), `editor_layout.rs` (geometry: task toggles that move nothing, indents, line pitch, images), `workspace_ui.rs` (switching, popups, pill, autosave, show/hide logic) and `settings_ui.rs` (the panel, live hotkey, moving the notes folder). They run against temp dirs.
- **Manual checks** that tests cannot cover: the full-screen Space overlay, focus returning to the previous app, IME input and a real trackpad swipe.

Commands (CI runs the first three on macOS):
```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # all tests; GPUI UI tests live in crates/margin/tests
cargo test -p margin-calc         # engine only (fast)
cargo run -p margin               # MARGIN_HOME=/tmp/m uses a scratch data dir
scripts/bundle.sh                 # dist/Margin.app + zip
```
