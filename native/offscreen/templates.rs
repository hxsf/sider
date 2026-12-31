//! F24/T23. Drive the management pages with CPUI hit tests, synthetic input
//! and, for local persistence, the in-memory storage worker.
use super::*;

fn manager(w: f32, h: f32, saved: bool) -> Fixture {
    let mut f = if saved {
        Fixture::new_library(w, h)
    } else {
        Fixture::new(w, h)
    };
    f.click(if saved {
        "在本机保留历史"
    } else {
        "开启本次记录"
    });
    f.wait(|s| s.is_saved() == saved && s.primed() && !s.is_saving());
    f.click("偏好设置");
    f.click("管理模板");
    f.button("新建模板");
    f
}

fn type_in(f: &mut Fixture, role: Role, label: &str, text: &str) {
    f.press(f.control(role, label));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('a'));
    f.frame();
    f.ctx.input.text.push_str(text);
    f.frame();
}

fn untouched(f: &Fixture) {
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!(f.state().sent_count, 0);
    assert_eq!(f.state().count(), 0);
    assert_eq!(f.board.0.lock().unwrap().generation, 1);
}

#[test]
fn template_editor_composes_and_trials_are_isolated_from_the_saved_source() {
    for (w, h) in [(768., 324.), (1280., 324.), (360., 300.)] {
        let mut f = manager(w, h, false);
        f.click("新建模板");
        if w < 670. {
            f.click("写法");
            assert!(f.exposed("128 个占位符"));
            f.click("返回编辑");
        }
        type_in(&mut f, Role::TextInput, "模板名称", "问候");
        f.key(InputKey::Enter);
        type_in(&mut f, Role::MultilineTextInput, "模板正文", "{{姓名}}");
        f.ctx.input.preedit.push('早');
        f.key(InputKey::Enter);
        f.ctx.input.preedit.clear();
        f.ctx.input.text.push('早');
        f.key(InputKey::Enter);
        f.ctx
            .input
            .push_shortcut(Shortcut::new(InputKey::Enter).shift());
        f.frame();
        f.ctx.input.text.push_str("{{姓名}}");
        f.frame();
        f.key(InputKey::Enter);
        f.ctx.input.text.push_str("{{日期}}");
        f.frame();
        let stale = f.button("保存模板");
        f.click("试填");
        assert!(!f.action(stale, Action::Click));
        assert!(f.exposed("请填写全部必填字段"));
        type_in(&mut f, Role::TextInput, "姓名 · 必填", "小荷");
        assert!(f.exposed("小荷早"));
        assert!(f.exposed(f.state().session_date()));
        f.key(InputKey::Escape);
        assert!(!f.exposed("小荷"));
        assert!(f.state().templates().current().is_empty());
        f.click("试填");
        f.ctx.input.push_shortcut(Shortcut::command('z'));
        f.frame();
        assert!(!f.exposed("小荷"));
        f.click("结束试填");
        f.click("保存模板");
        f.wait(|s| !s.is_saving() && s.templates().current().len() == 1);
        let d = f.state().templates().current().pop().unwrap();
        assert_eq!(d.name, "问候");
        assert_eq!(d.body, "{{姓名}}早\n{{姓名}}\n{{日期}}");
        assert_eq!(d.revision, 1);
        assert!(!f.state().is_saved() && f.exposed("仅本次有效"));
        f.click("删除模板 · 问候");
        let confirm = f.button("确认删除");
        f.key(InputKey::Escape);
        assert!(!f.action(confirm, Action::Click));
        assert!(f.state().templates().latest(d.id).is_some());
        f.click("删除模板 · 问候");
        f.click("确认删除");
        assert!(f.state().templates().latest(d.id).is_none());
        untouched(&f);
    }
}

#[test]
fn copy_and_rename_publish_new_revisions_only_after_local_acknowledgement() {
    let mut f = manager(768., 324., true);
    f.click("复制预设 · Markdown 链接");
    type_in(&mut f, Role::TextInput, "模板名称", "文档");
    f.click("试填");
    type_in(
        &mut f,
        Role::TextInput,
        "示例内容",
        "https://example.org/guide",
    );
    type_in(&mut f, Role::TextInput, "标题 · 必填", "初稿");
    assert!(f.exposed("[初稿](https://example.org/guide)"));
    f.click("结束试填");
    f.click("保存模板");
    // Only pump consumes the reply. No worker timing can make the following
    // assertions pass by chance, even when SQLite already committed.
    assert!(f.state().is_saving() && f.state().templates().current().is_empty());
    assert!(f.exposed("正在保存模板到本机") && !f.exposed("模板已保存到本机"));
    f.wait(|s| !s.is_saving() && s.templates().current().len() == 1);
    assert!(f.exposed("模板已保存到本机"));
    let original = f.state().templates().current().pop().unwrap();
    assert_eq!(original.body, "[{{标题|md}}]({{内容|url}})");
    f.click("复制模板 · 文档");
    assert!(f.exposed("文档 副本"));
    type_in(&mut f, Role::TextInput, "模板名称", "文档");
    f.click("保存模板");
    f.frame();
    assert!(f.exposed("已有同名模板"));
    assert_eq!(f.state().templates().current().len(), 1);
    f.click("取消");
    f.click("修改模板 · 文档");
    type_in(&mut f, Role::MultilineTextInput, "模板正文", "{{未闭合");
    f.click("保存模板");
    f.frame();
    assert!(f.exposed("检查双花括号"));
    type_in(
        &mut f,
        Role::MultilineTextInput,
        "模板正文",
        "资料 {{内容}}",
    );
    f.click("保存模板");
    f.wait(|s| !s.is_saving() && s.templates().get(original.id, 2).is_some());
    let saved = f.state().templates();
    assert_eq!(saved.latest(original.id).unwrap().body, "资料 {{内容}}");
    assert!(saved.get(original.id, 1).as_ref() == Some(&original));
    f.click("删除模板 · 文档");
    f.click("确认删除");
    assert!(f.state().is_saving() && f.state().templates().latest(original.id).is_some());
    assert!(!f.exposed("已删除模板"));
    f.wait(|s| !s.is_saving() && s.templates().current().is_empty());
    assert!(f.state().templates().get(original.id, 1).is_none());
    assert!(f.exposed("已删除模板"));
    untouched(&f);
}

