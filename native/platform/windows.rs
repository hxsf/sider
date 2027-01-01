//! The CPUI event loop also pumps the hidden Win32 owner window. Clipboard
//! providers run on dedicated workers, never in a window procedure.
mod app_icon;
mod clipboard;
#[cfg(test)]
mod delivery;
mod focus;
mod notice;
#[cfg(not(test))]
mod reader;
#[cfg(not(test))]
pub use reader::capture_child;
mod tray;
mod wire;

use super::*;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, RemoteDesktop::*},
    UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
use windows_sys::core::w;

pub(super) fn load_app_icon(id: &str, size: u32) -> Option<Vec<u8>> {
    app_icon::load(id, size)
}

const OWNER_CLASS: *const u16 = w!("Cliploom.M0.DesktopOwner");
const SLEEP: u8 = 1;
const LOCKED: u8 = 2;
const DISCONNECTED: u8 = 4;

struct OwnerWindow {
    hwnd: HWND,
    instance: HINSTANCE,
}
impl OwnerWindow {
    fn create() -> Result<Self, Fault> {
        // SAFETY: this class uses no instance pointers. The static procedure
        // consults only same-thread state, including during creation/destruction.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: OWNER_CLASS,
                ..Default::default()
            };
            if instance.is_null() || RegisterClassW(&class) == 0 {
                return Err(Fault::Unavailable);
            }
            // A hidden top-level window receives TaskbarCreated and power
            // broadcasts. An HWND_MESSAGE window would silently miss them.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                OWNER_CLASS,
                w!("Cliploom"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                UnregisterClassW(OWNER_CLASS, instance);
                return Err(Fault::Unavailable);
            }
            Ok(Self { hwnd, instance })
        }
    }
}
impl Drop for OwnerWindow {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
            UnregisterClassW(OWNER_CLASS, self.instance);
        }
    }
}

#[derive(Clone, Copy)]
struct Shortcut {
    id: i32,
    key: u16,
    chord: Key,
}

fn vk(key: Key) -> u16 {
    match key.primary() {
        '`' => VK_OEM_3,
        '-' => VK_OEM_MINUS,
        '=' => VK_OEM_PLUS,
        '[' => VK_OEM_4,
        ']' => VK_OEM_6,
        '\\' => VK_OEM_5,
        ';' => VK_OEM_1,
        '\'' => VK_OEM_7,
        ',' => VK_OEM_COMMA,
        '.' => VK_OEM_PERIOD,
        '/' => VK_OEM_2,
        ' ' => VK_SPACE,
        // Windows VK_A..Z and VK_0..9 are the corresponding ASCII values.
        c => c as u16,
    }
}

fn modifiers(key: Key) -> u32 {
    [
        (Key::ALT, MOD_ALT),
        (Key::CTRL, MOD_CONTROL),
        (Key::SHIFT, MOD_SHIFT),
        (Key::CMD, MOD_WIN),
    ]
    .into_iter()
    .filter(|(m, _)| key.modifiers() & m != 0)
    .fold(0, |flags, (_, native)| flags | native)
}

impl Shortcut {
    fn matches(self, id: i32, param: u32) -> bool {
        let mask = MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN;
        self.id == id && self.key == (param >> 16) as u16 && param & mask == modifiers(self.chord)
    }
}

struct State {
    hwnd: HWND,
    sink: Sink,
    board: Arc<clipboard::Board>,
    focus: focus::Focus,
    send_enabled: Cell<bool>,
    binding_capture: Cell<bool>,
    ask_before_direct: Cell<bool>,
    hook: Cell<HWINEVENTHOOK>,
    tray: tray::Tray,
    notice: notice::Popup,
    notice_revision: Cell<u64>,
    taskbar_created: u32,
    shortcuts: [Cell<Option<Shortcut>>; 2],
    next_shortcut: Cell<i32>,
    suspended: Cell<u8>,
}

thread_local! {
    static LISTENER: RefCell<Option<Rc<State>>> = const { RefCell::new(None) };
}

fn state() -> Option<Rc<State>> {
    LISTENER
        .try_with(|slot| slot.borrow().clone())
        .ok()
        .flatten()
}

impl State {
    fn dismiss_notice(&self) -> u64 {
        let revision = self.notice_revision.get().wrapping_add(1);
        self.notice_revision.set(revision);
        self.notice.hide();
        let had_tray = self.tray.available();
        self.tray.dismiss_notice(self.hwnd);
        if had_tray && !self.tray.available() {
            (self.sink)(NativeEvent::AccessChanged);
        }
        revision
    }

