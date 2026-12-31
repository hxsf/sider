//! F29/F32. Exercise the real editor using an isolated synthetic board.
use super::*;
use cliploom::{
    rules::{
        Hook, Op, Pin, Route, Sample, Spec, Step,
        book::Change,
        conditions::{Field, MatchMode},
    },
    template::catalog::Change as TemplateChange,
    transform::Action as Transform,
};

fn settings(w: f32, h: f32) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.click("偏好设置");
    f
}

fn new(w: f32, h: f32) -> Fixture {
    let mut f = settings(w, h);
    f.click("规则与流程");
    f.click("新建规则");
    f.button("保存草稿");
    f
}

fn choose(f: &mut Fixture, label: &str, key: InputKey) {
    let select = f.control(Role::ComboBox, label);
    assert!(f.action(select, Action::Focus));
    f.frame();
    f.key(key);
}

fn type_in(f: &mut Fixture, label: &str, value: &str) {
    f.press(f.control(Role::TextInput, label));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('a'));
    f.frame();
    f.ctx.input.text.push_str(value);
    f.frame();
}

fn toggle(f: &mut Fixture, label: &str) {
    f.press(f.control(Role::CheckBox, label));
    f.release();
}

fn save(f: &mut Fixture) -> Spec {
    let previous = f.state().rules().revision;
    f.click("保存草稿");
    f.wait(|s| s.rules().revision > previous);
    let book = f.state().rules();
    assert_eq!(book.entries.len(), 1);
    let entry = &book.entries[0];
    assert!(!entry.enabled && entry.active.is_none() && entry.versions.is_empty());
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!(f.state().sent_count, 0);
    assert_eq!(f.board.0.lock().unwrap().generation, 1);
    entry.draft.clone().unwrap()
}

#[test]
fn short_narrow_panel_scrolls_to_the_ordered_steps_without_covering_save() {
    let mut f = new(360., 300.);
    f.press(f.control(Role::ComboBox, "条件 1 · 内容类型"));
    f.release();
    f.key(InputKey::Escape);
    f.ctx.input.pointer = Some((202., 157.));
    f.ctx.input.scroll = 480.;
    f.frame();
    f.click("动作 1 · 复制");
    let spec = save(&mut f);
    assert_eq!(spec.steps.len(), 2);
    assert_eq!(spec.steps[0], spec.steps[1]);
}

#[test]
fn ordered_actions_survive_copy_move_disable_undo_and_multiple_conditions() {
    for (w, h) in [(768., 324.), (1000., 460.)] {
        let mut f = new(w, h);
        type_in(&mut f, "规则名称", "分行整理");
        toggle(&mut f, "命中后停止");
        choose(&mut f, "动作 1 · 操作", InputKey::Down);
        choose(&mut f, "动作 1 · 去向", InputKey::Down);
        choose(&mut f, "动作 1 · 去向", InputKey::Down);
        f.click("动作 1 · 复制");
        choose(&mut f, "动作 2 · 操作", InputKey::Down);
        f.click("动作 2 · 上移");
        toggle(&mut f, "动作 1 · 启用");
        f.click("动作 1 · 移除");
        f.click("撤销修改");
        choose(&mut f, "条件组合", InputKey::Down);
        f.click("添加条件");
        type_in(&mut f, "条件 2 · 值", "示例");
        toggle(&mut f, "条件 2 · 取反");
        let spec = save(&mut f);
        assert_eq!(spec.name, "分行整理");
        assert!(spec.stop && spec.hook == Hook::Copy);
        assert_eq!(spec.conditions.mode, MatchMode::Any);
        assert_eq!(spec.conditions.tests.len(), 2);
        let t = &spec.conditions.tests[1];
        assert!(t.field == Field::Contains && t.value == "示例" && t.not);
        assert_eq!(spec.steps.len(), 2);
        assert_eq!(spec.steps[0].op, Op::Transform(Transform::TrimLines));
        assert_eq!(spec.steps[1].op, Op::Transform(Transform::Trim));
        assert!(!spec.steps[0].enabled && spec.steps[1].enabled);
        assert!(spec.steps.iter().all(|t| t.route == Route::Both));
    }
}

