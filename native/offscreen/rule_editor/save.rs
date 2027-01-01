//! beforeSave · actual editor controls and a session-owned in-memory database.
//! No native clipboard, credentials or active target participate.
use super::*;
const NEW: &str = "新建保存规则";
const GROUP: &str = "保存分组名";
const PLAIN: &str = "富文本只保留纯文本";
const STOP: &str = "命中后停止后续保存规则";
const TITLE: &str = "整理网页摘录";
const TEST: &str = "联测发布 · 整理网页摘录";

fn local(w: f32, h: f32) -> Fixture {
    let mut f = Fixture::new_library(w, h);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f
}

fn directory(f: &mut Fixture) {
    f.click(if f.surface.snapshot().width >= 1100 {
        "资料库"
    } else {
        "偏好设置"
    });
    f.click("规则与流程");
    f.button(NEW);
}

fn entered(w: f32, h: f32) -> Fixture {
    let mut f = local(w, h);
    directory(&mut f);
    f.click(NEW);
    f.frame();
    f
}

fn disabled(f: &Fixture, name: &str) -> bool {
    f.ctx
        .accessibility()
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Button && n.label() == Some(name) && n.is_disabled())
}

fn verify_no_steps(f: &Fixture) {
    for name in [
        "动作 1 · 操作",
        "添加动作",
        "复制规则示例",
        "粘贴前规则示例",
        "查看步骤",
        "动作 1 · 去向",
    ] {
        assert!(!f.exposed(name), "unexpected {name}");
    }
    assert!(f.exposed("保存前整理"));
    if f.surface.snapshot().width >= 700 {
        assert!(f.exposed("待存副本"));
    }
}

fn choose_hook(f: &mut Fixture, key: InputKey, count: usize) {
    for _ in 0..count {
        choose(f, "规则类型", key);
        f.frame();
    }
}

fn set_options(f: &mut Fixture, group: &str, full: bool) {
    type_in(f, GROUP, group);
    toggle(f, PLAIN);
    if full {
        switch(f, STOP)
    } else {
        toggle(f, STOP)
    }
    f.frame();
}

fn published(f: &mut Fixture) {
    let request = f
        .shell
        .session
        .as_mut()
        .unwrap()
        .simulate_rule(
            Change::Publish(1),
            &Sample {
                text: "网络摘录".into(),
                html: Some("<b>网络摘录</b>".into()),
                ..Default::default()
            },
        )
        .unwrap();
    f.wait(|s| s.simulation().is_some());
    assert!(f.state().simulation().unwrap().positive);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .publish_rule(request)
        .unwrap();
    f.wait(|s| !s.updating_rules() && s.primed());
    f.frame();
}

#[test]
fn save_only_drafts_require_a_local_library_and_a_choice_before_trial() {
    let mut f = new(768., 324.);
    choose_hook(&mut f, InputKey::Down, 4);
    verify_no_steps(&f);
    assert!(f.exposed("仅适用于本机历史") && disabled(&f, "保存草稿") && disabled(&f, "模拟运行"));
    f.click("取消");
    assert!(!f.exposed(NEW) && f.state().rules().entries.is_empty());
    for (w, h) in [(1244., 627.), (768., 324.), (360., 300.)] {
        let mut f = entered(w, h);
        verify_no_steps(&f);
        assert!(f.exposed("可先存草稿") && disabled(&f, "模拟运行"));
        let d = super::save(&mut f);
        assert!(d.hook == Hook::Save && d.save.is_empty() && d.steps.is_empty());
        f.frame();
        assert!(disabled(&f, TEST) && f.exposed("待补充分组或格式"));
        f.click("编辑草稿 · 整理网页摘录");
        f.frame();
        type_in(&mut f, GROUP, "   ");
        assert!(disabled(&f, "保存草稿") && f.exposed("不能只有空白"));
        type_in(&mut f, GROUP, &"草".repeat(65));
        assert!(disabled(&f, "保存草稿") && disabled(&f, "模拟运行"));
        let name = "组".repeat(64);
        type_in(&mut f, GROUP, &format!("  {name}  "));
        f.frame();
        f.button("模拟运行");
        let d = super::save(&mut f);
        assert_eq!(d.save.group, name);
        assert!(!d.save.plain_text && d.steps.is_empty());
        f.frame();
        f.button(TEST);
    }
}

