//! Embedded SVG icons (Lucide, ISC license) and the app's `AssetSource`.
//!
//! Render with `icon(Icon::Plus).size(px(16.)).text_color(color)`: GPUI draws an
//! SVG as a mask tinted by `text_color`.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString, Svg, svg};

macro_rules! icons {
    ($($variant:ident => $file:literal),* $(,)?) => {
        /// Every bundled icon. Files live in `crates/margin/assets/icons/`.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon { $($variant),* }

        impl Icon {
            pub const ALL: &[Icon] = &[$(Icon::$variant),*];

            /// The asset path GPUI loads through [`Assets`].
            pub fn path(self) -> &'static str {
                match self { $(Icon::$variant => concat!("icons/", $file, ".svg")),* }
            }

            fn bytes(self) -> &'static [u8] {
                match self { $(Icon::$variant => include_bytes!(concat!("../assets/icons/", $file, ".svg"))),* }
            }
        }
    };
}

icons! {
    Command => "command",
    Notes => "file-text",
    Plus => "plus",
    Pin => "pin",
    PinOff => "pin-off",
    Trash => "trash-2",
    Search => "search",
    Heading => "heading",
    Bold => "bold",
    Italic => "italic",
    Strikethrough => "strikethrough",
    TextCursor => "text-cursor",
    Link => "link",
    Image => "image",
    Code => "code",
    CodeBlock => "square-code",
    Quote => "text-quote",
    List => "list",
    ListOrdered => "list-ordered",
    ListTodo => "list-todo",
    CircleX => "circle-x",
    Grip => "grip-vertical",
    ArrowLeft => "arrow-left",
    ArrowRight => "arrow-right",
    Duplicate => "copy-plus",
    Settings => "settings",
    ZoomIn => "zoom-in",
    ZoomOut => "zoom-out",
    EyeOff => "eye-off",
    Power => "power",
    SquareCheck => "square-check",
    Heading1 => "heading-1",
    Heading2 => "heading-2",
    Heading3 => "heading-3",
    RotateCcw => "rotate-ccw",
    PanelBottom => "panel-bottom",
    Type => "type",
    ChevronRight => "chevron-right",
    MoveVertical => "move-vertical",
    X => "x",
}

/// An SVG element for `icon`; size and color it like any element.
pub fn icon(icon: Icon) -> Svg {
    svg().path(icon.path())
}

/// Serves the embedded icons to GPUI.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::ALL
            .iter()
            .find(|icon| icon.path() == path)
            .map(|icon| Cow::Borrowed(icon.bytes())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .map(|icon| icon.path())
            .filter(|p| p.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_loads() {
        for icon in Icon::ALL {
            let bytes = Assets.load(icon.path()).unwrap().expect("bundled");
            assert!(bytes.starts_with(b"<!--") || bytes.starts_with(b"<svg"));
        }
        assert!(Assets.load("icons/missing.svg").unwrap().is_none());
    }
}