#[test]
fn target_conditions_never_turn_into_unconditional_copy_and_undo_restores_the_target() {
    let mut f = new(768., 324.);
    choose(&mut f, "动作 1 · 去向", InputKey::Down);
    choose(&mut f, "规则类型", InputKey::Down);
    assert!(f.exposed("仅复制模式不套用粘贴规则"));
    choose(&mut f, "条件 1 · 字段", InputKey::Up);
    type_in(&mut f, "条件 1 · 值", "示例编辑器");
    choose(&mut f, "规则类型", InputKey::Up);
    f.click("保存草稿");
    f.frame();
    assert!(f.state().rules().entries.is_empty());
    f.click("撤销修改");
    let spec = save(&mut f);
    assert_eq!(spec.hook, Hook::Paste);
    assert_eq!(spec.steps[0].route, Route::History);
    assert!(spec.conditions.has_target());
    assert_eq!(spec.conditions.tests[0].value, "示例编辑器");
}

#[test]
fn flow_and_block_keep_only_their_own_configuration() {
    let mut f = new(768., 324.);
    toggle(&mut f, "命中后停止");
    choose(&mut f, "规则类型", InputKey::Down);
    choose(&mut f, "规则类型", InputKey::Down);
    let flow = save(&mut f);
    assert_eq!(flow.hook, Hook::Flow);
    assert!(!flow.stop && flow.conditions.tests.is_empty() && flow.steps.len() == 1);

    let mut f = new(768., 324.);
    toggle(&mut f, "命中后停止");
    for _ in 0..3 {
        choose(&mut f, "规则类型", InputKey::Down);
    }
    f.click("保存草稿");
    f.frame();
    assert!(f.state().rules().entries.is_empty());
    assert!(f.exposed("禁止保存需要填写有效条件"));
    type_in(&mut f, "条件 1 · 值", "临时标识");
    let block = save(&mut f);
    assert_eq!(block.hook, Hook::Block);
    assert!(!block.stop && block.steps.is_empty() && block.conditions.tests.len() == 1);
}

#[test]
fn editing_with_a_new_template_version_preserves_the_exact_pinned_definition() {
    let mut f = settings(768., 324.);
    let s = f.shell.session.as_mut().unwrap();
    s.change_template(TemplateChange::Create {
        name: "摘录".into(),
        body: "旧版 {{内容}}".into(),
    })
    .unwrap();
    let d = s.templates().current().pop().unwrap();
    let pin = Pin {
        id: d.id,
        revision: d.revision,
    };
    let spec = Spec {
        name: "稳定引用".into(),
        steps: vec![Step::new(Op::Template(pin))],
        ..Default::default()
    };
    s.change_rule(Change::Draft { id: None, spec }).unwrap();
    s.change_template(TemplateChange::Update {
        id: d.id,
        expected: d.revision,
        name: d.name.clone(),
        body: "新版 {{内容}}".into(),
    })
    .unwrap();
    f.frame();
    f.click("规则与流程");
    f.click("编辑草稿 · 稳定引用");
    assert!(f.exposed("v1 已固定"));
    type_in(&mut f, "规则名称", "改名");
    let saved = save(&mut f);
    assert_eq!(saved.steps[0].op, Op::Template(pin));
    assert_eq!(f.state().templates().latest(d.id).unwrap().revision, 2);
}

fn publish_flow(f: &mut Fixture, id: Option<u64>, action: Transform) -> u64 {
    let s = f.shell.session.as_mut().unwrap();
    let spec = Spec {
        name: "共享流程".into(),
        hook: Hook::Flow,
        conditions: Default::default(),
        steps: vec![Step::new(Op::Transform(action))],
        stop: false,
    };
    s.change_rule(Change::Draft { id, spec }).unwrap();
    let id = s.rules().entries[0].id;
    let sample = Sample {
        text: "  alpha  ".into(),
        ..Default::default()
    };
    let request = s.simulate_rule(Change::Publish(id), &sample).unwrap();
    f.wait(|s| s.simulation().is_some());
    f.shell
        .session
        .as_mut()
        .unwrap()
        .publish_rule(request)
        .unwrap();
    id
}

