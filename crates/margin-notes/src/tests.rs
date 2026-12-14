use super::*;
use std::time::{Duration, UNIX_EPOCH};
use tempfile::TempDir;

fn store() -> (TempDir, Store) {
    let tmp = TempDir::new().unwrap();
    let store = Store::open(tmp.path().join("notes")).unwrap();
    (tmp, store)
}

fn id(s: &str) -> NoteId {
    NoteId(s.to_owned())
}

fn ids(store: &Store) -> Vec<String> {
    store.list().unwrap().into_iter().map(|m| m.id.0).collect()
}

fn titles(store: &Store) -> Vec<String> {
    store.list().unwrap().into_iter().map(|m| m.title).collect()
}

fn write(store: &Store, name: &str, text: &str) {
    fs::write(store.dir().join(name), text).unwrap();
}

fn stored_order(store: &Store) -> Vec<String> {
    serde_json::from_slice(&fs::read(store.dir().join(ORDER_FILE)).unwrap()).unwrap()
}

// ---- store: basics ------------------------------------------------------------------

#[test]
fn open_creates_nested_dir_and_lists_nothing() {
    let (_tmp, store) = store();
    assert!(store.dir().is_dir());
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn create_writes_file_with_timestamp_id() {
    let (_tmp, mut store) = store();
    let note = store.create(None, "# Hello").unwrap();
    assert!(stamp::parse_timestamp(&note.0).is_some(), "{note:?}");
    assert_eq!(
        fs::read_to_string(store.dir().join(format!("{}.md", note.0))).unwrap(),
        "# Hello"
    );
    assert_eq!(titles(&store), ["Hello"]);
}

#[test]
fn rapid_creates_get_distinct_ids() {
    let (_tmp, mut store) = store();
    let made: Vec<NoteId> = (0..4)
        .map(|i| store.create(None, &format!("n{i}")).unwrap())
        .collect();
    let mut unique = made.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 4);
    assert_eq!(
        ids(&store),
        made.iter().map(|i| i.0.clone()).collect::<Vec<_>>()
    );
}

#[test]
fn colliding_ids_get_numeric_suffixes() {
    let (_tmp, store) = store();
    let base = "20240101-120000";
    assert_eq!(store.unused_id(base, &[]).0, base);
    write(&store, "20240101-120000.md", "a");
    assert_eq!(store.unused_id(base, &[]).0, "20240101-120000-2");
    write(&store, "20240101-120000-2.md", "b");
    assert_eq!(store.unused_id(base, &[]).0, "20240101-120000-3");
}

#[test]
fn new_id_never_reuses_a_trashed_or_ordered_id() {
    let (_tmp, store) = store();
    fs::create_dir_all(store.dir().join(TRASH_DIR)).unwrap();
    fs::write(
        store.dir().join(TRASH_DIR).join("20240101-120000.md"),
        "old",
    )
    .unwrap();
    assert_eq!(
        store.unused_id("20240101-120000", &[]).0,
        "20240101-120000-2"
    );
    assert_eq!(
        store
            .unused_id("20240101-120000", &[id("20240101-120000-2")])
            .0,
        "20240101-120000-3"
    );
}

#[test]
fn create_appends_by_default() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    let b = store.create(None, "B").unwrap();
    assert_eq!(ids(&store), [a.0, b.0]);
}

#[test]
fn create_after_inserts_right_after() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    store.create(Some(&a), "C").unwrap();
    assert_eq!(titles(&store), ["A", "C", "B"]);
}

#[test]
fn create_after_unknown_id_appends() {
    let (_tmp, mut store) = store();
    store.create(None, "A").unwrap();
    store.create(Some(&id("nope")), "B").unwrap();
    assert_eq!(titles(&store), ["A", "B"]);
}

