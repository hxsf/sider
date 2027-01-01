//! The actual storage worker with an in-memory protected database.
use super::*;
use cliploom::{
    rules::{Hook, Op, Spec, Step},
    template::catalog::Change,
    transform::Action,
};

#[test]
fn a_queued_toggle_before_lock_cannot_resume_a_paused_profile() {
    for paused in [true, false] {
        let mut r = Rig::new();
        r.enable();
        r.app.dismiss();
        if paused {
            r.app.set_recording(Recording::Paused);
            r.settle();
        }
        let starts = r.host.0.lock().unwrap().starts;
        (r.signal)(NativeEvent::TogglePause);
        (r.signal)(NativeEvent::Lock);
        r.app.pump();
        assert_eq!(r.app.recording, Recording::Paused);
        assert!(!r.watching() && !r.app.visible);
        assert_eq!(r.host.0.lock().unwrap().starts, starts);
        assert_eq!(r.app.stats(), (0, 0, 0));
    }
}

#[test]
fn a_queued_toggle_before_quit_never_resumes_or_reopens() {
    for state in [
        Recording::On,
        Recording::Paused,
        Recording::Stopped,
        Recording::Off,
    ] {
        let mut r = Rig::new();
        if state != Recording::Off {
            r.enable();
            r.app.set_recording(state);
            r.settle();
        }
        r.app.dismiss();
        let starts = r.host.0.lock().unwrap().starts;
        (r.signal)(NativeEvent::TogglePause);
        (r.signal)(NativeEvent::Quit);
        r.until(|s| s.quit);
        assert!(!r.watching() && !r.app.visible);
        assert_eq!(r.host.0.lock().unwrap().starts, starts);
        assert_eq!(r.app.stats(), (0, 0, 0));
        // Quit leaves the pending storage receipt undelivered. Only an On
        // profile needs a new control edit before ordered shutdown.
        assert_eq!(r.app.is_saving(), state == Recording::On);
    }
}

#[test]
fn a_pause_queued_while_enabling_cannot_start_the_monitor_before_closing() {
    for quit in [true, false] {
        let mut r = Rig::new();
        r.app.enable_library();
        assert!(r.app.library_loading() && !r.watching());
        r.change("intervening change");
        (r.signal)(NativeEvent::TogglePause);
        (r.signal)(if quit {
            NativeEvent::Quit
        } else {
            NativeEvent::Lock
        });
        if quit {
            r.until(|s| s.quit);
        } else {
            r.settle();
        }
        assert!(!r.watching() && !r.app.visible);
        assert_eq!(r.host.0.lock().unwrap().starts, 0);
        assert_eq!(r.app.stats(), (0, 0, 0));
    }
}

#[test]
fn a_direct_window_quit_cannot_bypass_a_queued_recording_control() {
    for action in [NativeEvent::TogglePause, NativeEvent::StopAll] {
        let mut r = Rig::new();
        r.enable();
        (r.signal)(action);
        // CPUI may call quit_requested before the next update.
        r.app.stop();
        assert!(r.app.quit && !r.watching());
        assert!(
            r.app.is_saving(),
            "the queued preference was lost before Finish"
        );
        assert_eq!(r.app.stats(), (0, 0, 0));
    }
}

