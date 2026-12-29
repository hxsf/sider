//! CPUI reports modified Return both as a shortcut and as an ordinary editing
//! key. Consume it before any focused button, search or panel can claim it.
//! A mixed input batch also fails closed. A subsequent plain Return is fresh.
use cpui::{Key, Shortcut, Ui};

pub(super) fn guard(ui: &mut Ui<'_>) {
    let plain = Shortcut::new(Key::Enter);
    if ui
        .input()
        .shortcuts
        .iter()
        .any(|key| key.key == plain.key && *key != plain)
    {
        ui.take_key(Key::Enter);
    }
}
