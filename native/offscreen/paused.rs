use super::*;

mod recovery;

fn panel(w: f32, h: f32) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(Session::primed);
    f.toggle();
    f.publish("earlier-history-item");
    f.shell
        .session
        .as_mut()
        .unwrap()
        .set_recording(Recording::Paused);
    {
        let mut state = f.board.0.lock().unwrap();
        state.held = true;
        state.generation += 1;
        state.data = Payload::plain("  synthetic-current  ");
    }
    f.toggle();
    assert!(f.state().can_ask_direct_once());
    f
}

#[test]
fn short_question_keeps_the_destination_visible_when_it_fits() {
    let mut f = panel(630., 300.);
    f.toggle();
    let generation = f.board.0.lock().unwrap().generation;
    (f.signal)(NativeEvent::Panel(Invocation {
        generation: Some(generation),
        target: Some(Target {
            token: 2,
            app: "Cliploom Test Receiver".into(),
        }),
    }));
    f.frame();
    f.click("直接增强一次");
    assert!(f.exposed("粘贴到 Cliploom Test Receiver"));
    f.button("仅读取并粘贴这一次");
    f.key(InputKey::Escape);
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn t14_t26_separate_question_has_no_read_or_auto_confirmation_and_escape_drops_approval() {
    for (w, h) in [(360., 360.), (640., 324.), (768., 324.), (1244., 324.)] {
        let mut f = panel(w, h);
        f.button("仅用一次剪贴板文字");
        f.click("直接增强一次");
        assert_eq!(f.state().screen, Screen::ConfirmOnce);
        assert!(!f.exposed("earlier-history-item") && !f.exposed("synthetic-current"));
        f.key(InputKey::Enter);
        assert!(!f.state().busy());
        assert_eq!(f.state().stats(), (1, 0, 0));
        let stale = f.button("仅读取并粘贴这一次");
        f.key(InputKey::Escape);
        assert!(!f.state().visible);
        f.toggle();
        f.click("直接增强一次");
        assert!(!f.action(stale, Action::Click));
        f.click("仅读取并粘贴这一次");
        assert!(f.state().busy());
        assert_eq!(f.state().stats(), (1, 0, 0));
        f.key(InputKey::Escape);
        assert!(!f.state().busy());
        assert!(!f.state().visible);
        f.toggle();
        assert_eq!(f.state().matching().len(), 1);
        assert!(f.exposed("earlier-history-item"));
        assert_eq!(f.state().sent_count, 0);
        assert_eq!(f.state().recording, Recording::Paused);
    }
}

#[test]
#[ignore = "explicit synthetic paused panel review"]
fn export() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_PAUSE_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("narrow", 360., 360.),
        ("short", 640., 324.),
        ("medium", 768., 324.),
        ("wide", 1244., 324.),
        ("window", 630., 300.),
        ("threshold", 746., 324.),
        ("outer", 915., 324.),
        ("desktop", 1000., 324.),
        ("lower", 1070., 324.),
    ] {
        let mut f = panel(w, h);
        super::review::save(&mut f, &dir, &format!("{name}-panel"));
        f.click("直接增强一次");
        super::review::save(&mut f, &dir, name);
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}
