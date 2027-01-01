//! Public coordinator API, real rule and storage workers, synthetic host.
//! Withholding pump() separates a request from acceptance of its receipt.
use super::*;
use cliploom::{
    rules::{
        Hook, Op, Pin, Route, Sample, Spec, Step,
        book::Change,
        conditions::{Conditions, Field, Test},
    },
    template::catalog::Change as TemplateChange,
    transform::Action,
};

fn start() -> Rig {
    let mut r = Rig::new();
    r.enable();
    r.app.show_settings();
    r
}

pub(super) fn apply(r: &mut Rig, change: Change) {
    let old = r.app.rules().revision;
    r.app.change_rule(change).unwrap();
    assert!(r.app.updating_rules() && r.app.is_saving());
    assert_eq!(r.app.rules().revision, old);
    r.ready();
    assert!(!r.app.updating_rules());
    assert_eq!(r.app.rules().revision, old + 1);
}

fn draft(r: &mut Rig, spec: Spec) -> u64 {
    apply(r, Change::Draft { id: None, spec });
    let record = r.app.rules().entries.last().unwrap();
    assert!(!record.enabled && record.published().is_none() && record.draft.is_some());
    record.id
}

fn sample(text: &str) -> Sample {
    Sample {
        text: text.into(),
        source: "Test editor".into(),
        ..Sample::default()
    }
}

fn trial(r: &mut Rig, id: u64, sample: &Sample) -> u64 {
    let request = r.app.simulate_rule(Change::Publish(id), sample).unwrap();
    assert!(r.app.simulation().is_none());
    r.until(|s| {
        s.simulation()
            .is_some_and(|result| result.request == request)
    });
    request
}

pub(super) fn enable(r: &mut Rig, spec: Spec, text: &str) -> u64 {
    let id = draft(r, spec);
    let request = trial(r, id, &sample(text));
    assert!(r.app.simulation().unwrap().positive);
    r.app.publish_rule(request).unwrap();
    assert!(r.app.updating_rules() && !r.watching());
    assert!(r.app.rules().record(id).unwrap().published().is_none());
    r.ready();
    let rule = r.app.rules().record(id).unwrap();
    assert!(rule.enabled && rule.published().is_some() && rule.draft.is_none());
    id
}

fn transform(name: &str, action: Action) -> Spec {
    Spec {
        save: Default::default(),
        name: name.into(),
        hook: Hook::Copy,
        conditions: Conditions::default(),
        steps: vec![Step::new(Op::Transform(action))],
        stop: false,
    }
}

#[test]
fn committed_copy_rules_index_the_clean_result_without_touching_the_system_or_older_rows() {
    const PRIOR: &str = "https://example.com/earlier?utm_source=archive";
    const RAW: &str = "https://example.com/guide?id=42&utm_source=newsletter#install";
    const CLEAN: &str = "https://example.com/guide?id=42#install";
    let mut r = start();
    r.publish(PRIOR);
    r.app.open(Invocation::default());
    let prior = r.app.selected.entry().unwrap();
    r.app.show_settings();
    let mut spec = Spec::default();
    spec.steps[0].route = Route::Both;
    let id = draft(&mut r, spec);
    assert!(r.app.change_rule(Change::Publish(id)).is_err());
    let request = trial(&mut r, id, &sample(RAW));
    let report = r.app.simulation().unwrap();
    assert!(report.positive && report.history.as_deref() == Some(CLEAN));
    assert!(report.system.as_deref() == Some(CLEAN));
    assert_eq!(r.app.stats(), (1, 0, 0));
    assert!(!r.app.writeback_enabled());
    r.app.publish_rule(request).unwrap();
    assert!(r.app.updating_rules() && !r.watching());
    assert!(r.app.rules().record(id).unwrap().published().is_none());
    assert!(r.app.publish_rule(request).is_err());
    r.change("before acknowledgement");
    r.ready();
    assert!(r.app.rules().record(id).unwrap().enabled);
    assert_eq!(r.app.stats(), (1, 0, 0));
    r.publish(RAW);
    r.app.open(Invocation::default());
    let saved = r.app.selected_row().unwrap();
    assert!(saved.inline().unwrap().text == CLEAN && saved.id > prior);
    let saved_id = saved.id;
    assert!(r.app.row(prior).unwrap().inline().unwrap().text == PRIOR);
    for (word, expected) in [
        ("newsletter", vec![]),
        ("guide", vec![saved_id]),
        ("utm_source", vec![prior]),
    ] {
        r.app.query = word.into();
        r.app.apply_filter();
        r.until(|s| !s.searching());
        assert_eq!(r.app.matching(), expected);
    }
    assert_eq!(r.app.count(), 2);
    assert_eq!(r.app.stats(), (2, 0, 0));
    let board = r.host.0.lock().unwrap();
    assert!(board.last.is_none() && board.text == RAW && board.writes == 0);
}

