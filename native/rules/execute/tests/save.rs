//! A real publication candidate and a live event share a single ordered
//! history lane. All inputs are synthetic and never touch system storage.
use super::*;

fn saving(name: &str, group: &str, plain: bool) -> Spec {
    let mut spec = rule(name, Hook::Save, vec![]);
    spec.save.group = group.into();
    spec.save.plain_text = plain;
    spec
}

fn rich(text: &str) -> Input {
    let mut event = input(text);
    Arc::make_mut(&mut event.data).html = Some(format!("<p>{text}</p>"));
    event
}

fn no_output(out: &Outcome) {
    assert!(out.history.is_none() && out.system.is_none() && out.output.is_none());
    assert!(out.save.is_empty() && out.applied.is_empty());
}

#[test]
fn copy_then_save_matches_the_candidate_and_each_stop_only_affects_its_own_stage() {
    let mut b = Book::default();
    let mut group = saving("first", "来自上游", true);
    group.conditions.tests.push(test(Field::Contains, "MIXED"));
    group.stop = true;
    let selected = publish(&mut b, None, group);
    let mut copy = rule(
        "copy",
        Hook::Copy,
        vec![
            action(Action::Upper, Route::History),
            action(Action::Trim, Route::System),
        ],
    );
    copy.stop = true;
    let upstream = publish(&mut b, None, copy);
    let later = publish(&mut b, None, saving("later", "unused", false));
    publish(
        &mut b,
        None,
        rule(
            "other copy",
            Hook::Copy,
            vec![action(Action::Lower, Route::Both)],
        ),
    );
    let env = environment(b, Catalog::default());
    let event = input(" mixed ");
    let out = env.run(Hook::Copy, &event, None, || true).unwrap();
    assert_eq!(out.matched_pins, [upstream, selected]);
    assert_eq!(out.applied, [upstream]);
    assert_eq!(out.history.unwrap().text, " MIXED ");
    assert_eq!(out.system.unwrap().text, "mixed");
    assert_eq!(out.save.group, "来自上游");
    assert!(out.save.plain_text);
    for (pin, reached) in [(upstream, true), (selected, true), (later, false)] {
        let report = env
            .simulate(1, pin, &sample(&event.data.text), || true)
            .unwrap();
        assert_eq!(report.certified, reached.then_some(pin));
        assert_eq!(report.history.as_deref(), Some(" MIXED "));
        assert_eq!(report.system.as_deref(), Some("mixed"));
        assert_eq!(report.save.group, "来自上游");
        assert!(report.save.plain_text && report.cases[0].save == report.save);
        assert_eq!(report.cases[0].planned, [1, 1, 0]);
        assert_eq!(
            report.cases[0].condition,
            if reached { "命中" } else { "未到达" }
        );
        // The alternate shopping list reaches the later rule. This cannot
        // certify that rule for a principal sample stopped by the first.
        assert_eq!(report.cases[1].save.group, "unused");
        assert!(!report.cases[1].save.plain_text && report.cases[2].save.is_empty());
        assert!(report.trace.iter().any(|t| t.contains("已是纯文本")));
        assert!(!report.trace.iter().any(|t| t.contains("已移除 HTML")));
    }
}

#[test]
fn every_save_condition_sees_the_same_html_and_only_one_pin_represents_its_removal() {
    let mut b = Book::default();
    let first = publish(&mut b, None, saving("one", "A", true));
    let mut group = saving("two", " B ", false);
    group.conditions.tests.push(test(Field::Kind, "html"));
    let second = publish(&mut b, None, group);
    publish(&mut b, None, saving("three", "", true));
    publish(
        &mut b,
        None,
        rule(
            "system",
            Hook::Copy,
            vec![action(Action::Lower, Route::System)],
        ),
    );
    let env = environment(b, Catalog::default());
    let event = rich("MiXeD");
    let out = env.run(Hook::Copy, &event, None, || true).unwrap();
    assert_eq!(out.applied, [first]);
    assert_eq!(out.save.group, "B");
    assert!(out.save.plain_text && event.data.html.is_some());
    assert!(*out.history.unwrap() == Payload::plain("MiXeD"));
    assert!(*out.system.unwrap() == Payload::plain("mixed"));
    let mut doc = sample("MiXeD");
    doc.html = event.data.html.clone();
    let r = env.simulate(2, second, &doc, || true).unwrap();
    assert_eq!(r.certified, Some(second));
    assert!(r.cases[0].history.as_ref().unwrap().changed);
    assert!(r.save.group == "B" && r.save.plain_text);
    assert_eq!(
        r.trace.iter().filter(|t| t.contains("已移除 HTML")).count(),
        1
    );
    assert!(r.trace.iter().any(|t| t.contains("已是纯文本")));
    let text = env.simulate(3, second, &sample("MiXeD"), || true).unwrap();
    assert!(!text.positive && text.save.group == "A");
}

