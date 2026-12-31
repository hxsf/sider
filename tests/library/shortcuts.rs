//! The recording preference and the history grant must remain independent.
use super::*;

fn launch(choice: Option<Key>, occupied: Option<Key>, missing_tray: bool) -> Rig {
    let ui = thread::current();
    let app = Session::start_panel_fixture(cpui::Waker::new(move || ui.unpark()), choice).unwrap();
    let (host, signal) = STARTED.take().unwrap();
    host.0.lock().unwrap().occupied_key = occupied;
    host.0.lock().unwrap().missing_tray = missing_tray;
    let mut rig = Rig { app, host, signal };
    assert!(rig.app.library_loading());
    assert!(rig.app.panel_key.is_none());
    rig.settle();
    assert_eq!(rig.app.recording, Recording::Off);
    assert!(!rig.app.is_saved() && !rig.watching());
    assert_eq!(rig.app.stats(), (0, 0, 0));
    rig
}

#[test]
fn first_run_and_temporary_history_save_only_the_panel_choice() {
    let mut rig = Rig::new();
    let chosen = Key::new(Key::CTRL | Key::SHIFT, 'v').unwrap();
    rig.app.set_binding(Binding::Panel, Some(chosen)).unwrap();
    assert!(rig.app.is_saving() && !rig.app.is_saved());
    rig.settle();
    assert!(!rig.watching() && rig.app.panel_shortcut_note().is_none());
    assert_eq!(rig.app.panel_key, Some(chosen));
    assert_eq!(rig.app.stats(), (0, 0, 0));

    rig.app.set_recording(Recording::On);
    rig.until(Session::primed);
    rig.publish("only this session");
    let old_starts = rig.host.0.lock().unwrap().starts;
    rig.app.set_binding(Binding::Panel, None).unwrap();
    assert!(rig.app.is_saving());
    rig.settle();
    assert_eq!(rig.app.count(), 1);
    assert_eq!(rig.app.panel_key, None);
    assert_eq!(rig.host.0.lock().unwrap().starts, old_starts);
    assert!(rig.watching() && !rig.app.is_saved());
    assert_eq!(rig.app.stats(), (1, 0, 0));
    rig.enable();
    assert_eq!(rig.app.count(), 0);
    assert_eq!(rig.app.panel_key, None);
    assert_eq!(rig.app.direct_key, None);
    assert_eq!(launch(None, None, false).app.panel_key, None);
}

#[test]
fn an_occupied_startup_choice_survives_controls_until_explicitly_replaced() {
    let desired = Key::new(Key::CTRL | Key::SHIFT, '7').unwrap();
    let mut rig = launch(Some(desired), Some(desired), false);
    assert_eq!(rig.app.panel_key, Some(Key::DEFAULT_PANEL));
    assert!(rig.app.panel_shortcut_note().is_some());
    assert_eq!(
        rig.app.set_binding(Binding::Panel, Some(desired)),
        Err(Fault::Conflict)
    );
    assert!(!rig.app.is_saving());
    assert_eq!(rig.app.panel_key, Some(Key::DEFAULT_PANEL));

    // Starting/stopping the library and pausing capture all persist controls.
    // None of them is an instruction to keep the temporary fallback key.
    rig.enable();
    rig.app.set_recording(Recording::Paused);
    rig.settle();
    assert!(rig.app.panel_shortcut_note().is_some());
    rig.app.set_recording(Recording::Off);
    rig.settle();
    assert_eq!(rig.app.panel_key, Some(Key::DEFAULT_PANEL));
    rig.host.0.lock().unwrap().occupied_key = None;
    rig.enable();
    assert_eq!(rig.app.panel_key, Some(desired));
    assert!(rig.app.panel_shortcut_note().is_none());
    let replacement = Key::new(Key::ALT, '/').unwrap();
    rig.app
        .set_binding(Binding::Panel, Some(replacement))
        .unwrap();
    rig.settle();
    assert_eq!(rig.app.panel_key, Some(replacement));
    assert_eq!(rig.app.stats(), (0, 0, 0));
}

#[test]
fn an_explicit_save_can_keep_a_working_fallback_or_confirm_no_key() {
    for (occupied, active) in [
        (Key::K, Some(Key::DEFAULT_PANEL)),
        (Key::DEFAULT_PANEL, None),
    ] {
        let mut rig = launch(Some(occupied), Some(occupied), false);
        assert_eq!(rig.app.panel_key, active);
        assert!(rig.app.can_resave_panel_key());
        rig.app.begin_recording_key(Binding::Panel).unwrap();
        rig.app.end_recording_key();
        assert!(rig.app.can_resave_panel_key() && !rig.app.is_saving());
        rig.app.begin_recording_key(Binding::Panel).unwrap();
        rig.app.set_binding(Binding::Panel, active).unwrap();
        rig.app.end_recording_key();
        rig.settle();
        assert!(!rig.app.can_resave_panel_key() && rig.app.panel_shortcut_note().is_none());
        // Once the old registration becomes available, a new settings
        // snapshot must keep the explicitly saved fallback.
        rig.host.0.lock().unwrap().occupied_key = None;
        rig.enable();
        assert_eq!(rig.app.panel_key, active);
        assert_eq!(rig.app.stats(), (0, 0, 0));
    }
}

#[test]
fn no_tray_preserves_access_without_turning_the_fallback_into_a_preference() {
    let mut rig = launch(None, None, true);
    assert_eq!(rig.app.panel_key, Some(Key::DEFAULT_PANEL));
    assert!(rig.app.can_hide() && rig.app.panel_shortcut_note().is_some());
    assert_eq!(
        rig.app.set_binding(Binding::Panel, None),
        Err(Fault::Denied)
    );
    assert_eq!(rig.app.panel_key, Some(Key::DEFAULT_PANEL));
    rig.host.0.lock().unwrap().missing_tray = false;
    rig.enable();
    assert!(rig.app.panel_key.is_none() && rig.app.can_hide());
    assert!(rig.app.panel_shortcut_note().is_none());

    let mut no_entry = launch(None, Some(Key::DEFAULT_PANEL), true);
    assert!(!no_entry.app.can_hide() && !no_entry.app.request_hide());
    assert!(no_entry.app.visible);
    no_entry
        .app
        .set_binding(Binding::Panel, Some(Key::B))
        .unwrap();
    no_entry.settle();
    assert!(no_entry.app.can_hide());
    assert!(no_entry.app.panel_shortcut_note().is_none());
}
