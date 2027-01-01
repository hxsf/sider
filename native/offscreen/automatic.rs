//! Selective activation, automatic before-paste preview and fallback to a
//! deliberate copy. The synthetic host panics on focus or key dispatch.
use super::*;
use cliploom::{
    engine::Intent,
    rules::{
        Hook, Op, Pin, Sample, Spec, Step,
        book::Change,
        conditions::{Conditions, Field, Test},
    },
    template::catalog::Change as TemplateChange,
    transform::Action as Transform,
};

const LINK: &str = "https://example.com/guide?id=42&utm_source=extra#install";
const CLEAN: &str = "https://example.com/guide?id=42#install";
const APP: &str = "合成验收接收端长名称测试";

fn setup(active: bool, missing: bool) -> Fixture {
    let mut f = Fixture::new(768., 324.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let app = f.shell.session.as_mut().unwrap();
    app.set_send(active);
    app.show_settings();
    let mut conditions = Conditions::default();
    conditions.tests.push(Test {
        field: Field::Target,
        value: APP.into(),
        not: false,
    });
    let mut steps = vec![Step::new(Op::Transform(Transform::CleanLink))];
    let mut answers = vec![];
    if missing {
        app.change_template(TemplateChange::Create {
            name: "备注".into(),
            body: "{{标题}} · {{内容}}".into(),
        })
        .unwrap();
        for _ in 0..2 {
            steps.push(Step::new(Op::Template(Pin { id: 1, revision: 1 })));
            answers.push(vec![Some("sample".to_string())]);
        }
    }
    let spec = Spec {
        save: Default::default(),
        name: "整理网页链接".into(),
        hook: Hook::Paste,
        conditions,
        steps,
        stop: false,
    };
    app.change_rule(Change::Draft { id: None, spec }).unwrap();
    let sample = Sample {
        text: LINK.into(),
        target: APP.into(),
        answers,
        ..Sample::default()
    };
    let request = app.simulate_rule(Change::Publish(1), &sample).unwrap();
    f.wait(|s| s.simulation().is_some_and(|r| r.positive));
    f.shell
        .session
        .as_mut()
        .unwrap()
        .publish_rule(request)
        .unwrap();
    f.wait(Session::primed);
    f.toggle();
    f.publish(LINK);
    f.toggle();
    assert_eq!(f.state().target_available(), active);
    f
}

#[test]
fn target_rules_wait_for_review_and_copy_the_visible_result_without_asking_the_host_to_paste() {
    let mut f = setup(true, false);
    let old = f.state().selected.ready().unwrap();
    assert!(
        f.shell
            .session
            .as_mut()
            .unwrap()
            .submit(Intent::Paste, old)
            .is_err()
    );
    f.click("预览粘贴规则");
    f.wait(|s| s.output_text() == Some(CLEAN));
    assert!(f.state().preview().unwrap().automatic);
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(
        f.state().selected_row().unwrap().inline().unwrap().text,
        LINK
    );
    f.click("跳过处理");
    assert_eq!(f.state().preview().unwrap().bypassed_steps(), Some(1));
    assert_eq!(f.state().output_text(), Some(LINK));
    f.click("恢复处理");
    f.wait(|s| s.output_text() == Some(CLEAN));
    f.click("转为大写");
    f.wait(|s| s.output_text() == Some(CLEAN.to_uppercase().as_str()));
    let manual = f.state().manual_rule().unwrap();
    assert_eq!(manual.steps.len(), 1);
    assert_eq!(manual.steps[0].op, Op::Transform(Transform::Upper));
    f.click("复制结果");
    f.wait(|s| !s.busy() && !s.visible);
    assert_eq!(f.board.0.lock().unwrap().data.text, CLEAN.to_uppercase());
    assert_eq!((f.state().stats(), f.state().sent_count), ((1, 1, 0), 0));
}

#[test]
fn default_copy_only_session_never_borrows_a_target_from_the_simulator() {
    let mut f = setup(false, false);
    assert!(!f.state().paste_review_required());
    f.key(InputKey::Space);
    assert_eq!(f.state().output_text(), Some(LINK));
    assert!(f.state().preview().is_some_and(|p| !p.automatic));
    f.click("复制纯文本");
    f.wait(|s| !s.visible);
    assert_eq!(f.board.0.lock().unwrap().data.text, LINK);
}

fn fill(f: &mut Fixture, value: &str) {
    f.click("填写必填项");
    f.press(f.control(Role::TextInput, "标题"));
    f.release();
    f.ctx.input.text.push_str(value);
    f.frame();
    f.wait(|s| s.trying_template() && s.preview().is_some_and(|p| !p.pending));
    f.frame();
    f.click("继续处理");
    assert!(!f.state().trying_template());
}

#[test]
fn two_invocations_of_the_same_pinned_template_cannot_reuse_a_field_or_submit_a_partial_result() {
    let mut f = setup(true, true);
    f.click("预览粘贴规则");
    f.wait(|s| {
        s.preview()
            .is_some_and(|p| p.missing.as_ref().is_some_and(|m| m.slot == 0))
    });
    f.click("跳过处理");
    f.frame();
    assert!(f.exposed("步数未核对") && !f.exposed("本次跳过 1 步"));
    assert_eq!(f.state().output_text(), Some(LINK));
    f.click("恢复处理");
    f.wait(|s| {
        s.preview()
            .is_some_and(|p| p.missing.as_ref().is_some_and(|m| m.slot == 0))
    });
    f.click("填写必填项");
    f.click("取消");
    f.wait(|s| s.preview().is_some_and(|p| p.missing.is_some()));
    assert!(f.state().output_text().is_none());
    fill(&mut f, "first");
    f.wait(|s| {
        s.preview()
            .is_some_and(|p| p.missing.as_ref().is_some_and(|m| m.slot == 1))
    });
    assert!(f.state().output_text().is_none());
    assert_eq!(f.state().stats(), (1, 0, 0));
    fill(&mut f, "second");
    f.wait(|s| s.preview().is_some_and(|p| p.ready()));
    assert_eq!(
        f.state().output_text(),
        Some(format!("second · first · {CLEAN}").as_str())
    );
    assert!(f.state().transient_output() && !f.state().can_save_copy());
    f.click("跳过处理");
    f.frame();
    assert!(f.exposed("本次跳过 3 步") && !f.exposed("second") && !f.exposed("first"));
    assert_eq!(f.state().output_text(), Some(LINK));
    f.click("恢复处理");
    f.wait(|s| s.preview().is_some_and(|p| p.ready()));
    assert!(f.state().transient_output() && !f.state().can_save_copy());
    assert_eq!(f.state().stats(), (1, 0, 0));
    f.click("复制结果");
    f.wait(|s| !s.visible);
    assert_eq!(
        f.board.0.lock().unwrap().data.text,
        format!("second · first · {CLEAN}")
    );
    assert_eq!(f.state().count(), 1);
}

#[test]
fn entering_rule_review_respects_a_deliberate_manual_bypass() {
    let mut f = setup(true, false);
    f.click("动作");
    f.click("转为大写");
    f.wait(|s| s.preview().is_some_and(|p| p.ready()));
    f.click("跳过处理");
    assert_eq!(f.state().output_text(), Some(LINK));
    assert_eq!(f.state().preview().unwrap().bypassed_steps(), Some(1));
    f.click("预览粘贴规则");
    f.wait(|s| s.preview().is_some_and(|p| p.automatic));
    assert!(f.state().preview().unwrap().bypass);
    assert_eq!(f.state().preview().unwrap().bypassed_steps(), None);
    assert!(f.exposed("步数未核对"));
    assert_eq!(f.state().output_text(), Some(LINK));
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn a_lost_target_discards_pending_work_and_keeps_only_a_frozen_ready_result() {
    for ready in [false, true] {
        let mut f = setup(true, false);
        f.shell.session.as_mut().unwrap().review_paste();
        if ready {
            f.wait(|s| s.output_text() == Some(CLEAN));
        }
        let app = f.shell.session.as_mut().unwrap();
        let old = app.selected.ready().unwrap();
        app.display_changed();
        assert!(!app.target_available());
        assert!(app.submit(Intent::Paste, old).is_err());
        assert!(app.submit(Intent::Copy, old).is_err());
        app.set_bypass(true);
        app.apply_step(Transform::Upper);
        app.pump();
        if ready {
            assert!(app.preview().is_some_and(|p| p.frozen));
            assert_eq!(app.output_text(), Some(CLEAN));
            f.frame();
            f.click("复制结果");
            f.wait(|s| !s.visible);
            assert_eq!(f.board.0.lock().unwrap().data.text, CLEAN);
        } else {
            assert_eq!(app.screen, Screen::Cards);
            assert!(app.preview().is_none() && app.selected.ready().is_none());
            assert_eq!(app.stats(), (1, 0, 0));
        }
    }
}
