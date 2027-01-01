use super::*;
use cliploom::session::CardPaste;

fn second(r: &mut Rig) -> CardPaste {
    r.host.publish("second");
    (r.notify)(NativeEvent::Changed);
    r.wait(|s| s.count() == 2);
    r.app.dismiss();
    r.app.open(r.host.invocation());
    r.wait(|s| s.primed() && s.anchor_ready());
    let mut ids = [0; 9];
    ids[..2].copy_from_slice(r.app.matching());
    let choices = r.app.card_pastes(&ids);
    assert!(choices[0].is_some() && choices[2].is_none());
    choices[1].unwrap()
}

#[test]
fn t11_digit_keeps_the_frozen_event_and_waits_for_its_release() {
    let mut r = Rig::open("original");
    let choice = second(&mut r);
    r.host.held_digit.store(2, SeqCst);
    r.app.paste_card(choice).unwrap();
    r.app.pump();
    assert!(r.app.visible && r.app.busy());
    assert_eq!(r.host.state().restores, 0);
    assert!(r.app.paste_card(choice).is_err());
    r.no_commit();
    r.host.held_digit.store(0, SeqCst);
    r.settled();
    assert_eq!(r.app.last_receipt, Some(Receipt::Dispatched));
    assert!(!r.app.visible && r.app.paste_card(choice).is_err());
    let state = r.host.state();
    assert_eq!(state.text, "original");
    assert_eq!(state.restores, 1);
    assert_eq!(state.writes.len(), 1);
    assert_eq!(state.sends.len(), 1);
}

#[test]
fn t11_held_digit_does_not_survive_cancel_pause_or_target_change() {
    for cause in 0..5 {
        let mut r = Rig::open("old");
        let choice = second(&mut r);
        r.host.held_digit.store(2, SeqCst);
        r.app.paste_card(choice).unwrap();
        match cause {
            0 => {
                r.app.native_event(NativeEvent::Hide);
            }
            1 => {
                r.app.set_recording(Recording::Paused);
            }
            2 => {
                r.host.focus.store(WINDOW + 1, SeqCst);
            }
            3 => {
                r.host.publish("newer");
            }
            _ => {
                r.app.native_event(NativeEvent::Lock);
                r.app.native_event(NativeEvent::Unlock);
            }
        }
        r.host.held_digit.store(0, SeqCst);
        r.settled();
        if cause == 3 {
            assert_eq!(r.host.state().restores, 0);
        }
        r.no_commit();
    }
}

#[test]
fn t11_digit_press_after_the_focus_handoff_prevents_a_deferred_write() {
    let mut r = Rig::open("previous");
    let choice = second(&mut r);
    let (enter, entered) = mpsc::channel();
    let (resume, resumed) = mpsc::channel();
    r.host.state().before_commit = Some((enter, resumed));
    r.app.paste_card(choice).unwrap();
    entered.recv_timeout(WAIT).unwrap();
    r.host.held_digit.store(2, SeqCst);
    r.app.pump();
    r.host.held_digit.store(0, SeqCst);
    resume.send(()).unwrap();
    r.settled();
    r.no_commit();
}

#[test]
fn t11_reselection_generation_change_and_reopen_spend_the_presentation() {
    for reason in 0..4 {
        let mut r = Rig::open("original");
        let choice = second(&mut r);
        match reason {
            0 => {
                r.app.select(1);
                r.app.select(2);
            }
            1 => {
                r.host.publish("third");
            }
            2 => {
                r.app.dismiss();
                r.app.open(r.host.invocation());
            }
            _ => r.app.set_send(false),
        }
        assert!(r.app.paste_card(choice).is_err());
        assert_eq!(r.host.state().restores, 0);
        r.no_commit();
    }
}

#[test]
fn t11_repress_during_asynchronous_window_activation_revokes_the_paste() {
    let mut r = Rig::open("previous");
    let choice = second(&mut r);
    r.host.awaiting_return.store(true, SeqCst);
    r.app.paste_card(choice).unwrap();
    assert!(r.app.busy() && !r.app.visible);
    assert_eq!(r.host.state().restores, 1);
    r.host.held_digit.store(2, SeqCst);
    r.host.released.store(false, SeqCst);
    r.app.pump();
    r.host.held_digit.store(0, SeqCst);
    r.host.released.store(true, SeqCst);
    r.host.awaiting_return.store(false, SeqCst);
    r.settled();
    let s = r.host.state();
    assert_eq!(
        (s.restores, s.writes.len(), s.sends.len()),
        (1, 0, 0),
        "earlier permission survived waiting for the window to take focus"
    );
}
