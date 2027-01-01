//! F12. Logical shortcuts select. A matching native press on an eligible,
//! already displayed plain card may request paste after release.
use super::*;
mod guard;

fn ready(w: f32, send: bool) -> Fixture {
    let mut f = Fixture::new(w, if w < 700. { 360. } else { 324. });
    f.click("开启本次记录");
    f.wait(Session::primed);
    if send {
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
        f.board.0.lock().unwrap().held = true;
    }
    f.toggle();
    for n in 1..=9 {
        f.publish(&format!("合成记录 {n}"));
    }
    f.toggle();
    assert_eq!(f.state().target_available(), send);
    f
}

fn chord(f: &mut Fixture, key: char) {
    f.ctx.input.push_shortcut(Shortcut::command(key));
    f.frame();
}

fn untouched(f: &Fixture) {
    assert!(!f.state().busy() && f.state().verified_writes() == 0);
    assert_eq!((f.state().stats().1, f.state().sent_count), (0, 0));
}

#[test]
fn card_numbers_only_select_visible_events_with_and_without_a_target() {
    for (w, last) in [(360., 1), (640., 3), (768., 3), (1680., 7)] {
        let mut f = ready(w, w != 768.);
        let ids = f.state().matching().to_vec();
        let old_copy = f.button("复制纯文本");
        for n in 1..=last {
            let c = char::from(b'0' + n as u8);
            assert!(f.exposed(&format!("{} 选中", Shortcut::command(c))));
            chord(&mut f, c);
            assert_eq!(f.state().selected.entry(), Some(ids[n - 1]));
            assert!(f.exposed(&format!("本屏第 {n} 张，已选中")));
            untouched(&f);
        }
        assert!(!f.exposed("直贴"));
        chord(&mut f, char::from(b'1' + last as u8));
        assert_eq!(f.state().selected.entry(), Some(ids[last - 1]));
        if last > 1 {
            assert!(!f.action(old_copy, Action::Click));
        }
        untouched(&f);
        if w == 768. {
            f.click("复制纯文本");
            f.wait(|s| !s.busy() && s.verified_writes() == 1);
            assert!(f.board.0.lock().unwrap().data.text == "合成记录 7");
        }
    }
}

#[test]
fn held_digit_never_remaps_after_navigation_or_refresh() {
    let mut f = ready(768., true);
    f.ctx.input.command = true;
    chord(&mut f, '1');
    let original = f.state().selected.ready();
    chord(&mut f, '1');
    assert_eq!(f.state().selected.ready(), original);
    for _ in 0..3 {
        f.key(InputKey::Right);
    }
    f.frame();
    let fourth = f.state().selected.ready();
    assert_eq!(fourth.unwrap().entry, f.state().matching()[3]);
    chord(&mut f, '1');
    assert_eq!(f.state().selected.ready(), fourth);
    f.ctx.input.command = false;
    f.frame();
    chord(&mut f, '1');
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
    let old = f.state().matching()[2];
    f.publish("newer");
    chord(&mut f, '2');
    assert_eq!(f.state().selected.entry(), Some(old));
    f.key(InputKey::Left);
    f.key(InputKey::Left);
    f.frame();
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[0]));
    // Deliver the first chord while a different page is being laid out.
    f.shell.session.as_mut().unwrap().refresh();
    chord(&mut f, '3');
    assert!(f.state().selected.ready().is_none());
    chord(&mut f, '3');
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[2]));
    untouched(&f);
}

#[test]
fn a_mixed_digit_batch_never_confirms_the_previous_card_or_activates_a_focused_button() {
    for key in [InputKey::Enter, InputKey::Space] {
        for tab in [false, true] {
            let mut f = ready(768., true);
            if !tab {
                assert!(f.action(f.button("复制纯文本"), Action::Focus));
                f.frame();
            }
            let old = f.state().selected.ready();
            f.ctx.input.push_shortcut(Shortcut::command('3'));
            if tab {
                f.ctx.input.push_shortcut(Shortcut::new(InputKey::Tab));
            }
            f.key(key);
            f.frame();
            assert_eq!(f.state().screen, Screen::Cards);
            if tab && key == InputKey::Space {
                // Tab moved focus to Search. Its text space survives even
                // though neither the digit nor the activation may escape it.
                f.wait(|s| !s.searching());
                assert_eq!(f.state().query, " ");
                assert!(f.state().selected.ready().is_none());
                assert_eq!(
                    f.ctx.accessibility().focus,
                    f.control(Role::TextInput, "搜索文字或来源")
                );
                f.key(InputKey::Enter);
                assert_eq!(f.state().selected.entry(), old.map(|v| v.entry));
            } else {
                assert_eq!(f.state().selected.ready(), old);
            }
            untouched(&f);
            // A later, explicit activation of Copy is still a new intent.
            assert!(f.action(f.button("复制纯文本"), Action::Focus));
            f.frame();
            f.key(InputKey::Enter);
            f.wait(|s| !s.busy() && s.verified_writes() == 1);
            assert!(f.board.0.lock().unwrap().data.text == "合成记录 9");
        }
    }
}