#[test]
fn saving_an_edit_keeps_monitoring_on_the_published_version_until_activation() {
    let mut r = start();
    let id = enable(&mut r, transform("case", Action::Upper), "mixed");
    let monitor = r.app.epoch().lease();
    let starts = r.host.0.lock().unwrap().starts;
    let before = r.app.rules().revision;
    r.app
        .change_rule(Change::Draft {
            id: Some(id),
            spec: transform("case", Action::Lower),
        })
        .unwrap();
    assert!(r.app.updating_rules() && r.app.is_saving());
    assert!(r.watching() && r.app.primed() && monitor.valid());
    assert_eq!(r.app.rules().revision, before);
    assert!(r.app.rules().record(id).unwrap().draft.is_none());

    // This generation arrives before pump() has accepted the draft receipt.
    r.publish("Before Ack");
    let saved = r.app.rules().record(id).unwrap();
    assert!(saved.draft.is_some() && saved.active == Some(1));
    assert_eq!(r.app.rules().revision, before + 1);
    assert!(r.watching() && r.app.primed() && monitor.valid());
    assert_eq!(r.host.0.lock().unwrap().starts, starts);
    r.publish("After Ack");

    let request = trial(&mut r, id, &sample("Preview"));
    assert!(r.app.simulation().unwrap().history.as_deref() == Some("preview"));
    r.publish("Before Publish");
    r.app.publish_rule(request).unwrap();
    assert!(!r.watching() && !monitor.valid());
    assert_eq!(r.app.rules().record(id).unwrap().active, Some(1));
    r.ready();
    assert_eq!(r.app.rules().record(id).unwrap().active, Some(2));
    r.publish("After Publish");
    r.app.open(Invocation::default());
    let expected = ["after publish", "BEFORE PUBLISH", "AFTER ACK", "BEFORE ACK"];
    assert_eq!(r.app.matching().len(), expected.len());
    for (&entry, text) in r.app.matching().iter().zip(expected) {
        assert!(r.app.row(entry).unwrap().inline().unwrap().text == text);
    }
    assert_eq!(r.app.stats(), (4, 0, 0));
}

#[test]
fn superseded_samples_and_a_replaced_draft_cannot_reuse_publish_evidence() {
    let mut r = start();
    let id = draft(&mut r, Spec::default());
    let link = sample("https://example.com/?id=42&utm_source=sample");
    let positive = trial(&mut r, id, &link);
    assert!(r.app.simulation().unwrap().positive);
    // Queue a new run and replace it before pumping either worker response.
    let pending = r.app.simulate_rule(Change::Publish(id), &link).unwrap();
    assert!(r.app.publish_rule(positive).is_err());
    let negative = trial(&mut r, id, &sample("ordinary text"));
    assert!(!r.app.simulation().unwrap().positive);
    assert!(r.app.publish_rule(pending).is_err());
    assert!(r.app.publish_rule(negative).is_err());

    let positive = trial(&mut r, id, &link);
    r.app.discard_simulation();
    assert!(r.app.publish_rule(positive).is_err());
    let positive = trial(&mut r, id, &link);
    apply(
        &mut r,
        Change::Draft {
            id: Some(id),
            spec: transform("replacement", Action::Trim),
        },
    );
    assert!(r.app.simulation().is_none());
    assert!(r.app.publish_rule(positive).is_err());
    assert!(r.app.rules().record(id).unwrap().published().is_none());
    assert_eq!(r.app.stats(), (0, 0, 0));
    assert_eq!(r.app.count(), 0);
}