#[test]
fn order_persists_across_reopen() {
    let (tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    store.create(Some(&a), "C").unwrap();
    drop(store);
    let reopened = Store::open(tmp.path().join("notes")).unwrap();
    assert_eq!(titles(&reopened), ["A", "C", "B"]);
}

#[test]
fn order_file_is_a_json_array_of_ids() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    assert_eq!(stored_order(&store), [a.0]);
}

#[test]
fn load_returns_saved_text() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "first").unwrap();
    store.save(&a, "second\nline").unwrap();
    assert_eq!(store.load(&a).unwrap(), "second\nline");
}

#[test]
fn save_updates_title_and_keeps_id() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "Old").unwrap();
    store.save(&a, "## New title").unwrap();
    let list = store.list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, a);
    assert_eq!(list[0].title, "New title");
}

#[test]
fn load_missing_is_not_found() {
    let (_tmp, store) = store();
    assert_eq!(
        store.load(&id("20240101-000000")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn load_invalid_utf8_is_lossy() {
    let (_tmp, store) = store();
    fs::write(store.dir().join("bad.md"), b"ok \xff end").unwrap();
    assert_eq!(store.load(&id("bad")).unwrap(), "ok \u{fffd} end");
}

// ---- store: saving ---------------------------------------------------------------

#[test]
fn unchanged_save_does_not_touch_the_file() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "same").unwrap();
    let path = store.dir().join(format!("{}.md", a.0));
    let old = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(old)
        .unwrap();
    store.save(&a, "same").unwrap();
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), old);
    store.save(&a, "changed").unwrap();
    assert_ne!(fs::metadata(&path).unwrap().modified().unwrap(), old);
}

#[test]
fn save_replaces_by_rename_not_in_place() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "v1").unwrap();
    let path = store.dir().join(format!("{}.md", a.0));
    // A hard link keeps the old inode: an in-place truncate+write would change it too.
    let link = store.dir().join("old-link");
    fs::hard_link(&path, &link).unwrap();
    store.save(&a, "v2").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "v2");
    assert_eq!(fs::read_to_string(&link).unwrap(), "v1");
}

#[test]
fn save_leaves_no_temp_files() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "x").unwrap();
    for i in 0..5 {
        store.save(&a, &format!("x{i}")).unwrap();
    }
    let mut names: Vec<String> = fs::read_dir(store.dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, [ORDER_FILE.to_owned(), format!("{}.md", a.0)]);
}

#[test]
fn save_recreates_a_note_deleted_externally() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "keep me").unwrap();
    store.create(None, "B").unwrap();
    fs::remove_file(store.dir().join(format!("{}.md", a.0))).unwrap();
    store.save(&a, "keep me").unwrap();
    assert_eq!(titles(&store), ["keep me", "B"]);
}

#[test]
fn saving_an_unordered_file_pins_its_position() {
    let (_tmp, mut store) = store();
    store.create(None, "A").unwrap();
    write(&store, "external.md", "Ext");
    store.save(&id("external"), "Ext edited").unwrap();
    assert!(stored_order(&store).contains(&"external".to_owned()));
    assert_eq!(titles(&store), ["A", "Ext edited"]);
}

