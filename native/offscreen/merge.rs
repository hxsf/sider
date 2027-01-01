//! U32/U33. Exercise the two independent decisions in the shipping CPUI panel.
//! The board, rules and title values all belong to this isolated fixture.
use super::*;
use cliploom::{
    rules::{Hook, Op, Pin, Spec, Step, book::Change, conditions::Conditions},
    transform::Action as Transform,
};

const MARKDOWN: Step = Step::new(Op::Template(Pin { id: 0, revision: 1 }));

fn pair() -> (Spec, Spec) {
    let parent = Spec {
        name: "清理链接".into(),
        hook: Hook::Paste,
        stop: true,
        ..Spec::default()
    };
    let tail = Spec {
        name: "生成 Markdown".into(),
        hook: Hook::Paste,
        steps: vec![MARKDOWN],
        ..Spec::default()
    };
    (parent, tail)
}

fn run(f: &mut Fixture, label: &str) {
    f.click(label);
    f.wait(|s| s.simulation().is_some());
    f.frame();
}

fn start_merge(f: &mut Fixture, desktop: bool) {
    if desktop {
        run(f, "原位合并…");
        assert!(f.state().simulation().unwrap().missing.is_some());
        assert_eq!(f.state().rules().entries[0].active, Some(1));
    } else {
        f.click("原位合并…");
        assert!(f.state().simulation().is_none());
    }
}

fn type_in(f: &mut Fixture, role: Role, name: &str, text: &str) {
    f.press(f.control(role, name));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('a'));
    f.frame();
    f.ctx.input.text.push_str(text);
    f.frame();
}

fn fill(f: &mut Fixture, title: &str) {
    assert!(f.state().simulation().unwrap().missing.is_some());
    type_in(f, Role::TextInput, "标题", title);
    run(f, "继续联测");
}

fn publish(f: &mut Fixture, label: &str) {
    let before = f.state().rules().revision;
    f.click(label);
    f.wait(|s| !s.updating_rules() && !s.is_saving() && s.primed());
    f.frame();
    assert_eq!(f.state().rules().revision, before + 1);
    assert!(f.state().simulation().is_none());
}

fn reveal_tail(f: &mut Fixture) {
    if f.surface.snapshot().width < 700 {
        // The narrow list stacks controls below each entry.
        f.ctx.input.pointer = Some((180., 164.));
        f.ctx.input.scroll = 360.;
        f.frame();
    }
}

fn open(w: f32, h: f32, (a, b): (Spec, Spec)) -> Fixture {
    let mut f = if w >= 1000. {
        let mut f = Fixture::new_library(w, h);
        f.click("在本机保留历史");
        f
    } else {
        let mut f = Fixture::new(w, h);
        f.click("开启本次记录");
        f
    };
    f.wait(|s| s.primed() && !s.is_saving());
    f.click(if w >= 1100. && h >= 540. {
        "资料库"
    } else {
        "偏好设置"
    });
    f.click("规则与流程");
    for (i, spec) in [a, b].into_iter().enumerate() {
        let label = format!("联测发布 · {}", spec.name);
        f.shell
            .session
            .as_mut()
            .unwrap()
            .change_rule(Change::Draft { id: None, spec })
            .unwrap();
        f.wait(|s| !s.updating_rules() && !s.is_saving());
        f.frame();
        if i == 1 {
            reveal_tail(&mut f);
        }
        f.click(&label);
        if w >= 1100. && h >= 540. {
            type_in(&mut f, Role::TextInput, "模拟来源", "Chrome");
            type_in(&mut f, Role::TextInput, "模拟目标", "Obsidian");
        }
        if i == 0 {
            run(&mut f, "运行联测");
            if f.state().simulation().unwrap().missing.is_some() {
                fill(&mut f, "原版试填");
            }
            publish(&mut f, "发布并启用");
        }
    }
    f
}

