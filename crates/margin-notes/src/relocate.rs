//! Moving every note from one folder to another (Settings → Notes folder).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{
    ASSETS_SUFFIX, EXTENSION, NoteId, ORDER_FILE, PINNED_FILE, Store, TRASH_DIR, exists,
    rewrite_asset_links, suffixed,
};

/// What [`PendingMove::commit`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoveReport {
    /// Every note moved, in the old folder's order, as (id in the old
    /// folder, id in the new one). The ids differ only when the new folder
    /// already used that id.
    pub moved: Vec<(NoteId, NoteId)>,
    /// Originals that could not be removed once everything was copied; they
    /// are still in the old folder (the copies are complete).
    pub leftovers: Vec<PathBuf>,
}

impl MoveReport {
    /// The id `old` has in the new folder.
    pub fn new_id(&self, old: &NoteId) -> Option<&NoteId> {
        self.moved
            .iter()
            .find(|(from, _)| from == old)
            .map(|(_, to)| to)
    }

    /// How many notes got a new id because theirs was taken.
    pub fn renamed(&self) -> usize {
        self.moved.iter().filter(|(from, to)| from != to).count()
    }
}

/// A move whose copies are complete in the new folder while the originals
/// are still in the old one. [`PendingMove::commit`] deletes the originals;
/// dropping it instead removes the copies and restores the new folder's
/// order and pins, leaving both folders as they were.
#[must_use = "dropping a pending move undoes it"]
#[derive(Debug)]
pub struct PendingMove {
    from: PathBuf,
    moved: Vec<(NoteId, NoteId)>,
    copy: Copy,
}

impl PendingMove {
    /// Deletes the originals from the old folder (its trash stays).
    pub fn commit(mut self) -> MoveReport {
        // Keep the copies: nothing left for `Drop` to undo.
        self.copy = Copy::default();
        let moved = std::mem::take(&mut self.moved);
        let mut leftovers = Vec::new();
        let mut remove = |path: PathBuf, dir: bool| {
            let result = if dir {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            match result {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(_) => leftovers.push(path),
            }
        };
        for (old, _) in &moved {
            remove(self.from.join(format!("{}{EXTENSION}", old.0)), false);
            let assets = self.from.join(format!("{}{ASSETS_SUFFIX}", old.0));
            if assets.is_dir() {
                remove(assets, true);
            }
        }
        remove(self.from.join(ORDER_FILE), false);
        remove(self.from.join(PINNED_FILE), false);
        MoveReport { moved, leftovers }
    }
}

impl Drop for PendingMove {
    fn drop(&mut self) {
        std::mem::take(&mut self.copy).roll_back();
    }
}

/// Copies every note of the folder `from` into the folder `to` (created if
/// missing): the `.md` files, their `<id>.assets/` folders (symlinks are
/// recreated), the order and the pins. The originals go only once the
/// returned [`PendingMove`] is committed, so the caller can first make sure
/// the new folder is usable and remembered.
///
/// Nothing in `to` is overwritten: a note whose id is already used there
/// (by a note, an assets folder or the trash) gets a fresh `<id>-N` id, and
/// its image links follow. The moved notes join `to`'s order after its own
/// notes; pinned ones stay pinned. Modification times are kept.
///
/// On any error the copies made so far are removed, `to` is left as it was
/// and `from` is untouched.
pub fn move_notes(from: &Path, to: &Path) -> io::Result<PendingMove> {
    let from = fs::canonicalize(from)?;
    let to = resolve(to)?;
    if from == to {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the notes are already in that folder",
        ));
    }
    if let Ok(inside) = to.strip_prefix(&from)
        && let Some(first) = inside.components().next()
    {
        let first = first.as_os_str().to_string_lossy();
        if first == TRASH_DIR || first.ends_with(ASSETS_SUFFIX) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the new folder is inside a note's own files",
            ));
        }
    }
    fs::create_dir_all(&to)?;
    let source = Store::open(&from)?;
    let dest = Store::open(&to)?;
    let notes = source.list()?;

    let mut dest_pins = dest.read_pinned();
    let dest_order = dest.current_order(&dest_pins)?;
    // Pins of notes deleted outside the app would pin a moved note that
    // takes the same id.
    let stale_pins = dest_pins.iter().any(|id| !dest_order.contains(id));
    dest_pins.retain(|id| dest_order.contains(id));
    let mut taken = dest_order.clone();
    let moved: Vec<(NoteId, NoteId)> = notes
        .iter()
        .map(|meta| {
            let new = (1..)
                .map(|n| NoteId(suffixed(&meta.id.0, n)))
                .find(|id| !taken.contains(id) && !dest.id_in_use(id))
                .expect("unbounded suffixes");
            taken.push(new.clone());
            (meta.id.clone(), new)
        })
        .collect();

    let mut copy = Copy::default();
    let copied = (|| {
        for (old, new) in &moved {
            copy.note(&source, &dest, old, new)?;
        }
        let pinned = |old: &NoteId| notes.iter().any(|meta| meta.id == *old && meta.pinned);
        let moved_pins: Vec<NoteId> = moved
            .iter()
            .filter(|(old, _)| pinned(old))
            .map(|(_, new)| new.clone())
            .collect();
        let moved_rest = moved
            .iter()
            .filter(|(old, _)| !pinned(old))
            .map(|(_, new)| new.clone());
        // Pinned ids are a prefix of the order: the new folder's pins, the
        // moved pins, then everyone else.
        let (mut order, dest_rest): (Vec<NoteId>, Vec<NoteId>) = dest_order
            .iter()
            .cloned()
            .partition(|id| dest_pins.contains(id));
        order.extend(moved_pins.iter().cloned());
        order.extend(dest_rest);
        order.extend(moved_rest);
        copy.replace_file(&dest, ORDER_FILE, &order)?;
        if !moved_pins.is_empty() || stale_pins {
            let mut pins = dest_pins.clone();
            pins.extend(moved_pins);
            copy.replace_file(&dest, PINNED_FILE, &pins)?;
        }
        Ok(())
    })();
    if let Err(err) = copied {
        copy.roll_back();
        return Err(err);
    }
    Ok(PendingMove { from, moved, copy })
}

