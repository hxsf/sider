//! All data is synthetic. Only readbacks inside these tests can request
//! complete copies, and all disk fixtures use the production codec.
use super::*;
use crate::{
    model::{Epoch, RecordStamp},
    platform::{FORMAT_LIMIT, Fault, Permit},
    storage::{Command, Edit, Port, READ_ROWS, Read, ReadResult, Response, Worker},
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn allow() -> Permit {
    Arc::new(|| true)
}

fn row(db: &Database, id: u64) -> Arc<Entry> {
    db.state.history.get(id).unwrap().clone()
}

fn add(db: &mut Database, payload: Payload, origin: Origin, protected: bool) -> u64 {
    let mut next = db.state.clone();
    let id = next.history.insert(payload, origin, protected).unwrap();
    db.save(next, || true).unwrap();
    id
}

fn found(db: &Database, rows: &[Arc<Entry>], text: &str) -> Vec<u64> {
    let ReadResult::Found { ids, .. } = db
        .read(Read::Search(rows.to_vec(), text.into()), &allow())
        .unwrap()
    else {
        panic!("missing search results")
    };
    ids
}

#[test]
fn indexed_listing_does_not_even_evaluate_the_original_sql_columns() {
    let mut db = Database::create(None, &random().unwrap(), ID, settings()).unwrap();
    let long = append(&mut db, &format!("{}外侧", "索引".repeat(300)));
    let picture = add(&mut db, crate::picture::fixture(), Origin::Unknown, false);
    // Shadow the source tables only on this test connection. abs(i64::MIN)
    // raises a SQL error whenever an unapproved column is evaluated, even
    // if the caller never copies its result into Rust or counts a read.
    db.db
        .execute_batch(
            "
        CREATE TEMP VIEW content AS
            SELECT id,protected,abs(-9223372036854775808) AS body,
                abs(-9223372036854775808) AS markup FROM main.content;
        CREATE TEMP VIEW pictures AS
            SELECT content_id,format,abs(-9223372036854775808) AS encoded FROM main.pictures;
    ",
        )
        .unwrap();
    for forbidden in [
        "SELECT body FROM content",
        "SELECT markup FROM content",
        "SELECT encoded FROM pictures",
    ] {
        assert!(
            db.db
                .query_row(forbidden, [], |r| r.get::<_, i64>(0))
                .is_err()
        );
    }
    let (cold, _, _, _) = Database::read_state(&db.db, ID, true, false).unwrap();
    assert_eq!(cold.history.len(), 2);
    assert!(cold.history.snapshot().iter().all(|r| r.inline().is_none()));
    assert!(db.read(Read::Detail(row(&db, long)), &allow()).is_err());
    assert!(
        db.read(Read::Thumbnail(row(&db, picture)), &allow())
            .is_err()
    );
    db.db.execute_batch("DROP VIEW temp.pictures;").unwrap();
    assert!(matches!(
        db.read(Read::Thumbnail(row(&db, picture)), &allow()),
        Ok(ReadResult::Thumbnail(_))
    ));
    db.db
        .execute_batch(
            "
        DROP VIEW temp.content;
        CREATE TEMP VIEW content AS
            SELECT id,protected,body,abs(-9223372036854775808) AS markup FROM main.content;
    ",
        )
        .unwrap();
    let list = cold.history.snapshot();
    assert_eq!(found(&db, &list, "外侧"), [long]);
    assert!(matches!(
        db.read(Read::Field(row(&db, long)), &allow()),
        Ok(ReadResult::Field(_))
    ));
    assert!(db.read(Read::Detail(row(&db, long)), &allow()).is_err());
}

#[test]
fn cold_open_is_compact_and_reads_only_the_authorized_representation() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let short = "a".repeat(512);
    let a = add(&mut db, Payload::plain(&short), Origin::Unknown, false);
    let long = format!("{short}B");
    let b = add(&mut db, Payload::plain(&long), Origin::Unknown, false);
    let text = format!("{}预览外Ｓtraße", "a".repeat(511));
    let c = append(&mut db, &text);
    let d = append(&mut db, &text);
    let image = crate::picture::fixture();
    let e = add(
        &mut db,
        image.clone(),
        Origin::Inferred("com.apple.Terminal".into()),
        false,
    );
    let rich = Payload {
        text: text.clone(),
        html: Some("<b>demo</b>".into()),
        image: None,
    };
    let expected = short.len() + long.len() + rich.size() + image.size();
    assert_eq!(db.state.history.total_bytes(), expected);
    db.finish().unwrap();

    summary::take_reads();
    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    assert_eq!(summary::take_reads(), [0, 0, 0]);
    assert_eq!(db.state.history.total_bytes(), expected);
    let rows = db.state.history.snapshot();
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(|row| row.content_key().is_some()));
    assert_eq!(row(&db, a).inline().unwrap().text, short);
    assert!(
        rows.iter()
            .filter(|r| r.id != a)
            .all(|r| r.inline().is_none())
    );
    assert_eq!(row(&db, b).excerpt(), short);
    let c_row = row(&db, c);
    assert_eq!(c_row.excerpt(), &text[..511]);
    assert!(c_row.has_html());
    assert_eq!(c_row.text_bytes(), text.len());
    assert_eq!(c_row.html_bytes(), rich.html.as_ref().map(String::len));
    assert!(Arc::ptr_eq(&c_row.data, &row(&db, d).data));
    assert!(matches!(
        c_row.hydrated(Arc::new(Payload::plain(c_row.excerpt()))),
        Err(Fault::Invalid)
    ));
    let meta = row(&db, e).picture_meta().unwrap();
    assert_eq!(meta, image.image.as_deref().unwrap().into());
    assert_eq!(row(&db, e).size(), meta.encoded_bytes);

    assert_eq!(found(&db, &rows, "STRASSE"), [d, c]);
    // Shared rich history reads its text once, the long plain item once.
    assert_eq!(summary::take_reads(), [2, 0, 0]);
    assert!(found(&db, &rows, "<b>demo").is_empty());
    assert_eq!(summary::take_reads(), [2, 0, 0]);
    assert_eq!(found(&db, &[row(&db, e)], "终端"), [e]);
    assert_eq!(found(&db, &[row(&db, e)], "com.apple.terminal"), [e]);
    assert_eq!(summary::take_reads(), [0, 0, 0]);

    let ReadResult::Detail(full) = db.read(Read::Detail(c_row.clone()), &allow()).unwrap() else {
        panic!()
    };
    assert!(full.inline().unwrap().as_ref() == &rich);
    assert!(full.same_run(&row(&db, d)));
    assert_eq!(summary::take_reads(), [1, 1, 0]);
    assert!(c_row.inline().is_none() && row(&db, d).inline().is_none());
    let weak = Arc::downgrade(full.inline().unwrap());
    drop(full);
    assert!(weak.upgrade().is_none());

    let ReadResult::Thumbnail(pic) = db.read(Read::Thumbnail(row(&db, e)), &allow()).unwrap()
    else {
        panic!()
    };
    assert!(Some(&pic) == image.image.as_ref());
    assert_eq!(summary::take_reads(), [0, 0, 1]);
    assert!(detail(&db, e).as_ref() == &image);
    assert_eq!(summary::take_reads(), [1, 0, 1]);
    assert!(matches!(
        db.read(Read::Field(row(&db, e)), &allow()),
        Err(Fault::Unsupported)
    ));
    assert_eq!(summary::take_reads(), [0, 0, 0]);
    db.finish().unwrap();
    tmp.check_files();
}

