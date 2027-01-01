//! T17 and T21. Classification can only suggest actions. No transformation
//! or write happens without a separate command.
use super::*;

const GUIDE_URL: &str = "https://example.com/guide?id=42&utm_source=sample#install";
const MARKDOWN: &str = "[Draft](https://example.com/guide?id=42&utm_source=sample#install)";

fn plain(w: f32, h: f32, text: &str) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.toggle();
    {
        let mut b = f.board.0.lock().unwrap();
        b.generation += 1;
        b.own = false;
        b.data = Payload::plain(text);
    }
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == 1);
    f.toggle();
    f
}

fn applied(w: f32, h: f32) -> Fixture {
    let mut f = plain(w, h, GUIDE_URL);
    f.click("动作");
    f.click("套用模板");
    f.press(f.control(Role::TextInput, "标题"));
    f.release();
    f.ctx.input.text.push_str("Draft");
    f.frame();
    f.wait(|s| s.output_text() == Some(MARKDOWN));
    f.click("继续处理");
    f.wait(|s| !s.trying_template() && s.output_text() == Some(MARKDOWN));
    f.frame();
    f
}

#[test]
fn t17_link_template_has_text_actions_and_restores_the_exact_manual_output() {
    for (w, h) in [
        (1146., 586.),
        (880., 400.),
        (768., 324.),
        (360., 360.),
        (360., 300.),
    ] {
        let mut f = applied(w, h);
        assert!(!f.exposed("JSON 动作"));
        if w >= 880. {
            assert!(f.exposed("文本动作"));
        }
        let compact = (640.0..880.0).contains(&w);
        if compact {
            visible(&f, Step::RemoveEmpty.title());
            visible(&f, Step::JoinLines.title());
        } else {
            visible(&f, "更多文字动作");
            assert!(!f.exposed("删除空行"));
        }
        f.click("跳过处理");
        wait_preview(&mut f);
        assert_eq!(f.state().output_text(), Some(GUIDE_URL));
        f.click("恢复处理");
        wait_preview(&mut f);
        assert_eq!(f.state().output_text(), Some(MARKDOWN));
        assert!(!f.exposed("JSON 动作"));
        if !compact {
            f.click("更多文字动作");
        }
        assert!(f.exposed("修剪首尾"));
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn t21_bracketed_notes_are_not_code_but_can_still_be_checked() {
    for (w, h) in [(1146., 586.), (768., 324.)] {
        for input in [MARKDOWN, "[待办] 查收", "[Draft]"] {
            let mut f = plain(w, h, input);
            f.key(InputKey::Space);
            assert!(f.exposed("纯文本预览"));
            assert!(!f.exposed("可以排版 JSON") && !f.exposed("JSON 排版"));
            f.ctx.input.push_shortcut(Shortcut::command('k'));
            f.frame();
            f.press(f.control(Role::TextInput, "搜索动作"));
            f.release();
            f.ctx.input.text.push_str("JSON");
            f.frame();
            step(&mut f, Step::PrettyJson);
            assert!(f.exposed("JSON 第 1 行第 2 列") && f.state().output_text().is_none());
            f.key(InputKey::Enter);
            assert_eq!(f.state().stats(), (1, 0, 0));
        }
    }
}

#[test]
fn t21_numbered_notes_remain_text_across_the_excerpt_boundary() {
    for input in [
        "[1] 说明 [2]".to_owned(),
        format!("[1] {}", "说明".repeat(256)),
    ] {
        let mut f = plain(1146., 586., &input);
        f.key(InputKey::Space);
        assert!(f.exposed("纯文本预览") && !f.exposed("可以排版 JSON"));
        f.click("动作");
        assert!(f.exposed("文本动作") && !f.exposed("JSON 动作"));
        assert_eq!(f.state().output_text(), Some(input.as_str()));
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn t21_nested_arrays_keep_the_json_action_and_invalid_values_report_the_position() {
    for (w, h) in [(1146., 586.), (768., 324.), (360., 360.)] {
        let source = " \t\r\n[ [ \"x\", \"[示例](url)\", 9007199254740993 ] ] \n";
        let mut f = plain(w, h, source);
        f.key(InputKey::Space);
        assert!(f.exposed("代码预览"));
        step(&mut f, Step::PrettyJson);
        assert!(f.state().preview().unwrap().checked_json().is_some());
        assert!(
            f.state()
                .output_text()
                .unwrap()
                .contains("9007199254740993")
        );
        assert_eq!(f.state().stats(), (1, 0, 0));
        let mut f = plain(w, h, "[1,\r\n  ]");
        f.key(InputKey::Space);
        step(&mut f, Step::PrettyJson);
        assert!(f.exposed("JSON 第 2 行第 3 列"));
        assert!(f.state().output_text().is_none());
        f.key(InputKey::Enter);
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn t21_a_template_can_produce_a_real_json_array() {
    use cliploom::template::catalog::Change;
    let mut f = plain(1146., 586., "x");
    let s = f.shell.session.as_mut().unwrap();
    s.show_settings();
    s.change_template(Change::Create {
        name: "JSON 数组".into(),
        body: r#"[ "{{内容}}" ]"#.into(),
    })
    .unwrap();
    f.wait(|s| !s.updating_templates() && s.primed());
    let template = f.state().templates().current()[0].clone();
    f.shell
        .session
        .as_mut()
        .unwrap()
        .open(Invocation::default());
    f.frame();
    f.click("动作");
    wait_preview(&mut f);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .try_template(template.id, template.revision, &[])
        .unwrap();
    wait_preview(&mut f);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .confirm_template()
        .unwrap();
    f.frame();
    assert!(f.exposed("JSON 动作"));
    visible(&f, "JSON 排版");
    step(&mut f, Step::CompactJson);
    assert_eq!(f.state().output_text(), Some(r#"["x"]"#));
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
#[ignore = "exports the synthetic T17 and T21 comparison to CLIPLOOM_SYNTAX_REVIEW"]
fn export_syntax() {
    use crate::offscreen::review::save;
    let path = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_SYNTAX_REVIEW").unwrap());
    std::fs::create_dir(&path).unwrap();
    for (name, w, h) in [
        ("wide", 1146., 586.),
        ("short", 880., 400.),
        ("compact", 768., 324.),
        ("narrow", 360., 360.),
        ("small", 360., 300.),
    ] {
        save(&mut applied(w, h), &path, name);
    }
    let mut f = plain(1146., 586., MARKDOWN);
    f.key(InputKey::Space);
    save(&mut f, &path, "original");
    let mut array = plain(1146., 586., r#"[["示例"], 9007199254740993]"#);
    array.click("动作");
    wait_preview(&mut array);
    save(&mut array, &path, "json");
}
