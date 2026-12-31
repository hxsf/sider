//! A paused collector cannot supply today's clipboard from the history, even
//! if an older row happens to contain the same string.
use super::*;

fn paused() -> Rig {
    let mut r = Rig::new();
    assert!(r.app.request_once().is_err());
    r.enable();
    assert!(r.app.request_once().is_err());
    r.publish("saved");
    r.app.set_recording(Recording::Paused);
    r.settle();
    r.change("clipboard while paused");
    assert!(r.app.can_use_once() && !r.watching());
    assert_eq!(r.app.stats(), (1, 0, 0));
    r
}

#[test]
fn single_use_draft_and_edits_are_never_inserted_or_backfilled() {
    let mut r = paused();
    r.app.request_once().unwrap();
    assert!(r.app.request_once().is_err());
    r.until(|s| s.is_draft() && !s.busy());
    assert_eq!(r.app.output_text(), Some("clipboard while paused"));
    assert_eq!(r.app.stats(), (2, 0, 0));
    assert_eq!(r.app.begin_edit(true).unwrap(), "clipboard while paused");
    r.app.accept_edit("an edited transient").unwrap();
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    let key = r.app.selected.ready().unwrap();
    assert!(r.app.save_copy(key).is_err());
    assert_eq!(r.app.count(), 1);
    r.app.set_recording(Recording::On);
    r.ready();
    assert!(r.app.row(0).is_none() && r.app.preview().is_none());
    assert_eq!(r.app.stats(), (2, 0, 0));
    assert_eq!(r.app.count(), 1);
    r.publish("next copy");
    assert_eq!(r.app.stats(), (3, 0, 0));
}

#[test]
fn changing_the_board_or_dismissing_before_acceptance_never_reveals_a_stale_draft() {
    let mut r = paused();
    r.app.request_once().unwrap();
    // Even if the reader has already supplied a result, its UI receipt is
    // deliberately withheld until after the next change.
    r.change("changed before receipt");
    r.until(|s| !s.busy());
    assert!(r.app.row(0).is_none() && r.app.preview().is_none());
    assert!(r.app.message.is_some());
    r.app.request_once().unwrap();
    r.app.dismiss();
    r.change("different panel");
    r.app.open(Invocation::default());
    assert!(r.app.preview().is_none() && !r.app.busy());
    r.app.request_once().unwrap();
    r.until(|s| !s.busy());
    assert_eq!(r.app.output_text(), Some("different panel"));
    r.change("another item");
    let view = r.app.selected.ready().unwrap();
    let _ = r.app.submit(Intent::Copy, view);
    r.until(|s| !s.busy());
    assert_eq!(r.app.screen, Screen::Conflict);
    r.app.refresh();
    assert!(r.app.row(0).is_none() && r.app.preview().is_none());
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.host.0.lock().unwrap().writes, 0);
}

#[test]
fn paused_read_still_obeys_exclusions_and_masking() {
    let mut r = paused();
    r.app.set_policy(Policy {
        excluded: vec!["Test editor".into()],
        ..Policy::default()
    });
    r.settle();
    r.app.request_once().unwrap();
    r.until(|s| !s.busy());
    assert!(r.app.row(0).is_none());
    assert_eq!(r.app.stats(), (1, 0, 0));
    r.app.set_policy(Policy {
        mask: Some("clipboard".into()),
        ..Policy::default()
    });
    r.settle();
    r.app.request_once().unwrap();
    r.until(|s| !s.busy());
    assert_eq!(r.app.output_text(), Some("••• while paused"));
    assert!(r.app.selected_row().unwrap().protected);
    assert_eq!(r.app.stats(), (2, 0, 0));
    assert_eq!(r.app.count(), 0);
    assert!(!r.watching());
}
