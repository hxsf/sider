//! T27–T32. Exercise the same engine used for live events with synthetic
//! payloads only. Positive evidence belongs to a single selected version.
use super::*;
use crate::rules::{
    Route, Spec, Step,
    book::Change,
    conditions::{Conditions, Field, MatchMode, Test},
};
mod save;

fn rule(name: &str, hook: Hook, steps: Vec<Step>) -> Spec {
    Spec {
        save: Default::default(),
        name: name.into(),
        hook,
        conditions: Conditions::default(),
        steps,
        stop: false,
    }
}

fn action(action: Action, route: Route) -> Step {
    Step {
        route,
        ..Step::new(Op::Transform(action))
    }
}

fn test(field: Field, value: &str) -> Test {
    Test {
        field,
        value: value.into(),
        not: false,
    }
}

fn publish(book: &mut Book, id: Option<u64>, spec: Spec) -> Pin {
    book.apply(book.revision, Change::Draft { id, spec })
        .unwrap();
    let id = id.unwrap_or_else(|| book.entries.last().unwrap().id);
    book.apply(book.revision, Change::Publish(id)).unwrap();
    Pin {
        id,
        revision: book.record(id).unwrap().active.unwrap(),
    }
}

fn environment(book: Book, templates: Catalog) -> Environment {
    plan::validate(&book, &templates).unwrap();
    Environment {
        book: Arc::new(book),
        templates,
        policy: Policy::default(),
        date: "2026-12-31".into(),
    }
}

fn input(text: &str) -> Input {
    Input {
        data: Arc::new(Payload::plain(text)),
        source: Origin::Unknown,
        target: None,
        answers: Vec::new(),
    }
}

fn sample(text: &str) -> Sample {
    Sample {
        text: text.into(),
        ..Sample::default()
    }
}