#[test]
fn rebuilding_a_missing_v3_index_never_requires_a_second_migration() {
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut db = Database::create(Some(&tmp.file()), &key, ID, settings()).unwrap();
    let a = append(&mut db, SENTINEL);
    let b = append(&mut db, SENTINEL);
    let image = crate::picture::fixture();
    let pic = add(&mut db, image.clone(), Origin::Unknown, false);
    db.db.execute_batch("DROP TABLE content_summary;").unwrap();
    db.finish().unwrap();
    summary::take_reads();

    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    assert_eq!(summary::take_reads(), [2, 1, 1]);
    assert_eq!(row(&db, a).content_key(), row(&db, b).content_key());
    assert!(detail(&db, pic).as_ref() == &image);
    assert_eq!(
        db.db
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        3
    );
    // A write from an older v3 build may have no summary.
    db.db
        .execute(
            "DELETE FROM content_summary WHERE content_id=?1",
            [sql(row(&db, a).content_key().unwrap()).unwrap()],
        )
        .unwrap();
    db.finish().unwrap();
    summary::take_reads();

    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    assert_eq!(summary::take_reads(), [1, 1, 0]);
    db.finish().unwrap();
    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    assert!(!dirty);
    assert_eq!(summary::take_reads(), [0, 0, 0]);
    assert_eq!(detail(&db, b).text, SENTINEL);
    db.finish().unwrap();
    tmp.check_files();
}

