//! A cold launch can finish discovery before the first panel invocation.
use super::*;

fn open_while_hidden(
    state: Recording,
    interrupted: bool,
    mask: bool,
) -> (Session<Device>, impl Fn()) {
    discover(state, interrupted, mask, false)
}

fn discover(
    state: Recording,
    interrupted: bool,
    mask: bool,
    with_history: bool,
) -> (Session<Device>, impl Fn()) {
    let mut s = started(true);
    if with_history {
        publish(&s, Payload::plain("saved before closing"));
        until(&mut s, |s| s.count() == 1 && !s.is_saving());
    }
    s.set_recording(state);
    until(&mut s, |s| !s.is_saving());
    s.dismiss();
    // The file-level test covers the dirty marker. Set the recovery flags on
    // a real worker receipt without opening the system login's profile.
    let (replies, deliver) = s.local.worker.as_mut().unwrap().intercept_replies();
    s.enqueue(Command::Discover, true);
    let mut reply = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    let Ok(Response::Loaded(ref mut stored, ref mut dirty)) = reply.result else {
        panic!("expected a saved profile");
    };
    assert_eq!(stored.settings.recording, state);
    stored.settings.mask = mask;
    *dirty = interrupted;
    deliver.send(reply).unwrap();
    s.pump();
    assert!(!s.visible && !s.primed());
    (s, move || {
        let receipt = replies.recv_timeout(Duration::from_secs(5)).unwrap();
        deliver.send(receipt).unwrap();
    })
}

#[test]
fn late_destination_proofs_keep_the_reason_for_pausing_and_retire_the_selection() {
    for (interrupted, mask, fault, expected) in [
        (true, false, None, Session::<Device>::INTERRUPTED_PAUSE),
        (true, true, None, Session::<Device>::INTERRUPTED_MASK),
        (false, true, None, Session::<Device>::RESET_MASK),
        (
            false,
            false,
            Some(Fault::ReadDenied),
            Fault::ReadDenied.message(),
        ),
        (
            false,
            false,
            Some(Fault::ReadStalled),
            Fault::ReadStalled.message(),
        ),
    ] {
        let (mut s, _deliver) = discover(Recording::Paused, interrupted, mask, true);
        s.capture_issue = fault;
        for _ in 0..2 {
            s.open(Invocation::default());
            assert_eq!(s.count(), 1);
            assert!(s.selected.entry().is_some());
            // The fixture has an immediately available generation. Drop it
            // to model the arrival of the delayed empty-board proof.
            s.anchor = None;
            s.receive(Message::EmptyDestination(s.visible_serial));
            assert!(s.may_fill_empty() && s.selected.ready().is_none());
            assert_eq!(s.message, Some(expected));
            s.dismiss();

            s.open(Invocation::default());
            s.anchor = None;
            s.receive(Message::Metadata(s.visible_serial, Ok(42)));
            assert!(s.anchor_ready() && s.selected.entry().is_none());
            assert_eq!(s.message, Some(expected));
            s.refresh();
            if fault.is_none() {
                assert_eq!(s.message, Some(expected));
            }
            s.anchor = None;
            s.receive(Message::Metadata(s.visible_serial, Err(Fault::Unavailable)));
            assert_eq!(s.message, Some(expected));
            assert!(!s.may_fill_empty() && !s.anchor_ready());
            s.dismiss();
        }
        assert_eq!(s.stats(), (1, 0, 0));
    }
}

#[test]
fn empty_destination_does_not_overwrite_a_terminal_receipt() {
    let (mut s, _deliver) = discover(Recording::Paused, true, false, true);
    s.last_receipt = Some(Receipt::SendUnknown);
    s.open(Invocation::default());
    assert_eq!(s.message, Some(Receipt::SendUnknown.summary()));
    s.anchor = None;
    s.receive(Message::EmptyDestination(s.visible_serial));
    assert!(s.may_fill_empty() && s.selected.entry().is_none());
    assert_eq!(s.message, Some(Receipt::SendUnknown.summary()));
}

#[test]
fn recovery_explanation_survives_hidden_discovery_and_dismissals() {
    for state in [Recording::Paused, Recording::Stopped] {
        let (mut s, deliver) = open_while_hidden(state, true, false);
        for _ in 0..2 {
            s.open(Invocation::default());
            let note = s.message.unwrap_or_default();
            assert!(note.contains("正常退出"), "{note}");
            if state == Recording::Paused {
                assert_eq!(note, Session::<Device>::INTERRUPTED_PAUSE);
            }
            assert!(note.contains(if state == Recording::Stopped {
                "全部停止"
            } else {
                "暂停"
            }));
            assert_eq!(s.recording, state);
            assert_eq!(s.stats(), (0, 0, 0));
            s.dismiss();
        }
        s.set_recording(Recording::On);
        deliver();
        until(&mut s, |s| s.primed() && !s.is_saving());
        s.set_recording(Recording::Paused);
        deliver();
        until(&mut s, |s| !s.is_saving());
        s.open(Invocation::default());
        assert!(!s.message.unwrap_or_default().contains("正常退出"));

        let (mut regular, _deliver) = open_while_hidden(state, false, false);
        regular.open(Invocation::default());
        assert!(!regular.message.unwrap_or_default().contains("正常退出"));
    }
}

#[test]
fn interrupted_mask_and_stopped_states_keep_the_stricter_recovery_action() {
    for (state, interrupted, expected) in [
        (Recording::Paused, false, Session::<Device>::RESET_MASK),
        (Recording::Paused, true, Session::<Device>::INTERRUPTED_MASK),
        (Recording::Stopped, true, "上次未正常退出，仍为全部停止"),
    ] {
        let (mut s, _deliver) = open_while_hidden(state, interrupted, true);
        assert_eq!(s.message, Some(expected));
        for _ in 0..2 {
            s.open(Invocation::default());
            assert_eq!(s.message, Some(expected));
            assert!(s.mask_reset_required() && !s.can_use_once());
            s.set_recording(Recording::On);
            assert_eq!(s.screen, Screen::Settings);
            assert_eq!(s.recording, state);
            assert!(!s.primed() && s.mask_reset_required());
            s.dismiss();
        }
        assert_eq!(s.stats(), (0, 0, 0));
    }
}
