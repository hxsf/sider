//! U13, U17. Navigate the actual editor and worker with synthetic data.
use super::*;

pub(super) fn resize(f: &mut Fixture, w: f32, h: f32) {
    f.surface = Offscreen::new(w, h, 1.).unwrap().with_buffers(3);
    f.ctx.input.pointer = None;
    f.frame();
}

fn tab_focus(f: &mut Fixture, label: &str) {
    for _ in 0..64 {
        if f.ctx.accessibility().focus == f.button(label) {
            f.frame();
            let tree = f.ctx.accessibility();
            let bounds = tree
                .nodes
                .iter()
                .find(|(id, _)| *id == tree.focus)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let size = f.surface.snapshot();
            assert!(
                bounds.x0 >= 0.
                    && bounds.x1 <= size.width as f64
                    && bounds.y0 >= 0.
                    && bounds.y1 <= size.height as f64,
                "tab focused clipped {label} at {bounds:?}"
            );
            return;
        }
        f.key(InputKey::Tab);
    }
    panic!("tab traversal skipped {label}");
}
fn tab_to(f: &mut Fixture, label: &str) {
    tab_focus(f, label);
    f.key(InputKey::Enter);
    f.frame();
}

fn untouched(f: &Fixture) {
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!(f.state().count(), 0);
    assert_eq!(f.state().send_attempt_count, 0);
    assert_eq!(f.board.0.lock().unwrap().generation, 1);
}

fn disabled(f: &Fixture, label: &str) -> bool {
    f.ctx
        .accessibility()
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Button && n.label() == Some(label) && n.is_disabled())
}

#[test]
fn keyboard_examples_preserve_the_unsaved_sequence_and_do_not_certify_it() {
    for (w, h) in [(1244., 627.), (768., 324.), (360., 300.)] {
        let mut f = workspace(1244., 627., true);
        text_flow(&mut f);
        switch(&mut f, "动作 3 · 启用");
        resize(&mut f, w, h);
        let stale = f.button("保存草稿");
        tab_to(&mut f, "回看复制规则示例");
        assert!(f.exposed("历史副本 · 保留 4 行") && f.exposed("系统剪贴板 · 不回写"));
        assert!(!f.action(stale, Action::Click));
        tab_to(&mut f, "查看步骤");
        assert!(f.exposed("步骤 #3 · 动作 v1 · 已停用"));
        f.key(InputKey::Escape);
        assert!(f.exposed("复制规则示例"));
        tab_to(&mut f, "粘贴前规则示例");
        assert!(f.exposed("模拟粘贴结果 · 保留 4 行") && f.exposed("历史原文 · 不改动"));
        f.key(InputKey::Escape);
        assert!(f.state().rules().entries.is_empty() && f.state().simulation().is_none());
        f.click("撤销修改");
        f.click("回看复制规则示例");
        assert!(f.exposed("历史副本 · 保留 3 行"));
        f.click("返回编辑");
        let saved = save(&mut f);
        assert!(
            saved.hook == Hook::Flow
                && saved.steps.len() == 3
                && saved.steps.iter().all(|step| step.enabled)
        );
        assert_eq!(saved.name, "清理会议要点");
        untouched(&f);
    }
}

fn with_update() -> Fixture {
    let mut f = copy_draft();
    f.click("取消");
    f.click("工作流");
    f.click("编辑草稿 · 清理会议要点");
    f.click("动作 3 · 移除");
    f.click("模拟运行");
    f.wait(|s| !s.updating_rules());
    f.frame();
    assert!(disabled(&f, "发布流程"));
    f.click("运行联测");
    f.wait(|s| s.simulation().is_some_and(|r| r.positive));
    f.frame();
    f.click("发布流程");
    f.wait(|s| s.primed() && !s.updating_rules());
    assert_eq!(f.state().rules().entries[0].active, Some(2));
    f.click("规则与流程");
    f.click("编辑草稿 · 整理复制的会议要点");
    f
}