#[test]
fn authorizations_expiry_and_text_bounds_apply_to_read_only_jobs() {
    let key = random().unwrap();
    let mut db = Database::create(None, &key, ID, settings()).unwrap();
    let text = format!("\n{}末尾", "彩".repeat(256));
    let rich = append(&mut db, &text);
    let a = row(&db, rich);
    let long = "x".repeat(FORMAT_LIMIT);
    let protected = add(&mut db, Payload::plain(long), Origin::Manual, true);
    let b = row(&db, protected);
    let tail = add(
        &mut db,
        Payload::plain(format!("{}末尾", "彩".repeat(256))),
        Origin::Unknown,
        true,
    );
    let c = row(&db, tail);
    summary::take_reads();

    let ReadResult::Field(value) = db.read(Read::Field(a.clone()), &allow()).unwrap() else {
        panic!()
    };
    assert_eq!(value, format!(" {}", "彩".repeat(255)));
    assert_eq!(summary::take_reads(), [1, 0, 0]);
    assert!(matches!(
        db.read(Read::Mask(vec![a.clone()], "absent".into()), &allow()),
        Ok(ReadResult::Compatible(false))
    ));
    assert_eq!(summary::take_reads(), [0, 0, 0]);
    assert!(matches!(
        db.read(Read::Mask(vec![c.clone()], "末尾".into()), &allow()),
        Ok(ReadResult::Compatible(false))
    ));
    assert!(matches!(
        db.read(Read::Mask(vec![c.clone()], "absent".into()), &allow()),
        Ok(ReadResult::Compatible(true))
    ));
    assert_eq!(summary::take_reads(), [2, 0, 0]);

    for invalid in [
        Read::Search(vec![a.clone(); READ_ROWS + 1], "x".into()),
        Read::Mask(vec![b.clone(), c.clone()], "x".into()),
    ] {
        assert!(matches!(db.read(invalid, &allow()), Err(Fault::TooLarge)));
    }
    assert_eq!(summary::take_reads(), [0, 0, 0]);
    let call = AtomicUsize::new(0);
    let until_read: Permit = Arc::new(move || call.fetch_add(1, Ordering::SeqCst) == 0);
    assert!(matches!(
        db.read(Read::Detail(a.clone()), &until_read),
        Err(Fault::Expired)
    ));
    assert_eq!(summary::take_reads(), [1, 1, 0]);
    let call = AtomicUsize::new(0);
    let until_first: Permit = Arc::new(move || call.fetch_add(1, Ordering::SeqCst) < 2);
    assert!(matches!(
        db.read(
            Read::Search(vec![a.clone(), c.clone()], "末尾".into()),
            &until_first
        ),
        Err(Fault::Expired)
    ));
    assert_eq!(summary::take_reads(), [1, 0, 0]);

    for stale in [
        Entry {
            committed: a.committed + 1,
            ..(*a).clone()
        },
        Entry {
            protected: true,
            ..(*a).clone()
        },
        Entry {
            data: c.data.clone(),
            ..(*a).clone()
        },
    ] {
        assert!(matches!(
            db.read(Read::Detail(Arc::new(stale)), &allow()),
            Err(Fault::Expired)
        ));
    }
    let mut next = db.state.clone();
    next.history.clear();
    db.save(next, || true).unwrap();
    assert!(matches!(
        db.read(Read::Field(a.clone()), &allow()),
        Err(Fault::Expired)
    ));
    assert!(matches!(
        db.read(Read::Detail(a.clone()), &allow()),
        Err(Fault::Expired)
    ));
    assert!(matches!(
        db.read(Read::Mask(vec![c], "x".into()), &allow()),
        Err(Fault::Expired)
    ));
    assert!(found(&db, &[a], "x").is_empty());
    assert!(found(&db, &[b], "x").is_empty());
    assert_eq!(summary::take_reads(), [0, 0, 0]);
    assert_eq!(
        db.db
            .query_row("SELECT count(*) FROM content_summary", [], |r| r
                .get::<_, u32>(0))
            .unwrap(),
        0
    );
}

