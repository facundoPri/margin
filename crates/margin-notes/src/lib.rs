//! Notes stored as plain `.md` files, plus fuzzy search.

mod assets;
mod fuzzy;
mod relocate;
mod stamp;

pub use assets::{IMAGE_EXTENSIONS, NoteAssets, resolve_asset};
pub use relocate::{MoveReport, PendingMove, move_notes};

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use margin_markdown::LineKind;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NoteId(pub String);

#[derive(Clone, Debug, PartialEq)]
pub struct NoteMeta {
    pub id: NoteId,
    pub title: String,
    pub created: SystemTime,
    pub modified: SystemTime,
    /// Pinned notes come first in `list()` (in their user order).
    pub pinned: bool,
}

const EXTENSION: &str = ".md";
const ORDER_FILE: &str = ".order.json";
const PINNED_FILE: &str = ".pinned.json";
const TRASH_DIR: &str = ".trash";
const ASSETS_SUFFIX: &str = ".assets";
const TITLE_MAX_CHARS: usize = 80;

pub struct Store {
    dir: PathBuf,
    /// Ids created through this store; never handed out twice, even if the file vanished.
    issued: Vec<NoteId>,
}

/// A note file found on disk.
struct Entry {
    id: NoteId,
    created: SystemTime,
    modified: SystemTime,
}

impl Store {
    /// Opens (creating if needed) a notes directory.
    pub fn open(dir: impl AsRef<Path>) -> io::Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            issued: Vec::new(),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// All notes in user order (`.order.json`), unknown files appended by creation time.
    ///
    /// A note that cannot be read (e.g. no permission) is left out rather than hiding
    /// every other note.
    pub fn list(&self) -> io::Result<Vec<NoteMeta>> {
        let pinned = self.read_pinned();
        let mut notes = Vec::new();
        for entry in self.ordered_entries()? {
            let text = match self.load(&entry.id) {
                Ok(text) => text,
                // Deleted between the directory scan and the read.
                Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                Err(err) => {
                    eprintln!("margin: skipping unreadable note {}: {err}", entry.id.0);
                    continue;
                }
            };
            notes.push(NoteMeta {
                title: title_of(&text),
                created: entry.created,
                modified: entry.modified,
                pinned: pinned.contains(&entry.id),
                id: entry.id,
            });
        }
        // Stable: each group keeps the user order.
        notes.sort_by_key(|meta| !meta.pinned);
        Ok(notes)
    }