#[test]
fn invalid_ids_are_rejected() {
    let (_tmp, mut store) = store();
    for bad in ["", "../escape", "a/b", ".hidden", "a\\b"] {
        assert_eq!(
            store.save(&id(bad), "x").unwrap_err().kind(),
            io::ErrorKind::InvalidInput,
            "{bad:?}"
        );
        assert_eq!(
            store.load(&id(bad)).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

// ---- store: external changes -------------------------------------------------------

#[test]
fn external_file_is_appended_after_ordered_notes() {
    let (_tmp, mut store) = store();
    store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    write(&store, "from-finder.md", "# Finder note");
    assert_eq!(titles(&store), ["A", "B", "Finder note"]);
    assert_eq!(ids(&store)[2], "from-finder");
}

#[test]
fn unknown_files_are_sorted_by_creation_time() {
    let (_tmp, store) = store();
    write(&store, "20200101-000000.md", "newer");
    write(&store, "20190101-000000.md", "older");
    write(&store, "20190101-000000-2.md", "older twin");
    assert_eq!(titles(&store), ["older", "older twin", "newer"]);
}

#[test]
fn created_comes_from_the_id_timestamp() {
    let (_tmp, store) = store();
    write(&store, "20190101-000000.md", "x");
    let meta = &store.list().unwrap()[0];
    assert_eq!(
        meta.created,
        stamp::parse_timestamp("20190101-000000").unwrap()
    );
    assert!(meta.modified > meta.created);
}

#[test]
fn externally_deleted_file_is_dropped() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    fs::remove_file(store.dir().join(format!("{}.md", a.0))).unwrap();
    assert_eq!(titles(&store), ["B"]);
    // The next order write forgets it.
    store.create(None, "C").unwrap();
    assert!(!stored_order(&store).contains(&a.0));
}

#[cfg(unix)]
#[test]
fn unreadable_note_is_skipped_not_fatal() {
    use std::os::unix::fs::PermissionsExt;
    // Root reads a mode-000 file anyway.
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    let b = store.create(None, "B").unwrap();
    store.create(None, "C").unwrap();
    let path = store.dir().join(format!("{}.md", b.0));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let listed = titles(&store);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(listed, ["A", "C"]);
    assert_eq!(store.load(&a).unwrap(), "A");
}

#[test]
fn non_markdown_hidden_and_directories_are_ignored() {
    let (_tmp, store) = store();
    write(&store, "note.md", "yes");
    write(&store, "readme.txt", "no");
    write(&store, ".hidden.md", "no");
    write(&store, ".md", "no");
    write(&store, "image.md.png", "no");
    fs::create_dir(store.dir().join("folder.md")).unwrap();
    fs::create_dir(store.dir().join(TRASH_DIR)).unwrap();
    fs::write(store.dir().join(TRASH_DIR).join("trashed.md"), "no").unwrap();
    assert_eq!(ids(&store), ["note"]);
}

#[test]
fn corrupt_order_file_falls_back_to_creation_order() {
    let (_tmp, store) = store();
    write(&store, "20200101-000000.md", "B");
    write(&store, "20190101-000000.md", "A");
    write(&store, ORDER_FILE, "{not json");
    assert_eq!(titles(&store), ["A", "B"]);
}

#[test]
fn order_file_with_duplicates_and_stale_ids() {
    let (_tmp, store) = store();
    write(&store, "a.md", "A");
    write(&store, "b.md", "B");
    write(&store, ORDER_FILE, r#"["b", "gone", "b", "a"]"#);
    assert_eq!(ids(&store), ["b", "a"]);
}

// ---- store: delete / move ----------------------------------------------------------

#[test]
fn delete_moves_to_trash() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "bye").unwrap();
    store.create(None, "stay").unwrap();
    store.delete(&a).unwrap();
    assert_eq!(titles(&store), ["stay"]);
    let trashed = store.dir().join(TRASH_DIR).join(format!("{}.md", a.0));
    assert_eq!(fs::read_to_string(trashed).unwrap(), "bye");
    assert!(!stored_order(&store).contains(&a.0));
}

#[test]
fn trash_name_collisions_get_unique_names() {
    let (_tmp, mut store) = store();
    let trash = store.dir().join(TRASH_DIR);
    for round in 1..=3 {
        write(&store, "same.md", &format!("round {round}"));
        store.delete(&id("same")).unwrap();
    }
    assert_eq!(
        fs::read_to_string(trash.join("same.md")).unwrap(),
        "round 1"
    );
    assert_eq!(
        fs::read_to_string(trash.join("same-2.md")).unwrap(),
        "round 2"
    );
    assert_eq!(
        fs::read_to_string(trash.join("same-3.md")).unwrap(),
        "round 3"
    );
}

#[test]
fn delete_missing_is_not_found() {
    let (_tmp, mut store) = store();
    assert_eq!(
        store.delete(&id("ghost")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn move_note_reorders_and_persists() {
    let (tmp, mut store) = store();
    store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    let c = store.create(None, "C").unwrap();
    store.move_note(&c, 0).unwrap();
    assert_eq!(titles(&store), ["C", "A", "B"]);
    store.move_note(&c, 1).unwrap();
    assert_eq!(titles(&store), ["A", "C", "B"]);
    drop(store);
    assert_eq!(
        titles(&Store::open(tmp.path().join("notes")).unwrap()),
        ["A", "C", "B"]
    );
}

#[test]
fn move_note_past_end_clamps() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    store.move_note(&a, 99).unwrap();
    assert_eq!(titles(&store), ["B", "A"]);
}

#[test]
fn move_unknown_note_is_not_found() {
    let (_tmp, mut store) = store();
    store.create(None, "A").unwrap();
    assert_eq!(
        store.move_note(&id("ghost"), 0).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

// ---- store: pin and duplicate -------------------------------------------------------

fn pinned_flags(store: &Store) -> Vec<(String, bool)> {
    store
        .list()
        .unwrap()
        .into_iter()
        .map(|m| (m.title, m.pinned))
        .collect()
}

#[test]
fn pinning_moves_the_note_to_the_end_of_the_pinned_prefix() {
    let (_tmp, mut store) = store();
    store.create(None, "A").unwrap();
    let b = store.create(None, "B").unwrap();
    store.create(None, "C").unwrap();
    let d = store.create(None, "D").unwrap();
    store.set_pinned(&d, true).unwrap();
    store.set_pinned(&b, true).unwrap();
    assert_eq!(
        pinned_flags(&store),
        [
            ("D".into(), true),
            ("B".into(), true),
            ("A".into(), false),
            ("C".into(), false)
        ]
    );
    // The pinned ids are a prefix of the stored order itself.
    assert_eq!(stored_order(&store)[..2], [d.0, b.0]);
}

#[test]
fn new_notes_never_land_inside_the_pinned_prefix() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    let b = store.create(None, "B").unwrap();
    store.create(None, "C").unwrap();
    store.set_pinned(&a, true).unwrap();
    store.set_pinned(&b, true).unwrap();
    store.create(Some(&a), "N").unwrap();
    store.duplicate(&a).unwrap();
    assert_eq!(titles(&store), ["A", "B", "A", "N", "C"]);
}

#[test]
fn move_note_stays_within_its_group() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    let b = store.create(None, "B").unwrap();
    let c = store.create(None, "C").unwrap();
    store.set_pinned(&a, true).unwrap();
    store.set_pinned(&b, true).unwrap();
    store.move_note(&c, 0).unwrap();
    assert_eq!(titles(&store), ["A", "B", "C"]);
    store.move_note(&a, 99).unwrap();
    assert_eq!(titles(&store), ["B", "A", "C"]);
}

#[test]
fn pins_persist_and_unpin_restores_the_order() {
    let (tmp, mut store) = store();
    store.create(None, "A").unwrap();
    let b = store.create(None, "B").unwrap();
    store.set_pinned(&b, true).unwrap();
    store.set_pinned(&b, true).unwrap();
    let reopened = Store::open(tmp.path().join("notes")).unwrap();
    assert_eq!(titles(&reopened), ["B", "A"]);
    let stored: Vec<String> =
        serde_json::from_slice(&fs::read(store.dir().join(PINNED_FILE)).unwrap()).unwrap();
    assert_eq!(
        stored,
        std::slice::from_ref(&b.0),
        "pinning twice stores the id once"
    );

    // Unpinned: the top of the unpinned notes.
    store.set_pinned(&b, false).unwrap();
    assert_eq!(
        pinned_flags(&store),
        [("B".into(), false), ("A".into(), false)]
    );
}

#[test]
fn stale_pins_are_ignored_and_dropped_on_write() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    let b = store.create(None, "B").unwrap();
    fs::write(
        store.dir().join(PINNED_FILE),
        format!("[\"ghost\", \"{}\"]", b.0),
    )
    .unwrap();
    assert_eq!(titles(&store), ["B", "A"]);
    store.set_pinned(&a, true).unwrap();
    let stored: Vec<String> =
        serde_json::from_slice(&fs::read(store.dir().join(PINNED_FILE)).unwrap()).unwrap();
    assert_eq!(stored, [b.0, a.0]);
    assert_eq!(
        store.set_pinned(&id("ghost"), true).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn corrupt_pins_file_pins_nothing() {
    let (_tmp, mut store) = store();
    store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    write(&store, PINNED_FILE, "{oops");
    assert_eq!(
        pinned_flags(&store),
        [("A".into(), false), ("B".into(), false)]
    );
}

#[test]
fn duplicate_copies_the_text_right_after_the_source_unpinned() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "# A\nbody").unwrap();
    store.create(None, "B").unwrap();
    store.set_pinned(&a, true).unwrap();
    let copy = store.duplicate(&a).unwrap();
    assert_ne!(copy, a);
    assert_eq!(store.load(&copy).unwrap(), "# A\nbody");
    let order = stored_order(&store);
    let at = order.iter().position(|x| *x == a.0).unwrap();
    assert_eq!(order[at + 1], copy.0, "placed right after the source");
    let meta = store.list().unwrap();
    assert!(meta.iter().find(|m| m.id == a).unwrap().pinned);
    assert!(!meta.iter().find(|m| m.id == copy).unwrap().pinned);
}

#[test]
fn duplicate_points_image_links_at_its_own_assets() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "").unwrap();
    let text = format!(
        "# Pics {0}.assets/\n![](<{0}.assets/a.png>) and ![]({0}.assets/b.png) [x](other/{0}.assets/c)",
        a.0
    );
    store.save(&a, &text).unwrap();
    let copy = store.duplicate(&a).unwrap();
    assert_eq!(
        store.load(&copy).unwrap(),
        format!(
            "# Pics {0}.assets/\n![](<{1}.assets/a.png>) and ![]({1}.assets/b.png) [x](other/{0}.assets/c)",
            a.0, copy.0
        ),
        "only link targets that start with the assets dir are rewritten"
    );
    assert_eq!(store.load(&a).unwrap(), text, "the source is untouched");
}

