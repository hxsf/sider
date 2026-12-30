//! The CPUI event loop also pumps the hidden Win32 owner window. Clipboard
//! providers run on dedicated workers, never in a window procedure.
mod clipboard;
#[cfg(test)]
mod delivery;
mod focus;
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

const OWNER_CLASS: *const u16 = w!("Cliploom.M0.DesktopOwner");
const HOT_MODS: u32 = MOD_ALT | MOD_CONTROL;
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
}

fn vk(key: Key) -> u16 {
    match key {
        Key::V => VK_V,
        Key::B => VK_B,
        Key::K => VK_K,
        Key::J => VK_J,
        Key::H => VK_H,
        Key::Y => VK_Y,
    }
}

struct State {
    hwnd: HWND,
    sink: Sink,
    board: Arc<clipboard::Board>,
    focus: focus::Focus,
    send_enabled: Cell<bool>,
    hook: Cell<HWINEVENTHOOK>,
    tray: tray::Tray,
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
        let wanted = key.map(vk);
        if old.map(|binding| binding.key) == wanted {
            return Ok(());
        }
        let new = if let Some(key) = wanted {
            if self.shortcuts[1 - i]
                .get()
                .is_some_and(|other| other.key == key)
            {
                return Err(Fault::Conflict);
            }
            // WM_HOTKEY may already be queued when a binding is removed.
            // Never recycle an old ID, even when re-enabling the same key.
            let id = self.next_shortcut.get();
            if id > 0xbfff {
                return Err(Fault::Unavailable);
            }
            if unsafe { RegisterHotKey(self.hwnd, id, HOT_MODS | MOD_NOREPEAT, key.into()) } == 0 {
                return Err(Fault::Conflict);
            }
            self.next_shortcut.set(id + 1);
            Some(Shortcut { id, key })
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
        let modifiers = param & (MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN);
        if modifiers != HOT_MODS || self.suspended.get() != 0 {
            return;
        }
        for (binding, slot) in [Binding::Panel, Binding::Direct]
            .into_iter()
            .zip(&self.shortcuts)
        {
            let Some(hotkey) = slot.get() else { continue };
            if hotkey.id != id || hotkey.key != (param >> 16) as u16 {
                continue;
            }
            let generation = clipboard::sequence();
            let target = if !self.send_enabled.get() || self.hook.get().is_null() {
                None
            } else {
                self.focus.capture(binding, hotkey.key)
            };
            let invocation = Invocation { generation, target };
            (self.sink)(match binding {
                Binding::Panel => NativeEvent::Panel(invocation),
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
            WM_TIMER if s.tray.expire_copy(hwnd, wparam) => {
                if !s.tray.available() {
                    (s.sink)(NativeEvent::AccessChanged);
                }
            }
            WM_CLIPBOARDUPDATE => {
                if s.suspended.get() == 0 {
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
                    (s.sink)(event);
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
            hook: Cell::new(null_mut()),
            taskbar_created,
            focus: Default::default(),
            tray: Default::default(),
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

    fn tray_available(&self) -> bool {
        reliable_tray_entry(self.state.taskbar_created, self.state.tray.available())
    }

    fn set_capture(&mut self, active: Option<bool>) {
        self.state.tray.capture(self.state.hwnd, active);
    }
    fn copy_feedback(&mut self) {
        if self.state.suspended.get() == 0 {
            self.state.tray.show_copy(self.state.hwnd);
        }
    }

    fn current_generation(&self) -> Option<u64> {
        if self.state.suspended.get() == 0 {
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
