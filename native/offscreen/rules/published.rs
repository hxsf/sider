//! U30. Read-only navigation resolves a Pin, never the draft that shares
//! its record. Test data and host state are private to the fixture.
use super::*;

mod matches;

const FIRST: &str = "Chrome 至 Obsidian 净化链接";
const SECOND: &str = "第二版链接规则";
const LINK: &str = "https://example.com/guide?id=42&utm_source=sample#install";

fn workspace(w: f32, h: f32, flow: bool) -> Fixture {
    if w < 1100. || h < 540. {
        return manager(w, h, false);
    }
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.click("资料库");
    f.click(if flow { "工作流" } else { "规则与流程" });
    f
}

fn paste() -> Spec {
    Spec {
        name: FIRST.into(),
        hook: Hook::Paste,
        stop: true,
        conditions: Conditions {
            mode: MatchMode::All,
            tests: [
                (Field::Source, "Chrome"),
                (Field::Target, "Obsidian"),
                (Field::Kind, "link"),
            ]
            .into_iter()
            .map(|(field, value)| Test {
                field,
                value: value.into(),
                not: false,
            })
            .collect(),
        },
        ..Spec::default()
    }
}

fn stage(f: &mut Fixture, id: Option<u64>, spec: Spec) -> u64 {
    f.shell
        .session
        .as_mut()
        .unwrap()
        .change_rule(Change::Draft { id, spec })
        .unwrap();
    settled(f);
    id.unwrap_or_else(|| f.state().rules().entries.last().unwrap().id)
}

fn publish(f: &mut Fixture, id: Option<u64>, spec: Spec) -> u64 {
    let id = stage(f, id, spec);
    let sample = cliploom::rules::Sample {
        text: LINK.into(),
        source: "Chrome".into(),
        target: "Obsidian".into(),
        ..Default::default()
    };
    let request = f
        .shell
        .session
        .as_mut()
        .unwrap()
        .simulate_rule(Change::Publish(id), &sample)
        .unwrap();
    f.wait(|s| s.simulation().is_some_and(|r| r.positive));
    f.shell
        .session
        .as_mut()
        .unwrap()
        .publish_rule(request)
        .unwrap();
    settled(f);
    id
}

#[test]
fn opening_an_active_rule_and_its_example_never_creates_a_draft() {
    for (w, h) in [(1244., 627.), (768., 324.), (360., 300.)] {
        let mut f = workspace(w, h, false);
        let id = publish(&mut f, None, paste());
        let original = f.state().rules().clone();
        f.click(&format!("查看详情 · {FIRST}"));
        assert!(f.exposed("已启用 v1") && f.exposed("清理跟踪参数"));
        assert!(f.exposed("命中后停止其他普通规则"));
        let stale = f.button("停用规则");
        f.click("查看冲突示例");
        assert!(f.exposed("后面的规则未到达"));
        assert!(f.state().simulation().is_none() && !f.action(stale, Action::Click));
        f.key(InputKey::Escape);
        assert!(f.exposed("已启用 v1"));
        f.click("新建版本草稿");
        f.control(Role::TextInput, "规则名称");
        assert!(f.state().rules().record(id).unwrap().draft.is_none());
        f.click("取消");
        assert!(f.state().rules() == &original);
        untouched(&f);
    }
}

#[test]
fn older_versions_and_renamed_drafts_remain_distinct() {
    let mut f = workspace(1244., 627., false);
    let id = publish(&mut f, None, paste());
    let mut second = paste();
    second.name = SECOND.into();
    second.steps = vec![Step::new(Op::Transform(Transform::Upper))];
    publish(&mut f, Some(id), second.clone());
    let original = f.state().rules().clone();
    f.click(&format!("查看版本 · {SECOND}"));
    f.click("查看 v1 详情");
    assert!(f.exposed(FIRST) && f.exposed("历史版 v1") && f.exposed("清理跟踪参数"));
    assert!(!f.exposed("转为大写") && !f.exposed("停用规则"));
    f.click("返回版本列表");
    f.click("查看 v2 详情");
    assert!(f.exposed("已启用 v2") && f.exposed(SECOND) && f.exposed("转为大写"));
    f.key(InputKey::Escape);
    f.button("联测切换到 v1");
    f.key(InputKey::Escape);
    assert!(f.state().rules() == &original);
    second.name = "单独的未发布配置".into();
    stage(&mut f, Some(id), second.clone());
    let book = f.state().rules().clone();
    f.click(&format!("查看详情 · {SECOND}"));
    assert!(!f.exposed(&second.name) && f.exposed("另有未发布草稿"));
    f.click("继续编辑草稿");
    assert!(f.exposed(&second.name));
    f.click("取消");
    assert!(f.state().rules() == &book);
    untouched(&f);
}

