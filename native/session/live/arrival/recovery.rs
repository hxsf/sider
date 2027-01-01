//! A cold launch can finish discovery before the first panel invocation.
use super::*;

fn open_while_hidden(
    state: Recording,
    interrupted: bool,
    mask: bool,
) -> (Session<Device>, impl Fn()) {
    let mut s = started(true);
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
