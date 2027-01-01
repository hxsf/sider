//! The wide U23, U04 and U26 views on the in-memory host. The simulated
//! replacement capability exercises the guarded Windows path on either host.
use super::*;

mod replace;

const SOURCE: &str = "https://example.com/guide?id=42&utm_source=newsletter#install";
const CLEAN: &str = "https://example.com/guide?id=42#install";
const NEW: &str = "external-body-must-stay-hidden";

fn original(w: f32, h: f32, data: Payload, target: bool) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    if target {
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
    }
    f.toggle();
    let generation = {
        let mut b = f.board.0.lock().unwrap();
        b.generation += 1;
        b.origin = Origin::Verified("Chrome".into());
        b.own = false;
        b.data = data;
        b.generation
    };
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == 1);
    (f.signal)(NativeEvent::Panel(Invocation {
        generation: Some(generation),
        target: target.then(|| Target {
            token: 1,
            app: "Obsidian".into(),
        }),
    }));
    f.frame();
    f.key(InputKey::Space);
    assert_eq!(f.state().screen, Screen::Preview);
    assert_eq!(f.state().target_available(), target);
    f
}

fn changed(w: f32, h: f32) -> Fixture {
    let mut f = original(w, h, Payload::plain(SOURCE), true);
    f.click("清理跟踪参数");
    f.wait(|s| s.output_text() == Some(CLEAN));
    f.publish(NEW);
    f.click("复制结果");
    f.wait(|s| s.screen == Screen::Conflict);
    assert!(f.exposed(CLEAN) && !f.exposed("newsletter") && !f.exposed(NEW));
    assert_eq!(f.state().stats(), (2, 0, 0));
    f
}

#[test]
fn space_shows_a_hint_and_copy_still_writes_the_unchanged_link() {
    for (w, h) in [(850., 440.), (1026., 519.)] {
        let mut f = original(w, h, Payload::plain(SOURCE), true);
        assert!(f.exposed("发现 1 个常见跟踪参数") && f.exposed(SOURCE));
        assert!(f.state().preview().unwrap().steps.is_empty());
        f.button("编辑副本");
        f.button("套用模板");
        f.button("以纯文本粘贴到 Obsidian");
        let old = f.button("清理跟踪参数");
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Cards);
        assert!(!f.action(old, Action::Click));
        f.key(InputKey::Space);
        f.ctx
            .input
            .push_shortcut(Shortcut::new(InputKey::Enter).shift());
        f.frame();
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.click("复制纯文本");
        f.wait(|s| !s.busy() && !s.visible);
        assert_eq!(f.board.0.lock().unwrap().data.text, SOURCE);
        assert_eq!(f.state().stats(), (1, 1, 0));
    }
}

#[test]
fn signed_link_and_long_text_have_passive_bounded_previews() {
    let signed = "https://example.com/guide?utm_source=guest&sig=sample";
    let mut f = original(1026., 519., Payload::plain(signed), false);
    assert!(f.exposed("疑似签名链接") && !f.exposed("发现 1 个"));
    assert_eq!(f.state().output_text(), Some(signed));
    f.click("返回");
    assert_eq!(f.state().stats(), (1, 0, 0));

    let long = format!("{}private-end-marker", "文字".repeat(2800));
    let mut f = original(850., 440., Payload::plain(long), false);
    assert!(f.exposed("仅预览前 16 KiB") && !f.exposed("private-end-marker"));
    f.publish(NEW);
    f.click("复制纯文本");
    f.wait(|s| s.screen == Screen::Conflict);
    assert!(f.exposed("仅显示前 100 字节") && !f.exposed(NEW) && !f.exposed("private-end-marker"));
    assert_eq!(f.state().stats(), (2, 0, 0));
}

fn conflict_without_actions(w: f32, h: f32) -> Fixture {
    let mut f = original(w, h, Payload::plain("上次保留的文本"), false);
    f.publish(NEW);
    f.click("复制纯文本");
    f.wait(|s| s.screen == Screen::Conflict);
    f
}