#[test]
fn imes_other_modifiers_search_and_lost_focus_cannot_select_a_card() {
    let mut f = ready(768., true);
    let old = f.state().selected.ready();
    f.ctx.input.preedit.push_str("候选");
    chord(&mut f, '2');
    f.ctx.input.preedit.clear();
    chord(&mut f, '2');
    assert_eq!(f.state().selected.ready(), old);
    for key in [Shortcut::command('2').shift(), Shortcut::command('2').alt()] {
        f.ctx.input.push_shortcut(key);
        f.frame();
    }
    f.ctx.input.push_shortcut(Shortcut::command('2'));
    chord(&mut f, '3');
    assert_eq!(f.state().selected.ready(), old);
    chord(&mut f, 'f');
    chord(&mut f, '2');
    assert_eq!(
        f.ctx.accessibility().focus,
        f.control(Role::TextInput, "搜索文字或来源")
    );
    assert_eq!(f.state().selected.ready(), old);
    f.ctx.input.text.push('3');
    f.wait(|s| !s.searching() && s.query == "3");
    assert!(f.state().selected.ready().is_none());
    f.ctx.set_window_focused(false);
    chord(&mut f, '1');
    assert!(!f.state().visible && f.state().selected.ready().is_none());
    untouched(&f);
}

#[test]
fn card_numbers_are_inactive_in_the_archive_editor_and_template() {
    let mut f = ready(768., true);
    f.click("资料库");
    let selected = f.state().selected.ready();
    chord(&mut f, '3');
    assert_eq!(f.state().selected.ready(), selected);
    assert!(f.state().in_archive());
    f.click("返回快捷面板");
    f.click("手动录入");
    f.ctx.input.text.push_str("draft");
    f.frame();
    chord(&mut f, '2');
    assert!(f.state().editing_copy() && f.exposed("draft"));
    f.click("取消");
    f.key(InputKey::Space);
    assert_eq!(f.state().screen, Screen::Preview);
    f.click("套用模板");
    let selected = f.state().selected.entry();
    chord(&mut f, '3');
    assert!(f.state().trying_template());
    assert_eq!(f.state().selected.entry(), selected);
    untouched(&f);
}

#[test]
#[ignore = "exports synthetic cards to a new CLIPLOOM_DIGIT_REVIEW directory"]
fn export_digit_ui() {
    let dir =
        std::path::PathBuf::from(std::env::var_os("CLIPLOOM_DIGIT_REVIEW").expect("new directory"));
    std::fs::create_dir(&dir).unwrap();
    for (name, w) in [
        ("narrow", 360.),
        ("compact", 640.),
        ("medium", 768.),
        ("wide", 1680.),
    ] {
        let mut f = ready(w, false);
        chord(&mut f, if w > 360. { '3' } else { '1' });
        super::review::save(&mut f, &dir, name);
        untouched(&f);
    }
}

#[test]
fn wheel_and_trackpad_snap_to_visible_cards_without_writing_or_selecting_after_refresh() {
    let mut f = ready(1312., true);
    let ids = f.state().matching().to_vec();
    f.ctx.input.pointer = Some((80., 135.));
    f.frame();
    let wheel = |f: &mut Fixture, notch: bool, x: f32, y: f32| {
        f.ctx.input.scroll_notches = notch;
        f.ctx.input.scroll_x = x;
        f.ctx.input.scroll = y;
        f.frame();
    };
    wheel(&mut f, true, 0., 18.);
    assert_eq!(f.state().selected.entry(), Some(ids[1]));
    wheel(&mut f, false, 40., 0.);
    assert_eq!(f.state().selected.entry(), Some(ids[1]));
    wheel(&mut f, false, 58., 0.);
    assert_eq!(f.state().selected.entry(), Some(ids[2]));
    f.frame();
    chord(&mut f, '5');
    assert_eq!(f.state().selected.entry(), Some(ids[6]));
    wheel(&mut f, true, 0., -18.);
    assert_eq!(f.state().selected.entry(), Some(ids[5]));
    f.shell.session.as_mut().unwrap().refresh();
    f.frame();
    wheel(&mut f, true, 0., 18.);
    assert!(f.state().selected.entry().is_none());
    f.frame();
    untouched(&f);
}

