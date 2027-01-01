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