#[test]
fn editor_to_live_capture_requires_a_second_confirmation_and_saves_no_trial_data() {
    for (w, h) in [(1244., 627.), (768., 324.), (360., 300.)] {
        let mut f = entered(w, h);
        set_options(&mut f, "阅读清单", w >= 1100.);
        f.click("模拟运行");
        f.wait(|s| !s.updating_rules() && !s.is_saving());
        f.frame();
        assert!(disabled(&f, "发布并启用"));
        f.click("运行联测");
        f.wait(|s| s.simulation().is_some());
        f.frame();
        assert!(f.state().simulation().unwrap().positive);
        assert_eq!(f.state().stats(), (0, 0, 0));
        assert!(f.state().groups().is_empty());
        let draft = f.state().rules().record(1).unwrap();
        assert!(!draft.enabled && draft.versions.is_empty());
        f.click("发布并启用");
        f.wait(|s| s.primed() && !s.updating_rules() && !s.is_saving());
        assert!(f.state().group_has_rule("阅读清单"));
        assert!(f.state().groups().is_empty() && f.state().count() == 0);
        f.toggle();
        f.publish("第一条实际资料");
        f.toggle();
        f.wait(|s| !s.is_saving() && s.selected_row().is_some());
        let row = f.state().selected_row().unwrap();
        assert!(!row.favorite && !row.has_html());
        assert_eq!(row.group.as_deref(), Some("阅读清单"));
        assert_eq!(row.inline().unwrap().text, "第一条实际资料");
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().count(), 1);
    }
}

#[test]
fn a_format_only_rule_can_reach_the_lab_but_cannot_publish_from_the_editor() {
    let mut f = entered(1244., 627.);
    toggle(&mut f, PLAIN);
    f.frame();
    f.click("模拟运行");
    f.wait(|s| !s.updating_rules() && !s.is_saving());
    f.frame();
    f.button("运行联测");
    let r = f.state().rules().record(1).unwrap();
    let draft = r.draft.as_ref().unwrap();
    assert!(draft.hook == Hook::Save && draft.save.group.is_empty() && draft.save.plain_text);
    assert!(
        draft.steps.is_empty()
            && !r.enabled
            && r.versions.is_empty()
            && f.state().simulation().is_none()
    );
    assert_eq!(f.state().stats(), (0, 0, 0));
}

#[test]
fn switching_stages_never_widens_target_scope_or_transfers_stop_and_output_options() {
    let mut f = local(768., 324.);
    directory(&mut f);
    f.click("新建规则");
    choose_hook(&mut f, InputKey::Down, 1);
    choose(&mut f, "条件 1 · 字段", InputKey::Up);
    type_in(&mut f, "条件 1 · 值", "Editor.exe");
    choose_hook(&mut f, InputKey::Down, 3);
    assert!(f.exposed("切回粘贴规则") && !f.exposed("条件 1 · 字段"));
    assert!(disabled(&f, "保存草稿") && disabled(&f, "模拟运行"));
    choose_hook(&mut f, InputKey::Up, 3);
    assert!(f.exposed("Editor.exe"));
    let d = super::save(&mut f);
    assert!(d.hook == Hook::Paste && d.conditions.has_target() && d.save.is_empty());
    let mut f = local(1244., 627.);
    directory(&mut f);
    f.click("新建规则");
    switch(&mut f, "命中后停止");
    choose_hook(&mut f, InputKey::Down, 4);
    verify_no_steps(&f);
    set_options(&mut f, "新组", true);
    let d = super::save(&mut f);
    assert!(d.hook == Hook::Save && d.steps.is_empty() && d.stop && d.save.plain_text);
    f.frame();
    f.click("编辑草稿 · 整理网页链接");
    let stale = f.button("保存草稿");
    choose_hook(&mut f, InputKey::Up, 3);
    assert!(!f.exposed(GROUP) && !f.action(stale, Action::Click));
    f.click("添加动作");
    let d = super::save(&mut f);
    assert!(d.hook == Hook::Copy && d.save.is_empty() && !d.stop && d.steps.len() == 1);
}

