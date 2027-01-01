//! Shortcut learning is a local edit. While it is open a registered chord
//! can identify an existing binding, but never activate the app or a paste.
use super::*;

pub(super) struct Capture {
    binding: Binding,
    screen: Screen,
    scope: u64,
    key: Option<Key>,
}

impl<H: Host> Session<H> {
    fn may_record_key(&self, which: Binding) -> bool {
        self.visible
            && !self.quit
            && !self.locked
            && !self.demo
            && !self.busy()
            && !self.library_loading()
            && self.has_platform()
            && match which {
                Binding::Panel => matches!(self.screen, Screen::Start | Screen::Settings),
                Binding::Direct => {
                    self.screen == Screen::Settings
                        && self.can_configure_direct()
                        && self.send_enabled
                        && self.can_send()
                }
            }
    }

    pub fn begin_recording_key(&mut self, which: Binding) -> Result<(), Fault> {
        if self.key_capture.is_some() || self.workers.events.pending_panel_close() {
            return Err(Fault::Busy);
        }
        if !self.may_record_key(which) {
            return Err(Fault::Denied);
        }
        self.release_target();
        self.key_capture = Some(Capture {
            binding: which,
            scope: self.scope,
            screen: self.screen,
            key: None,
        });
        if let Some(host) = self.host.as_mut() {
            host.set_binding_capture(true);
        }
        self.message = None;
        self.wake();
        Ok(())
    }

    pub fn recording_key(&self) -> Option<Binding> {
        let capture = self.key_capture.as_ref()?;
        (self.scope == capture.scope
            && self.screen == capture.screen
            && self.may_record_key(capture.binding))
        .then_some(capture.binding)
    }

    pub fn take_recorded_key(&mut self) -> Option<Key> {
        self.recording_key()?;
        self.key_capture.as_mut()?.key.take()
    }

    pub fn binding_released(&self, key: Key) -> bool {
        self.host.as_ref().is_some_and(|h| h.binding_released(key))
    }

    pub fn end_recording_key(&mut self) {
        if self.key_capture.take().is_some()
            && let Some(host) = self.host.as_mut()
        {
            host.set_binding_capture(false);
        }
    }

    pub(super) fn capture_key_event(&mut self, event: &NativeEvent) -> bool {
        let incoming = match event {
            NativeEvent::Recorded(key) => Some(*key),
            NativeEvent::Panel(_) if self.key_capture.is_some() => self.panel_key,
            NativeEvent::Direct(_) | NativeEvent::ConfirmDirect(_)
                if self.key_capture.is_some() =>
            {
                self.direct_key
            }
            _ => return false,
        };
        // A late Recorded event is always consumed, including after Cancel.
        if self.recording_key().is_some() {
            self.forget();
            if let Some(capture) = self.key_capture.as_mut() {
                capture.key = incoming;
                self.wake();
            }
        } else {
            self.end_recording_key();
        }
        true
    }
}

// A conflict can leave a working fallback registered. Only an explicit
// successful change may replace the user's choice in subsequent controls.
pub(super) struct PanelPreference {
    requested: Option<Key>,
    pending: Option<u64>,
    note: Option<&'static str>,
}

impl Default for PanelPreference {
    fn default() -> Self {
        Self {
            requested: Some(Key::DEFAULT_PANEL),
            pending: None,
            note: None,
        }
    }
}

const SAVE_FAILED: &str = "面板快捷键仅在本次生效，未能保存。请检查本机设置目录后重试。";

impl<H: Host> Session<H> {
    pub fn panel_shortcut_note(&self) -> Option<&'static str> {
        self.local.panel.note
    }

    /// A working fallback can differ from the launch preference. The user
    /// can explicitly keep it, or retry a failed save of the same choice.
    pub fn can_resave_panel_key(&self) -> bool {
        self.library_available()
            && !self.storage_busy()
            && !self.saving_panel_shortcut()
            && (self.preferred_panel_key() != self.panel_key
                || self.panel_shortcut_note().is_some())
    }

    pub(super) fn preferred_panel_key(&self) -> Option<Key> {
        self.local.panel.requested
    }

    pub(super) fn saving_panel_shortcut(&self) -> bool {
        self.local.panel.pending.is_some()
    }

    pub(super) fn bind_default_panel(&mut self) {
        if self.panel_key.is_none()
            && let Some(host) = self.host.as_mut()
            && host.bind(Binding::Panel, Some(Key::DEFAULT_PANEL)).is_ok()
        {
            self.panel_key = Some(Key::DEFAULT_PANEL);
        }
    }

    pub(super) fn restore_panel_shortcut(&mut self, key: Option<Key>, unreadable: bool) {
        let allowed = key.is_some() || self.tray();
        let applied = allowed
            && (self.panel_key == key
                || self
                    .host
                    .as_mut()
                    .is_some_and(|h| h.bind(Binding::Panel, key).is_ok()));
        if applied {
            self.panel_key = key;
        } else if key != Some(Key::DEFAULT_PANEL) {
            self.bind_default_panel();
        }
        self.local.panel.requested = key;
        self.local.panel.note = if unreadable {
            Some("未能读取面板快捷键，请在设置中重新选择。")
        } else if !allowed {
            Some("系统托盘暂不可用，已保留停用选择。请保留一个面板入口。")
        } else if !applied {
            Some("已保存的面板键暂不可用，原设置已保留。可在设置中重新绑定。")
        } else {
            None
        };
    }

    pub(super) fn persist_shortcut(&mut self) {
        use crate::storage::{Command, Edit};
        self.local.panel.requested = self.panel_key;
        self.local.panel.note = None;
        if self.is_saved() {
            self.enqueue(Command::Edit(Edit::Shortcut(self.panel_key)), false);
        } else if self.storage_busy() {
            self.local.panel.note = Some(SAVE_FAILED);
        } else if self.library_available() {
            self.save_startup_shortcut();
        }
    }

    pub(super) fn save_startup_shortcut(&mut self) {
        let request = crate::storage::Command::SavePanel(self.preferred_panel_key());
        let panel = &mut self.local.panel;
        panel.pending = self
            .local
            .worker
            .as_mut()
            .and_then(|w| w.submit(request).ok());
        if panel.pending.is_none() {
            panel.note = Some(SAVE_FAILED);
        }
    }

    pub(super) fn panel_saved(&mut self, number: u64, ok: bool) {
        if self.local.panel.pending == Some(number) {
            self.local.panel.pending = None;
            if !ok {
                self.local.panel.note = Some(SAVE_FAILED);
                self.message = Some(SAVE_FAILED);
            }
            self.wake();
        }
    }
}
