//! History limits, restoration and snapshot isolation.
use cliploom::{
    model::{
        Entry, HISTORY_BYTES, HISTORY_LIMIT, History, PERSISTENT_BYTES, PERSISTENT_LIMIT, Policy,
        RETENTION_MS, Selection, now_ms,
    },
    platform::{FORMAT_LIMIT, Fault, Origin, Payload},
};
use std::{sync::Arc, time::Instant};

fn row(id: u64, created_ms: u64, favorite: bool) -> Arc<Entry> {
    Arc::new(Entry {
        id,
        committed: id,
        data: cliploom::model::HistoryBody::resident(Payload::plain("sample")),
        origin: Origin::Verified("Editor".into()),
        seen: Instant::now(),
        protected: false,
        created_ms,
        favorite,
        group: None,
        applied: vec![],
    })
}

#[test]
fn a_local_excerpt_is_bounded_on_utf8_but_never_replaces_a_complete_payload() {
    let mut h = History::default();
    let text = format!("{}界后半段", "a".repeat(511));
    let body = Payload {
        text,
        html: Some("<b>正文</b>".into()),
        image: None,
    };
    let id = h.insert(body.clone(), Origin::Unknown, false).unwrap();
    let row = h.get(id).unwrap();
    assert_eq!(row.excerpt(), "a".repeat(511));
    assert_eq!(row.text_bytes(), body.text.len());
    assert_eq!(row.html_bytes(), body.html.as_ref().map(String::len));
    assert!(row.has_html() && row.picture_meta().is_none() && row.content_key().is_none());
    assert_eq!(row.size(), body.size());
    assert!(row.inline().unwrap().as_ref() == &body);
    assert!(matches!(
        row.hydrated(Arc::new(Payload::plain(row.excerpt()))),
        Err(Fault::Invalid)
    ));
    assert!(row.hydrated(Arc::new(body)).is_ok());
}

#[test]
fn content_is_shared_only_across_equal_formats_and_privacy_scopes() {
    let mut h = History::persistent();
    let verified = Origin::Verified("Editor".into());
    let rich = |markup: &str| Payload {
        image: None,
        text: "sample".into(),
        html: Some(markup.into()),
    };
    let a = h
        .insert(rich("<b>sample</b>"), verified.clone(), false)
        .unwrap();
    let b = h
        .insert(rich("<b>sample</b>"), verified.clone(), false)
        .unwrap();
    let c = h
        .insert(
            rich("<b>sample</b>"),
            Origin::Inferred("Editor".into()),
            false,
        )
        .unwrap();
    let d = h
        .insert(rich("<i>sample</i>"), verified.clone(), false)
        .unwrap();
    let e = h
        .insert(Payload::plain("sample"), verified.clone(), false)
        .unwrap();
    let f = h.insert(Payload::plain("sample"), verified, true).unwrap();
    let get = |id| h.get(id).unwrap();
    assert_eq!(
        h.snapshot().iter().map(|r| r.id).collect::<Vec<_>>(),
        [f, e, d, c, b, a]
    );
    assert!(Arc::ptr_eq(&get(a).data, &get(b).data));
    assert!(get(a).same_run(get(b)));
    assert!(Arc::ptr_eq(&get(b).data, &get(c).data));
    assert!(!get(b).same_run(get(c)));
    assert!(!Arc::ptr_eq(&get(a).data, &get(d).data));
    assert!(!get(a).same_run(get(d)));
    assert!(!Arc::ptr_eq(&get(e).data, &get(f).data));
    assert!(!get(e).same_run(get(f)));
    let rich_bytes = get(a).data.size();
    let weak = Arc::downgrade(&get(a).data);
    let bytes = 2 * rich_bytes + 2 * get(e).data.size();
    assert_eq!(h.total_bytes(), bytes);
    assert!(h.remove(a));
    assert!(!h.remove(a));
    assert_eq!(h.total_bytes(), bytes);
    assert!(h.get(a).is_none());
    assert!(h.get(b).is_some());
    assert!(h.remove(c));
    assert!(weak.upgrade().is_some());
    assert!(h.remove(b));
    assert!(weak.upgrade().is_none());
    assert_eq!(h.total_bytes(), bytes - rich_bytes);
}

