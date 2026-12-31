//! The real panel and workers with synthetic history and a private Board.
//! No window, OS clipboard, or system input is involved.
use super::*;
use cliploom::transform::Action as Step;

const LINK: &str = "https://example.com/guide?id=42&utm_source=mail&lang=zh&utm_source=docs#intro";
const CLEAN: &str = "https://example.com/guide?id=42&lang=zh#intro";
const KEEP: &str = "https://example.com/guide?id=42&lang=zh&utm_source=docs#intro";
const JSON: &str = r#"{"name":"Cliploom","event":9007199254740993,"tags":["work","draft"]}"#;

fn cards(w: f32, h: f32, text: &str, target: bool) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    if target {
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
    }
    f.toggle();
    f.publish(text);
    f.toggle();
    assert_eq!(f.state().target_available(), target);
    f
}

fn saved(w: f32, h: f32) -> Fixture {
    let mut f = Fixture::new_library(w, h);
    f.click("在本机保留历史");
    f.wait(|s| s.is_saved() && !s.is_saving() && s.primed());
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(Session::primed);
    f.toggle();
    for value in [JSON, "项目交接\n周二汇总", LINK] {
        f.publish(value);
    }
    f.toggle();
    f.wait(|s| !s.is_saving() && s.target_available() && s.matching().len() == 3);
    f
}

fn visible(f: &Fixture, label: &str) {
    let id = f.button(label);
    let tree = f.ctx.accessibility();
    let bounds = tree
        .nodes
        .iter()
        .find(|(index, _)| *index == id)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    let image = f.surface.snapshot();
    assert!(
        bounds.x0 >= 0.
            && bounds.x1 <= image.width as f64
            && bounds.y0 >= 0.
            && bounds.y1 <= image.height as f64
            && bounds.width() >= 24.
            && bounds.height() >= 24.,
        "{label} clipped on {}×{}: {bounds:?}",
        image.width,
        image.height
    );
}

#[test]
fn saved_history_with_a_long_paste_target_still_fits_the_panel() {
    for (w, h) in [(360., 300.), (768., 324.), (1000., 460.), (1280., 324.)] {
        let mut f = saved(w, h);
        for label in [
            "手动录入",
            "动作",
            "复制纯文本",
            "以纯文本粘贴到 合成验收接收端长名称测试",
        ] {
            visible(&f, label);
        }
        f.click("动作");
        step(&mut f, Step::CleanLink);
        for label in [
            "编辑副本",
            "另存到历史",
            "跳过处理",
            "复制结果",
            "将处理结果粘贴到 合成验收接收端长名称测试",
        ] {
            visible(&f, label);
        }
        f.key(InputKey::Escape);
        assert_eq!(f.state().screen, Screen::Cards);
        assert_eq!(f.state().stats(), (3, 0, 0));
    }
}

fn wait_preview(f: &mut Fixture) {
    f.wait(|s| s.preview().is_some_and(|p| !p.pending));
}

fn step(f: &mut Fixture, step: Step) {
    let key = f.state().selected.ready().unwrap();
    f.click(step.title());
    wait_preview(f);
    assert_ne!(f.state().selected.ready(), Some(key));
    assert_eq!(f.state().preview().unwrap().steps.last(), Some(&step));
}

fn keep_duplicate(f: &mut Fixture) {
    let id = f.control(Role::CheckBox, "保留参数 4 · utm_source=docs");
    f.press(id);
    f.release();
    wait_preview(f);
    assert_eq!(f.state().output_text(), Some(KEEP));
}

#[test]
fn explicit_link_selection_binds_the_output_but_does_not_overwrite_history() {
    for (w, h) in [(1000., 460.), (768., 324.), (360., 360.)] {
        let mut f = cards(w, h, LINK, false);
        f.key(InputKey::Space);
        assert_eq!(f.state().output_text(), Some(LINK));
        assert!(f.state().preview().unwrap().steps.is_empty());
        let source = f.button("复制纯文本");
        step(&mut f, Step::CleanLink);
        assert_eq!(f.state().output_text(), Some(CLEAN));
        assert!(!f.action(source, Action::Click));
        let old = f.button("复制结果");
        keep_duplicate(&mut f);
        assert!(!f.action(old, Action::Click));
        assert_eq!(f.state().selected_row().unwrap().data.text, LINK);
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.click("复制结果");
        f.wait(|s| !s.visible && !s.busy());
        assert_eq!(f.board.0.lock().unwrap().data.text, KEEP);
        assert_eq!(f.state().verified_writes(), 1);
        assert_eq!(f.state().sent_count, 0);
        f.toggle();
        assert!(f.state().preview().is_none());
        assert_eq!(f.state().selected_row().unwrap().data.text, LINK);
    }
}

