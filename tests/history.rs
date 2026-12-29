//! Four limits the experimental in-memory archive must preserve even while
//! results from a previously opened panel are still in flight.
use cliploom::{
    model::{HISTORY_BYTES, HISTORY_LIMIT, History, Policy, Selection},
    platform::{FORMAT_LIMIT, Fault, Origin, Payload},
};
use std::sync::Arc;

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