#[test]
fn full_stop_preserves_books_scope_stars_and_groups_then_skips_every_intervening_change() {
    let mut r = Rig::new();
    r.app.set_policy(Policy {
        strict: true,
        excluded: vec!["not the fixture".into()],
        ..Default::default()
    });
    r.enable();
    r.app.show_settings();
    r.app
        .change_template(Change::Create {
            name: "标题".into(),
            body: "{{内容}}".into(),
        })
        .unwrap();
    r.ready();
    let rule = super::rules::enable(
        &mut r,
        Spec {
            name: "大写".into(),
            hook: Hook::Copy,
            steps: vec![Step::new(Op::Transform(Action::Upper))],
            ..Spec::default()
        },
        "https://example.com/sample",
    );
    #[cfg(windows)]
    {
        r.app.set_writeback(true).unwrap();
        r.ready();
        assert!(r.app.writeback_enabled());
    }
    r.publish("https://example.com/before");
    r.app.open(Invocation::default());
    let old = r.app.selected.ready().unwrap();
    r.app.toggle_favorite(old.entry);
    r.settle();
    r.app.set_entry_group(old.entry, Some("周报".into()));
    r.settle();
    r.app.open_preview();
    assert!(r.app.preview().is_some());
    let book = r.app.rules().clone();
    let templates = r.app.templates().clone();
    r.app.set_recording(Recording::Stopped);
    assert!(!r.watching() && r.app.settling_stop());
    r.app.set_recording(Recording::On);
    assert_eq!(r.app.recording, Recording::Stopped);
    r.settle();
    assert!(!r.app.settling_stop() && r.app.is_saved());
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.saved_count(), 1);
    assert_eq!(r.app.groups(), ["周报"]);
    assert!(r.app.rules() == &book && r.app.templates() == &templates);
    assert!(r.app.rules().record(rule).unwrap().enabled && !r.app.rules().paused);
    assert!(r.app.policy.strict && r.app.policy.excluded == ["not the fixture"]);
    assert!(r.app.preview().is_none() && r.app.selected.ready().is_none());
    assert_eq!(r.app.submit(Intent::Copy, old), Err(Fault::Denied));
    assert!(!r.app.writeback_enabled() && !r.app.can_writeback());
    r.change("https://example.com/stopped");
    r.app.set_recording(Recording::Paused);
    r.settle();
    assert!(!r.watching() && !r.app.anchor_ready() && !r.app.busy());
    assert!(r.app.can_use_once() && r.app.selected.entry().is_none());
    r.change("https://example.com/paused");
    r.app.set_recording(Recording::On);
    r.change("https://example.com/awaiting-commit");
    r.ready();
    assert_eq!(r.app.stats(), (1, 0, 0));
    assert!(!r.app.writeback_enabled() && !r.app.send_enabled && r.app.direct_key.is_none());
    r.publish("https://example.com/after");
    assert_eq!(r.app.count(), 2);
    let latest = r.app.row(r.app.last_saved_event().unwrap()).unwrap();
    assert_eq!(latest.inline().unwrap().text, "HTTPS://EXAMPLE.COM/AFTER");
    assert_eq!(r.app.stats(), (2, 0, 0));
}

#[test]
fn full_stop_invalidates_a_requested_or_open_single_use_copy() {
    for delivered in [false, true] {
        let mut r = Rig::new();
        r.enable();
        r.publish("kept");
        r.app.set_recording(Recording::Paused);
        r.settle();
        r.change("private input");
        r.app.request_once().unwrap();
        if delivered {
            r.until(|s| s.is_draft());
            assert_eq!(r.app.output_text(), Some("private input"));
            r.app.begin_edit(true).unwrap();
        }
        (r.signal)(NativeEvent::StopAll);
        r.until(|s| s.recording == Recording::Stopped && !s.settling_stop());
        assert!(!r.app.is_draft() && !r.app.editing_copy() && r.app.output_text().is_none());
        assert!(r.app.request_once().is_err() && !r.watching());
        assert_eq!(r.app.count(), 1);
        assert_eq!(r.app.stats().1, 0);
        r.app.set_recording(Recording::On);
        r.ready();
        assert!(r.app.row(0).is_none() && r.app.preview().is_none());
        assert_eq!(r.app.count(), 1);
    }
}

#[test]
fn full_stop_does_not_erase_or_reauthorize_the_mask() {
    let mut r = Rig::new();
    r.app.set_policy(Policy {
        mask: Some("redact".into()),
        ..Default::default()
    });
    r.enable();
    r.publish("redact before");
    r.app.set_recording(Recording::Stopped);
    r.settle();
    assert_eq!(r.app.policy.mask.as_deref(), Some("redact"));
    let changed = Policy {
        mask: Some("new-mask".into()),
        ..Default::default()
    };
    assert!(r.app.preserves_masked_history(&changed));
    r.app.show_settings();
    r.app.set_policy(changed);
    r.until(|s| !s.checking_mask() && !s.is_saving());
    assert_eq!(r.app.recording, Recording::Stopped);
    assert_eq!(r.app.policy.mask.as_deref(), Some("new-mask"));
    assert_eq!(r.app.row(1).unwrap().inline().unwrap().text, "••• before");
    assert!(!r.watching() && !r.app.can_use_once());
    r.app.set_recording(Recording::On);
    r.ready();
    r.publish("new-mask after");
    assert_eq!(r.app.row(2).unwrap().inline().unwrap().text, "••• after");
}

#[test]
fn full_stop_while_enabling_cannot_be_undone_by_the_earlier_open_receipt() {
    let mut r = Rig::new();
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    r.app.enable_library();
    assert!(r.app.library_loading() && !r.watching());
    let prior_starts = r.host.0.lock().unwrap().starts;
    r.change("before enable returns");
    (r.signal)(NativeEvent::StopAll);
    r.until(|s| s.is_saved() && !s.is_saving());
    assert_eq!(r.app.recording, Recording::Stopped);
    assert_eq!(r.host.0.lock().unwrap().starts, prior_starts);
    assert!(!r.watching() && !r.app.can_use_once());
    assert_eq!(r.app.stats(), (0, 0, 0));
}
