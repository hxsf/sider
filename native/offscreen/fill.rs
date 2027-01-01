//! The panel, transformation worker and temporary SQLCipher library use
//! synthetic values. No native clipboard or host permissions are involved.
use super::*;

const SOURCE: &str = "https://example.com/guide?id=42&utm_source=sample#install";
const CLEAN: &str = "https://example.com/guide?id=42#install";

fn ready(width: f32, height: f32) -> Fixture {
    let mut f = Fixture::new_library(width, height);
    f.click("在本机保留历史");
    f.wait(|s| s.is_saved() && s.primed() && !s.is_saving());
    f.toggle();
    f.publish(SOURCE);
    f.toggle();
    f.wait(|s| s.selected_row().is_some());
    f.key(InputKey::Space);
    f
}

fn type_value(f: &mut Fixture, name: &str, value: &str) {
    f.press(f.control(Role::TextInput, name));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('a'));
    f.frame();
    f.ctx.input.text.push_str(value);
    f.frame();
}

fn switch(f: &mut Fixture, direction: InputKey) {
    let select = f.control(Role::ComboBox, "选择模板");
    assert!(f.action(select, Action::Focus));
    f.frame();
    f.key(direction);
}

fn blocked(f: &Fixture) -> bool {
    f.ctx
        .accessibility()
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Button && n.label() == Some("继续处理") && n.is_disabled())
}

#[test]
fn a_template_uses_the_processed_input_and_cancel_removes_only_the_unconfirmed_step() {
    for (w, h) in [(768., 324.), (360., 360.)] {
        let mut f = ready(w, h);
        f.click("清理跟踪参数");
        f.wait(|s| s.output_text() == Some(CLEAN));
        f.click("套用模板");
        assert!(blocked(&f));
        type_value(&mut f, "标题", "   ");
        f.wait(|s| s.preview().is_some_and(|p| !p.pending));
        assert!(blocked(&f));
        type_value(&mut f, "标题", "设备安装指南");
        f.wait(|s| {
            s.output_text() == Some("[设备安装指南](https://example.com/guide?id=42#install)")
        });
        assert!(f.state().trying_template() && !f.state().can_save_copy());
        let stale = f.button("继续处理");
        f.click("取消");
        f.wait(|s| !s.trying_template() && s.output_text() == Some(CLEAN));
        assert!(!f.action(stale, Action::Click) && !f.exposed("设备安装指南"));
        f.click("套用模板");
        f.ctx.input.push_shortcut(Shortcut::command('z'));
        f.frame();
        assert!(blocked(&f) && !f.exposed("设备安装指南"));
        type_value(&mut f, "标题", "{{日期}}");
        f.wait(|s| s.output_text() == Some("[{{日期}}](https://example.com/guide?id=42#install)"));
        f.click("继续处理");
        f.wait(|s| !s.trying_template() && s.preview().is_some_and(|p| p.ready()));
        assert!(
            f.state().output_text() == Some("[{{日期}}](https://example.com/guide?id=42#install)")
        );
        assert!(!f.state().can_save_copy());
        assert!(f.state().selected_row().unwrap().inline().unwrap().text == SOURCE);
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().count(), 1);
        assert_eq!(f.board.0.lock().unwrap().generation, 2);
        f.key(InputKey::Escape);
        assert!(!f.exposed("{{日期}}"));
    }
}