#[test]
fn json_round_trip_undo_bypass_and_reset_are_never_confirmations() {
    for (w, h) in [(1000., 460.), (768., 324.)] {
        let mut f = cards(w, h, JSON, true);
        f.ctx.input.push_shortcut(Shortcut::command('k'));
        f.frame();
        assert!(f.state().preview().unwrap().steps.is_empty());
        step(&mut f, Step::PrettyJson);
        let pretty = f.state().output_text().unwrap().to_string();
        assert!(pretty.contains("9007199254740993") && pretty.contains('\n'));
        step(&mut f, Step::CompactJson);
        assert_eq!(f.state().output_text(), Some(JSON));
        f.click("撤销一步");
        wait_preview(&mut f);
        assert_eq!(f.state().output_text(), Some(pretty.as_str()));
        let old = f.button("复制结果");
        assert!(f.action(old, Action::Focus));
        f.frame();
        f.ctx
            .input
            .push_shortcut(Shortcut::new(InputKey::Enter).shift());
        f.frame();
        assert!(f.state().preview().unwrap().bypass);
        assert_eq!(f.state().output_text(), Some(JSON));
        assert!(!f.action(old, Action::Click));
        f.click("恢复处理");
        wait_preview(&mut f);
        assert_eq!(f.state().output_text(), Some(pretty.as_str()));
        f.click("清空步骤");
        assert_eq!(f.state().output_text(), Some(JSON));
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Cards);
        assert!(f.state().preview().is_none());
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert!(!f.state().busy());
    }
}

