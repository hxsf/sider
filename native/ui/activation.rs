//! CPUI can report modified Return or Space as an ordinary editing key.
//! Suppress that activation before any focused button or panel can claim it.
//! Keep committed text (including spaces) and the next fresh plain press.
//! CPUI's Input::hold_later applies the same rule before replay loses modifiers.
use cpui::{Key, Shortcut, Ui};

pub(super) fn guard(ui: &mut Ui<'_>) {
    for key in [Key::Enter, Key::Space] {
        let plain = Shortcut::new(key);
        if ui
            .input()
            .shortcuts
            .iter()
            .any(|s| s.key == plain.key && *s != plain)
        {
            ui.take_key(key);
        }
    }
}