#[test]
fn switching_templates_forgets_values_and_explicit_empty_overrides_a_default() {
    let mut f = ready(768., 324.);
    f.click("套用模板");
    type_value(&mut f, "标题", "only this form");
    f.wait(|s| {
        s.output_text()
            .is_some_and(|text| text.starts_with("[only this form]"))
    });
    switch(&mut f, InputKey::Down);
    f.wait(|s| {
        s.output_text()
            .is_some_and(|text| text.contains(" · 摘录\n"))
    });
    assert!(!f.exposed("only this form"));
    f.click("主题 · 留空");
    f.wait(|s| s.output_text().is_some_and(|text| text.contains(" · \n")));
    f.click("主题 · 恢复默认");
    f.wait(|s| {
        s.output_text()
            .is_some_and(|text| text.contains(" · 摘录\n"))
    });
    switch(&mut f, InputKey::Down);
    f.control(Role::TextInput, "备注");
    type_value(&mut f, "任务", "待处理");
    f.wait(|s| {
        s.output_text()
            .is_some_and(|text| text.starts_with("- [ ] 待处理\n"))
    });
    switch(&mut f, InputKey::Up);
    switch(&mut f, InputKey::Up);
    f.ctx.input.push_shortcut(Shortcut::command('z'));
    f.frame();
    assert!(blocked(&f) && !f.exposed("only this form") && !f.exposed("待处理"));
    f.key(InputKey::Escape);
    f.wait(|s| !s.trying_template() && s.output_text() == Some(SOURCE));
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn narrow_form_keeps_both_fields_reachable_and_escape_closes_the_picker_first() {
    let mut f = ready(360., 360.);
    f.click("套用模板");
    f.press(f.control(Role::ComboBox, "选择模板"));
    f.release();
    f.key(InputKey::Escape);
    assert!(f.state().trying_template());
    switch(&mut f, InputKey::Down);
    switch(&mut f, InputKey::Down);
    type_value(&mut f, "任务", "归档");
    type_value(&mut f, "备注", "仅本次");
    f.wait(|s| s.output_text() == Some("- [ ] 归档\n  仅本次"));
    f.click("取消");
    f.wait(|s| !s.trying_template() && s.output_text() == Some(SOURCE));
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn same_pass_typing_retires_the_old_apply_button() {
    let mut f = ready(768., 324.);
    f.click("套用模板");
    type_value(&mut f, "标题", "A");
    f.wait(|s| s.output_text().is_some_and(|v| v.starts_with("[A]")));
    let apply = f.button("继续处理");
    f.ctx.input.text.push('B');
    assert!(f.action(apply, Action::Click));
    f.frame();
    assert!(f.state().trying_template());
    f.wait(|s| s.output_text().is_some_and(|v| v.starts_with("[AB]")));
    assert!(!f.action(apply, Action::Click));
    f.ctx.input.preedit.push_str("候选");
    f.key(InputKey::Enter);
    f.ctx.input.preedit.clear();
    f.ctx.input.text.push('词');
    f.key(InputKey::Enter);
    f.wait(|s| s.output_text().is_some_and(|v| v.starts_with("[AB词]")));
    assert!(f.state().trying_template());
    f.toggle();
    f.toggle();
    assert!(f.state().preview().is_none() && !f.exposed("AB词"));
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn a_saved_definition_asks_once_and_editing_its_result_does_not_grant_storage() {
    use cliploom::template::catalog::Change;

    let mut f = ready(768., 324.);
    let body = "{{姓名}} / {{姓名}} · {{日期}}";
    let s = f.shell.session.as_mut().unwrap();
    s.show_settings();
    s.change_template(Change::Create {
        name: "重复字段".into(),
        body: body.into(),
    })
    .unwrap();
    f.wait(|s| !s.is_saving() && s.templates().current().len() == 1);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .open(Invocation::default());
    f.wait(|s| s.selected_row().is_some());
    f.key(InputKey::Space);
    f.click("套用模板");
    for _ in 0..3 {
        switch(&mut f, InputKey::Down);
    }
    assert_eq!(
        f.ctx
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::TextInput && n.label() == Some("姓名"))
            .count(),
        1
    );
    type_value(&mut f, "姓名", "甲");
    f.wait(|s| s.output_text().is_some_and(|v| v.starts_with("甲 / 甲 · ")));
    f.click("继续处理");
    assert!(!f.state().can_save_copy());
    f.click("编辑副本");
    f.ctx.input.text.push_str("edited");
    f.frame();
    f.click("预览副本");
    f.wait(|s| s.is_draft() && s.output_text().is_some_and(|v| v.ends_with("edited")));
    assert!(!f.state().can_save_copy());
    assert!(f.state().templates().current()[0].body == body);
    assert_eq!(f.state().count(), 1);
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
#[ignore = "render synthetic template forms into a fresh CLIPLOOM_FILL_REVIEW directory"]
fn export_fill_ui() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_FILL_REVIEW").expect("set a fresh review directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (name, width, height) in [
        ("wide", 1000., 460.),
        ("compact", 768., 324.),
        ("narrow", 360., 360.),
    ] {
        let mut f = ready(width, height);
        let save_page = |f: &mut Fixture, page: &str| save(f, &dir, &format!("{name}-{page}"));
        f.click("清理跟踪参数");
        f.wait(|s| s.output_text() == Some(CLEAN));
        f.click("套用模板");
        f.wait(|s| s.preview().is_some_and(|p| !p.pending));
        save_page(&mut f, "required");
        switch(&mut f, InputKey::Down);
        f.wait(|s| s.output_text().is_some_and(|v| v.contains("摘录")));
        save_page(&mut f, "default");
        switch(&mut f, InputKey::Down);
        type_value(&mut f, "任务", "整理设备清单");
        f.wait(|s| s.output_text().is_some_and(|v| v.contains("整理设备清单")));
        save_page(&mut f, "optional");
        switch(&mut f, InputKey::Up);
        switch(&mut f, InputKey::Up);
        type_value(&mut f, "标题", "设备安装指南");
        f.wait(|s| {
            s.output_text()
                .is_some_and(|v| v.starts_with("[设备安装指南]"))
        });
        save_page(&mut f, "link");
        f.click("继续处理");
        f.wait(|s| !s.trying_template() && s.preview().is_some_and(|p| p.ready()));
        save_page(&mut f, "result");
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn an_oversize_edit_retires_the_previous_template_result_in_the_session() {
    let mut f = ready(768., 324.);
    f.click("套用模板");
    type_value(&mut f, "标题", "previous");
    f.wait(|s| s.trying_template() && s.preview().is_some_and(|p| p.ready()));
    let old = f.state().selected.ready().unwrap();
    type_value(&mut f, "标题", &"长".repeat(1400));
    assert!(!f.state().trying_template());
    let s = f.shell.session.as_mut().unwrap();
    assert!(s.confirm_template().is_err());
    assert!(s.submit(cliploom::engine::Intent::Copy, old).is_err());
    assert_eq!(s.stats(), (1, 0, 0));
    type_value(&mut f, "标题", "corrected");
    f.wait(|s| {
        s.trying_template()
            && s.output_text()
                .is_some_and(|v| v.starts_with("[corrected]"))
    });
}

const TITLE: &str = "设备安装指南";
const APPLIED: &str = "[设备安装指南](https://example.com/guide?id=42#install)";

fn with_target(width: f32, height: f32, automatic: bool) -> Fixture {
    let mut f = super::actions::targeted(width, height, SOURCE, automatic);
    if !automatic {
        f.click("清理跟踪参数");
    }
    f.wait(|s| s.output_text() == Some(CLEAN));
    f.click(if automatic && width >= 880. && height >= 400. {
        "套用 Markdown 链接模板"
    } else {
        "套用模板"
    });
    assert!(blocked(&f));
    type_value(&mut f, "标题", TITLE);
    f.wait(|s| s.output_text() == Some(APPLIED));
    f.frame();
    f
}

#[test]
fn u03_u29_spoken_commands_follow_the_visible_form_without_copying_on_tab() {
    for (w, h, automatic) in [
        (1044., 556., false),
        (1044., 556., true),
        (768., 324., true),
        (360., 300., true),
    ] {
        let mut f = with_target(w, h, automatic);
        let title = f.control(Role::TextInput, "标题");
        let tree = f.ctx.accessibility();
        assert_eq!(tree.focus, title);
        let field = &tree.nodes.iter().find(|(id, _)| *id == title).unwrap().1;
        assert_eq!(field.description(), Some("链接标题，必填"));
        assert_eq!(f.exposed("规则带入 1 步"), automatic);
        for name in ["取消", "继续处理", "复制到剪贴板", "粘贴至 Obsidian"] {
            f.key(InputKey::Tab);
            let tree = f.ctx.accessibility();
            let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
            assert_eq!(focused.1.label(), Some(name), "tab focus on {w} x {h}");
            if name == "继续处理" {
                assert!(
                    focused
                        .1
                        .description()
                        .is_some_and(|d| d.contains("不复制或粘贴"))
                );
            }
            if name == "复制到剪贴板" {
                assert!(
                    focused
                        .1
                        .description()
                        .is_some_and(|d| d.contains("纯文本"))
                );
            }
            assert!(f.state().trying_template() && !f.state().busy());
            assert_eq!(f.state().stats(), (1, 0, 0));
            assert_eq!(f.state().send_attempt_count, 0);
        }
    }
}

#[test]
fn only_explicit_copy_outputs_the_reviewed_template_even_when_a_target_is_available() {
    for (w, h) in [(1044., 556.), (768., 324.), (360., 300.)] {
        let mut f = with_target(w, h, false);
        f.key(InputKey::Enter);
        assert!(f.state().trying_template() && !f.state().busy());
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.click("复制到剪贴板");
        f.wait(|s| !s.visible && !s.busy());
        assert_eq!(f.state().stats(), (1, 1, 0));
        assert_eq!(f.state().verified_writes(), 1);
        assert_eq!(f.state().sent_count, 0);
        assert_eq!(f.state().count(), 1);
        let board = f.board.0.lock().unwrap();
        assert_eq!(board.data.text, APPLIED);
        assert!(board.data.html.is_none());
    }
}

#[test]
fn template_paste_requires_a_fresh_button_and_can_be_cancelled_before_release() {
    for (w, h) in [(1044., 556.), (768., 324.), (360., 360.)] {
        let mut f = with_target(w, h, true);
        let paste = f.button("粘贴至 Obsidian");
        let copy = f.button("复制到剪贴板");
        f.ctx.input.text.push('新');
        assert!(f.action(paste, Action::Click));
        f.frame();
        f.wait(|s| {
            s.output_text()
                .is_some_and(|text| text.starts_with("[设备安装指南新]"))
        });
        assert!(f.state().trying_template() && !f.state().busy());
        assert!(!f.action(copy, Action::Click) && !f.action(paste, Action::Click));
        f.board.0.lock().unwrap().held = true;
        f.click("粘贴至 Obsidian");
        assert!(!f.state().trying_template() && f.state().busy());
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.key(InputKey::Escape);
        assert!(!f.state().busy() && !f.state().target_available());
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().sent_count, 0);
        assert_eq!(f.board.0.lock().unwrap().data.text, SOURCE);
    }
}

#[test]
#[ignore = "export U03/U29 windows to a fresh CLIPLOOM_TEMPLATE_ARTBOOK_REVIEW directory"]
fn export_fill_artbook() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_TEMPLATE_ARTBOOK_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (label, w, h, automatic) in [
        ("u03", 1044., 556., false),
        ("u29", 1044., 556., true),
        ("medium", 768., 324., false),
        ("narrow", 360., 300., false),
    ] {
        let mut f = with_target(w, h, automatic);
        super::review::save(&mut f, &dir, label);
        assert!(f.state().trying_template() && !f.state().busy());
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.click("继续处理");
        assert!(!f.state().trying_template() && !f.state().busy());
        assert_eq!(f.state().output_text(), Some(APPLIED));
    }
}
