//! A numbered paste belongs to the card area and to a single key gesture.
use super::*;

#[test]
fn t11_a_focused_copy_button_does_not_grant_a_numbered_paste() {
    let mut f = instant(1244., true);
    assert!(f.exposed("松开后粘贴到原窗口"));
    let copy = f.button("复制纯文本");
    assert!(f.action(copy, Action::Focus));
    f.frame();
    assert_eq!(f.ctx.accessibility().focus, copy);
    let advertised = f.exposed("松开后粘贴到原窗口");

    f.ctx.input.push_test_digit(2);
    f.frame();
    untouched(&f);
    assert!(!advertised, "direct paste advertised outside the card area");
    f.board.0.lock().unwrap().held = false;
    f.frame();
    untouched(&f);
}

#[test]
fn t11_a_fresh_second_digit_cancels_the_first_wait_without_arming_another() {
    for redraw_first in [false, true] {
        let mut f = instant(1244., true);
        let first_choice = f.state().matching()[1];
        f.ctx.input.command = true;
        f.ctx.input.push_test_digit(2);
        f.frame();
        assert_eq!(f.state().selected.entry(), Some(first_choice));
        assert!(f.state().busy() && f.state().visible);

        // Keep the modifier down between two distinct main-row presses.
        f.ctx.input.push_test_digit(1);
        if redraw_first {
            // Native redraw can consume the input before the next App::update.
            let out = f.ctx.frame(&mut f.surface, &mut f.shell);
            assert!(out.clipboard.is_none() && out.clipboard_image.is_none());
        }
        f.frame();
        untouched(&f);
        f.ctx.input.command = false;
        f.board.0.lock().unwrap().held = false;
        f.frame();
        untouched(&f);
    }
}

#[test]
fn t11_a_brief_focus_loss_does_not_restore_a_held_confirmation() {
    let mut f = instant(1244., true);
    f.ctx.input.push_test_digit(2);
    f.frame();
    assert!(f.state().busy());
    f.ctx.set_window_focused(false);
    f.ctx.set_window_focused(true);
    f.frame();
    untouched(&f);
}

// The AppKit smoke and flow drivers locate a visible label, then press the
// card through its real hit area in one frame. No native key focus is required.
fn position(f: &Fixture, label: &str) -> NodeId {
    let tree = f.ctx.accessibility();
    let mut nodes = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::Label && n.label() == Some(label));
    let (id, node) = nodes.next().unwrap_or_else(|| panic!("missing {label}"));
    assert!(nodes.next().is_none(), "duplicate {label}");
    // AppKit and UI Automation can choose different properties as a
    // static label's spoken text. Neither may be the application name.
    assert_eq!(node.value(), Some(label));
    let rect = node.bounds().unwrap();
    assert!(rect.width() > 0. && rect.height() > 0.);
    *id
}

fn distinct_source(f: &Fixture, name: &str) {
    assert!(
        f.ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.role() == Role::Label
                && n.value() == Some(name)
                && n.label().is_none_or(|label| label == name)
                && n.bounds()
                    .is_some_and(|b| b.width() > 0. && b.height() > 0.)
        }),
        "no independently readable source for {name}"
    );
}

#[test]
fn unfocused_shelf_keeps_live_card_ordinals_without_promising_shortcuts() {
    for dark in [false, true] {
        let mut f = Fixture::new(1888., 324.);
        f.click("开启本次记录");
        f.wait(Session::primed);
        f.toggle();
        f.board.0.lock().unwrap().origin = Origin::Verified("TextEdit".into());
        f.publish("older");
        f.board.0.lock().unwrap().origin = Origin::Verified("Notes".into());
        f.publish("newer");
        f.ctx.set_window_focused(false);
        f.toggle();
        f.shell.panel.search_mode = dark;
        f.frame();
        assert!(f.state().visible && !f.exposed("下一条"));
        let ids = f.state().matching().to_vec();
        assert_eq!(f.state().selected.entry(), Some(ids[0]));
        let other = position(&f, "本屏第 2 张");
        position(&f, "本屏第 1 张，已选中");
        distinct_source(&f, "TextEdit");
        distinct_source(&f, "Notes");
        assert!(!f.exposed(&format!("{} 选中", Shortcut::command('2'))));
        assert!(!f.exposed("只选中，不复制或粘贴") && !f.exposed("松开后粘贴到原窗口"));
        let tree = f.ctx.accessibility();
        let (_, node) = tree.nodes.iter().find(|(id, _)| *id == other).unwrap();
        assert_eq!(node.value(), Some("本屏第 2 张"));
        let rect = node.bounds().unwrap();
        f.ctx.input.pointer = Some((
            ((rect.x0 + rect.x1) / 2.) as f32,
            ((rect.y0 + rect.y1) / 2.) as f32,
        ));
        f.ctx.input.pressed = true;
        f.ctx.input.released = true;
        f.frame();
        f.frame();
        assert_eq!(f.state().selected.entry(), Some(ids[1]));
        position(&f, "本屏第 1 张");
        position(&f, "本屏第 2 张，已选中");
        assert!(f.exposed("TextEdit") && f.exposed("Notes"));
        f.ctx.set_window_focused(true);
        f.frame();
        position(&f, "本屏第 2 张，已选中");
        assert!(f.exposed(&format!("{} 选中", Shortcut::command('1'))));
        distinct_source(&f, "TextEdit");
        chord(&mut f, '1');
        assert_eq!(f.state().selected.entry(), Some(ids[0]));
        let mods = if cfg!(target_os = "macos") {
            Key::CMD
        } else {
            Key::CTRL
        };
        f.shell
            .session
            .as_mut()
            .unwrap()
            .set_binding(Binding::Panel, Some(Key::new(mods, '2').unwrap()))
            .unwrap();
        f.frame();
        position(&f, "本屏第 1 张，已选中");
        position(&f, "本屏第 2 张");
        assert!(!f.exposed(&format!("{} 选中", Shortcut::command('2'))));
        chord(&mut f, '2');
        assert_eq!(f.state().selected.entry(), Some(ids[0]));
        untouched(&f);
    }
}
