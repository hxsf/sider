//! F29/F32. Exercise the real editor using an isolated synthetic board.
mod flow;
mod save;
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
    assert_eq!(spec.steps[0].id, 1);
    assert_eq!(
        spec.steps[1],
        Step {
            id: 2,
            ..spec.steps[0]
        }
    );
}

#[test]
fn duplicate_move_and_undo_keep_numbers_and_deleting_a_saved_step_does_not_recycle_it() {
    let mut f = new(768., 324.);
    f.click("动作 1 · 复制");
    f.click("动作 1 · 下移");
    f.click("撤销修改");
    toggle(&mut f, "动作 1 · 启用");
    let stale = f.button("保存草稿");
    f.click("查看步骤");
    assert!(!f.action(stale, Action::Click));
    assert!(f.exposed("步骤 #1 · 动作 v1 · 已停用") && f.exposed("步骤 #2 · 动作 v1"));
    f.key(InputKey::Escape);
    assert!(f.state().rules().entries.is_empty());
    f.click("动作 2 · 上移");
    let first = save(&mut f);
    assert_eq!(
        first
            .steps
            .iter()
            .map(|s| (s.id, s.enabled))
            .collect::<Vec<_>>(),
        [(2, true), (1, false)]
    );
    f.click("编辑草稿 · 整理网页链接");
    f.click("动作 1 · 移除");
    assert_eq!(save(&mut f).steps, [first.steps[1]]);
    f.click("编辑草稿 · 整理网页链接");
    f.click("动作 1 · 复制");
    toggle(&mut f, "动作 2 · 启用");
    let second = save(&mut f);
    assert_eq!(second.steps[0], first.steps[1]);
    assert_eq!(second.steps[1].id, 3);
    assert_eq!(second.steps[1].action_version, 1);
}

#[test]
fn a_narrow_editor_can_remove_an_unfilled_source_without_changing_other_conditions() {
    let mut f = new(360., 300.);
    f.click("添加条件");
    choose(&mut f, "条件 2 · 字段", InputKey::Up);
    choose(&mut f, "条件 2 · 字段", InputKey::Up);
    f.frame();
    assert!(f.exposed("来源待选择"));
    f.click("条件 2 · 移除");
    assert!(!f.exposed("来源待选择"));
    let draft = save(&mut f);
    assert!(draft.conditions == Spec::default().conditions);
}