#[test]
fn delete_moves_the_assets_dir_with_the_note() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    let trash = store.dir().join(TRASH_DIR);
    // A trashed note with this id already exists: both get the `-2` stem.
    fs::create_dir_all(&trash).unwrap();
    fs::write(trash.join(format!("{}.md", a.0)), "old").unwrap();
    let assets = store.dir().join(format!("{}.assets", a.0));
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("x.png"), "png").unwrap();
    store.delete(&a).unwrap();
    assert!(!assets.exists());
    assert_eq!(
        fs::read_to_string(trash.join(format!("{}-2.assets/x.png", a.0))).unwrap(),
        "png"
    );
    assert!(trash.join(format!("{}-2.md", a.0)).is_file());
}

#[cfg(unix)]
#[test]
fn delete_keeps_the_note_live_when_its_assets_cannot_move() {
    use std::os::unix::fs::PermissionsExt;
    // Root moves a read-only dir anyway.
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    let assets = store.dir().join(format!("{}.assets", a.0));
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("x.png"), "png").unwrap();
    // Moving a directory to another parent rewrites its `..`: it needs write access.
    fs::set_permissions(&assets, fs::Permissions::from_mode(0o555)).unwrap();
    let result = store.delete(&a);
    fs::set_permissions(&assets, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result.is_err());
    assert_eq!(store.load(&a).unwrap(), "A", "the note is still live");
    assert!(
        !store
            .dir()
            .join(TRASH_DIR)
            .join(format!("{}.md", a.0))
            .exists(),
        "and not also in the trash"
    );
    assert!(assets.join("x.png").is_file());
    assert_eq!(titles(&store), ["A", "B"]);
}