#[test]
fn shortcuts_leave_search_composition_and_modified_enter_isolated() {
    let mut f = cards(768., 324., "source", true);
    f.ctx.input.push_shortcut(Shortcut::command('f'));
    f.frame();
    f.ctx.input.push_shortcut(Shortcut::command('k'));
    f.frame();
    assert_eq!(f.state().screen, Screen::Cards);
    assert_eq!(
        f.ctx.accessibility().focus,
        f.control(Role::TextInput, "搜索文字或来源")
    );
    f.key(InputKey::Enter);
    assert!(!f.state().busy() && f.state().selected.ready().is_some());
    f.key(InputKey::Space);
    assert_eq!(f.state().screen, Screen::Preview);
    f.ctx.input.push_shortcut(Shortcut::command('k'));
    f.frame();
    step(&mut f, Step::Upper);
    let before = f.state().selected.ready().unwrap();
    let shifted = Shortcut::new(InputKey::Enter).shift();
    f.ctx.input.preedit.push_str("候选");
    f.ctx.input.push_shortcut(shifted);
    f.frame();
    f.ctx.input.preedit.clear();
    f.ctx.input.push_shortcut(shifted);
    f.frame();
    f.ctx.input.push_shortcut(shifted);
    f.key(InputKey::Enter);
    assert_eq!(f.state().selected.ready(), Some(before));
    assert_eq!(f.state().output_text(), Some("SOURCE"));
    assert!(!f.state().busy());
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn errors_block_buttons_and_enter_until_explicit_recovery() {
    let mut f = cards(768., 324., "{ broken }", true);
    f.key(InputKey::Space);
    step(&mut f, Step::PrettyJson);
    assert!(f.exposed("JSON 第") && f.state().output_text().is_none());
    assert!(f.exposed("上一步内容"));
    assert!(!f.ctx.accessibility().nodes.iter().any(|(_, node)| {
        node.role() == Role::Button
            && !node.is_disabled()
            && node
                .label()
                .is_some_and(|l| l.contains("粘贴") || l.contains("复制"))
    }));
    f.key(InputKey::Enter);
    assert!(!f.state().busy());
    f.click("撤销一步");
    assert_eq!(f.state().output_text(), Some("{ broken }"));
    step(&mut f, Step::Upper);
    assert_eq!(f.state().output_text(), Some("{ BROKEN }"));
    f.key(InputKey::Escape);
    assert!(f.state().preview().is_none());
    assert_eq!(f.state().stats(), (1, 0, 0));

    let mut empty = cards(768., 324., " \t \n", true);
    empty.click("动作");
    step(&mut empty, Step::Trim);
    assert!(empty.exposed("处理结果为空"));
    assert!(empty.state().output_text().is_none());
    empty.key(InputKey::Enter);
    assert!(!empty.state().busy());
    assert_eq!(empty.state().stats(), (1, 0, 0));
}

#[test]
fn enter_from_before_the_first_result_frame_cannot_approve_it() {
    let mut f = cards(768., 324., "first", true);
    f.click("动作");
    step(&mut f, Step::Upper);
    let old_copy = f.button("复制结果");
    f.board.0.lock().unwrap().held = true;
    // Resolve the real worker job without drawing its result. Dispatch the
    // Enter collected while that job was pending in the first result frame.
    let s = f.shell.session.as_mut().unwrap();
    s.apply_step(Step::Lower);
    assert!(s.preview().unwrap().pending);
    f.ctx.input.push_shortcut(Shortcut::new(InputKey::Enter));
    let deadline = Instant::now() + Duration::from_secs(5);
    while s.preview().unwrap().pending {
        assert!(Instant::now() < deadline);
        thread::park_timeout(Duration::from_millis(5));
        s.pump_with_pending_input(true);
    }
    f.frame();
    assert_eq!(f.state().output_text(), Some("first"));
    assert!(!f.state().busy() && !f.action(old_copy, Action::Click));
    f.key(InputKey::Enter);
    assert!(f.state().busy());
    f.key(InputKey::Escape);
    assert!(!f.state().busy() && !f.state().target_available());
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn text_pipeline_conflict_reconfirms_the_result_instead_of_the_source() {
    let mut f = cards(768., 324., "  One \n\n Two \n One", false);
    f.click("动作");
    assert!(!f.exposed("清理跟踪参数"));
    for action in [
        Step::TrimLines,
        Step::RemoveEmpty,
        Step::Deduplicate,
        Step::Upper,
    ] {
        step(&mut f, action);
    }
    assert_eq!(f.state().output_text(), Some("ONE\nTWO"));
    f.publish("new external text");
    f.click("复制结果");
    f.wait(|s| s.screen == Screen::Conflict);
    assert_eq!(f.board.0.lock().unwrap().data.text, "new external text");
    assert!(f.exposed("ONE\nTWO"));
    f.click("仍要替换…");
    assert_eq!(f.state().screen, Screen::ConfirmReplace);
    assert!(f.exposed("ONE\nTWO"));
    f.board.0.lock().unwrap().expected_mode = WriteMode::ReplaceOld;
    f.click("确认替换并复制");
    f.wait(|s| !s.busy());
    assert_eq!(f.board.0.lock().unwrap().data.text, "ONE\nTWO");
    assert!(f.state().visible);
    assert_eq!(f.state().verified_writes(), 1);
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn markdown_is_available_only_for_the_original_html_representation() {
    let mut f = cards(768., 324., "text fallback", false);
    f.click("动作");
    step(&mut f, Step::Markdown);
    assert_eq!(f.state().output_text(), Some("synthetic"));
    assert!(f.exposed("忽略样式及链接地址"));
    assert!(
        !f.ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.role() == Role::Button && n.label() == Some(Step::Markdown.title())
        })
    );
    f.click("清空步骤");
    assert_eq!(f.state().output_text(), Some("text fallback"));
    f.button(Step::Markdown.title());
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn signed_link_and_demo_never_trigger_an_implicit_commit() {
    let signed = "https://example.com/path?utm_source=mail&sig=abc";
    let mut f = cards(768., 324., signed, false);
    f.click("动作");
    step(&mut f, Step::CleanLink);
    assert!(f.exposed("疑似签名链接"));
    assert_eq!(f.state().output_text(), Some(signed));
    assert_eq!(f.state().stats(), (1, 0, 0));
    let mut demo = Fixture::new(768., 324.);
    demo.click("试用示例");
    demo.click("查看示例卡片");
    demo.click("动作");
    step(&mut demo, Step::Upper);
    demo.click("模拟复制");
    assert!(demo.exposed("未改动系统剪贴板"));
    demo.key(InputKey::Escape);
    assert_eq!(demo.state().screen, Screen::Demo);
    assert_eq!(demo.state().stats(), (0, 0, 0));
}

#[test]
#[ignore = "renders synthetic actions to a fresh CLIPLOOM_ACTIONS_REVIEW directory"]
fn export_actions_ui() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_ACTIONS_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("wide", 1000., 460.),
        ("compact", 768., 324.),
        ("narrow", 360., 360.),
    ] {
        let capture = |f: &mut Fixture, page: &str| save(f, &dir, &format!("{name}-{page}"));
        let mut history = saved(w, h);
        capture(&mut history, "saved");
        history.click("动作");
        step(&mut history, Step::CleanLink);
        capture(&mut history, "saved-link");
        let mut f = cards(w, h, LINK, true);
        capture(&mut f, "cards");
        f.click("动作");
        capture(&mut f, "choices");
        step(&mut f, Step::CleanLink);
        capture(&mut f, "link");
        keep_duplicate(&mut f);
        capture(&mut f, "keep");
        let mut f = cards(w, h, JSON, false);
        f.key(InputKey::Space);
        capture(&mut f, "source");
        step(&mut f, Step::PrettyJson);
        capture(&mut f, "json");
        let mut f = cards(w, h, "  One \n\n Two \n One", false);
        f.click("动作");
        step(&mut f, Step::TrimLines);
        capture(&mut f, "text");
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}