#[test]
fn pause_preserves_storage_exclusions_for_capture_and_explicit_manual_saves() {
    let mut r = start();
    enable(&mut r, transform("capitalize", Action::Upper), "mixed");
    let guard = Spec {
        save: Default::default(),
        name: "private".into(),
        hook: Hook::Block,
        conditions: Conditions {
            tests: vec![Test {
                field: Field::Contains,
                value: "禁止".into(),
                not: false,
            }],
            ..Conditions::default()
        },
        steps: vec![],
        stop: false,
    };
    enable(&mut r, guard, "禁止保存");
    apply(&mut r, Change::Pause(true));
    assert!(r.app.rules().paused && r.app.recording == Recording::On);
    r.change("禁止 自动");
    r.until(|s| s.rule_note().is_some() && !s.is_saving());
    assert!(
        r.app
            .rule_note()
            .is_some_and(|note| note.contains("跳过保存"))
    );
    assert_eq!(r.app.count(), 0);
    r.publish("mixed");
    r.app.open(Invocation::default());
    let original = r.app.selected.entry().unwrap();
    assert!(r.app.row(original).unwrap().inline().unwrap().text == "mixed");

    r.app.begin_edit(true).unwrap();
    r.app.accept_edit("禁止 另存").unwrap();
    assert!(r.app.can_save_copy());
    let key = r.app.selected.ready().unwrap();
    r.app.save_copy(key).unwrap();
    assert!(r.app.is_saving() && !r.app.can_save_copy());
    r.settle();
    assert!(r.app.message.is_some_and(|m| m.contains("阻止另存")));
    assert_eq!(r.app.count(), 1);
    assert!(r.app.row(original).unwrap().inline().unwrap().text == "mixed");

    r.app.show_settings();
    apply(&mut r, Change::Pause(false));
    r.app.open(Invocation::default());
    r.app.begin_edit(false).unwrap();
    r.app.accept_edit("manual").unwrap();
    r.app.save_copy(r.app.selected.ready().unwrap()).unwrap();
    r.settle();
    r.app.open(Invocation::default());
    let manual = r.app.selected_row().unwrap();
    assert!(manual.origin == Origin::Manual && manual.inline().unwrap().text == "manual");
    r.publish("another");
    r.app.open(Invocation::default());
    assert!(r.app.selected_row().unwrap().inline().unwrap().text == "ANOTHER");
    assert_eq!(r.app.stats(), (3, 0, 0));
    assert_eq!(r.app.count(), 3);
}

#[test]
fn draft_and_published_pins_keep_a_template_revision_alive_until_the_last_reference_is_removed() {
    let mut r = start();
    r.app
        .change_template(TemplateChange::Create {
            name: "prefix".into(),
            body: "v1 {{内容}}".into(),
        })
        .unwrap();
    assert!(r.app.updating_templates() && r.app.templates().current().is_empty());
    assert!(!r.app.template_choices().iter().any(|v| v.id != 0));
    r.settle();
    let template = r.app.templates().current()[0].id;
    let pin = Pin {
        id: template,
        revision: 1,
    };
    let mut spec = transform("versioned", Action::Trim);
    spec.steps = vec![Step::new(Op::Template(pin))];
    let id = draft(&mut r, spec);
    let delete = |expected| TemplateChange::Delete {
        id: template,
        expected,
    };
    assert!(r.app.change_template(delete(1)).is_err());
    let evidence = trial(&mut r, id, &sample("example"));
    r.app
        .change_template(TemplateChange::Update {
            id: template,
            expected: 1,
            name: "prefix".into(),
            body: "v2 {{内容}}".into(),
        })
        .unwrap();
    assert_eq!(r.app.templates().latest(template).unwrap().revision, 1);
    r.settle();
    assert_eq!(r.app.templates().latest(template).unwrap().revision, 2);
    assert!(r.app.publish_rule(evidence).is_err());

    let request = trial(&mut r, id, &sample("example"));
    assert!(r.app.simulation().unwrap().history.as_deref() == Some("v1 example"));
    r.app.publish_rule(request).unwrap();
    r.ready();
    assert!(r.app.change_template(delete(2)).is_err());
    r.publish("external");
    r.app.open(Invocation::default());
    assert!(r.app.selected_row().unwrap().inline().unwrap().text == "v1 external");
    r.app.show_settings();
    apply(&mut r, Change::Delete(id));
    r.app.change_template(delete(2)).unwrap();
    r.settle();
    assert!(r.app.templates().get(template, 1).is_none());
    assert!(r.app.templates().get(template, 2).is_none());
    assert_eq!(r.app.stats(), (1, 0, 0));
}