#[test]
fn favorites_and_groups_edit_individual_events_and_leave_snapshots_untouched() {
    let mut transient = History::default();
    let id = transient
        .insert(Payload::plain("a"), Origin::Unknown, false)
        .unwrap();
    assert!(!transient.is_persistent());
    assert_eq!(transient.set_favorite(id, true), Err(Fault::Denied));
    assert_eq!(
        transient.set_group(id, Some("group".into())),
        Err(Fault::Denied)
    );
    assert!(!transient.prune(u64::MAX));

    let now = now_ms();
    let mut h = History::from_parts(7, vec![row(5, now, false), row(2, now, false)]).unwrap();
    let snapshot = h.clone();
    let group = "组".repeat(64);
    h.set_group(5, Some(format!(" {group} "))).unwrap();
    for invalid in [
        String::new(),
        "  ".into(),
        "\n组".into(),
        "a\0b".into(),
        "组".repeat(65),
    ] {
        assert_eq!(h.set_group(5, Some(invalid)), Err(Fault::Invalid));
    }
    assert_eq!(h.get(5).unwrap().group.as_ref(), Some(&group));
    assert!(!h.get(5).unwrap().favorite);
    assert!(!h.get(5).unwrap().same_run(h.get(2).unwrap()));
    assert!(!h.get(2).unwrap().favorite);
    assert!(!snapshot.get(5).unwrap().favorite);
    assert!(snapshot.get(5).unwrap().group.is_none());
    assert!(Arc::ptr_eq(
        &h.get(2).unwrap().data,
        &h.get(5).unwrap().data
    ));
    h.set_favorite(5, true).unwrap();
    h.set_group(5, None).unwrap();
    assert!(h.get(5).unwrap().group.is_none());
    assert!(h.get(5).unwrap().favorite);
    h.set_group(5, Some("组".into())).unwrap();
    h.set_favorite(5, false).unwrap();
    assert_eq!(h.get(5).unwrap().group.as_deref(), Some("组"));
    h.set_group(2, Some("组".into())).unwrap();
    assert!(h.get(5).unwrap().same_run(h.get(2).unwrap()));
    h.set_favorite(5, true).unwrap();
    h.clear_unstarred();
    assert_eq!(h.len(), 1);
    assert_eq!(h.total_bytes(), "sample".len());
    assert_eq!(h.get(5).unwrap().group.as_deref(), Some("组"));
    assert!(h.get(2).is_none());
    assert_eq!(h.set_favorite(2, true), Err(Fault::Expired));
    assert!(h.remove(5));
    assert!(h.is_empty());
    assert_eq!(h.total_bytes(), 0);
    assert_eq!(snapshot.len(), 2);
    let mut resumed = History::from_parts(h.newest(), h.snapshot()).unwrap();
    assert_eq!(
        resumed.insert(Payload::plain("x"), Origin::Unknown, false),
        Ok(8)
    );
}

#[test]
fn grouping_does_not_change_ordinary_expiry_or_count_limits() {
    let now = now_ms();
    let mut h = History::from_parts(2, vec![row(2, now, true), row(1, now, false)]).unwrap();
    for id in [1, 2] {
        h.set_group(id, Some("同组".into())).unwrap();
    }
    assert!(!h.prune(now + RETENTION_MS - 1));
    assert!(h.prune(now + RETENTION_MS));
    assert!(h.get(1).is_none());
    assert_eq!(h.get(2).unwrap().group.as_deref(), Some("同组"));
    assert!(h.get(2).unwrap().favorite);

    let limit = PERSISTENT_LIMIT as u64;
    let rows = (1..=limit).rev().map(|id| row(id, now, false)).collect();
    let mut h = History::from_parts(limit, rows).unwrap();
    h.set_group(1, Some("旧记录".into())).unwrap();
    h.insert(Payload::plain("new"), Origin::Unknown, false)
        .unwrap();
    assert_eq!(h.len(), PERSISTENT_LIMIT);
    assert!(h.get(1).is_none() && h.get(2).is_some());
}

