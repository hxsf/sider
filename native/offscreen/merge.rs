//! U32/U33. Exercise the two independent decisions in the shipping CPUI panel.
//! The board, rules and title values all belong to this isolated fixture.
use super::*;
use cliploom::{
    rules::{Hook, Op, Pin, Spec, Step, book::Change, conditions::Conditions},
    transform::Action as Transform,
};

const MARKDOWN: Step = Step {
    op: Op::Template(Pin { id: 0, revision: 1 }),
    enabled: true,
    route: cliploom::rules::Route::History,
};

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
    f.click("偏好设置");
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
        expected.steps.push(MARKDOWN);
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
        ("wide", 1000., 460.),
        ("compact", 768., 324.),
        ("narrow", 360., 324.),
    ] {
        let capture =
            |f: &mut Fixture, page: &str| super::review::save(f, &dir, &format!("{name}-{page}"));
        let mut f = open(w, h, pair());
        run(&mut f, "运行联测");
        capture(&mut f, "stop");
        f.click("原位合并…");
        capture(&mut f, "merge");
        run(&mut f, "原位联测");
        capture(&mut f, "fill");
        fill(&mut f, "使用指南");
        f.click("输出对照");
        capture(&mut f, "result");
        untouched(&f);
    }
}
