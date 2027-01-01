//! Native control delivery and synchronous generation observations use only
//! the synthetic Device. All event orderings are established by barriers.
use super::*;

#[test]
fn full_stop_preempts_pending_panel_and_direct_and_does_not_probe_the_board() {
    for direct in [false, true] {
        let mut r = Rig::ready();
        let key = r.app.selected.ready().unwrap();
        r.host.0.confirmation_held.store(true, SeqCst);
        if direct {
            r.app.dismiss();
            r.app.native_event(NativeEvent::Direct(r.host.invocation()));
        } else {
            r.app.submit(Intent::Paste, key).unwrap();
        }
        assert!(r.app.busy());
        let epoch = r.app.epoch().lease();
        let calls = r.host.0.generation_checks.load(SeqCst);
        (r.signal)(NativeEvent::TogglePause);
        (r.signal)(NativeEvent::StopAll);
        assert!(!epoch.valid());
        (r.signal)(NativeEvent::TogglePause);
        r.host.0.confirmation_held.store(false, SeqCst);
        r.app.pump();
        assert_eq!(r.app.recording, Recording::Stopped);
        assert!(!r.app.busy() && !r.app.send_enabled && !r.app.primed());
        assert!(!r.host.0.allow_target_inspection.load(SeqCst));
        assert!(!r.host.0.direct_bound.load(SeqCst));
        assert_eq!(r.app.count(), 1);
        assert_eq!(r.app.visible, !direct);
        assert!(r.app.direct_key.is_none() && r.app.target_name().is_none());
        assert!(r.app.selected.entry().is_none() && r.app.preview().is_none());
        r.app.set_send(true);
        assert!(!r.app.send_enabled);
        assert!(r.app.set_binding(Binding::Direct, Some(Key::B)).is_err());
        r.app.native_event(NativeEvent::Direct(r.host.invocation()));
        r.app.open(r.host.invocation());
        assert!(r.app.visible && !r.app.anchor_ready() && !r.app.can_use_once());
        assert!(r.app.request_once().is_err() && r.app.request_field_paste().is_err());
        r.app.open_archive();
        r.app.refresh();
        r.app.select(key.entry);
        let selected = r.app.selected.ready().unwrap();
        assert!(r.app.in_archive() && r.app.selected_row().is_some());
        r.app.open_preview();
        r.app.show_conflict();
        assert_eq!(r.app.screen, Screen::Cards);
        for intent in [Intent::Copy, Intent::Paste, Intent::Replace] {
            assert_eq!(r.app.submit(intent, selected), Err(Fault::Denied));
        }
        r.app.close_archive();
        r.app.toggle_pause();
        assert_eq!(r.app.recording, Recording::Stopped);
        assert_eq!(r.host.0.generation_checks.load(SeqCst), calls);
        assert_eq!(r.host.0.restores.load(SeqCst), 0);
        assert_eq!(r.app.stats(), (1, 0, 0));
        assert_eq!(r.app.send_attempt_count, 0);
        r.app.set_recording(Recording::On);
        r.until(Session::primed);
        assert!(r.app.direct_key.is_none() && !r.app.send_enabled);
        assert!(r.app.submit(Intent::Paste, key).is_err());
    }
}

#[test]
fn full_stop_discards_a_late_provider_and_requires_a_new_baseline() {
    for metadata in [false, true] {
        let mut r = Rig::ready();
        let release = r.block_capture(metadata);
        (r.signal)(NativeEvent::StopAll);
        r.app.pump();
        assert_eq!(r.app.recording, Recording::Stopped);
        release.send(()).unwrap();
        *r.host.0.contents.lock().unwrap() = (4, false);
        (r.signal)(NativeEvent::Changed);
        r.app.set_recording(Recording::On);
        r.until(Session::primed);
        assert_eq!(r.app.count(), 1);
        assert_eq!(r.host.0.reads.load(SeqCst), if metadata { 1 } else { 2 });
        r.external("first new copy".into());
        assert_eq!(r.app.count(), 2);
    }
}

#[test]
fn full_stop_retires_an_admitted_write_without_rechecking_or_sending() {
    let mut r = Rig::ready();
    let release = r.submit_and_hold(Intent::Paste);
    (r.signal)(NativeEvent::StopAll);
    r.app.pump();
    let probes = r.host.0.generation_checks.load(SeqCst);
    assert!(r.app.settling_stop());
    r.app.set_recording(Recording::On);
    assert_eq!(r.app.recording, Recording::Stopped);
    r.settle_without_dispatch(release);
    assert!(!r.app.settling_stop() && r.app.last_receipt.is_none());
    assert_eq!(r.host.0.generation_checks.load(SeqCst), probes);
    assert_eq!(r.app.send_attempt_count, 0);
}

#[test]
fn full_stop_keeps_the_temporary_mask_requirement_across_lock_and_unlock() {
    let mut r = Rig::ready();
    r.app.set_policy(Policy {
        mask: Some("synthetic".into()),
        ..Default::default()
    });
    r.until(Session::primed);
    r.external("synthetic".into());
    r.app.set_recording(Recording::Stopped);
    assert_eq!(r.app.count(), 1);
    (r.signal)(NativeEvent::Lock);
    (r.signal)(NativeEvent::Unlock);
    r.until(|s| s.mask_reset_required() && !s.visible);
    assert_eq!(r.app.count(), 0);
    assert_eq!(r.app.recording, Recording::Stopped);
    for desired in [Recording::On, Recording::Paused] {
        r.app.set_recording(desired);
        assert!(r.app.mask_reset_required() && !r.app.can_use_once());
        assert_eq!(r.app.recording, Recording::Stopped);
        assert_eq!(r.app.screen, Screen::Settings);
    }
    assert!(!r.app.send_enabled && r.app.direct_key.is_none());
}

#[test]
fn stopping_during_a_paused_one_use_question_retires_the_shortcut_and_any_approval() {
    for accepted in [false, true] {
        let mut r = Rig::ready();
        r.app.set_recording(Recording::Paused);
        r.app.dismiss();
        let call = r.host.invocation();
        r.app.native_event(NativeEvent::ConfirmDirect(call.clone()));
        let question = r.app.direct_once_prompt().unwrap();
        let reads = r.host.0.reads.load(SeqCst);
        if accepted {
            r.host.0.confirmation_held.store(true, SeqCst);
            r.app.confirm_direct_once(question).unwrap();
            assert!(r.app.busy());
        }
        (r.signal)(NativeEvent::StopAll);
        r.host.0.confirmation_held.store(false, SeqCst);
        r.until(|s| s.recording == Recording::Stopped && !s.busy());
        r.app.native_event(NativeEvent::ConfirmDirect(call));
        assert_eq!(r.app.recording, Recording::Stopped);
        assert!(r.app.direct_once_prompt().is_none());
        assert!(r.app.confirm_direct_once(question).is_err());
        assert!(r.app.ask_direct_once().is_err());
        assert!(r.app.direct_key.is_none() && !r.app.send_enabled);
        assert_eq!(r.host.0.reads.load(SeqCst), reads);
        assert_eq!(r.host.0.restores.load(SeqCst), 0);
        assert_eq!(r.host.0.writes.load(SeqCst), 0);
        assert_eq!(r.host.0.sends.load(SeqCst), 0);
    }
}
