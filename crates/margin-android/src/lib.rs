//! Margin's core for the Android app: the calculator, the markdown parser,
//! the note store, the editing commands and the themes behind one function.
//!
//! `Core.call(op, args)` in Kotlin reaches [`core::Core::call`] through JNI;
//! arguments and results are JSON, and every text offset is in UTF-16 units,
//! as Android counts them. The editing model and the theme modules are the
//! desktop app's own files, so both apps behave the same.

mod analyze;
mod core;
mod edit;
mod jni_bridge;

#[allow(dead_code)]
#[path = "../../margin/src/editor/buffer.rs"]
mod buffer;
#[allow(dead_code)]
#[path = "../../margin/src/material.rs"]
mod material;
#[allow(dead_code)]
#[path = "../../margin/src/tone.rs"]
mod tone;

/// What `tone.rs` reads from the desktop app's `theme.rs`.
mod theme {
    pub const CHECKED_OPACITY: f32 = 0.55;
}
