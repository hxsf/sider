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
    assert_eq!(r.app.row(view.entry).unwrap().inline().unwrap().text, LINK);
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

#[test]
fn cancelling_or_previewing_an_edit_neither_saves_it_nor_changes_the_clipboard() {
    let mut r = Rig::previewing(LINK);
    r.app.apply_step(CleanLink);
    let key = r.computed();
    assert_eq!(r.app.begin_edit(true).unwrap(), CLEAN);
    assert!(r.app.editing_copy());
    assert!(r.app.submit(Intent::Copy, key).is_err());
    r.app.cancel_edit();
    assert_eq!(r.app.output_text(), Some(CLEAN));
    assert!(!r.app.editing_copy());
    r.app.begin_edit(true).unwrap();
    assert_eq!(r.app.accept_edit(""), Err(Fault::Invalid));
    assert_eq!(
        r.app
            .accept_edit(&"a".repeat(cliploom::session::EDIT_LIMIT + 1)),
        Err(Fault::TooLarge)
    );
    r.app.accept_edit("one-time note").unwrap();
    assert_eq!(r.app.output_text(), Some("one-time note"));
    assert!(r.app.is_draft() && r.app.can_save_copy());
    let draft = r.app.selected.ready().unwrap();
    r.app.cards();
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.row(key.entry).unwrap().inline().unwrap().text, LINK);
    assert_eq!(r.app.stats(), (1, 0, 0));
    assert!(r.app.submit(Intent::Copy, draft).is_err());
    assert!(r.app.row(draft.entry).is_none());
    assert!(!r.app.is_draft());
}

#[test]
fn explicit_save_creates_one_independent_manual_item_without_changing_the_board() {
    let mut r = Rig::previewing("original");
    r.app.begin_edit(true).unwrap();
    r.app.accept_edit("  another title  ").unwrap();
    r.app.apply_step(Trim);
    let view = r.computed();
    r.app.save_copy(view).unwrap();
    assert!(r.app.save_copy(view).is_err());
    r.settle();
    assert!(!r.app.can_save_copy());
    assert_eq!(r.app.new_items(), 1);
    assert_eq!(r.app.count(), 2);
    assert_eq!(r.app.stats(), (1, 0, 0));
    r.app.refresh();
    assert_eq!(r.app.matching().len(), 2);
    let saved = r.app.row(r.app.matching()[0]).unwrap();
    assert_eq!(saved.inline().unwrap().text, "another title");
    assert_eq!(saved.origin, Origin::Manual);
    assert_eq!(r.app.last_saved_event(), Some(saved.id));
    assert_eq!(r.app.save_count(), 2);
    assert_ne!(saved.id, view.entry);
    assert_eq!(
        r.app
            .row(r.app.matching()[1])
            .unwrap()
            .inline()
            .unwrap()
            .text,
        "original"
    );
}

#[test]
fn manual_input_starts_with_no_selection_and_only_an_explicit_copy_writes() {
    let mut r = Rig::new();
    r.enable();
    assert_eq!(r.app.count(), 0);
    assert!(r.app.begin_edit(false).unwrap().is_empty());
    r.app.accept_edit("新的记录").unwrap();
    let view = r.computed();
    assert_eq!(r.app.stats(), (0, 0, 0));
    r.app.submit(Intent::Copy, view).unwrap();
    r.accepted();
    assert_eq!(
        r.host.0.lock().unwrap().last,
        Some(("新的记录".into(), WriteMode::User))
    );
    assert_eq!(r.app.count(), 0);
    assert!(r.app.row(view.entry).is_none());
}