/// `path` made absolute with symlinks resolved, even when its last
/// components do not exist yet.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        match fs::canonicalize(existing) {
            Ok(mut resolved) => {
                for part in missing.iter().rev() {
                    resolved.push(part);
                }
                return Ok(resolved);
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (existing.parent(), existing.file_name()) else {
                    return Err(err);
                };
                missing.push(name.to_owned());
                existing = if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                };
            }
            Err(err) => return Err(err),
        }
    }
}

/// The files a move created or replaced in the new folder, to undo it.
#[derive(Debug, Default)]
struct Copy {
    created: Vec<PathBuf>,
    /// Bookkeeping files replaced: (path, previous bytes; `None` when new).
    replaced: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl Copy {
    /// Copies note `old` of `source` as note `new` of `dest`, with its assets.
    fn note(&mut self, source: &Store, dest: &Store, old: &NoteId, new: &NoteId) -> io::Result<()> {
        let path = source.note_path(old)?;
        let modified = fs::metadata(&path)?.modified()?;
        let mut text = source.load(old)?;
        if old != new {
            text = rewrite_asset_links(&text, old, new);
        }
        let target = dest.note_path(new)?;
        self.write_new(&target, text.as_bytes())?;
        fs::File::options()
            .write(true)
            .open(&target)?
            .set_modified(modified)?;

        let assets = source.assets_dir(old);
        if assets.is_dir() {
            let target = dest.assets_dir(new);
            fs::create_dir(&target)?;
            self.created.push(target.clone());
            copy_tree(&assets, &target)?;
        }
        Ok(())
    }

    /// Creates `path` (never replacing a file) and syncs it.
    fn write_new(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        let mut file = fs::File::create_new(path)?;
        self.created.push(path.to_owned());
        file.write_all(bytes)?;
        file.sync_all()
    }

    /// Atomically replaces the id list `file` of `dest`, remembering what it held.
    fn replace_file(&mut self, dest: &Store, file: &str, ids: &[NoteId]) -> io::Result<()> {
        let path = dest.dir.join(file);
        let previous = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        dest.write_ids(file, ids)?;
        self.replaced.push((path, previous));
        Ok(())
    }

    fn roll_back(self) {
        for (path, previous) in self.replaced.into_iter().rev() {
            let result = match previous {
                Some(bytes) => {
                    let dir = path.parent().unwrap_or(Path::new("."));
                    crate::atomic_write(dir, &path, &bytes)
                }
                None => fs::remove_file(&path),
            };
            if let Err(err) = result {
                eprintln!("margin: cannot restore {}: {err}", path.display());
            }
        }
        for path in self.created.into_iter().rev() {
            let result = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            if let Err(err) = result {
                eprintln!("margin: cannot remove {}: {err}", path.display());
            }
        }
    }
}

/// Copies the files, folders and symlinks under `from` into the existing
/// folder `to`, never replacing anything. Symlinks are recreated as they are
/// (same target, relative or not). Anything else (sockets, pipes) fails the
/// copy, since the originals are deleted afterwards.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_symlink() {
            symlink(&fs::read_link(entry.path())?, &target)?;
        } else if kind.is_file() {
            if exists(&target) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} already exists", target.display()),
                ));
            }
            fs::copy(entry.path(), &target)?;
        } else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!("cannot copy {}", entry.path().display()),
            ));
        }
    }
    Ok(())
}