    pub fn load(&self, id: &NoteId) -> io::Result<String> {
        let bytes = fs::read(self.note_path(id)?)?;
        Ok(match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
        })
    }

    /// Writes the note atomically (temp file + rename). Ids never change.
    ///
    /// Unchanged text is not rewritten, so the file's mtime only moves on real edits.
    /// A note missing on disk is recreated.
    pub fn save(&mut self, id: &NoteId, text: &str) -> io::Result<()> {
        let path = self.note_path(id)?;
        match fs::read(&path) {
            Ok(existing) if existing == text.as_bytes() => return Ok(()),
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        // Pin the note's position before the rename replaces its creation time.
        if !self.read_order()?.contains(id) {
            let mut order = self.current_order(&self.read_pinned())?;
            if !order.contains(id) {
                order.push(id.clone());
            }
            self.write_order(&order)?;
        }
        atomic_write(&self.dir, &path, text.as_bytes())
    }

    /// Creates a note (id = creation timestamp `YYYYMMDD-HHMMSS[-n]`, immutable) placed after `after` (or at the end) in the order.
    pub fn create(&mut self, after: Option<&NoteId>, text: &str) -> io::Result<NoteId> {
        self.create_with(after, |_, _| Ok(text.to_owned()))
    }

    /// [`Self::create`] whose text is built once the new id is known.
    fn create_with(
        &mut self,
        after: Option<&NoteId>,
        text: impl FnOnce(&mut Self, &NoteId) -> io::Result<String>,
    ) -> io::Result<NoteId> {
        let pins = self.read_pinned();
        let mut order = self.current_order(&pins)?;
        let mut taken = self.read_order()?;
        taken.extend(order.iter().chain(&self.issued).cloned());
        let id = self.unused_id(&stamp::local_timestamp(SystemTime::now()), &taken);
        let text = text(self, &id)?;
        atomic_write(&self.dir, &self.note_path(&id)?, text.as_bytes())?;
        self.issued.push(id.clone());
        // New notes are never pinned, so they stay out of the pinned prefix.
        let index = after
            .and_then(|after| order.iter().position(|id| id == after))
            .map_or(order.len(), |i| i + 1)
            .max(pinned_count(&order, &pins));
        order.insert(index, id.clone());
        self.write_order(&order)?;
        Ok(id)
    }

    /// Moves the note's file into `<dir>/.trash/`.
    ///
    /// A note already in the trash under the same name is kept: the new one becomes `<id>-2.md`, `<id>-3.md`, ...
    /// Its `<id>.assets` dir, if any, follows it as `<same stem>.assets`, and
    /// its id leaves `.pinned.json`.
    ///
    /// The assets move first: when either move fails nothing is left
    /// half-deleted (the note stays live with its images).
    pub fn delete(&mut self, id: &NoteId) -> io::Result<()> {
        let path = self.note_path(id)?;
        // A missing note is `NotFound` before anything moves.
        fs::symlink_metadata(&path)?;
        let trash = self.dir.join(TRASH_DIR);
        fs::create_dir_all(&trash)?;
        let stem = (1..)
            .map(|n| suffixed(&id.0, n))
            .find(|stem| {
                !exists(&trash.join(format!("{stem}{EXTENSION}")))
                    && !exists(&trash.join(format!("{stem}{ASSETS_SUFFIX}")))
            })
            .expect("unbounded suffixes");
        let assets = self.dir.join(format!("{}{ASSETS_SUFFIX}", id.0));
        let trashed_assets = trash.join(format!("{stem}{ASSETS_SUFFIX}"));
        let has_assets = assets.is_dir();
        if has_assets {
            fs::rename(&assets, &trashed_assets)?;
        }
        if let Err(err) = fs::rename(&path, trash.join(format!("{stem}{EXTENSION}"))) {
            if has_assets && let Err(back) = fs::rename(&trashed_assets, &assets) {
                eprintln!("margin: cannot restore {}: {back}", assets.display());
            }
            return Err(err);
        }
        let mut pins = self.read_pinned();
        let pinned = pins.len();
        pins.retain(|other| other != id);
        // The note is gone either way; a stale pin is only cosmetic.
        if pins.len() != pinned
            && let Err(err) = self.write_ids(PINNED_FILE, &pins)
        {
            eprintln!("margin: cannot unpin deleted note {}: {err}", id.0);
        }
        let order = self.current_order(&pins)?;
        self.write_order(&order)
    }

    /// Moves a note to `index` in the user order, clamped to its group: a
    /// pinned note stays among the pinned ones, an unpinned one below them.
    pub fn move_note(&mut self, id: &NoteId, index: usize) -> io::Result<()> {
        let pins = self.read_pinned();
        let mut order = self.current_order(&pins)?;
        let from = order
            .iter()
            .position(|x| x == id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no note {}", id.0)))?;
        let pinned = pins.contains(id);
        let id = order.remove(from);
        let boundary = pinned_count(&order, &pins);
        let index = if pinned {
            index.min(boundary)
        } else {
            index.clamp(boundary, order.len())
        };
        order.insert(index, id);
        self.write_order(&order)
    }

    /// Pins or unpins a note. Persisted in `<dir>/.pinned.json`; pinned notes
    /// are kept as a prefix of the user order, so `list()` shows them first.
    /// The note moves to the boundary between the groups: the end of the
    /// pinned ones when pinned, the top of the rest when unpinned.
    ///
    /// Ids of notes that no longer exist are dropped from the file; pinning or
    /// unpinning an unknown note is `NotFound`.
    pub fn set_pinned(&mut self, id: &NoteId, pinned: bool) -> io::Result<()> {
        let mut set = self.read_pinned();
        let order = self.current_order(&set)?;
        if !order.contains(id) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no note {}", id.0),
            ));
        }
        set.retain(|other| other != id && order.contains(other));
        let (mut new_order, rest): (Vec<NoteId>, Vec<NoteId>) = order
            .into_iter()
            .filter(|other| other != id)
            .partition(|other| set.contains(other));
        new_order.push(id.clone());
        new_order.extend(rest);
        if pinned {
            set.push(id.clone());
        }
        self.write_ids(PINNED_FILE, &set)?;
        self.write_order(&new_order)
    }

    /// Copies a note's text (and its image assets, see `copy_assets`) into a
    /// new note placed right after it, unpinned. Returns the new id.
    ///
    /// Image references to `<id>.assets/` are rewritten to the copy's own
    /// assets dir.
    pub fn duplicate(&mut self, id: &NoteId) -> io::Result<NoteId> {
        let text = self.load(id)?;
        self.create_with(Some(id), |store, new| {
            // Most notes have no images: skip the copy when there is nothing to copy.
            if store.dir.join(format!("{}{ASSETS_SUFFIX}", id.0)).is_dir() {
                store.copy_assets(id, new)?;
            }
            Ok(rewrite_asset_links(&text, id, new))
        })
    }

    // ---- internals ----------------------------------------------------------------

    fn note_path(&self, id: &NoteId) -> io::Result<PathBuf> {
        let name = &id.0;
        if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid note id {name:?}"),
            ));
        }
        Ok(self.dir.join(format!("{name}{EXTENSION}")))
    }

    /// First id among `base`, `base-2`, `base-3`, ... that is not `taken` and has no file
    /// here or in the trash, so a fresh note never reuses the id of one just deleted.
    fn unused_id(&self, base: &str, taken: &[NoteId]) -> NoteId {
        let trash = self.dir.join(TRASH_DIR);
        (1..)
            .map(|n| NoteId(suffixed(base, n)))
            .find(|id| {
                let file = format!("{}{EXTENSION}", id.0);
                !taken.contains(id) && !exists(&self.dir.join(&file)) && !exists(&trash.join(&file))
            })
            .expect("unbounded suffixes")
    }

    /// Note files on disk, unordered.
    fn scan(&self) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for dirent in fs::read_dir(&self.dir)? {
            let dirent = dirent?;
            let name = dirent.file_name();
            let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(EXTENSION)) else {
                continue;
            };
            if stem.is_empty() || stem.starts_with('.') {
                continue;
            }
            // Follows symlinks; a broken link or a vanished file is skipped.
            let Ok(meta) = fs::metadata(dirent.path()) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified()?;
            let created = stamp::parse_timestamp(stem)
                .or_else(|| meta.created().ok())
                .unwrap_or(modified);
            entries.push(Entry {
                id: NoteId(stem.to_owned()),
                created,
                modified,
            });
        }
        Ok(entries)
    }

    /// Files on disk in user order: ids from `.order.json` that still exist, then the
    /// rest by creation time.
    fn ordered_entries(&self) -> io::Result<Vec<Entry>> {
        let mut by_id: HashMap<NoteId, Entry> = self
            .scan()?
            .into_iter()
            .map(|e| (e.id.clone(), e))
            .collect();
        let mut out = Vec::with_capacity(by_id.len());
        for id in self.read_order()? {
            if let Some(entry) = by_id.remove(&id) {
                out.push(entry);
            }
        }
        let mut rest: Vec<Entry> = by_id.into_values().collect();
        rest.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.id.cmp(&b.id)));
        out.extend(rest);
        Ok(out)
    }

    /// Ids on disk in user order, with the `pins` moved (stably) to the front,
    /// so the pinned notes are a prefix of every order written back, even
    /// after external edits or a note restored from the trash.
    fn current_order(&self, pins: &[NoteId]) -> io::Result<Vec<NoteId>> {
        let (mut order, rest): (Vec<NoteId>, Vec<NoteId>) = self
            .ordered_entries()?
            .into_iter()
            .map(|e| e.id)
            .partition(|id| pins.contains(id));
        order.extend(rest);
        Ok(order)
    }

    /// Stored order; a missing or unparsable `.order.json` is an empty order.
    fn read_order(&self) -> io::Result<Vec<NoteId>> {
        self.read_ids(ORDER_FILE)
    }

    /// Pinned ids; a missing, unparsable or unreadable `.pinned.json` pins
    /// nothing (a read error is logged), so it never hides or blocks notes.
    fn read_pinned(&self) -> Vec<NoteId> {
        self.read_ids(PINNED_FILE).unwrap_or_else(|err| {
            eprintln!("margin: ignoring unreadable {PINNED_FILE}: {err}");
            Vec::new()
        })
    }

    fn write_order(&self, order: &[NoteId]) -> io::Result<()> {
        self.write_ids(ORDER_FILE, order)
    }

    /// A JSON array of ids; missing or unparsable is empty.
    fn read_ids(&self, file: &str) -> io::Result<Vec<NoteId>> {
        match fs::read(self.dir.join(file)) {
            Ok(bytes) => Ok(serde_json::from_slice::<Vec<String>>(&bytes)
                .map(|ids| ids.into_iter().map(NoteId).collect())
                .unwrap_or_default()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(err),
        }
    }

    fn write_ids(&self, file: &str, ids: &[NoteId]) -> io::Result<()> {
        let ids: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
        let json = serde_json::to_vec_pretty(&ids).map_err(io::Error::other)?;
        atomic_write(&self.dir, &self.dir.join(file), &json)
    }
}