#[test]
fn u04_u26_default_keeps_the_current_board_at_every_layout_size() {
    for (w, h) in [
        (360., 300.),
        (540., 324.),
        (768., 324.),
        (850., 440.),
        (920., 507.),
    ] {
        let mut f = conflict_without_actions(w, h);
        let review = f.button("仅复制旧结果…");
        f.button("保留当前内容");
        f.button("返回历史并刷新");
        f.click("仅复制旧结果…");
        assert_eq!(f.state().screen, Screen::ConfirmReplace);
        assert!(!f.action(review, Action::Click));
        let replace = f.button("覆盖并仅复制");
        assert_eq!(f.ctx.accessibility().focus, f.button("返回并保留当前内容"));
        assert!(!f.exposed(NEW));
        f.key(InputKey::Enter);
        assert_eq!(f.state().screen, Screen::Cards);
        assert!(!f.action(replace, Action::Click));
        assert_eq!(f.state().stats(), (2, 0, 0));
        assert_eq!(f.state().send_attempt_count, 0);
        assert_eq!(f.board.0.lock().unwrap().data.text, NEW);
    }
}

#[test]
fn an_explicit_replace_writes_the_reviewed_result_only_once() {
    let mut f = changed(1026., 519.);
    f.click("仅复制旧结果…");
    assert_eq!(f.state().screen, Screen::ConfirmReplace);
    assert!(f.exposed(CLEAN) && !f.exposed("newsletter") && !f.exposed(NEW));
    assert_eq!(f.ctx.accessibility().focus, f.button("返回并保留当前内容"));
    let replace = f.button("覆盖并仅复制");
    f.board.0.lock().unwrap().expected_mode = WriteMode::ReplaceOld;
    f.click("覆盖并仅复制");
    f.wait(|s| !s.busy() && s.verified_writes() == 1);
    assert!(f.state().visible && !f.action(replace, Action::Click));
    assert!(f.board.0.lock().unwrap().data == Payload::plain(CLEAN));
    assert_eq!(f.state().stats(), (2, 1, 0));
}

#[test]
fn neither_default_return_nor_a_late_release_can_consent_to_replacement() {
    let mut f = changed(850., 440.);
    f.click("仅复制旧结果…");
    assert_eq!(f.ctx.accessibility().focus, f.button("返回并保留当前内容"));
    f.key(InputKey::Enter);
    assert_eq!(f.state().screen, Screen::Cards);
    assert_eq!(f.board.0.lock().unwrap().data.text, NEW);
    assert_eq!(f.state().stats(), (2, 0, 0));

    let mut f = changed(1026., 519.);
    f.click("仅复制旧结果…");
    let old = f.button("覆盖并仅复制");
    f.press(old);
    f.publish("second-external-body");
    assert_eq!(f.state().screen, Screen::Conflict);
    assert!(!f.action(old, Action::Click));
    f.release();
    assert!(!f.exposed("second-external-body") && !f.exposed(NEW));
    f.click("返回历史并刷新");
    assert!(f.state().selected.ready().is_none());
    assert_eq!(f.board.0.lock().unwrap().data.text, "second-external-body");
    assert_eq!(f.state().stats(), (3, 0, 0));
}

#[test]
fn release_rechecks_the_board_even_without_a_change_notification() {
    let mut f = changed(1026., 519.);
    f.click("仅复制旧结果…");
    f.press(f.button("覆盖并仅复制"));
    {
        let mut board = f.board.0.lock().unwrap();
        board.generation += 1;
        board.data = Payload::plain("unnotified-new-value");
    }
    f.release();
    assert_eq!(f.state().screen, Screen::Conflict);
    assert!(!f.state().busy() && !f.exposed("unnotified-new-value"));
    assert_eq!(f.state().stats(), (2, 0, 0));
}

