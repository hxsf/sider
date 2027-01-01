//! Windows-only coordinator path. Rig uses the real workers and an in-memory
//! SQLCipher library, but no native clipboard, window or input dispatch.
use super::{
    rules::{apply, enable},
    *,
};
use cliploom::{
    rules::{
        Hook, Op, Route, SaveOptions, Spec, Step,
        book::Change,
        conditions::{Conditions, Field, Test},
    },
    transform::Action,
};

const INPUT: &str = "  A  \n  A  \n B ";
const HISTORY: &str = "  A  \n B ";
const SYSTEM: &str = "a\na\nb";

fn configure(mut r: Rig) -> Rig {
    assert!(!r.app.can_writeback());
    r.enable();
    r.app.show_settings();
    let spec = Spec {
        name: "Separate outputs".into(),
        hook: Hook::Copy,
        conditions: Conditions::default(),
        steps: [
            (Action::Deduplicate, Route::History),
            (Action::TrimLines, Route::System),
            (Action::Lower, Route::System),
        ]
        .map(|(a, route)| Step {
            route,
            ..Step::new(Op::Transform(a))
        })
        .to_vec(),
        stop: false,
        save: SaveOptions::default(),
    };
    enable(&mut r, spec, INPUT);
    assert!(r.app.can_writeback() && !r.app.writeback_enabled());
    assert_eq!(r.app.stats(), (0, 0, 0));
    r
}

fn arm(r: &mut Rig) {
    r.app.set_writeback(true).unwrap();
    r.app.dismiss();
    r.ready();
    assert!(r.app.writeback_enabled() && !r.app.visible);
}

fn no_write(r: &Rig, text: &str) {
    let b = r.host.0.lock().unwrap();
    assert_eq!(b.text, text);
    assert!(b.last.is_none());
    assert_eq!(
        (b.writes, r.app.stats().1, r.app.verified_writes()),
        (0, 0, 0)
    );
    assert_eq!(r.app.sent_count, 0);
}

#[test]
fn explicit_opt_in_combines_system_steps_once_without_recapturing_our_generation() {
    let mut r = configure(Rig::new());
    r.app.dismiss();
    r.publish(INPUT);
    no_write(&r, INPUT);
    r.app.open(Invocation::default());
    assert_eq!(
        r.app.selected_row().unwrap().inline().unwrap().text,
        HISTORY
    );

    r.app.show_settings();
    arm(&mut r);
    let base = r.host.0.lock().unwrap().generation;
    r.publish(INPUT);
    r.until(|s| s.rule_note() == Some("历史和剪贴板已分别处理"));
    {
        let b = r.host.0.lock().unwrap();
        assert_eq!(b.generation, base + 2);
        assert_eq!(b.writes, 1);
        assert_eq!(b.last, Some((SYSTEM.into(), WriteMode::Rule)));
    }
    assert!(!r.app.visible);
    r.app.open(Invocation::default());
    assert_eq!(
        r.app.selected_row().unwrap().inline().unwrap().text,
        HISTORY
    );

    // The owned generation must retire the previous observation without
    // reading a new body. A pending metadata-only field proof lets us wait
    // for that retirement even if the notification arrives after the write.
    (r.signal)(NativeEvent::Changed);
    if let Ok(token) = r.app.request_field_paste() {
        r.until(|s| !s.field_pending(token));
    }
    assert_eq!(r.app.request_field_paste(), Err(Fault::Unavailable));
    assert_eq!(r.app.count(), 2);
    assert_eq!(r.app.verified_writes(), 1);
    assert_eq!(r.app.stats(), (2, 1, 0));
    assert_eq!(r.app.sent_count, 0);
    let b = r.host.0.lock().unwrap();
    assert_eq!((b.reads, b.writes), (2, 1));
}

#[test]
fn saving_the_deduplicated_history_does_not_retarget_or_repeat_system_output() {
    let mut r = configure(Rig::new());
    enable(
        &mut r,
        Spec {
            name: "Archive".into(),
            hook: Hook::Save,
            conditions: Conditions {
                tests: vec![Test {
                    field: Field::Regex,
                    value: r"^  A  \n B $".into(),
                    not: false,
                }],
                ..Conditions::default()
            },
            steps: vec![],
            stop: true,
            save: SaveOptions {
                group: "Read".into(),
                plain_text: true,
            },
        },
        INPUT,
    );
    arm(&mut r);
    r.publish(INPUT);
    r.until(|s| s.rule_note() == Some("历史和剪贴板已分别处理"));
    r.app.open(Invocation::default());
    let row = r.app.selected_row().unwrap();
    assert_eq!(row.group.as_deref(), Some("Read"));
    assert_eq!(row.inline().unwrap().text, HISTORY);
    assert_eq!(r.app.saved_count(), 0);
    assert_eq!(r.app.stats(), (1, 1, 0));
    let b = r.host.0.lock().unwrap();
    assert_eq!(b.writes, 1);
    assert_eq!(b.last, Some((SYSTEM.into(), WriteMode::Rule)));
}