#[test]
fn delete_unpins_the_note_so_a_restored_copy_comes_back_unpinned() {
    let (_tmp, mut store) = store();
    let p = store.create(None, "P").unwrap();
    store.create(None, "A").unwrap();
    let r = store.create(None, "R").unwrap();
    store.set_pinned(&p, true).unwrap();
    store.set_pinned(&r, true).unwrap();
    store.delete(&r).unwrap();
    let stored: Vec<String> =
        serde_json::from_slice(&fs::read(store.dir().join(PINNED_FILE)).unwrap()).unwrap();
    assert_eq!(stored, std::slice::from_ref(&p.0));
    // Restored from the trash by hand: back as an ordinary note.
    fs::rename(
        store.dir().join(TRASH_DIR).join(format!("{}.md", r.0)),
        store.dir().join(format!("{}.md", r.0)),
    )
    .unwrap();
    assert_eq!(
        pinned_flags(&store),
        [("P".into(), true), ("A".into(), false), ("R".into(), false)]
    );
}

#[test]
fn pins_outside_the_stored_prefix_are_moved_back_to_the_front() {
    let (_tmp, mut store) = store();
    let p = store.create(None, "P").unwrap();
    let a = store.create(None, "A").unwrap();
    let b = store.create(None, "B").unwrap();
    let r = store.create(None, "R").unwrap();
    // Edited externally: R is pinned but stored last, after unpinned notes.
    fs::write(
        store.dir().join(PINNED_FILE),
        format!("[\"{}\", \"{}\"]", p.0, r.0),
    )
    .unwrap();
    let new = store.create(Some(&p), "N").unwrap();
    assert_eq!(titles(&store), ["P", "R", "N", "A", "B"]);
    assert_eq!(stored_order(&store), [p.0, r.0, new.0, a.0, b.0]);
}

