//! The production rule pages, query worker and an isolated fixture. Published
//! here means changing a test rule book, never writing the system clipboard.
mod lab;
mod publication;
mod published;
mod saving;
use super::*;
use cliploom::{
    rules::{
        Hook, Op, Pin, Route, Spec, Step,
        book::Change,
        conditions::{Conditions, Field, MatchMode, Test},
    },
    transform::Action as Transform,
};

fn manager(w: f32, h: f32, local: bool) -> Fixture {
    let mut f = if local {
        Fixture::new_library(w, h)
    } else {
        Fixture::new(w, h)
    };
    f.click(if local {
        "在本机保留历史"
    } else {
        "开启本次记录"
    });
    f.wait(|s| s.primed() && !s.is_saving());
    f.click("偏好设置");
    f.click("规则与流程");
    f.button("新建规则");
    assert!(f.state().rules().entries.is_empty() && !f.state().writeback_enabled());
    f
}

fn settled(f: &mut Fixture) {
    f.wait(|s| !s.updating_rules() && !s.is_saving());
    f.frame();
}

fn draft(f: &mut Fixture, spec: Spec) {
    f.shell
        .session
        .as_mut()
        .unwrap()
        .change_rule(Change::Draft { id: None, spec })
        .unwrap();
    settled(f);
}

fn untouched(f: &Fixture) {
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!(f.state().count(), 0);
    assert_eq!(f.state().sent_count, 0);
    assert_eq!(f.board.0.lock().unwrap().generation, 1);
}

fn input(f: &mut Fixture, label: &str, value: &str) {
    f.press(f.control(Role::TextInput, label));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('a'));
    f.frame();
    f.ctx.input.text.push_str(value);
    f.frame();
}

fn simulation(f: &mut Fixture) {
    f.click("运行联测");
    f.wait(|s| s.simulation().is_some());
    f.frame();
}

fn applied(f: &mut Fixture, button: &str) {
    let before = f.state().rules().revision;
    f.click(button);
    settled(f);
    assert_eq!(f.state().rules().revision, before + 1);
    assert!(f.state().simulation().is_none());
}

fn disabled(f: &Fixture, label: &str) -> bool {
    f.ctx.accessibility().nodes.iter().any(|(_, node)| {
        node.role() == Role::Button && node.label() == Some(label) && node.is_disabled()
    })
}

#[test]
fn only_the_reviewed_sample_can_publish_and_enabling_requires_another_trial() {
    for (w, h, local) in [(1000., 460., true), (768., 324., false)] {
        let mut f = manager(w, h, local);
        f.click("新建规则");
        applied(&mut f, "保存草稿");
        assert!(!f.state().rules().entries[0].enabled);
        f.click("联测发布 · 整理网页链接");
        assert!(disabled(&f, "发布并启用"));
        simulation(&mut f);
        let report = f.state().simulation().unwrap();
        assert!(report.positive && report.system.is_none());
        assert!(report.history.as_deref() == Some("https://example.com/guide?id=42#install"));
        let old = f.button("发布并启用");
        f.click("名单样本");
        assert!(f.state().simulation().is_none() && !f.action(old, Action::Click));
        simulation(&mut f);
        assert!(f.exposed("未命中") && disabled(&f, "发布并启用"));
        f.click("网址样本");
        simulation(&mut f);
        f.click("输出对照");
        assert!(f.exposed("历史候选") && f.exposed("id=42#install"));
        applied(&mut f, "发布并启用");
        assert!(!f.action(old, Action::Click));
        assert!(f.state().rules().entries[0].enabled);
        applied(&mut f, "停用 · 整理网页链接");
        f.click("联测启用 · 整理网页链接");
        assert!(disabled(&f, "确认启用"));
        simulation(&mut f);
        applied(&mut f, "确认启用");
        applied(&mut f, "暂停普通规则");
        assert!(f.state().rules().paused);
        applied(&mut f, "恢复普通规则");
        assert!(!f.state().rules().paused);
        f.click("删除规则 · 整理网页链接");
        let delete = f.button("确认删除规则");
        assert!(f.action(delete, Action::Focus));
        f.frame();
        f.ctx.input.push_shortcut(Shortcut::new(InputKey::Escape));
        f.key(InputKey::Enter);
        assert_eq!(f.state().rules().entries.len(), 1);
        assert!(!f.action(delete, Action::Click));
        f.click("删除规则 · 整理网页链接");
        applied(&mut f, "确认删除规则");
        assert!(f.state().rules().entries.is_empty());
        untouched(&f);
    }
}

