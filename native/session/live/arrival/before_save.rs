//! Ordinary and explicit captures through the evaluator and the storage
//! owner. The only external input is the synthetic in-memory board.
use super::*;
use crate::{
    rules::{
        Op, Pin, Sample, Spec, Step as RuleStep,
        book::Change,
        conditions::{Conditions, Field, Test},
    },
    transform::Action,
};

fn classification() -> Spec {
    Spec {
        name: "分组示例".into(),
        hook: Hook::Save,
        conditions: Conditions::default(),
        save: SaveOptions {
            group: "收集".into(),
            plain_text: true,
        },
        steps: vec![],
        stop: false,
    }
}

fn rich(text: &str) -> Payload {
    Payload {
        html: Some(format!("<b>{text}</b>")),
        ..Payload::plain(text)
    }
}

fn enable(s: &mut Session<Device>, spec: Spec, value: &str) -> Pin {
    s.open(Invocation::default());
    s.show_settings();
    s.change_rule(Change::Draft { id: None, spec }).unwrap();
    until(s, |s| !s.updating_rules() && !s.is_saving());
    let id = s.rules().entries.last().unwrap().id;
    let trial = s
        .simulate_rule(
            Change::Publish(id),
            &Sample {
                text: value.into(),
                source: "Fixture".into(),
                ..Default::default()
            },
        )
        .unwrap();
    until(s, |s| s.simulation().is_some());
    assert!(s.simulation().unwrap().positive);
    s.publish_rule(trial).unwrap();
    until(s, |s| s.primed() && !s.is_saving());
    s.dismiss();
    Pin { id, revision: 1 }
}

fn manual(s: &mut Session<Device>, value: &str) {
    s.open(Invocation::default());
    s.begin_edit(false).unwrap();
    s.accept_edit(value).unwrap();
    until(s, |s| s.can_save_copy());
    let key = s.selected.ready().unwrap();
    s.save_copy(key).unwrap();
    assert!(s.is_saving() && s.save_copy(key).is_err());
    until(s, |s| !s.is_saving());
}

