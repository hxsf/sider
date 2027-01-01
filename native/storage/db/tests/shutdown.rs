//! A private SQLCipher file, a real owner and an intentionally unconsumed
//! result queue. The subprocess never discovers a profile or requests OS keys.
use super::*;
use crate::{
    model::{Epoch, RecordStamp},
    platform::Fault,
    rules::{
        Spec,
        book::{Book, Change},
    },
    storage::{Command, Edit, Port, Worker},
};
use std::{
    io::{Read as _, Write as _},
    process::{self, Stdio},
    sync::mpsc,
    thread,
};

fn owner(db: Database) -> (Port, mpsc::Receiver<()>) {
    let mut worker = Worker::new(None);
    worker.database = Some(db);
    let (wake, notice) = mpsc::channel();
    let lib = worker
        .spawn(crate::wake::Wake::new(move || {
            let _ = wake.send(());
        }))
        .unwrap();
    (lib, notice)
}

#[test]
fn terminal_receipt_tracks_the_actual_clean_marker_and_releases_the_file() {
    for readonly in [true, false] {
        let tmp = Fixture::new();
        let key = random().unwrap();
        let db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
        if readonly {
            db.db.execute_batch("PRAGMA query_only=ON").unwrap();
        }
        let (mut lib, _notice) = owner(db);
        assert!(lib.take_close().is_none());
        lib.close();
        lib.close();
        let finished = lib.take_close().expect("one terminal receiver");
        assert!(lib.take_close().is_none());
        let outcome = finished
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(
            outcome,
            if readonly {
                Err(crate::storage::Error::Io)
            } else {
                Ok(())
            }
        );
        // Reopen before dropping the port. A warning never clears the
        // interruption flag or tells the next owner to resume automatically.
        let (db, interrupted) = Database::open(&tmp.file(), &key, ID, false).unwrap();
        assert_eq!(interrupted, readonly);
        assert_eq!(
            db.state.settings.recording,
            if readonly {
                Recording::Paused
            } else {
                Recording::On
            }
        );
        db.finish().unwrap();
    }
}

#[test]
fn a_pause_before_shutdown_applies_to_the_committed_unread_profile() {
    for (before, stop, lock, expected) in [
        (Recording::On, false, false, Recording::Paused),
        (Recording::On, false, true, Recording::Paused),
        (Recording::Paused, false, false, Recording::Paused),
        (Recording::Stopped, false, true, Recording::Stopped),
        (Recording::On, true, false, Recording::Stopped),
    ] {
        let tmp = Fixture::new();
        let key = random().unwrap();
        let mut initial = settings();
        initial.recording = before;
        initial.strict = true;
        let mut db = Database::create(Some(&tmp.file()), &key, ID, initial.clone()).unwrap();
        let id = append(&mut db, SENTINEL);
        let (mut lib, notice) = owner(db);
        lib.submit(Command::Discover).unwrap();
        notice.recv_timeout(Duration::from_secs(6)).unwrap();
        assert!(lib.pending());
        lib.submit(Command::Edit(Edit::PauseIfRecording)).unwrap();
        if stop {
            lib.submit(Command::Edit(Edit::StopAll)).unwrap();
        }
        if lock {
            lib.submit(Command::Lock).unwrap();
        }
        lib.close();
        drop(lib);
        // Unlock in the same run deliberately ignores the interrupted marker.
        // A missing pause cannot be masked by abnormal-start fallback.
        let (db, dirty) = Database::open(&tmp.file(), &key, ID, lock).unwrap();
        initial.recording = expected;
        assert!(!dirty && db.state.settings == initial);
        assert_eq!(db.state.history.len(), 1);
        assert_eq!(detail(&db, id).text, SENTINEL);
        db.finish().unwrap();
        tmp.check_files();
    }
}

#[test]
fn boundary_controls_cannot_create_a_missing_library() {
    use crate::storage::Response;
    let mut worker = Worker::new(None);
    assert!(matches!(
        worker.execute(Command::Discover),
        Ok(Response::Inactive { .. })
    ));
    for edit in [Edit::PauseIfRecording, Edit::StopAll] {
        assert!(matches!(
            worker.execute(Command::Edit(edit)),
            Ok(Response::NoChange)
        ));
        assert!(worker.database.is_none());
    }
}

fn published(mut book: Book) -> Book {
    book.apply(book.revision, Change::Publish(1)).unwrap();
    book
}