#[test]
fn merging_can_return_to_the_independent_editor_or_save_only_the_original_slot() {
    for (w, h) in [(1244., 627.), (1100., 540.), (768., 324.), (360., 324.)] {
        let mut f = open(w, h, pair());
        let original = f.state().rules().clone();
        run(&mut f, "运行联测");
        assert!(f.exposed("命中后停止，独立草稿未到达"));
        let manual = f.button("保留手动套用");
        start_merge(&mut f, w >= 1100.);
        assert!(!f.action(manual, Action::Click));
        f.click("返回独立草稿");
        assert!(f.exposed("生成 Markdown") && f.state().simulation().is_none());
        assert!(&original == f.state().rules());
        f.click("取消");
        reveal_tail(&mut f);
        f.click("联测发布 · 生成 Markdown");
        run(&mut f, "运行联测");
        start_merge(&mut f, w >= 1100.);
        if w < 1100. {
            run(&mut f, "原位联测");
        }
        cannot_publish(&f);
        fill(&mut f, "本次试填");
        assert!(f.exposed(if w >= 1100. {
            "发布并启用 v2"
        } else {
            "v1 → v2"
        }));
        assert!(f.exposed("[本次试填](https://example.com/guide?id=42#install)"));
        assert!(f.exposed("缺标题等必填值时会停止"));
        let stale = f.button("发布合并版本");
        publish(&mut f, "只保存草稿");
        assert!(!f.action(stale, Action::Click));
        let rules = f.state().rules();
        let a = &rules.entries[0];
        let mut expected = a.published().unwrap().clone();
        expected.steps.push(Step { id: 2, ..MARKDOWN });
        assert!(a.draft.as_ref() == Some(&expected) && a.enabled && a.active == Some(1));
        assert!(
            a.versions == original.entries[0].versions && rules.entries[1] == original.entries[1]
        );
        assert!(!f.exposed("本次试填"));
        untouched(&f);
    }
}

#[test]
fn wide_trial_only_publishes_the_reviewed_version_after_an_explicit_second_decision() {
    let mut f = open(1244., 627., pair());
    let original = f.state().rules().clone();
    run(&mut f, "运行联测");
    assert!(f.exposed("追加到「清理链接」新草稿并试算"));
    assert!(f.exposed("顺序联测") && f.exposed("独立模板草稿"));
    start_merge(&mut f, true);
    cannot_publish(&f);
    assert!(f.exposed("拟发布 v2") && f.exposed("不展示中间内容"));
    fill(&mut f, "联测标题");
    assert!(f.exposed("2 步均已执行") && f.exposed("沿用 v1") && f.exposed("发布并启用 v2"));
    assert!(f.exposed("[联测标题](https://example.com/guide?id=42#install)"));
    assert!(f.exposed("输出为 https://example.com/guide?id=42#install"));
    assert!(f.exposed("本次模拟标题为「联测标题」"));
    f.click("执行轨迹");
    assert!(f.exposed("步骤 #2 · 动作 v1") && f.exposed("纯文本 → 纯文本"));
    f.click("返回结果");
    let stale = f.button("发布合并版本");
    f.click("清空补填");
    assert!(f.state().simulation().is_none() && !f.action(stale, Action::Click));
    assert!(!f.exposed("联测标题") && !f.exposed("输出为 https://"));
    run(&mut f, "原位联测");
    fill(&mut f, "重新填写");
    assert!(!f.exposed("联测标题") && f.state().rules() == &original);
    publish(&mut f, "发布合并版本");
    let book = f.state().rules();
    assert!(book.entries[0].active == Some(2) && book.entries[0].versions.len() == 2);
    assert!(book.entries[0].published().unwrap().stop && book.entries[1] == original.entries[1]);
    untouched(&f);
}

#[test]
fn the_stopped_draft_has_no_manual_shortcut_for_multiple_operations() {
    let (a, mut b) = pair();
    b.steps.push(Step::new(Op::Transform(Transform::Upper)));
    let mut f = open(1244., 627., (a, b));
    let original = f.state().rules().clone();
    run(&mut f, "运行联测");
    assert!(!f.exposed("保留手动套用"));
    let stale = f.button("原位合并…");
    f.click("修改样本");
    assert!(f.state().simulation().is_none() && !f.action(stale, Action::Click));
    run(&mut f, "运行联测");
    f.click("保留独立草稿");
    assert!(&original == f.state().rules() && f.state().manual_template_pin().is_none());
    untouched(&f);
}

fn stopped_old_template() -> (Fixture, Pin) {
    use cliploom::template::catalog::Change as Template;
    let (mut a, b) = pair();
    a.steps.push(MARKDOWN);
    let mut f = open(768., 324., (a, b));
    f.click("返回规则列表");
    let s = f.shell.session.as_mut().unwrap();
    s.change_template(Template::Create {
        name: "引用".into(),
        body: "旧版 {{标题}} · {{内容}}".into(),
    })
    .unwrap();
    let d = s.templates().current().pop().unwrap();
    let pin = Pin {
        id: d.id,
        revision: d.revision,
    };
    let mut b = pair().1;
    b.name = "手动引用".into();
    b.steps = vec![Step::new(Op::Template(pin))];
    s.change_rule(Change::Draft {
        id: Some(s.rules().entries[1].id),
        spec: b,
    })
    .unwrap();
    s.change_template(Template::Update {
        id: d.id,
        expected: d.revision,
        name: "新版引用".into(),
        body: "新内容".into(),
    })
    .unwrap();
    f.frame();
    f.frame();
    f.click("联测发布 · 手动引用");
    run(&mut f, "运行联测");
    fill(&mut f, "先前标题");
    assert!(f.exposed("手动套用固定 v1，当前版本为 v2"));
    (f, pin)
}