#[test]
fn windows_rules_explain_file_names_without_changing_the_typed_identifier() {
    let mut f = new(768., 324.);
    choose(&mut f, "规则类型", InputKey::Down);
    choose(&mut f, "条件 1 · 字段", InputKey::Up);
    type_in(&mut f, "条件 1 · 值", "Obsidian");
    assert_eq!(f.exposed("按完整程序文件名匹配"), cfg!(windows));
    type_in(&mut f, "条件 1 · 值", "Obsidian.EXE");
    assert!(!f.exposed("按完整程序文件名匹配"));
    let draft = save(&mut f);
    assert_eq!(draft.conditions.tests[0].value, "Obsidian.EXE");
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
    f.click("编辑草稿 · 整理网页链接");
    assert!(f.ctx.accessibility().nodes.iter().any(|(_, node)| {
        node.role() == Role::ComboBox && node.label() == Some("规则类型") && node.is_disabled()
    }));

    let mut f = new(768., 324.);
    // A detour through Flow now preserves the original link condition.
    // Remove it explicitly to exercise the empty guard's refusal to save.
    f.click("条件 1 · 移除");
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
fn switching_types_preserves_the_copy_route_stop_and_scope_until_an_explicit_save() {
    let mut f = new(768., 324.);
    choose(&mut f, "动作 1 · 去向", InputKey::Down);
    toggle(&mut f, "命中后停止");
    for _ in 0..3 {
        choose(&mut f, "规则类型", InputKey::Down);
    }
    f.frame();
    assert!(f.exposed("禁止保存只保留条件"));
    for _ in 0..3 {
        choose(&mut f, "规则类型", InputKey::Up);
    }
    let spec = save(&mut f);
    assert!(spec.hook == Hook::Copy && spec.stop);
    assert!(spec.conditions == Spec::default().conditions);
    assert_eq!(spec.steps[0].route, Route::System);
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
    assert!(f.exposed("v1 已固定") && f.exposed("可升级至 v2"));
    type_in(&mut f, "规则名称", "改名");
    let saved = save(&mut f);
    assert_eq!(saved.steps[0].op, Op::Template(pin));
    assert_eq!(f.state().templates().latest(d.id).unwrap().revision, 2);
    f.click("编辑草稿 · 改名");
    choose(&mut f, "动作 1 · 操作", InputKey::Up);
    assert_eq!(
        save(&mut f).steps[0].op,
        Op::Template(Pin { revision: 2, ..pin })
    );
}

fn publish_flow(f: &mut Fixture, id: Option<u64>, action: Transform) -> u64 {
    let s = f.shell.session.as_mut().unwrap();
    let spec = Spec {
        save: Default::default(),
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
    assert!(f.exposed("v1 已固定") && f.exposed("可升级至 v2"));
    f.click("查看步骤");
    assert!(f.exposed("修剪首尾") && !f.exposed("转为大写") && f.exposed("流程 #1 v1"));
    f.click("返回编辑");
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

fn workspace(w: f32, h: f32, flows: bool) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.click("资料库");
    f.click(if flows {
        "工作流"
    } else {
        "规则与流程"
    });
    f.click(if flows {
        "新建工作流"
    } else {
        "新建规则"
    });
    f.button("模拟运行");
    f
}

fn switch(f: &mut Fixture, label: &str) {
    f.press(f.control(Role::Switch, label));
    f.release();
}

fn paste_conditions(f: &mut Fixture) {
    type_in(f, "规则名称", "Chrome 至 Obsidian 净化链接");
    choose(f, "规则类型", InputKey::Down);
    choose(f, "条件 1 · 字段", InputKey::Up);
    choose(f, "条件 1 · 字段", InputKey::Up);
    type_in(f, "条件 1 · 值", "Chrome");
    f.click("添加条件");
    choose(f, "条件 2 · 字段", InputKey::Up);
    choose(f, "条件 2 · 字段", InputKey::Up);
    type_in(f, "条件 2 · 值", "Obsidian");
    f.click("添加条件");
    choose(f, "条件 3 · 字段", InputKey::Up);
    choose(f, "条件 3 · 内容类型", InputKey::Down);
    switch(f, "命中后停止");
}

fn text_flow(f: &mut Fixture) {
    type_in(f, "规则名称", "清理会议要点");
    choose(f, "动作 1 · 操作", InputKey::Down);
    f.click("动作 1 · 复制");
    choose(f, "动作 2 · 操作", InputKey::Down);
    f.click("动作 2 · 复制");
    choose(f, "动作 3 · 操作", InputKey::Down);
}

fn copy_draft() -> Fixture {
    let mut f = Fixture::new(1244., 627.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let s = f.shell.session.as_mut().unwrap();
    s.show_settings();
    let spec = Spec {
        save: Default::default(),
        name: "清理会议要点".into(),
        hook: Hook::Flow,
        conditions: Default::default(),
        stop: false,
        steps: [
            Transform::TrimLines,
            Transform::RemoveEmpty,
            Transform::Deduplicate,
        ]
        .into_iter()
        .map(|step| Step::new(Op::Transform(step)))
        .collect(),
    };
    s.change_rule(Change::Draft { id: None, spec }).unwrap();
    let id = s.rules().entries[0].id;
    let request = s
        .simulate_rule(
            Change::Publish(id),
            &Sample {
                text: "  一 \n\n一\n二".into(),
                ..Default::default()
            },
        )
        .unwrap();
    f.wait(|s| s.simulation().is_some_and(|r| r.positive));
    let s = f.shell.session.as_mut().unwrap();
    s.publish_rule(request).unwrap();
    let mut spec = Spec {
        name: "整理复制的会议要点".into(),
        steps: vec![Step::new(Op::Workflow(Pin { id, revision: 1 }))],
        ..Default::default()
    };
    spec.conditions.tests[0].field = Field::Contains;
    spec.conditions.tests[0].value = "会议要点".into();
    s.change_rule(Change::Draft { id: None, spec }).unwrap();
    s.open(Invocation::default());
    f.frame();
    f.click("资料库");
    f.click("规则与流程");
    f.click("编辑草稿 · 整理复制的会议要点");
    f
}

#[test]
fn application_hints_follow_the_scope_negation_and_condition_group() {
    let mut f = workspace(1244., 627., false);
    assert!(f.exposed("条件始终根据原始内容判断") && !f.exposed("取反仍未知"));
    paste_conditions(&mut f);
    if cfg!(windows) {
        type_in(&mut f, "条件 1 · 值", "Chrome.exe");
        type_in(&mut f, "条件 2 · 值", "Obsidian.exe");
    }
    choose(&mut f, "条件 1 · 取反", InputKey::Down);
    for (w, h) in [(1244., 627.), (768., 324.), (360., 300.)] {
        flow::resize(&mut f, w, h);
        assert!(f.exposed("来源或目标未确认时，取反仍未知，跳过本规则"));
        f.button("保存草稿");
        if w < 1100. {
            let tree = f.ctx.accessibility();
            let bounds = |label: &str| {
                tree.nodes
                    .iter()
                    .find_map(|(_, node)| {
                        node.label()
                            .or_else(|| node.value())?
                            .starts_with(label)
                            .then(|| node.bounds().unwrap())
                    })
                    .unwrap_or_else(|| panic!("missing {label} at {w} × {h}"))
            };
            let app = bounds(if w < 700. {
                "条件 1 · 值"
            } else {
                "条件 2 · 值"
            });
            let footer = bounds("仅复制模式");
            assert!(
                app.y1 - app.y0 >= 32. && app.y1 + 8. <= footer.y0,
                "{app:?} {footer:?}"
            );
        }
    }
    flow::resize(&mut f, 1100., 540.);
    choose(&mut f, "条件组合", InputKey::Down);
    assert!(f.exposed("来源或目标未确认时，取反仍未知，须另有命中"));
    assert!(!f.exposed("跳过本规则"));
    f.click("条件 1 · 移除");
    f.frame();
    assert!(f.exposed("目标未确认") && !f.exposed("来源或目标"));
    f.click("撤销修改");
    f.frame();
    f.click("条件 2 · 移除");
    f.frame();
    assert!(f.exposed("来源未确认") && !f.exposed("目标未确认"));
    choose(&mut f, "规则类型", InputKey::Down);
    choose(&mut f, "规则类型", InputKey::Down);
    f.frame();
    assert!(f.exposed("来源未确认时，取反仍未知，整组未知也禁止保存"));
    assert!(f.state().rules().entries.is_empty());
}

#[test]
fn wide_scope_and_stop_save_only_a_draft_before_simulation() {
    for (w, h) in [(1244., 627.), (1100., 540.)] {
        let mut f = workspace(w, h, false);
        paste_conditions(&mut f);
        assert!(f.state().rules().entries.is_empty());
        let stale = f.button("模拟运行");
        f.click("模拟运行");
        f.wait(|s| !s.updating_rules() && s.rules().entries.len() == 1);
        f.frame();
        assert!(!f.action(stale, Action::Click));
        f.button("运行联测");
        let record = &f.state().rules().entries[0];
        assert!(!record.enabled && record.active.is_none());
        let draft = record.draft.as_ref().unwrap();
        assert!(draft.stop && draft.hook == Hook::Paste);
        let checks = &draft.conditions.tests;
        assert_eq!(checks.len(), 3);
        assert_eq!(checks[0].field, Field::Source);
        assert_eq!(checks[0].value, "Chrome");
        assert_eq!(checks[1].field, Field::Target);
        assert_eq!(checks[1].value, "Obsidian");
        assert_eq!(checks[2].field, Field::Kind);
        assert_eq!(checks[2].value, "link");
        assert!(f.state().simulation().is_none());
        assert_eq!(f.state().stats(), (0, 0, 0));
    }
}

#[test]
fn wide_flow_reorders_the_fixed_example_without_saving_it() {
    let mut f = workspace(1244., 627., true);
    text_flow(&mut f);
    assert!(f.exposed("保留 2 行"));
    f.click("动作 1 · 下移");
    f.click("动作 2 · 下移");
    assert!(f.exposed("保留 3 行"));
    f.click("撤销修改");
    assert!(f.exposed("保留 2 行"));
    switch(&mut f, "动作 3 · 启用");
    assert!(f.exposed("保留 3 行"));
    switch(&mut f, "动作 3 · 启用");
    let draft = save(&mut f);
    assert_eq!(draft.hook, Hook::Flow);
    assert_eq!(draft.steps[2].op, Op::Transform(Transform::Deduplicate));
    assert_eq!(
        draft.steps.iter().map(|s| s.id).collect::<Vec<_>>(),
        [2, 1, 3]
    );
    assert!(
        !serde_json::to_string(&draft)
            .unwrap()
            .contains("更新安装指南")
    );
}

#[test]
fn wide_copy_uses_its_pinned_flow_and_keeps_the_clipboard_lane_independent() {
    let mut f = copy_draft();
    assert!(f.exposed("历史副本") && f.exposed("系统剪贴板 · 不回写"));
    assert!(f.exposed("会议要点\n更新安装指南\n整理会议记录\n更新安装指南"));
    f.click("查看步骤");
    assert!(f.exposed("步骤 #1 v1 → 流程 #1 v1 / 步骤 #3 · 动作 v1"));
    assert!(f.exposed("去除重复行") && f.exposed("仅历史"));
    f.click("返回编辑");
    choose(&mut f, "动作 1 · 去向", InputKey::Down);
    assert!(f.exposed("剪贴板候选 · 仅模拟"));
    f.click("取消");
    let record = &f.state().rules().entries[1];
    assert_eq!(
        record.draft.as_ref().unwrap().steps[0].route,
        Route::History
    );
    assert!(record.active.is_none() && f.state().simulation().is_none());
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!(f.board.0.lock().unwrap().generation, 1);
}

#[test]
#[ignore = "export U06/U13/U17 to a new CLIPLOOM_EDITOR_ARTBOOK_REVIEW directory"]
fn export_editor_artbook() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_EDITOR_ARTBOOK_REVIEW").expect("set a new directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    let mut paste = workspace(1244., 627., false);
    paste_conditions(&mut paste);
    super::review::save(&mut paste, &dir, "u06");
    for (name, w, h) in [("u06-compact", 768., 324.), ("u06-narrow", 360., 300.)] {
        flow::resize(&mut paste, w, h);
        super::review::save(&mut paste, &dir, name);
    }
    let mut flow = workspace(1244., 627., true);
    text_flow(&mut flow);
    super::review::save(&mut flow, &dir, "u13");
    let mut copy = copy_draft();
    super::review::save(&mut copy, &dir, "u17");
    copy.click("查看步骤");
    super::review::save(&mut copy, &dir, "u17-steps");
}

#[test]
fn choosing_an_application_copies_only_its_exact_identifier_not_the_source_evidence() {
    for (w, h) in [(360., 324.), (768., 324.), (1244., 627.)] {
        let mut f = Fixture::new(w, h);
        f.click("开启本次记录");
        f.wait(Session::primed);
        f.toggle();
        f.board.0.lock().unwrap().origin = Origin::Inferred("Code.exe".into());
        f.publish("fixture private body");
        f.toggle();
        let id = f.state().selected.entry().unwrap();
        f.click(if w >= 1100. {
            "资料库"
        } else {
            "偏好设置"
        });
        f.click("规则与流程");
        f.click("新建规则");
        choose(&mut f, "条件 1 · 字段", InputKey::Up);
        f.frame();
        assert!(f.exposed("来源待选择") && !f.exposed("fixture private body"));
        let target = f.button("条件 1 · 选择应用标识");
        let tree = f.ctx.accessibility();
        let rect = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == target)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert!(rect.x1 - rect.x0 >= 32. && rect.y1 - rect.y0 >= 32.);
        f.click("条件 1 · 选择应用标识");
        let choice = f.control(Role::MenuItem, "Code.exe");
        assert!(f.exposed("来自历史") && !f.exposed("fixture private body"));
        f.key(InputKey::Escape);
        assert!(f.exposed("来源待选择") && !f.action(choice, Action::Click));
        f.click("条件 1 · 选择应用标识");
        f.press(f.control(Role::MenuItem, "Code.exe"));
        f.release();
        f.frame();
        assert!(!f.exposed("来源待选择") && f.exposed("Code.exe"));
        f.click("保存草稿");
        f.wait(|s| s.rules().entries.len() == 1);
        let spec = f.state().rules().entries[0].draft.as_ref().unwrap();
        let t = &spec.conditions.tests[0];
        assert_eq!(t.field, Field::Source);
        assert_eq!(t.value, "Code.exe");
        let row = f.state().row(id).unwrap();
        assert!(matches!(row.origin, Origin::Inferred(_)));
        assert_eq!(
            t.evaluate(row.inline().unwrap(), &row.origin, None),
            cliploom::rules::conditions::Truth::Unknown
        );
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().sent_count, 0);
    }
}