#[test]
fn manual_does_not_run_copy_paste_never_runs_save_and_pausing_keeps_guards_live() {
    let mut b = Book::default();
    publish(
        &mut b,
        None,
        rule("copy", Hook::Copy, vec![action(Action::Upper, Route::Both)]),
    );
    let id = publish(&mut b, None, saving("group", "Work", false));
    let mut guard = rule("deny", Hook::Block, vec![]);
    guard.conditions.tests.push(test(Field::Contains, "deny"));
    publish(&mut b, None, guard);
    let mut manual = input("mixed");
    manual.source = Origin::Manual;
    let env = environment(b.clone(), Catalog::default());
    let saved = env.run(Hook::Block, &manual, None, || true).unwrap();
    assert_eq!(saved.matched_pins, [id]);
    assert!(saved.applied.is_empty() && saved.system.is_none());
    assert!(Arc::ptr_eq(saved.history.as_ref().unwrap(), &manual.data));
    assert_eq!(saved.save.group, "Work");
    let paste = env.run(Hook::Paste, &manual, None, || true).unwrap();
    assert!(paste.save.is_empty() && paste.output.unwrap().text == "mixed");
    b.apply(b.revision, Change::Pause(true)).unwrap();
    let paused = environment(b, Catalog::default());
    assert!(!paused.enabled(Hook::Save) && paused.enabled(Hook::Block));
    for hook in [Hook::Copy, Hook::Block] {
        let out = paused.run(hook, &manual, None, || true).unwrap();
        assert!(out.save.is_empty() && out.history.unwrap().text == "mixed");
        no_output(&paused.run(hook, &input("deny"), None, || true).unwrap());
    }
    let trial = paused.simulate(4, id, &sample("mixed"), || true).unwrap();
    assert!(
        trial.positive && trial.save.group == "Work" && trial.history.as_deref() == Some("MIXED")
    );
}

#[test]
fn a_guard_on_the_original_candidate_or_final_representation_blocks_both_lanes() {
    for guard in [
        test(Field::Contains, "mixed"),
        test(Field::Contains, "MIXED"),
        test(Field::Kind, "html"),
        Test {
            not: true,
            ..test(Field::Kind, "html")
        },
    ] {
        let mut b = Book::default();
        let route = if guard.field == Field::Kind {
            Route::System
        } else {
            Route::Both
        };
        let copy = publish(
            &mut b,
            None,
            rule("copy", Hook::Copy, vec![action(Action::Upper, route)]),
        );
        let save = publish(&mut b, None, saving("save", "not exposed", true));
        let mut exclude = rule("deny", Hook::Block, vec![]);
        exclude.conditions.tests.push(guard);
        let block = publish(&mut b, None, exclude);
        let env = environment(b, Catalog::default());
        let raw = rich("mixed");
        let r = env.run(Hook::Copy, &raw, None, || true).unwrap();
        assert!(r.blocked);
        no_output(&r);
        let mut doc = sample("mixed");
        doc.html = raw.data.html.clone();
        for pin in [copy, save, block] {
            let report = env.simulate(5, pin, &doc, || true).unwrap();
            assert_eq!(report.certified, (pin == block).then_some(block));
            assert!(report.history.is_none() && report.system.is_none() && report.save.is_empty());
            if let Some(primary) = report.cases.first() {
                assert!(primary.save.is_empty() && primary.planned == [0; 3]);
            }
        }
    }
}

#[test]
fn uncertain_source_never_grants_a_negated_match_or_leaks_group_metadata() {
    let mut b = Book::default();
    let mut group = saving("source", "private-group", true);
    group.conditions.tests.push(Test {
        not: true,
        ..test(Field::Source, "Other")
    });
    let id = publish(&mut b, None, group);
    let env = environment(b.clone(), Catalog::default());
    let mut raw = input("value");
    for source in [
        Origin::Unknown,
        Origin::Manual,
        Origin::Inferred("Known".into()),
    ] {
        raw.source = source;
        let r = env.run(Hook::Copy, &raw, None, || true).unwrap();
        assert!(r.save.is_empty() && r.applied.is_empty());
    }
    let unknown = env.simulate(6, id, &sample("value"), || true).unwrap();
    assert!(!unknown.positive && unknown.cases[0].condition == "无法判定");
    let mut guard = rule("guard", Hook::Block, vec![]);
    guard.conditions.tests.push(test(Field::Source, "Secret"));
    publish(&mut b, None, guard);
    let env = environment(b, Catalog::default());
    let mut doc = sample("value");
    doc.source = "Known".into();
    let r = env.simulate(7, id, &doc, || true).unwrap();
    assert!(r.positive && r.source_check.unwrap().hide_outputs);
    assert!(r.history.is_none() && r.save.is_empty());
    assert!(r.trace.iter().all(|t| !t.contains("private-group")));
    assert!(r.cases.iter().all(|c| c.save.is_empty()
        && c.history.is_none()
        && c.planned == [0; 3]
        && !c.reason.contains("private-group")));
}