fn use_old_form(f: &mut Fixture) {
    f.click("保留手动套用");
    assert!(f.state().simulation().is_none());
    untouched(f);
    f.toggle();
    f.publish("验证");
    f.toggle();
    f.key(InputKey::Space);
    f.click("套用模板");
    assert!(f.exposed("已固定 v1 · 当前 v2") && f.exposed("标题"));
    f.ctx.input.push_shortcut(Shortcut::command('z'));
    f.frame();
    assert!(!f.exposed("先前标题"));
}

#[test]
fn a_retained_form_opens_the_original_pin_without_promoting_the_draft_or_reusing_answers() {
    let (mut f, pin) = stopped_old_template();
    let original = f.state().rules().clone();
    use_old_form(&mut f);
    assert_eq!(f.state().manual_template_pin(), Some(pin));
    type_in(&mut f, Role::TextInput, "标题", "一次");
    f.wait(|s| s.output_text() == Some("旧版 一次 · 验证"));
    f.click("继续处理");
    assert!(f.state().output_text() == Some("旧版 一次 · 验证") && !f.state().trying_template());
    assert!(&original == f.state().rules() && f.state().sent_count == 0);
    assert_eq!(f.board.0.lock().unwrap().generation, 2);
}

fn untouched(f: &Fixture) {
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!(f.state().count(), 0);
    assert_eq!(f.state().sent_count, 0);
    assert_eq!(f.board.0.lock().unwrap().generation, 1);
}

fn cannot_publish(f: &Fixture) {
    assert!(
        f.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("发布合并版本")
                && n.role() == Role::Button
                && n.is_disabled())
    );
}

#[test]
fn only_a_fresh_in_place_trial_can_publish_a_single_append() {
    for (w, h) in [(1000., 460.), (768., 324.), (360., 360.), (360., 324.)] {
        let mut f = open(w, h, pair());
        let original = f.state().rules().clone();
        type_in(
            &mut f,
            Role::MultilineTextInput,
            "联测样本",
            "https://example.com/merge?utm_source=custom",
        );
        run(&mut f, "运行联测");
        assert!(
            f.exposed("命中后停止，独立草稿未到达") && !f.state().simulation().unwrap().positive
        );
        let offer = f.button("原位合并…");
        let old_run = f.button("运行联测");
        f.click("原位合并…");
        assert!(f.state().simulation().is_none() && !f.action(offer, Action::Click));
        assert!(!f.action(old_run, Action::Click));
        assert!(f.exposed("独立草稿不启用") && f.exposed("命中后停止"));
        assert!(f.exposed("网页链接") && f.exposed("直接增强缺标题等必填值时会停止"));
        if w < 640. {
            f.click("样本");
            assert!(f.exposed("utm_source=custom"));
            f.click("合并说明");
            assert!(f.exposed("网页链接"));
        }
        cannot_publish(&f);
        run(&mut f, "原位联测");
        cannot_publish(&f);
        fill(&mut f, "初次试填");
        let report = f.state().simulation().unwrap();
        assert!(
            report.positive
                && report.output.as_deref() == Some("[初次试填](https://example.com/merge)")
        );
        let stale = f.button("发布合并版本");
        f.click("清空补填");
        assert!(f.state().simulation().is_none() && !f.action(stale, Action::Click));
        cannot_publish(&f);
        run(&mut f, "原位联测");
        assert!(!f.exposed("初次试填"));
        f.key(InputKey::Escape);
        cannot_publish(&f);
        run(&mut f, "原位联测");
        fill(&mut f, "新标题");
        assert!(f.state().simulation().unwrap().positive);
        assert!(!f.action(stale, Action::Click));
        assert!(&original == f.state().rules());
        untouched(&f);
        publish(&mut f, "发布合并版本");
        let book = f.state().rules();
        assert!(book.entries.len() == 2 && book.entries[1] == original.entries[1]);
        let a = &book.entries[0];
        assert_eq!(a.id, original.entries[0].id);
        assert!(a.enabled && a.active == Some(2) && a.versions.len() == 2);
        let mut expected = original.entries[0].published().unwrap().clone();
        assert!(a.versions[0] == expected);
        expected.steps.push(Step { id: 2, ..MARKDOWN });
        assert!(a.published() == Some(&expected));
        reveal_tail(&mut f);
        f.click("联测发布 · 生成 Markdown");
        run(&mut f, "运行联测");
        fill(&mut f, "再试");
        assert!(f.exposed("未到达") && !f.exposed("原位合并…"));
        untouched(&f);
    }
}