#[test]
fn order_changes_take_effect_on_the_next_observation_after_commit() {
    let mut r = start();
    let upper = enable(&mut r, transform("upper", Action::Upper), "sample");
    let lower = enable(&mut r, transform("lower", Action::Lower), "sample");
    r.publish("First");
    r.app.open(Invocation::default());
    let first = r.app.selected.entry().unwrap();
    assert!(r.app.row(first).unwrap().inline().unwrap().text == "first");
    r.app.show_settings();
    r.app.change_rule(Change::Move(lower, -1)).unwrap();
    assert!(!r.watching() && r.app.updating_rules());
    assert_eq!(r.app.rules().entries[0].id, upper);
    r.ready();
    assert_eq!(r.app.rules().entries[0].id, lower);
    r.publish("Second");
    r.app.open(Invocation::default());
    assert!(r.app.selected_row().unwrap().inline().unwrap().text == "SECOND");
    assert!(r.app.row(first).unwrap().inline().unwrap().text == "first");
    assert_eq!(r.app.stats(), (2, 0, 0));
}

#[test]
fn a_pause_racing_publication_keeps_the_settled_version_and_does_not_resume_or_replay() {
    let mut r = start();
    let id = draft(&mut r, transform("upper", Action::Upper));
    let request = trial(&mut r, id, &sample("example"));
    r.app.publish_rule(request).unwrap();
    assert!(r.app.updating_rules() && !r.watching());
    r.app.set_recording(Recording::Paused);
    r.settle();
    assert!(!r.app.updating_rules() && !r.watching());
    assert_eq!(r.app.recording, Recording::Paused);
    // Either the rule transaction reached its final permit check before
    // pause, or it rolled back. Only the committed catalog may govern reads.
    let rule = r.app.rules().record(id).unwrap();
    let published = rule.published().is_some();
    assert_eq!(published, rule.enabled);
    assert_eq!(published, rule.draft.is_none());
    r.change("not captured");
    r.app.set_recording(Recording::On);
    assert!(!r.watching());
    r.ready();
    assert_eq!(r.app.stats(), (0, 0, 0));
    r.publish("after resume");
    r.app.open(Invocation::default());
    let expected = if published {
        "AFTER RESUME"
    } else {
        "after resume"
    };
    assert!(r.app.selected_row().unwrap().inline().unwrap().text == expected);
    r.app.show_settings();
    assert!(r.app.publish_rule(request).is_err());
    assert_eq!(r.app.stats(), (1, 0, 0));
}

const RAW_FOR_MERGE: &str = "https://example.com/merge?utm_source=preview&id=3#ok";

fn stopped_pair() -> (Rig, Pin, u64) {
    let mut r = start();
    let first = Spec {
        hook: Hook::Paste,
        stop: true,
        ..Spec::default()
    };
    let id = enable(&mut r, first.clone(), RAW_FOR_MERGE);
    let second = Spec {
        name: "仅追加标题".into(),
        stop: false,
        steps: vec![Step::new(Op::Template(Pin { id: 0, revision: 1 }))],
        ..first
    };
    let draft = draft(&mut r, second);
    (r, Pin { id, revision: 1 }, draft)
}

