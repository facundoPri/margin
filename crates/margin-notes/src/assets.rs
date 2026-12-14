//! Image assets stored beside a note: `<dir>/<id>.assets/<name>.<ext>`.
//!
//! The note references them with a relative markdown path,
//! `![](<id>.assets/<name>.<ext>)`, so the `.md` file stays portable.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use crate::{NoteId, Store, atomic_write, stamp};

/// Extensions accepted by `import_image` (lowercase, no dot): the formats the
/// editor can decode and draw.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "tiff", "bmp"];

/// One note's image folder: what the editor needs to save, import and
/// resolve images without holding the [`Store`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteAssets {
    pub notes_dir: PathBuf,
    pub id: NoteId,
}

impl NoteAssets {
    /// `<notes dir>/<id>.assets`; not created until an image is saved.
    pub fn dir(&self) -> PathBuf {
        self.notes_dir.join(self.folder())
    }

    fn folder(&self) -> String {
        format!("{}.assets", self.id.0)
    }

    /// Writes image bytes atomically under the assets dir with a unique
    /// timestamped name. Returns the relative markdown path.
    pub fn save_image(&self, bytes: &[u8], ext: &str) -> io::Result<String> {
        let ext = ext.to_ascii_lowercase();
        if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsupported image type {ext:?}"),
            ));
        }
        if self.id.0.is_empty()
            || self.id.0.contains(['/', '\\', '\0'])
            || self.id.0.starts_with('.')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid note id {:?}", self.id.0),
            ));
        }
        let dir = self.dir();
        fs::create_dir_all(&dir)?;
        let stamp = stamp::local_timestamp(SystemTime::now());
        let name = (1..)
            .map(|n| match n {
                1 => format!("image-{stamp}.{ext}"),
                n => format!("image-{stamp}-{n}.{ext}"),
            })
            .find(|name| !dir.join(name).exists())
            .expect("unbounded suffixes");
        atomic_write(&dir, &dir.join(&name), bytes)?;
        Ok(format!("{}/{name}", self.folder()))
    }

    /// Copies an image file picked or dropped by the user into the assets
    /// dir, under a generated name (never the source's). Returns the
    /// relative markdown path.
    pub fn import_image(&self, source: &Path) -> io::Result<String> {
        let ext = source
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        let bytes = fs::read(source)?;
        self.save_image(&bytes, ext)
    }

    /// The file a relative markdown image path refers to; see [`resolve_asset`].
    pub fn resolve(&self, relative: &str) -> Option<PathBuf> {
        resolve_asset(&self.notes_dir, relative)
    }
}

/// Resolves a relative markdown image path against `notes_dir` to an
/// existing file. `None` for absolute paths, URLs, `..` escapes, missing
/// files, and symlinks that lead outside the notes dir. The result has its
/// symlinks resolved.
pub fn resolve_asset(notes_dir: &Path, relative: &str) -> Option<PathBuf> {
    if relative.is_empty() || relative.contains("://") || relative.contains(['\\', '\0']) {
        return None;
    }
    let path = Path::new(relative);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let root = notes_dir.canonicalize().ok()?;
    let resolved = root.join(path).canonicalize().ok()?;
    resolved.starts_with(&root).then_some(resolved)
}

impl Store {
    /// The image folder of note `id`.
    pub fn note_assets(&self, id: &NoteId) -> NoteAssets {
        NoteAssets {
            notes_dir: self.dir.clone(),
            id: id.clone(),
        }
    }

    /// `<dir>/<id>.assets`; not created until an image is saved.
    pub fn assets_dir(&self, id: &NoteId) -> PathBuf {
        self.note_assets(id).dir()
    }

    /// Writes image bytes (e.g. pasted from the clipboard) atomically under the
    /// note's assets dir with a unique timestamped name. Returns the relative
    /// markdown path to put in `![](…)`.
    pub fn save_image(&mut self, id: &NoteId, bytes: &[u8], ext: &str) -> io::Result<String> {
        self.note_assets(id).save_image(bytes, ext)
    }

    /// Copies an image file picked by the user into the note's assets dir.
    /// Returns the relative markdown path.
    pub fn import_image(&mut self, id: &NoteId, source: &Path) -> io::Result<String> {
        self.note_assets(id).import_image(source)
    }

    /// Resolves a relative markdown image path against the notes dir; see
    /// [`resolve_asset`].
    pub fn resolve_asset(&self, relative: &str) -> Option<PathBuf> {
        resolve_asset(&self.dir, relative)
    }