#[cfg(unix)]
fn symlink(original: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(original, link)
}

#[cfg(not(unix))]
fn symlink(_: &Path, link: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("cannot copy the symlink {}", link.display()),
    ))
}

impl Store {
    /// `id` names a note, an assets folder or a trashed note here.
    fn id_in_use(&self, id: &NoteId) -> bool {
        let note = format!("{}{EXTENSION}", id.0);
        exists(&self.dir.join(&note))
            || exists(&self.dir.join(format!("{}{ASSETS_SUFFIX}", id.0)))
            || exists(&self.dir.join(TRASH_DIR).join(&note))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    fn ids(store: &Store) -> Vec<String> {
        store
            .list()
            .unwrap()
            .into_iter()
            .map(|meta| meta.id.0)
            .collect()
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = walk(dir)
            .into_iter()
            .map(|path| path.strip_prefix(dir).unwrap().display().to_string())
            .collect();
        names.sort();
        names
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.extend(walk(&path));
            }
            out.push(path);
        }
        out
    }

    fn id(s: &str) -> NoteId {
        NoteId(s.into())
    }

    /// A source folder with three notes (b pinned, c with an image).
    fn source(root: &Path) -> (PathBuf, Vec<NoteId>) {
        let dir = root.join("old");
        let mut store = Store::open(&dir).unwrap();
        let a = store.create(None, "# A").unwrap();
        let b = store.create(Some(&a), "# B").unwrap();
        let c = store.create(Some(&b), "# C").unwrap();
        let link = store.save_image(&c, b"png", "png").unwrap();
        store.save(&c, &format!("# C\n![]({link})")).unwrap();
        store.set_pinned(&b, true).unwrap();
        (dir, vec![a, b, c])
    }

    #[test]
    fn moves_notes_assets_order_and_pins_then_removes_the_originals() {
        let root = tempfile::tempdir().unwrap();
        let (from, notes) = source(root.path());
        let old_mtime = SystemTime::now() - Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(from.join(format!("{}.md", notes[0].0)))
            .unwrap()
            .set_modified(old_mtime)
            .unwrap();
        let to = root.path().join("new/notes");

        let report = move_notes(&from, &to).unwrap().commit();
        assert_eq!(report.renamed(), 0);
        assert!(report.leftovers.is_empty());
        assert_eq!(report.moved.len(), 3);

        let dest = Store::open(&to).unwrap();
        let expected: Vec<String> = [&notes[1], &notes[0], &notes[2]]
            .iter()
            .map(|id| id.0.clone())
            .collect();
        assert_eq!(ids(&dest), expected, "pinned first, then the user order");
        assert!(dest.list().unwrap()[0].pinned);
        let c_text = dest.load(&notes[2]).unwrap();
        assert!(c_text.contains(&format!("]({}.assets/", notes[2].0)));
        let image = dest.resolve_asset(c_text.split("](").nth(1).unwrap().trim_end_matches(')'));
        assert_eq!(fs::read(image.unwrap()).unwrap(), b"png");
        let meta = dest.list().unwrap();
        let a = meta.iter().find(|m| m.id == notes[0]).unwrap();
        assert_eq!(a.modified, old_mtime, "mtimes survive the move");

        // Only the trash-less, note-less folder is left behind.
        assert_eq!(files(&from), Vec::<String>::new());
    }

    #[test]
    fn colliding_ids_get_new_ids_and_existing_files_are_untouched() {
        let root = tempfile::tempdir().unwrap();
        let (from, notes) = source(root.path());
        let to = root.path().join("new");
        fs::create_dir_all(&to).unwrap();
        // The new folder already has a note with c's id, and its own order.
        fs::write(to.join(format!("{}.md", notes[2].0)), "# Theirs").unwrap();
        fs::write(to.join(".order.json"), format!(r#"["{}"]"#, notes[2].0)).unwrap();

        let report = move_notes(&from, &to).unwrap().commit();
        assert_eq!(report.renamed(), 1);
        let renamed = report.new_id(&notes[2]).unwrap().clone();
        assert_eq!(renamed, id(&format!("{}-2", notes[2].0)));

        let dest = Store::open(&to).unwrap();
        assert_eq!(dest.load(&notes[2]).unwrap(), "# Theirs");
        let text = dest.load(&renamed).unwrap();
        assert!(
            text.contains(&format!("]({}.assets/", renamed.0)),
            "links follow the new id: {text}"
        );
        assert!(dest.assets_dir(&renamed).is_dir());
        assert!(!dest.assets_dir(&notes[2]).exists());
        assert_eq!(
            ids(&dest),
            vec![
                notes[1].0.clone(),
                notes[2].0.clone(),
                notes[0].0.clone(),
                renamed.0.clone()
            ],
            "moved pins lead; the folder's own notes keep their place before the rest"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_copy_rolls_back_and_leaves_both_folders_as_they_were() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let (from, notes) = source(root.path());
        let to = root.path().join("new");
        fs::create_dir_all(&to).unwrap();
        fs::write(to.join("keep.md"), "# Keep").unwrap();
        fs::write(to.join(".order.json"), r#"["keep"]"#).unwrap();
        let before_from = files(&from);
        let before_to = files(&to);
        let order_before = fs::read(to.join(".order.json")).unwrap();

        // The last note's image cannot be read: the copy fails part-way.
        let image = walk(&from.join(format!("{}.assets", notes[2].0)))
            .into_iter()
            .find(|path| path.is_file())
            .unwrap();
        let unreadable = fs::Permissions::from_mode(0o000);
        fs::set_permissions(&image, unreadable).unwrap();
        let result = move_notes(&from, &to);
        fs::set_permissions(&image, fs::Permissions::from_mode(0o644)).unwrap();

        assert!(result.is_err());
        assert_eq!(files(&to), before_to, "every copy was removed");
        assert_eq!(fs::read(to.join(".order.json")).unwrap(), order_before);
        assert_eq!(files(&from), before_from, "the originals are intact");
        assert_eq!(ids(&Store::open(&from).unwrap()).len(), 3);
    }

    #[test]
    fn refuses_the_same_folder_and_folders_inside_a_notes_files() {
        let root = tempfile::tempdir().unwrap();
        let (from, notes) = source(root.path());
        let before = files(&from);
        for to in [
            from.clone(),
            from.join("."),
            from.join(format!("{}.assets", notes[2].0)),
            from.join(".trash/x"),
        ] {
            let err = move_notes(&from, &to).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{}", to.display());
        }
        assert_eq!(files(&from), before, "nothing was created");
        assert!(!from.join(".trash").exists());
    }

    #[test]
    fn a_pending_move_keeps_the_originals_until_committed_and_undoes_when_dropped() {
        let root = tempfile::tempdir().unwrap();
        let (from, notes) = source(root.path());
        let to = root.path().join("new");
        fs::create_dir_all(&to).unwrap();
        fs::write(to.join("keep.md"), "# Keep").unwrap();
        fs::write(to.join(".order.json"), r#"["keep"]"#).unwrap();
        let before_from = files(&from);
        let before_to = files(&to);
        let order_before = fs::read(to.join(".order.json")).unwrap();

        let pending = move_notes(&from, &to).unwrap();
        assert_eq!(files(&from), before_from, "originals stay until commit");
        assert_eq!(
            ids(&Store::open(&to).unwrap()).len(),
            4,
            "copies are complete"
        );
        drop(pending);
        assert_eq!(files(&to), before_to, "dropping removes the copies");
        assert_eq!(fs::read(to.join(".order.json")).unwrap(), order_before);
        assert_eq!(files(&from), before_from);

        let report = move_notes(&from, &to).unwrap().commit();
        assert_eq!(report.moved.len(), notes.len());
        assert!(ids(&Store::open(&from).unwrap()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_in_assets_are_recreated() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let (from, notes) = source(root.path());
        let assets = from.join(format!("{}.assets", notes[2].0));
        let image = walk(&assets)
            .into_iter()
            .find(|path| path.is_file())
            .unwrap();
        let image_name = image.file_name().unwrap().to_owned();
        symlink(&image_name, assets.join("relative.png")).unwrap();
        let outside = root.path().join("outside.png");
        fs::write(&outside, b"elsewhere").unwrap();
        symlink(&outside, assets.join("absolute.png")).unwrap();
        let to = root.path().join("new");

        move_notes(&from, &to).unwrap().commit();

        let copied = to.join(format!("{}.assets", notes[2].0));
        assert_eq!(
            fs::read_link(copied.join("relative.png")).unwrap(),
            Path::new(&image_name)
        );
        assert_eq!(fs::read(copied.join("relative.png")).unwrap(), b"png");
        assert_eq!(fs::read_link(copied.join("absolute.png")).unwrap(), outside);
        assert_eq!(fs::read(copied.join("absolute.png")).unwrap(), b"elsewhere");
        assert!(!assets.exists());
    }

    #[test]
    fn stale_pins_in_the_new_folder_do_not_pin_moved_notes() {
        let root = tempfile::tempdir().unwrap();
        let (from, notes) = source(root.path());
        let to = root.path().join("new");
        fs::create_dir_all(&to).unwrap();
        // `a` was pinned here, then its file was deleted outside the app.
        fs::write(to.join(".pinned.json"), format!(r#"["{}"]"#, notes[0].0)).unwrap();

        let report = move_notes(&from, &to).unwrap().commit();
        assert_eq!(report.new_id(&notes[0]), Some(&notes[0]));
        let dest = Store::open(&to).unwrap();
        let pinned: Vec<String> = dest
            .list()
            .unwrap()
            .into_iter()
            .filter(|meta| meta.pinned)
            .map(|meta| meta.id.0)
            .collect();
        assert_eq!(pinned, [notes[1].0.clone()], "only b was pinned");
    }

    #[test]
    fn a_subfolder_of_the_old_folder_is_fine() {
        let root = tempfile::tempdir().unwrap();
        let (from, notes) = source(root.path());
        let to = from.join("archive");
        let report = move_notes(&from, &to).unwrap().commit();
        assert_eq!(report.moved.len(), notes.len());
        assert_eq!(ids(&Store::open(&to).unwrap()).len(), 3);
        assert!(ids(&Store::open(&from).unwrap()).is_empty());
    }
}
