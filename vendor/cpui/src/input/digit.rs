//! Cliploom F12. A selection shortcut may be normalized by CPUI. Only an
//! exact native press on the main digit row can also carry confirmation.
use super::{Input, Shortcut};
use crate::platform::{self, Instant};
use std::time::Duration;
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, PhysicalKey};

#[derive(Debug, Default)]
pub(super) enum Batch {
    #[default]
    Empty,
    Pending {
        number: u8,
        at: Instant,
        driver: bool,
    },
    Ready(u8),
    Blocked,
}

impl Input {
    /// The one-based main-row digit attested for this isolated input pass.
    /// A result is not a clipboard or dispatch permission. The application
    /// must still check the displayed card, recipient and key release.
    pub fn confirmed_digit(&self) -> Option<u8> {
        match self.digit {
            Batch::Ready(n) if self.recorder.is_none() && !self.request_recorder => Some(n),
            _ => None,
        }
    }

    /// Offscreen fixtures only. Exercise the same presentation and mixed
    /// input checks; ordinary push_shortcut never creates confirmation.
    #[cfg(feature = "cliploom-test-driver")]
    #[doc(hidden)]
    pub fn push_test_digit(&mut self, n: u8) {
        if !(1..=9).contains(&n) {
            self.reject_digit();
            return;
        }
        let shortcut = Shortcut::command(char::from(b'0' + n));
        self.card_key = true;
        if self.recorder.is_some() {
            self.push_shortcut(shortcut);
            return;
        }
        self.offer_digit(n, true);
        self.accept_shortcut(shortcut);
    }

    fn offer_digit(&mut self, number: u8, driver: bool) {
        self.digit = if matches!(self.digit, Batch::Empty) {
            Batch::Pending {
                number,
                at: Instant::now(),
                driver,
            }
        } else {
            Batch::Blocked
        };
    }

    pub(crate) fn reject_digit(&mut self) {
        self.digit = Batch::Blocked;
    }

    pub(crate) fn digit_pending(&self) -> bool {
        matches!(self.digit, Batch::Pending { .. })
    }

    // Check the whole batch before composition, Tab, popup and focus routing
    // can split it or remove a conflicting input.
    pub(crate) fn validate_digit(&mut self, presented: bool, native: bool) {
        let Batch::Pending { number, at, driver } = self.digit else {
            return;
        };
        let clean = presented && native != driver
            && at.elapsed() < Duration::from_millis(500)
            && self.shortcuts.as_slice() == [Shortcut::command(char::from(b'0'+number))]
            && self.keys.is_empty() && self.text.is_empty() && !self.shift
            && self.preedit.is_empty() && !self.composition_pending && !self.has_held()
            && !self.isolated_paste && self.recorder.is_none() && self.recorded.is_empty()
            && !self.cancel && !self.down && !self.pressed && !self.released && !self.secondary
            && !self.middle_pressed && !self.middle_released && !self.middle_down
            // A native touch pointer loses its position after lift, but
            // its device-kind flag can remain until a mouse moves.
            && !self.back && !self.forward && !self.touch_scroll
            && (!self.touch || native && self.pointer.is_none())
            && self.scroll == 0. && self.scroll_x == 0. && !self.scroll_began && !self.scroll_ended
            && self.scroll_at.is_none() && self.pinch.is_none()
            && self.dropped.is_empty() && self.dropped_text.is_none()
            && !self.file_hover && !self.text_hover && self.drag_ended.is_none()
            && self.file_dialog.is_none() && self.file_dialog_unavailable.is_none();
        self.digit = if clean {
            Batch::Ready(number)
        } else {
            Batch::Blocked
        };
    }
}

/// Window-local counts survive layout changes so another down cannot look
/// like the start of a gesture. Do not retain the other keys or any text.
#[derive(Default)]
pub(crate) struct PanelKeys {
    digits: u16,
    other: u16,
}

fn command() -> ModifiersState {
    if platform::apple_keys() {
        ModifiersState::SUPER
    } else {
        ModifiersState::CONTROL
    }
}

