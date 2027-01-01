//! Opt-in, disposable SQLCipher workload. Timings are for the storage owner
//! only. Opening a new connection does not flush the OS file cache.
use super::*;
use crate::{
    model::{EXCERPT_BYTES, PERSISTENT_BYTES},
    picture::ImageKind,
    storage::READ_BYTES,
};

const EVENTS: usize = 1_000;
const PLAIN: usize = 900;
const TEXTS: usize = 950;
const BODY: usize = 56 * 1024;
const PICK: u64 = 923;
const LIMIT: Duration = Duration::from_secs(180);

fn needle(index: u64) -> String {
    format!("t35-end-{index:04}!")
}

fn sample(id: u64) -> Payload {
    if id as usize > TEXTS {
        // Each PNG has both independent dimensions and independently encoded pixels.
        let w = id as u32 - TEXTS as u32 + 24;
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, w, 32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let rgba = [19, w as u8, 121, 255].repeat(w as usize * 32);
            enc.write_header().unwrap().write_image_data(&rgba).unwrap();
        }
        return Payload::picture(ImageKind::Png, bytes).unwrap();
    }
    // A common 512-byte prefix, a distinct body and a queryable suffix.
    let mut text = "P".repeat(EXCERPT_BYTES);
    let body = format!("sample unit {id:04}.");
    let tail = needle(id);
    text.push_str(&body.repeat(BODY / body.len() + 1));
    text.truncate(BODY - tail.len());
    text.push_str(&tail);
    let mut data = Payload::plain(text);
    if id as usize > PLAIN {
        data.html = Some(format!("<p>{id:04}</p>").repeat(512));
    }
    data
}

fn within(start: Instant) {
    assert!(
        start.elapsed() < LIMIT,
        "T35 storage workload exceeded its three-minute budget"
    );
}

fn search(db: &Database, rows: &[Arc<Entry>], query: &str, start: Instant) -> Vec<u64> {
    let mut matches = Vec::new();
    for batch in rows.chunks(READ_ROWS) {
        within(start);
        assert!(batch.iter().map(|r| r.text_bytes()).sum::<usize>() <= READ_BYTES);
        matches.extend(found(db, batch, query));
    }
    matches
}

