//! F19/T18. Drive the real editor over a synthetic board and in-memory store.
use super::*;

fn typing(f: &mut Fixture, text: &str) {
    f.ctx.input.text.push_str(text);
    f.frame();
}

fn replace(f: &mut Fixture, text: &str) {
    f.ctx.input.push_shortcut(Shortcut::command('a'));
    f.frame();
    typing(f, text);
}

#[test]
fn manual_entry_accepts_ime_and_newlines_then_copies_only_on_confirmation() {
    for (w, h) in [(768., 324.), (360., 360.)] {
        let mut f = Fixture::new(w, h);
        f.click("开启本次记录");
        f.wait(Session::primed);
        f.click("手动录入");
        assert!(f.state().editing_copy());
        f.control(Role::MultilineTextInput, "副本文本");
        f.ctx.input.preedit.push_str("候选");
        f.key(InputKey::Enter);
        f.ctx.input.preedit.clear();
        f.ctx.input.text.push_str("候选");
        f.key(InputKey::Enter);
        f.key(InputKey::Enter);
        typing(&mut f, "下一行");
        assert!(f.state().editing_copy());
        f.click("预览副本");
        f.wait(|s| s.is_draft() && s.preview().is_some_and(|p| p.ready()));
        assert!(f.state().output_text() == Some("候选\n下一行"));
        assert_eq!(f.state().stats(), (0, 0, 0));
        assert_eq!(f.state().count(), 0);
        assert!(!f.state().can_save_copy());
        f.click("复制纯文本");
        f.wait(|s| !s.busy() && !s.visible);
        assert!(f.board.0.lock().unwrap().data.text == "候选\n下一行");
        assert_eq!(f.state().stats(), (0, 1, 0));
        assert_eq!(f.state().sent_count, 0);
        f.toggle();
        assert!(f.state().matching().is_empty());
        assert!(!f.exposed("下一行"));
    }
}