#[test]
fn shared_content_requires_byte_equality_in_the_same_protection_domain() {
    let key = random().unwrap();
    let mut db = Database::create(None, &key, ID, settings()).unwrap();
    let text = format!("{}a", "相".repeat(300));
    let plain = Payload::plain(&text);
    let peer = Payload::plain(format!("{}b", "相".repeat(300)));
    let a = add(&mut db, plain.clone(), Origin::Unknown, false);
    let b = add(&mut db, plain.clone(), Origin::Manual, true);
    let c = add(&mut db, plain.clone(), Origin::Manual, false);
    assert_eq!(row(&db, a).content_key(), row(&db, c).content_key());
    assert_ne!(row(&db, a).content_key(), row(&db, b).content_key());
    assert_eq!(db.state.history.total_bytes(), 2 * plain.size());
    let rich = append(&mut db, &text);
    let other = add(
        &mut db,
        Payload {
            text: text.clone(),
            html: Some("<i>demo</i>".into()),
            image: None,
        },
        Origin::Unknown,
        false,
    );
    assert_ne!(row(&db, rich).content_key(), row(&db, a).content_key());
    assert_ne!(row(&db, rich).content_key(), row(&db, other).content_key());
    assert_eq!(detail(&db, other).html.as_deref(), Some("<i>demo</i>"));

    // Force a false candidate in the disposable index. The normal writer
    // must compare the entire payload even when the lengths/prefix agree.
    let crc = crate::model::StoredSummary::candidate(&peer);
    db.db
        .execute(
            "UPDATE content_summary SET candidate_crc=?1 WHERE content_id=?2",
            params![crc, sql(row(&db, a).content_key().unwrap()).unwrap()],
        )
        .unwrap();
    assert!(db.existing(&peer, false).unwrap().is_none());
    let d = add(&mut db, peer.clone(), Origin::Unknown, false);
    assert_ne!(row(&db, d).content_key(), row(&db, a).content_key());
    assert_eq!(row(&db, d).excerpt(), row(&db, a).excerpt());
    assert!(!row(&db, d).same_run(&row(&db, a)));
    assert!(detail(&db, d).as_ref() == &peer);
}

fn capture(id: u64, data: Payload) -> Command {
    Command::Edit(Edit::Capture {
        stamp: RecordStamp::new(id),
        data,
        origin: Origin::Manual,
        protected: false,
        applied: vec![],
        save: Default::default(),
        generation: id,
        lease: Epoch::default().lease(),
    })
}

#[test]
fn memory_worker_receipts_never_own_large_payloads_and_an_old_read_cannot_cross_a_lock() {
    let mut worker = Worker::new(None);
    worker.execute(Command::Enable(settings())).unwrap();
    let mut previous = None;
    let data = Payload::plain("重复".repeat(1024));
    for id in 1..=2 {
        let Response::Committed(h, _, _, _) = worker.execute(capture(id, data.clone())).unwrap()
        else {
            panic!()
        };
        let latest = h.get(id).unwrap().clone();
        assert!(latest.inline().is_none());
        assert_eq!(h.total_bytes(), data.size());
        if id == 2 {
            assert!(Arc::ptr_eq(&latest.data, &h.get(1).unwrap().data));
        }
        previous = Some(latest);
    }
    let old = previous.unwrap();
    let req = || Command::Read(Read::Detail(old.clone()), allow());
    let Response::Read(Ok(ReadResult::Detail(row))) = worker.execute(req()).unwrap() else {
        panic!()
    };
    assert!(row.inline().unwrap().as_ref() == &data);
    assert!(matches!(
        worker.execute(Command::Lock),
        Ok(Response::Locked)
    ));
    assert!(matches!(
        worker.execute(req()),
        Ok(Response::Read(Err(Fault::Unavailable)))
    ));
    assert!(old.inline().is_none());
}

#[test]
fn read_budget_is_separate_from_writes_and_ordered_close() {
    let thread = std::thread::current();
    let mut lib =
        crate::storage::connect(None, crate::wake::Wake::new(move || thread.unpark())).unwrap();
    let next = |lib: &mut Port, number| {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(reply) = lib.receive() {
                assert_eq!(reply.number, number);
                return reply.result.unwrap();
            }
            assert!(Instant::now() < until, "missing worker response");
            std::thread::park_timeout(Duration::from_millis(20));
        }
    };
    let enable = lib.submit(Command::Enable(settings())).unwrap();
    assert!(matches!(next(&mut lib, enable), Response::Loaded(..)));
    let capture = lib
        .submit(capture(1, Payload::plain("长内容".repeat(100))))
        .unwrap();
    let Response::Committed(rows, _, _, _) = next(&mut lib, capture) else {
        panic!()
    };
    let entry = rows.get(1).unwrap();
    assert!(entry.inline().is_none());
    let request = || Read::Detail(entry.clone());
    assert_eq!(
        lib.try_read(request(), Arc::new(|| false)),
        Err(Error::Cancelled)
    );
    let jobs: Vec<_> = (0..3)
        .map(|_| lib.try_read(request(), allow()).unwrap())
        .collect();
    assert!(!lib.pending());
    assert_eq!(lib.try_read(request(), allow()), Err(Error::Overloaded));
    let lock = lib.submit(Command::Lock).unwrap();
    assert!(lib.pending());
    lib.close();
    for job in jobs {
        assert!(matches!(
            next(&mut lib, job),
            Response::Read(Ok(ReadResult::Detail(_)))
        ));
    }
    assert!(matches!(next(&mut lib, lock), Response::Locked));
    assert_eq!(lib.committed_inserts(), 1);
    assert!(!lib.pending());
}

mod large;
mod shared;