#[test]
fn stop_and_unknown_source_are_visible_and_move_requires_a_fresh_run() {
    let mut f = manager(768., 324., false);
    draft(
        &mut f,
        Spec {
            name: "先处理".into(),
            stop: true,
            ..Spec::default()
        },
    );
    f.click("联测发布 · 先处理");
    simulation(&mut f);
    applied(&mut f, "发布并启用");
    draft(
        &mut f,
        Spec {
            name: "来源限定".into(),
            conditions: Conditions {
                mode: MatchMode::All,
                tests: vec![Test {
                    field: Field::Source,
                    value: "Example".into(),
                    not: true,
                }],
            },
            ..Spec::default()
        },
    );
    f.click("联测发布 · 来源限定");
    simulation(&mut f);
    assert!(disabled(&f, "发布并启用") && f.exposed("未到达"));
    f.key(InputKey::Escape);
    applied(&mut f, "上移规则 · 来源限定");
    f.click("联测发布 · 来源限定");
    simulation(&mut f);
    assert!(disabled(&f, "发布并启用") && f.exposed("无法判定"));
    input(&mut f, "模拟来源", "Another");
    assert!(f.state().simulation().is_none());
    simulation(&mut f);
    assert!(f.state().simulation().unwrap().positive);
    applied(&mut f, "发布并启用");
    untouched(&f);
}

#[test]
fn source_comparison_is_visible_on_both_tabs_and_only_the_sample_can_publish() {
    for (w, h) in [(360., 324.), (360., 360.), (768., 324.), (1000., 460.)] {
        let mut f = manager(w, h, false);
        draft(
            &mut f,
            Spec {
                name: "限定来源".into(),
                conditions: Conditions {
                    mode: MatchMode::All,
                    tests: vec![Test {
                        field: Field::Source,
                        value: "Editor".into(),
                        not: false,
                    }],
                },
                ..Spec::default()
            },
        );
        f.click("联测发布 · 限定来源");
        input(&mut f, "模拟来源", "Editor");
        simulation(&mut f);
        assert!(f.exposed("按样本 · 所选规则已执行"));
        assert!(f.exposed("来源未核实时 · 无法判定，跳过所选规则"));
        assert!(f.exposed("未核实的来源按未知处理") && f.exposed("样本通过"));
        for text in ["按样本 ·", "来源未核实时 ·", "未核实的来源按未知处理"] {
            assert!(
                f.ctx.accessibility().nodes.iter().any(|(_, n)| {
                    [n.label(), n.value()]
                        .into_iter()
                        .flatten()
                        .any(|v| v.contains(text))
                        && n.bounds().is_some_and(|b| {
                            b.x0 >= 0. && b.x1 <= w as f64 && b.y0 >= 0. && b.y1 <= h as f64 - 36.
                        })
                }),
                "comparison text outside {w}×{h}"
            );
        }
        f.click("输出对照");
        assert!(f.exposed("来源未核实时") && f.exposed("历史候选"));
        applied(&mut f, "发布并启用");
        untouched(&f);
    }
}