#[test]
fn old_inputs_and_results_expire_on_merge_edit_and_exit() {
    let (mut a, mut b) = pair();
    a.steps.push(MARKDOWN);
    b.steps = vec![Step::new(Op::Transform(Transform::Upper))];
    let mut f = open(768., 324., (a, b));
    let original = f.state().rules().clone();
    run(&mut f, "运行联测");
    fill(&mut f, "旧标题");
    let stale = f.button("原位合并…");
    f.click("名单样本");
    assert!(f.state().simulation().is_none() && !f.action(stale, Action::Click));
    f.click("网址样本");
    run(&mut f, "运行联测");
    fill(&mut f, "另一试填");
    assert!(!f.action(stale, Action::Click));
    f.click("原位合并…");
    run(&mut f, "原位联测");
    assert!(!f.exposed("另一试填"));
    fill(&mut f, "只在本轮使用");
    let commit = f.button("发布合并版本");
    f.click("JSON样本");
    assert!(!f.action(commit, Action::Click) && f.state().simulation().is_none());
    run(&mut f, "原位联测");
    assert!(!f.state().simulation().unwrap().positive);
    cannot_publish(&f);
    f.click("网址样本");
    run(&mut f, "原位联测");
    assert!(!f.exposed("只在本轮使用"));
    fill(&mut f, "取消这次发布");
    let commit = f.button("发布合并版本");
    // An accessibility click can already be queued when Escape arrives.
    assert!(f.action(commit, Action::Click));
    f.key(InputKey::Escape);
    assert!(f.state().simulation().is_none() && !f.action(commit, Action::Click));
    f.click("联测发布 · 生成 Markdown");
    assert!(!f.exposed("原位联测") && !f.exposed("取消这次发布"));
    assert!(f.state().rules() == &original);
    untouched(&f);
}

#[test]
fn no_offer_for_blank_or_different_conditions_or_without_a_stop() {
    for case in 0..3 {
        let (mut a, mut b) = pair();
        b.steps = vec![Step::new(Op::Transform(Transform::Upper))];
        match case {
            0 => {
                a.conditions = Conditions::default();
                b.conditions = Conditions::default();
            }
            1 => b.conditions.tests[0].value = "text".into(),
            _ => a.stop = false,
        }
        let mut f = open(768., 324., (a, b));
        run(&mut f, "运行联测");
        assert!(!f.exposed("原位合并…"));
        assert_eq!(f.state().simulation().unwrap().positive, case == 2);
        untouched(&f);
    }
}

#[test]
#[ignore = "export synthetic U32/U33 panels to a fresh CLIPLOOM_MERGE_REVIEW directory"]
fn export_merge_ui() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_MERGE_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("desktop", 1244., 627.),
        ("dense", 1100., 540.),
        ("wide", 1000., 460.),
        ("compact", 768., 324.),
        ("narrow", 360., 324.),
    ] {
        let capture =
            |f: &mut Fixture, page: &str| super::review::save(f, &dir, &format!("{name}-{page}"));
        let (mut a, mut b) = pair();
        a.name = "净化链接".into();
        b.name = "Markdown 链接".into();
        let mut f = open(w, h, (a, b));
        run(&mut f, "运行联测");
        capture(&mut f, "stop");
        start_merge(&mut f, w >= 1100.);
        if w < 1100. {
            capture(&mut f, "merge");
            run(&mut f, "原位联测");
        }
        capture(&mut f, "fill");
        fill(&mut f, "模拟标题");
        if w < 1100. {
            f.click("输出对照");
        }
        capture(&mut f, "result");
        f.click("执行轨迹");
        capture(&mut f, "trace");
        untouched(&f);
    }
    let (mut f, _) = stopped_old_template();
    super::review::save(&mut f, &dir, "old-template-choice");
    use_old_form(&mut f);
    super::review::save(&mut f, &dir, "old-template-form");
}