#[test]
fn expiry_and_count_apply_to_unstarred_events_in_observation_order() {
    let now = now_ms();
    let old = now - RETENTION_MS;
    let mut h = History::from_parts(
        8,
        vec![row(7, old, false), row(5, now, false), row(1, old, true)],
    )
    .unwrap();
    assert!(h.get(7).is_none());
    assert!(h.get(1).is_some());
    h.set_favorite(1, false).unwrap();
    assert!(h.get(1).is_none());
    assert!(!h.prune(now + RETENTION_MS - 1));
    assert!(h.prune(now + RETENTION_MS));
    assert!(h.is_empty());
    assert_eq!(h.newest(), 8);

    let last = PERSISTENT_LIMIT as u64 + 2;
    let rows = (1..=last).rev().map(|id| row(id, now, id == 1)).collect();
    let mut h = History::from_parts(last, rows).unwrap();
    assert_eq!(h.len(), PERSISTENT_LIMIT + 1);
    assert_eq!(h.count_after(1), PERSISTENT_LIMIT);
    assert!(h.get(1).is_some());
    assert!(h.get(2).is_none());
    assert!(h.get(3).is_some());
    h.insert(Payload::plain("new"), Origin::Unknown, false)
        .unwrap();
    assert!(h.get(1).is_some());
    assert!(h.get(3).is_none());
    h.set_favorite(1, false).unwrap();
    assert!(h.get(1).is_none());
    assert_eq!(h.len(), PERSISTENT_LIMIT);
}

#[test]
fn restore_rejects_invalid_rows_instead_of_silently_reordering_or_repairing_them() {
    let now = now_ms();
    let mut h = History::from_parts(0, vec![]).unwrap();
    assert!(h.is_persistent());
    assert_eq!(h.insert(Payload::plain("x"), Origin::Unknown, false), Ok(1));
    for invalid in [
        vec![row(0, now, false)],
        vec![row(3, now, false)],
        vec![row(2, now, true), row(2, now, false)],
        vec![row(1, now, false), row(2, now, false)],
        vec![row(1, 0, true)],
        vec![row(1, u64::MAX, false)],
    ] {
        assert!(matches!(
            History::from_parts(2, invalid),
            Err(Fault::Invalid)
        ));
    }
    let mut unstarred = row(1, now, false);
    Arc::make_mut(&mut unstarred).group = Some("group".into());
    let loaded = History::from_parts(1, vec![unstarred]).unwrap();
    assert!(!loaded.get(1).unwrap().favorite);
    assert_eq!(loaded.get(1).unwrap().group.as_deref(), Some("group"));
    let mut malformed = row(1, now, true);
    Arc::make_mut(&mut malformed).group = Some("invalid\n".into());
    assert!(matches!(
        History::from_parts(1, vec![malformed]),
        Err(Fault::Invalid)
    ));
    let bare = row(1, now, false);
    let mut cross_scope = row(2, now, true);
    Arc::make_mut(&mut cross_scope).protected = true;
    Arc::make_mut(&mut cross_scope).data = bare.data.clone();
    assert!(matches!(
        History::from_parts(2, vec![cross_scope, bare]),
        Err(Fault::Invalid)
    ));
    let mut protected = row(1, now, false);
    let entry = Arc::make_mut(&mut protected);
    entry.protected = true;
    entry.data = cliploom::model::HistoryBody::resident(Payload {
        text: "sample".into(),
        html: Some("markup".into()),
        image: None,
    });
    assert!(matches!(
        History::from_parts(1, vec![protected]),
        Err(Fault::Sensitive)
    ));
    let mut full = History::from_parts(u64::MAX, vec![]).unwrap();
    assert_eq!(
        full.insert(Payload::plain("x"), Origin::Unknown, false),
        Err(Fault::TooLarge)
    );
    assert!(full.is_empty());
}

#[test]
fn capacity_evicts_ordinary_rows_first_and_never_spends_a_serial_on_failure() {
    let mut h = History::persistent();
    let ordinary = h
        .insert(Payload::plain("old"), Origin::Unknown, false)
        .unwrap();
    for i in 0..(PERSISTENT_BYTES / (2 * FORMAT_LIMIT)) {
        let payload = Payload {
            image: None,
            text: format!("{i:08}{}", "b".repeat(FORMAT_LIMIT - 8)),
            html: Some("a".repeat(FORMAT_LIMIT)),
        };
        let id = h.insert(payload, Origin::Unknown, false).unwrap();
        h.set_favorite(id, true).unwrap();
    }
    assert!(h.get(ordinary).is_none());
    assert_eq!(h.total_bytes(), PERSISTENT_BYTES);
    let high = h.newest();
    assert_eq!(
        h.insert(Payload::plain("x"), Origin::Unknown, false),
        Err(Fault::TooLarge)
    );
    assert_eq!(h.newest(), high);
    assert_eq!(h.total_bytes(), PERSISTENT_BYTES);
    assert!(h.snapshot().iter().all(|e| e.favorite));
    let mut oversized = h.snapshot();
    oversized.push(row(ordinary, now_ms(), true));
    assert!(matches!(
        History::from_parts(high, oversized),
        Err(Fault::TooLarge)
    ));
    assert!(h.remove(high));
    assert_eq!(
        h.insert(Payload::plain("x"), Origin::Unknown, false),
        Ok(high + 1)
    );
}