fn logical_digit(key: &Key, location: KeyLocation, mods: ModifiersState) -> Option<u8> {
    if let Key::Character(text) = key
        && let [byte @ b'1'..=b'9'] = text.as_bytes()
        && location == KeyLocation::Standard
        && mods == command()
    {
        Some(byte - b'0')
    } else {
        None
    }
}

impl PanelKeys {
    pub(crate) fn observe(
        &mut self,
        input: &mut Input,
        event: &KeyEvent,
        synthetic: bool,
        mods: ModifiersState,
    ) {
        let number = logical_digit(&event.logical_key, event.location, mods);
        self.record(
            input,
            event.physical_key,
            event.state,
            number,
            event.repeat,
            synthetic,
        );
    }

    pub(crate) fn extra_modifiers(mods: ModifiersState) -> bool {
        !mods.is_empty() && mods != command()
    }

    fn record(
        &mut self,
        input: &mut Input,
        key: PhysicalKey,
        state: ElementState,
        logical: Option<u8>,
        repeat: bool,
        synthetic: bool,
    ) {
        use KeyCode::*;
        let pressed = state == ElementState::Pressed;
        if pressed
            && !synthetic
            && !repeat
            && !matches!(
                key,
                PhysicalKey::Code(
                    SuperLeft
                        | SuperRight
                        | ControlLeft
                        | ControlRight
                        | ShiftLeft
                        | ShiftRight
                        | AltLeft
                        | AltRight
                        | Fn
                        | FnLock
                        | CapsLock
                        | NumLock
                        | ScrollLock
                )
            )
        {
            input.card_key = true;
        }
        if synthetic || repeat {
            input.reject_digit();
        }
        let digit = match key {
            PhysicalKey::Code(SuperLeft | SuperRight) if platform::apple_keys() => return,
            PhysicalKey::Code(ControlLeft | ControlRight) if !platform::apple_keys() => return,
            PhysicalKey::Code(Digit1) => 1,
            PhysicalKey::Code(Digit2) => 2,
            PhysicalKey::Code(Digit3) => 3,
            PhysicalKey::Code(Digit4) => 4,
            PhysicalKey::Code(Digit5) => 5,
            PhysicalKey::Code(Digit6) => 6,
            PhysicalKey::Code(Digit7) => 7,
            PhysicalKey::Code(Digit8) => 8,
            PhysicalKey::Code(Digit9) => 9,
            _ => {
                if pressed && !repeat {
                    self.other = self.other.saturating_add(1);
                } else if !pressed {
                    self.other = self.other.saturating_sub(1);
                }
                if pressed || input.digit_pending() {
                    input.reject_digit();
                }
                return;
            }
        };
        let bit = 1u16 << digit;
        if pressed {
            if !synthetic
                && !repeat
                && logical == Some(digit)
                && self.digits == 0
                && self.other == 0
            {
                input.offer_digit(digit, false);
            } else {
                input.reject_digit();
            }
            self.digits |= bit;
        } else {
            self.digits &= !bit;
            if matches!(input.digit, Batch::Pending {number,..} if number != digit || synthetic) {
                input.reject_digit();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::{Digit1, Digit9, KeyK, Numpad1};
    use winit::event::ElementState::{Pressed, Released};

    fn deliver(input: &mut Input, n: u8) -> Option<u8> {
        input.accept_shortcut(Shortcut::command(char::from(b'0' + n)));
        input.validate_digit(true, true);
        let confirmed = input.confirmed_digit();
        input.end_frame();
        confirmed
    }

    #[test]
    fn only_exact_logical_digits_and_modifiers_match() {
        let key = Key::Character("1".into());
        assert_eq!(
            logical_digit(&key, KeyLocation::Standard, command()),
            Some(1)
        );
        for mask in [
            ModifiersState::SHIFT,
            ModifiersState::ALT,
            if platform::apple_keys() {
                ModifiersState::CONTROL
            } else {
                ModifiersState::SUPER
            },
        ] {
            assert_eq!(
                logical_digit(&key, KeyLocation::Standard, command() | mask),
                None
            );
        }
        assert_eq!(
            logical_digit(&key, KeyLocation::Standard, ModifiersState::empty()),
            None
        );
        assert_eq!(logical_digit(&key, KeyLocation::Numpad, command()), None);
        for value in ["!", "0", "1x", "１", "١"] {
            assert_eq!(
                logical_digit(
                    &Key::Character(value.into()),
                    KeyLocation::Standard,
                    command()
                ),
                None
            );
        }
    }

    #[test]
    fn native_press_requires_a_new_down_and_a_matching_release() {
        let mut latch = PanelKeys::default();
        let mut input = Input::default();
        let key = PhysicalKey::Code(Digit1);
        latch.record(&mut input, key, Pressed, Some(1), false, false);
        assert_eq!(deliver(&mut input, 1), Some(1));
        latch.record(&mut input, key, Pressed, Some(1), false, false);
        assert_eq!(deliver(&mut input, 1), None);
        latch.record(&mut input, key, Released, Some(1), false, false);
        latch.record(&mut input, key, Pressed, Some(1), false, false);
        latch.record(&mut input, key, Released, None, false, false);
        assert_eq!(deliver(&mut input, 1), Some(1));
        latch.record(&mut input, key, Pressed, Some(1), false, false);
        latch.record(&mut input, key, Released, None, false, false);
        latch.record(&mut input, key, Pressed, Some(1), false, false);
        assert_eq!(deliver(&mut input, 1), None);
    }

    #[test]
    fn card_cancellation_ignores_repeats_modifiers_releases_and_synthetic_keys() {
        let mut latch = PanelKeys::default();
        let mut input = Input::default();
        for (key, state, repeat, synthetic) in [
            (KeyCode::ControlLeft, Pressed, false, false),
            (KeyCode::ControlLeft, Released, false, false),
            (KeyCode::SuperRight, Pressed, false, false),
            (KeyCode::SuperRight, Released, false, false),
            (KeyCode::ShiftLeft, Pressed, false, false),
            (KeyCode::ShiftLeft, Released, false, false),
            (Digit1, Pressed, true, false),
            (Digit1, Released, false, false),
            (Digit1, Pressed, false, true),
            (Digit1, Released, false, true),
        ] {
            latch.record(
                &mut input,
                PhysicalKey::Code(key),
                state,
                None,
                repeat,
                synthetic,
            );
            assert!(!input.card_key);
            input.end_frame();
        }
        latch.record(
            &mut input,
            PhysicalKey::Code(Digit1),
            Pressed,
            Some(1),
            false,
            false,
        );
        assert!(input.card_key);
        input.end_frame();
        latch.record(
            &mut input,
            PhysicalKey::Code(KeyK),
            Pressed,
            None,
            false,
            false,
        );
        assert!(input.card_key);
        input.end_frame();
        assert!(!input.card_key);
    }

    #[test]
    fn normalized_or_mixed_presses_and_stale_evidence_are_never_confirmed() {
        for (key, number, repeat, synthetic) in [
            (Numpad1, Some(1), false, false),
            (Digit9, Some(1), false, false),
            (Digit1, None, false, false),
            (Digit1, Some(1), true, false),
            (Digit1, Some(1), false, true),
        ] {
            let mut input = Input::default();
            PanelKeys::default().record(
                &mut input,
                PhysicalKey::Code(key),
                Pressed,
                number,
                repeat,
                synthetic,
            );
            assert_eq!(deliver(&mut input, 1), None);
        }
        let mut latch = PanelKeys::default();
        let mut input = Input::default();
        latch.record(
            &mut input,
            PhysicalKey::Code(KeyK),
            Pressed,
            None,
            false,
            false,
        );
        input.end_frame();
        latch.record(
            &mut input,
            PhysicalKey::Code(Digit1),
            Pressed,
            Some(1),
            false,
            false,
        );
        assert_eq!(deliver(&mut input, 1), None);
        input.digit = Batch::Pending {
            number: 1,
            at: Instant::now() - Duration::from_secs(1),
            driver: false,
        };
        assert_eq!(deliver(&mut input, 1), None);
        input.offer_digit(1, true);
        assert_eq!(deliver(&mut input, 1), None);
        input.offer_digit(1, false);
        input.accept_shortcut(Shortcut::command('1'));
        input.validate_digit(true, false);
        assert_eq!(input.confirmed_digit(), None);
    }
}