#[test]
fn a_stale_editor_cannot_move_between_sessions_or_save_a_temporary_card() {
    let mut r = Rig::new();
    r.app.set_recording(Recording::On);
    r.until(Session::primed);
    r.publish("temporary");
    r.app.open(Invocation::default());
    r.app.begin_edit(true).unwrap();
    r.app.accept_edit("ephemeral").unwrap();
    let key = r.computed();
    assert!(!r.app.can_save_copy());
    assert!(r.app.save_copy(key).is_err());
    r.app.begin_edit(true).unwrap();
    r.app.dismiss();
    r.app.open(Invocation::default());
    assert!(r.app.accept_edit("stale").is_err());
    assert!(r.app.row(key.entry).is_none());
    assert!(r.app.submit(Intent::Copy, key).is_err());
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[test]
fn a_late_save_settles_history_without_leaving_progress_on_another_screen() {
    let mut r = Rig::previewing(LINK);
    r.app.apply_step(CleanLink);
    let view = r.computed();
    r.app.save_copy(view).unwrap();
    assert!(r.app.is_saving());
    r.app.cards();
    r.settle();
    assert_eq!(r.app.count(), 2);
    assert_eq!(r.app.new_items(), 1);
    assert!(r.app.library_note().is_none() && r.app.message.is_none());
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[test]
fn each_template_step_has_private_values_and_a_new_confirmation() {
    let mut r = Rig::previewing(LINK);
    r.app.apply_step(CleanLink);
    r.computed();
    r.app.try_template(0, 1, &[Some("标题".into())]).unwrap();
    let provisional = r.computed();
    let plain = format!("[标题]({CLEAN})");
    assert_eq!(r.app.output_text(), Some(plain.as_str()));
    assert!(r.app.submit(Intent::Copy, provisional).is_err());
    assert!(r.app.begin_edit(true).is_err());
    assert!(!r.app.can_save_copy());
    r.app.confirm_template().unwrap();
    assert!(r.app.submit(Intent::Copy, provisional).is_err());
    let first = r.app.selected.ready().unwrap();
    r.app.try_template(0, 1, &[None]).unwrap();
    r.computed();
    assert!(r.app.confirm_template().is_err());
    assert!(r.app.output_text().is_none());
    r.app.cancel_template();
    r.computed();
    assert_eq!(r.app.output_text(), Some(plain.as_str()));
    assert!(r.app.submit(Intent::Copy, first).is_err());
    r.app.apply_step(Upper);
    r.computed();
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    r.app.begin_edit(true).unwrap();
    r.app.accept_edit("still transient").unwrap();
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    r.app.apply_step(Trim);
    r.computed();
    r.app.set_bypass(true);
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    assert_eq!(r.app.stats(), (1, 0, 0));
    r.app.cards();
    assert_eq!(r.app.count(), 1);
}

#[test]
fn invalid_fields_cannot_reactivate_a_successful_earlier_fill_or_an_old_revision() {
    use cliploom::template::catalog::Change;
    let mut r = Rig::previewing("first");
    r.app.show_settings();
    r.app
        .change_template(Change::Create {
            name: "title".into(),
            body: "{{项目}}: {{内容}}".into(),
        })
        .unwrap();
    assert!(r.app.templates().current().is_empty());
    r.settle();
    let t = r.app.templates().current()[0].clone();
    r.app
        .change_template(Change::Update {
            id: t.id,
            expected: t.revision,
            name: t.name.clone(),
            body: "{{项目}}={{内容}}".into(),
        })
        .unwrap();
    r.settle();
    assert_eq!(
        r.app.templates().get(t.id, t.revision).unwrap().body,
        t.body
    );
    let changed = r.app.templates().latest(t.id).unwrap();
    r.app.open(Invocation::default());
    r.app.open_preview();
    let fields = [Some("project".into())];
    assert!(r.app.try_template(t.id, t.revision, &fields).is_err());
    r.app
        .try_template(changed.id, changed.revision, &fields)
        .unwrap();
    let initial = r.computed();
    assert_eq!(r.app.output_text(), Some("project=first"));
    assert!(
        r.app
            .try_template(changed.id, changed.revision, &[Some("a".repeat(4097))])
            .is_err()
    );
    assert!(r.app.confirm_template().is_err());
    assert!(r.app.submit(Intent::Copy, initial).is_err());
    assert_eq!(r.app.output_text(), Some("first"));
    r.app
        .try_template(changed.id, changed.revision, &fields)
        .unwrap();
    r.computed();
    r.app.confirm_template().unwrap();
    let key = r.app.selected.ready().unwrap();
    r.app.submit(Intent::Copy, key).unwrap();
    r.accepted();
    assert_eq!(
        r.host.0.lock().unwrap().last,
        Some(("project=first".into(), WriteMode::User))
    );
    assert_eq!(r.app.count(), 1);
}

#[test]
fn leaving_settings_cannot_apply_a_template_while_its_deletion_is_unsettled() {
    use cliploom::template::catalog::Change;
    let mut r = Rig::previewing("unchanged");
    r.app.show_settings();
    r.app
        .change_template(Change::Create {
            name: "subject".into(),
            body: "{{内容}}".into(),
        })
        .unwrap();
    r.settle();
    let def = r.app.templates().current()[0].clone();
    r.app
        .change_template(Change::Delete {
            id: def.id,
            expected: def.revision,
        })
        .unwrap();
    r.app.open(Invocation::default());
    r.app.open_preview();
    assert!(r.app.updating_templates());
    assert!(r.app.try_template(def.id, def.revision, &[]).is_err());
    r.settle();
    assert!(!r.app.updating_templates());
    assert!(r.app.try_template(def.id, def.revision, &[]).is_err());
    assert!(r.app.confirm_template().is_err());
    assert_eq!(r.app.output_text(), Some("unchanged"));
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[path = "actions/empty.rs"]
mod empty;
#[path = "actions/revise.rs"]
mod revise;

#[test]
fn t21_damaged_json_needs_a_specific_copy_and_never_reanchors_a_changed_clipboard() {
    let mut r = Rig::new();
    r.app.set_policy(Policy {
        mask: Some(": ".into()),
        ..Default::default()
    });
    r.enable();
    r.publish(r#"{"a":1}"#);
    r.app.open(Invocation::default());
    r.app.open_preview();
    let old = r.app.selected.ready().unwrap();
    assert!(r.app.copy_reviewed_text(old, false).is_err());
    r.app.apply_step(PrettyJson);
    let view = r.computed();
    assert!(r.app.preview().unwrap().damaged_json_text());
    for intent in [Intent::Copy, Intent::Paste, Intent::Replace] {
        assert!(r.app.submit(intent, view).is_err());
    }
    assert!(!r.app.can_save_copy() && r.app.save_copy(view).is_err());
    assert!(r.app.manual_rule().is_err() && r.app.begin_edit(true).is_err());
    assert!(r.app.copy_reviewed_text(old, false).is_err());
    assert!(r.app.copy_reviewed_text(view, true).is_err());
    r.change("new board");
    r.app.copy_reviewed_text(view, false).unwrap();
    r.until(|s| !s.busy());
    assert!(!r.app.can_replace() && r.app.copy_reviewed_text(view, false).is_err());
    assert_eq!(r.app.stats().1, 0);
    let board = r.host.0.lock().unwrap();
    assert!(board.last.is_none() && board.text == "new board");
}
