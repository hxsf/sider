use super::*;

const INPUT: &str = "　\r\n \n\t";
const CONFIRM: &str = "确认空结果并编辑";
const CASES: [(&str, f32, f32); 4] = [
    ("desktop", 1146., 586.),
    ("short", 880., 400.),
    ("compact", 768., 324.),
    ("narrow", 360., 300.),
];

fn preview(w: f32, h: f32) -> Fixture {
    let mut f = prepared(w, h, INPUT, None, None);
    step(&mut f, Step::Trim);
    assert!(f.exposed("3 行 → 0 行") && f.exposed("不清空剪贴板"));
    assert!(f.state().can_edit_empty() && !f.state().can_save_copy());
    visible(&f, CONFIRM);
    visible(&f, "撤销一步");
    let id = f.button(CONFIRM);
    let tree = f.ctx.accessibility();
    assert!(
        tree.nodes
            .iter()
            .find(|(n, _)| *n == id)
            .unwrap()
            .1
            .bounds()
            .unwrap()
            .height()
            >= 32.
    );
    assert!(!tree.nodes.iter().any(|(_, n)| {
        n.role() == Role::Button
            && !n.is_disabled()
            && n.label()
                .is_some_and(|l| l.contains("粘贴") || l.contains("复制") || l.contains("另存"))
    }));
    f
}

fn fill(f: &mut Fixture) {
    f.ctx.input.text.push_str("归档前补充原稿");
    f.frame();
    f.click("预览副本");
    f.wait(|s| s.is_draft() && s.output_text() == Some("归档前补充原稿"));
}

#[test]
fn t20_empty_editor_is_explicit_and_cancelling_preserves_the_preview_not_its_target() {
    for (_, w, h) in CASES {
        let mut f = preview(w, h);
        f.key(InputKey::Enter);
        assert!(f.state().can_edit_empty() && !f.state().busy());
        let old = f.button(CONFIRM);
        f.click(CONFIRM);
        assert!(f.state().editing_copy() && !f.state().target_available());
        f.control(Role::MultilineTextInput, "副本文本");
        f.ctx.input.text.push_str("　");
        f.frame();
        assert!(f.exposed("请输入非空白文字"));
        assert!(
            !f.ctx
                .accessibility()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("预览副本") && !n.is_disabled())
        );
        f.key(InputKey::Escape);
        f.frame();
        assert!(!f.action(old, Action::Click));
        assert!(f.state().can_edit_empty() && !f.state().target_available());
        f.click("撤销一步");
        wait_preview(&mut f);
        assert_eq!(f.state().output_text(), Some(INPUT));
        step(&mut f, Step::Trim);
        f.click(CONFIRM);
        fill(&mut f);
        assert!(!f.state().target_available());
        f.key(InputKey::Enter);
        assert!(f.state().is_draft() && !f.state().busy());
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.board.0.lock().unwrap().data.text, INPUT);
        f.click("复制纯文本");
        f.wait(|s| !s.busy() && !s.visible);
        assert_eq!(f.state().sent_count, 0);
        assert_eq!(f.state().stats(), (1, 1, 0));
        assert_eq!(f.board.0.lock().unwrap().data.text, "归档前补充原稿");
        f.toggle();
        assert_eq!(f.state().output_text(), Some(INPUT));
    }
}

#[test]
fn t20_automatic_empty_and_incomplete_previews_never_offer_the_blank_editor() {
    use cliploom::rules::{Op, Sample, Spec, Step as RuleStep, book::Change};
    let mut f = Fixture::new(768., 324.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let s = f.shell.session.as_mut().unwrap();
    s.set_send(true);
    s.show_settings();
    s.change_rule(Change::Draft {
        id: None,
        spec: Spec {
            hook: Hook::Paste,
            conditions: Default::default(),
            steps: vec![RuleStep::new(Op::Transform(Step::Trim))],
            ..Spec::default()
        },
    })
    .unwrap();
    let request = s
        .simulate_rule(
            Change::Publish(1),
            &Sample {
                text: " 有文字 ".into(),
                ..Default::default()
            },
        )
        .unwrap();
    f.wait(|s| s.simulation().is_some_and(|r| r.positive));
    f.shell
        .session
        .as_mut()
        .unwrap()
        .publish_rule(request)
        .unwrap();
    f.wait(Session::primed);
    f.toggle();
    f.publish(INPUT);
    f.toggle();
    f.click("预览粘贴规则");
    wait_preview(&mut f);
    let p = f.state().preview().unwrap();
    assert!(p.automatic && p.error.is_some() && !p.empty_cleanup());
    assert!(!f.exposed(CONFIRM) && !f.state().can_edit_empty());
    f.key(InputKey::Enter);
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(f.state().sent_count, 0);
    let mut mixed = prepared_entry(
        768.,
        324.,
        GUIDE,
        Payload::plain(INPUT),
        Some(Hook::Paste),
        None,
    );
    step(&mut mixed, Step::Trim);
    assert!(mixed.state().preview().unwrap().empty_cleanup());
    assert!(!mixed.exposed(CONFIRM) && !mixed.state().can_edit_empty());
    assert_eq!(mixed.state().stats(), (1, 0, 0));
}

#[test]
#[ignore = "exports only synthetic empty previews to a new CLIPLOOM_EMPTY_REVIEW folder"]
fn export_empty_ui() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_EMPTY_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in CASES {
        let mut f = preview(w, h);
        let shot = |f: &mut Fixture, page: &str| {
            crate::offscreen::review::save(f, &dir, &format!("{name}-{page}"))
        };
        shot(&mut f, "empty");
        f.click(CONFIRM);
        shot(&mut f, "editor");
        fill(&mut f);
        shot(&mut f, "draft");
    }
}