#[test]
fn published_flows_keep_their_kind_and_references_survive_a_new_publication() {
    let mut f = settings(1000., 460.);
    let id = publish_flow(&mut f, None, Transform::Trim);
    let pin = Pin { id, revision: 1 };
    let spec = Spec {
        name: "依赖流程".into(),
        steps: vec![Step::new(Op::Workflow(pin))],
        ..Default::default()
    };
    f.shell
        .session
        .as_mut()
        .unwrap()
        .change_rule(Change::Draft { id: None, spec })
        .unwrap();
    publish_flow(&mut f, Some(id), Transform::Upper);
    f.frame();
    f.click("规则与流程");
    f.click("编辑草稿 · 共享流程");
    assert!(
        f.ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::ComboBox
                && n.label() == Some("规则类型")
                && n.is_disabled())
    );
    f.click("取消");
    f.click("编辑草稿 · 依赖流程");
    assert!(f.exposed("v1 已固定"));
    type_in(&mut f, "规则名称", "仍用首版");
    f.click("保存草稿");
    let book = f.state().rules();
    let saved = book.entries[1].draft.as_ref().unwrap();
    assert_eq!(saved.name, "仍用首版");
    assert_eq!(saved.steps[0].op, Op::Workflow(pin));
    assert_eq!(book.record(id).unwrap().active, Some(2));
    assert_eq!(f.state().stats(), (0, 0, 0));
}

#[test]
fn cancelled_draft_cannot_recover_a_condition_or_reuse_a_save_press() {
    let mut f = new(768., 324.);
    choose(&mut f, "条件 1 · 字段", InputKey::Down);
    type_in(&mut f, "条件 1 · 值", "只在这一页");
    let stale = f.button("保存草稿");
    f.key(InputKey::Escape);
    f.click("新建规则");
    assert!(!f.action(stale, Action::Click));
    choose(&mut f, "条件 1 · 字段", InputKey::Down);
    f.press(f.control(Role::TextInput, "条件 1 · 值"));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('z'));
    f.frame();
    assert!(!f.exposed("只在这一页"));
    f.click("取消");
    assert!(f.state().rules().entries.is_empty());
}

#[test]
fn malformed_pattern_is_explained_and_the_draft_stays_editable() {
    let mut f = new(768., 324.);
    choose(&mut f, "条件 1 · 字段", InputKey::Down);
    choose(&mut f, "条件 1 · 字段", InputKey::Down);
    type_in(&mut f, "条件 1 · 值", "[");
    f.click("保存草稿");
    f.frame();
    assert!(f.exposed("正则表达式无效") && f.state().rules().entries.is_empty());
    type_in(&mut f, "条件 1 · 值", "^https?://");
    let spec = save(&mut f);
    assert_eq!(spec.conditions.tests[0].field, Field::Regex);
    assert_eq!(spec.conditions.tests[0].value, "^https?://");
}

#[test]
#[ignore = "exports synthetic drafts to a fresh CLIPLOOM_RULE_EDITOR_REVIEW directory"]
fn export_rule_editor() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_RULE_EDITOR_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (size, w, h) in [
        ("compact", 768., 324.),
        ("wide", 1000., 460.),
        ("narrow", 360., 300.),
    ] {
        let mut f = new(w, h);
        save(&mut f, &dir, &format!("{size}-copy"));
        if w >= 700. {
            type_in(&mut f, "规则名称", "整理会议记录");
            choose(&mut f, "条件 1 · 字段", InputKey::Down);
            type_in(&mut f, "条件 1 · 值", "会议记录");
            choose(&mut f, "动作 1 · 操作", InputKey::Down);
            choose(&mut f, "动作 1 · 操作", InputKey::Down);
            f.click("动作 1 · 复制");
            choose(&mut f, "动作 2 · 操作", InputKey::Down);
            save(&mut f, &dir, &format!("{size}-steps"));
            choose(&mut f, "规则类型", InputKey::Down);
            save(&mut f, &dir, &format!("{size}-paste"));
            choose(&mut f, "规则类型", InputKey::Down);
            save(&mut f, &dir, &format!("{size}-flow"));
            choose(&mut f, "规则类型", InputKey::Down);
            type_in(&mut f, "条件 1 · 值", "内部会议");
            save(&mut f, &dir, &format!("{size}-block"));
        }
        assert!(f.state().rules().entries.is_empty());
        assert_eq!(f.state().stats(), (0, 0, 0));
    }
}