#[test]
fn editing_then_cancelling_or_saving_never_mutates_the_source_or_uses_its_target() {
    for (w, h) in [(768., 324.), (360., 360.)] {
        let mut f = Fixture::new_library(w, h);
        f.click("在本机保留历史");
        f.wait(|s| s.is_saved() && s.primed() && !s.is_saving());
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
        f.toggle();
        f.publish("original");
        f.toggle();
        let original = f.state().selected.entry().unwrap();
        f.wait(|s| s.selected_row().is_some());
        let original_body = f.state().selected_row().unwrap().inline().unwrap().clone();
        assert_eq!(original_body.text, "original");
        let generation = f.board.0.lock().unwrap().generation;
        assert!(f.state().target_available());
        f.key(InputKey::Space);
        f.click("编辑副本");
        assert!(!f.state().target_available());
        assert!(f.exposed("original"));
        replace(&mut f, "discarded");
        f.key(InputKey::Enter);
        typing(&mut f, "draft");
        let stale = f.button("预览副本");
        f.key(InputKey::Escape);
        assert_eq!(f.state().screen, Screen::Preview);
        assert!(!f.state().editing_copy() && !f.exposed("discarded"));
        assert!(f.state().output_text() == Some("original"));
        assert_eq!(f.state().stats(), (1, 0, 0));

        f.click("编辑副本");
        assert!(!f.action(stale, Action::Click));
        f.ctx.input.push_shortcut(Shortcut::command('z'));
        f.frame();
        assert!(f.exposed("original") && !f.exposed("discarded"));
        replace(&mut f, "new text");
        f.click("预览副本");
        f.wait(|s| s.can_save_copy());
        assert!(f.state().output_text() == Some("new text"));
        assert_eq!(f.state().count(), 1);
        f.click("另存到历史");
        f.wait(|s| !s.is_saving() && s.count() == 2);
        assert!(!f.state().can_save_copy());
        let prior = f.state().row(original).unwrap();
        assert!(
            prior.excerpt() == original_body.text && prior.text_bytes() == original_body.text.len()
        );
        assert_eq!(f.board.0.lock().unwrap().generation, generation);
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.toggle();
        f.toggle();
        let copy = f.state().selected_row().unwrap();
        assert!(copy.id > original && copy.origin == Origin::Manual);
        assert!(copy.inline().unwrap().text == "new text" && !copy.has_html());
        assert!(!f.exposed("discarded"));

        // Re-edit a saved copy. Escape returns through the existing draft
        // preview, then the keyboard must still control the history cards.
        let saved = copy.id;
        f.key(InputKey::Space);
        f.click("编辑副本");
        replace(&mut f, "temporary");
        f.click("预览副本");
        f.wait(|s| s.is_draft() && s.output_text() == Some("temporary"));
        f.click("编辑副本");
        replace(&mut f, "second edit");
        f.key(InputKey::Escape);
        assert!(f.state().is_draft() && f.state().output_text() == Some("temporary"));
        f.key(InputKey::Escape);
        assert_eq!(f.state().screen, Screen::Cards);
        assert!(!f.exposed("temporary") && !f.exposed("second edit"));
        f.key(InputKey::Right);
        assert_eq!(f.state().selected.entry(), Some(saved));
        f.key(InputKey::Right);
        assert_eq!(f.state().selected.entry(), Some(original));
        f.wait(|s| s.selected_row().is_some());
        assert!(f.state().selected_row().unwrap().inline() == Some(&original_body));
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Preview);
        assert!(f.state().output_text() == Some("original"));
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn manual_input_stays_isolated_and_is_fresh_after_cancel_and_hide() {
    let mut f = Fixture::new_library(768., 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.is_saved() && s.primed() && !s.is_saving());
    f.click("手动录入");
    typing(&mut f, "cancel me");
    f.click("取消");
    assert!(!f.state().editing_copy() && !f.exposed("cancel me"));
    f.click("手动录入");
    typing(&mut f, "hide me");
    f.toggle();
    f.toggle();
    f.click("手动录入");
    f.ctx.input.push_shortcut(Shortcut::command('z'));
    f.frame();
    assert!(!f.exposed("cancel me") && !f.exposed("hide me"));
    typing(&mut f, "manual only");
    for key in ['a', 'c', 'x', 'v'] {
        f.ctx.input.push_shortcut(Shortcut::command(key));
        f.frame();
    }
    assert!(f.exposed("manual only"));
    f.click("预览副本");
    f.wait(|s| s.can_save_copy());
    assert!(f.state().output_text() == Some("manual only"));
    f.click("另存到历史");
    f.wait(|s| !s.is_saving() && s.count() == 1);
    f.toggle();
    f.toggle();
    let row = f.state().selected_row().unwrap();
    assert!(
        row.id > 0 && row.origin == Origin::Manual && row.inline().unwrap().text == "manual only"
    );
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!(f.board.0.lock().unwrap().generation, 1);
}

#[test]
fn edits_start_from_the_displayed_action_result_and_cancel_restores_that_result() {
    let mut f = Fixture::new(768., 324.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.toggle();
    let link = "https://example.com/note?id=35&utm_source=sample";
    let clean = "https://example.com/note?id=35";
    f.publish(link);
    f.toggle();
    f.click("动作");
    f.click("清理跟踪参数");
    f.wait(|s| s.output_text() == Some(clean));
    f.click("编辑副本");
    assert!(f.exposed(clean) && !f.exposed("utm_source"));
    replace(&mut f, "temporary copy");
    f.click("取消");
    assert!(!f.state().editing_copy() && !f.exposed("temporary copy"));
    assert!(f.state().output_text() == Some(clean));
    assert!(f.state().selected_row().unwrap().inline().unwrap().text == link);
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn a_multibyte_overflow_requires_correction_before_the_masked_preview() {
    let mut f = Fixture::new(768., 324.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .set_policy(cliploom::model::Policy {
            mask: Some("sample".into()),
            ..Default::default()
        });
    f.wait(Session::primed);
    f.click("手动录入");
    typing(&mut f, &"字".repeat(cliploom::session::EDIT_LIMIT / 3 + 1));
    assert!(f.exposed("超过 64 KiB"));
    assert!(f.ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.role() == Role::Button && n.label() == Some("预览副本") && n.is_disabled()
    }));
    replace(&mut f, "new sample");
    f.click("预览副本");
    f.wait(|s| s.is_draft() && s.preview().is_some_and(|p| p.ready()));
    assert!(f.state().output_text() == Some("new •••"));
    assert!(f.state().selected_row().unwrap().protected && !f.exposed("sample"));
    assert_eq!(f.state().stats(), (0, 0, 0));
}

#[test]
fn paused_text_is_read_only_on_click_and_copied_only_after_review() {
    for (w, h) in [(1680., 324.), (768., 324.), (360., 360.)] {
        let mut f = Fixture::new_library(w, h);
        f.click("在本机保留历史");
        f.wait(|s| s.primed() && !s.is_saving());
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
        f.toggle();
        f.publish("retained 1");
        f.publish("retained 2");
        f.toggle();
        f.click("暂停记录");
        f.wait(Session::can_use_once);
        f.toggle();
        {
            let mut body = f.board.0.lock().unwrap();
            body.generation += 1;
            body.data = Payload {
                text: "new while paused".into(),
                html: Some("<b>new while paused</b>".into()),
                image: None,
            };
        }
        (f.signal)(NativeEvent::Changed);
        f.toggle();
        assert!(f.state().target_available());
        assert_eq!(f.state().stats(), (2, 0, 0));
        let stale = f.button("仅用一次剪贴板文字");
        f.click("仅用一次剪贴板文字");
        f.wait(|s| s.is_draft() && s.preview().is_some_and(|p| p.ready()));
        assert!(!f.state().target_available());
        assert!(f.state().transient_output() && !f.state().can_save_copy());
        assert!(!f.action(stale, Action::Click));
        assert!(!f.exposed("保留格式") && f.exposed("仅本次使用"));
        assert_eq!(f.state().output_text(), Some("new while paused"));
        assert_eq!(f.state().stats(), (3, 0, 0));
        f.click("复制纯文本");
        f.wait(|s| !s.visible && !s.busy());
        assert_eq!(f.state().stats(), (3, 1, 0));
        assert_eq!(f.state().recording, Recording::Paused);
        assert_eq!(f.state().count(), 2);
        f.toggle();
        assert!(!f.exposed("new while paused") && f.state().row(0).is_none());
        f.click("从下一次复制继续记录");
        f.wait(Session::primed);
        assert_eq!(f.state().stats(), (3, 1, 0));
        assert_eq!(f.state().count(), 2);
    }
}
