use super::*;
use crate::{
    model::now_ms,
    rules::{
        Pin, Spec,
        book::{self, Book, Change},
    },
    template::catalog::{self, Catalog},
};

fn legacy(file: &Path, key: &[u8; 32], version: i64) {
    let mut db = connect(Some(file), true, key).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute_batch(BASE_SCHEMA).unwrap();
    tx.execute("INSERT INTO profile VALUES(1,?1,41,1,0,'B',0,0)", [ID])
        .unwrap();
    tx.execute("INSERT INTO exclusions VALUES(0,'placeholder.editor')", [])
        .unwrap();
    tx.execute(
        "INSERT INTO content VALUES(1,?1,'<b>demo</b>',0)",
        [SENTINEL],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO events VALUES(39,?1,1,'example-source-app',1,1,'private-test-group')",
        [sql(now_ms()).unwrap()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO events VALUES(40,?1,0,'',1,0,NULL)",
        [sql(now_ms()).unwrap()],
    )
    .unwrap();
    if version == 2 {
        let payload = crate::picture::fixture();
        let picture = payload.image.unwrap();
        tx.execute_batch("CREATE TABLE pictures(content_id INTEGER PRIMARY KEY REFERENCES content(id) ON DELETE CASCADE,format INTEGER NOT NULL,encoded BLOB NOT NULL);
            CREATE TABLE image_capture(id INTEGER PRIMARY KEY,enabled INTEGER);
            CREATE TABLE manual_entries(event_id INTEGER PRIMARY KEY REFERENCES events(id) ON DELETE CASCADE);
            INSERT INTO image_capture VALUES(1,1);
            INSERT INTO content VALUES(38,'synthetic manual',NULL,0);
            INSERT INTO content VALUES (41,'',NULL,0);
            PRAGMA user_version=2;").unwrap();
        tx.execute(
            "INSERT INTO pictures VALUES(41,?1,?2)",
            params![picture.kind as u8, picture.bytes.as_ref()],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO events VALUES(41,?1,0,'',41,0,NULL)",
            [sql(now_ms()).unwrap()],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO events VALUES(38,?1,0,'',38,0,NULL)",
            [sql(now_ms()).unwrap()],
        )
        .unwrap();
        tx.execute("INSERT INTO manual_entries VALUES(38)", [])
            .unwrap();
        let mut templates = Catalog::default();
        templates
            .apply(catalog::Change::Create {
                name: "local".into(),
                body: "{{标题}}".into(),
            })
            .unwrap();
        catalog::save(&tx, &Catalog::default(), &templates).unwrap();
        let mut rules = Book::default();
        rules
            .apply(
                0,
                Change::Draft {
                    id: None,
                    spec: Spec::default(),
                },
            )
            .unwrap();
        rules.apply(1, Change::Publish(1)).unwrap();
        book::save(&tx, &Book::default(), &rules).unwrap();
        tx.execute_batch("CREATE TABLE applied_rules(event_id INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE, ordinal INTEGER NOT NULL, rule_id INTEGER NOT NULL, revision INTEGER NOT NULL, PRIMARY KEY(event_id,ordinal)) WITHOUT ROWID;
            INSERT INTO applied_rules VALUES(39,0,1,1);").unwrap();
    }
    tx.commit().unwrap();
    db.close().unwrap();
}

fn version(db: &Connection) -> i64 {
    db.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn upgrades_legacy_databases_preserving_content_order_stars_and_versions() {
    preflight().unwrap();
    for previous in [1, 2] {
        let tmp = Fixture::new();
        let file = tmp.file();
        let key = random().unwrap();
        legacy(&file, &key, previous);
        let (mut db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
        assert!(!interrupted);
        assert_eq!(version(&db.db), 3);
        assert_eq!(db.state.history.newest(), 41);
        assert_eq!(db.state.settings.recording, Recording::On);
        assert_eq!(db.state.settings.excluded, ["placeholder.editor"]);
        let first = db.state.history.get(39).unwrap();
        let peer = db.state.history.get(40).unwrap();
        assert!(first.favorite && !peer.favorite);
        assert_eq!(first.committed, 39);
        assert_eq!(peer.committed, 40);
        assert_eq!(first.group.as_deref(), Some("private-test-group"));
        assert_eq!(first.data.text, SENTINEL);
        assert_eq!(first.data.html.as_deref(), Some("<b>demo</b>"));
        assert!(Arc::ptr_eq(&first.data, &peer.data));
        if previous == 2 {
            assert_eq!(db.state.history.get(38).unwrap().origin, Origin::Manual);
            assert_eq!(first.applied, [Pin { id: 1, revision: 1 }]);
            assert!(db.state.rules.pinned(first.applied[0]).is_some());
            assert_eq!(db.state.templates.current()[0].body, "{{标题}}");
            assert!(db.state.settings.images);
            assert!(db.state.history.get(41).unwrap().data.as_ref() == &crate::picture::fixture());
        }
        assert_eq!(append(&mut db, SENTINEL), 42);
        db.finish().unwrap();
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
        tmp.check_files();
    }
}

fn seal(file: &Path, key: &[u8; 32]) -> Connection {
    let db = connect(Some(file), false, key).unwrap();
    recovery::Recovery::inspect(file)
        .unwrap()
        .prepare(&db, version(&db), 41, key, ID)
        .unwrap();
    db
}

#[test]
fn interrupted_upgrade_rechecks_sealed_copy_before_and_after_commit() {
    for committed in [false, true] {
        let tmp = Fixture::new();
        let file = tmp.file();
        let key = random().unwrap();
        legacy(&file, &key, 2);
        let mut legacy = seal(&file, &key);
        tmp.check_files();
        let tx = legacy.transaction().unwrap();
        tx.execute_batch(SCHEMA_V3).unwrap();
        if committed {
            tx.commit().unwrap();
        } else {
            tx.rollback().unwrap();
        }
        assert_eq!(version(&legacy), if committed { 3 } else { 2 });
        legacy.close().unwrap();
        let (db, abnormal) = Database::open(&file, &key, ID, true).unwrap();
        assert!(abnormal);
        assert_eq!(db.state.settings.recording, Recording::Paused);
        assert_eq!(
            db.state.history.get(39).unwrap().group.as_deref(),
            Some("private-test-group")
        );
        assert_eq!(db.state.history.get(40).unwrap().data.text, SENTINEL);
        assert_eq!(version(&db.db), 3);
        db.finish().unwrap();
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
        tmp.check_files();
    }
}

#[test]
fn abrupt_exit_with_a_hot_rollback_journal_recovers_a_whole_paused_library() {
    use std::{
        env,
        io::{Read, Write},
        process::{self, Command, Stdio},
    };
    const CHILD: &str = "CLIPLOOM_DB_TEST_INTERRUPT";
    if env::var_os(CHILD).is_some() {
        // The parent supplies only an ephemeral fixture key on a private pipe.
        // No profile discovery, key store, in-process rollback or clean close.
        let mut key = zeroize::Zeroizing::new([0u8; 32]);
        std::io::stdin().read_exact(key.as_mut()).unwrap();
        let file = env::current_dir().unwrap().join("history.db");
        let mut db = seal(&file, &key);
        let tx = db.transaction().unwrap();
        tx.execute_batch(SCHEMA_V3).unwrap();
        tx.execute("DELETE FROM events", []).unwrap();
        tx.cache_flush().unwrap();
        process::exit(75);
    }
    let tmp = Fixture::new();
    let file = tmp.file();
    let key = random().unwrap();
    legacy(&file, &key, 2);
    let mut child = Command::new(env::current_exe().unwrap())
        .args(["--exact", "storage::db::tests::migration::abrupt_exit_with_a_hot_rollback_journal_recovers_a_whole_paused_library"])
        .env(CHILD, "1")
        .current_dir(&tmp.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(key.as_ref()).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(75));
    assert!(file.with_extension("db-journal").metadata().unwrap().len() > 512);
    assert!(recovery_available(&file).unwrap());
    tmp.check_files();
    let (db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
    assert!(interrupted && db.state.settings.recording == Recording::Paused);
    assert_eq!(db.state.history.len(), 4);
    assert_eq!(db.state.history.get(39).unwrap().data.text, SENTINEL);
    assert!(db.state.history.get(41).unwrap().data.as_ref() == &crate::picture::fixture());
    db.finish().unwrap();
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
}

#[test]
fn incomplete_copy_cannot_be_published_and_a_retry_stays_paused() {
    let tmp = Fixture::new();
    let file = tmp.file();
    let key = random().unwrap();
    legacy(&file, &key, 1);
    let mut db = connect(Some(&file), false, &key).unwrap();
    // SQLITE_LOCKED during the actual backup, without faking the result.
    let tx = db.transaction().unwrap();
    tx.execute("DELETE FROM events", []).unwrap();
    let migration = recovery::Recovery::inspect(&file).unwrap();
    assert!(migration.prepare(&tx, 1, 41, &key, ID).is_err());
    tx.rollback().unwrap();
    db.close().unwrap();
    assert!(!recovery_available(&file).unwrap());
    assert!(file.with_extension("v3-pending").exists());
    tmp.check_files();
    let (db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
    assert!(interrupted && db.state.settings.recording == Recording::Paused);
    assert_eq!(db.state.history.len(), 2);
    db.finish().unwrap();
    assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
}

#[test]
fn only_a_verified_sealed_copy_can_recover_a_missing_main_file() {
    let tmp = Fixture::new();
    let file = tmp.file();
    let saved = file.with_extension("v3-recovery");
    let key = random().unwrap();
    legacy(&file, &key, 1);
    seal(&file, &key).close().unwrap();
    fs::remove_file(&file).unwrap();
    let copy = fs::read(&saved).unwrap();
    assert!(Database::open(&file, &random().unwrap(), ID, false).is_err());
    assert!(Database::open(&file, &key, "not-this-profile", false).is_err());
    assert!(!file.exists() && fs::read(&saved).unwrap() == copy);
    let (db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
    assert!(interrupted && db.state.settings.recording == Recording::Paused);
    assert_eq!(db.state.history.get(39).unwrap().data.text, SENTINEL);
    db.finish().unwrap();
    assert!(file.exists() && !saved.exists());
    tmp.check_files();
}

#[test]
fn other_versions_stale_backups_and_invalid_primaries_are_never_overwritten() {
    let tmp = Fixture::new();
    let file = tmp.file();
    let saved = file.with_extension("v3-recovery");
    let key = random().unwrap();
    legacy(&file, &key, 1);
    let db = seal(&file, &key);
    db.execute("UPDATE profile SET serial=42", []).unwrap();
    db.close().unwrap();
    let copy = fs::read(&saved).unwrap();
    let main = fs::read(&file).unwrap();
    assert!(matches!(
        Database::open(&file, &key, ID, false),
        Err(Error::Recovery)
    ));
    assert!(fs::read(&file).unwrap() == main && fs::read(&saved).unwrap() == copy);
    let db = connect(Some(&file), false, &key).unwrap();
    db.execute_batch("PRAGMA user_version=4").unwrap();
    db.close().unwrap();
    let newer = fs::read(&file).unwrap();
    assert!(matches!(
        Database::open(&file, &key, ID, false),
        Err(Error::Version)
    ));
    assert!(fs::read(&file).unwrap() == newer && fs::read(&saved).unwrap() == copy);
    fs::write(&file, b"incomplete synthetic main").unwrap();
    assert!(Database::open(&file, &key, ID, false).is_err());
    assert!(fs::read(&file).unwrap() == b"incomplete synthetic main");
    assert!(fs::read(&saved).unwrap() == copy);
}

#[test]
fn observation_and_commit_order_survive_out_of_order_inserts() {
    use crate::model::RecordStamp;
    let tmp = Fixture::new();
    let file = tmp.file();
    let key = random().unwrap();
    let mut db = Database::create(Some(&file), &key, ID, settings()).unwrap();
    let first = RecordStamp::new(1);
    for (stamp, data) in [
        (RecordStamp::new(2), Payload::plain("later")),
        (first, crate::picture::fixture()),
    ] {
        let mut state = db.state.clone();
        state.settings.images = true;
        state
            .history
            .record_at(stamp, data, Origin::Unknown, false, vec![])
            .unwrap();
        db.save(state, || true).unwrap();
    }
    db.finish().unwrap();
    let (mut db, abnormal) = Database::open(&file, &key, ID, false).unwrap();
    assert!(!abnormal);
    let rows = db.state.history.snapshot();
    assert_eq!(
        rows.iter().map(|r| (r.id, r.committed)).collect::<Vec<_>>(),
        [(2, 1), (1, 2)]
    );
    assert_eq!(append(&mut db, "next"), 3);
    assert_eq!(db.state.history.get(3).unwrap().committed, 3);
    assert!(
        db.db
            .execute("UPDATE event_meta SET committed=1 WHERE event_id=3", [])
            .is_err()
    );
    db.db
        .execute("UPDATE event_meta SET committed=4 WHERE event_id=3", [])
        .unwrap();
    db.finish().unwrap();
    assert!(matches!(
        Database::open(&file, &key, ID, false),
        Err(Error::Invalid)
    ));
}

#[test]
fn group_membership_survives_unstarring_without_defeating_expiry_or_clear() {
    use crate::model::RETENTION_MS;
    let tmp = Fixture::new();
    let file = tmp.file();
    let key = random().unwrap();
    let mut db = Database::create(Some(&file), &key, ID, settings()).unwrap();
    let expired = append(&mut db, "old");
    let ordinary = append(&mut db, "new");
    let saved = append(&mut db, "star");
    let mut state = db.state.clone();
    for id in [expired, ordinary, saved] {
        state
            .history
            .set_group(id, Some("private-test-group".into()))
            .unwrap();
    }
    state.history.set_favorite(saved, true).unwrap();
    state.history.set_favorite(ordinary, true).unwrap();
    db.save(state, || true).unwrap();
    let mut state = db.state.clone();
    state.history.set_favorite(ordinary, false).unwrap();
    db.save(state, || true).unwrap();
    db.db
        .execute(
            "UPDATE events SET created=?1 WHERE id!=?2",
            params![
                sql(now_ms() - RETENTION_MS - 1).unwrap(),
                sql(ordinary).unwrap()
            ],
        )
        .unwrap();
    db.finish().unwrap();
    let (mut db, _) = Database::open(&file, &key, ID, false).unwrap();
    assert!(db.state.history.get(expired).is_none());
    let row = db.state.history.get(ordinary).unwrap();
    assert!(!row.favorite && row.group.as_deref() == Some("private-test-group"));
    let mut state = db.state.clone();
    state.history.clear_unstarred();
    db.save(state, || true).unwrap();
    assert_eq!(
        db.db
            .query_row("SELECT count(*) FROM event_meta", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    db.finish().unwrap();
    let (db, _) = Database::open(&file, &key, ID, false).unwrap();
    assert_eq!(db.state.history.len(), 1);
    assert!(db.state.history.get(saved).unwrap().favorite);
    tmp.check_files();
}

#[test]
fn moving_an_unstarred_event_then_expiring_its_group_preserves_the_shared_body() {
    use crate::{model::RETENTION_MS, storage::Edit};

    const BODY: &str = "周会纪要 · 周三复核安装指南";
    let tmp = Fixture::new();
    let file = tmp.file();
    let key = random().unwrap();
    let mut db = Database::create(Some(&file), &key, ID, settings()).unwrap();
    // The older event owns the original content ID. Its expiration must
    // remove the last member of its group without deleting the newer copy.
    let older = append(&mut db, BODY);
    let kept = append(&mut db, BODY);
    let edit = |db: &mut Database, change: Edit| {
        let mut next = db.state.clone();
        change.apply(&mut next).unwrap();
        db.save(next, || true).unwrap();
    };
    let counts = |db: &Database| -> (i64, i64, i64) {
        db.db
            .query_row(
                "SELECT (SELECT count(*) FROM events), (SELECT count(*) FROM event_meta),
                        (SELECT count(*) FROM content)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    };
    for id in [older, kept] {
        edit(&mut db, Edit::Favorite(id, true));
        edit(&mut db, Edit::Group(id, Some("周会".into())));
    }
    edit(&mut db, Edit::Favorite(older, false));
    assert_eq!(
        db.state.history.get(older).unwrap().group.as_deref(),
        Some("周会")
    );
    edit(&mut db, Edit::Group(older, Some("临时资料".into())));
    edit(
        &mut db,
        Edit::ChangeGroup("周会".into(), Some("项目跟进".into())),
    );
    db.finish().unwrap();

    let (db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
    assert!(!interrupted);
    assert_eq!(counts(&db), (2, 2, 1));
    let a = db.state.history.get(older).unwrap();
    let b = db.state.history.get(kept).unwrap();
    assert!(!a.favorite && a.group.as_deref() == Some("临时资料"));
    assert!(b.favorite && b.group.as_deref() == Some("项目跟进"));
    assert!(Arc::ptr_eq(&a.data, &b.data) && a.data.text == BODY);
    assert_eq!(
        db.db
            .execute(
                "UPDATE events SET created=?1 WHERE id=?2",
                params![
                    sql(now_ms() - RETENTION_MS - 1).unwrap(),
                    sql(older).unwrap()
                ],
            )
            .unwrap(),
        1
    );
    db.finish().unwrap();

    let (mut db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
    assert!(!interrupted);
    assert_eq!(counts(&db), (1, 1, 1));
    assert!(db.state.history.get(older).is_none());
    let b = db.state.history.get(kept).unwrap();
    assert!(b.favorite && b.group.as_deref() == Some("项目跟进"));
    assert_eq!(b.data.text, BODY);
    assert_eq!(b.data.html.as_deref(), Some("<b>demo</b>"));
    edit(&mut db, Edit::Delete(kept));
    assert_eq!(counts(&db), (0, 0, 0));
    db.finish().unwrap();
    tmp.check_files();
}

#[test]
fn failure_to_write_the_clean_marker_reaches_the_owner_and_forces_pause() {
    use crate::storage::Worker;
    let tmp = Fixture::new();
    let file = tmp.file();
    let key = random().unwrap();
    let db = Database::create(Some(&file), &key, ID, settings()).unwrap();
    db.db.execute_batch("PRAGMA query_only=ON").unwrap();
    let mut worker = Worker::new(None);
    worker.database = Some(db);
    assert!(matches!(worker.finish(), Err(Error::Io)));
    let (db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
    assert!(interrupted && db.state.settings.recording == Recording::Paused);
}