#[test]
fn a_plain_text_constraint_can_approve_plain_input_but_never_an_empty_or_failed_one() {
    let mut b = Book::default();
    let selected = publish(&mut b, None, saving("plain", "", true));
    let env = environment(b.clone(), Catalog::default());
    let allowed = env
        .simulate(1, selected, &sample("sample"), || true)
        .unwrap();
    assert_eq!(allowed.certified, Some(selected));
    assert!(allowed.save.plain_text && allowed.history.as_deref() == Some("sample"));
    assert!(allowed.trace.iter().any(|line| line.contains("已是纯文本")));
    let empty = env.simulate(2, selected, &sample(""), || true).unwrap();
    assert!(empty.certified.is_none() && empty.save.is_empty());

    // A failed upstream action cannot authorize the apparently matching
    // Save proposal, or leave behind its earlier system candidate.
    publish(
        &mut b,
        None,
        rule(
            "upstream",
            Hook::Copy,
            vec![
                action(Action::Upper, Route::System),
                action(Action::PrettyJson, Route::History),
            ],
        ),
    );
    let env = environment(b, Catalog::default());
    let failed = env
        .simulate(3, selected, &sample("not JSON"), || true)
        .unwrap();
    assert!(!failed.positive && failed.certified.is_none() && failed.save.is_empty());
    assert!(
        failed.history.is_none() && failed.system.is_none() && failed.cases[0].planned == [0; 3]
    );
    no_output(
        &env.run(Hook::Copy, &input("not JSON"), None, || true)
            .unwrap(),
    );
}

#[test]
fn pictures_can_be_grouped_without_text_actions_and_decode_failure_revokes_the_group() {
    let mut b = Book::default();
    publish(
        &mut b,
        None,
        rule("copy", Hook::Copy, vec![action(Action::Lower, Route::Both)]),
    );
    publish(&mut b, None, saving("plain", "", true));
    let id = publish(&mut b, None, saving("group", "Images", true));
    let mut other = saving("text", "not text", false);
    other.conditions.tests.push(Test {
        not: true,
        ..test(Field::Contains, "unknown")
    });
    publish(&mut b, None, other);
    let mut env = environment(b, Catalog::default());
    env.policy.images = true;
    let mut event = input("");
    event.data = Arc::new(crate::picture::fixture());
    let r = env.run(Hook::Copy, &event, None, || true).unwrap();
    assert!(Arc::ptr_eq(r.history.as_ref().unwrap(), &event.data));
    assert!(r.applied.is_empty() && r.system.is_none() && !r.save.plain_text);
    assert_eq!(r.matched_pins, [id]);
    assert_eq!(r.save.group, "Images");
    drop(r);
    let image = Arc::get_mut(&mut event.data)
        .unwrap()
        .image
        .as_mut()
        .unwrap();
    Arc::get_mut(image).unwrap().bytes = vec![1].into();
    let invalid = env.run(Hook::Copy, &event, None, || true).unwrap();
    assert!(invalid.error.is_some());
    no_output(&invalid);
}

#[test]
fn a_skipped_picture_format_honors_stop_but_never_stops_mandatory_exclusions() {
    for stop in [false, true] {
        let mut book = Book::default();
        let mut plain = saving("plain", "", true);
        plain.stop = stop;
        publish(&mut book, None, plain);
        let group = publish(&mut book, None, saving("group", "Pictures", false));
        let mut guard = rule("guard", Hook::Block, vec![]);
        guard.conditions.tests.push(test(Field::Source, "Private"));
        publish(&mut book, None, guard);
        let mut env = environment(book, Catalog::default());
        env.policy.images = true;
        let mut event = input("");
        event.data = Arc::new(crate::picture::fixture());
        event.source = Origin::Verified("Allowed".into());

        let out = env.run(Hook::Copy, &event, None, || true).unwrap();
        assert!(Arc::ptr_eq(out.history.as_ref().unwrap(), &event.data));
        assert!(out.applied.is_empty() && !out.save.plain_text && out.system.is_none());
        assert_eq!(out.save.group, if stop { "" } else { "Pictures" });
        assert_eq!(out.matched_pins.contains(&group), !stop);
        let trace = env
            .run(Hook::Copy, &event, Some(group.id), || true)
            .unwrap();
        assert_eq!(trace.positive, !stop);
        assert_eq!(trace.trace.iter().any(|line| line.contains("未到达")), stop);

        for source in [Origin::Verified("Private".into()), Origin::Unknown] {
            event.source = source;
            let denied = env.run(Hook::Copy, &event, None, || true).unwrap();
            assert!(denied.blocked);
            no_output(&denied);
        }
    }
}