#[test]
fn unreadable_pins_file_pins_nothing_and_blocks_nothing() {
    let (_tmp, mut store) = store();
    store.create(None, "A").unwrap();
    store.create(None, "B").unwrap();
    // Reading a directory fails with something other than NotFound.
    fs::create_dir(store.dir().join(PINNED_FILE)).unwrap();
    assert_eq!(
        pinned_flags(&store),
        [("A".into(), false), ("B".into(), false)]
    );
    store.create(None, "C").unwrap();
    assert_eq!(titles(&store), ["A", "B", "C"]);
}

#[test]
fn duplicate_unknown_note_is_not_found() {
    let (_tmp, mut store) = store();
    assert_eq!(
        store.duplicate(&id("ghost")).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn move_external_note_works() {
    let (_tmp, mut store) = store();
    store.create(None, "A").unwrap();
    write(&store, "ext.md", "E");
    store.move_note(&id("ext"), 0).unwrap();
    assert_eq!(titles(&store), ["E", "A"]);
}

#[test]
fn unicode_titles_round_trip() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "# Café ☕ 日本語 notes\nbody").unwrap();
    assert_eq!(titles(&store), ["Café ☕ 日本語 notes"]);
    assert_eq!(store.load(&a).unwrap(), "# Café ☕ 日本語 notes\nbody");
}

// ---- title_of -------------------------------------------------------------------------

#[test]
fn title_strips_block_and_inline_markers() {
    assert_eq!(title_of("## **Big** _plan_\nbody"), "Big plan");
    assert_eq!(title_of("- [x] `ship` it"), "ship it");
    assert_eq!(title_of("> [quote](http://x)"), "quote");
}

#[test]
fn title_skips_leading_blank_and_separator_lines() {
    assert_eq!(title_of("\n   \n---\n\tGroceries  \n"), "Groceries");
}

#[test]
fn title_skips_empty_list_items() {
    assert_eq!(title_of("- [ ] \n# Real"), "Real");
}