#[test]
fn an_explicit_pin_upgrade_is_undoable_and_only_the_new_trial_can_publish_it() {
    for (w, h) in [(1244., 627.), (768., 324.), (360., 300.)] {
        let mut f = with_update();
        resize(&mut f, w, h);
        assert!(f.exposed("v1 已固定") && f.exposed("可升级至 v2"));
        if w >= 1100. {
            f.click("保存草稿");
            f.wait(|s| !s.updating_rules());
            f.frame();
            f.click("联测发布 · 整理复制的会议要点");
        } else {
            f.click("模拟运行");
        }
        f.wait(|s| !s.updating_rules());
        f.frame();
        assert!(disabled(&f, "发布并启用"));
        f.click("运行联测");
        f.wait(|s| s.simulation().is_some());
        f.frame();
        let prior = f.state().simulation().unwrap();
        assert!(
            prior.positive
                && prior.history.as_deref() == Some("会议要点\n更新安装指南\n整理会议记录")
        );
        let request = prior.request;
        let publish = f.button("发布并启用");
        tab_to(&mut f, "返回编辑");
        assert!(f.state().simulation().is_none() && !f.action(publish, Action::Click));
        tab_to(&mut f, "动作 1 · 改用 v2");
        assert!(!f.exposed("可升级至 v2"));
        f.click("撤销修改");
        assert!(f.exposed("v1 已固定"));
        tab_to(&mut f, "动作 1 · 改用 v2");
        let book = f.state().rules();
        let old = book.entries[1].draft.as_ref().unwrap().steps[0];
        assert_eq!(
            old.op,
            Op::Workflow(Pin {
                id: book.entries[0].id,
                revision: 1
            })
        );
        if w >= 1100. {
            f.click("保存草稿");
            f.wait(|s| !s.updating_rules());
            assert!(f.state().simulation().is_none());
            assert!(
                f.shell
                    .session
                    .as_mut()
                    .unwrap()
                    .publish_rule(request)
                    .is_err()
            );
            f.frame();
            f.click("联测发布 · 整理复制的会议要点");
        } else {
            f.click("模拟运行");
        }
        f.wait(|s| !s.updating_rules());
        f.frame();
        assert!(disabled(&f, "发布并启用") && !f.action(publish, Action::Click));
        assert!(
            f.shell
                .session
                .as_mut()
                .unwrap()
                .publish_rule(request)
                .is_err()
        );
        let book = f.state().rules();
        let current = book.entries[1].draft.as_ref().unwrap().steps[0];
        let flow = Pin {
            id: book.entries[0].id,
            revision: 2,
        };
        assert_eq!(
            current,
            Step {
                op: Op::Workflow(flow),
                ..old
            }
        );
        assert!(book.entries[1].active.is_none());
        f.click("运行联测");
        f.wait(|s| s.simulation().is_some());
        f.frame();
        let fresh = f.state().simulation().unwrap();
        assert!(
            fresh.positive
                && fresh.history.as_deref()
                    == Some("会议要点\n更新安装指南\n整理会议记录\n更新安装指南")
        );
        assert!(
            fresh.steps.len() == 2
                && fresh
                    .steps
                    .iter()
                    .all(|p| p.invocation.calls[0].flow == flow)
        );
        assert!(!f.action(publish, Action::Click));
        f.click("发布并启用");
        f.wait(|s| s.primed() && !s.updating_rules());
        assert_eq!(
            f.state().rules().entries[1].published().unwrap().steps[0],
            current
        );
        untouched(&f);
    }
}