/// Points markdown link targets `](<from>.assets/…` (optionally `](<…`) at
/// `<to>.assets/`. Text outside link targets is left alone.
fn rewrite_asset_links(text: &str, from: &NoteId, to: &NoteId) -> String {
    let old = format!("{}{ASSETS_SUFFIX}/", from.0);
    let new = format!("{}{ASSETS_SUFFIX}/", to.0);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        let (head, tail) = rest.split_at(at + 2);
        out.push_str(head);
        let tail = match tail.strip_prefix('<') {
            Some(inner) => {
                out.push('<');
                inner
            }
            None => tail,
        };
        rest = match tail.strip_prefix(old.as_str()) {
            Some(after) => {
                out.push_str(&new);
                after
            }
            None => tail,
        };
    }
    out.push_str(rest);
    out
}

/// How many notes of `order` are pinned: the length of its pinned prefix.
fn pinned_count(order: &[NoteId], pins: &[NoteId]) -> usize {
    order.iter().filter(|id| pins.contains(id)).count()
}

fn suffixed(base: &str, n: u32) -> String {
    if n == 1 {
        base.to_owned()
    } else {
        format!("{base}-{n}")
    }
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Writes `bytes` to a hidden temp file in `dir`, then renames it over `path`, so readers
/// see either the old or the new content, never a partial file.
fn atomic_write(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("note");
    let temp = dir.join(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    // Synced before the rename so a crash never leaves an empty file in place.
    let result = fs::File::create_new(&temp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// First non-empty line without markdown markers, or `"Untitled"`.
///
/// Block and inline markers are dropped (`## **Plan**` -> `Plan`); separators and fence
/// lines are skipped. At most 80 characters.
pub fn title_of(text: &str) -> String {
    for (raw, info) in text.split('\n').zip(margin_markdown::parse_lines(text)) {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let plain = match info.kind {
            LineKind::Blank | LineKind::Separator | LineKind::Fence => continue,
            LineKind::Code => line.to_owned(),
            _ => info.plain_text(line),
        };
        let title = plain.trim();
        if title.is_empty() {
            continue;
        }
        return match title.char_indices().nth(TITLE_MAX_CHARS) {
            Some((cut, _)) => title[..cut].trim_end().to_owned(),
            None => title.to_owned(),
        };
    }
    "Untitled".to_owned()
}

pub struct SearchItem<'a> {
    pub title: &'a str,
    pub body: &'a str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    /// Index into the `items` slice.
    pub index: usize,
    pub score: i64,
    /// Char indices in the title that matched (for highlighting).
    pub title_matches: Vec<usize>,
    /// A short excerpt of the body around the first body match, if the match was in the body.
    pub snippet: Option<String>,
}

/// Fuzzy search over title + body, best first. An empty query returns every item in order.
///
/// Every whitespace-separated query term must match the title (as a subsequence) or the
/// body (as a substring, or a compact subsequence within one line). Title matches weigh
/// more; contiguous and word-start matches score higher; a title starting with the query
/// ranks best. Equal scores keep input order.
pub fn search(query: &str, items: &[SearchItem<'_>]) -> Vec<SearchHit> {
    fuzzy::search(query, items)
}

#[cfg(test)]
mod tests;