#[test]
fn title_of_fenced_note_is_first_code_line() {
    assert_eq!(title_of("```rust\nfn main() {}\n```"), "fn main() {}");
}

#[test]
fn untitled_when_empty() {
    assert_eq!(title_of(""), "Untitled");
    assert_eq!(title_of(" \n\t\n"), "Untitled");
    assert_eq!(title_of("#\u{20}\n---"), "Untitled");
}

#[test]
fn title_is_capped_at_80_chars() {
    let long = "é".repeat(100);
    assert_eq!(title_of(&long).chars().count(), 80);
    assert_eq!(
        title_of(&format!("{} tail", "a".repeat(79))),
        "a".repeat(79)
    );
}

#[test]
fn title_ignores_crlf() {
    assert_eq!(title_of("Hello\r\nworld"), "Hello");
}

// ---- search ----------------------------------------------------------------------------

fn items<'a>(pairs: &[(&'a str, &'a str)]) -> Vec<SearchItem<'a>> {
    pairs
        .iter()
        .map(|&(title, body)| SearchItem { title, body })
        .collect()
}

fn ranked(query: &str, pairs: &[(&str, &str)]) -> Vec<usize> {
    search(query, &items(pairs))
        .into_iter()
        .map(|h| h.index)
        .collect()
}

#[test]
fn empty_query_returns_all_in_order() {
    let list = [("b", ""), ("a", ""), ("c", "")];
    assert_eq!(ranked("", &list), [0, 1, 2]);
    assert_eq!(ranked("   ", &list), [0, 1, 2]);
    assert!(
        search("", &items(&list))
            .iter()
            .all(|h| h.snippet.is_none() && h.title_matches.is_empty())
    );
}

#[test]
fn non_matching_items_are_excluded() {
    assert_eq!(
        ranked("zzz", &[("apple", "pie"), ("banana", "split")]),
        Vec::<usize>::new()
    );
}

#[test]
fn search_is_case_insensitive() {
    assert_eq!(ranked("GROC", &[("other", ""), ("groceries", "")]), [1]);
    assert_eq!(ranked("über", &[("ÜBER notes", "")]), [0]);
}

#[test]
fn title_prefix_ranks_first() {
    assert_eq!(
        ranked(
            "gro",
            &[
                ("My groceries", ""),
                ("Grocery list", ""),
                ("go ride on", "")
            ]
        ),
        [1, 0, 2]
    );
}

#[test]
fn exact_query_prefix_beats_fuzzy_word_starts() {
    assert_eq!(ranked("ab", &[("a big cat", ""), ("abacus", "")]), [1, 0]);
}

#[test]
fn title_match_beats_body_match() {
    assert_eq!(
        ranked("rent", &[("Notes", "pay the rent today"), ("Rent", "")]),
        [1, 0]
    );
}

#[test]
fn contiguous_beats_scattered() {
    assert_eq!(ranked("abc", &[("a xx b xx c", ""), ("xabcx", "")]), [1, 0]);
}

#[test]
fn word_start_beats_mid_word() {
    assert_eq!(
        ranked("log", &[("Blog ideas", ""), ("Daily log", "")]),
        [1, 0]
    );
}

#[test]
fn camel_case_humps_are_word_starts() {
    assert_eq!(ranked("ms", &[("homes", ""), ("MySql", "")]), [1, 0]);
}

#[test]
fn ties_keep_input_order() {
    assert_eq!(
        ranked("note", &[("note", ""), ("note", ""), ("note", "")]),
        [0, 1, 2]
    );
}

#[test]
fn title_matches_are_char_indices() {
    let hits = search("not", &items(&[("Über notes", "")]));
    assert_eq!(hits[0].title_matches, [5, 6, 7]);
    assert_eq!(hits[0].snippet, None);
}

#[test]
fn fuzzy_title_matches_pick_best_alignment() {
    // Greedy leftmost matching would highlight chars 0, 2, 4; the whole word `abc` is better.
    let hits = search("abc", &items(&[("a_bxc abc", "")]));
    assert_eq!(hits[0].title_matches, [6, 7, 8]);
}