#[test]
fn a_frozen_order_never_reuses_an_evicted_or_cleared_id() {
    let mut rows = History::default();
    for i in 0..HISTORY_LIMIT {
        let id = rows
            .insert(Payload::plain(i.to_string()), Origin::Unknown, false)
            .unwrap();
        assert_eq!(id, i as u64 + 1);
    }
    let expired = Arc::downgrade(rows.get(1).unwrap());
    let frozen = rows.snapshot().iter().map(|v| v.id).collect::<Vec<_>>();
    assert_eq!(frozen.first(), Some(&rows.newest()));
    let next = rows
        .insert(Payload::plain("0"), Origin::Unknown, false)
        .unwrap();
    assert_eq!(rows.len(), HISTORY_LIMIT);
    assert!(expired.upgrade().is_none());
    assert!(!frozen.contains(&next));
    rows.clear();
    assert!(rows.is_empty());
    assert!(frozen.iter().all(|id| rows.get(*id).is_none()));
    assert!(
        rows.insert(Payload::plain("0"), Origin::Unknown, true)
            .unwrap()
            > next
    );
}

#[test]
fn the_history_budget_counts_text_and_markup_and_rejects_oversize_atomically() {
    let mut rows = History::default();
    assert_eq!(HISTORY_BYTES, 4 * FORMAT_LIMIT);
    let body = || Payload {
        image: None,
        text: "a".repeat(FORMAT_LIMIT),
        html: Some("b".repeat(FORMAT_LIMIT)),
    };
    for _ in 0..2 {
        rows.insert(body(), Origin::Unknown, false).unwrap();
    }
    assert_eq!(
        rows.insert(
            Payload::plain("c".repeat(HISTORY_BYTES + 1)),
            Origin::Unknown,
            false
        ),
        Err(Fault::TooLarge)
    );
    assert_eq!(rows.len(), 2);
    let three = rows
        .insert(Payload::plain("字"), Origin::Unknown, false)
        .unwrap();
    assert_eq!(three, 3);
    assert_eq!(rows.len(), 2);
    assert!(rows.get(1).is_none());
    assert_eq!(rows.get(2).unwrap().data.size(), HISTORY_BYTES / 2);
    assert_eq!(rows.get(3).unwrap().data.size(), 3);
    rows.clear();
    for _ in 0..2 {
        rows.insert(body(), Origin::Unknown, false).unwrap();
    }
    assert_eq!(rows.len(), 2);
}

#[test]
fn protection_limits_the_encoded_size_before_expanding_a_match() {
    let one = Policy {
        mask: Some("a".into()),
        ..Default::default()
    };
    let bytes = FORMAT_LIMIT / "•••".len();
    let safe = one.protect(Payload::plain("a".repeat(bytes))).unwrap();
    assert_eq!(safe.size(), bytes * "•••".len());
    assert!(matches!(
        one.protect(Payload::plain("a".repeat(bytes + 1))),
        Err(Fault::TooLarge)
    ));
    assert!(matches!(
        one.protect(Payload::plain("字".repeat(FORMAT_LIMIT / 3 + 1))),
        Err(Fault::TooLarge)
    ));
}

#[test]
fn reselecting_the_same_row_never_rearms_a_spent_preview() {
    let mut selection = Selection::default();
    selection.begin();
    selection.select(Some(5));
    let first = selection.ready().unwrap();
    assert!(selection.claim(first).is_ok());
    assert_eq!(selection.claim(first), Err(Fault::Expired));
    assert!(selection.ready().is_none());
    selection.select(Some(5));
    let second = selection.ready().unwrap();
    assert_eq!(first.entry, second.entry);
    assert_eq!(first.session, second.session);
    assert_ne!(first.revision, second.revision);
    assert_eq!(selection.claim(first), Err(Fault::Expired));
    selection.begin();
    selection.select(Some(5));
    assert_ne!(selection.ready().unwrap().session, second.session);
    assert_eq!(selection.claim(second), Err(Fault::Expired));
}
