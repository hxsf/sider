//! Use a real in-memory local library. A paused mask change and a new
//! launch use the same review path over previously committed records.
use super::*;

fn masked(word: &str) -> Policy {
    Policy {
        mask: Some(word.into()),
        ..Default::default()
    }
}

fn with_favorite() -> Rig {
    let mut r = Rig::new();
    r.app.set_policy(masked("private"));
    r.enable();
    r.publish("old private note");
    r.app.open(Invocation::default());
    let first = r.app.selected.entry().unwrap();
    r.app.toggle_favorite(first);
    r.settle();
    r.app.set_entry_group(first, Some("kept".into()));
    r.settle();
    r.publish("private elsewhere");
    r.app.set_recording(Recording::Paused);
    r.settle();
    r.app.show_settings();
    assert_eq!(r.app.count(), 2);
    assert_eq!(r.app.saved_count(), 1);
    assert_eq!(r.app.groups(), ["kept"]);
    assert_eq!(r.app.stats(), (2, 0, 0));
    r
}

#[test]
fn a_compatible_mask_preserves_favorites_and_waits_for_explicit_resume() {
    let mut r = with_favorite();
    r.change("before continuing");
    r.app.set_policy(masked("later"));
    assert!(r.app.checking_mask() && !r.watching());
    r.until(|s| !s.checking_mask() && !s.is_saving());
    assert_eq!(r.app.screen, Screen::Cards);
    assert!(r.app.policy == masked("later"));
    assert!(r.app.row(1).unwrap().inline().unwrap().text == "old ••• note");
    assert!(r.app.row(1).unwrap().protected && r.app.row(1).unwrap().favorite);
    assert_eq!(r.app.groups(), ["kept"]);
    assert_eq!(r.app.recording, Recording::Paused);
    assert!(!r.watching());
    r.app.set_recording(Recording::On);
    r.ready();
    assert_eq!(r.app.stats(), (2, 0, 0));
    r.publish("a later copy");
    assert_eq!(r.app.count(), 3);
    assert_eq!(r.app.saved_count(), 1);
    r.app.open(Invocation::default());
    assert!(r.app.selected_row().unwrap().inline().unwrap().text == "a ••• copy");
}

#[test]
fn even_a_conflict_only_in_favorites_keeps_the_previous_policy_and_rows() {
    let mut r = with_favorite();
    r.app.set_policy(masked("note"));
    r.until(|s| !s.checking_mask());
    assert_eq!(r.app.screen, Screen::Settings);
    assert!(r.app.policy == masked("private"));
    assert!(r.app.message.unwrap().contains("未作更改"));
    assert_eq!(r.app.saved_count(), 1);
    assert_eq!(r.app.count(), 2);
    assert!(!r.watching());
    r.app.set_policy(Policy::default());
    r.settle();
    assert!(r.app.policy.mask.is_none());
    assert_eq!(r.app.recording, Recording::Paused);
    assert_eq!(r.app.count(), 2);
    assert!(r.app.row(1).unwrap().inline().unwrap().text == "old ••• note");
    assert_eq!(r.app.groups(), ["kept"]);
    assert_eq!(r.app.stats(), (2, 0, 0));
}

#[test]
fn late_mask_checks_cannot_follow_the_user_to_another_panel() {
    let mut r = with_favorite();
    let mut tightened = masked("next");
    tightened.strict = true;
    assert!(!r.app.preserves_masked_history(&tightened));
    r.app.set_policy(masked("first"));
    assert!(r.app.checking_mask());
    r.app.dismiss();
    r.app.open(Invocation::default());
    r.app.show_settings();
    assert!(!r.app.checking_mask());
    r.app.set_policy(masked("elsewhere"));
    r.until(|s| !s.checking_mask());
    assert_eq!(r.app.screen, Screen::Settings);
    assert!(r.app.policy == masked("private"));
    assert_eq!(r.app.groups(), ["kept"]);
    assert_eq!(r.app.stats(), (2, 0, 0));
}
