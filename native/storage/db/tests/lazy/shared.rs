//! Search charges a shared body once per slice, but each event still
//! carries its own source, visibility and identity. No wall-clock budgets.
use super::*;

fn shared_rows(db: &mut Database) -> Vec<Arc<Entry>> {
    let mut text = "x".repeat(FORMAT_LIMIT - 4);
    text.push_str("TAIL");
    let origin = |id: u64| {
        Origin::Inferred(
            if id.is_multiple_of(2) {
                "Editor"
            } else {
                "Notes"
            }
            .into(),
        )
    };
    let id = add(db, Payload::plain(text), origin(1), false);
    let body = row(db, id).data.clone();
    let mut next = db.state.clone();
    for id in 2..=READ_ROWS as u64 {
        next.history
            .record_body(
                RecordStamp::new(id),
                body.clone(),
                origin(id),
                false,
                vec![],
                None,
            )
            .unwrap();
    }
    db.save(next, || true).unwrap();
    assert_eq!(db.state.history.total_bytes(), FORMAT_LIMIT);
    let rows = db.state.history.snapshot();
    assert_eq!(rows.len(), READ_ROWS);
    assert!(rows.windows(2).all(|pair| !pair[0].same_run(&pair[1])));
    rows
}

#[test]
fn one_shared_body_is_read_once_and_source_matches_stay_per_event() {
    let mut db = Database::create(None, &random().unwrap(), ID, settings()).unwrap();
    let rows = shared_rows(&mut db);
    let expected: Vec<_> = rows.iter().map(|row| row.id).collect();
    summary::take_reads();
    assert_eq!(
        Read::scan_prefix(rows.iter(), false),
        Ok((READ_ROWS, FORMAT_LIMIT))
    );
    assert_eq!(
        Read::Search(rows.clone(), "tail".into()).cost(),
        Ok(FORMAT_LIMIT + 4)
    );
    assert_eq!(found(&db, &rows, "tail"), expected);
    assert_eq!(summary::take_reads(), [1, 0, 0]);

    // A source-only match must neither mark the shared body as matching
    // nor be suppressed when another event's body has already missed.
    let editors: Vec<_> = expected
        .iter()
        .copied()
        .filter(|id| id.is_multiple_of(2))
        .collect();
    assert_eq!(found(&db, &rows, "editor"), editors);
    assert_eq!(summary::take_reads(), [1, 0, 0]);
    assert_eq!(found(&db, &rows[..1], "EDITOR"), [rows[0].id]);
    assert_eq!(summary::take_reads(), [0, 0, 0]);

    let calls = AtomicUsize::new(0);
    let stop: Permit = Arc::new(move || calls.fetch_add(1, Ordering::SeqCst) < 3);
    assert!(matches!(
        db.read(Read::Search(rows.clone(), "tail".into()), &stop),
        Err(Fault::Expired)
    ));
    assert_eq!(summary::take_reads(), [1, 0, 0]);

    // Remove the creating event while a sibling still owns the content.
    let mut next = db.state.clone();
    assert!(next.history.remove(1));
    db.save(next, || true).unwrap();
    assert_eq!(found(&db, &rows, "tail"), &expected[..READ_ROWS - 1]);
    assert_eq!(summary::take_reads(), [1, 0, 0]);

    // A missing event cannot be certified as a miss. Even a retained
    // receipt must allow every live row to be reclaimed after close.
    let ReadResult::Found { ids, misses, .. } = db
        .read(Read::Search(rows.clone(), "not found".into()), &allow())
        .unwrap()
    else {
        panic!("expected search results")
    };
    assert!(ids.is_empty());
    assert_eq!(misses.len(), READ_ROWS - 1);
    assert!(misses.iter().all(|(id, _)| *id != 1));
    drop(rows);
    drop(db);
    assert!(misses.iter().all(|(_, row)| row.upgrade().is_none()));
}

#[test]
fn unique_content_domains_and_mask_rows_keep_their_byte_limits() {
    let mut db = Database::create(None, &random().unwrap(), ID, settings()).unwrap();
    let body = Payload::plain("x".repeat(FORMAT_LIMIT));
    let a = add(&mut db, body.clone(), Origin::Unknown, false);
    let b = add(&mut db, body, Origin::Unknown, true);
    let (a, b) = (row(&db, a), row(&db, b));
    assert_ne!(a.content_key(), b.content_key());
    let mixed = vec![a.clone(), a.clone(), b.clone()];
    assert_eq!(
        Read::scan_prefix(mixed.iter(), false),
        Ok((2, FORMAT_LIMIT))
    );
    let masked = vec![b.clone(), b];
    assert_eq!(
        Read::scan_prefix(masked.iter(), true),
        Ok((1, FORMAT_LIMIT))
    );
    summary::take_reads();
    for over in [
        Read::Search(mixed, "x".into()),
        Read::Search(vec![a; READ_ROWS + 1], "x".into()),
        Read::Mask(masked, "x".into()),
    ] {
        assert!(matches!(db.read(over, &allow()), Err(Fault::TooLarge)));
    }
    assert_eq!(summary::take_reads(), [0, 0, 0]);
}

#[test]
fn underreported_text_length_cannot_bypass_search_budget() {
    let mut db = Database::create(None, &random().unwrap(), ID, settings()).unwrap();
    let id = add(
        &mut db,
        Payload::plain("x".repeat(1000)),
        Origin::Unknown,
        true,
    );
    let original = row(&db, id);
    let mut forged = original.clone();
    let HistoryBody::Stored(meta) = Arc::make_mut(&mut Arc::make_mut(&mut forged).data) else {
        unreachable!()
    };
    meta.text_bytes -= 1;
    let wrong_domain = Arc::new(Entry {
        protected: false,
        ..(*original).clone()
    });
    let stale = Arc::new(Entry {
        committed: original.committed + 1,
        ..(*original).clone()
    });
    summary::take_reads();
    assert!(found(&db, &[stale], "x").is_empty());
    let repeated = Read::Search(vec![original, forged.clone()], "x".into());
    assert_eq!(repeated.cost(), Err(Error::Refused(Fault::Invalid)));
    for invalid in [
        repeated,
        Read::Search(vec![forged.clone()], "x".into()),
        Read::Search(vec![wrong_domain], "x".into()),
        Read::Mask(vec![forged], "x".into()),
    ] {
        assert!(matches!(db.read(invalid, &allow()), Err(Fault::Invalid)));
    }
    assert_eq!(summary::take_reads(), [0, 0, 0]);
}