#[test]
#[ignore = "T35 release only: explicit 1,000-event temporary SQLCipher profile, no desktop"]
fn t35_sqlcipher_large_catalog() -> Result<(), &'static str> {
    if cfg!(debug_assertions) {
        return Err("T35 requires --release");
    }
    let start = Instant::now();
    let tmp = Fixture::new();
    let key = random().unwrap();
    let mut cfg = settings();
    cfg.images = true;
    let mut worker = Worker::new(None);
    worker.database = Some(Database::create(Some(&tmp.file()), &key, ID, cfg).unwrap());
    let mut stored_bytes = 0;
    let mut text_bytes = 0;
    for n in 1..=EVENTS {
        within(start);
        let data = sample(n as u64);
        text_bytes += data.text.len();
        stored_bytes += data.size();
        let mut command = capture(n as u64, data);
        let Command::Edit(Edit::Capture { origin, .. }) = &mut command else {
            unreachable!()
        };
        *origin = Origin::Inferred("com.apple.Terminal".into());
        let Response::Committed(h, _, _, _) = worker.execute(command).unwrap() else {
            panic!()
        };
        assert_eq!((h.len(), h.total_bytes()), (n, stored_bytes));
        assert!(h.get(n as u64).unwrap().inline().is_none());
        if n % 250 == 0 {
            println!(
                "T35 seed events={n} elapsed_ms={}",
                start.elapsed().as_millis()
            );
        }
    }
    assert_eq!(text_bytes, TEXTS * BODY);
    assert!(text_bytes >= 50 * 1024 * 1024 && stored_bytes <= PERSISTENT_BYTES);
    worker.finish().unwrap();
    println!(
        "T35 data text_bytes={text_bytes} stored_bytes={stored_bytes} file_bytes={} html={} png={}",
        fs::metadata(tmp.file()).unwrap().len(),
        TEXTS - PLAIN,
        EVENTS - TEXTS
    );

    summary::take_reads();
    let timer = Instant::now();
    let (mut db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    let open_us = timer.elapsed().as_micros();
    assert!(!dirty);
    let timer = Instant::now();
    let list = db.state.history.snapshot();
    let list_us = timer.elapsed().as_micros();
    assert_eq!(list.len(), EVENTS);
    assert!(
        list.iter()
            .enumerate()
            .all(|(i, r)| r.id == (EVENTS - i) as u64
                && r.committed == r.id
                && r.inline().is_none())
    );
    assert_eq!(
        list.iter()
            .filter_map(|r| r.content_key())
            .collect::<HashSet<_>>()
            .len(),
        EVENTS
    );
    assert_eq!(list.iter().filter(|r| r.has_html()).count(), TEXTS - PLAIN);
    assert_eq!(
        list.iter().filter(|r| r.picture_meta().is_some()).count(),
        EVENTS - TEXTS
    );
    assert_eq!(db.state.history.total_bytes(), stored_bytes);
    // This is the total retained representation in list bodies. It makes
    // no estimate of allocator overhead, metadata, SQLite pages or process RSS.
    let list_bytes = list.iter().map(|r| r.excerpt().len()).sum::<usize>();
    let max_list_bytes = EXCERPT_BYTES * EVENTS;
    assert_eq!(list_bytes, TEXTS * EXCERPT_BYTES);
    assert!(list_bytes <= max_list_bytes);
    let counts = summary::take_reads();
    assert_eq!(counts, [0, 0, 0]);
    println!(
        "T35 open open_us={open_us} list_us={list_us} events={} retained_excerpt_bytes={list_bytes} excerpt_limit_bytes={max_list_bytes} inline=0 body_reads={} html_reads={} png_reads={}",
        list.len(),
        counts[0],
        counts[1],
        counts[2]
    );

    within(start);
    let chosen = row(&db, PICK);
    let timer = Instant::now();
    let full = detail(&db, PICK);
    let detail_us = timer.elapsed().as_micros();
    assert!(full.as_ref() == &sample(PICK));
    assert!(chosen.inline().is_none());
    let weak = Arc::downgrade(&full);
    drop(full);
    assert!(weak.upgrade().is_none());
    let counts = summary::take_reads();
    assert_eq!(counts, [1, 1, 0]);
    println!(
        "T35 detail detail_us={detail_us} body_reads={} html_reads={} png_reads={}",
        counts[0], counts[1], counts[2]
    );

    let timer = Instant::now();
    let tail = needle(PICK).to_ascii_uppercase();
    assert_eq!(search(&db, &list, &tail, start), [PICK]);
    let search_us = timer.elapsed().as_micros();
    let counts = summary::take_reads();
    assert_eq!(counts, [TEXTS, 0, 0]);
    println!(
        "T35 tail search_us={search_us} hits=1 slices={} body_reads={} html_reads={} png_reads={}",
        list.len().div_ceil(READ_ROWS),
        counts[0],
        counts[1],
        counts[2]
    );
    let timer = Instant::now();
    let ids = search(&db, &list, "终端", start);
    let source_us = timer.elapsed().as_micros();
    assert!(ids.iter().copied().eq(list.iter().map(|r| r.id)));
    let counts = summary::take_reads();
    assert_eq!(counts, [0, 0, 0]);
    println!(
        "T35 source source_us={source_us} hits={} body_reads={} html_reads={} png_reads={}",
        ids.len(),
        counts[0],
        counts[1],
        counts[2]
    );

    within(start);
    let timer = Instant::now();
    let ReadResult::Thumbnail(pic) = db.read(Read::Thumbnail(list[0].clone()), &allow()).unwrap()
    else {
        panic!()
    };
    let thumbnail_us = timer.elapsed().as_micros();
    assert!(Some(&pic) == sample(EVENTS as u64).image.as_ref());
    drop(pic);
    let counts = summary::take_reads();
    assert_eq!(counts, [0, 0, 1]);
    println!(
        "T35 thumbnail thumbnail_us={thumbnail_us} body_reads={} html_reads={} png_reads={}",
        counts[0], counts[1], counts[2]
    );

    let mut next = db.state.clone();
    let timer = Instant::now();
    Edit::Delete(PICK).apply(&mut next, &db).unwrap();
    db.save(next, || true).unwrap();
    let delete_us = timer.elapsed().as_micros();
    assert!(matches!(
        db.read(Read::Detail(chosen.clone()), &allow()),
        Err(Fault::Expired)
    ));
    let absent: bool = db
        .db
        .query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM events WHERE id=?1)
         AND NOT EXISTS(SELECT 1 FROM content WHERE id=?2)
         AND NOT EXISTS(SELECT 1 FROM content_summary WHERE content_id=?2)",
            params![
                sql(PICK).unwrap(),
                sql(chosen.content_key().unwrap()).unwrap()
            ],
            |r| r.get(0),
        )
        .unwrap();
    assert!(absent);
    assert_eq!(summary::take_reads(), [0, 0, 0]);
    drop(list);
    db.finish().unwrap();
    within(start);

    let timer = Instant::now();
    let (db, dirty) = Database::open(&tmp.file(), &key, ID, false).unwrap();
    let reopen_us = timer.elapsed().as_micros();
    assert!(!dirty && db.state.history.get(PICK).is_none());
    assert_eq!(db.state.history.len(), EVENTS - 1);
    assert!(matches!(
        db.read(Read::Detail(chosen), &allow()),
        Err(Fault::Expired)
    ));
    let counts = summary::take_reads();
    assert_eq!(counts, [0, 0, 0]);
    println!(
        "T35 delete delete_us={delete_us} stale_refused=2 reopen_us={reopen_us} events={} body_reads={} html_reads={} png_reads={}",
        db.state.history.len(),
        counts[0],
        counts[1],
        counts[2]
    );
    assert!(search(&db, &db.state.history.snapshot(), &tail, start).is_empty());
    assert_eq!(summary::take_reads(), [TEXTS - 1, 0, 0]);
    db.finish().unwrap();
    within(start);
    println!(
        "PASS T35 SQLCipher events={EVENTS} unique={EVENTS} deleted=1 after_delete_hits=0 elapsed_ms={}",
        start.elapsed().as_millis()
    );
    Ok(())
}