#[test]
fn blocked_copy_never_rewrites_and_pausing_ordinary_rules_keeps_the_exclusion() {
    let mut r = configure(Rig::new());
    let prevent = Spec {
        name: "Exclude".into(),
        hook: Hook::Block,
        conditions: Conditions {
            tests: vec![Test {
                field: Field::Contains,
                value: "PRIVATE".into(),
                not: false,
            }],
            ..Conditions::default()
        },
        steps: vec![],
        stop: false,
        save: SaveOptions::default(),
    };
    const DENIED: &str = " PRIVATE \n PRIVATE ";
    enable(&mut r, prevent, DENIED);
    arm(&mut r);
    for paused in [false, true] {
        if paused {
            r.app.open(Invocation::default());
            r.app.show_settings();
            apply(&mut r, Change::Pause(true));
            r.app.dismiss();
        }
        assert_eq!(r.app.rules().paused, paused);
        assert!(r.app.writeback_enabled());
        r.change(DENIED);
        r.until(|s| s.rule_note() == Some("已按规则跳过保存") && !s.is_saving());
        assert_eq!(r.app.count(), 0);
        no_write(&r, DENIED);
    }
    r.publish(INPUT);
    r.app.open(Invocation::default());
    assert_eq!(r.app.selected_row().unwrap().inline().unwrap().text, INPUT);
    no_write(&r, INPUT);
    assert_eq!(r.app.stats(), (3, 0, 0));
}

#[test]
fn invoking_the_panel_before_accepting_capture_revokes_the_rewrite_not_the_history() {
    let mut r = configure(Rig::new());
    arm(&mut r);
    r.change(INPUT);
    // Until pump accepts both the observation and the SQL receipt, no
    // system candidate is allowed to run. Take the manual route first.
    r.app.open(Invocation::default());
    r.until(|s| s.count() == 1 && !s.is_saving());
    assert!(r.app.visible);
    assert_eq!(r.app.rule_note(), Some("历史已保存，已跳过本次回写"));
    no_write(&r, INPUT);
    r.app.open(Invocation::default());
    assert_eq!(
        r.app.selected_row().unwrap().inline().unwrap().text,
        HISTORY
    );
    r.app.dismiss();
    r.publish(" FRESH ");
    r.until(|s| s.rule_note() == Some("历史和剪贴板已分别处理"));
    let b = r.host.0.lock().unwrap();
    assert_eq!(b.last, Some(("fresh".into(), WriteMode::Rule)));
    assert_eq!(b.writes, 1);
    assert_eq!(r.app.stats(), (2, 1, 0));
    assert_eq!(r.app.sent_count, 0);
}

#[test]
fn dismissing_immediately_cannot_reauthorize_the_observation_the_user_took_over() {
    let mut r = configure(Rig::new());
    arm(&mut r);
    r.change(INPUT);
    r.app.open(Invocation::default());
    assert!(r.app.visible);
    r.app.dismiss();
    r.until(|s| s.count() == 1 && !s.is_saving());
    assert!(!r.app.visible && r.app.writeback_enabled());
    assert_eq!(r.app.rule_note(), Some("历史已保存，已跳过本次回写"));
    no_write(&r, INPUT);

    // A new external generation, even with identical text, is independent.
    r.publish(INPUT);
    r.until(|s| s.rule_note() == Some("历史和剪贴板已分别处理"));
    assert_eq!(r.app.stats(), (2, 1, 0));
    assert_eq!(r.app.sent_count, 0);
    assert_eq!(
        r.host.0.lock().unwrap().last,
        Some((SYSTEM.into(), WriteMode::Rule))
    );
}

#[test]
fn newer_observation_before_pump_retires_the_first_system_candidate_only() {
    use std::sync::{OnceLock, mpsc};

    // Observe delivery of the completed read, not just entry into read().
    // Withhold pump until both observations are queued. No clock delay or
    // assumption about how quickly the rule or SQL worker runs is needed.
    let ui = thread::current();
    let (tx, delivered) = mpsc::channel();
    let probe = Arc::new(OnceLock::<Device>::new());
    let reader = probe.clone();
    let app = Session::start_library_fixture(cpui::Waker::new(move || {
        if thread::current().name() == Some("clip-read")
            && let Some(device) = reader.get()
        {
            let count = device.0.lock().unwrap().reads;
            if count > 0 {
                let _ = tx.send(count);
            }
        }
        ui.unpark();
    }))
    .unwrap();
    let (host, signal) = STARTED.take().unwrap();
    assert!(probe.set(host.clone()).is_ok());
    let mut r = Rig { app, host, signal };
    r.settle();
    let mut r = configure(r);
    arm(&mut r);
    r.change(INPUT);
    assert_eq!(delivered.recv_timeout(Duration::from_secs(10)).unwrap(), 1);
    // The second input already equals its system output. No write is due.
    r.change("newer");
    assert_eq!(delivered.recv_timeout(Duration::from_secs(10)).unwrap(), 2);
    r.until(|s| s.count() == 2 && !s.is_saving());
    r.app.open(Invocation::default());
    assert_eq!(
        r.app.selected_row().unwrap().inline().unwrap().text,
        "newer"
    );
    assert!(
        r.app
            .matching()
            .iter()
            .any(|&id| r.app.row(id).unwrap().inline().unwrap().text == HISTORY)
    );
    assert_eq!(r.app.stats(), (2, 0, 0));
    no_write(&r, "newer");
}