#[test]
fn queued_escape_wins_over_confirmation_of_a_template_deletion() {
    let mut f = manager(768., 324., false);
    f.click("复制预设 · Markdown 链接");
    f.click("保存模板");
    let id = f.state().templates().current().pop().unwrap().id;
    f.click("删除模板 · Markdown 链接 副本");
    assert!(f.action(f.button("确认删除"), Action::Focus));
    f.frame();
    f.ctx.input.push_shortcut(Shortcut::new(InputKey::Escape));
    f.key(InputKey::Enter);
    assert!(f.state().templates().latest(id).is_some());
    f.button("新建模板");
    f.click("删除模板 · Markdown 链接 副本");
    f.press(f.button("确认删除"));
    f.ctx.input.push_shortcut(Shortcut::new(InputKey::Escape));
    f.release();
    assert!(f.state().templates().latest(id).is_some());
    f.button("新建模板");
    untouched(&f);
}

#[test]
fn hiding_an_unfinished_trial_expires_field_history_and_never_saves_it() {
    let mut f = manager(768., 324., false);
    f.click("复制预设 · Markdown 链接");
    f.click("试填");
    type_in(&mut f, Role::TextInput, "标题 · 必填", "仅供本轮试填");
    assert!(f.exposed("仅供本轮试填"));
    f.toggle();
    f.toggle();
    assert!(!f.exposed("仅供本轮试填"));
    f.click("偏好设置");
    f.click("管理模板");
    f.click("复制预设 · Markdown 链接");
    f.click("试填");
    f.press(f.control(Role::TextInput, "标题 · 必填"));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('z'));
    f.frame();
    assert!(!f.exposed("仅供本轮试填"));
    assert!(f.state().templates().current().is_empty());
    untouched(&f);
}

#[test]
#[ignore = "exports synthetic PNGs to a new CLIPLOOM_TEMPLATES_REVIEW directory"]
fn export_template_manager() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_TEMPLATES_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (size, w, h) in [
        ("compact", 768., 324.),
        ("wide", 1280., 324.),
        ("narrow", 360., 300.),
    ] {
        let mut f = manager(w, h, true);
        f.click("新建模板");
        type_in(&mut f, Role::TextInput, "模板名称", "行程提醒");
        type_in(
            &mut f,
            Role::MultilineTextInput,
            "模板正文",
            "{{姓名}}，请在 {{日期}} 前确认行程。\n抵达{{目的地=杭州}}后请联系我。",
        );
        save(&mut f, &dir, &format!("{size}-editor"));
        f.click("试填");
        type_in(&mut f, Role::TextInput, "姓名 · 必填", "小荷");
        save(&mut f, &dir, &format!("{size}-trial"));
        f.click("结束试填");
        f.click("保存模板");
        f.wait(|s| !s.is_saving() && s.templates().current().len() == 1);
        save(&mut f, &dir, &format!("{size}-index"));
        f.click("删除模板 · 行程提醒");
        save(&mut f, &dir, &format!("{size}-delete"));
        untouched(&f);
    }
}

#[test]
fn enabling_storage_before_recording_requires_confirming_loss_of_temporary_templates() {
    use cliploom::template::catalog::Change;
    let mut f = Fixture::new_library(768., 324.);
    f.click("偏好设置");
    f.shell
        .session
        .as_mut()
        .unwrap()
        .change_template(Change::Create {
            name: "临时资料".into(),
            body: "{{内容}}".into(),
        })
        .unwrap();
    f.key(InputKey::Escape);
    assert_eq!(f.state().screen, Screen::Start);
    f.click("在本机保留历史");
    assert!(f.exposed("1 个临时模板"));
    f.key(InputKey::Escape);
    assert_eq!(f.state().templates().current().len(), 1);
    f.click("在本机保留历史");
    f.click("确认开启本机历史");
    f.wait(|s| s.is_saved() && s.primed());
    assert!(f.state().templates().current().is_empty());
    assert_eq!(f.state().stats(), (0, 0, 0));
}
