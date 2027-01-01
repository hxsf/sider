//! Exercise the real owner and SQL transaction with final, synthetic decisions.
use super::*;
use crate::{
    model::{Epoch, PERSISTENT_LIMIT, RecordStamp},
    platform::Fault,
    rules::SaveOptions,
    storage::{Command, Edit, Effect, Response, Worker},
};

fn event(id: u64, source: &str, group: &str, payload: Payload) -> Edit {
    Edit::Capture {
        stamp: RecordStamp::new(id),
        data: payload,
        origin: Origin::Verified(source.into()),
        applied: vec![],
        save: SaveOptions {
            group: group.into(),
            plain_text: true,
        },
        protected: false,
        generation: id,
        lease: Epoch::default().lease(),
    }
}

fn apply(owner: &mut Worker, change: Edit) -> Effect {
    let Response::Committed(_, effect, _, _) = owner.execute(Command::Edit(change)).unwrap() else {
        panic!("missing commit");
    };
    effect
}

#[test]
fn identical_bodies_keep_independent_groups_and_origins_after_restart() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut owner = Worker::new(None);
    owner.database = Some(Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap());
    for (id, source, group) in [
        (1, "first", "private-test-group"),
        (2, "second", "second-group"),
        (3, "second", "third-group"),
    ] {
        apply(
            &mut owner,
            event(id, source, group, Payload::plain(SENTINEL)),
        );
    }
    let saved = apply(
        &mut owner,
        Edit::SaveCopy {
            stamp: RecordStamp::new(4),
            data: Arc::new(Payload::plain(SENTINEL)),
            save: SaveOptions {
                group: "manual".into(),
                plain_text: false,
            },
            protected: false,
            source: Some(1),
            expires: None,
            lease: Epoch::default().lease(),
            request: 9,
        },
    );
    assert_eq!(saved, Effect::SavedCopy { id: 4, request: 9 });
    apply(
        &mut owner,
        Edit::ChangeGroup("second-group".into(), Some("renamed".into())),
    );
    apply(&mut owner, Edit::Group(3, None));
    owner.finish().unwrap();

    let (db, interrupted) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!interrupted);
    let h = &db.state.history;
    assert_eq!((h.len(), h.total_bytes()), (4, SENTINEL.len()));
    let first = h.get(1).unwrap();
    for (id, origin, group) in [
        (
            1,
            Origin::Verified("first".into()),
            Some("private-test-group"),
        ),
        (2, Origin::Verified("second".into()), Some("renamed")),
        (3, Origin::Verified("second".into()), None),
        (4, Origin::Manual, Some("manual")),
    ] {
        let e = h.get(id).unwrap();
        assert!(e.origin == origin && !e.favorite && e.group.as_deref() == group);
        assert_eq!(first.content_key(), e.content_key());
    }
    assert!(!h.get(2).unwrap().same_run(h.get(3).unwrap()));
    db.finish().unwrap();
    tmp.check_files();
}

#[test]
fn invalid_classifications_and_revoked_permits_do_not_spend_an_event() {
    let mut owner = Worker::new(None);
    owner.execute(Command::Enable(settings())).unwrap();
    let valid = || event(1, "first", "valid", Payload::plain(SENTINEL));
    let mut revoked = valid();
    let epoch = Epoch::default();
    if let Edit::Capture { lease, .. } = &mut revoked {
        *lease = epoch.lease();
    }
    epoch.revoke();
    assert!(matches!(
        owner.execute(Command::Edit(revoked)),
        Err(Error::Cancelled)
    ));
    for bad in [
        event(1, "first", " bad ", Payload::plain(SENTINEL)),
        event(1, "first", "bad\nname", Payload::plain(SENTINEL)),
        event(
            1,
            "first",
            "valid",
            Payload {
                html: Some("<b>unapproved</b>".into()),
                ..Payload::plain(SENTINEL)
            },
        ),
    ] {
        assert!(matches!(
            owner.execute(Command::Edit(bad)),
            Err(Error::Refused(Fault::Invalid))
        ));
    }
    assert_eq!(owner.database.as_ref().unwrap().state.history.newest(), 0);
    apply(&mut owner, valid());
    assert!(matches!(owner.execute(Command::Lock), Ok(Response::Locked)));
    assert!(matches!(
        owner.execute(Command::Edit(valid())),
        Err(Error::Unavailable)
    ));
}

#[test]
fn a_failed_eviction_rolls_back_the_new_content_group_and_observation() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let mut full = db.state.clone();
    for _ in 0..PERSISTENT_LIMIT {
        full.history
            .insert(Payload::plain("common"), Origin::Unknown, false)
            .unwrap();
    }
    db.save(full, || true).unwrap();
    // Fail after the new body, event and bucket have been written in this
    // transaction. The previous ordinary row must remain accessible.
    db.db
        .execute_batch(
            "CREATE TEMP TRIGGER refuse_eviction BEFORE DELETE ON events
         WHEN OLD.id=1 BEGIN SELECT RAISE(ABORT, 'refuse'); END;",
        )
        .unwrap();
    let n = PERSISTENT_LIMIT as u64 + 1;
    let next = || event(n, "second", "private-test-group", Payload::plain(SENTINEL));
    let mut owner = Worker::new(None);
    owner.database = Some(db);
    assert!(matches!(
        owner.execute(Command::Edit(next())),
        Err(Error::Io)
    ));
    owner.finish().unwrap();

    let (db, interrupted) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!interrupted);
    let h = &db.state.history;
    assert!(h.get(1).is_some() && h.get(n).is_none());
    assert_eq!((h.len(), h.newest()), (PERSISTENT_LIMIT, n - 1));
    assert!(
        db.existing(&Payload::plain(SENTINEL), false)
            .unwrap()
            .is_none()
    );
    owner.database = Some(db);
    apply(&mut owner, next());
    let h = &owner.database.as_ref().unwrap().state.history;
    assert!(h.get(1).is_none() && h.get(n).unwrap().group.as_deref() == Some("private-test-group"));
    assert_eq!(h.len(), PERSISTENT_LIMIT);
    owner.finish().unwrap();
    tmp.check_files();
}
