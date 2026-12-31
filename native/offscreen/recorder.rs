//! Explicit, local shortcut recording. All global events and release probes
//! in this fixture are simulated. No host keyboard or clipboard is accessed.
use super::*;

const PANEL: &str = "录制面板快捷键";
const DIRECT: &str = "录制直接增强快捷键";
const SAVE: &str = "保存快捷键";

fn press(f: &mut Fixture, shortcut: Shortcut) {
    f.ctx.input.push_shortcut(shortcut);
    f.frame();
}

fn disabled(f: &Fixture, label: &str) -> bool {
    f.ctx
        .accessibility()
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(label) && n.role() == Role::Button && n.is_disabled())
}

fn untouched(f: &Fixture) {
    assert!(f.state().visible && !f.state().busy() && f.state().query.is_empty());
    assert_eq!(f.state().stats(), (0, 0, 0));
    assert_eq!((f.state().sent_count, f.state().verified_writes()), (0, 0));
    assert_eq!(f.board.0.lock().unwrap().generation, 1);
}

#[test]
fn only_a_reviewed_released_chord_replaces_the_old_binding() {
    for (w, h) in [(1000., 460.), (768., 324.), (360., 300.)] {
        let mut f = Fixture::new(w, h);
        let original = Some(Key::DEFAULT_PANEL);
        f.click(PANEL);
        assert!(disabled(&f, SAVE) && f.exposed("正在录制"));
        f.board.0.lock().unwrap().held = true;
        press(&mut f, Shortcut::new('b').ctrl().alt());
        assert!(f.exposed("等待松键") && disabled(&f, SAVE));
        f.key(InputKey::Enter);
        assert_eq!(f.state().panel_key, original);
        f.board.0.lock().unwrap().held = false;
        f.frame();
        assert!(f.exposed("待保存"));
        let old = f.button(SAVE);
        f.click("重新录制");
        assert!(!f.action(old, Action::Click) && disabled(&f, SAVE));
        f.ctx.input.push_shortcut(Shortcut::new('k').ctrl().alt());
        f.key(InputKey::Enter);
        assert_eq!(f.state().panel_key, original);
        assert!(f.state().recording_key().is_some());
        f.click(SAVE);
        assert_eq!(f.state().panel_key, Some(Key::K));
        assert!(f.state().recording_key().is_none());
        f.click(PANEL);
        f.click("停用快捷键");
        assert!(f.exposed("未绑定"));
        f.click(SAVE);
        assert_eq!(f.state().panel_key, None);
        f.click(PANEL);
        f.click("恢复默认");
        f.click(SAVE);
        assert_eq!(f.state().panel_key, original);
        assert_eq!(f.state().recording, Recording::Off);
        untouched(&f);
    }
}

#[test]
fn reserved_keys_mixed_input_and_lost_focus_cannot_change_a_shortcut() {
    let mut f = Fixture::new(768., 324.);
    f.click(PANEL);
    for key in [
        Shortcut::command('v'),
        Shortcut::command('c'),
        Shortcut::new('a'),
        Shortcut::new('z').shift(),
    ] {
        press(&mut f, key);
        assert!(disabled(&f, SAVE) && f.exposed("请重新录制"));
        assert_eq!(f.state().panel_key, Some(Key::DEFAULT_PANEL));
        untouched(&f);
    }
    f.ctx.input.push_shortcut(Shortcut::new('b').ctrl().alt());
    press(&mut f, Shortcut::new('h').ctrl().alt());
    assert!(disabled(&f, SAVE) && f.exposed("一次只按一个主键"));
    let custom = Shortcut::command('v').shift();
    press(&mut f, custom);
    let save = f.button(SAVE);
    assert!(f.action(save, Action::Click));
    f.key(InputKey::Escape);
    assert!(!f.action(save, Action::Click));
    assert_eq!(f.state().panel_key, Some(Key::DEFAULT_PANEL));
    f.click(PANEL);
    press(&mut f, custom);
    let save = f.button(SAVE);
    f.ctx.set_window_focused(false);
    f.key(InputKey::Enter);
    assert!(f.state().recording_key().is_none());
    assert_eq!(f.state().panel_key, Some(Key::DEFAULT_PANEL));
    f.ctx.set_window_focused(true);
    f.frame();
    assert!(!f.action(save, Action::Click) && !f.exposed("正在录制"));
    untouched(&f);
}

