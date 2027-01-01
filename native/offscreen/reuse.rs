//! U05/T27. Reuse only the manual configuration of a confirmed operation.
//! The synthetic host panics on a focus transfer or dispatch.
use super::*;
use cliploom::{
    rules::{
        Hook, Op, Pin, Sample, Spec, Step,
        book::Change,
        conditions::{Conditions, Field, MatchMode, Test},
    },
    transform::Action as Transform,
};

const SOURCE: &str = "https://example.com/private-item?utm_source=original-source&id=47";
const CLEAN: &str = "https://example.com/private-item?id=47";
const TARGET: &str = "合成验收接收端长名称测试";
const TITLE: &str = "filled-only-for-this-preview";

fn cards(automatic: bool) -> Fixture {
    cards_from(automatic, Origin::Unknown, 768., 324.)
}

fn cards_from(automatic: bool, origin: Origin, w: f32, h: f32) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let app = f.shell.session.as_mut().unwrap();
    app.set_send(true);
    if automatic {
        app.show_settings();
        let spec = Spec {
            save: Default::default(),
            name: "自动去掉跟踪参数".into(),
            hook: Hook::Paste,
            conditions: Conditions::default(),
            steps: vec![Step::new(Op::Transform(Transform::CleanLink))],
            stop: false,
        };
        app.change_rule(Change::Draft { id: None, spec }).unwrap();
        let sample = Sample {
            text: "https://example.com/trial-only?utm_source=simulation".into(),
            target: TARGET.into(),
            ..Sample::default()
        };
        let request = app.simulate_rule(Change::Publish(1), &sample).unwrap();
        f.wait(|s| s.simulation().is_some_and(|p| p.positive));
        f.shell
            .session
            .as_mut()
            .unwrap()
            .publish_rule(request)
            .unwrap();
    }
    f.wait(Session::primed);
    f.toggle();
    f.board.0.lock().unwrap().origin = origin;
    f.publish(SOURCE);
    f.toggle();
    assert!(f.state().target_available());
    f
}

fn settings(f: &mut Fixture) {
    if !f.state().visible {
        f.toggle();
    }
    f.click(if f.surface.snapshot().width >= 1100 {
        "资料库"
    } else {
        "偏好设置"
    });
    f.click("规则与流程");
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(!f.state().target_available());
}

fn clean(f: &mut Fixture) {
    f.click("动作");
    f.click("清理跟踪参数");
    f.wait(|s| s.output_text() == Some(CLEAN));
}