#[test]
fn finishing_composition_on_a_focused_copy_button_does_not_grant_consent() {
    let mut f = original(1026., 519., Payload::plain(SOURCE), false);
    assert!(f.action(f.button("复制纯文本"), Action::Focus));
    f.frame();
    f.ctx.input.preedit.push_str("候选");
    f.frame();
    f.ctx.input.preedit.clear();
    f.key(InputKey::Enter);
    f.frame();
    assert!(!f.state().busy() && f.state().visible);
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn an_unknown_generation_offers_no_replacement() {
    let mut f = original(1026., 519., Payload::plain(SOURCE), false);
    f.board.0.lock().unwrap().unversioned_empty = true;
    f.shell.session.as_mut().unwrap().show_conflict();
    f.frame();
    assert_eq!(f.state().screen, Screen::Conflict);
    assert!(!f.state().can_replace() && !f.exposed("仅复制旧结果…"));
    f.click("保留当前内容");
    assert!(!f.state().visible);
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn formatted_source_remains_literal_and_copy_only() {
    let data = Payload {
        text: "会议纪要".into(),
        html: Some("<p><strong>会议纪要</strong></p>".into()),
        image: None,
    };
    let mut f = original(850., 440., data.clone(), true);
    let old = f.button("复制纯文本");
    f.click("保留格式");
    assert!(f.state().rich_output() && !f.action(old, Action::Click));
    assert!(f.exposed(data.html.as_deref().unwrap()) && !f.exposed("粘贴到"));
    f.key(InputKey::Enter);
    assert_eq!(f.state().stats(), (1, 0, 0));
    f.board.0.lock().unwrap().expected_representation = Some(data.clone());
    f.click("复制富文本");
    f.wait(|s| !s.busy() && s.verified_writes() == 1);
    assert!(f.board.0.lock().unwrap().data == data);
    assert_eq!(f.state().sent_count, 0);
}

const ORIGINAL_MEETING: &str = "会议要点\n    更新安装指南\n整理会议记录\n更新安装指南";
const STORED_MEETING: &str = "会议要点\n更新安装指南\n整理会议记录";

fn history_preview(w: f32, h: f32) -> Fixture {
    use cliploom::rules::{Op, Sample, Spec, Step, book::Change, conditions::Field};
    use cliploom::transform::Action as Transform;
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let app = f.shell.session.as_mut().unwrap();
    app.set_send(true);
    app.show_settings();
    let mut spec = Spec {
        name: "整理会议要点".into(),
        steps: [Transform::TrimLines, Transform::Deduplicate]
            .into_iter()
            .map(|a| Step::new(Op::Transform(a)))
            .collect(),
        ..Default::default()
    };
    spec.conditions.tests[0].field = Field::Contains;
    spec.conditions.tests[0].value = "会议要点".into();
    app.change_rule(Change::Draft { id: None, spec }).unwrap();
    let request = app
        .simulate_rule(
            Change::Publish(1),
            &Sample {
                text: ORIGINAL_MEETING.into(),
                ..Default::default()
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
    f.wait(Session::primed);
    f.toggle();
    let generation = {
        let mut b = f.board.0.lock().unwrap();
        b.generation += 1;
        b.own = false;
        b.data = Payload::plain(ORIGINAL_MEETING);
        b.origin = Origin::Inferred("com.apple.Notes".into());
        b.generation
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
    f.key(InputKey::Space);
    assert_eq!(f.state().screen, Screen::Preview);
    assert_eq!(f.state().output_text(), Some(STORED_MEETING));
    assert!(f.exposed("复制时已整理") && f.exposed("无法恢复处理前的内容"));
    assert!(!f.exposed("没有处理步骤") && !f.exposed(ORIGINAL_MEETING));
    assert_eq!(f.board.0.lock().unwrap().data.text, ORIGINAL_MEETING);
    assert_eq!(f.state().stats(), (1, 0, 0));
    f
}

#[test]
fn stored_copy_lists_the_pinned_rule_and_never_offers_the_discarded_version() {
    for (w, h) in [(1026., 519.), (850., 440.)] {
        let mut f = history_preview(w, h);
        f.assert_window(1070., 581.);
        assert!(f.exposed("整理会议要点 v1") && f.exposed("逐行修剪 → 去除重复行"));
        assert!(f.exposed("3 行") && !f.exposed("复制时未回写"));
        f.button("粘贴历史副本至 Obsidian");
        f.click("复制历史副本");
        f.wait(|s| !s.visible && !s.busy());
        assert_eq!(f.board.0.lock().unwrap().data.text, STORED_MEETING);
        assert_eq!(f.state().stats(), (1, 1, 0));
    }
    let mut f = history_preview(1026., 519.);
    let stale = f.button("复制历史副本");
    f.click("查看复制规则");
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(!f.state().target_available());
    assert!(!f.action(stale, Action::Click));
    assert!(f.exposed("整理会议要点"));
    assert_eq!(f.state().stats(), (1, 0, 0));
    let mut narrow = history_preview(768., 324.);
    narrow.click("复制纯文本");
    narrow.wait(|s| !s.visible);
    assert_eq!(narrow.board.0.lock().unwrap().data.text, STORED_MEETING);
}

#[test]
fn stored_copy_explains_the_write_and_retires_the_send_hint_with_the_target() {
    for (w, h) in [(1070., 581.), (850., 440.), (768., 324.)] {
        let mut f = history_preview(w, h);
        assert!(f.exposed("复制和粘贴都可能改写系统剪贴板"));
        assert!(f.exposed("只有粘贴会尝试向原窗口发出请求"));
        f.shell.session.as_mut().unwrap().release_target();
        f.frame();
        assert!(f.exposed("确认复制会尝试改写系统剪贴板"));
        assert!(f.exposed("不会向其他窗口发送按键"));
        assert!(!f.exposed("粘贴历史副本至") && !f.exposed("只有粘贴会尝试"));
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().sent_count, 0);
        assert_eq!(f.board.0.lock().unwrap().data.text, ORIGINAL_MEETING);
    }
}

#[test]
#[ignore = "writes synthetic screen captures to a new CLIPLOOM_READ_REVIEW directory"]
fn export_read_ui() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_READ_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (prefix, w, h) in [("design", 1070., 581.), ("short", 768., 324.)] {
        let mut history = history_preview(w, h);
        save(&mut history, &dir, &format!("{prefix}-u35"));
        history.shell.session.as_mut().unwrap().release_target();
        save(&mut history, &dir, &format!("{prefix}-u35-copy"));
    }
    for (prefix, w, h) in [("narrow", 360., 300.), ("short", 768., 324.)] {
        let mut f = conflict_without_actions(w, h);
        save(&mut f, &dir, &format!("{prefix}-u04"));
        f.click("仅复制旧结果…");
        save(&mut f, &dir, &format!("{prefix}-u26"));
    }
    for (prefix, w, h) in [("reference", 1026., 519.), ("compact", 850., 440.)] {
        let mut f = original(w, h, Payload::plain(SOURCE), true);
        save(&mut f, &dir, &format!("{prefix}-u23"));
        let mut history = history_preview(w, h);
        save(&mut history, &dir, &format!("{prefix}-u35"));
        let mut f = if prefix == "reference" {
            changed(932., 471.)
        } else {
            changed(w, h)
        };
        save(&mut f, &dir, &format!("{prefix}-u04"));
        f.click("仅复制旧结果…");
        if prefix == "reference" {
            f.surface = Offscreen::new(920., 507., 1.).unwrap().with_buffers(3);
        }
        save(&mut f, &dir, &format!("{prefix}-u26"));
        assert_eq!(f.state().stats(), (2, 0, 0));
    }
}