#[test]
fn revisions_persist_only_after_review_and_rollback_leaves_a_disabled_rule_off() {
    let mut f = manager(1000., 460., true);
    draft(&mut f, Spec::default());
    f.click("联测发布 · 整理网页链接");
    simulation(&mut f);
    applied(&mut f, "发布并启用");
    f.click("编辑草稿 · 整理网页链接");
    input(&mut f, "规则名称", "网页清理");
    applied(&mut f, "保存草稿");
    assert_eq!(f.state().rules().entries[0].active, Some(1));
    f.click("联测发布 · 网页清理");
    simulation(&mut f);
    applied(&mut f, "发布并启用");
    assert_eq!(f.state().rules().entries[0].active, Some(2));
    f.click("查看版本 · 网页清理");
    let current = f.state().rules().revision;
    f.click("联测当前版");
    simulation(&mut f);
    assert!(f.exposed("已完成当前版本试算") && !f.exposed("确认切换"));
    assert!(f.exposed("#1 v2 / 步骤 #1 · 动作 v1"));
    f.key(InputKey::Escape);
    assert_eq!(f.state().rules().revision, current);
    applied(&mut f, "停用 · 网页清理");
    f.click("查看版本 · 网页清理");
    f.click("联测切换到 v1");
    assert!(disabled(&f, "确认切换"));
    assert!(!f.exposed("#1 v2 / 步骤 #1") && f.state().simulation().is_none());
    simulation(&mut f);
    assert!(f.exposed("#1 v1 / 步骤 #1 · 动作 v1") && !f.exposed("#1 v2 / 步骤 #1"));
    applied(&mut f, "确认切换");
    let row = &f.state().rules().entries[0];
    assert_eq!(row.active, Some(1));
    assert!(!row.enabled && row.versions.len() == 2);
    untouched(&f);
}

#[test]
fn changing_a_sample_during_an_accessibility_click_invalidates_its_publication() {
    let mut f = manager(768., 324., false);
    draft(&mut f, Spec::default());
    f.click("联测发布 · 整理网页链接");
    simulation(&mut f);
    f.press(f.control(Role::TextInput, "模拟来源"));
    f.release();
    let earlier = f.button("发布并启用");
    f.ctx.input.text.push_str("new source");
    assert!(f.action(earlier, Action::Click));
    f.frame();
    assert!(!f.state().rules().entries[0].enabled);
    assert!(f.state().simulation().is_none() && disabled(&f, "发布并启用"));
    assert!(!f.action(earlier, Action::Click));
    simulation(&mut f);
    let id = f.button("发布并启用");
    f.press(id);
    f.ctx.input.push_shortcut(Shortcut::new(InputKey::Escape));
    f.release();
    assert!(f.state().simulation().is_none());
    assert!(!f.state().rules().entries[0].enabled && !f.action(id, Action::Click));
    untouched(&f);
}

