# Margin for Android

The Margin scratchpad as an Android app: the same notes, math, markdown and themes, with a native Kotlin and Compose interface over the Rust core. Android 10 or later, arm64.

## Layout
- `../crates/margin-android`: the core for Android. One JNI function takes an operation and JSON. It uses `margin-calc`, `margin-markdown` and `margin-notes`, and compiles the desktop app's `editor/buffer.rs`, `material.rs` and `tone.rs` as they are, so editing and colors stay the same in both apps.
- `../crates/margin-color`: the few GPUI color types those theme modules import, without GPUI.
- `app/`: the interface. `NoteEditor.kt` is a platform `EditText` over the plain markdown; `Styler.kt` turns what the core parsed into spans, with the metrics of the desktop `theme.rs`. `MarginState.kt` holds the open note and the settings. `MarginScreen.kt` and `Panels.kt` are the Compose screens.

## Build
You need JDK 17 or later, the Android SDK with an NDK, and Rust with the Android target.

```sh
rustup target add aarch64-linux-android
export ANDROID_HOME=~/Library/Android/sdk
./gradlew testDebugUnitTest   # the editor and the screens, on the real core
./gradlew assembleRelease     # app/build/outputs/apk/release/app-release.apk
```

Release builds are signed with the debug key of the computer that builds them, so they install but do not update each other across computers. A published app needs its own key.

## Different from the desktop
- The glass is the blurred wallpaper, where Android allows blur; otherwise the window is opaque.
- A Quick Settings tile stands in for the global shortcut. Text shared from another app becomes a note.
- A two-finger horizontal swipe flips notes at any time. One finger does too while the keyboard is closed, with a longer swipe; with it open, the same drag moves the caret. A label names the note a swipe leads to and lights up once letting go opens it.
- Notes live in the app's private storage. There is no sync with the desktop yet.
- Not ported: the theme editor, resizing images, choosing the notes folder.
