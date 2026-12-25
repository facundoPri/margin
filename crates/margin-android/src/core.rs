//! The operations Kotlin calls, by name.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::Rgba;
use margin_calc::{Calculator, Rates};
use margin_notes::{NoteId, SearchItem, Store, search};
use serde_json::{Map, Value, json};

use crate::material::{ThemeSpec, builtin_themes, find_theme};
use crate::tone::Palette;
use crate::{analyze, edit};

/// The rates cache is refreshed when it is older than this.
const MAX_RATES_AGE: Duration = Duration::from_secs(12 * 60 * 60);

pub struct Core {
    calc: Calculator,
    data: Option<Data>,
}

/// The app's data folder, once opened.
struct Data {
    store: Store,
    rates_file: PathBuf,
}

type Result<T> = std::result::Result<T, String>;

fn text(err: impl std::fmt::Display) -> String {
    err.to_string()
}

/// Typed access to the JSON arguments.
struct Args<'a>(&'a Value);

impl Args<'_> {
    fn str(&self, key: &str) -> Result<&str> {
        self.0[key]
            .as_str()
            .ok_or_else(|| format!("{key}: expected a text"))
    }
    fn index(&self, key: &str) -> Result<usize> {
        self.0[key]
            .as_u64()
            .map(|n| n as usize)
            .ok_or_else(|| format!("{key}: expected an index"))
    }
    fn flag(&self, key: &str) -> bool {
        self.0[key].as_bool().unwrap_or(false)
    }
    fn id(&self) -> Result<NoteId> {
        self.str("id").map(|id| NoteId(id.to_owned()))
    }
    fn selection(&self) -> Result<(usize, usize)> {
        Ok((self.index("anchor")?, self.index("head")?))
    }
}

impl Core {
    pub fn new() -> Self {
        Self {
            calc: Calculator::new(Rates::fallback()),
            data: None,
        }
    }

    fn data(&mut self) -> Result<&mut Data> {
        self.data.as_mut().ok_or_else(|| "not open".to_owned())
    }

    fn store(&mut self) -> Result<&mut Store> {
        self.data().map(|data| &mut data.store)
    }

    pub fn call(&mut self, op: &str, args: &Value) -> Result<Value> {
        let args = Args(args);
        match op {
            "open" => self.open(PathBuf::from(args.str("dir")?)),
            "analyze" => Ok(analyze::analyze(args.str("text")?, &self.calc)),
            "command" => edit::command(
                args.str("text")?,
                args.selection()?,
                args.str("command")?,
                &args.0["arg"],
            ),
            "drop" => Ok(edit::resolve_drop(
                args.str("text")?,
                args.index("dragged")?,
                args.index("target")?,
                args.0["fraction"].as_f64().unwrap_or(0.5) as f32,
                args.flag("past"),
            )),
            "move" => Ok(edit::move_item(
                args.str("text")?,
                args.selection()?,
                args.index("dragged")?,
                (
                    args.flag("nest"),
                    args.index("line")?,
                    args.index("indent")?,
                ),
            )),
            "list" => self.list(args.0["query"].as_str().unwrap_or("")),
            "load" => Ok(json!(self.store()?.load(&args.id()?).map_err(text)?)),
            "save" => {
                let (id, body) = (args.id()?, args.str("text")?);
                self.store()?.save(&id, body).map_err(text)?;
                Ok(Value::Null)
            }
            "create" => {
                let after = args.id().ok();
                let body = args.0["text"].as_str().unwrap_or("");
                let id = self.store()?.create(after.as_ref(), body).map_err(text)?;
                Ok(json!(id.0))
            }
            "delete" => {
                self.store()?.delete(&args.id()?).map_err(text)?;
                Ok(Value::Null)
            }
            "duplicate" => {
                let id = self.store()?.duplicate(&args.id()?).map_err(text)?;
                Ok(json!(id.0))
            }
            "pin" => {
                let (id, pinned) = (args.id()?, args.flag("pinned"));
                self.store()?.set_pinned(&id, pinned).map_err(text)?;
                Ok(Value::Null)
            }
            "image" => {
                let bytes = fs::read(args.str("path")?).map_err(text)?;
                let (id, ext) = (args.id()?, args.str("ext")?);
                let path = self.store()?.save_image(&id, &bytes, ext).map_err(text)?;
                Ok(json!(path))
            }
            "asset" => {
                let path = self.store()?.resolve_asset(args.str("path")?);
                Ok(json!(path.map(|path| path.to_string_lossy().into_owned())))
            }
            "rates_stale" => Ok(json!(self.rates_stale()?)),
            "rates" => self.set_rates(args.str("json")?),
            "themes" => Ok(Value::Array(builtin_themes().iter().map(theme).collect())),
            "theme" => Ok(theme(&find_theme(args.str("name")?, &[]))),
            _ => Err(format!("unknown operation {op:?}")),
        }
    }

    /// Opens the notes in `<dir>/notes` and the cached rates.
    fn open(&mut self, dir: PathBuf) -> Result<Value> {
        let store = Store::open(dir.join("notes")).map_err(text)?;
        let rates_file = dir.join("rates.json");
        let cached = fs::read_to_string(&rates_file)
            .ok()
            .and_then(|json| Rates::from_cache_json(&json));
        if let Some(rates) = cached {
            self.calc = Calculator::new(rates);
        }
        self.data = Some(Data { store, rates_file });
        Ok(Value::Null)
    }