#[test]
fn the_published_flow_keeps_its_pin_and_block_disable_still_needs_confirmation() {
    let mut f = workspace(1244., 627., true);
    let mut flow = Spec {
        hook: Hook::Flow,
        conditions: Default::default(),
        name: "第一版工作流".into(),
        ..Spec::default()
    };
    let id = publish(&mut f, None, flow.clone());
    flow.name = "当前工作流".into();
    flow.steps = vec![Step::new(Op::Transform(Transform::Trim))];
    publish(&mut f, Some(id), flow);
    f.click("查看详情 · 当前工作流");
    assert!(f.exposed("供引用 v2") && !f.exposed("停用规则"));
    f.click("返回规则列表");
    f.click("规则与流程");
    let mut spec = paste();
    spec.steps = vec![Step::new(Op::Workflow(Pin { id, revision: 1 }))];
    publish(&mut f, None, spec);
    f.click(&format!("查看详情 · {FIRST}"));
    assert!(f.exposed("第一版工作流") && f.exposed("固定引用工作流 #1 · v1"));
    assert!(!f.exposed("当前工作流"));
    untouched(&f);

    let mut f = workspace(1244., 627., false);
    let protected = Spec {
        name: "不保留网页".into(),
        hook: Hook::Block,
        steps: vec![],
        ..Spec::default()
    };
    publish(&mut f, None, protected);
    f.click("查看详情 · 不保留网页");
    f.click("停用规则");
    f.button("确认停用保护");
    assert!(f.state().rules().entries[0].enabled);
    f.click("取消");
    assert!(f.state().rules().entries[0].enabled);
    untouched(&f);
}

#[test]
#[cfg(any(target_os = "macos", windows))]
fn reviewing_the_match_from_a_live_preview_retires_the_old_destination() {
    let mut f = crate::offscreen::artboard::review(1312., 519., 1.);
    let old = f.state().selected.ready().unwrap();
    let pin = f.state().preview().unwrap().matched_pins[0];
    let book = f.state().rules().clone();
    assert!(f.state().target_available());
    f.click("查看规则");
    assert!(f.state().preview().is_none() && !f.state().target_available());
    assert!(f.state().target_name().is_none() && f.state().selected.entry().is_none());
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(f.exposed(&book.pinned(pin).unwrap().name));
    assert!(f.state().rules() == &book);
    assert!(
        f.shell
            .session
            .as_mut()
            .unwrap()
            .submit(cliploom::engine::Intent::Paste, old)
            .is_err()
    );
    assert_eq!(f.state().stats(), (5, 0, 0));
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn keyboard_review_cannot_change_a_stale_or_disabled_version() {
    let mut f = workspace(1244., 627., false);
    let id = publish(&mut f, None, paste());
    let inspect = f.button(&format!("查看详情 · {FIRST}"));
    assert!(f.action(inspect, Action::Focus));
    f.frame();
    f.key(InputKey::Enter);
    assert!(f.exposed("已启用 v1") && !f.action(inspect, Action::Click));
    let off = f.button("停用规则");
    assert!(f.action(off, Action::Focus));
    f.frame();
    f.ctx.input.preedit.push_str("候选");
    f.key(InputKey::Enter);
    f.ctx.input.preedit.clear();
    f.key(InputKey::Enter);
    assert!(f.state().rules().record(id).unwrap().enabled);
    // The frame ending the composition still disables ordinary buttons.
    f.frame();
    let off = f.button("停用规则");
    assert!(f.action(off, Action::Click));
    f.shell
        .session
        .as_mut()
        .unwrap()
        .change_rule(Change::Pause(true))
        .unwrap();
    settled(&mut f);
    assert!(f.state().rules().record(id).unwrap().enabled);
    f.click(&format!("查看详情 · {FIRST}"));
    assert!(f.exposed("已暂停 v1") && !f.action(off, Action::Click));
    applied(&mut f, "停用规则");
    f.click(&format!("查看详情 · {FIRST}"));
    assert!(f.exposed("已停用 v1") && !f.exposed("停用规则"));
    f.click("联测启用");
    assert!(f.state().rules().paused && disabled(&f, "启用并保持暂停"));
    assert!(!f.exposed("确认启用"));
    assert!(!f.state().rules().record(id).unwrap().enabled);
    untouched(&f);
}

#[test]
#[ignore = "export isolated U30 panels to a fresh CLIPLOOM_PUBLISHED_REVIEW directory"]
fn export_published() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_PUBLISHED_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("u30", 1244., 627.),
        ("compact", 768., 324.),
        ("narrow", 360., 300.),
    ] {
        let mut f = workspace(w, h, false);
        publish(&mut f, None, paste());
        f.click(&format!("查看详情 · {FIRST}"));
        super::super::review::save(&mut f, &dir, name);
        f.click("查看冲突示例");
        super::super::review::save(&mut f, &dir, &format!("{name}-example"));
        untouched(&f);
    }
}