#[test]
fn t21_post_mask_json_damage_never_advances_an_automatic_lane_or_a_trial() {
    for (op, text, mask) in [
        (Action::PrettyJson, r#"{"key":1}"#, ": "),
        (Action::CompactJson, r#"{ "key" : 1 }"#, ":1"),
    ] {
        for hook in [Hook::Copy, Hook::Paste] {
            let mut book = Book::default();
            let pin = publish(
                &mut book,
                None,
                rule("json", hook, vec![action(op, Route::Both)]),
            );
            let mut env = environment(book, Catalog::default());
            env.policy.mask = Some(mask.into());
            let result = env.run(hook, &input(text), None, || true).unwrap();
            assert!(
                result
                    .error
                    .as_ref()
                    .is_some_and(|e| e.contains("遮盖改变了 JSON 结构"))
            );
            assert!(result.history.is_none() && result.system.is_none() && result.output.is_none());
            assert!(result.paste_actions.is_empty() && result.applied.is_empty());
            let trial = env.simulate(42, pin, &sample(text), || true).unwrap();
            assert!(!trial.positive && trial.certified.is_none());
            assert!(trial.history.is_none() && trial.system.is_none() && trial.output.is_none());
        }
    }
}

#[test]
fn t27_automatic_steps_count_expanded_successes_and_discard_an_unusable_prefix() {
    let mut book = Book::default();
    let flow = publish(
        &mut book,
        None,
        rule(
            "cleanup",
            Hook::Flow,
            vec![
                action(Action::Trim, Route::History),
                action(Action::CleanLink, Route::History),
            ],
        ),
    );
    let rule_pin = publish(
        &mut book,
        None,
        rule("expanded", Hook::Paste, vec![Step::new(Op::Workflow(flow))]),
    );
    let env = environment(book, Catalog::default());
    for (text, removed) in [
        (
            "  https://example.com/a?utm_source=a&utm_source=b  ",
            Some(2),
        ),
        ("https://example.com/a?id=42", Some(0)),
        ("https://example.com/a?utm_source=a&sig=example", None),
    ] {
        let out = env.run(Hook::Paste, &input(text), None, || true).unwrap();
        assert!(out.output.is_some());
        assert_eq!(out.paste_steps, 1 + usize::from(removed.is_some()));
        assert_eq!(out.paste_steps, out.paste_actions.len());
        assert!(
            out.paste_actions
                .iter()
                .all(|action| action.rule == rule_pin)
        );
        assert_eq!(out.paste_actions[0].action, Action::Trim);
        assert_eq!(out.paste_actions.last().unwrap().removed, removed);
    }
    let mut broken = (*env.book).clone();
    publish(
        &mut broken,
        None,
        rule(
            "wrong format",
            Hook::Paste,
            vec![action(Action::CompactJson, Route::History)],
        ),
    );
    let failed = environment(broken, Catalog::default())
        .run(
            Hook::Paste,
            &input("https://example.com/a?utm_source=a"),
            None,
            || true,
        )
        .unwrap();
    assert!(failed.output.is_none() && failed.error.is_some());
    assert!(failed.paste_actions.is_empty() && failed.paste_steps == 0);
}

#[test]
fn t32_source_policy_precedes_body_processing_actions_guards_and_paste_prompts() {
    for hook in [Hook::Copy, Hook::Block, Hook::Paste, Hook::Save] {
        let mut book = Book::default();
        let mut spec = rule(
            "fixture",
            hook,
            match hook {
                Hook::Copy => vec![action(Action::Upper, Route::Both)],
                Hook::Block | Hook::Save => vec![],
                Hook::Paste => vec![Step::new(Op::Template(Pin { id: 0, revision: 1 }))],
                Hook::Flow => unreachable!(),
            },
        );
        if hook == Hook::Save {
            spec.save.group = "private group".into();
        }
        spec.conditions.tests.push(test(Field::Contains, "example"));
        let selected = publish(&mut book, None, spec);
        let mut env = environment(book, Catalog::default());
        for (origin, excluded, strict, reason) in [
            ("Foo.exe", "FOO", false, "已排除"),
            ("notepad.exe", "记事本", false, "已排除"),
            ("com.apple.Terminal", "终端", true, "已排除"),
            ("  ", "", true, "严格模式"),
        ] {
            env.policy.strict = strict;
            env.policy.excluded = vec![excluded.into()];
            let mut example = sample("https://example.com/");
            example.source = origin.into();
            // Even an invalid payload should not be inspected first.
            for invalid in [false, true] {
                if invalid {
                    example.text.clear();
                }
                let report = env.simulate(12, selected, &example, || true).unwrap();
                assert!(report.summary.contains(reason) && !report.summary.contains("example"));
                assert!(
                    !report.positive && report.stopped_by.is_none() && report.missing.is_none()
                );
                assert!(report.trace.is_empty() && report.source_check.is_none());
                assert!(
                    report.history.is_none() && report.system.is_none() && report.output.is_none()
                );
            }
        }
    }
}

#[test]
fn t32_strict_source_comparison_does_not_replay_the_body_or_gate_standalone_flows() {
    let mut book = Book::default();
    let op = action(Action::Trim, Route::History);
    let copy = publish(&mut book, None, rule("copy", Hook::Copy, vec![op]));
    let flow = publish(&mut book, None, rule("flow", Hook::Flow, vec![op]));
    let mut env = environment(book, Catalog::default());
    env.policy.strict = true;
    let mut example = sample(" result ");
    let report = env.simulate(1, flow, &example, || true).unwrap();
    assert!(report.positive && report.source_check.is_none());
    example.source = "Example.exe".into();
    let report = env.simulate(2, copy, &example, || true).unwrap();
    assert!(report.positive && report.history.as_deref() == Some("result"));
    let comparison = report.source_check.unwrap();
    assert!(comparison.caution && comparison.unverified.contains("严格模式拦截"));
}

#[test]
fn a_display_name_is_not_an_alternative_rule_identifier() {
    let mut book = Book::default();
    let mut spec = rule(
        "fixture",
        Hook::Paste,
        vec![action(Action::Trim, Route::History)],
    );
    let raw = "Obsidian.exe";
    let display = crate::platform::application_name(raw);
    assert_eq!(display, "Obsidian");
    spec.conditions.tests.push(test(Field::Target, display));
    let selected = publish(&mut book, None, spec);
    let env = environment(book, Catalog::default());
    let mut example = sample(" result ");
    example.target = raw.into();
    assert!(
        !env.simulate(1, selected, &example, || true)
            .unwrap()
            .positive
    );
    let mut live = input(&example.text);
    live.target = Some(raw.into());
    assert!(
        env.run(Hook::Paste, &live, None, || true)
            .unwrap()
            .matched
            .is_empty()
    );
}

#[test]
fn t27_a_complete_paste_stop_identifies_its_active_version_and_the_merged_trial_runs_once() {
    let mut book = Book::default();
    let mut a = Spec {
        hook: Hook::Paste,
        stop: true,
        ..Spec::default()
    };
    let mut old = a.clone();
    old.steps[0].op = Op::Transform(Action::Trim);
    let first = publish(&mut book, None, old);
    let parent = publish(&mut book, Some(first.id), a.clone());
    a.name = "手动链接".into();
    a.stop = false;
    a.steps = vec![Step::new(Op::Template(Pin { id: 0, revision: 1 }))];
    book.apply(book.revision, Change::Draft { id: None, spec: a })
        .unwrap();
    let draft = book.entries.last().unwrap().id;

    let mut standalone = book.clone();
    standalone
        .apply(standalone.revision, Change::Publish(draft))
        .unwrap();
    let env = environment(standalone, Catalog::default());
    let pin = Pin {
        id: draft,
        revision: 1,
    };
    let mut example = sample("https://example.com/a?utm_source=sample#intro");
    let stopped = env.simulate(1, pin, &example, || true).unwrap();
    assert_eq!(stopped.stopped_by, Some(parent));
    assert!(!stopped.positive && stopped.missing.is_none());
    assert!(stopped.trace.iter().any(|row| row.contains("未到达")));
    let signed = sample("https://example.com/a?utm_source=x&X-Amz-Signature=sample");
    let skipped = env.simulate(2, pin, &signed, || true).unwrap();
    assert!(skipped.trace.iter().any(|row| row.contains("已跳过")));
    assert!(skipped.stopped_by.is_none() && !skipped.positive);
    assert!(
        env.simulate(3, parent, &example, || true)
            .unwrap()
            .stopped_by
            .is_none()
    );

    book.apply(book.revision, Change::Merge { parent, draft })
        .unwrap();
    let env = environment(book, Catalog::default());
    let merged = Pin {
        revision: 3,
        ..parent
    };
    let need = env.simulate(4, merged, &example, || true).unwrap();
    assert!(need.missing.is_some() && !need.positive && need.output.is_none());
    assert!(need.first_output.is_none() && need.certified.is_none());
    assert!(need.stopped_by.is_none());
    example.answers.push(vec![Some("临时标题".into())]);
    let reviewed = env.simulate(5, merged, &example, || true).unwrap();
    assert!(reviewed.positive && reviewed.stopped_by.is_none());
    assert_eq!(reviewed.certified, Some(merged));
    assert_eq!(
        reviewed.first_output.as_deref(),
        Some("https://example.com/a#intro")
    );
    assert!(reviewed.output.as_deref() == Some("[临时标题](https://example.com/a#intro)"));
    assert_eq!(
        reviewed
            .trace
            .iter()
            .filter(|s| s.contains(Action::CleanLink.title()))
            .count(),
        1
    );
    let saved = serde_json::to_string(&*env.book).unwrap();
    assert!(!saved.contains("临时标题") && !saved.contains("example.com"));
    let live = env
        .run(Hook::Paste, &input(&example.text), None, || true)
        .unwrap();
    assert!(live.missing.is_some() && live.output.is_none());
}

#[test]
fn a_failed_or_unreached_paste_rule_never_supplies_a_merge_parent() {
    let mut b = Book::default();
    let first = Spec {
        hook: Hook::Paste,
        stop: true,
        steps: vec![Step::new(Op::Transform(Action::PrettyJson))],
        ..Spec::default()
    };
    publish(&mut b, None, first);
    let next = Spec {
        hook: Hook::Paste,
        stop: true,
        ..Spec::default()
    };
    publish(&mut b, None, next.clone());
    let later = publish(
        &mut b,
        None,
        Spec {
            stop: false,
            ..next
        },
    );
    let env = environment(b, Catalog::default());
    let failed = env
        .simulate(
            9,
            later,
            &sample("https://example.com/?utm_source=x"),
            || true,
        )
        .unwrap();
    assert!(failed.stopped_by.is_none() && failed.output.is_none() && !failed.positive);
}

#[test]
fn t29_predicates_read_the_original_while_each_lane_accumulates_its_own_actions() {
    let source = " A \n A ";
    let mut b = Book::default();
    let mut selection = None;
    for (name, op, route) in [
        ("unique", Action::Deduplicate, Route::History),
        ("trim", Action::TrimLines, Route::System),
        ("lower", Action::Lower, Route::System),
    ] {
        let mut s = rule(name, Hook::Copy, vec![action(op, route)]);
        s.conditions.tests.push(test(Field::Contains, source));
        selection = Some(publish(&mut b, None, s));
    }
    let env = environment(b, Catalog::default());
    let event = input(source);
    let live = env.run(Hook::Copy, &event, None, || true).unwrap();
    assert_eq!(live.matched, ["unique", "trim", "lower"]);
    assert!(live.history.unwrap().text == " A ");
    assert!(live.system.unwrap().text == "a\na");
    assert!(event.data.text == source);
    let report = env
        .simulate(31, selection.unwrap(), &sample(source), || true)
        .unwrap();
    assert_eq!(report.request, 31);
    assert!(report.positive && report.history.as_deref() == Some(" A "));
    assert!(report.system.as_deref() == Some("a\na") && report.output.is_none());

    let stale = std::cell::Cell::new(0);
    assert!(
        env.run(Hook::Copy, &event, None, || {
            stale.set(stale.get() + 1);
            stale.get() < 5
        })
        .is_none()
    );
}

#[test]
fn history_only_meeting_cleanup_never_creates_a_system_candidate() {
    let mut b = Book::default();
    let pin = publish(
        &mut b,
        None,
        rule(
            "meeting",
            Hook::Copy,
            vec![
                action(Action::TrimLines, Route::History),
                action(Action::Deduplicate, Route::History),
            ],
        ),
    );
    let m4 = "会议要点\n    更新安装指南\n整理会议记录\n更新安装指南";
    let m3 = "会议要点\n更新安装指南\n整理会议记录";
    let env = environment(b, Catalog::default());
    let report = env.simulate(7, pin, &sample(m4), || true).unwrap();
    assert!(report.positive && report.history.as_deref() == Some(m3));
    assert!(report.system.is_none() && report.output.is_none());
    assert!(report.source_check.is_none());
}

#[test]
fn t28_a_negated_unknown_source_cannot_match_but_a_proven_target_can() {
    let mut b = Book::default();
    let mut s = rule(
        "target",
        Hook::Paste,
        vec![action(Action::Lower, Route::History)],
    );
    s.conditions = Conditions {
        mode: MatchMode::Any,
        tests: vec![
            Test {
                not: true,
                ..test(Field::Source, "Editor")
            },
            test(Field::Target, "Notes"),
        ],
    };
    let pin = publish(&mut b, None, s);
    let env = environment(b, Catalog::default());
    let mut event = input("CASE");
    event.source = Origin::Inferred("Browser".into());
    let unchanged = env.run(Hook::Paste, &event, None, || true).unwrap();
    assert!(unchanged.matched.is_empty() && unchanged.output.unwrap().text == "CASE");
    let mut example = sample("CASE");
    let unknown = env.simulate(8, pin, &example, || true).unwrap();
    assert!(!unknown.positive && unknown.trace.iter().any(|t| t.contains("无法判定")));
    example.target = " notes ".into();
    let target = env.simulate(9, pin, &example, || true).unwrap();
    assert!(target.positive && target.output.as_deref() == Some("case"));
    assert!(target.trace.iter().any(|t| t.contains("仅目标命中")));
    example.source = "Browser".into();
    let both = env.simulate(10, pin, &example, || true).unwrap();
    assert!(both.positive && !both.trace.iter().any(|t| t.contains("仅目标命中")));
    let check = both.source_check.unwrap();
    assert!(check.unverified.contains("仅目标命中") && !check.hide_outputs);
}

#[test]
fn source_check_replays_all_guards_without_changing_the_reviewed_sample_or_live_event() {
    let mut b = Book::default();
    let pin = publish(
        &mut b,
        None,
        rule(
            "upper",
            Hook::Copy,
            vec![action(Action::Upper, Route::Both)],
        ),
    );
    let mut guard = rule("guard", Hook::Block, vec![]);
    guard.conditions.tests.push(test(Field::Source, "Private"));
    let guard = publish(&mut b, None, guard);
    let env = environment(b, Catalog::default());
    let mut example = sample("distinctive-input");
    example.source = "Editor".into();
    let report = env.simulate(71, pin, &example, || true).unwrap();
    let check = report.source_check.unwrap();
    assert!(
        report
            .cases
            .iter()
            .all(|c| c.history.is_none() && c.system.is_none() && c.output.is_none())
    );
    assert!(report.positive && report.request == 71);
    assert!(check.unverified.contains("阻止保存") && check.reason.contains("一律"));
    assert!(check.hide_outputs && report.history.is_none() && report.system.is_none());
    assert!(
        report
            .trace
            .iter()
            .all(|s| !s.to_lowercase().contains("distinctive"))
    );
    let mut event = input(&example.text);
    event.source = Origin::Verified(example.source.clone());
    let original = env.run(Hook::Copy, &event, None, || true).unwrap();
    assert!(!original.blocked && original.history.unwrap().text == "DISTINCTIVE-INPUT");
    event.source = Origin::Inferred(example.source.clone());
    assert!(env.run(Hook::Copy, &event, None, || true).unwrap().blocked);

    let no_proof = env.simulate(72, guard, &example, || true).unwrap();
    assert!(!no_proof.positive && no_proof.source_check.unwrap().hide_outputs);
    example.source = "Private".into();
    let proof = env.simulate(73, guard, &example, || true).unwrap();
    assert!(proof.positive && proof.source_check.unwrap().sample.contains("命中禁止保存"));
}

#[test]
fn a_source_stop_can_release_a_later_template_but_cannot_supply_its_answers_or_proof() {
    let mut b = Book::default();
    let step = Step::new(Op::Template(Pin { id: 0, revision: 3 }));
    let flow = publish(&mut b, None, rule("reusable", Hook::Flow, vec![step]));
    let mut early = rule("early", Hook::Paste, vec![Step::new(Op::Workflow(flow))]);
    early.stop = true;
    early.conditions.tests.push(test(Field::Source, "Editor"));
    let first = publish(&mut b, None, early);
    let later = publish(&mut b, None, rule("later", Hook::Paste, vec![step]));
    let env = environment(b, Catalog::default());
    let mut example = sample("sample");
    example.source = "Editor".into();
    example
        .answers
        .push(vec![Some("private answer".into()), None]);
    let original = env.simulate(74, first, &example, || true).unwrap();
    let check = original.source_check.unwrap();
    assert!(original.positive && original.missing.is_none());
    assert!(check.unverified.contains("待补填") && !check.reason.contains("private answer"));
    let hidden = env.simulate(75, later, &example, || true).unwrap();
    assert!(!hidden.positive && hidden.source_check.unwrap().sample.contains("未到达"));
}

#[test]
fn an_earlier_source_step_can_change_the_result_without_changing_the_selected_rule_match() {
    let mut b = Book::default();
    let mut early = rule(
        "early",
        Hook::Copy,
        vec![action(Action::Upper, Route::History)],
    );
    early.conditions.tests.push(test(Field::Source, "Editor"));
    publish(&mut b, None, early);
    let later = publish(
        &mut b,
        None,
        rule(
            "later",
            Hook::Copy,
            vec![action(Action::Trim, Route::History)],
        ),
    );
    let env = environment(b, Catalog::default());
    let mut example = sample(" mixed ");
    example.source = "Editor".into();
    let result = env.simulate(76, later, &example, || true).unwrap();
    assert!(result.positive && result.history.as_deref() == Some("MIXED"));
    let check = result.source_check.unwrap();
    assert_eq!(check.sample, check.unverified);
    assert!(check.caution && check.reason.contains("历史候选不同"));
}

#[test]
fn stop_hides_later_copy_rules_but_not_exclusions_or_a_separate_paste() {
    let mut b = Book::default();
    let mut first = rule(
        "first",
        Hook::Copy,
        vec![action(Action::Upper, Route::Both)],
    );
    first.stop = true;
    let first = publish(&mut b, None, first);
    let later = publish(
        &mut b,
        None,
        rule(
            "later",
            Hook::Copy,
            vec![action(Action::Lower, Route::Both)],
        ),
    );
    let mut block = rule("guard", Hook::Block, vec![]);
    block.conditions = Conditions {
        mode: MatchMode::Any,
        tests: vec![
            test(Field::Contains, "deny"),
            test(Field::Contains, "PRIVATE"),
        ],
    };
    let guard = publish(&mut b, None, block);
    publish(
        &mut b,
        None,
        rule(
            "paste",
            Hook::Paste,
            vec![action(Action::Lower, Route::History)],
        ),
    );
    let env = environment(b, Catalog::default());

    let stopped = env.simulate(1, later, &sample("mixed"), || true).unwrap();
    assert!(!stopped.positive);
    assert!(stopped.stopped_by.is_none());
    assert!(
        stopped
            .trace
            .iter()
            .any(|t| t.contains("later") && t.contains("未到达"))
    );
    assert!(
        stopped.history.as_deref() == Some("MIXED") && stopped.system.as_deref() == Some("MIXED")
    );
    let paste = env
        .run(Hook::Paste, &input("MiXeD"), None, || true)
        .unwrap();
    assert!(paste.output.unwrap().text == "mixed");

    // One exclusion matches only the initial input and one only the result.
    for text in ["deny", "private"] {
        let blocked = env.run(Hook::Copy, &input(text), None, || true).unwrap();
        assert!(blocked.blocked && blocked.history.is_none() && blocked.system.is_none());
        let rejected = env.simulate(2, first, &sample(text), || true).unwrap();
        assert!(!rejected.positive && rejected.history.is_none() && rejected.system.is_none());
        let proof = env.simulate(3, guard, &sample(text), || true).unwrap();
        assert!(proof.positive && proof.history.is_none() && proof.system.is_none());
        assert!(proof.stopped_by.is_none());
    }
}

#[test]
fn pause_preserves_exclusions_and_uncertainty_is_neither_consent_nor_a_positive_example() {
    let mut b = Book::default();
    publish(
        &mut b,
        None,
        rule(
            "ordinary",
            Hook::Copy,
            vec![action(Action::Upper, Route::Both)],
        ),
    );
    let mut block = rule("guard", Hook::Block, vec![]);
    block.conditions.tests.push(Test {
        not: true,
        ..test(Field::Source, "Editor")
    });
    let guard = publish(&mut b, None, block);
    b.apply(b.revision, Change::Pause(true)).unwrap();
    let env = environment(b, Catalog::default());
    assert!(!env.enabled(Hook::Copy) && env.enabled(Hook::Block));
    let mut event = input("approved");
    for source in [
        Origin::Unknown,
        Origin::Manual,
        Origin::Inferred("Editor".into()),
        Origin::Verified("Other".into()),
    ] {
        event.source = source;
        let result = env.run(Hook::Copy, &event, None, || true).unwrap();
        assert!(result.blocked && result.history.is_none() && result.system.is_none());
        assert!(result.matched.is_empty());
    }
    let report = env
        .simulate(4, guard, &sample("approved"), || true)
        .unwrap();
    assert!(!report.positive && report.history.is_none() && report.system.is_none());
    event.source = Origin::Verified("Editor".into());
    let allowed = env.run(Hook::Copy, &event, None, || true).unwrap();
    assert!(!allowed.blocked && allowed.system.is_none());
    assert!(Arc::ptr_eq(allowed.history.as_ref().unwrap(), &event.data));
}

#[test]
fn an_alternate_that_reaches_a_rule_cannot_create_a_primary_step_or_publication_proof() {
    let mut b = Book::default();
    let mut spec = rule(
        "target",
        Hook::Paste,
        vec![action(Action::Upper, Route::History)],
    );
    spec.conditions.tests.push(test(
        Field::Target,
        if cfg!(windows) {
            "WeChat.exe"
        } else {
            "微信"
        },
    ));
    let selected = publish(&mut b, None, spec);
    let env = environment(b, Catalog::default());
    let mut main = sample("mixed");
    main.target = "Editor".into();
    let report = env.simulate(1, selected, &main, || true).unwrap();
    assert!(report.steps.is_empty() && !report.positive && report.certified.is_none());
    assert_eq!(report.cases[0].completed, 0);
    assert_eq!(report.cases[1].completed, 1);
    assert_eq!(report.output.as_deref(), Some("mixed"));
    assert_eq!(report.cases[1].output.as_ref().unwrap().excerpt, "MIXED");
}

#[test]
fn a_protective_signature_skip_does_not_count_as_a_successful_execution() {
    let mut b = Book::default();
    let pin = publish(
        &mut b,
        None,
        rule(
            "clean",
            Hook::Copy,
            vec![action(Action::CleanLink, Route::Both)],
        ),
    );
    let env = environment(b, Catalog::default());
    let signed = "https://example.com/a?utm_source=mail&X-Amz-Signature=example#intro";
    let report = env.simulate(1, pin, &sample(signed), || true).unwrap();
    assert!(!report.positive && report.history.as_deref() == Some(signed));
    assert!(report.certified.is_none() && report.steps.len() == 2);
    assert!(report.steps.iter().all(|e| e.status == Execution::Skipped));
    assert!(report.system.is_none() && report.trace.iter().any(|t| t.contains("已跳过")));
    let regular = sample("https://example.com/a?utm_source=mail#intro");
    let valid = env.simulate(2, pin, &regular, || true).unwrap();
    assert_eq!(valid.certified, Some(pin));
    assert_eq!(valid.steps.len(), 2);
    assert_eq!(valid.steps[0].invocation.lane, Lane::History);
    assert_eq!(valid.steps[1].invocation.lane, Lane::System);
    assert!(valid.steps.iter().all(|e| e.status
        == Execution::Done {
            output: Shape::Text,
            changed: true
        }));
    assert!(valid.positive && valid.history.as_deref() == Some("https://example.com/a#intro"));
    assert!(valid.history == valid.system);
}

#[test]
fn a_late_failure_revokes_an_earlier_positive_and_discards_both_outputs() {
    let mut b = Book::default();
    let earlier = publish(
        &mut b,
        None,
        rule("trim", Hook::Copy, vec![action(Action::Trim, Route::Both)]),
    );
    publish(
        &mut b,
        None,
        rule(
            "json",
            Hook::Copy,
            vec![action(Action::PrettyJson, Route::System)],
        ),
    );
    let env = environment(b, Catalog::default());
    let invalid = input("   not JSON   ");
    let result = env.run(Hook::Copy, &invalid, None, || true).unwrap();
    assert!(result.error.is_some() && result.history.is_none() && result.system.is_none());
    let report = env
        .simulate(5, earlier, &sample(&invalid.data.text), || true)
        .unwrap();
    assert!(!report.positive && report.history.is_none() && report.system.is_none());
    assert!(report.trace.iter().any(|t| t.contains("已执行")));
    assert!(report.certified.is_none() && report.steps.last().unwrap().status == Execution::Failed);
}

#[test]
fn each_invocation_of_one_template_has_its_own_answers_and_missing_slot() {
    let mut c = Catalog::default();
    c.apply(crate::template::catalog::Change::Create {
        name: "greeting".into(),
        body: "{{姓名}} / {{姓名}} · {{内容}}".into(),
    })
    .unwrap();
    let template = Pin {
        id: c.current()[0].id,
        revision: 1,
    };
    let mut b = Book::default();
    let flow = publish(
        &mut b,
        None,
        rule(
            "reusable",
            Hook::Flow,
            vec![Step::new(Op::Template(template))],
        ),
    );
    let pin = publish(
        &mut b,
        None,
        rule(
            "compound",
            Hook::Paste,
            vec![Step::new(Op::Workflow(flow)); 2],
        ),
    );
    let env = environment(b, c);
    let mut example = sample("initial");
    let first = env.simulate(1, pin, &example, || true).unwrap();
    assert!(!first.positive && first.output.is_none());
    let missing = first.missing.unwrap();
    assert_eq!(missing.slot, 0);
    assert_eq!(missing.pin, template);
    assert_eq!(missing.fields.len(), 1);
    assert_eq!(missing.invocation.root, pin);
    assert_eq!(missing.invocation.step.id, 1);
    assert_eq!(
        missing.invocation.calls,
        [crate::rules::Call {
            step: 1,
            action_version: 1,
            flow
        }]
    );
    assert_eq!(first.steps[0].status, Execution::Missing);
    example.answer_paths.push(Some(missing.invocation.clone()));
    example.answers.push(vec![Some("{{日期}}".into())]);
    let second = env.simulate(2, pin, &example, || true).unwrap();
    assert!(!second.positive && second.output.is_none());
    let next = second.missing.unwrap();
    assert_eq!(next.slot, 1);
    assert_eq!(next.invocation.calls[0].step, 2);
    assert_eq!(next.invocation.step, missing.invocation.step);
    example.answer_paths.push(Some(next.invocation.clone()));
    example.answers.push(vec![Some("　 ".into())]);
    let blank = env.simulate(3, pin, &example, || true).unwrap();
    assert!(!blank.positive && blank.output.is_none());
    assert_eq!(blank.missing.unwrap().slot, 1);
    example.answers[1] = vec![Some("B".into())];
    let mut wrong = example.clone();
    wrong.answer_paths.swap(0, 1);
    let misplaced = env.simulate(4, pin, &wrong, || true).unwrap();
    assert!(misplaced.certified.is_none() && misplaced.output.is_none());
    assert_eq!(misplaced.missing.unwrap().invocation, missing.invocation);
    let full = env.simulate(4, pin, &example, || true).unwrap();
    assert!(
        full.positive && full.output.as_deref() == Some("B / B · {{日期}} / {{日期}} · initial")
    );
    assert!(full.first_output.is_none());
    assert_eq!(full.steps.len(), 2);
    assert_eq!(full.steps[0].invocation, missing.invocation);
    assert_eq!(full.steps[1].invocation, next.invocation);
    let mut event = input("initial");
    event.answers = example
        .answers
        .into_iter()
        .zip(&full.steps)
        .map(|(values, step)| Answer {
            values,
            invocation: Some(step.invocation.clone()),
        })
        .collect();
    let actual = env.run(Hook::Paste, &event, None, || true).unwrap();
    assert!(actual.transient && actual.output.unwrap().text == full.output.unwrap());
    event.answers.swap(0, 1);
    let bad = env.run(Hook::Paste, &event, None, || true).unwrap();
    assert!(bad.output.is_none() && bad.missing.unwrap().invocation == missing.invocation);
}

#[test]
fn a_nested_flow_keeps_its_callers_and_dual_lanes_but_ignores_disabled_steps_and_alternates() {
    let mut b = Book::default();
    let flow = publish(
        &mut b,
        None,
        rule(
            "leaf",
            Hook::Flow,
            vec![
                Step {
                    enabled: false,
                    ..action(Action::Upper, Route::Both)
                },
                action(Action::Markdown, Route::System),
                action(Action::Trim, Route::History),
            ],
        ),
    );
    let outer = publish(
        &mut b,
        None,
        rule("outer", Hook::Flow, vec![Step::new(Op::Workflow(flow))]),
    );
    let caller = publish(
        &mut b,
        None,
        rule(
            "caller",
            Hook::Copy,
            vec![Step {
                route: Route::Both,
                ..Step::new(Op::Workflow(outer))
            }],
        ),
    );
    let env = environment(b, Catalog::default());
    let mut doc = sample("Sample");
    doc.html = Some("<p>Sample</p>".into());
    let report = env.simulate(1, caller, &doc, || true).unwrap();
    assert_eq!(report.certified, Some(caller));
    assert_eq!(report.cases.len(), 3);
    assert_eq!(report.steps.len(), 4);
    for (i, observation) in report.steps.iter().enumerate() {
        let path = &observation.invocation;
        assert_eq!(path.root, caller);
        assert_eq!(
            path.calls.iter().map(|c| c.flow).collect::<Vec<_>>(),
            [outer, flow]
        );
        assert!(
            path.calls
                .iter()
                .all(|c| c.step == 1 && c.action_version == 1)
        );
        assert_eq!(path.step.id, if i < 2 { 2 } else { 3 });
        assert_eq!(
            path.lane,
            if i % 2 == 0 {
                Lane::History
            } else {
                Lane::System
            }
        );
        assert_eq!(
            observation.input,
            if i < 2 { Shape::Html } else { Shape::Text }
        );
        assert!(matches!(
            observation.status,
            Execution::Done {
                output: Shape::Text,
                ..
            }
        ));
        assert!(report.trace[observation.trace_index].contains("已执行"));
    }
    assert!(report.first_output.is_none());
}

#[test]
fn pinned_flow_versions_survive_activation_and_stale_simulations_cannot_certify_them() {
    let mut b = Book::default();
    let old = publish(
        &mut b,
        None,
        rule(
            "case",
            Hook::Flow,
            vec![action(Action::Lower, Route::History)],
        ),
    );
    let new = publish(
        &mut b,
        Some(old.id),
        rule(
            "case",
            Hook::Flow,
            vec![action(Action::Upper, Route::System)],
        ),
    );
    let both = publish(
        &mut b,
        None,
        rule(
            "pinned",
            Hook::Copy,
            vec![
                Step {
                    route: Route::System,
                    ..Step::new(Op::Workflow(old))
                },
                Step {
                    route: Route::History,
                    ..Step::new(Op::Workflow(new))
                },
            ],
        ),
    );
    for (active, stale) in [(new, old), (old, new)] {
        b.apply(b.revision, Change::Activate(active)).unwrap();
        let env = environment(b.clone(), Catalog::default());
        let report = env.simulate(1, both, &sample("MiXeD"), || true).unwrap();
        assert!(report.positive && report.history.as_deref() == Some("MIXED"));
        assert!(report.system.as_deref() == Some("mixed"));
        let wrong = env.simulate(2, stale, &sample("MiXeD"), || true).unwrap();
        assert!(!wrong.positive && wrong.output.is_none());
    }
}

#[test]
fn manual_save_only_checks_the_exclusions_and_never_runs_copy_actions() {
    let mut b = Book::default();
    publish(
        &mut b,
        None,
        rule(
            "ordinary",
            Hook::Copy,
            vec![action(Action::Lower, Route::Both)],
        ),
    );
    let mut guard = rule("exclude", Hook::Block, vec![]);
    guard
        .conditions
        .tests
        .push(test(Field::Contains, "blocked"));
    publish(&mut b, None, guard);
    let env = environment(b, Catalog::default());
    let mut manual = input("UNCHANGED");
    manual.source = Origin::Manual;
    let allowed = env.run(Hook::Block, &manual, None, || true).unwrap();
    assert!(!allowed.blocked && allowed.matched.is_empty() && allowed.system.is_none());
    assert!(Arc::ptr_eq(allowed.history.as_ref().unwrap(), &manual.data));
    manual.data = Arc::new(Payload::plain("blocked"));
    let denied = env.run(Hook::Block, &manual, None, || true).unwrap();
    assert!(denied.blocked && denied.history.is_none() && denied.system.is_none());
}

#[test]
fn automatic_copy_uses_definition_defaults_and_rechecks_protection_between_steps() {
    let mut b = Book::default();
    let pin = publish(
        &mut b,
        None,
        rule(
            "excerpt",
            Hook::Copy,
            vec![
                action(Action::Lower, Route::Both),
                action(Action::Upper, Route::System),
                Step::new(Op::Template(Pin { id: 0, revision: 2 })),
            ],
        ),
    );
    let mut env = environment(b, Catalog::default());
    env.policy.mask = Some("sample".into());
    let mut example = sample("SAMPLE Note");
    example.answers = vec![vec![Some("form value".into())]];
    let report = env.simulate(13, pin, &example, || true).unwrap();
    assert!(report.positive && report.missing.is_none());
    assert!(report.history.as_deref() == Some("2026-12-31 · 摘录\n••• note"));
    assert!(report.system.as_deref() == Some("••• NOTE"));
    let actual = env
        .run(Hook::Copy, &input(&example.text), None, || true)
        .unwrap();
    assert!(!actual.transient);
    assert!(actual.history.unwrap().text == report.history.unwrap());
    assert!(actual.system.unwrap().text == report.system.unwrap());
}

#[test]
fn u07_rows_use_real_conditions_and_do_not_publish_a_failed_main_sample() {
    let mut book = Book::default();
    let mut candidate = Spec {
        hook: Hook::Paste,
        ..Spec::default()
    };
    candidate.conditions.tests.extend([
        test(Field::Source, "Browser"),
        test(Field::Target, "Obsidian"),
    ]);
    let id = publish(&mut book, None, candidate);
    let mut env = environment(book, Catalog::default());
    let mut primary = sample("https://example.com/doc?id=7&utm_source=a#here");
    primary.source = "Browser".into();
    primary.target = "Obsidian".into();
    let report = env.simulate(1, id, &primary, || true).unwrap();
    assert!(report.positive && report.cases.len() == 4);
    let rows = &report.cases;
    assert_eq!(
        rows.iter().map(|c| c.condition).collect::<Vec<_>>(),
        ["命中", "未命中", "无法判定", "命中"]
    );
    assert!(rows[0].output.as_ref().unwrap().excerpt == "https://example.com/doc?id=7#here");
    assert!(
        rows[1].reason.contains("目标")
            && rows[1].completed == 0
            && !rows[1].output.as_ref().unwrap().changed
    );
    assert!(rows[2].reason.contains("来源") && rows[2].completed == 0);
    assert!(rows[3].reason.contains("签名") && rows[3].skipped == 1 && rows[3].completed == 0);
    assert!(
        rows[3]
            .output
            .as_ref()
            .unwrap()
            .excerpt
            .contains("signature=sample#here")
    );
    assert!(rows.iter().all(|r| r.planned == [0, 1, 1]));
    env.policy.strict = true;
    let strict = env.simulate(2, id, &primary, || true).unwrap();
    assert!(
        strict.positive && strict.cases[2].output.is_none() && strict.cases[2].planned == [0; 3]
    );
    assert!(strict.cases[2].reason.contains("严格"));
    env.policy.strict = false;
    let mut draft = Spec {
        hook: Hook::Paste,
        ..Spec::default()
    };
    draft.conditions.tests.push(test(
        Field::Target,
        if cfg!(windows) {
            "WeChat.exe"
        } else {
            "微信"
        },
    ));
    let mut b = Book::default();
    let id = publish(&mut b, None, draft);
    let other = environment(b, Catalog::default())
        .simulate(3, id, &primary, || true)
        .unwrap();
    assert!(
        !other.positive
            && other.cases[1].completed == 1
            && other.cases[1].output.as_ref().unwrap().changed
    );
}

#[test]
fn u21_unconditional_and_intercepted_cases_have_no_manufactured_misses_or_egress() {
    let mut b = Book::default();
    let id = publish(
        &mut b,
        None,
        rule("trim", Hook::Copy, vec![action(Action::Trim, Route::Both)]),
    );
    let mut env = environment(b, Catalog::default());
    for configured in [false, true] {
        if configured {
            env.policy.excluded.push("PrivateApp".into());
        }
        let before = env.policy.clone();
        let report = env.simulate(1, id, &sample("  sample  "), || true).unwrap();
        assert!(report.positive && report.cases.len() == 3 && env.policy == before);
        let rows = &report.cases;
        assert_eq!(rows[0].planned, [1, 1, 0]);
        assert!(rows[0].completed == 2 && rows[0].history.as_ref().unwrap().excerpt == "sample");
        assert!(
            rows[1].condition == "命中" && rows[1].completed == 2 && rows[1].planned == [1, 0, 0]
        );
        let blocked = &rows[2];
        assert_eq!(blocked.label.contains("假设"), !configured);
        assert!(
            blocked.condition == "隐私拦截" && blocked.planned == [0; 3] && blocked.completed == 0
        );
        assert!(blocked.history.is_none() && blocked.system.is_none() && blocked.output.is_none());
    }
    let mut blocked = sample(" sample ");
    blocked.source = "PrivateApp".into();
    let report = env.simulate(2, id, &blocked, || true).unwrap();
    assert!(!report.positive && report.cases.is_empty() && report.trace.is_empty());
}

#[test]
fn generated_cases_cannot_borrow_answers_and_cannot_bypass_a_stop() {
    let mut b = Book::default();
    let mut stop = rule(
        "stop",
        Hook::Paste,
        vec![action(Action::Trim, Route::History)],
    );
    stop.stop = true;
    stop.conditions.tests.push(test(Field::Target, "Editor"));
    publish(&mut b, None, stop);
    let later = publish(
        &mut b,
        None,
        rule(
            "need",
            Hook::Paste,
            vec![Step::new(Op::Template(Pin { id: 0, revision: 1 }))],
        ),
    );
    let mut primary = sample("https://example.com/view");
    primary.target = "Editor".into();
    primary.answers = vec![vec![Some("primary answer".into())]];
    let env = environment(b, Catalog::default());
    let r = env.simulate(1, later, &primary, || true).unwrap();
    assert!(!r.positive && r.cases[0].condition == "未到达");
    assert!(r.cases[1].reason.contains("必填") && r.cases[1].output.is_none());
    assert_eq!(r.cases[1].planned, [0; 3]);
    assert!(r.cases[2].condition == "未到达" && r.cases[3].condition == "未到达");
    primary.target = "Different".into();
    let r = env.simulate(2, later, &primary, || true).unwrap();
    assert!(
        r.positive
            && r.cases[0]
                .output
                .as_ref()
                .unwrap()
                .excerpt
                .contains("primary answer")
    );
    assert!(
        r.cases
            .iter()
            .skip(1)
            .all(|c| c.output.is_none() && c.reason.contains("必填"))
    );
}

#[test]
fn comparisons_count_physical_lines_and_never_relabel_the_same_target() {
    let mut b = Book::default();
    let mut spec = rule(
        "paste",
        Hook::Paste,
        vec![action(Action::Upper, Route::History)],
    );
    spec.conditions.tests.push(test(Field::Target, "微信"));
    let id = publish(&mut b, None, spec);
    let env = environment(b, Catalog::default());
    for target in ["微信", "WeChat.EXE", "com.tencent.xinWeChat", "Weixin.exe"] {
        let mut main = sample("one\rtwo\r\nthree\nfour\r");
        main.target = target.into();
        let report = env.simulate(4, id, &main, || true).unwrap();
        assert_eq!(report.positive, target == "微信");
        assert_eq!(report.cases[0].output.as_ref().unwrap().lines, 4);
        assert_ne!(report.cases[1].label, "改投微信");
        assert_eq!(report.cases[1].condition, "未命中");
    }
}
