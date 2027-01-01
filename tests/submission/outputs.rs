//! T17. Exercise the live coordinator and worker with an isolated dual-format
//! clipboard, including the platform read-back of the exact format set.
use super::*;
use cliploom::{
    model::Policy,
    rules::{Hook, Op, Spec, Step},
    session::ManualOutput::{self, Plain, Processed, Rich},
    transform::{Action, KEEP_HTML_LIMIT},
};

const TEXT: &str = "https://example.com/guide?utm_source=A&id=42&utm_medium=B#install";
const HTML: &str = "<p><b>Guide</b> <a href=\"https://example.com/guide\">Read more</a></p>";
const CLEAN: &str = "https://example.com/guide?id=42#install";
const KEPT: &str = "https://example.com/guide?id=42&utm_medium=B#install";

fn source(r: &mut Rig, text: &str, html: Option<&str>) {
    r.app.dismiss();
    r.host.publish_formats(text, html);
    (r.notify)(NativeEvent::Changed);
    r.wait(|s| s.count() == 1 && !s.is_saving());
    r.app.open(r.host.invocation());
    r.wait(|s| s.selected_row().is_some());
    assert!(r.app.target_available());
    r.app.open_preview();
}

fn preview() -> Rig {
    let mut r = rule_library();
    source(&mut r, TEXT, Some(HTML));
    assert!(r.app.can_keep_format() && r.app.manual_output().is_none());
    assert!(r.app.choose_manual_output(r.key(), Rich).is_err());
    r
}

fn computed(r: &mut Rig) {
    r.wait(|s| s.preview().is_some_and(|p| !p.pending));
}

fn choose(r: &mut Rig, mode: ManualOutput) {
    let old = r.key();
    let request = r.app.preview().unwrap().request;
    assert_ne!(r.app.manual_output(), Some(mode));
    r.app.choose_manual_output(old, mode).unwrap();
    let pending = r.key();
    assert_ne!(old, pending);
    assert_ne!(r.app.preview().unwrap().request, request);
    assert_eq!(r.app.choose_manual_output(old, Rich), Err(Fault::Expired));
    assert_eq!(r.app.submit(Intent::Copy, old), Err(Fault::Expired));
    if mode == Processed {
        assert!(r.app.preview().unwrap().pending);
        assert!(r.app.output_text().is_none() && r.app.manual_output().is_none());
        assert_eq!(r.app.choose_manual_output(pending, Plain), Err(Fault::Busy));
        assert!(r.app.submit(Intent::Copy, pending).is_err());
        computed(r);
        assert_ne!(r.key(), pending);
        assert!(r.app.submit(Intent::Copy, pending).is_err());
    } else {
        assert_eq!(r.app.output_text(), Some(TEXT));
        let p = r.app.preview().unwrap();
        assert_eq!(p.bypassed_steps(), Some(p.steps.len()));
        assert!(!r.app.can_save_copy());
    }
    assert_eq!(r.app.manual_output(), Some(mode));
    assert_eq!(r.app.rich_output(), mode == Rich);
    assert_eq!(r.app.can_keep_format(), mode == Rich);
    assert_eq!(r.host.state().restores, 0);
    assert_eq!(r.app.stats(), (1, 0, 0));
    r.no_commit();
}

#[test]
fn every_choice_writes_only_the_explicitly_selected_representations() {
    for (mode, text, html) in [
        (Plain, TEXT, None),
        (Rich, TEXT, Some(HTML)),
        (Processed, CLEAN, None),
    ] {
        let mut r = preview();
        r.app.apply_step(Action::CleanLink);
        computed(&mut r);
        assert_eq!(r.app.manual_output(), Some(Processed));
        assert_eq!(r.app.output_text(), Some(CLEAN));
        choose(&mut r, Plain);
        assert!(r.app.target_available());
        choose(&mut r, Rich);
        assert!(r.app.target_name().is_none());
        assert_eq!(r.app.submit(Intent::Paste, r.key()), Err(Fault::Denied));
        // Neither an unbound format control nor a stale bypass gesture can
        // turn the reviewed rich pair into another output.
        r.app.set_rich_output(false);
        r.app.set_bypass(false);
        assert_eq!(r.app.manual_output(), Some(Rich));
        choose(&mut r, Plain);
        assert!(!r.app.target_available());
        if mode != Plain {
            choose(&mut r, mode);
        }
        assert_eq!(r.app.output_text(), Some(text));
        assert_eq!(r.app.submit(Intent::Paste, r.key()), Err(Fault::Denied));
        r.submit(Intent::Copy);
        r.settled();
        assert_eq!(r.app.verified_writes(), 1);
        assert_eq!(r.app.sent_count, 0);
        let state = r.host.state();
        assert_eq!(state.text, text);
        assert_eq!(state.html.as_deref(), html);
        assert_eq!(state.writes, [(2, WriteMode::User)]);
        assert!(state.sends.is_empty() && state.restores == 0);
    }
}