#[test]
fn save_without_copy_rules_commits_the_group_and_the_final_representation_together() {
    let mut s = started(true);
    let pin = enable(&mut s, classification(), "分类");
    let (receipts, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    let original = rich("分类");
    publish(&s, original.clone());
    until(&mut s, |s| s.is_saving());
    let reply = receipts.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(s.groups().is_empty() && s.rule_note().is_none() && s.last_saved_event().is_none());
    deliver.send(reply).unwrap();
    until(&mut s, |s| !s.is_saving());
    let e = s.history.get(s.last_saved_event().unwrap()).unwrap();
    assert!(e.group.as_deref() == Some("收集") && !e.favorite);
    assert!(!e.has_html() && e.excerpt() == "分类" && e.applied == [pin]);
    assert_eq!(s.rule_note(), Some("已按保存前规则归组，仅保留纯文本"));
    assert!(s.host.as_ref().unwrap().0.lock().unwrap().1 == original);
    assert_eq!((s.count(), s.save_count(), s.stats()), (1, 1, (1, 0, 0)));
}

#[test]
fn feedback_tracks_the_event_even_after_its_grouped_duplicate_becomes_visible() {
    let mut s = started(true);
    enable(&mut s, classification(), "same");
    for count in 1..=2 {
        publish(&s, rich("same"));
        until(&mut s, |s| s.count() == count && !s.is_saving());
    }
    s.open(Invocation::default());
    let saved = s.capture_notice().unwrap();
    assert!(!saved.1 && saved.0.contains("已按保存前规则归组"));
    assert_eq!(s.repeat_count(42), 2);
    s.toggle_favorite(42);
    until(&mut s, |s| !s.is_saving());
    assert_eq!(s.matching(), [42, 41]);
    s.set_entry_group(41, None);
    until(&mut s, |s| !s.is_saving());
    assert!(s.row(41).unwrap().group.is_none());
    s.delete_entry(41);
    until(&mut s, |s| !s.is_saving());
    assert_eq!(s.matching(), [42]);
    assert_eq!(s.capture_notice(), Some(saved));
    // An own-publication echo already retired the clipboard generation.
    // The delayed write receipt cannot re-announce a deleted history row.
    let write = queued_rewrite(&mut s);
    s.observe(Ok(Observation::Skipped(3, Fault::Expired)));
    assert!(s.latest.is_none() && s.capture_notice() == Some(saved));
    s.delete_entry(42);
    assert!(s.capture_notice().is_none());
    s.receive(Message::Wrote(write, Verified::Written(3)));
    assert!(!s.rewrite_in_flight());
    until(&mut s, |s| !s.is_saving());
    assert!(s.capture_notice().is_none() && s.groups().is_empty());
    assert_eq!((s.count(), s.save_count()), (0, 2));
}

#[test]
fn feedback_retires_only_on_committed_group_changes() {
    let mut s = started(true);
    enable(&mut s, classification(), "sample");
    for change in 0..3 {
        publish(&s, rich("sample"));
        until(&mut s, |s| s.count() == change + 1 && !s.is_saving());
        s.open(Invocation::default());
        let saved = s.capture_notice().unwrap();
        assert!(!saved.1 && saved.0.contains("已按保存前规则归组"));
        let id = s.last_saved_event().unwrap();
        match change {
            0 => s.set_entry_group(id, Some("移动".into())),
            1 => s.rename_group("收集", "改名"),
            _ => s.dissolve_group("收集"),
        }
        assert!(s.is_saving());
        assert_eq!(s.capture_notice(), Some(saved));
        until(&mut s, |s| !s.is_saving());
        assert_ne!(s.row(id).unwrap().group.as_deref(), Some("收集"));
        assert!(s.capture_notice().is_none());
    }
}

#[test]
fn feedback_declined_format_cannot_announce_a_previous_save() {
    let mut s = started(true);
    enable(&mut s, classification(), "first");
    publish(&s, rich("first"));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    let saved = s.capture_notice().unwrap();
    assert!(saved.0.contains("已按保存前规则归组"));
    s.observe(Ok(Observation::Unchanged));
    assert_eq!(s.capture_notice(), Some(saved));
    // A genuine rejection at the input limit, before the rules are even run.
    publish(
        &s,
        Payload {
            html: Some("x".repeat(FORMAT_LIMIT + 1)),
            ..Payload::plain("second")
        },
    );
    until(&mut s, |s| s.capture_issue == Some(Fault::TooLarge));
    assert_eq!(s.capture_notice(), Some((Fault::TooLarge.message(), true)));
    assert!(s.rule_note().is_none());
    for fault in [Fault::Sensitive, Fault::Unsupported] {
        let count = s.count();
        publish(&s, rich("another"));
        until(&mut s, |s| s.count() == count + 1 && !s.is_saving());
        assert_eq!(s.capture_notice(), Some(saved));
        s.observe(Ok(Observation::Skipped(81, fault)));
        assert_eq!(s.capture_notice(), Some((fault.message(), true)));
        assert!(s.rule_note().is_none());
    }
    assert_eq!((s.save_count(), s.stats()), (3, (4, 0, 0)));
}

fn queued_rewrite(s: &mut Session<Device>) -> u64 {
    // Model the interval between handing a Windows write to the worker
    // and receiving its reply. No OS board or platform capability is used.
    let id = s.serial();
    s.automation.allow_writeback = true;
    s.live.ongoing = Some(InFlight {
        id,
        grant: Arc::new(AtomicBool::new(true)),
        notice: Some(s.epoch().lease()),
    });
    id
}

#[test]
fn feedback_older_image_refused_by_the_writer_cannot_override_newer_text() {
    let mut s = started(true);
    enable(&mut s, classification(), "first");
    let decoder = picture::hold_decoder();
    publish(&s, picture::fixture());
    until(&mut s, |s| s.live.observations.contains_key(&41));
    publish(&s, rich("most recent"));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    let recent = s.capture_notice().unwrap();
    assert!(recent.0.contains("已按保存前规则归组"));
    drop(decoder);
    // Force expiration after the earlier decoder completes but before
    // the real storage owner admits the result. No system clock changes.
    let mut done = s
        .workers
        .messages
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    let Message::Processed(result) = &mut done else {
        panic!("expected image")
    };
    let Purpose::Capture { stamp, .. } = &mut result.purpose else {
        unreachable!()
    };
    assert_eq!(stamp.id, 41);
    stamp.created_ms = now_ms().saturating_sub(RETENTION_MS);
    s.receive(done);
    assert!(s.is_saving());
    until(&mut s, |s| !s.is_saving());
    assert_eq!(s.latest, Some((3, 42)));
    assert!(s.message.is_none() && s.capture_issue.is_none());
    assert_eq!(s.capture_notice(), Some(recent));
    assert_eq!((s.save_count(), s.stats()), (1, (2, 0, 0)));
}

#[test]
fn feedback_current_writer_refusal_is_visible_until_the_next_capture() {
    let mut s = started(true);
    publish(&s, Payload::plain("previous"));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    s.open(Invocation::default());
    let mut stamp = s.reserve_entry().unwrap();
    stamp.created_ms = now_ms().saturating_sub(RETENTION_MS);
    s.local.capture = Some(3);
    s.live.note = Some("已按复制规则处理");
    s.persist_capture(
        stamp,
        3,
        Snapshot {
            data: Payload::plain("expired"),
            origin: Origin::Unknown,
            protected: false,
            complete: false,
        },
        vec![],
        Default::default(),
    );
    until(&mut s, |s| !s.is_saving());
    assert_eq!(s.save_count(), 1);
    assert_eq!(s.capture_issue, Some(Fault::Expired));
    let refused = crate::storage::Error::Refused(Fault::Expired).message();
    assert_eq!(s.capture_notice(), Some((refused, true)));
    assert!(s.local.capture.is_none() && s.live.pending.is_none());
    s.delete_entry(41);
    until(&mut s, |s| !s.is_saving());
    assert_eq!(s.count(), 0);
    assert_eq!(s.capture_notice(), Some((refused, true)));
    publish(&s, Payload::plain("new"));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    assert!(s.message.is_none() && s.capture_notice().is_none());
    assert_eq!(s.history.get(43).unwrap().excerpt(), "new");
}

#[test]
fn feedback_late_write_must_settle_the_slot_without_replacing_a_newer_decision() {
    let mut s = started(true);
    enable(&mut s, classification(), "recent");
    let id = queued_rewrite(&mut s);
    publish(&s, rich("recent"));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    let recent = s.capture_notice().unwrap();
    assert!(recent.0.contains("已按保存前规则归组"));
    s.receive(Message::Wrote(id, Verified::Unknown));
    assert!(!s.rewrite_in_flight() && !s.automation.allow_writeback);
    assert_eq!(s.capture_notice(), Some(recent));
    for status in [
        Verified::Failed(Fault::Unsupported),
        Verified::Partial,
        Verified::Replaced,
    ] {
        let id = queued_rewrite(&mut s);
        s.observe(Ok(Observation::Skipped(9, Fault::Sensitive)));
        s.receive(Message::Wrote(id, status));
        assert!(!s.rewrite_in_flight());
        assert_eq!(s.capture_notice(), Some((Fault::Sensitive.message(), true)));
        assert_eq!(s.automation.allow_writeback, status != Verified::Partial);
    }
    assert_eq!(s.stats(), (1, 0, 0));
}

#[test]
fn feedback_self_notification_preserves_the_receipt_but_not_across_a_reader_pause() {
    let mut s = started(true);
    for early in [true, false] {
        let id = queued_rewrite(&mut s);
        let own = Ok(Observation::Skipped(1, Fault::Expired));
        if early {
            s.observe(own);
        }
        s.receive(Message::Wrote(id, Verified::Written(1)));
        if !early {
            s.observe(Ok(Observation::Skipped(1, Fault::Expired)));
        }
        assert_eq!(s.rule_note(), Some("历史和剪贴板已分别处理"));
    }
    let id = queued_rewrite(&mut s);
    let pause = s
        .watch_lease
        .as_ref()
        .unwrap()
        .revoke_current(Fault::ReadDenied)
        .unwrap();
    s.receive(Message::ReadDenied(pause));
    s.receive(Message::Wrote(id, Verified::Unknown));
    assert!(!s.rewrite_in_flight() && !s.automation.allow_writeback);
    assert_eq!(s.recording, Recording::Paused);
    assert_eq!(
        s.capture_notice(),
        Some((Fault::ReadDenied.message(), true))
    );
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn feedback_current_unknown_is_shown_but_revoked_success_is_not() {
    let mut s = started(true);
    let id = queued_rewrite(&mut s);
    s.receive(Message::Wrote(id, Verified::Unknown));
    assert!(!s.automation.allow_writeback && !s.rewrite_in_flight());
    assert_eq!(s.rule_note(), Some("未能核对写入结果，本次回写已停用"));
    let id = queued_rewrite(&mut s);
    s.live.note = None;
    // Reader revokes a lease before the coordinator sees its control.
    s.epoch().revoke();
    s.receive(Message::Wrote(id, Verified::Written(1)));
    assert!(!s.rewrite_in_flight() && s.capture_notice().is_none());
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn explicit_save_skips_copy_and_pausing_keeps_the_mandatory_guard() {
    let mut s = started(true);
    enable(&mut s, classification(), "mixed");
    enable(
        &mut s,
        Spec {
            name: "大写".into(),
            hook: Hook::Copy,
            conditions: Conditions::default(),
            steps: vec![RuleStep::new(Op::Transform(Action::Upper))],
            ..Default::default()
        },
        "mixed",
    );
    publish(&s, Payload::plain("mixed"));
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    let captured = s.history.get(s.last_saved_event().unwrap()).unwrap();
    assert_eq!(captured.excerpt(), "MIXED");
    assert_eq!(captured.group.as_deref(), Some("收集"));
    manual(&mut s, "mixed");
    assert_eq!(s.message, Some("已另存到历史并归组 · 系统剪贴板未改变"));
    let saved = s.history.get(s.last_saved_event().unwrap()).unwrap();
    assert_eq!(saved.excerpt(), "mixed");
    assert!(saved.origin == Origin::Manual && saved.applied.is_empty());
    assert!(!saved.favorite && saved.group.as_deref() == Some("收集"));
    enable(
        &mut s,
        Spec {
            name: "禁止保存".into(),
            hook: Hook::Block,
            conditions: Conditions {
                tests: vec![Test {
                    field: Field::Contains,
                    value: "阻断".into(),
                    not: false,
                }],
                ..Default::default()
            },
            steps: vec![],
            ..Default::default()
        },
        "阻断",
    );
    s.open(Invocation::default());
    s.show_settings();
    s.change_rule(Change::Pause(true)).unwrap();
    until(&mut s, |s| s.primed() && !s.is_saving());
    publish(&s, rich("preserved"));
    until(&mut s, |s| s.count() == 3 && !s.is_saving());
    let paused = s.history.get(s.last_saved_event().unwrap()).unwrap();
    assert!(paused.has_html() && paused.group.is_none() && paused.applied.is_empty());
    publish(&s, Payload::plain("阻断"));
    until(&mut s, |s| s.rule_note() == Some("已按规则跳过保存"));
    manual(&mut s, "阻断");
    assert_eq!(s.message, Some("已按规则阻止另存"));
    assert_eq!((s.count(), s.save_count(), s.stats()), (3, 3, (3, 0, 0)));
    assert_eq!(s.send_attempt_count, 0);
}

#[test]
fn images_keep_their_encoding_and_a_completed_decision_cannot_cross_lock() {
    let mut s = started(true);
    enable(&mut s, classification(), "分类");
    publish(&s, picture::fixture());
    until(&mut s, |s| s.count() == 1 && !s.is_saving());
    let row = s.history.get(s.last_saved_event().unwrap()).unwrap();
    assert!(row.picture_meta().is_some() && row.group.as_deref() == Some("收集"));
    assert!(row.applied.is_empty() && !row.favorite);
    assert_eq!(s.rule_note(), Some("已按保存前规则归组"));
    s.observed_copy(
        3,
        Snapshot {
            data: rich("late"),
            origin: Origin::Unknown,
            protected: false,
            complete: false,
        },
    );
    let late = s
        .workers
        .messages
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    assert!(matches!(&late, Message::Processed(done) if !done.outcome.save.is_empty()));
    s.native_event(NativeEvent::Lock);
    s.receive(late);
    until(&mut s, |s| !s.is_saving());
    assert!(!s.visible && s.groups().is_empty());
    assert_eq!((s.count(), s.save_count(), s.stats()), (0, 1, (1, 0, 0)));
}

#[test]
fn an_unexpected_save_result_cannot_enter_temporary_history_or_arm_a_rewrite() {
    let mut s = started(false);
    for save in [
        SaveOptions {
            group: "only-group".into(),
            plain_text: false,
        },
        SaveOptions {
            group: String::new(),
            plain_text: true,
        },
    ] {
        // A deliberately inconsistent result below the normal publication gate.
        let stamp = s.reserve_entry().unwrap();
        let lease = s.monitored_lease().unwrap();
        let mut done = Job {
            lease,
            env: s.environment(),
            input: Input {
                data: Arc::new(Payload::plain("unapproved")),
                source: Origin::Unknown,
                target: None,
                answers: vec![],
            },
            purpose: Purpose::Capture {
                stamp,
                generation: stamp.id,
                protected: false,
                deadline: Instant::now() + OP_LIMIT,
            },
        }
        .process()
        .unwrap();
        done.outcome.save = save;
        done.outcome.system = Some(Arc::new(Payload::plain("not for publication")));
        s.local.capture = Some(stamp.id);
        s.live.observations.insert(stamp.id, 1);
        s.accept_processed(done);
        assert_eq!(s.rule_note(), Some("已按规则跳过保存"));
        assert_eq!((s.count(), s.save_count(), s.stats()), (0, 0, (0, 0, 0)));
        assert!(s.live.pending.is_none() && !s.library_available());
    }
}
