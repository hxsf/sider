//! No OS keys or user profile. Stop at the directory rename, before the
//! creating worker can reopen the database or start its first monitor.
use super::*;

fn publish<'a>(tmp: &Fixture, key: &'a [u8; 32]) -> (PathBuf, Staged<'a>) {
    let stage = tmp.0.join("new-profile");
    let live = tmp.0.join("library");
    fs::create_dir(&stage).unwrap();
    let pending = Database::stage(&stage.join("history.db"), key, ID, settings()).unwrap();
    fs::rename(&stage, &live).unwrap();
    (live.join("history.db"), pending)
}

#[test]
fn t34_interruption_after_publication_does_not_authorize_capture_on_restart() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let (file, _) = publish(&tmp, &key);
    let (db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
    assert_eq!(
        (interrupted, db.state.settings.recording),
        (true, Recording::Paused)
    );
    assert!(db.state.history.is_empty());
    assert_eq!(db.state.settings.excluded, ["placeholder.editor"]);
    db.finish().unwrap();
}

#[test]
fn t34_only_the_publishing_owner_continues_before_a_normal_exit() {
    for clean in [false, true] {
        let tmp = Fixture::new();
        let key = random().unwrap();
        let (file, pending) = publish(&tmp, &key);
        let (db, interrupted) = pending.reopen(&file).unwrap();
        assert!(!interrupted && db.state.settings == settings());
        if clean {
            db.finish().unwrap();
        } else {
            drop(db);
        }
        let (db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
        assert_eq!(interrupted, !clean);
        assert_eq!(
            db.state.settings.recording,
            if clean {
                Recording::On
            } else {
                Recording::Paused
            }
        );
        db.finish().unwrap();
    }
}

#[test]
fn t34_a_failed_reopen_consumes_the_continuation_and_keeps_the_marker() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let (file, pending) = publish(&tmp, &key);
    let blocker = connect(Some(&file), false, &key).unwrap();
    blocker.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert!(pending.reopen(&file).is_err());
    blocker.execute_batch("ROLLBACK").unwrap();
    blocker.close().map_err(|(_, e)| e).unwrap();
    let (db, interrupted) = Database::open(&file, &key, ID, false).unwrap();
    assert!(interrupted);
    assert_eq!(db.state.settings.recording, Recording::Paused);
    assert!(db.state.history.is_empty());
    db.finish().unwrap();
}