fn copy(f: &mut Fixture) {
    f.click("复制结果");
    f.wait(|s| !s.visible && !s.busy());
    assert_eq!(f.state().verified_writes(), 1);
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn successful_copy_reuses_only_manual_steps_and_the_exact_unfilled_template() {
    let mut f = cards(true);
    f.click("预览粘贴规则");
    f.wait(|s| s.output_text() == Some(CLEAN));
    assert!(f.state().preview().unwrap().automatic);
    f.click("套用模板");
    f.press(f.control(Role::TextInput, "标题"));
    f.release();
    f.ctx.input.text.push_str(TITLE);
    f.frame();
    let rendered = format!("[{TITLE}]({CLEAN})");
    f.wait(|s| s.output_text() == Some(rendered.as_str()));
    f.click("继续处理");
    f.click("转为大写");
    let output = rendered.to_uppercase();
    f.wait(|s| s.output_text() == Some(output.as_str()));
    copy(&mut f);
    assert_eq!(f.board.0.lock().unwrap().data.text, output);
    settings(&mut f);
    let expected = Spec {
        save: Default::default(),
        name: "我的处理步骤".into(),
        hook: Hook::Paste,
        conditions: Conditions {
            mode: MatchMode::All,
            tests: vec![
                Test {
                    field: Field::Source,
                    value: String::new(),
                    not: false,
                },
                Test {
                    field: Field::Target,
                    value: TARGET.into(),
                    not: false,
                },
            ],
        },
        steps: vec![
            Step {
                id: 1,
                ..Step::new(Op::Template(Pin { id: 0, revision: 1 }))
            },
            Step {
                id: 2,
                ..Step::new(Op::Transform(Transform::Upper))
            },
        ],
        stop: false,
    };
    assert!(f.state().last_manual_rule().as_ref() == Some(&expected));
    f.click("上次手动动作");
    assert!(f.exposed(TARGET));
    assert!(f.exposed("来源待选择"));
    for private in ["private-item", "original-source", "trial-only", TITLE] {
        assert!(!f.exposed(private));
    }
    assert_eq!(f.state().rules().entries.len(), 1);
    f.click("保存草稿");
    f.wait(|s| s.rules().entries.len() == 2);
    let entries = &f.state().rules().entries;
    assert_eq!(entries[0].active, Some(1));
    assert!(entries[1].draft.as_ref() == Some(&expected));
    assert!(!entries[1].enabled && entries[1].active.is_none());
    assert_eq!(f.state().stats(), (1, 1, 0));
}

#[test]
fn copy_only_reuse_requires_a_target_choice_and_never_rehydrates_the_url() {
    let mut f = Fixture::new(768., 324.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.toggle();
    f.publish(SOURCE);
    f.toggle();
    assert!(!f.state().target_available());
    clean(&mut f);
    copy(&mut f);
    settings(&mut f);
    let plan = f.state().last_manual_rule().unwrap();
    assert_eq!(plan.conditions.tests.len(), 3);
    let target = &plan.conditions.tests[2];
    assert!(target.field == Field::Target && target.value.is_empty());
    f.click("上次手动动作");
    assert!(!f.exposed("private-item"));
    f.click("保存草稿");
    f.wait(|s| s.rules().entries.len() == 1);
    let row = &f.state().rules().entries[0];
    assert!(row.draft.as_ref() == Some(&plan) && !row.enabled && row.active.is_none());
    let id = row.id;
    let sample = Sample {
        text: SOURCE.into(),
        target: TARGET.into(),
        ..Sample::default()
    };
    // The simulation target cannot supply a missing rule scope.
    assert!(
        f.shell
            .session
            .as_mut()
            .unwrap()
            .simulate_rule(Change::Publish(id), &sample)
            .is_err()
    );
    f.click("编辑草稿 · 我的处理步骤");
    f.click("条件 2 · 移除");
    let input = f.control(Role::TextInput, "条件 2 · 值");
    assert!(f.action(input, Action::Focus));
    f.frame();
    f.ctx.input.text.push_str("指定接收程序");
    f.frame();
    let before = f.state().rules().revision;
    f.click("保存草稿");
    f.wait(|s| s.rules().revision > before);
    let draft = f.state().rules().entries[0].draft.as_ref().unwrap();
    assert!(
        !draft
            .conditions
            .tests
            .iter()
            .any(|t| t.field == Field::Source)
    );
    assert_eq!(draft.conditions.tests[1].value, "指定接收程序");
    assert_eq!(
        draft.steps,
        [Step {
            id: 1,
            ..Step::new(Op::Transform(Transform::CleanLink))
        }]
    );
    assert_eq!(f.state().stats(), (1, 1, 0));
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn an_unverified_origin_requires_a_deliberate_scope_choice_even_with_a_known_target() {
    for (origin, w, h, remove) in [
        (Origin::Unknown, 1244., 627., true),
        (Origin::Inferred("Untrusted.exe".into()), 768., 324., false),
    ] {
        let mut f = cards_from(false, origin, w, h);
        clean(&mut f);
        copy(&mut f);
        settings(&mut f);
        let draft = f.state().last_manual_rule().unwrap();
        assert!(
            draft
                .conditions
                .tests
                .iter()
                .any(|t| t.field == Field::Target && t.value == TARGET)
        );
        assert!(
            draft
                .conditions
                .tests
                .iter()
                .any(|t| t.field == Field::Source && t.value.is_empty())
        );
        f.click("上次手动动作");
        assert!(f.exposed("来源待选择") && !f.exposed("Untrusted.exe"));
        f.click("保存草稿");
        f.wait(|s| s.rules().entries.len() == 1);
        let id = f.state().rules().entries[0].id;
        let sample = Sample {
            text: SOURCE.into(),
            source: "Example.exe".into(),
            target: TARGET.into(),
            ..Default::default()
        };
        let s = f.shell.session.as_mut().unwrap();
        assert!(
            s.simulate_rule(Change::Publish(id), &sample)
                .is_err_and(|e| e.contains("来源"))
        );
        assert!(s.simulation().is_none());
        f.click("编辑草稿 · 我的处理步骤");
        if remove {
            f.click("条件 2 · 移除");
            assert!(!f.exposed("来源待选择"));
            f.click("撤销修改");
            assert!(f.exposed("来源待选择"));
            f.click("条件 2 · 移除");
        } else {
            let source = f.control(Role::TextInput, "条件 2 · 值");
            assert!(f.action(source, Action::Focus));
            f.frame();
            f.ctx.input.text.push_str("Example.exe");
            f.frame();
        }
        let previous = f.state().rules().revision;
        f.click("保存草稿");
        f.wait(|s| s.rules().revision > previous);
        let spec = f.state().rules().entries[0].draft.as_ref().unwrap();
        assert!(
            spec.conditions
                .tests
                .iter()
                .any(|t| t.field == Field::Target && t.value == TARGET)
        );
        assert_eq!(
            spec.conditions
                .tests
                .iter()
                .any(|t| t.field == Field::Source && t.value == "Example.exe"),
            !remove
        );
        assert!(spec.steps == draft.steps);
        let req = f
            .shell
            .session
            .as_mut()
            .unwrap()
            .simulate_rule(Change::Publish(id), &sample)
            .unwrap();
        f.wait(|s| s.simulation().is_some());
        assert!(f.state().simulation().unwrap().positive);
        f.shell.session.as_mut().unwrap().publish_rule(req).unwrap();
        assert!(f.state().rules().entries[0].enabled);
        assert_eq!(f.state().stats(), (1, 1, 0));
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
fn a_verified_origin_keeps_its_exact_identifier_when_reusing_an_action() {
    let mut f = cards_from(false, Origin::Verified("Example.exe".into()), 768., 324.);
    clean(&mut f);
    let draft = f.state().manual_rule().unwrap();
    assert!(
        draft
            .conditions
            .tests
            .iter()
            .any(|t| t.field == Field::Source && t.value == "Example.exe")
    );
    assert!(
        draft
            .conditions
            .tests
            .iter()
            .any(|t| t.field == Field::Target && t.value == TARGET)
    );
}

#[test]
fn switching_away_and_back_never_drops_unresolved_scope_or_the_original_target() {
    for (w, h) in [(360., 300.), (768., 324.), (1244., 627.)] {
        let mut f = cards(false);
        clean(&mut f);
        copy(&mut f);
        settings(&mut f);
        let expected = f.state().last_manual_rule().unwrap();
        f.click("上次手动动作");
        f.surface = Offscreen::new(w, h, 1.).unwrap().with_buffers(3);
        f.ctx.input.pointer = None;
        f.frame();
        let change = |f: &mut Fixture, key| {
            let kind = f.control(Role::ComboBox, "规则类型");
            assert!(f.action(kind, Action::Focus));
            f.frame();
            f.key(key);
            f.frame();
        };
        change(&mut f, InputKey::Down); // Flow
        assert!(f.exposed("工作流只保存动作"));
        change(&mut f, InputKey::Up); // Paste
        assert!(f.exposed("来源待选择") && f.exposed(TARGET));
        change(&mut f, InputKey::Up); // Copy
        assert!(f.exposed("目标条件仅适用于粘贴"));
        f.click("保存草稿");
        assert!(f.state().rules().entries.is_empty());
        change(&mut f, InputKey::Down); // Paste
        assert!(f.exposed("来源待选择") && f.exposed(TARGET));
        change(&mut f, InputKey::Down); // Flow
        change(&mut f, InputKey::Down); // Block
        assert!(f.exposed("目标条件仅适用于粘贴"));
        f.click("保存草稿");
        assert!(f.state().rules().entries.is_empty());
        change(&mut f, InputKey::Up); // Flow
        change(&mut f, InputKey::Up); // Paste
        f.click("保存草稿");
        f.wait(|s| s.rules().entries.len() == 1);
        let record = &f.state().rules().entries[0];
        assert!(record.draft.as_ref() == Some(&expected) && !record.enabled);
        let example = Sample {
            text: SOURCE.into(),
            source: "Other.exe".into(),
            target: TARGET.into(),
            ..Default::default()
        };
        assert!(
            f.shell
                .session
                .as_mut()
                .unwrap()
                .simulate_rule(Change::Publish(1), &example)
                .is_err()
        );
        assert_eq!(f.state().stats(), (1, 1, 0));
    }
}

#[test]
fn cancelling_a_preview_does_not_create_an_entry_or_a_reusable_configuration() {
    let mut f = cards(false);
    clean(&mut f);
    let old_copy = f.button("复制结果");
    f.key(InputKey::Escape);
    assert!(!f.action(old_copy, Action::Click));
    settings(&mut f);
    assert!(f.state().last_manual_rule().is_none());
    assert!(!f.exposed("上次手动动作"));
    assert!(f.state().rules().entries.is_empty());
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn lock_forgets_a_confirmed_configuration_and_its_accessibility_action() {
    let mut f = cards(false);
    clean(&mut f);
    copy(&mut f);
    settings(&mut f);
    let old = f.button("上次手动动作");
    (f.signal)(NativeEvent::Lock);
    f.frame();
    assert!(!f.state().visible);
    (f.signal)(NativeEvent::Unlock);
    f.wait(Session::primed);
    settings(&mut f);
    assert!(!f.action(old, Action::Click));
    assert!(f.state().last_manual_rule().is_none());
    assert!(!f.exposed("上次手动动作"));
    assert_eq!(f.state().stats(), (1, 1, 0));
}

#[test]
fn revoking_before_accepting_an_already_verified_copy_does_not_restore_reuse() {
    let mut f = cards(false);
    clean(&mut f);
    f.click("复制结果");
    // Withhold the coordinator pump while the worker verifies the copy.
    let end = Instant::now() + Duration::from_secs(5);
    while f.state().verified_writes() == 0 {
        assert!(Instant::now() < end);
        thread::park_timeout(Duration::from_millis(10));
    }
    assert!(f.state().busy());
    f.shell.session.as_mut().unwrap().set_send(false);
    f.wait(|s| !s.busy() && s.primed());
    settings(&mut f);
    assert!(f.state().last_manual_rule().is_none());
    assert!(!f.exposed("上次手动动作"));
    assert_eq!(f.state().stats(), (1, 1, 0));
}

#[test]
fn revocation_also_retires_the_open_reuse_editor_before_it_can_save() {
    let mut f = cards(false);
    clean(&mut f);
    copy(&mut f);
    settings(&mut f);
    f.click("上次手动动作");
    let save = f.button("保存草稿");
    assert!(f.exposed(TARGET));
    f.shell.session.as_mut().unwrap().set_send(false);
    f.wait(Session::primed);
    assert!(f.state().last_manual_rule().is_none());
    let accepted = f.action(save, Action::Click);
    f.frame();
    assert!(f.state().rules().entries.is_empty());
    assert!(!accepted && !f.exposed(TARGET));
}