#[test]
fn an_ultrawide_shelf_keeps_card_ten_accessible_without_reusing_another_number() {
    let mut f = ready(2528., true);
    f.toggle();
    f.publish("wide 10");
    f.publish("wide 11");
    f.toggle();
    let ids = f.state().matching().to_vec();
    assert_eq!(ids.len(), 11);
    assert!(f.exposed(&format!("{} 选中", Shortcut::command('9'))));
    chord(&mut f, '9');
    assert_eq!(f.state().selected.entry(), Some(ids[8]));
    chord(&mut f, '0');
    assert_eq!(f.state().selected.entry(), Some(ids[8]));
    f.key(InputKey::Right);
    assert_eq!(f.state().selected.entry(), Some(ids[9]));
    f.key(InputKey::Right);
    assert_eq!(f.state().selected.entry(), Some(ids[10]));
    f.frame();
    chord(&mut f, '1');
    assert_eq!(f.state().selected.entry(), Some(ids[1]));
    untouched(&f);
}

fn instant(w: f32, send: bool) -> Fixture {
    let mut f = Fixture::new(w, if w < 746. { 360. } else { 324. });
    f.click("开启本次记录");
    f.wait(Session::primed);
    if send {
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
    }
    f.toggle();
    f.publish("保留格式的文字");
    for i in 1..=2 {
        let mut board = f.board.0.lock().unwrap();
        board.data = Payload::plain(format!("纯文本记录 {i}"));
        board.generation += 1;
        board.own = false;
        drop(board);
        (f.signal)(NativeEvent::Changed);
        f.wait(|s| s.count() == i + 1);
    }
    f.board.0.lock().unwrap().held = true;
    f.toggle();
    f.frame();
    f.frame();
    f
}

#[test]
fn t11_only_attested_physical_digits_start_a_displayed_plain_card() {
    for (w, n) in [(360., 1), (768., 2), (1244., 2)] {
        let mut f = instant(w, true);
        assert!(f.exposed("松开后粘贴到原窗口"), "{w}");
        let id = f.state().matching()[n - 1];
        f.ctx.input.push_test_digit(n as u8);
        f.frame();
        assert_eq!(f.state().selected.entry(), Some(id));
        assert!(f.state().busy() && f.state().visible, "{w}");
        f.key(InputKey::Escape);
        untouched(&f);
    }
}

#[test]
fn t11_an_ordinary_chord_mixed_input_or_changed_generation_never_becomes_a_direct_paste() {
    for reason in 0..6 {
        let mut f = instant(1244., reason != 0);
        let n = if reason == 1 { 3 } else { 2 };
        if reason == 0 {
            assert!(!f.exposed("松开后粘贴到原窗口"));
        }
        if reason == 2 {
            f.board.0.lock().unwrap().generation += 1;
        }
        if reason == 3 {
            f.ctx.input.preedit = "拼音".into();
        }
        if reason == 5 {
            f.ctx.input.push_shortcut(Shortcut::new(InputKey::Enter));
        }
        if reason == 4 {
            chord(&mut f, '2')
        } else {
            f.ctx.input.push_test_digit(n);
            f.frame();
        }
        untouched(&f);
        if matches!(reason, 0 | 1 | 2 | 4) {
            assert_eq!(
                f.state().selected.entry(),
                Some(f.state().matching()[usize::from(n) - 1])
            );
        }
        f.frame();
        untouched(&f);
    }
}

#[test]
#[ignore = "explicit synthetic numbered card review"]
fn export_reviewed_digits() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_DIGIT_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (name, w) in [
        ("narrow", 360.),
        ("compact", 746.),
        ("medium", 994.),
        ("wide", 1244.),
    ] {
        let mut f = instant(w, true);
        super::review::save(&mut f, &dir, name);
        untouched(&f);
    }
}