#[test]
fn locating_an_html_conflict_ignores_disabled_steps_and_respects_each_channel() {
    let mut f = settings(768., 324.);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .change_rule(Change::Draft {
            id: None,
            spec: Spec {
                save: Default::default(),
                name: "保留格式".into(),
                hook: Hook::Copy,
                conditions: Default::default(),
                stop: false,
                steps: vec![
                    Step::new(Op::Transform(Transform::Trim)),
                    Step {
                        enabled: false,
                        ..Step::new(Op::Transform(Transform::Upper))
                    },
                    Step::new(Op::Transform(Transform::Markdown)),
                ],
            },
        })
        .unwrap();
    f.frame();
    f.click("规则与流程");
    f.click("编辑草稿 · 保留格式");
    f.click("查看步骤");
    assert!(f.exposed("第 1 步已输出纯文本，第 3 步需要原始 HTML"));
    tab_to(&mut f, "定位第 3 步");
    let field = f.control(Role::ComboBox, "动作 3 · 去向");
    f.press(field);
    f.release();
    f.key(InputKey::Escape);
    choose(&mut f, "动作 3 · 去向", InputKey::Down);
    f.click("查看步骤");
    assert!(!f.exposed("定位第 3 步") && f.exposed("原始 HTML → 纯文本"));
    f.click("返回编辑");
    f.click("模拟运行");
    f.frame();
    assert!(disabled(&f, "发布并启用") && f.exposed("阅读指南"));
    f.click("运行联测");
    f.wait(|s| s.simulation().is_some());
    let report = f.state().simulation().unwrap();
    assert!(
        report.positive && report.steps.len() == 2 && report.history.as_deref() == Some("阅读指南")
    );
    assert!(
        report
            .system
            .as_deref()
            .is_some_and(|v| v.contains("**指南**"))
    );
    untouched(&f);
}

#[test]
fn upgrading_a_renamed_template_never_picks_an_unrelated_template_with_the_old_name() {
    let mut f = settings(768., 324.);
    let s = f.shell.session.as_mut().unwrap();
    s.change_template(TemplateChange::Create {
        name: "摘录".into(),
        body: "旧 {{内容}}".into(),
    })
    .unwrap();
    let d = s.templates().current().pop().unwrap();
    s.change_rule(Change::Draft {
        id: None,
        spec: Spec {
            name: "本地摘录".into(),
            steps: vec![Step::new(Op::Template(Pin {
                id: d.id,
                revision: d.revision,
            }))],
            ..Default::default()
        },
    })
    .unwrap();
    s.change_template(TemplateChange::Update {
        id: d.id,
        expected: d.revision,
        name: "改名后".into(),
        body: "新 {{内容}}".into(),
    })
    .unwrap();
    s.change_template(TemplateChange::Create {
        name: "摘录".into(),
        body: "其他 {{内容}}".into(),
    })
    .unwrap();
    f.frame();
    f.click("规则与流程");
    f.click("编辑草稿 · 本地摘录");
    assert!(f.exposed("v1 已固定") && f.exposed("改名后"));
    f.click("动作 1 · 改用 v2");
    assert_eq!(
        save(&mut f).steps[0].op,
        Op::Template(Pin {
            id: d.id,
            revision: 2
        })
    );
    assert!(f.state().simulation().is_none());
    untouched(&f);
}

#[test]
#[ignore = "export synthetic editor examples to a fresh CLIPLOOM_FLOW_EXAMPLES directory"]
fn export_flow_examples() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_FLOW_EXAMPLES").unwrap());
    std::fs::create_dir(&dir).unwrap();
    let mut f = workspace(1244., 627., true);
    text_flow(&mut f);
    let save = |f: &mut Fixture, name: &str| super::super::review::save(f, &dir, name);
    save(&mut f, "u13");
    f.click("回看复制规则示例");
    save(&mut f, "u13-copy");
    f.click("粘贴前规则示例");
    save(&mut f, "u17-paste");
    let mut f = with_update();
    save(&mut f, "u17-update");
    resize(&mut f, 768., 324.);
    save(&mut f, "compact-update");
    resize(&mut f, 360., 300.);
    tab_focus(&mut f, "动作 1 · 改用 v2");
    save(&mut f, "narrow-update");
}
