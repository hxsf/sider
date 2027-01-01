//! The real panel and workers with synthetic history and a private Board.
//! No window, OS clipboard, or system input is involved.
use super::*;
use cliploom::{rules::Hook, transform::Action as Step};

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
    f.wait(|s| {
        !s.is_saving()
            && s.target_available()
            && s.matching().len() == 3
            && s.selected_row().is_some()
    });
    f
}

fn visible(f: &Fixture, label: &str) {
    visible_control(f, Role::Button, label);
}

fn visible_control(f: &Fixture, role: Role, label: &str) {
    let id = f.control(role, label);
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
        if w >= 1000. {
            visible(&f, "更多操作");
            f.click("更多操作");
            visible_control(&f, Role::MenuItem, "手动录入");
            f.key(InputKey::Escape);
            assert!(f.state().visible && !f.state().editing_copy());
            f.frame();
        } else {
            visible(&f, "手动录入");
        }
        for label in [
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
        assert_eq!(
            f.state().selected_row().unwrap().inline().unwrap().text,
            LINK
        );
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.click("复制结果");
        f.wait(|s| !s.visible && !s.busy());
        assert_eq!(f.board.0.lock().unwrap().data.text, KEEP);
        assert_eq!(f.state().verified_writes(), 1);
        assert_eq!(f.state().sent_count, 0);
        f.toggle();
        assert!(f.state().preview().is_none());
        assert_eq!(
            f.state().selected_row().unwrap().inline().unwrap().text,
            LINK
        );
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
    f.click("仅复制旧结果…");
    assert_eq!(f.state().screen, Screen::ConfirmReplace);
    assert!(f.exposed("ONE\nTWO"));
    f.board.0.lock().unwrap().expected_mode = WriteMode::ReplaceOld;
    f.click("覆盖并仅复制");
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
    assert!(f.exposed("忽略样式及链接地址"));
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
    f.click("跳过处理");
    assert_eq!(f.state().preview().unwrap().bypassed_steps(), Some(0));
    assert!(f.exposed("本次未执行转换") && !f.exposed("本次跳过 1 步"));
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
    let mut original = desktop(GUIDE, false);
    step(&mut original, Step::CleanLink);
    original.click("使用原文");
    save(&mut original, &dir, "original");
    let mut history = prepared(1000., 460., GUIDE, Some(Hook::Copy), None);
    step(&mut history, Step::CleanLink);
    history.click("使用历史副本");
    save(&mut history, &dir, "history");
    let mut protected = prepared(880., 400., LINK, None, Some("mail"));
    step(&mut protected, Step::CleanLink);
    save(&mut protected, &dir, "masked");
    let long =
        "项目周报 · 会议记录与待办事项\n整理文档、更新安装指南并核对下次会议时间。\n".repeat(640);
    let mut limits = cards(1000., 460., &long, false);
    limits.click("动作");
    save(&mut limits, &dir, "limits");
    for (name, w, h) in [("compact", 768., 324.), ("narrow", 360., 360.)] {
        let mut unmatched = unmatched_html(w, h);
        save(&mut unmatched, &dir, &format!("{name}-unmatched-html"));
    }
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

const GUIDE: &str = "https://example.com/guide?id=42&utm_source=newsletter#install";
const FINAL: &str = "https://example.com/guide?id=42#install";

/// The same private host as the other tests with a short synthetic target to
/// exercise the full-size U02/U19/U28/U31 desktop layouts.
fn desktop(source: &str, automatic: bool) -> Fixture {
    targeted(1146., 586., source, automatic)
}

pub(super) fn targeted(w: f32, h: f32, source: &str, automatic: bool) -> Fixture {
    prepared(w, h, source, automatic.then_some(Hook::Paste), None)
}

fn prepared(w: f32, h: f32, source: &str, rule: Option<Hook>, mask: Option<&str>) -> Fixture {
    prepared_entry(w, h, source, Payload::plain(source), rule, mask)
}

fn prepared_entry(
    w: f32,
    h: f32,
    sample: &str,
    data: Payload,
    rule: Option<Hook>,
    mask: Option<&str>,
) -> Fixture {
    use cliploom::rules::{Sample, Spec, book::Change};
    let automatic = rule == Some(Hook::Paste);
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let s = f.shell.session.as_mut().unwrap();
    s.set_send(true);
    if let Some(mask) = mask {
        s.set_policy(cliploom::model::Policy {
            mask: Some(mask.into()),
            ..Default::default()
        });
    }
    if let Some(hook) = rule {
        s.show_settings();
        let rule = Spec {
            hook,
            name: "网页链接净化".into(),
            stop: true,
            ..Spec::default()
        };
        s.change_rule(Change::Draft {
            id: None,
            spec: rule,
        })
        .unwrap();
        let request = s
            .simulate_rule(
                Change::Publish(1),
                &Sample {
                    text: sample.into(),
                    ..Sample::default()
                },
            )
            .unwrap();
        f.wait(|s| s.simulation().is_some_and(|r| r.positive));
        f.shell
            .session
            .as_mut()
            .unwrap()
            .publish_rule(request)
            .unwrap();
    }
    f.wait(Session::primed);
    f.toggle();
    let generation = {
        let mut state = f.board.0.lock().unwrap();
        state.generation += 1;
        state.own = false;
        state.data = data;
        state.generation
    };
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == 1);
    (f.signal)(NativeEvent::Panel(Invocation {
        generation: Some(generation),
        target: Some(Target {
            token: 1,
            app: "Obsidian".into(),
        }),
    }));
    f.frame();
    assert!(f.state().target_available());
    f.click(if automatic {
        "预览粘贴规则"
    } else {
        "动作"
    });
    wait_preview(&mut f);
    if automatic && w >= 1000. && h >= 506. && f.exposed("查看规则") {
        f.click("动作");
    }
    f
}

fn unmatched_html(w: f32, h: f32) -> Fixture {
    prepared_entry(
        w,
        h,
        GUIDE,
        Payload {
            text: "周会清单".into(),
            html: Some("<p><strong>周会清单</strong></p>".into()),
            image: None,
        },
        Some(Hook::Paste),
        None,
    )
}

#[test]
fn unmatched_rule_and_markdown_loss_are_visible_together_before_conversion() {
    for (w, h) in [(360., 300.), (360., 360.), (768., 324.)] {
        let mut f = unmatched_html(w, h);
        let preview = f.state().preview().unwrap();
        assert!(preview.automatic && preview.matched.is_empty() && preview.ready());
        let tree = f.ctx.accessibility();
        for expected in ["未命中粘贴规则", "忽略样式及链接地址"] {
            let (_, label) = tree
                .nodes
                .iter()
                .find(|(_, n)| {
                    n.role() == Role::Label
                        && n.value()
                            .or_else(|| n.label())
                            .is_some_and(|text| text.contains(expected))
                })
                .unwrap_or_else(|| panic!("missing visible {expected} at width {w}"));
            let bounds = label.bounds().unwrap();
            assert!(
                bounds.x0 >= 0. && bounds.x1 <= w as f64 && bounds.y0 >= 0. && bounds.y1 < h as f64
            );
        }
        if h == 300. {
            f.ctx.input.pointer = Some((100., 164.));
            f.ctx.input.scroll = 42.;
            f.frame();
            f.frame();
        }
        let markdown = f.button(Step::Markdown.title());
        let tree = f.ctx.accessibility();
        let (_, button) = tree.nodes.iter().find(|(id, _)| *id == markdown).unwrap();
        assert!(button.bounds().unwrap().height() >= 32.);
        assert_eq!(f.state().stats(), (1, 0, 0));
        step(&mut f, Step::Markdown);
        assert_eq!(f.state().output_text(), Some("**周会清单**"));
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn short_desktop_actions_have_full_button_targets() {
    let mut f = targeted(880., 400., GUIDE, false);
    for name in ["清理跟踪参数", "套用模板", "编辑副本"] {
        let id = f.button(name);
        let tree = f.ctx.accessibility();
        let (_, control) = tree.nodes.iter().find(|(node, _)| *node == id).unwrap();
        assert!(control.bounds().unwrap().height() >= 32., "{name}");
    }
    step(&mut f, Step::CleanLink);
    f.click("更多文字动作");
    assert!(f.exposed("逐行修剪"));
    f.click("编辑副本");
    assert!(f.state().editing_copy());
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn selecting_the_output_never_submits_or_restores_unavailable_content() {
    for (w, h, rule, mask, label, expected) in [
        (1146., 586., None, None, "使用原文", GUIDE),
        (1000., 460., Some(Hook::Copy), None, "使用历史副本", FINAL),
        (
            880.,
            400.,
            None,
            Some("guide"),
            "使用脱敏内容",
            "https://example.com/•••?id=42&utm_source=newsletter#install",
        ),
    ] {
        let mut f = prepared(w, h, GUIDE, rule, mask);
        assert_eq!(f.state().output_text(), Some(expected));
        f.press(f.control(Role::TextInput, "搜索动作"));
        f.release();
        f.ctx.input.text.push_str("大写");
        f.frame();
        step(&mut f, Step::Upper);
        visible(&f, label);
        visible(&f, "使用处理结果");
        assert!(!f.exposed("查看原文"));
        let copy = f.button("复制结果");
        f.click(label);
        wait_preview(&mut f);
        assert!(f.state().preview().unwrap().bypass);
        assert_eq!(f.state().output_text(), Some(expected));
        assert!(!f.action(copy, Action::Click));
        if rule.is_some() || mask.is_some() {
            assert!(!f.exposed("使用原文") && !f.exposed(GUIDE));
        }
        f.click("使用处理结果");
        wait_preview(&mut f);
        assert_eq!(
            f.state().output_text(),
            Some(expected.to_uppercase().as_str())
        );
        f.click(label);
        wait_preview(&mut f);
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.click("复制纯文本");
        f.wait(|s| !s.visible && !s.busy());
        assert!(f.board.0.lock().unwrap().data == Payload::plain(expected));
        assert_eq!(f.state().verified_writes(), 1);
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
fn t19_disabled_steps_explain_the_block_and_recover_after_undo_or_resume() {
    for (w, h) in [(1146., 586.), (768., 324.), (360., 360.)] {
        let mut f = targeted(w, h, "  Cliploom  ", false);
        let check = |f: &Fixture, reason: &str| {
            let tree = f.ctx.accessibility();
            assert!(
                tree.nodes.iter().any(|(_, node)| {
                    node.role() == Role::Button
                        && node.label() == Some(Step::Trim.title())
                        && node.is_disabled()
                        && node.description().is_some_and(|d| d.contains(reason))
                }),
                "{w} × {h} missing action description: {reason}"
            );
            assert!(
                tree.nodes.iter().any(|(_, node)| {
                    node.role() == Role::Label
                        && node
                            .value()
                            .or(node.label())
                            .is_some_and(|v| v.contains(reason))
                }),
                "{w} × {h} missing visible reason: {reason}"
            );
            assert_eq!(f.state().stats(), (1, 0, 0));
        };
        f.shell.session.as_mut().unwrap().apply_step(Step::Upper);
        wait_preview(&mut f);
        f.shell.session.as_mut().unwrap().set_bypass(true);
        wait_preview(&mut f);
        check(&f, "恢复后可继续添加动作");
        f.shell.session.as_mut().unwrap().set_bypass(false);
        wait_preview(&mut f);
        f.button(Step::Trim.title());
        for _ in 1..cliploom::transform::MAX_STEPS {
            f.shell.session.as_mut().unwrap().apply_step(Step::Upper);
            wait_preview(&mut f);
        }
        check(&f, "已达 16 步上限");
        f.click("撤销一步");
        wait_preview(&mut f);
        f.button(Step::Trim.title());
        assert!(!f.exposed("已达 16 步上限"));
    }
}

#[test]
fn desktop_actions_explain_loss_and_the_edit_limit_before_selection() {
    use cliploom::session::EDIT_LIMIT;
    let data = "x".repeat(EDIT_LIMIT + 1);
    let mut f = cards(1000., 460., &data, false);
    f.click("动作");
    let tree = f.ctx.accessibility();
    let back = f.button("返回");
    let (_, footer) = tree.nodes.iter().find(|(id, _)| *id == back).unwrap();
    for (name, note, disabled) in [
        ("编辑副本", "超过 64 KiB", true),
        ("HTML 转 Markdown", "忽略样式及链接地址", false),
    ] {
        let (_, button) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Button && node.label() == Some(name))
            .unwrap();
        assert_eq!(button.is_disabled(), disabled);
        assert!(button.description().is_some_and(|d| d.contains(note)));
        let (_, visible_note) = tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == Role::Label
                    && node
                        .value()
                        .or_else(|| node.label())
                        .is_some_and(|t| t.contains(note))
            })
            .unwrap_or_else(|| panic!("missing visible explanation for {name}"));
        let bounds = visible_note.bounds().unwrap();
        assert!(bounds.y0 >= button.bounds().unwrap().y1);
        assert!(bounds.y1 <= footer.bounds().unwrap().y0);
    }
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(f.state().output_text(), Some(data.as_str()));
    let exact = desktop(&data[..EDIT_LIMIT], false);
    visible(&exact, "编辑副本");
    assert!(!exact.exposed("超过 64 KiB"));
}

fn append_template(f: &mut Fixture) {
    f.click("套用 Markdown 链接模板");
    f.press(f.control(Role::TextInput, "标题"));
    f.release();
    f.ctx.input.text.push_str("设备安装指南");
    f.frame();
    let expected = format!("[设备安装指南]({FINAL})");
    f.wait(|s| s.output_text() == Some(expected.as_str()));
    f.click("继续处理");
    f.wait(|s| !s.trying_template() && s.output_text() == Some(expected.as_str()));
}

#[test]
fn desktop_action_search_never_proves_a_paste_and_resets_on_return() {
    for (w, h) in [(1146., 586.), (768., 324.)] {
        let mut f = targeted(w, h, GUIDE, false);
        step(&mut f, Step::CleanLink);
        let old = f.button("复制结果");
        let key = f.state().selected.ready();
        f.press(f.control(Role::TextInput, "搜索动作"));
        f.release();
        f.ctx.input.text.push_str("大写");
        f.frame();
        f.key(InputKey::Enter);
        f.ctx
            .input
            .push_shortcut(Shortcut::new(InputKey::Enter).shift());
        f.frame();
        assert_eq!(f.state().output_text(), Some(FINAL));
        assert_eq!(f.state().selected.ready(), key);
        assert!(!f.state().busy() && !f.state().preview().unwrap().bypass);
        assert!(!f.exposed("去除重复行"));
        step(&mut f, Step::Upper);
        assert!(!f.action(old, Action::Click));
        assert_eq!(f.state().output_text(), Some(FINAL.to_uppercase().as_str()));
        f.click("返回");
        assert_eq!(f.state().screen, Screen::Cards);
        assert!(f.state().query.is_empty());
        f.click("动作");
        f.button("清理跟踪参数");
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn rule_prefix_remains_read_only_and_manual_draft_contains_only_the_append() {
    let mut f = desktop(GUIDE, true);
    f.assert_window(1170., 610.);
    assert!(f.exposed("规则带入") && f.exposed("网页链接净化"));
    assert!(f.exposed("v1") && !f.exposed("存为规则"));
    assert_eq!(f.state().output_text(), Some(FINAL));
    append_template(&mut f);
    f.assert_window(1170., 610.);
    let p = f.state().preview().unwrap();
    assert_eq!(p.automatic_result.as_ref().unwrap().text, FINAL);
    assert_eq!(p.steps, [Step::Template]);
    assert!(f.exposed("手动追加结果") && f.exposed("规则处理结果"));
    visible(&f, "存为规则");
    f.click("撤销一步");
    f.wait(|s| s.output_text() == Some(FINAL));
    assert!(!f.exposed("设备安装指南") && !f.exposed("存为规则"));
    append_template(&mut f);
    f.click("存为规则");
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(!f.exposed("设备安装指南") && !f.exposed("example.com"));
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
#[ignore = "export synthetic reference-size panels to a fresh CLIPLOOM_ARTBOOK_REVIEW directory"]
fn export_action_artbook() {
    let path = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_ARTBOOK_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&path).unwrap();
    let shot = |f: &mut Fixture, name: &str| super::review::save(f, &path, name);
    let mut link = desktop(GUIDE, false);
    step(&mut link, Step::CleanLink);
    link.assert_window(1146., 586.);
    shot(&mut link, "u02");
    let mut json = desktop(
        "{\n  \"theme\": \"forest\",\n  \"padding\": 16,\n  \"compact\": true\n}",
        false,
    );
    step(&mut json, Step::CompactJson);
    shot(&mut json, "u19");
    let mut automatic = facts::automatic(1170., 610.);
    automatic.assert_window(1170., 610.);
    shot(&mut automatic, "u28");
    append_template(&mut automatic);
    automatic.assert_window(1170., 610.);
    shot(&mut automatic, "u31");
    let mut medium = cards(768., 324., LINK, false);
    medium.click("动作");
    step(&mut medium, Step::CleanLink);
    shot(&mut medium, "medium");
    let mut narrow = cards(360., 360., LINK, false);
    narrow.click("动作");
    step(&mut narrow, Step::CleanLink);
    shot(&mut narrow, "narrow");
}

mod empty;
mod facts;
mod order;
#[cfg(any(target_os = "macos", windows))]
mod outputs;
mod syntax;