#[test]
fn converting_manual_steps_keeps_the_configuration_but_leaves_values_and_targets_behind() {
    let mut f = Fixture::new(1000., 460.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(Session::primed);
    f.toggle();
    f.publish("https://example.com/isolated-original?utm_source=case");
    f.toggle();
    assert!(f.state().target_available());
    f.key(InputKey::Space);
    f.click("清理跟踪参数");
    f.wait(|s| s.output_text() == Some("https://example.com/isolated-original"));
    f.click("套用模板");
    input(&mut f, "标题", "private field");
    f.wait(|s| s.output_text().is_some_and(|v| v.contains("private field")));
    f.click("继续处理");
    f.click("存为规则");
    assert!(f.state().target_name().is_none() && f.state().preview().is_none());
    assert!(!f.exposed("isolated-original") && !f.exposed("private field"));
    assert!(f.exposed("来源待选择"));
    f.click("条件 2 · 移除");
    applied(&mut f, "保存草稿");
    let row = &f.state().rules().entries[0];
    assert!(row.active.is_none() && !row.enabled);
    let spec = row.draft.as_ref().unwrap();
    assert!(spec.hook == Hook::Paste && spec.steps.len() == 2);
    assert!(matches!(
        spec.steps[0].op,
        Op::Transform(Transform::CleanLink)
    ));
    assert!(matches!(
        spec.steps[1].op,
        Op::Template(Pin { id: 0, revision: 1 })
    ));
    let definition = serde_json::to_string(spec).unwrap();
    assert!(!definition.contains("isolated-original") && !definition.contains("private field"));
    f.click("联测发布 · 我的处理步骤");
    assert!(!f.exposed("isolated-original") && !f.exposed("private field"));
    input(&mut f, "模拟目标", "合成验收接收端长名称测试");
    simulation(&mut f);
    assert!(f.state().simulation().unwrap().missing.is_some());
    f.control(Role::TextInput, "标题");
    assert!(!f.exposed("private field"));
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn missing_answers_are_per_invocation_and_never_carried_into_a_new_sample() {
    let mut f = manager(768., 324., false);
    let template = Step::new(Op::Template(Pin { id: 0, revision: 3 }));
    draft(
        &mut f,
        Spec {
            name: "两次填写".into(),
            hook: Hook::Paste,
            conditions: Conditions::default(),
            steps: vec![template, template],
            ..Spec::default()
        },
    );
    f.click("联测发布 · 两次填写");
    simulation(&mut f);
    input(&mut f, "任务", "第一项");
    f.click("继续联测");
    f.wait(|s| {
        s.simulation()
            .is_some_and(|r| r.missing.as_ref().is_some_and(|m| m.slot == 1))
    });
    assert!(!f.exposed("第一项"));
    input(&mut f, "任务", "第二项");
    f.click("继续联测");
    f.wait(|s| s.simulation().is_some_and(|r| r.positive));
    f.frame();
    assert!(
        f.state()
            .simulation()
            .unwrap()
            .output
            .as_deref()
            .unwrap()
            .contains("第二项")
    );
    let stale = f.button("发布并启用");
    f.click("名单样本");
    assert!(!f.action(stale, Action::Click));
    simulation(&mut f);
    assert!(
        f.state()
            .simulation()
            .unwrap()
            .missing
            .as_ref()
            .is_some_and(|m| m.slot == 0)
    );
    f.key(InputKey::Escape);
    f.key(InputKey::Escape);
    assert!(!f.exposed("第一项") && !f.exposed("第二项"));
    assert!(!f.state().rules().entries[0].enabled);
    untouched(&f);
}

#[test]
fn closing_settings_expires_pending_and_reviewed_evidence_without_reusing_sample_text() {
    let mut f = manager(768., 324., false);
    draft(&mut f, Spec::default());
    f.click("联测发布 · 整理网页链接");
    input(&mut f, "模拟来源", "unique private sample");
    simulation(&mut f);
    let old = f.button("发布并启用");
    f.toggle();
    f.toggle();
    assert!(f.state().simulation().is_none() && !f.action(old, Action::Click));
    f.click("偏好设置");
    f.click("规则与流程");
    f.click("联测发布 · 整理网页链接");
    f.press(f.control(Role::TextInput, "模拟来源"));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('z'));
    f.frame();
    assert!(!f.exposed("unique private sample") && disabled(&f, "发布并启用"));
    f.click("运行联测");
    f.key(InputKey::Escape);
    f.frame();
    assert!(f.state().simulation().is_none());
    assert!(!f.state().rules().entries[0].enabled);
    f.click("删除规则 · 整理网页链接");
    f.press(f.button("确认删除规则"));
    f.ctx.input.push_shortcut(Shortcut::new(InputKey::Escape));
    f.release();
    assert_eq!(f.state().rules().entries.len(), 1);
    f.button("新建规则");
    untouched(&f);
}

#[test]
fn clipboard_lane_is_a_preview_and_writeback_has_a_separate_consent() {
    let mut f = manager(768., 324., true);
    let mut spec = Spec::default();
    spec.steps[0].route = Route::Both;
    draft(&mut f, spec);
    f.click("联测发布 · 整理网页链接");
    simulation(&mut f);
    let first = &f.state().simulation().unwrap().cases[0];
    assert!(first.system.is_some() && first.planned == [1, 0, 0]);
    f.click("输出对照");
    assert!(f.exposed("历史候选") && f.exposed("剪贴板候选"));
    applied(&mut f, "发布并启用");
    assert!(!f.state().writeback_enabled());
    if f.state().can_writeback() {
        f.click("开启剪贴板回写…");
        f.click("取消");
        assert!(!f.state().writeback_enabled());
        f.click("开启剪贴板回写…");
        f.click("确认开启回写");
        assert!(f.state().writeback_enabled());
        f.click("关闭剪贴板回写");
        assert!(!f.state().writeback_enabled());
    } else {
        assert!(f.exposed("剪贴板回写仅供模拟") && !f.exposed("开启剪贴板回写"));
    }
    untouched(&f);
}

#[test]
fn a_block_stays_active_while_paused_and_disabling_it_needs_confirmation() {
    let mut f = manager(768., 324., false);
    draft(
        &mut f,
        Spec {
            save: Default::default(),
            name: "内部资料".into(),
            hook: Hook::Block,
            steps: vec![],
            conditions: Conditions {
                mode: MatchMode::All,
                tests: vec![Test {
                    field: Field::Source,
                    value: "Private".into(),
                    not: false,
                }],
            },
            stop: false,
        },
    );
    let old_pause = f.button("暂停普通规则");
    applied(&mut f, "暂停普通规则");
    assert!(!f.action(old_pause, Action::Click));
    f.click("联测发布 · 内部资料");
    simulation(&mut f);
    assert!(f.exposed("无法判定") && disabled(&f, "发布并启用"));
    input(&mut f, "模拟来源", "Private");
    simulation(&mut f);
    assert!(
        f.state()
            .simulation()
            .is_some_and(|r| r.positive && r.history.is_none() && r.system.is_none())
    );
    assert!(f.exposed("按样本 · 命中禁止保存") && f.exposed("一律不保存、不回写"));
    f.click("输出对照");
    assert!(f.exposed("已隐藏输出正文") && !f.exposed("历史候选"));
    applied(&mut f, "发布并启用");
    assert!(f.state().rules().paused && f.state().rules().entries[0].enabled);
    assert!(f.exposed("保护中"));
    f.click("停用 · 内部资料");
    f.click("取消");
    assert!(f.state().rules().entries[0].enabled);
    f.click("停用 · 内部资料");
    applied(&mut f, "确认停用保护");
    assert!(!f.state().rules().entries[0].enabled);
    untouched(&f);
}

#[test]
fn a_published_flow_is_reusable_but_cannot_be_deleted_while_referenced() {
    let mut f = manager(768., 324., false);
    draft(
        &mut f,
        Spec {
            save: Default::default(),
            name: "备用格式".into(),
            hook: Hook::Flow,
            conditions: Conditions::default(),
            steps: vec![Step::new(Op::Transform(Transform::Trim))],
            stop: false,
        },
    );
    f.click("联测发布 · 备用格式");
    simulation(&mut f);
    applied(&mut f, "发布流程");
    assert!(!f.exposed("停用 · 备用格式"));
    let id = f.state().rules().entries[0].id;
    draft(
        &mut f,
        Spec {
            name: "使用格式".into(),
            steps: vec![Step::new(Op::Workflow(Pin { id, revision: 1 }))],
            ..Spec::default()
        },
    );
    f.click("删除规则 · 备用格式");
    f.click("确认删除规则");
    f.frame();
    assert!(f.exposed("仍引用这个工作流"));
    assert!(f.state().rules().record(id).is_some());
    untouched(&f);
}

#[test]
#[ignore = "exports synthetic rule panels to a fresh CLIPLOOM_RULES_REVIEW directory"]
fn export_rules_ui() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_RULES_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("wide", 1000., 460.),
        ("compact", 768., 324.),
        ("narrow", 360., 360.),
    ] {
        let capture = |f: &mut Fixture, page: &str| save(f, &dir, &format!("{name}-{page}"));
        let mut f = manager(w, h, false);
        capture(&mut f, "empty");
        let mut spec = Spec::default();
        spec.steps[0].route = Route::Both;
        draft(&mut f, spec);
        f.click("联测发布 · 整理网页链接");
        capture(&mut f, "sample");
        simulation(&mut f);
        capture(&mut f, "trace");
        f.click("输出对照");
        capture(&mut f, "outputs");
        applied(&mut f, "发布并启用");
        draft(
            &mut f,
            Spec {
                name: "摘录转大写".into(),
                hook: Hook::Paste,
                steps: vec![Step::new(Op::Transform(Transform::Upper))],
                ..Spec::default()
            },
        );
        capture(&mut f, "rules");
        untouched(&f);
    }
}