#[test]
fn editing_the_independent_draft_never_changes_a_merged_snapshot_in_flight() {
    let (mut r, parent, draft) = stopped_pair();
    let mut input = sample(RAW_FOR_MERGE);
    let stopped = trial(&mut r, draft, &input);
    let merge = r.app.prepare_merge(stopped).unwrap();
    input.answers.push(vec![Some("DetachedTitle".into())]);
    let reviewed = r.app.simulate_rule(merge, &input).unwrap();
    r.until(|s| s.simulation().is_some_and(|t| t.positive));
    let mut later = r.app.rules().record(draft).unwrap().draft.clone().unwrap();
    later.steps[0].op = Op::Transform(Action::Upper);
    r.app.publish_rule(reviewed).unwrap();
    r.app
        .change_rule(Change::Draft {
            id: Some(draft),
            spec: later.clone(),
        })
        .unwrap();
    assert!(r.app.change_rule(Change::Delete(draft)).is_err());
    assert!(!r.watching());
    r.ready();
    let book = r.app.rules();
    let independent = book.record(draft).unwrap();
    assert!(!independent.enabled && independent.draft.as_ref() == Some(&later));
    let a = book.record(parent.id).unwrap();
    if a.active == Some(2) {
        let step = &a.published().unwrap().steps[1];
        assert_eq!(step.op, Op::Template(Pin { id: 0, revision: 1 }));
    } else {
        assert_eq!(a.active, Some(1));
        assert_eq!(a.published().unwrap().steps.len(), 1);
    }
    assert!(
        !serde_json::to_string(book)
            .unwrap()
            .contains("DetachedTitle")
    );
    assert!(r.app.publish_rule(reviewed).is_err() && r.watching());
    assert_eq!(r.app.stats(), (0, 0, 0));
}

#[test]
fn merge_needs_a_stopped_trial_explicit_choice_and_a_new_complete_result_before_commit() {
    let (mut r, parent, draft) = stopped_pair();
    let change = Change::Merge { parent, draft };
    let mut input = sample(RAW_FOR_MERGE);
    let original = r.app.rules().clone();
    assert!(r.app.change_rule(change.clone()).is_err());
    assert!(r.app.simulate_rule(change.clone(), &input).is_err());
    let stopped = trial(&mut r, draft, &input);
    assert_eq!(r.app.simulation().unwrap().stopped_by, Some(parent));
    assert!(r.app.publish_rule(stopped).is_err());
    assert!(r.app.prepare_merge(stopped + 1).is_err());
    let proposal = r.app.prepare_merge(stopped).unwrap();
    assert!(r.app.simulation().is_none());
    assert!(r.app.prepare_merge(stopped).is_err());
    let missing = r.app.simulate_rule(proposal, &input).unwrap();
    r.until(|s| s.simulation().is_some());
    assert!(r.app.simulation().unwrap().missing.is_some());
    assert!(r.app.publish_rule(missing).is_err());
    r.app.reset_rule_sample();
    input.answers.push(vec![Some("OneUseTitle".into())]);
    let ready = r.app.simulate_rule(change.clone(), &input).unwrap();
    r.until(|s| s.simulation().is_some());
    assert_eq!(
        r.app.simulation().unwrap().output.as_deref(),
        Some("[OneUseTitle](https://example.com/merge?id=3#ok)")
    );
    assert!(r.app.publish_rule(stopped).is_err());
    assert!(r.app.publish_rule(missing).is_err());
    assert!(r.app.rules() == &original);
    r.app.publish_rule(ready).unwrap();
    assert!(r.app.rules() == &original && !r.watching());
    r.ready();
    let book = r.app.rules();
    assert_eq!(book.revision, original.revision + 1);
    assert!(book.pinned(parent) == original.pinned(parent));
    assert_eq!(book.entries[0].active, Some(2));
    assert!(book.entries[0].published().unwrap().stop);
    assert_eq!(book.entries[0].published().unwrap().steps.len(), 2);
    assert!(book.record(draft) == original.record(draft));
    assert!(!serde_json::to_string(book).unwrap().contains("OneUseTitle"));
    assert!(r.app.publish_rule(ready).is_err());
    assert!(r.app.simulate_rule(change, &input).is_err());
    let again = trial(&mut r, draft, &input);
    assert!(r.app.merge_candidate(again).is_none());
    assert_eq!(r.app.stats(), (0, 0, 0));
    assert_eq!(r.app.count(), 0);
}

