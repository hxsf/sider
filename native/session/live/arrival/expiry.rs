//! §19: synthetic observations in the memory-backed SQL store. No sleeping
//! through a retention interval and no changes to the OS or worker clocks.
use super::*;

fn add(s: &mut Session<Device>, text: &str, due: u64) -> u64 {
    let mut stamp = s.reserve_entry().unwrap();
    stamp.created_ms = due - RETENTION_MS;
    let id = stamp.id;
    s.persist_capture(
        stamp,
        id,
        Snapshot {
            data: Payload::plain(text),
            origin: Origin::Inferred("Notes".into()),
            protected: false,
            complete: false,
        },
        vec![],
        SaveOptions::default(),
    );
    until(s, |s| !s.is_saving());
    assert!(s.row(id).is_some());
    id
}

#[test]
fn t12_expired_repeat_shrinks_before_the_sweep_without_replacing_the_visible_member() {
    let mut s = started(true);
    let due = now_ms() + 60_000;
    add(&mut s, "same", due);
    let head = add(&mut s, "same", due + 30_000);
    s.open(Invocation::default());
    s.select(head);
    let key = s.selected.ready().unwrap();
    assert_eq!(s.matching(), &[head]);
    assert_eq!(s.repeat_count(head), 2);
    add(&mut s, "same", due + 60_000);
    at_wall_time(due, || {
        s.pump();
        assert_eq!(s.count(), 2);
        assert_eq!(s.repeat_count(head), 1);
        assert_eq!(s.selected.ready(), Some(key));
        assert_eq!(s.matching(), &[head]);
        assert_eq!(s.new_items(), 1);
    });
    at_wall_time(due + 30_000, || {
        s.pump();
        assert!(s.matching().is_empty() && s.selected.entry().is_none());
        assert_eq!(s.new_items(), 1);
        assert_eq!(s.submit(Intent::Copy, key), Err(Fault::Expired));
    });
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn t10_clear_search_cannot_restore_a_just_expired_card() {
    let mut s = started(true);
    let due = now_ms() + 60_000;
    let old = add(&mut s, "old", due);
    let keep = add(&mut s, "keep", due + 30_000);
    s.open(Invocation::default());
    s.query = "keep".into();
    s.apply_filter();
    until(&mut s, |s| !s.searching());
    assert_eq!(s.matching(), &[keep]);
    at_wall_time(due, || {
        assert!(s.row(old).is_none());
        s.query.clear();
        s.apply_filter();
        assert_eq!(s.matching(), &[keep]);
    });
}

#[test]
fn t35_expiry_retires_hits_already_sent_from_the_sql_owner() {
    let mut s = started(true);
    let due = now_ms() + 60_000;
    let old = add(&mut s, &format!("{}tail", "x".repeat(800)), due);
    let keep = add(&mut s, "tail", due + 30_000);
    s.open(Invocation::default());
    let (receipts, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    s.query = "tail".into();
    s.apply_filter();
    s.pump();
    let hits = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(&hits.result,
        Ok(Response::Read(Ok(ReadResult::Found {ids, ..}))) if ids == &[keep, old]));
    at_wall_time(due, || {
        deliver.send(hits).unwrap();
        s.pump();
        assert!(!s.searching() && s.selected.entry().is_none());
        assert_eq!(s.matching(), &[keep]);
    });
}

#[test]
fn t12_archive_redraw_retires_a_long_preview_without_promoting_its_sibling() {
    let mut s = started(true);
    let due = now_ms() + 60_000;
    let text = "长记录".repeat(100);
    // Wall-clock order can differ from observation order. The newer
    // representative expires first, leaving a valid but hidden sibling.
    let sibling = add(&mut s, &text, due + 10_000);
    let head = add(&mut s, &text, due);
    s.open(Invocation::default());
    s.open_archive();
    assert_eq!(s.matching(), &[head]);
    assert_eq!(s.repeat_count(head), 2);
    until(&mut s, |s| s.selected_row().is_some());
    s.open_preview();
    until(&mut s, |s| s.output_text().is_some());
    let body = Arc::downgrade(s.selected_row().unwrap().inline().unwrap());
    let key = s.selected.ready().unwrap();
    at_wall_time(due - 1, || {
        assert_eq!(s.expire_visible_history(), Some(Duration::from_millis(1)));
    });
    at_wall_time(due, || {
        // CPUI can issue a scheduled redraw without an intervening pump.
        assert_eq!(s.expire_visible_history(), Some(Duration::from_secs(10)));
        assert_eq!(s.screen, Screen::Cards);
        assert!(s.in_archive() && s.matching().is_empty());
        assert!(s.selected.entry().is_none() && s.preview().is_none());
        assert!(body.upgrade().is_none());
        assert_eq!(s.submit(Intent::Copy, key), Err(Fault::Expired));
        s.refresh();
        assert_eq!(s.matching(), &[sibling]);
        assert!(s.selected.entry().is_none());
    });
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn t14_visible_deadlines_ignore_favorites_and_do_not_arm_when_hidden() {
    let mut s = started(true);
    let due = now_ms() + 60_000;
    let pin = add(&mut s, "pin", due);
    assert_eq!(s.expire_visible_history(), None);
    s.open(Invocation::default());
    s.toggle_favorite(pin);
    until(&mut s, |s| !s.is_saving());
    assert_eq!(s.expire_visible_history(), None);
    add(&mut s, "ordinary", due + 5_000);
    at_wall_time(due, || {
        assert_eq!(s.expire_visible_history(), Some(Duration::from_secs(5)));
        s.dismiss();
        assert_eq!(s.expire_visible_history(), None);
    });
    at_wall_time(due + 5_000, || {
        s.open(Invocation::default());
        assert_eq!(s.matching(), &[pin]);
        assert_eq!(s.saved_count(), 1);
        assert_eq!(s.expire_visible_history(), None);
    });
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn t14_a_pending_edit_does_not_delay_expiry_or_reset_the_group_cutoff() {
    let mut s = started(true);
    let due = now_ms() + 60_000;
    let first = add(&mut s, "first", due);
    let second = add(&mut s, "second", due + 10_000);
    s.open(Invocation::default());
    for id in [first, second] {
        s.set_entry_group(id, Some("项目".into()));
        until(&mut s, |s| !s.is_saving());
    }
    s.filter_group(Some("项目".into()));
    s.select(first);
    let cutoff = s.commit_cutoff();
    add(&mut s, "not yet visible", due + 20_000);
    let (receipts, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    s.toggle_favorite(second);
    let edit = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    at_wall_time(due, || {
        s.pump();
        assert!(s.is_saving() && s.selected.entry().is_none());
        assert_eq!(s.matching(), &[second]);
        assert_eq!(s.current_group(), Some("项目"));
        assert_eq!(s.commit_cutoff(), cutoff);
        deliver.send(edit).unwrap();
        until(&mut s, |s| !s.is_saving());
        assert_eq!(s.matching(), &[second]);
        assert_eq!(s.expire_visible_history(), Some(Duration::from_secs(20)));
        assert_eq!(s.saved_count(), 1);
        assert_eq!(s.new_items(), 0);
    });
}

#[test]
fn t14_expiring_the_only_group_member_leaves_the_query_and_new_items_intact() {
    let mut s = started(true);
    let due = now_ms() + 60_000;
    let expired = add(&mut s, "document A", due);
    let visible = add(&mut s, "document B", due + 20_000);
    s.open(Invocation::default());
    s.set_entry_group(expired, Some("项目".into()));
    until(&mut s, |s| !s.is_saving());
    s.filter_group(Some("项目".into()));
    let cutoff = s.commit_cutoff();
    s.query = "document".into();
    s.apply_filter();
    until(&mut s, |s| !s.searching());
    assert_eq!(s.matching(), &[expired]);
    s.select(expired);
    add(&mut s, "document C", due + 30_000);
    at_wall_time(due, || {
        assert_eq!(s.expire_visible_history(), Some(Duration::from_secs(20)));
        until(&mut s, |s| !s.searching());
        assert_eq!(s.current_group(), None);
        assert_eq!(s.commit_cutoff(), cutoff);
        assert_eq!(s.new_items(), 1);
        assert_eq!(s.query, "document");
        assert_eq!(s.matching(), &[visible]);
        assert!(s.selected.entry().is_none());
        assert_eq!(s.stats(), (0, 0, 0));
    });
}
