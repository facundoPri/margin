<p align="center">
  <img src="assets/icon.svg" width="128" height="128" alt="">
</p>

<h1 align="center">Margin</h1>

<p align="center">
  A floating notes scratchpad for macOS that does the math in the margin.
</p>

<p align="center">
  <a href="https://github.com/facundoPri/margin-releases/releases/latest"><strong>Download for macOS</strong></a>
  ·
  <a href="https://margin.apps.facundopri.com">Website</a>
  ·
  Apple Silicon · macOS 13 or later · Free
</p>

<p align="center">
  <img src="docs/screenshots/v0.4/margin-0.4.0-hero-dark.png" width="720" alt="Margin 0.4: a trip note with tasks and a budget, each calculation's result right-aligned in the margin">
</p>

Press **⌃⌘N** anywhere, even over a full-screen app, and Margin appears. Write in markdown that styles itself as you type. When a line is a calculation, its answer appears in the margin: `20% of 1,250`, `5 km in miles`, `100 USD in EUR`, `rent * 12`. Press **Esc** and Margin is gone.

Margin is for the numbers and lists you would otherwise put in a sticky note, a calculator and a spreadsheet: a trip budget, a shopping list, a unit conversion in the middle of a meeting. Your notes are plain `.md` files on your Mac.

## Features
- **Math in the margin.** Arithmetic, percentages, units, currencies, variables and block totals, in the spirit of [Numi](https://numi.app). Each line is evaluated on its own and the result shows on the right. Click a result to copy it. A line that is not math shows nothing, and errors never show noise.
- **One shortcut away.** A global shortcut shows and hides the window with no animation. Margin floats above every app, including apps in full-screen Spaces. It has no Dock icon; a menu bar item has Show/Hide, New Note, Settings, Check for Updates and Quit.
- **A native window.** Margin uses the macOS 26 glass material (a blur on older macOS). The title bar shows the note title; a close button and buttons for ⌘K, the notes browser and a new note appear while the pointer is over the window. ⌘K, ⌘P, menus and Settings open as panels beside the note, so they fit even when the note is small. **Fit to Content** makes the window as tall as the note and follows your edits.
- **Live markdown.** Headings, bold, italic, strikethrough, inline code, links, lists, quotes and fenced code blocks (with a language label and a Copy button) are styled in place. A floating formatting bar holds the same commands; ⇧⌘F hides it.
- **Tasks.** `- [ ]` items toggle on click or with ⌘↩, and a done task dims without moving the note. Drag an item by its handle to reorder it, or drop it on another item to nest it; its children move with it.
- **Themes.** 15 built-in themes, including Catppuccin, Tokyo Night, Nord, Dracula, Gruvbox and Rosé Pine. Appearance follows macOS or stays light or dark, with one theme for each. The theme editor copies any theme and lets you change its colors with a live preview.
- **Many notes, plain files.** Each note is a `.md` file. ⌘P searches titles and content. ⌘[ and ⌘], or a two-finger swipe on the trackpad, move between notes. Pin the notes you use most. Paste or drop an image and it is saved next to the note.
- **No permissions, no account.** The global shortcut uses the Carbon hotkey API, so Margin does not ask for Accessibility access.

<table>
  <tr>
    <td><img src="docs/screenshots/v0.4/margin-0.4.0-hero-light.png" alt="Margin 0.4 in the Daylight theme"></td>
    <td><img src="docs/screenshots/v0.4/margin-0.4.0-palette.png" alt="Margin 0.4: the ⌘K action panel beside the note"></td>
  </tr>
  <tr>
    <td align="center"><sub>Margin 0.4, Daylight theme</sub></td>
    <td align="center"><sub>Margin 0.4, the ⌘K panel</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/v0.4/margin-0.4.0-browser.png" alt="Margin 0.4: the ⌘P notes browser"></td>
    <td><img src="docs/screenshots/v0.4/margin-0.4.0-settings.png" alt="Margin 0.4: Settings with Appearance set to System"></td>
  </tr>
  <tr>
    <td align="center"><sub>Margin 0.4, the ⌘P notes browser</sub></td>
    <td align="center"><sub>Margin 0.4, Settings</sub></td>
  </tr>
</table>

## Install
1. Download `Margin-<version>-macos-arm64.zip` from the [latest release](https://github.com/facundoPri/margin-releases/releases/latest).
2. Unzip it and move `Margin.app` to `/Applications`. Updates install in place, so run Margin from there, not from Downloads.
3. Open Margin. Press **⌃⌘N** to show it. Margin also adds an icon to the menu bar.

To start Margin when you log in, add it in **System Settings → General → Login Items**.

### First launch
Margin is not notarized by Apple (it has no Developer ID), so macOS blocks the first launch. Do one of these once:
- Open Margin, then go to **System Settings → Privacy & Security** and click **Open Anyway** next to the message about Margin.
- Or remove the quarantine flag in Terminal:
  ```sh
  xattr -dr com.apple.quarantine /Applications/Margin.app
  ```

Updates do not need this step again.

### Updates
Choose **Check for Updates…** in the menu bar menu. Margin never looks for updates on its own: only that menu item reads the [update feed](https://raw.githubusercontent.com/facundoPri/margin-releases/main/appcast.xml). When a newer version exists, [Sparkle](https://sparkle-project.org) shows its release notes and offers **Install Update**. Margin then saves your notes, quits and opens the new version. The feed and every update are signed with Margin's EdDSA key, and Sparkle refuses anything that does not match it.

## Keyboard shortcuts
| Keys | Action |
|---|---|
| ⌃⌘N | Show or hide Margin (global; change it in Settings) |
| Esc or ⌘W | Hide (closes an open panel first) |
| ⌘K | Action panel |
| ⌘N | New note |
| ⌘D | Duplicate the note |
| ⇧⌘P | Pin or unpin the note |
| ⌘P | Browse and search notes |
| ⌘[ / ⌘], or a two-finger swipe | Previous / next note |
| ⇧⌘⌫ | Delete the note (moved to `.trash` in the notes folder) |
| ⌘↩ | Toggle the task on the current line |
| ⌘B / ⌘I / ⌘E / ⇧⌘X | Bold / italic / inline code / strikethrough |
| ⌥⌘1 / ⌥⌘2 / ⌥⌘3 / ⌥⌘0 | Heading 1 / 2 / 3 / body text |
| ⌘L | Link |
| ⇧⌘I | Insert an image |
| ⌥⌘C | Code block |
| ⇧⌘. | Quote |
| ⇧⌘7 / ⇧⌘8 / ⇧⌘9 | Numbered list / bullet list / task list |
| Tab / ⇧Tab | Indent / outdent a list item |
| ⇧⌘F | Show or hide the formatting bar |
| ⇧⌘/ | Fit to Content on or off |
| ⌘+ / ⌘− / ⌘0 | Zoom in / out / actual size |
| ⌘Z / ⇧⌘Z | Undo / redo |
| ⌘, | Settings |
| ⌘Q | Quit |

In the notes browser, use ↑ and ↓, then ↩ to open a note. ⇧⌘P pins the selected note and ⌘⌫ deletes it.

## Math guide
Each line is evaluated on its own, from top to bottom, and variables carry down. A line shows a result only when the whole line is a calculation.

| What | Examples |
|---|---|
| Arithmetic | `2 + 3 * 4`, `(1 + 2)^3`, `10 mod 3`, `5!`, `2(3 + 1)`, `1,250 / 4` |
| Word operators | `8 times 9`, `100 divided by 7`, `10 plus 5` |
| Functions | `sqrt 16`, `cbrt(27)`, `round(3.14159, 2)`, `abs(-4)`, `log(2, 8)`, `ln e`, `sin(45°)`, `max(3, 9)` |
| Constants | `pi`, `e`, `tau` |
| Scales | `5k`, `1.5M`, `3 million`, `2 billion` |
| Variables | `rent = 1200`, then `rent * 12`. Names can have several words: `house rent = 1200`, then `house rent / 2` |
| Previous result | `prev * 2`, `ans + 1` |
| Block totals | `sum` or `total`, `avg` or `average`, `count`. They cover the lines above, up to a blank line or a heading |
| Percentages | `20% of 50`, `50 + 10%`, `50 - 10%`, `10% on 50`, `10% off 50`, `10 as % of 50`, `5% of what is 6` |
| Units | `5 km in miles`, `72 F to C`, `2 GB in MB`, `100 sqm in sq ft`, `2 cups in ml`, `90 km/h in mph`, `1.5 hours in minutes` |
| Unit arithmetic | `5 km + 300 m`, `100 km / 2 h`, `2 m * 3 m` |
| Currencies | `100 USD in EUR`, `€50 to usd`, `$20 + 15 EUR`, `100 USD + 10%` |
| Number formats | `0xFF + 1`, `0b1010`, `255 in hex`, `10 in bin`, `1500 in sci` |
| Labels | `Rent: 1200`. Only the part after the colon is evaluated |
| Comments | `// a comment line`, `5 + 5 // trailing`, `5 "apples" + 3` |

- **Conversions** use `in`, `to`, `as` or `into`. `5 in` alone means 5 inches.
- **Units** cover length, area, volume, mass, temperature, time, data, speed and angle. `kB` and `MB` are decimal, `KiB` and `MiB` are binary; `b` is a bit and `B` is a byte.
- **Short unit symbols are case-sensitive:** `m` is metres and `M` is million.
- **Currencies** accept ISO codes and symbols such as `$ € £ ¥ ₹ ₩`. Rates are the ECB reference rates from [frankfurter.dev](https://frankfurter.dev). When Margin starts and its copy is older than 12 hours, it downloads new rates in the background. It keeps them on disk and uses a bundled copy until the first download succeeds.
- **Results** show grouped digits (`1,234.5`), and unit results are rounded for the margin (`3.11 mi`). A click copies the result at full precision, without separators.

## Settings
Press ⌘, or choose **Settings…** in the menu bar menu.
- **Appearance:** **System** follows macOS as it changes, **Light** and **Dark** stay fixed. Choose one theme for light and one for dark. **Accent** uses the theme's color or the macOS accent color. **New Theme** copies the current theme so you can rename it and change its colors.
- **Editor:** show or hide the formatting bar.
- **Shortcut:** click **Record** and press a new chord (⌘, ⌃ or ⌥ plus a key). Margin refuses chords that it or macOS already uses, and the new one works at once.
- **Notes folder:** choose another folder and move your notes there, or use the folder as it is. **Use Default** goes back to `~/Library/Application Support/Margin/notes/`.

Settings are saved in `~/Library/Application Support/Margin/settings.json` (⌘K → **Open settings.json**). Restart Margin after you edit the file by hand.

## Build from source
You need macOS 13 or later, the Xcode Command Line Tools and stable Rust through [rustup](https://rustup.rs) (`rust-toolchain.toml` selects the channel and components).

```sh
cargo run -p margin                          # run in development
MARGIN_HOME=/tmp/margin cargo run -p margin  # use a scratch data folder
cargo test --workspace                       # engine, markdown, notes store and UI tests
scripts/bundle.sh                            # dist/Margin.app and dist/Margin-<version>-macos-arm64.zip
```

Margin is written in Rust with [GPUI](https://www.gpui.rs). The workspace has four crates:
- `margin-calc`: the math engine. It is pure and has extensive tests.
- `margin-markdown`: the line classifier and inline styling.
- `margin-notes`: the note store and fuzzy search.
- `margin`: the app, with its own text editor.

[AGENTS.md](AGENTS.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) describe the architecture. [docs/releasing.md](docs/releasing.md) describes how releases are built, signed and published. The website lives in [site/](site/).

## Status
Margin 0.4 is the current version. Releases are built for Apple Silicon only and are not notarized. The notes for every release are in [docs/releases/](docs/releases/). Bug reports and ideas are welcome in [issues](https://github.com/facundoPri/margin/issues).

## License
Margin is released under the [MIT License](LICENSE).

## Credits
Inspired by [Raycast Notes](https://www.raycast.com/core-features/notes), [Numi](https://numi.app) and [Numbr](https://numbr.dev). Updates by [Sparkle](https://sparkle-project.org). Currency rates from [frankfurter.dev](https://frankfurter.dev).