    fn show_notice(&self, notice: Notice, popup: bool) {
        let revision = self.dismiss_notice();
        let current = || self.notice_revision.get() == revision && self.suspended.get() == 0;
        // Moving the popup or notifying Explorer can reenter the message
        // loop. A lock followed by an unlock must not revive this receipt.
        if !current() {
            return;
        }
        if (!popup || !self.notice.show(notice)) && current() {
            self.tray.show_notice(self.hwnd, notice);
        }
        if !current() {
            self.dismiss_notice();
        }
    }

    /// Capture consent alone must never install a target observer.
    fn sync_foreground_hook(&self) {
        if !self.send_enabled.get() || self.suspended.get() != 0 {
            self.focus.clear();
            let old = self.hook.replace(null_mut());
            if !old.is_null() {
                unsafe {
                    UnhookWinEvent(old);
                }
            }
        } else if self.hook.get().is_null() {
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    null_mut(),
                    Some(foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            self.hook.set(hook);
        }
    }

    fn register(&self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        let i = match binding {
            Binding::Panel => 0,
            Binding::Direct => 1,
        };
        let slot = &self.shortcuts[i];
        let old = slot.get();
        let wanted = key.map(Key::registration).transpose()?;
        if old.map(|binding| binding.chord) == wanted {
            return Ok(());
        }
        let new = if let Some(chord) = wanted {
            if self.shortcuts[1 - i]
                .get()
                .is_some_and(|other| other.chord == chord)
            {
                return Err(Fault::Conflict);
            }
            // WM_HOTKEY may already be queued when a binding is removed.
            // Never recycle an old ID, even when re-enabling the same key.
            let id = self.next_shortcut.get();
            if id > 0xbfff {
                return Err(Fault::Unavailable);
            }
            let key = vk(chord);
            if unsafe { RegisterHotKey(self.hwnd, id, modifiers(chord) | MOD_NOREPEAT, key.into()) }
                == 0
            {
                return Err(Fault::Conflict);
            }
            self.next_shortcut.set(id + 1);
            Some(Shortcut { id, key, chord })
        } else {
            None
        };
        if let Some(old) = old
            && unsafe { UnregisterHotKey(self.hwnd, old.id) } == 0
        {
            if let Some(new) = new {
                unsafe {
                    UnregisterHotKey(self.hwnd, new.id);
                }
            }
            return Err(Fault::Unavailable);
        }
        slot.set(new);
        Ok(())
    }

    fn hot_key(&self, id: i32, param: u32) {
        if self.suspended.get() != 0 {
            return;
        }
        for (binding, slot) in [Binding::Panel, Binding::Direct]
            .into_iter()
            .zip(&self.shortcuts)
        {
            let Some(hotkey) = slot.get() else { continue };
            if !hotkey.matches(id, param) {
                continue;
            }
            if self.binding_capture.get() {
                (self.sink)(NativeEvent::Recorded(hotkey.chord));
                return;
            }
            if self.tray.stopped() {
                if binding == Binding::Panel {
                    (self.sink)(NativeEvent::Panel(Invocation::default()));
                }
                return;
            }
            let confirm = binding == Binding::Direct && self.ask_before_direct.get();
            let generation = clipboard::sequence();
            let target = if !self.send_enabled.get() || self.hook.get().is_null() {
                None
            } else {
                self.focus
                    .capture(if confirm { Binding::Panel } else { binding }, hotkey.key)
            };
            let invocation = Invocation { generation, target };
            (self.sink)(match binding {
                Binding::Panel => NativeEvent::Panel(invocation),
                Binding::Direct if confirm => NativeEvent::ConfirmDirect(invocation),
                Binding::Direct => NativeEvent::Direct(invocation),
            });
            break;
        }
    }

    fn suspend(&self, flag: u8, enabled: bool) {
        let previous = self.suspended.get();
        let next = if enabled {
            previous | flag
        } else {
            previous & !flag
        };
        self.suspended.set(next);
        if next != 0 {
            self.dismiss_notice();
            self.binding_capture.set(false);
        }
        if (previous == 0) != (next == 0) {
            self.board.enable(next == 0);
            self.sync_foreground_hook();
            (self.sink)(if next == 0 {
                NativeEvent::Unlock
            } else {
                NativeEvent::Lock
            });
        }
    }
}

unsafe extern "system" fn foreground(
    hook: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if let Some(s) = state()
        && s.hook.get() == hook
    {
        s.focus.changed(hwnd);
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(s) = state().filter(|s| s.hwnd == hwnd) {
        match message {
            WM_HOTKEY => s.hot_key(wparam as i32, lparam as u32),
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                s.dismiss_notice();
            }
            WM_TIMER if s.tray.is_notice_timer(wparam) => {
                s.dismiss_notice();
            }
            WM_CLIPBOARDUPDATE => {
                if s.suspended.get() == 0 && !s.tray.stopped() {
                    (s.sink)(NativeEvent::Changed);
                }
            }
            WM_WTSSESSION_CHANGE => match wparam as u32 {
                WTS_SESSION_LOCK | WTS_SESSION_LOGOFF => s.suspend(LOCKED, true),
                WTS_SESSION_UNLOCK => s.suspend(LOCKED, false),
                WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => s.suspend(DISCONNECTED, true),
                WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => s.suspend(DISCONNECTED, false),
                _ => {}
            },
            WM_POWERBROADCAST => {
                match wparam as u32 {
                    PBT_APMSUSPEND => s.suspend(SLEEP, true),
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => s.suspend(SLEEP, false),
                    _ => {}
                }
                return 1;
            }
            tray::CALLBACK => {
                if s.suspended.get() == 0
                    && let Some(event) = s.tray.action(hwnd, lparam)
                {
                    if matches!(event, NativeEvent::StopAll) {
                        (s.sink)(event);
                        s.send_enabled.set(false);
                        s.focus.clear();
                        s.tray.set_stopped(hwnd, true);
                        s.dismiss_notice();
                    } else {
                        (s.sink)(event);
                    }
                }
            }
            id if id != 0 && id == s.taskbar_created => {
                s.tray.install(hwnd);
                (s.sink)(NativeEvent::AccessChanged);
            }
            WM_CLOSE => (s.sink)(NativeEvent::Quit),
            _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

pub struct Desktop {
    state: Rc<State>,
    _window: OwnerWindow,
}

// An installed icon may disappear when Explorer restarts. Without the
// registered broadcast we cannot detect its loss or wake the recovery page.
fn reliable_tray_entry(taskbar_created: u32, installed: bool) -> bool {
    taskbar_created != 0 && installed
}

#[test]
fn hotkey_messages_must_match_the_current_id_key_and_complete_modifier_set() {
    let mut codes = std::collections::BTreeSet::new();
    for &c in Key::PRIMARY {
        let key = Key::new(Key::CTRL | Key::SHIFT, char::from(c)).unwrap();
        assert!(codes.insert(vk(key)));
    }
    let key = Key::new(Key::CTRL | Key::SHIFT, 'v').unwrap();
    let slot = Shortcut {
        id: 9,
        key: vk(key),
        chord: key,
    };
    let param = MOD_CONTROL | MOD_SHIFT | (u32::from(VK_V) << 16);
    assert!(slot.matches(9, param));
    assert!(!slot.matches(8, param));
    assert!(!slot.matches(9, param | MOD_ALT));
    assert!(!slot.matches(9, MOD_ALT | (u32::from(VK_V) << 16)));
    assert!(!slot.matches(9, MOD_CONTROL | MOD_SHIFT | (u32::from(VK_B) << 16)));
    assert_eq!(modifiers(Key::V), MOD_CONTROL | MOD_ALT);
    assert_eq!(modifiers(Key::DEFAULT_PANEL), MOD_ALT);
    assert_eq!(vk(Key::new(Key::ALT, '/').unwrap()), VK_OEM_2);
}

#[test]
fn a_present_icon_without_restart_notifications_cannot_replace_the_panel_key() {
    assert!(!reliable_tray_entry(0, true));
    assert!(!reliable_tray_entry(0xc001, false));
    assert!(reliable_tray_entry(0xc001, true));
}

impl Host for Desktop {
    fn start(sink: Sink) -> Result<Self, Fault> {
        if state().is_some() {
            return Err(Fault::Busy);
        }
        let window = OwnerWindow::create()?;
        let hwnd = window.hwnd;
        let board = Arc::new(clipboard::Board::new(hwnd)?);
        // SAFETY: the owner HWND and notifications never leave their owning
        // message loop. Every installed listener has a matching cleanup path.
        let taskbar_created = unsafe {
            if AddClipboardFormatListener(hwnd) == 0 {
                return Err(Fault::Unavailable);
            }
            if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
                RemoveClipboardFormatListener(hwnd);
                return Err(Fault::Unavailable);
            }
            RegisterWindowMessageW(w!("TaskbarCreated"))
        };
        let state = Rc::new(State {
            hwnd,
            sink,
            board,
            send_enabled: Cell::new(false),
            binding_capture: Cell::new(false),
            ask_before_direct: Cell::new(false),
            hook: Cell::new(null_mut()),
            taskbar_created,
            focus: Default::default(),
            tray: Default::default(),
            notice: Default::default(),
            notice_revision: Cell::new(0),
            shortcuts: Default::default(),
            next_shortcut: Cell::new(1),
            suspended: Cell::new(0),
        });
        LISTENER.with(|slot| slot.replace(Some(state.clone())));
        state.tray.install(hwnd);
        Ok(Self {
            state,
            _window: window,
        })
    }

    fn clipboard(&self) -> Arc<dyn Clipboard> {
        self.state.board.clone()
    }

    fn bind(&mut self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        self.state.register(binding, key)
    }
    fn set_binding_capture(&mut self, active: bool) {
        self.state
            .binding_capture
            .set(active && self.state.suspended.get() == 0);
    }
    fn can_check_digits(&self) -> bool {
        self.state.suspended.get() == 0 && focus::input_available()
    }
    fn digit_release(&self, key: Key) -> Option<Permit> {
        if !self.can_check_digits()
            || key.modifiers() != Key::CTRL
            || !('1'..='9').contains(&key.primary())
        {
            return None;
        }
        let digit = vk(key);
        Some(std::sync::Arc::new(move || focus::binding_released(digit)))
    }
    fn binding_released(&self, key: Key) -> bool {
        self.state.suspended.get() == 0 && focus::binding_released(vk(key))
    }

    fn platform_status(&self, _read_authorized: bool) -> PlatformStatus {
        let active = self.state.suspended.get() == 0;
        let release = active && focus::input_available();
        let target = active && self.state.send_enabled.get() && !self.state.hook.get().is_null();
        PlatformStatus {
            observer: active,
            read: ReadAccess::Unknown,
            writer: active,
            source: SourceEvidence::Owner,
            target: target && release,
            release,
            input_restricted: !release,
            send: target && release,
        }
    }
    fn tray_available(&self) -> bool {
        reliable_tray_entry(self.state.taskbar_created, self.state.tray.available())
    }

    fn set_stopped(&mut self, stopped: bool) {
        self.state.tray.set_stopped(self.state.hwnd, stopped);
    }
    fn set_capture(&mut self, active: Option<bool>) {
        self.state.ask_before_direct.set(active == Some(false));
        self.state.tray.capture(self.state.hwnd, active);
    }
    fn copy_feedback(&mut self) {
        self.state.show_notice(Notice::Copied, false);
    }
    fn show_notice(&mut self, notice: Notice) {
        self.state.show_notice(notice, true);
    }
    fn dismiss_notice(&mut self) {
        self.state.dismiss_notice();
    }
    fn prepare_show(&mut self) {
        self.dismiss_notice();
    }

    fn current_generation(&self) -> Option<u64> {
        if self.state.suspended.get() == 0 && !self.state.tray.stopped() {
            clipboard::sequence()
        } else {
            None
        }
    }

    fn panel_point(&self) -> Option<(f32, f32)> {
        if self.state.suspended.get() != 0 {
            return None;
        }
        if self.state.send_enabled.get()
            && let Some(center) = self.state.focus.panel_center()
        {
            return Some(center);
        }
        // One on-demand sample. No cursor polling or foreground lookup.
        let mut point = POINT::default();
        (unsafe { GetPhysicalCursorPos(&mut point) } != 0)
            .then_some((point.x as f32, point.y as f32))
    }

    fn set_send_enabled(&mut self, enabled: bool) {
        self.state.send_enabled.set(enabled);
        self.state.sync_foreground_hook();
    }

    fn send_available(&self) -> bool {
        self.state.send_enabled.get()
            && !self.state.hook.get().is_null()
            && self.state.suspended.get() == 0
            && focus::input_available()
    }

    fn forget_target(&mut self) {
        self.state.focus.clear();
    }

    fn released(&self) -> bool {
        self.state.focus.released()
    }

    fn restore(&mut self, target: &Target) -> Result<(), Fault> {
        self.state.focus.restore(target)
    }

    fn focused(&self, target: &Target) -> bool {
        self.state.focus.focused(target)
    }

    fn focus_permit(&self, target: &Target) -> Permit {
        self.state.focus.permit(target)
    }

    fn send(&mut self, target: &Target, generation: u64, permit: &Permit) -> Sent {
        self.state.focus.send(target, generation, permit)
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let s = &self.state;
        s.notice.hide();
        s.board.enable(false);
        s.send_enabled.set(false);
        s.sync_foreground_hook();
        let _ = LISTENER.try_with(|slot| slot.replace(None));
        unsafe {
            for slot in &s.shortcuts {
                if let Some(shortcut) = slot.take() {
                    UnregisterHotKey(s.hwnd, shortcut.id);
                }
            }
            WTSUnRegisterSessionNotification(s.hwnd);
            RemoveClipboardFormatListener(s.hwnd);
        }
        s.tray.remove(s.hwnd);
    }
}