    /// Every note in order, or the matches of `query`, best first.
    fn list(&mut self, query: &str) -> Result<Value> {
        let store = self.store()?;
        let metas = store.list().map_err(text)?;
        // A note deleted behind our back while listing reads as empty.
        let bodies: Vec<String> = metas
            .iter()
            .map(|meta| store.load(&meta.id).unwrap_or_default())
            .collect();
        let items: Vec<SearchItem<'_>> = metas
            .iter()
            .zip(&bodies)
            .map(|(meta, body)| SearchItem {
                title: &meta.title,
                body,
            })
            .collect();
        let notes = search(query, &items).into_iter().map(|hit| {
            let meta = &metas[hit.index];
            let modified = meta.modified.duration_since(UNIX_EPOCH).unwrap_or_default();
            json!({
                "id": meta.id.0,
                "title": meta.title,
                "pinned": meta.pinned,
                "modified": modified.as_millis() as u64,
                "characters": bodies[hit.index].chars().count(),
                "snippet": hit.snippet,
            })
        });
        Ok(Value::Array(notes.collect()))
    }

    fn rates_stale(&mut self) -> Result<bool> {
        let modified = fs::metadata(&self.data()?.rates_file).and_then(|meta| meta.modified());
        Ok(match modified {
            // A time in the future means the clock moved: refresh.
            Ok(modified) => SystemTime::now()
                .duration_since(modified)
                .map_or(true, |age| age >= MAX_RATES_AGE),
            Err(_) => true,
        })
    }

    /// Uses and caches a frankfurter.dev response; an invalid one changes nothing.
    fn set_rates(&mut self, json: &str) -> Result<Value> {
        let rates = Rates::from_frankfurter_json(json).ok_or("unexpected rates response")?;
        let file = &self.data()?.rates_file;
        let temp = file.with_extension("json.tmp");
        fs::write(&temp, rates.to_json())
            .and_then(|()| fs::rename(&temp, file))
            .map_err(text)?;
        self.calc = Calculator::new(rates);
        Ok(Value::Null)
    }
}

/// `#AARRGGBB` as a number, the way Android stores colors.
fn argb(color: Rgba) -> u32 {
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    u32::from_be_bytes([byte(color.a), byte(color.r), byte(color.g), byte(color.b)])
}

fn theme(spec: &ThemeSpec) -> Value {
    let p = Palette::derive(spec);
    let colors = [
        ("surface", p.surface_estimate),
        ("text", p.text),
        ("textDim", p.text_dim),
        ("textDisabled", p.text_disabled),
        ("marker", p.marker),
        ("accent", p.accent),
        ("accentWash", p.accent_wash),
        ("selection", p.selection),
        ("result", p.result),
        ("checkbox", p.checkbox),
        ("checkboxStroke", p.checkbox_stroke),
        ("checkMark", p.check_mark),
        ("bullet", p.bullet),
        ("codeBg", p.code_bg),
        ("codeText", p.code_text),
        ("codeBorder", p.code_border),
        ("inlineCodeBg", p.inline_code_bg),
        ("border", p.border),
        ("hairline", p.hairline),
        ("pressed", p.pressed),
        ("popover", p.popover_bg),
        ("popoverBorder", p.popover_border),
        ("placeholder", p.popover_placeholder),
        ("title", p.title_hover),
        ("icon", p.title_icon),
    ];
    let mut out: Map<String, Value> = colors
        .into_iter()
        .map(|(name, color)| (name.to_owned(), json!(argb(color))))
        .collect();
    out.insert("name".into(), json!(spec.name));
    out.insert("dark".into(), json!(p.dark));
    out.insert("glass".into(), json!(spec.glass()));
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(dir: &std::path::Path) -> Core {
        let mut core = Core::new();
        core.call("open", &json!({ "dir": dir })).unwrap();
        core
    }

    #[test]
    fn notes_live_in_plain_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = open(dir.path());
        let id = core.call("create", &json!({ "text": "# Trip" })).unwrap();
        core.call("save", &json!({ "id": id, "text": "# Trip to Porto" }))
            .unwrap();
        core.call("create", &json!({ "id": id, "text": "Tea" }))
            .unwrap();
        let file = dir
            .path()
            .join("notes")
            .join(format!("{}.md", id.as_str().unwrap()));
        assert_eq!(fs::read_to_string(file).unwrap(), "# Trip to Porto");

        let all = core.call("list", &json!({})).unwrap();
        assert_eq!(all[0]["title"], "Trip to Porto");
        assert_eq!(all[1]["title"], "Tea");
        let found = core.call("list", &json!({ "query": "porto" })).unwrap();
        assert_eq!(found.as_array().unwrap().len(), 1);

        core.call("delete", &json!({ "id": id })).unwrap();
        assert_eq!(core.call("list", &json!({})).unwrap()[0]["title"], "Tea");
        assert!(core.call("load", &json!({ "id": "../rates" })).is_err());
    }

    #[test]
    fn rates_are_used_and_cached() {
        let dir = tempfile::tempdir().unwrap();
        let mut core = open(dir.path());
        assert_eq!(core.call("rates_stale", &json!({})).unwrap(), true);
        assert!(core.call("rates", &json!({ "json": "<html>" })).is_err());
        let rates = r#"{"base":"EUR","date":"2026-01-02","rates":{"USD":2.0}}"#;
        core.call("rates", &json!({ "json": rates })).unwrap();
        assert_eq!(core.call("rates_stale", &json!({})).unwrap(), false);
        for core in [&mut core, &mut open(dir.path())] {
            let out = core
                .call("analyze", &json!({ "text": "10 EUR in USD" }))
                .unwrap();
            assert_eq!(out["lines"][0]["d"], "$20.00");
        }
    }

    #[test]
    fn every_theme_has_a_palette() {
        let themes = Core::new().call("themes", &json!({})).unwrap();
        assert_eq!(themes.as_array().unwrap().len(), 15);
        assert_eq!(themes[0]["name"], "Margin");
        assert_eq!(themes[0]["accent"], 0xff5fd4aeu32);
    }
}