#[test]
fn template_answers_and_link_parameter_choices_survive_only_in_the_manual_plan() {
    let mut r = preview();
    r.app.apply_step(Action::CleanLink);
    computed(&mut r);
    r.app.set_link_keep(2, true);
    computed(&mut r);
    assert_eq!(r.app.output_text(), Some(KEPT));
    r.app.try_template(0, 1, &[Some("Trial".into())]).unwrap();
    computed(&mut r);
    assert!(r.app.manual_output().is_none());
    assert_eq!(r.app.choose_manual_output(r.key(), Rich), Err(Fault::Busy));
    r.app.confirm_template().unwrap();
    let filled = format!("[Trial]({KEPT})");
    assert_eq!(r.app.output_text(), Some(filled.as_str()));
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    choose(&mut r, Rich);
    choose(&mut r, Plain);
    choose(&mut r, Rich);
    choose(&mut r, Processed);
    assert_eq!(r.app.output_text(), Some(filled.as_str()));
    assert!(r.app.transient_output() && !r.app.can_save_copy());
    assert!(r.app.save_copy(r.key()).is_err());
    r.app.undo_step();
    computed(&mut r);
    assert_eq!(r.app.output_text(), Some(KEPT));
    assert!(
        r.app
            .preview()
            .unwrap()
            .params
            .iter()
            .any(|p| p.index == 2 && p.keep)
    );
    r.no_commit();
}

fn denied(r: &mut Rig) {
    let view = r.key();
    assert!(r.app.manual_output().is_none());
    for mode in [Rich, Plain, Processed] {
        assert!(r.app.choose_manual_output(view, mode).is_err());
        assert_eq!(r.key(), view);
    }
    r.no_commit();
}

#[test]
fn neither_a_failed_nor_a_pending_plan_can_gain_format_authority_by_skipping() {
    for action in [Action::CleanLink, Action::PrettyJson] {
        let mut r = preview();
        r.app.apply_step(action);
        if action == Action::PrettyJson {
            computed(&mut r);
            assert!(r.app.preview().unwrap().error.is_some());
        } else {
            assert!(r.app.preview().unwrap().pending);
        }
        denied(&mut r);
        r.app.set_bypass(true);
        assert!(r.app.preview().unwrap().bypassed_steps().is_none());
        denied(&mut r);
        r.app.set_rich_output(true);
        assert!(!r.app.rich_output());
    }
}

#[test]
fn an_edit_a_reopened_panel_and_a_queued_lock_retire_the_old_selector() {
    let mut r = preview();
    r.app.apply_step(Action::CleanLink);
    computed(&mut r);
    let first = r.key();
    assert_eq!(r.app.begin_edit(true).unwrap(), CLEAN);
    denied(&mut r);
    r.app.cancel_edit();
    assert_eq!(r.app.choose_manual_output(first, Rich), Err(Fault::Expired));
    choose(&mut r, Rich);
    let before = r.key();
    r.app.dismiss();
    r.app.open(r.host.invocation());
    r.wait(|s| s.selected_row().is_some());
    r.app.open_preview();
    assert!(!r.app.rich_output() && r.app.can_keep_format());
    r.app.set_rich_output(true);
    assert!(r.app.rich_output() && r.app.manual_output().is_none());
    r.app.set_rich_output(false);
    r.app.apply_step(Action::CleanLink);
    computed(&mut r);
    assert_eq!(
        r.app.choose_manual_output(before, Plain),
        Err(Fault::Expired)
    );
    assert_eq!(r.app.submit(Intent::Copy, before), Err(Fault::Expired));
    assert_eq!(r.app.manual_output(), Some(Processed));
    (r.notify)(NativeEvent::Lock);
    denied(&mut r);
    r.app.pump();
    assert!(r.app.preview().is_none());
    r.no_commit();
}

