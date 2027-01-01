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