    /// Copies `from`'s assets dir to `to`'s and rewrites nothing (callers
    /// rewrite `from.assets/` to `to.assets/` in the text). Missing dir is Ok.
    pub fn copy_assets(&mut self, from: &NoteId, to: &NoteId) -> io::Result<()> {
        let source = self.assets_dir(from);
        let entries = match fs::read_dir(&source) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err),
        };
        let target = self.assets_dir(to);
        fs::create_dir_all(&target)?;
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let bytes = fs::read(entry.path())?;
            atomic_write(&target, &target.join(entry.file_name()), &bytes)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("notes")).unwrap();
        (dir, store)
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";

    #[test]
    fn save_image_writes_unique_files_beside_the_note() {
        let (_tmp, mut store) = store();
        let id = NoteId("20260101-000000".into());
        let a = store.save_image(&id, PNG, "PNG").unwrap();
        let b = store.save_image(&id, b"other", "png").unwrap();
        assert!(a.starts_with("20260101-000000.assets/image-") && a.ends_with(".png"));
        assert_ne!(a, b, "same second, distinct names");
        let path = store.resolve_asset(&a).unwrap();
        assert_eq!(fs::read(&path).unwrap(), PNG);
        assert_eq!(
            path.parent().unwrap(),
            store.assets_dir(&id).canonicalize().unwrap()
        );
        // No temp files are left behind.
        let names: Vec<_> = fs::read_dir(store.assets_dir(&id))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.iter().all(|n| !n.starts_with('.')));
    }

    #[test]
    fn save_image_rejects_unknown_types_and_bad_ids() {
        let (_tmp, mut store) = store();
        let id = NoteId("20260101-000000".into());
        assert!(store.save_image(&id, PNG, "exe").is_err());
        assert!(
            store
                .save_image(&NoteId("../x".into()), PNG, "png")
                .is_err()
        );
        assert!(!store.assets_dir(&id).exists());
    }

    #[test]
    fn import_image_copies_under_a_generated_name() {
        let (tmp, mut store) = store();
        let id = NoteId("20260101-000000".into());
        let source = tmp.path().join("My Holiday.JPG");
        fs::write(&source, b"jpeg bytes").unwrap();
        let rel = store.import_image(&id, &source).unwrap();
        assert!(rel.starts_with("20260101-000000.assets/image-"), "{rel}");
        assert!(rel.ends_with(".jpg") && !rel.contains("Holiday"));
        assert_eq!(
            fs::read(store.resolve_asset(&rel).unwrap()).unwrap(),
            b"jpeg bytes"
        );
        assert!(source.exists(), "the original stays");
        let text = tmp.path().join("notes.txt");
        fs::write(&text, b"x").unwrap();
        assert!(store.import_image(&id, &text).is_err());
        assert!(
            store
                .import_image(&id, &tmp.path().join("missing.png"))
                .is_err()
        );
    }

    #[test]
    fn resolve_asset_never_leaves_the_notes_dir() {
        let (_tmp, store) = store();
        fs::create_dir_all(store.dir().join("a.assets")).unwrap();
        fs::write(store.dir().join("a.assets/x.png"), PNG).unwrap();
        assert_eq!(
            store.resolve_asset("a.assets/x.png"),
            Some(store.dir().canonicalize().unwrap().join("a.assets/x.png"))
        );
        assert_eq!(store.resolve_asset("a.assets/missing.png"), None);
        for bad in [
            "",
            "../x.png",
            "a.assets/../../x.png",
            "/etc/passwd",
            "https://example.com/x.png",
            "a\\..\\x.png",
            "./x.png",
        ] {
            assert_eq!(store.resolve_asset(bad), None, "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn resolve_asset_rejects_symlinks_out_of_the_notes_dir() {
        let (tmp, store) = store();
        let outside = tmp.path().join("secret.png");
        fs::write(&outside, PNG).unwrap();
        let assets = store.dir().join("a.assets");
        fs::create_dir_all(&assets).unwrap();
        std::os::unix::fs::symlink(&outside, assets.join("link.png")).unwrap();
        std::os::unix::fs::symlink(tmp.path(), assets.join("dir")).unwrap();
        assert_eq!(store.resolve_asset("a.assets/link.png"), None);
        assert_eq!(store.resolve_asset("a.assets/dir/secret.png"), None);
        // A link that stays inside resolves to its target.
        fs::write(assets.join("x.png"), PNG).unwrap();
        std::os::unix::fs::symlink(assets.join("x.png"), assets.join("inside.png")).unwrap();
        assert_eq!(
            store.resolve_asset("a.assets/inside.png"),
            Some(assets.canonicalize().unwrap().join("x.png"))
        );
    }

    #[test]
    fn copy_assets_duplicates_the_folder() {
        let (_tmp, mut store) = store();
        let from = NoteId("20260101-000000".into());
        let to = NoteId("20260101-000001".into());
        store.copy_assets(&from, &to).unwrap();
        assert!(!store.assets_dir(&to).exists(), "nothing to copy");
        let rel = store.save_image(&from, PNG, "png").unwrap();
        store.copy_assets(&from, &to).unwrap();
        let copied = rel.replacen("20260101-000000.assets", "20260101-000001.assets", 1);
        assert_eq!(
            fs::read(store.resolve_asset(&copied).unwrap()).unwrap(),
            PNG
        );
        assert!(
            store.resolve_asset(&rel).unwrap().exists(),
            "the source stays"
        );
    }
}
