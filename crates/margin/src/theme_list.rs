//! The theme library: the read-only built-in themes plus the user's own
//! (`custom_themes` in `settings.json`), by name. Pure; the built-ins are
//! passed in so tests need no palette.

use std::fmt;

use crate::material::ThemeSpec;

/// The theme called `name`, built-in or custom.
pub fn find<'a>(
    name: &str,
    builtins: &'a [ThemeSpec],
    custom: &'a [ThemeSpec],
) -> Option<&'a ThemeSpec> {
    builtins.iter().chain(custom).find(|spec| spec.name == name)
}

/// The theme to apply for the saved `name`: that theme, else the default
/// (the first built-in) when it no longer exists.
pub fn resolve(name: &str, builtins: &[ThemeSpec], custom: &[ThemeSpec]) -> ThemeSpec {
    find(name, builtins, custom)
        .or(builtins.first())
        .cloned()
        .expect("at least one built-in theme")
}

pub fn is_builtin(name: &str, builtins: &[ThemeSpec]) -> bool {
    builtins.iter().any(|spec| spec.name == name)
}

/// A name no theme uses, from `base`: `"Ocean copy"`, `"Ocean copy 2"`, …
/// A base that is already a copy is not copied twice (`"Ocean copy 2"` →
/// `"Ocean copy 3"`).
pub fn unique_name(base: &str, builtins: &[ThemeSpec], custom: &[ThemeSpec]) -> String {
    let stem = strip_copy(base.trim());
    (1..)
        .map(|n| match n {
            1 => format!("{stem} copy"),
            n => format!("{stem} copy {n}"),
        })
        .find(|name| find(name, builtins, custom).is_none())
        .expect("unbounded suffixes")
}

fn strip_copy(name: &str) -> &str {
    let without_number = match name.rsplit_once(' ') {
        Some((head, n)) if n.parse::<u32>().is_ok() && head.ends_with(" copy") => head,
        _ => name,
    };
    without_number
        .strip_suffix(" copy")
        .filter(|stem| !stem.is_empty())
        .unwrap_or(without_number)
}

/// Appends a copy of `source` with a unique name to `custom`; returns the
/// copy's name.
pub fn duplicate(
    source: &ThemeSpec,
    builtins: &[ThemeSpec],
    custom: &mut Vec<ThemeSpec>,
) -> String {
    let name = unique_name(&source.name, builtins, custom);
    custom.push(ThemeSpec {
        name: name.clone(),
        ..source.clone()
    });
    name
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameError {
    Empty,
    /// Another theme (built-in or custom) has that name.
    Taken,
    /// Built-in themes cannot be renamed.
    NotCustom,
}

impl fmt::Display for RenameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RenameError::Empty => "A theme needs a name.",
            RenameError::Taken => "Another theme has that name.",
            RenameError::NotCustom => "Built-in themes can’t be renamed.",
        })
    }
}

/// Renames the custom theme `from` to `to` (trimmed); returns the new name.
/// Renaming to its own name is fine.
pub fn rename(
    from: &str,
    to: &str,
    builtins: &[ThemeSpec],
    custom: &mut [ThemeSpec],
) -> Result<String, RenameError> {
    let to = to.trim();
    if to.is_empty() {
        return Err(RenameError::Empty);
    }
    let Some(ix) = custom.iter().position(|spec| spec.name == from) else {
        return Err(RenameError::NotCustom);
    };
    if to != from && find(to, builtins, custom).is_some() {
        return Err(RenameError::Taken);
    }
    custom[ix].name = to.to_owned();
    Ok(to.to_owned())
}

/// Removes the custom theme `name`; true when it existed.
pub fn delete(name: &str, custom: &mut Vec<ThemeSpec>) -> bool {
    let before = custom.len();
    custom.retain(|spec| spec.name != name);
    custom.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::MaterialMode;

    fn spec(name: &str) -> ThemeSpec {
        ThemeSpec {
            name: name.into(),
            mode: MaterialMode::Regular,
            opacity: 80.,
            tint: 20.,
            hue: 220.,
            saturation: 10.,
            lightness: 12.,
            accent_hue: 160.,
            accent_saturation: 58.,
            accent_lightness: 60.,
            result_hue: 162.,
            result_saturation: 47.,
            result_lightness: 66.,
            ..ThemeSpec::default()
        }
    }

    fn builtins() -> Vec<ThemeSpec> {
        vec![spec("Margin"), spec("Paper")]
    }

    #[test]
    fn resolve_falls_back_to_the_first_builtin() {
        let custom = vec![spec("Mine")];
        assert_eq!(resolve("Paper", &builtins(), &custom).name, "Paper");
        assert_eq!(resolve("Mine", &builtins(), &custom).name, "Mine");
        assert_eq!(resolve("Deleted", &builtins(), &custom).name, "Margin");
        assert!(is_builtin("Paper", &builtins()));
        assert!(!is_builtin("Mine", &builtins()));
    }

    #[test]
    fn duplicates_get_unique_names() {
        let mut custom = Vec::new();
        let a = duplicate(&spec("Margin"), &builtins(), &mut custom);
        let b = duplicate(&spec("Margin"), &builtins(), &mut custom);
        let c = duplicate(&custom[1].clone(), &builtins(), &mut custom);
        assert_eq!([a, b, c], ["Margin copy", "Margin copy 2", "Margin copy 3"]);
        assert_eq!(custom.len(), 3);
        assert_eq!(custom[0].hue, 220., "a copy keeps the values");
        assert_eq!(
            unique_name("copy", &builtins(), &custom),
            "copy copy",
            "a bare 'copy' is a name, not a suffix"
        );
    }

    #[test]
    fn rename_rules() {
        let mut custom = vec![spec("Mine"), spec("Other")];
        let b = builtins();
        assert_eq!(
            rename("Mine", "  ", &b, &mut custom),
            Err(RenameError::Empty)
        );
        assert_eq!(
            rename("Mine", "Paper", &b, &mut custom),
            Err(RenameError::Taken)
        );
        assert_eq!(
            rename("Mine", "Other", &b, &mut custom),
            Err(RenameError::Taken)
        );
        assert_eq!(
            rename("Margin", "X", &b, &mut custom),
            Err(RenameError::NotCustom)
        );
        assert_eq!(rename("Mine", " Mine ", &b, &mut custom), Ok("Mine".into()));
        assert_eq!(rename("Mine", " Dusk ", &b, &mut custom), Ok("Dusk".into()));
        assert_eq!(custom[0].name, "Dusk");
    }

    #[test]
    fn delete_removes_only_that_theme() {
        let mut custom = vec![spec("Mine"), spec("Other")];
        assert!(delete("Mine", &mut custom));
        assert!(!delete("Mine", &mut custom));
        assert_eq!(custom, vec![spec("Other")]);
    }
}