#[test]
fn changed_board_cannot_turn_a_rich_copy_into_a_plain_replacement() {
    let mut r = preview();
    r.app.apply_step(Action::CleanLink);
    computed(&mut r);
    choose(&mut r, Rich);
    let previous = r.key();
    r.host.publish("newer");
    r.submit(Intent::Copy);
    r.wait(|s| s.screen == Screen::Conflict);
    assert!(!r.app.can_replace());
    assert_eq!(
        r.app.choose_manual_output(previous, Plain),
        Err(Fault::Expired)
    );
    denied(&mut r);
    r.app.arm_replace();
    assert_eq!(r.app.screen, Screen::Conflict);
    assert!(r.app.submit(Intent::Replace, r.key()).is_err());
    assert_eq!(r.host.state().text, "newer");
    r.no_commit();
}

fn enable_rule(r: &mut Rig, hook: Hook, action: Action) {
    publish_library_rule(
        r,
        Spec {
            hook,
            conditions: Default::default(),
            steps: vec![Step::new(Op::Transform(action))],
            ..Spec::default()
        },
        0,
    );
}

#[test]
fn automatic_results_with_a_manual_append_or_an_expired_target_never_enable_the_selector() {
    let mut r = rule_library();
    enable_rule(&mut r, Hook::Paste, Action::Upper);
    source(&mut r, TEXT, Some(HTML));
    assert!(r.app.can_keep_format());
    r.app.review_paste();
    computed(&mut r);
    r.app.apply_step(Action::Trim);
    computed(&mut r);
    assert!(r.app.preview().unwrap().automatic);
    denied(&mut r);
    r.app.set_bypass(true);
    assert_eq!(r.app.preview().unwrap().bypassed_steps(), Some(2));
    denied(&mut r);
    r.app.set_bypass(false);
    computed(&mut r);
    r.app.release_target();
    assert!(r.app.preview().unwrap().frozen);
    denied(&mut r);
}

#[test]
fn missing_unsafe_oversized_or_masked_html_cannot_be_revived() {
    let large = "x".repeat(KEEP_HTML_LIMIT + 1);
    for (html, masked) in [
        (None, false),
        (Some("<script>hidden()</script>"), false),
        (Some(large.as_str()), false),
        (Some(HTML), true),
    ] {
        let mut r = rule_library();
        if masked {
            r.app.set_policy(Policy {
                mask: Some("guide".into()),
                ..Policy::default()
            });
            r.wait(|s| s.primed() && !s.is_saving());
        }
        source(&mut r, TEXT, html);
        assert!(!r.app.can_keep_format());
        r.app.apply_step(Action::Upper);
        computed(&mut r);
        denied(&mut r);
        r.app.set_bypass(true);
        denied(&mut r);
        assert_eq!(r.app.selected_row().unwrap().protected, masked);
        if masked {
            assert!(!r.app.selected_row().unwrap().has_html());
            assert!(r.app.output_text().unwrap().contains("•••"));
        }
    }
}

#[test]
fn skipping_a_later_edit_only_returns_the_three_line_history_copy() {
    let mut r = rule_library();
    enable_rule(&mut r, Hook::Copy, Action::Deduplicate);
    source(
        &mut r,
        "one\ntwo\ntwo\nthree",
        Some("<p>one<br>two<br>two<br>three</p>"),
    );
    assert!(!r.app.selected_row().unwrap().has_html());
    r.app.apply_step(Action::Upper);
    computed(&mut r);
    denied(&mut r);
    r.app.set_bypass(true);
    denied(&mut r);
    assert_eq!(r.app.output_text(), Some("one\ntwo\nthree"));
    r.submit(Intent::Copy);
    r.settled();
    assert_eq!(r.app.verified_writes(), 1);
    let state = r.host.state();
    assert_eq!(state.text, "one\ntwo\nthree");
    assert!(state.html.is_none() && state.sends.is_empty());
}
