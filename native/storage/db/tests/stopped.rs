//! Real, temporary SQLCipher files and a synthetic key, with no OS key service.
use super::*;

#[test]
fn full_stop_is_atomic_and_survives_both_clean_and_interrupted_reopen() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let id = append(&mut db, SENTINEL);
    assert!(!table(&db.db, "full_stop").unwrap());
    let mut next = db.state.clone();
    next.settings.recording = Recording::Stopped;
    next.settings.mask = true;
    next.history.set_favorite(id, true).unwrap();
    next.history
        .set_group(id, Some("private-test-group".into()))
        .unwrap();
    let admitted = Cell::new(false);
    assert!(matches!(
        db.save(next.clone(), || !admitted.replace(true)),
        Err(Error::Cancelled)
    ));
    assert!(!table(&db.db, "full_stop").unwrap());
    assert_eq!(db.state.settings.recording, Recording::On);
    db.save(next, || true).unwrap();
    assert_eq!(
        db.db
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        3
    );
    assert_eq!(
        db.db
            .query_row("SELECT recording FROM profile", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    db.finish().unwrap();
    for dirty in [false, true] {
        let (db, interrupted) = Database::open(&tmp.file(), &key, ID, false).unwrap();
        assert_eq!(interrupted, dirty);
        assert_eq!(db.state.settings.recording, Recording::Stopped);
        let row = db.state.history.get(id).unwrap();
        assert!(row.favorite && row.group.as_deref() == Some("private-test-group"));
        assert_eq!(detail(&db, id).text, SENTINEL);
        assert!(db.state.settings.mask && db.state.settings.excluded == ["placeholder.editor"]);
        drop(db);
    }
    let (mut db, _) = Database::open(&tmp.file(), &key, ID, true).unwrap();
    assert_eq!(db.state.settings.recording, Recording::Stopped);
    let mut paused = db.state.clone();
    paused.settings.recording = Recording::Paused;
    db.save(paused, || true).unwrap();
    db.finish().unwrap();
    let (db, interrupted) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!interrupted && db.state.settings.recording == Recording::Paused);
    assert_eq!(detail(&db, id).text, SENTINEL);
    db.finish().unwrap();
    tmp.check_files();
}