#[test]
fn t32_sample_revoked_at_final_permission_rolls_back_on_disk_and_cannot_be_reused() {
    use crate::storage::RuleReview;
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let mut draft = Book::default();
    draft
        .apply(
            0,
            Change::Draft {
                id: None,
                spec: Spec::default(),
            },
        )
        .unwrap();
    let mut state = db.state.clone();
    state.rules = Arc::new(draft.clone());
    db.save(state.clone(), || true).unwrap();
    state.rules = Arc::new(published(draft.clone()));
    let review = RuleReview::default();
    let calls = Cell::new(0);
    let permit = || {
        calls.set(calls.get() + 1);
        if calls.get() == 2 {
            // The new rule row has already been staged inside the transaction.
            assert!(review.withdraw());
        }
        true
    };
    assert_eq!(
        db.save_reviewed(state.clone(), permit, Some(&review)),
        Err(Error::Cancelled)
    );
    assert_eq!(calls.get(), 2);
    db.finish().unwrap();
    let (mut db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty && *db.state.rules == draft);
    assert_eq!(
        db.save_reviewed(state.clone(), || true, Some(&review)),
        Err(Error::Cancelled)
    );
    let fresh = RuleReview::default();
    db.save_reviewed(state.clone(), || true, Some(&fresh))
        .unwrap();
    assert!(!fresh.withdraw());
    db.finish().unwrap();
    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty && db.state.rules == state.rules);
    db.finish().unwrap();
    tmp.check_files();
}

#[test]
fn t34_exit_after_rule_commit_before_the_coordinator_can_switch_plans() {
    const CHILD: &str = "CLIPLOOM_TEST_EXIT_AFTER_RULE_COMMIT";
    const READY: &str = "reply-queued";
    const TEST: &str = "storage::db::tests::shutdown::t34_exit_after_rule_commit_before_the_coordinator_can_switch_plans";
    if std::env::var_os(CHILD).is_some() {
        let dir = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert!(dir.parent() == Some(std::env::temp_dir().canonicalize().unwrap().as_path()));
        assert!(
            dir.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix("cliploom-m1-"))
                .is_some_and(
                    |suffix| suffix.len() == 16 && suffix.bytes().all(|c| c.is_ascii_hexdigit())
                )
        );
        let mut key = zeroize::Zeroizing::new([0u8; 32]);
        std::io::stdin().read_exact(key.as_mut()).unwrap();
        let file = dir.join("history.db");
        let (db, dirty) = Database::open(&file, &key, ID, false).unwrap();
        assert!(!dirty && db.state.settings.recording == Recording::On);
        let old = db.state.rules.clone();
        let next = Arc::new(published((*old).clone()));
        let (mut lib, notice) = owner(db);
        lib.submit(Command::Edit(Edit::Rules {
            base: old.revision,
            next,
            lease: Epoch::default().lease(),
            review: Some(Default::default()),
        }))
        .unwrap();
        // The owner wakes only after queuing its reply. Do not take that
        // reply, install the new plan, or enqueue a normal Finish.
        notice.recv_timeout(Duration::from_secs(6)).unwrap();
        assert!(lib.pending() && old.record(1).unwrap().published().is_none());
        assert_eq!(lib.committed_inserts(), 0);
        // Only this test's parent can observe the empty marker. Keep the
        // live owner and its unconsumed receipt until the parent kills us.
        drop(fs::File::create_new(dir.join(READY)).unwrap());
        thread::sleep(Duration::from_secs(30));
        panic!("rule commit child was not terminated");
    }
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let id = append(&mut db, SENTINEL);
    let mut state = db.state.clone();
    let mut draft = Book::default();
    draft
        .apply(
            0,
            Change::Draft {
                id: None,
                spec: Spec::default(),
            },
        )
        .unwrap();
    state.rules = Arc::new(draft.clone());
    db.save(state, || true).unwrap();
    db.finish().unwrap();

    let mut child = process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST])
        .current_dir(&tmp.0)
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(key.as_ref()).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("rule commit child exited before forced shutdown: {status}");
        }
        if tmp.0.join(READY).exists() {
            child.kill().unwrap();
            assert!(!child.wait().unwrap().success());
            break;
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            panic!("rule commit child timed out");
        }
        thread::sleep(Duration::from_millis(10));
    }
    tmp.check_files();

    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(dirty && db.state.settings.recording == Recording::Paused);
    let next = Arc::new(published(draft.clone()));
    assert!(db.state.rules == next && db.state.rules.record(1).unwrap().enabled);
    assert_eq!(db.state.history.len(), 1);
    assert_eq!(detail(&db, id).text, SENTINEL);

    // A stale publication cannot even be applied with a fresh lease, and an
    // old capture must not land while automatic recording is still paused.
    let mut worker = Worker::new(None);
    worker.database = Some(db);
    let lease = Epoch::default().lease();
    assert!(matches!(
        worker.execute(Command::Edit(Edit::Rules {
            base: draft.revision,
            next: next.clone(),
            lease: lease.clone(),
            review: Some(Default::default()),
        })),
        Err(Error::Refused(Fault::Expired))
    ));
    assert!(matches!(
        worker.execute(Command::Edit(Edit::Capture {
            stamp: RecordStamp::new(id + 1),
            data: Payload::plain("not replayed"),
            origin: Origin::Unknown,
            protected: false,
            generation: 88,
            applied: vec![],
            save: Default::default(),
            lease
        })),
        Err(Error::Cancelled)
    ));
    worker.finish().unwrap();

    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty && db.state.settings.recording == Recording::Paused);
    assert!(db.state.rules == next);
    assert_eq!((db.state.history.len(), db.state.history.newest()), (1, id));
    db.finish().unwrap();
    tmp.check_files();
}