#[test]
fn deleted_externally_then_created_never_reuses_the_id() {
    let (_tmp, mut store) = store();
    let a = store.create(None, "A").unwrap();
    fs::remove_file(store.dir().join(format!("{}.md", a.0))).unwrap();
    let b = store.create(None, "B").unwrap();
    assert_ne!(a, b);
}

#[test]
fn body_only_match_has_snippet_around_match() {
    let hits = search(
        "invoice",
        &items(&[("Work", "line one\nsend the invoice to Bob\nline three")]),
    );
    assert_eq!(hits.len(), 1);
    assert!(hits[0].title_matches.is_empty());
    assert_eq!(hits[0].snippet.as_deref(), Some("send the invoice to Bob"));
}

#[test]
fn snippet_is_single_line_and_bounded() {
    let body = format!("{} needle {}", "x".repeat(200), "y".repeat(200));
    let hits = search("needle", &items(&[("t", &body)]));
    let snippet = hits[0].snippet.clone().unwrap();
    assert!(snippet.contains("needle"));
    assert!(snippet.starts_with('…') && snippet.ends_with('…'));
    assert!(snippet.chars().count() <= 62, "{snippet}");
    assert!(!snippet.contains('\n'));
}

#[test]
fn snippet_near_line_end_keeps_context_before() {
    let body = format!("{} needle", "x".repeat(100));
    let snippet = search("needle", &items(&[("t", &body)]))[0]
        .snippet
        .clone()
        .unwrap();
    assert!(snippet.ends_with("needle"));
    assert_eq!(snippet.chars().count(), 61);
}

#[test]
fn snippet_with_unicode_body() {
    let hits = search("café", &items(&[("t", "日本語 then café au lait")]));
    assert_eq!(hits[0].snippet.as_deref(), Some("日本語 then café au lait"));
}

#[test]
fn multi_term_query_requires_all_terms_in_any_order() {
    let list = [("buy milk", ""), ("milk shake", ""), ("buy bread", "")];
    assert_eq!(ranked("milk buy", &list), [0]);
}

#[test]
fn terms_can_split_between_title_and_body() {
    let hits = search(
        "trip paris",
        &items(&[("Trip plan", "flights to Paris on Friday")]),
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title_matches, [0, 1, 2, 3]);
    assert_eq!(
        hits[0].snippet.as_deref(),
        Some("flights to Paris on Friday")
    );
}

#[test]
fn compact_fuzzy_body_match_within_a_line() {
    assert_eq!(ranked("mtg", &[("x", "team meeting at 3")]), [0]);
}

#[test]
fn scattered_body_letters_do_not_match() {
    let body = "maybe\nthe\ngarden needs water after the long hot summer";
    assert_eq!(ranked("mtg", &[("x", body)]), Vec::<usize>::new());
}

#[test]
fn body_substring_beats_scattered_title() {
    assert_eq!(
        ranked(
            "rent",
            &[("Recipes for dinner tonight", ""), ("x", "the rent")]
        ),
        [1, 0]
    );
}

#[test]
fn search_is_fast_for_a_thousand_large_notes() {
    let filler = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor\n";
    let bodies: Vec<String> = (0..1000)
        .map(|i| {
            let mut body = filler.repeat(5000 / filler.len());
            if i % 100 == 0 {
                body.push_str("the quarterly budget review");
            }
            body
        })
        .collect();
    let titles: Vec<String> = (0..1000).map(|i| format!("Note number {i}")).collect();
    let list: Vec<SearchItem<'_>> = titles
        .iter()
        .zip(&bodies)
        .map(|(title, body)| SearchItem { title, body })
        .collect();
    let started = std::time::Instant::now();
    let hits = search("budget", &list);
    let elapsed = started.elapsed();
    assert_eq!(hits.len(), 10);
    // Coarse bound that holds in unoptimized test builds.
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
}