#[test]
fn choosing_a_real_group_never_copies_its_content_into_the_draft() {
    let mut f = local(768., 324.);
    f.toggle();
    f.publish("private test record");
    f.toggle();
    let entry = f.state().selected.entry().unwrap();
    f.shell
        .session
        .as_mut()
        .unwrap()
        .set_entry_group(entry, Some("阅读清单".into()));
    f.wait(|s| !s.is_saving() && !s.groups().is_empty());
    directory(&mut f);
    f.click(NEW);
    f.click("选择已有分组");
    f.press(f.control(Role::MenuItem, "阅读清单"));
    f.release();
    f.frame();
    assert!(f.exposed("阅读清单") && !f.exposed("private test record"));
    f.click("保存草稿");
    f.wait(|s| !s.is_saving());
    let spec = f.state().rules().record(1).unwrap().draft.as_ref().unwrap();
    assert_eq!(spec.save.group, "阅读清单");
    assert!(
        !serde_json::to_string(spec)
            .unwrap()
            .contains("private test record")
    );
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn save_policy_and_stop_are_read_from_the_exact_published_version() {
    for (w, h) in [(1244., 627.), (768., 324.)] {
        let mut f = entered(w, h);
        set_options(&mut f, "阅读清单", w >= 1100.);
        let d = super::save(&mut f);
        assert_eq!(d.name, TITLE);
        assert!(d.stop && d.save.plain_text && d.steps.is_empty());
        published(&mut f);
        f.click("编辑草稿 · 整理网页摘录");
        type_in(&mut f, GROUP, "摘录归档");
        toggle(&mut f, PLAIN);
        f.click("保存草稿");
        f.wait(|s| !s.is_saving());
        f.frame();
        published(&mut f);
        f.click("查看版本 · 整理网页摘录");
        f.click("查看 v1 详情");
        assert!(f.exposed("阅读清单") && !f.exposed("摘录归档"));
        assert!(f.exposed("只保留纯文本") && !f.exposed("查看冲突示例"));
        f.click("返回版本列表");
        f.click("查看 v2 详情");
        assert!(f.exposed("摘录归档") && !f.exposed("阅读清单"));
        assert!(f.exposed("本规则不限制格式") && f.exposed(STOP));
        assert_eq!(f.state().stats(), (0, 0, 0));
    }
}

#[test]
#[ignore = "export synthetic beforeSave screens to a fresh CLIPLOOM_SAVE_EDITOR_REVIEW directory"]
fn export_save_editor() {
    use crate::offscreen::review::save;
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_SAVE_EDITOR_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("wide", 1244., 627.),
        ("short", 1100., 540.),
        ("compact", 768., 324.),
        ("narrow", 360., 300.),
    ] {
        let mut f = entered(w, h);
        save(&mut f, &dir, &format!("{name}-empty"));
        set_options(&mut f, "阅读清单", w >= 1100.);
        save(&mut f, &dir, &format!("{name}-editor"));
        f.click("保存草稿");
        f.wait(|s| !s.is_saving());
        save(&mut f, &dir, &format!("{name}-list"));
        published(&mut f);
        f.click("查看详情 · 整理网页摘录");
        save(&mut f, &dir, &format!("{name}-published"));
    }
}
