use super::*;
use cliploom::{model::ViewKey, transform::Action::*};

const LINK: &str = "https://example.com/p?utm_source=A&id=1&ref=z%2F&utM_source=B&id=2#章";
const CLEAN: &str = "https://example.com/p?id=1&ref=z%2F&id=2#章";
const KEPT: &str = "https://example.com/p?id=1&ref=z%2F&utM_source=B&id=2#章";

impl Rig {
    fn previewing(input: &'static str) -> Self {
        let mut r = Self::new();
        r.enable();
        r.publish(input);
        r.app.open(Invocation::default());
        r.app.open_preview();
        assert!(r.app.preview().unwrap().ready());
        assert_eq!(r.app.output_text(), Some(input));
        r
    }
    fn computed(&mut self) -> ViewKey {
        self.until(|s| s.preview().is_some_and(|p| !p.pending));
        self.app.selected.ready().unwrap()
    }
    fn accepted(&mut self) {
        self.until(|s| s.verified_writes() == 1 && !s.busy());
        assert_eq!(self.host.0.lock().unwrap().writes, 1);
    }
}

#[test]
fn copy_of_a_selected_link_keeps_exact_bytes_and_never_modifies_the_saved_source() {
    let mut r = Rig::previewing(LINK);
    let initial = r.app.selected.ready().unwrap();
    r.app.apply_step(CleanLink);
    let pending = r.app.selected.ready().unwrap();
    assert!(r.app.submit(Intent::Copy, initial).is_err());
    assert!(r.app.submit(Intent::Copy, pending).is_err());
    let first = r.computed();
    assert!(r.app.submit(Intent::Copy, pending).is_err());
    assert_eq!(r.app.output_text(), Some(CLEAN));
    assert_eq!(r.app.preview().unwrap().params.len(), 2);
    r.app.set_link_keep(3, true);
    let view = r.computed();
    assert!(r.app.submit(Intent::Copy, first).is_err());
    assert_eq!(r.app.output_text(), Some(KEPT));
    assert_eq!(r.app.stats(), (1, 0, 0));
    r.app.submit(Intent::Copy, view).unwrap();
    assert!(r.app.submit(Intent::Copy, view).is_err());
    r.accepted();
    assert_eq!(
        r.host.0.lock().unwrap().last,
        Some((KEPT.into(), WriteMode::User))
    );
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.row(view.entry).unwrap().data.text, LINK);
}

#[test]
fn replacement_after_two_conflicts_uses_the_preview_even_if_the_system_changed_twice() {
    let mut r = Rig::previewing(LINK);
    r.app.apply_step(CleanLink);
    let view = r.computed();
    r.publish("second");
    r.app.submit(Intent::Copy, view).unwrap();
    r.until(|s| s.screen == Screen::Conflict);
    assert_eq!(r.app.output_text(), Some(CLEAN));
    r.app.arm_replace();
    let once = r.app.selected.ready().unwrap();
    r.publish("third");
    assert!(!r.app.check_replace_confirmation());
    assert_eq!(r.app.screen, Screen::Conflict);
    assert_eq!(r.app.output_text(), Some(CLEAN));
    r.app.arm_replace();
    assert!(r.app.submit(Intent::Replace, once).is_err());
    assert_eq!(r.app.stats().1, 0);
    r.app
        .submit(Intent::Replace, r.app.selected.ready().unwrap())
        .unwrap();
    r.accepted();
    assert_eq!(
        r.host.0.lock().unwrap().last,
        Some((CLEAN.into(), WriteMode::ReplaceOld))
    );
    assert_eq!(r.app.count(), 3);
}

#[test]
fn unready_failed_and_empty_transforms_never_fall_back_to_copying_the_input() {
    for (input, action) in [("{\"a\":1,\"a\":2}", PrettyJson), (" \n ", Trim)] {
        let mut r = Rig::previewing(input);
        r.app.apply_step(action);
        let failed = r.computed();
        assert!(r.app.preview().unwrap().error.is_some());
        assert!(r.app.output_text().is_none());
        assert!(r.app.submit(Intent::Copy, failed).is_err());
        r.app.show_conflict();
        assert_eq!(r.app.screen, Screen::Preview);
        r.app.undo_step();
        assert_eq!(r.app.output_text(), Some(input));
        assert!(r.app.submit(Intent::Copy, failed).is_err());
        assert_eq!(r.app.stats(), (1, 0, 0));
    }
}

#[test]
fn order_undo_bypass_and_dismiss_do_not_leave_old_commands_live() {
    let mut r = Rig::previewing(" A \nA\n B ");
    r.app.apply_step(TrimLines);
    r.computed();
    r.app.apply_step(Deduplicate);
    let first = r.computed();
    assert_eq!(r.app.output_text(), Some("A\nB"));
    r.app.set_bypass(true);
    let bypass = r.computed();
    assert_eq!(r.app.output_text(), Some(" A \nA\n B "));
    r.app.set_bypass(false);
    r.computed();
    assert_eq!(r.app.output_text(), Some("A\nB"));
    for key in [first, bypass] {
        assert!(r.app.submit(Intent::Copy, key).is_err());
    }
    r.app.undo_step();
    r.computed();
    assert_eq!(r.app.output_text(), Some("A\nA\nB"));
    r.app.reset_steps();
    r.app.apply_step(Deduplicate);
    r.computed();
    r.app.apply_step(TrimLines);
    r.computed();
    assert_eq!(r.app.output_text(), Some("A\nA\nB"));
    r.app.apply_step(Upper);
    r.app.dismiss();
    r.app.open(Invocation::default());
    r.app.pump();
    assert!(r.app.preview().is_none());
    assert_eq!(r.app.output_text(), Some(" A \nA\n B "));
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[test]
fn derived_outputs_are_filtered_before_they_can_be_reused() {
    let mut r = Rig::new();
    r.app.set_policy(Policy {
        mask: Some("PRIVATE".into()),
        ..Policy::default()
    });
    r.enable();
    r.publish("private label");
    r.app.open(Invocation::default());
    r.app.open_preview();
    r.app.apply_step(Upper);
    r.computed();
    assert_eq!(r.app.output_text(), Some("••• LABEL"));
    r.app.apply_step(Lower);
    r.computed();
    assert_eq!(r.app.output_text(), Some("••• label"));
    r.app.set_bypass(true);
    assert_eq!(r.app.output_text(), Some("private label"));
    assert_eq!(r.app.stats(), (1, 0, 0));
}