#[test]
fn saving_only_the_merged_draft_keeps_the_old_plan_and_requires_a_new_positive_trial() {
    let (mut r, parent, draft) = stopped_pair();
    let before = r.app.rules().clone();
    let mut input = sample(RAW_FOR_MERGE);
    let stopped = trial(&mut r, draft, &input);
    assert!(r.app.merge_draft(parent, draft).is_err());
    let merge = r.app.prepare_merge(stopped).unwrap();
    assert!(r.app.keep_manual_template(stopped).is_err());
    input.answers.push(vec![Some("SampleOnly".into())]);
    let ready = r.app.simulate_rule(merge, &input).unwrap();
    r.until(|s| s.simulation().is_some_and(|report| report.positive));
    let candidate = r.app.merge_draft(parent, draft).unwrap();
    r.app.change_rule(candidate).unwrap();
    assert!(r.watching() && r.app.is_saving() && r.app.rules() == &before);
    assert!(r.app.publish_rule(ready).is_err());
    r.ready();
    let saved = r.app.rules().record(parent.id).unwrap();
    assert!(saved.draft.as_ref() == Some(&before.merge_candidate(parent, draft).unwrap()));
    assert_eq!(saved.active, Some(1));
    assert!(saved.enabled && saved.versions == before.entries[0].versions);
    assert!(r.app.rules().record(draft) == before.record(draft));
    assert!(
        !serde_json::to_string(r.app.rules())
            .unwrap()
            .contains("SampleOnly")
    );
    assert!(r.app.publish_rule(ready).is_err() && r.app.merge_draft(parent, draft).is_err());
    let missing = trial(&mut r, parent.id, &sample(RAW_FOR_MERGE));
    assert!(r.app.simulation().unwrap().missing.is_some() && r.app.publish_rule(missing).is_err());
    let fresh = trial(&mut r, parent.id, &input);
    r.app.publish_rule(fresh).unwrap();
    r.ready();
    assert_eq!(r.app.rules().record(parent.id).unwrap().active, Some(2));
    assert!(r.app.rules().record(draft) == before.record(draft));
    assert!(r.app.stats() == (0, 0, 0) && r.app.count() == 0);
}

#[test]
fn keeping_a_manual_form_consumes_the_trial_and_does_not_survive_a_changed_book() {
    let (mut r, parent, draft) = stopped_pair();
    let before = r.app.rules().clone();
    let stale = trial(&mut r, draft, &sample(RAW_FOR_MERGE));
    r.app.reset_rule_sample();
    assert!(r.app.keep_manual_template(stale).is_err());
    let stopped = trial(&mut r, draft, &sample(RAW_FOR_MERGE));
    r.app.keep_manual_template(stopped).unwrap();
    assert_eq!(
        r.app.manual_template_pin(),
        Some(Pin { id: 0, revision: 1 })
    );
    assert!(r.app.simulation().is_none() && r.app.rules() == &before && !r.app.is_saving());
    assert!(r.app.prepare_merge(stopped).is_err() && r.app.publish_rule(stopped).is_err());
    apply(
        &mut r,
        Change::Draft {
            id: Some(draft),
            spec: before.pinned(parent).unwrap().clone(),
        },
    );
    assert!(r.app.manual_template_pin().is_none());
}

#[test]
fn changing_the_pair_or_leaving_the_trial_retires_the_merge_choice() {
    let (mut r, parent, draft) = stopped_pair();
    let input = sample(RAW_FOR_MERGE);
    let request = trial(&mut r, draft, &input);
    let pair = r.app.prepare_merge(request).unwrap();
    let different = Change::Merge {
        parent,
        draft: draft + 1,
    };
    assert!(r.app.simulate_rule(different, &input).is_err());
    r.app.discard_simulation();
    assert!(r.app.simulate_rule(pair.clone(), &input).is_err());
    let request = trial(&mut r, draft, &input);
    r.app.prepare_merge(request).unwrap();
    apply(&mut r, Change::Move(draft, -1));
    assert!(r.app.simulate_rule(pair, &input).is_err());
    assert!(r.app.rules().record(draft).unwrap().active.is_none());
    assert_eq!(r.app.stats(), (0, 0, 0));
}