#[test]
fn retrying_a_failed_preference_write_requires_a_fresh_explicit_save() {
    for (active, action) in [(Some(Key::DEFAULT_PANEL), "恢复默认"), (None, "停用快捷键")]
    {
        let mut f = Fixture::new_library(1000., 460.);
        let app = f.shell.session.as_mut().unwrap();
        // Withhold pump() until a real startup-preference request hits the
        // pending limit. Earlier successful replies cannot clear this error.
        for _ in 0..32 {
            app.set_binding(Binding::Panel, Some(Key::K)).unwrap();
            app.set_binding(Binding::Panel, active).unwrap();
            if app.panel_shortcut_note().is_some() {
                break;
            }
        }
        f.wait(|s| !s.is_saving());
        assert!(f.state().panel_shortcut_note().is_some());
        assert_eq!(f.state().panel_key, active);
        f.click(PANEL);
        f.click(action);
        assert!(f.exposed("待保存"));
        let cancelled = f.button(SAVE);
        f.key(InputKey::Escape);
        assert!(!f.action(cancelled, Action::Click));
        assert!(f.state().can_resave_panel_key() && !f.state().is_saving());
        f.click(PANEL);
        f.click(action);
        f.key(InputKey::Enter);
        f.wait(|s| !s.is_saving());
        assert_eq!(f.state().panel_key, active);
        assert!(f.state().panel_shortcut_note().is_none());
        assert!(f.state().recording_key().is_none() && !f.state().can_resave_panel_key());
        f.click(PANEL);
        if active.is_some() {
            f.click(action);
            assert!(disabled(&f, SAVE));
        } else {
            assert!(disabled(&f, action));
        }
        untouched(&f);
    }
}

#[test]
fn keyboard_navigation_and_recording_do_not_leak_to_the_welcome_page() {
    for (w, h) in [(1000., 460.), (360., 300.)] {
        let mut f = Fixture::new(w, h);
        assert!(f.action(f.button(PANEL), Action::Focus));
        f.frame();
        f.key(InputKey::Enter);
        assert_eq!(f.state().recording_key(), Some(Binding::Panel));
        press(&mut f, Shortcut::command('v').shift());
        let mods = if cfg!(target_os = "macos") {
            Key::CMD
        } else {
            Key::CTRL
        };
        let expected = Key::new(mods | Key::SHIFT, 'v').unwrap();
        for part in expected.display_parts() {
            assert!(f.exposed(&part));
        }
        let save = f.button(SAVE);
        for _ in 0..6 {
            if f.ctx.accessibility().focus == save {
                break;
            }
            f.key(InputKey::Tab);
        }
        assert_eq!(f.ctx.accessibility().focus, save);
        f.key(InputKey::Enter);
        assert_eq!(f.state().panel_key, Some(expected));
        assert_eq!(f.state().recording, Recording::Off);
        f.click(PANEL);
        press(&mut f, Shortcut::new('j').ctrl().alt());
        f.key(InputKey::Escape);
        assert_eq!(f.state().panel_key, Some(expected));
        untouched(&f);
    }
}

#[cfg(not(target_os = "linux"))]
fn direct(w: f32, h: f32) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(Session::primed);
    f.click("偏好设置");
    if h < 420. {
        f.ctx.input.pointer = Some((w - 140., 160.));
        f.ctx.input.scroll = 500.;
        f.frame();
    }
    f.click(DIRECT);
    assert_eq!(f.state().recording_key(), Some(Binding::Direct));
    f
}

#[cfg(not(target_os = "linux"))]
#[test]
fn registered_chords_are_candidates_and_conflict_keeps_both_old_keys() {
    for (w, h) in [(1000., 460.), (768., 324.), (360., 300.)] {
        let mut f = direct(w, h);
        press(&mut f, Shortcut::new('b').ctrl().alt());
        f.click(SAVE);
        assert_eq!(f.state().direct_key, Some(Key::B));
        if h < 420. {
            f.ctx.input.pointer = Some((w - 140., 160.));
            f.ctx.input.scroll = 500.;
            f.frame();
        }
        f.click(DIRECT);
        (f.signal)(NativeEvent::Recorded(Key::DEFAULT_PANEL));
        f.frame();
        f.click(SAVE);
        assert!(f.exposed("原设置未变") && disabled(&f, SAVE));
        assert_eq!(f.state().panel_key, Some(Key::DEFAULT_PANEL));
        assert_eq!(f.state().direct_key, Some(Key::B));
        assert_eq!(f.state().recording_key(), Some(Binding::Direct));
        f.click("重新录制");
        press(&mut f, Shortcut::new('j').ctrl().alt());
        f.click(SAVE);
        assert_eq!(f.state().direct_key, Some(Key::J));
        untouched(&f);
    }
}

#[test]
#[ignore = "exports synthetic recorder states to a new CLIPLOOM_RECORDER_REVIEW directory"]
fn export_recorder_ui() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_RECORDER_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (label, w, h) in [
        ("wide", 1000., 460.),
        ("compact", 768., 324.),
        ("narrow", 360., 300.),
    ] {
        let shot =
            |f: &mut Fixture, page: &str| super::review::save(f, &dir, &format!("{label}-{page}"));
        let mut f = Fixture::new(w, h);
        shot(&mut f, "start");
        f.click(PANEL);
        shot(&mut f, "listen");
        press(&mut f, Shortcut::command('k').alt().shift());
        shot(&mut f, "proposal");
        press(&mut f, Shortcut::command('v'));
        shot(&mut f, "reserved");
        untouched(&f);
        #[cfg(not(target_os = "linux"))]
        {
            let mut f = direct(w, h);
            (f.signal)(NativeEvent::Recorded(Key::DEFAULT_PANEL));
            f.frame();
            f.click(SAVE);
            shot(&mut f, "conflict");
            untouched(&f);
        }
    }
}
