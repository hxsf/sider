use super::*;
use crate::storage::random;
use std::{cell::Cell, fs, path::PathBuf};

const ID: &str = "0123456789abcdef0123456789abcdef";
const SENTINEL: &str = "cliploom-local-only-9810436";
fn settings() -> Settings {
    Settings {
        images: false,
        recording: Recording::On,
        panel_key: Some(Key::B),
        strict: false,
        excluded: vec!["placeholder.editor".into()],
        mask: false,
    }
}
struct Fixture(PathBuf);

/// Exercise the coordinator with a real disk owner and a disposable key.
/// Reopen without accepting crash recovery as proof of a saved preference.
pub(crate) fn reopen_after(
    wake: crate::wake::Wake,
    unlocking: bool,
    exercise: impl FnOnce(crate::storage::Port),
) -> Settings {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut worker = crate::storage::Worker::new(None);
    worker.database = Some(Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap());
    exercise(worker.spawn(wake).unwrap());
    let (db, dirty) = Database::open(&tmp.file(), &key, ID, unlocking).unwrap();
    assert!(!dirty, "an interrupted start could mask a missing pause");
    let saved = db.state.settings.clone();
    db.finish().unwrap();
    saved
}

impl Fixture {
    fn new() -> Self {
        let name = u64::from_le_bytes(*random::<8>().unwrap());
        let path = std::env::temp_dir().join(format!("cliploom-m1-{name:016x}"));
        fs::create_dir(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn file(&self) -> PathBuf {
        self.0.join("history.db")
    }
    fn check_files(&self) {
        for f in fs::read_dir(&self.0).unwrap() {
            let data = fs::read(f.unwrap().path()).unwrap();
            assert!(!data.starts_with(b"SQLite format 3"));
            for s in [
                SENTINEL,
                "placeholder.editor",
                "example-source-app",
                "private-test-group",
            ] {
                assert!(
                    !data.windows(s.len()).any(|x| x == s.as_bytes()),
                    "unexpected clear input"
                );
            }
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn append(db: &mut Database, body: &str) -> u64 {
    let mut next = db.state.clone();
    let id = next
        .history
        .insert(
            Payload {
                image: None,
                text: body.into(),
                html: Some("<b>demo</b>".into()),
            },
            Origin::Inferred("example-source-app".into()),
            false,
        )
        .unwrap();
    db.save(next, || true).unwrap();
    id
}

fn detail(db: &Database, id: u64) -> Arc<Payload> {
    use crate::{
        platform::Permit,
        storage::{Read, ReadResult},
    };
    let valid: Permit = Arc::new(|| true);
    let row = db.state.history.get(id).unwrap();
    let ReadResult::Detail(complete) = db.read(Read::Detail(row.clone()), &valid).unwrap() else {
        panic!("missing detail")
    };
    assert_eq!(
        (
            complete.id,
            complete.committed,
            complete.content_key(),
            complete.protected
        ),
        (row.id, row.committed, row.content_key(), row.protected)
    );
    complete.inline().unwrap().clone()
}

#[test]
fn saved_library_reopens_with_order_settings_groups_and_shared_data() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let a = append(&mut db, SENTINEL);
    let b = append(&mut db, SENTINEL);
    let mut next = db.state.clone();
    next.settings.recording = Recording::Paused;
    next.history.set_favorite(a, true).unwrap();
    next.history
        .set_group(a, Some("private-test-group".into()))
        .unwrap();
    db.save(next, || true).unwrap();
    let n: i64 = db
        .db
        .query_row("SELECT count(*) FROM content", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    db.finish().unwrap();
    tmp.check_files();
    let (mut db, abnormal) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!abnormal);
    assert_eq!(db.state.settings.recording, Recording::Paused);
    assert_eq!(db.state.settings.panel_key, Some(Key::B));
    assert_eq!(db.state.settings.excluded.len(), 1);
    assert_eq!(
        db.state
            .history
            .snapshot()
            .iter()
            .map(|e| e.id)
            .collect::<Vec<_>>(),
        [b, a]
    );
    let mut next = db.state.clone();
    next.history.clear_unstarred();
    db.save(next, || true).unwrap();
    let row = db.state.history.get(a).unwrap();
    assert!(row.favorite && row.group.as_deref() == Some("private-test-group"));
    let data = detail(&db, a);
    assert!(data.text == SENTINEL && data.html.as_deref() == Some("<b>demo</b>"));
    assert!(db.state.history.get(b).is_none());
    let mut next = db.state.clone();
    assert!(next.history.remove(a));
    db.save(next, || true).unwrap();
    let n: i64 = db
        .db
        .query_row("SELECT count(*) FROM content", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
    db.finish().unwrap();
    let (mut db, _) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(db.state.history.is_empty());
    assert!(append(&mut db, SENTINEL) > b);
    db.finish().unwrap();
    tmp.check_files();
}

#[test]
fn interruption_never_restarts_recording_and_wrong_key_does_not_replace_data() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let id = append(&mut db, SENTINEL);
    drop(db);
    let before = fs::read(tmp.file()).unwrap();
    assert!(Database::open(&tmp.file(), &random().unwrap(), ID, false).is_err());
    assert!(fs::read(tmp.file()).unwrap() == before);
    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(dirty);
    assert_eq!(db.state.settings.recording, Recording::Paused);
    assert!(db.state.history.get(id).is_some());
    db.finish().unwrap();
    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    assert_eq!(db.state.settings.recording, Recording::Paused);
}

#[test]
fn cancellation_before_commit_preserves_the_previous_transaction() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let id = append(&mut db, SENTINEL);
    let mut next = db.state.clone();
    next.history.clear();
    let checks = Cell::new(0);
    let result = db.save(next, || {
        let i = checks.get();
        checks.set(i + 1);
        if i > 0 {
            tmp.check_files();
        }
        i == 0
    });
    assert_eq!(result, Err(Error::Cancelled));
    assert!(db.state.history.get(id).is_some());
    db.finish().unwrap();
    let (db, _) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(db.state.history.get(id).is_some());
    tmp.check_files();
}

#[test]
fn large_writes_that_fail_do_not_publish_partial_rows() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let id = append(&mut db, SENTINEL);
    let pages: i64 = db
        .db
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    db.db.pragma_update(None, "max_page_count", pages).unwrap();
    let mut next = db.state.clone();
    next.history
        .insert(Payload::plain("z".repeat(350_000)), Origin::Unknown, false)
        .unwrap();
    assert!(db.save(next, || true).is_err());
    drop(db);
    let (db, abnormal) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(abnormal && db.state.history.get(id).is_some());
    assert_eq!(db.state.history.len(), 1);
}

#[test]
fn manual_metadata_can_be_added_without_changing_legacy_events_and_is_deleted_with_its_row() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let original = append(&mut db, SENTINEL);
    db.finish().unwrap();
    let (mut db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    let mut next = db.state.clone();
    let id = next
        .history
        .insert(Payload::plain("manual copy"), Origin::Manual, false)
        .unwrap();
    db.save(next, || true).unwrap();
    let legacy: (i64, String) = db
        .db
        .query_row(
            "SELECT origin,source FROM events WHERE id=?1",
            [sql(id).unwrap()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(legacy, (0, String::new()));
    db.finish().unwrap();
    let (mut db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    assert_eq!(db.state.history.get(id).unwrap().origin, Origin::Manual);
    assert!(matches!(
        db.state.history.get(original).unwrap().origin,
        Origin::Inferred(_)
    ));
    let mut next = db.state.clone();
    next.history.remove(id);
    db.save(next, || true).unwrap();
    let count: i64 = db
        .db
        .query_row("SELECT count(*) FROM manual_entries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
    db.finish().unwrap();
}

#[test]
fn a_saved_template_reopens_but_cancelled_changes_and_invocation_values_do_not() {
    use crate::template::catalog::Change;
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    append(&mut db, "unrelated");
    let mut next = db.state.clone();
    let body = "label={{标题}}, {{日期}}";
    next.templates
        .apply(Change::Create {
            name: "Notes".into(),
            body: body.into(),
        })
        .unwrap();
    db.save(next, || true).unwrap();
    let mut cancelled = db.state.clone();
    let previous = cancelled.templates.current()[0].clone();
    cancelled
        .templates
        .apply(Change::Delete {
            id: previous.id,
            expected: previous.revision,
        })
        .unwrap();
    let checks = Cell::new(0);
    assert_eq!(
        db.save(cancelled, || {
            checks.set(checks.get() + 1);
            checks.get() == 1
        }),
        Err(Error::Cancelled)
    );
    db.finish().unwrap();
    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    assert_eq!(db.state.templates.current()[0].body, body);
    assert_eq!(db.state.history.len(), 1);
    db.finish().unwrap();
    tmp.check_files();
}

#[test]
fn a_legacy_library_can_reopen_rules_and_ordered_processing_references() {
    use crate::rules::{Pin, Spec, book::Change};
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let first = append(&mut db, "unchanged");
    let mut next = db.state.clone();
    let book = Arc::make_mut(&mut next.rules);
    book.apply(
        0,
        Change::Draft {
            id: None,
            spec: Spec::default(),
        },
    )
    .unwrap();
    book.apply(1, Change::Publish(1)).unwrap();
    db.save(next, || true).unwrap();
    let mut next = db.state.clone();
    let pin = Pin { id: 1, revision: 1 };
    let processed = next
        .history
        .record(
            Payload::plain("https://example.com/"),
            Origin::Unknown,
            false,
            vec![pin],
        )
        .unwrap();
    db.save(next, || true).unwrap();
    db.finish().unwrap();
    let (mut db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    assert!(db.state.history.get(first).unwrap().applied.is_empty());
    assert_eq!(db.state.history.get(processed).unwrap().applied, [pin]);
    assert_eq!(
        db.state.rules.pinned(pin).unwrap().name,
        Spec::default().name
    );
    let mut next = db.state.clone();
    next.history.remove(processed);
    db.save(next, || true).unwrap();
    assert_eq!(
        db.db
            .query_row("SELECT count(*) FROM applied_rules", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    db.finish().unwrap();
}

#[test]
fn saved_png_round_trip_respects_user_choice_and_collects_only_the_last_reference() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let legacy = append(&mut db, SENTINEL);
    let payload = crate::picture::fixture();
    let bytes = payload.size();
    let mut next = db.state.clone();
    next.settings.images = true;
    let a = next
        .history
        .insert(payload.clone(), Origin::Unknown, false)
        .unwrap();
    db.save(next, || true).unwrap();
    let mut next = db.state.clone();
    let b = next
        .history
        .insert(payload.clone(), Origin::Inferred("gallery".into()), false)
        .unwrap();
    next.history.set_favorite(b, true).unwrap();
    db.save(next, || true).unwrap();
    assert_eq!(
        db.db
            .query_row("SELECT count(*) FROM pictures", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.db
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        3
    );
    db.finish().unwrap();
    tmp.check_files();
    let files = fs::read(tmp.file()).unwrap();
    let raw = &payload.image.as_ref().unwrap().bytes;
    assert!(!files.windows(raw.len()).any(|b| b == raw.as_ref()));
    let (mut db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty && db.state.settings.images);
    assert!(detail(&db, a).as_ref() == &payload);
    assert!(db.state.history.get(b).unwrap().favorite);
    let mut next = db.state.clone();
    next.settings.images = false;
    next.history.remove(a);
    db.save(next, || true).unwrap();
    assert_eq!(
        db.db
            .query_row("SELECT length(encoded) FROM pictures", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        bytes as i64
    );
    db.finish().unwrap();
    let (mut db, _) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!db.state.settings.images);
    assert!(detail(&db, b).image.as_ref().unwrap().render(320).is_ok());
    let mut next = db.state.clone();
    next.history.remove(b);
    db.save(next, || true).unwrap();
    assert_eq!(
        db.db
            .query_row("SELECT count(*) FROM pictures", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.db
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        3
    );
    assert!(db.state.history.get(legacy).is_some());
    db.finish().unwrap();
}

#[test]
fn incomplete_profile_is_identified_and_preserved_instead_of_reporting_disk_pressure() {
    use crate::storage::{Command, Worker};
    let area = Fixture::new();
    let live = area.0.join("library");
    fs::create_dir(&live).unwrap();
    let mut worker = Worker::new(Some(area.0.clone()));
    assert!(matches!(
        worker.execute(Command::Discover),
        Err(Error::Invalid)
    ));
    assert_eq!(fs::read_dir(&live).unwrap().count(), 0);
    let data = live.join("history.db");
    fs::write(&data, b"incomplete fixture").unwrap();
    assert!(matches!(
        worker.execute(Command::Retry),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        worker.execute(Command::Enable(settings())),
        Err(Error::Invalid)
    ));
    assert_eq!(fs::read_dir(&live).unwrap().count(), 1);
    assert_eq!(fs::read(data).unwrap(), b"incomplete fixture");
}

mod before_save;
mod lazy;
mod migration;
mod publication;
mod shutdown;
mod stopped;
