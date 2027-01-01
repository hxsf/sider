//! Own the notification-area icon and recreate it after Explorer restarts.
use crate::platform::{NativeEvent, Notice};
use std::{cell::Cell, ptr::null};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};
use windows_sys::core::w;

pub(super) const CALLBACK: u32 = WM_APP + 41;
const ID: u32 = 1;
const KEYBOARD_SELECT: u32 = NIN_SELECT | 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mark {
    Clipboard,
    Check,
    Warning,
}

fn appearance(active: Option<bool>, notice: Option<Notice>) -> (Mark, String) {
    if let Some(n) = notice {
        if n.is_copy() {
            return (Mark::Check, "Cliploom · 已复制 · Ctrl+V 手动粘贴".into());
        }
        let mark = if n.warning() {
            Mark::Warning
        } else {
            Mark::Check
        };
        return (mark, format!("Cliploom · {} · {}", n.title(), n.detail()));
    }
    let title = match active {
        None => "Cliploom · 记录未开启",
        Some(false) => "Cliploom · 已暂停",
        Some(true) => "Cliploom · 正在记录",
    };
    (Mark::Clipboard, title.into())
}

/// Generate a small BGRA clipboard glyph without relying on an external icon file.
fn glyph(active: Option<bool>, mark: Mark) -> HICON {
    let mut rgba = [0u32; 16 * 16];
    let mut mask = [0xffu8; 32];
    for y in 0..16 {
        for x in 0..16 {
            if !(1..=14).contains(&x) || (x == 1 || x == 14) && (y == 0 || y == 15) {
                continue;
            }
            let ink = match mark {
                Mark::Warning => (7..=8).contains(&x) && matches!(y, 3..=8 | 11..=12),
                Mark::Check => {
                    ((3..=6).contains(&x) && (y == x + 4 || y == x + 5))
                        || ((6..=12).contains(&x) && (16..=17).contains(&(x + y)))
                }
                Mark::Clipboard => {
                    (y == 2 && (5..=10).contains(&x))
                        || ((y == 6 || y == 9) && (4..=11).contains(&x))
                        || (y == 12 && (4..=8).contains(&x))
                }
            };
            let index = (15 - y) * 16 + x;
            rgba[index] = if ink {
                0xffffffff
            } else if mark == Mark::Warning {
                0xffa5431e
            } else {
                match active {
                    None => 0xff506964,
                    Some(false) => 0xff8c6019,
                    Some(true) => 0xff006d60,
                }
            };
            mask[index / 8] &= !(0x80 >> (index % 8));
        }
    }
    // SAFETY: the mask and color bitmap have 16 word-aligned scanlines.
    unsafe {
        CreateIcon(
            GetModuleHandleW(null()),
            16,
            16,
            1,
            32,
            mask.as_ptr(),
            rgba.as_ptr().cast(),
        )
    }
}

#[derive(Default)]
pub(super) struct Tray {
    present: Cell<bool>,
    active: Cell<Option<bool>>,
    stopped: Cell<bool>,
    v4: Cell<bool>,
    timer: Cell<Option<usize>>,
    serial: Cell<usize>,
}

fn descriptor(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ID,
        ..Default::default()
    }
}

impl Tray {
    pub(super) fn available(&self) -> bool {
        self.present.get()
    }

    pub(super) fn install(&self, window: HWND) {
        self.cancel_timer(window);
        self.present.set(false);
        self.refresh(window);
    }

    pub(super) fn remove(&self, window: HWND) {
        self.cancel_timer(window);
        if self.present.replace(false) {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &descriptor(window));
            }
        }
    }

    pub(super) fn stopped(&self) -> bool {
        self.stopped.get()
    }

    pub(super) fn set_stopped(&self, window: HWND, stopped: bool) {
        if self.stopped.replace(stopped) != stopped {
            self.cancel_timer(window);
            self.refresh(window);
        }
    }

    pub(super) fn capture(&self, window: HWND, active: Option<bool>) {
        if self.active.replace(active) != active {
            self.cancel_timer(window);
            self.refresh(window);
        }
    }

    // No balloon, toast, sound or notification history. Only the existing
    // icon and hover text change, and only after arranging their restoration.
    pub(super) fn show_notice(&self, window: HWND, notice: Notice) {
        if !self.available() {
            return;
        }
        // A cancelled WM_TIMER may still be queued. Never reuse its ID.
        let Some(next) = self.serial.get().checked_add(1) else {
            return;
        };
        if unsafe { SetTimer(window, next, 2800, None) } != 0 {
            self.serial.set(next);
            self.timer.set(Some(next));
            if !self.set_icon(window, Some(notice)) {
                self.cancel_timer(window);
            } else if self.timer.get().is_none() {
                // Explorer can dispatch a nested cancellation while modifying the icon.
                self.refresh(window);
            }
        }
    }

    fn cancel_timer(&self, window: HWND) {
        if let Some(id) = self.timer.take() {
            unsafe { KillTimer(window, id) };
        }
    }

    pub(super) fn dismiss_notice(&self, window: HWND) {
        if self.timer.get().is_some() {
            self.cancel_timer(window);
            self.refresh(window);
        }
    }

    pub(super) fn is_notice_timer(&self, timer: usize) -> bool {
        self.timer.get() == Some(timer)
    }

    fn refresh(&self, window: HWND) {
        if !self.set_icon(window, None) {
            self.remove(window);
        }
    }

    fn set_icon(&self, window: HWND, notice: Option<Notice>) -> bool {
        let active = self.active.get();
        let (mark, tip) = if self.stopped() {
            (Mark::Clipboard, "Cliploom · 已全部停止".into())
        } else {
            appearance(active, notice)
        };
        let icon = glyph(active, mark);
        if icon.is_null() {
            return false;
        }
        let mut data = descriptor(window);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        data.hIcon = icon;
        data.uCallbackMessage = CALLBACK;
        let mut text = [0u16; 128];
        for (dst, unit) in text.iter_mut().zip(tip.encode_utf16()) {
            *dst = unit;
        }
        data.szTip = text;
        // Explorer may have restarted between the last presence check and
        // this call. Only normal refreshes can reinstall the icon. A failed
        // transient update must never remove a working tray entry.
        let update = self.present.get() && unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 };
        let success =
            update || notice.is_none() && unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
        unsafe {
            DestroyIcon(icon);
        }
        if !success {
            return false;
        }
        self.present.set(true);
        if !update {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            self.v4
                .set(unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) != 0 });
        }
        true
    }

    pub(super) fn action(&self, window: HWND, param: LPARAM) -> Option<NativeEvent> {
        let event = param as u32 & 0xffff;
        match (self.v4.get(), event) {
            (true, NIN_SELECT | KEYBOARD_SELECT) | (false, WM_LBUTTONUP) => Some(NativeEvent::Show),
            (true, WM_CONTEXTMENU) | (false, WM_RBUTTONUP) => self.menu(window),
            _ => None,
        }
    }

    fn menu(&self, window: HWND) -> Option<NativeEvent> {
        // The native menu runs its own modal loop. No TLS borrow, mutable
        // reference to the window, or clipboard lock is held over this call.
        let selection = unsafe {
            let mut at = POINT::default();
            if GetCursorPos(&mut at) == 0 {
                return None;
            }
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            AppendMenuW(menu, MF_STRING, 1, w!("显示 / 收起"));
            let pause = match self.active.get() {
                _ if self.stopped() => w!("已全部停止 · 查看选项…"),
                None => w!("开启记录…"),
                Some(false) => w!("继续记录"),
                Some(true) => w!("暂停记录"),
            };
            AppendMenuW(menu, MF_STRING, 2, pause);
            if self.active.get().is_some() && !self.stopped() {
                AppendMenuW(menu, MF_STRING, 4, w!("全部停止并保留历史"));
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, 3, w!("退出 Cliploom"));
            SetForegroundWindow(window);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                at.x,
                at.y,
                0,
                window,
                null(),
            );
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            id
        };
        match selection {
            1 => Some(NativeEvent::Panel(Default::default())),
            2 if self.stopped() => Some(NativeEvent::Show),
            2 => Some(NativeEvent::TogglePause),
            3 => Some(NativeEvent::Quit),
            4 => Some(NativeEvent::StopAll),
            _ => None,
        }
    }
}

#[test]
fn fallback_status_never_turns_a_warning_into_a_copy_or_insertion() {
    use crate::platform::Fault;
    for active in [None, Some(false), Some(true)] {
        for notice in [
            Notice::CopiedNotSent,
            Notice::SendUnknown,
            Notice::Partial,
            Notice::Unknown,
            Notice::Replaced,
            Notice::Rejected(Fault::Denied),
            Notice::Rejected(Fault::MissingLinkTitle),
            Notice::Rejected(Fault::MissingRequired),
        ] {
            let (mark, text) = appearance(active, Some(notice));
            assert_eq!(mark, Mark::Warning);
            assert!(text.contains(notice.title()) && text.contains(notice.detail()));
            assert!(!text.contains("Ctrl+V"));
            assert!(text.encode_utf16().count() < 128);
        }
        let (mark, copied) = appearance(active, Some(Notice::Copied));
        assert_eq!(mark, Mark::Check);
        assert!(copied.contains("Ctrl+V"));
        let (_, sent) = appearance(active, Some(Notice::Dispatched));
        assert!(sent.contains("已发出粘贴请求") && !sent.contains("Ctrl+V"));
        let (mark, restored) = appearance(active, None);
        assert_eq!(mark, Mark::Clipboard);
        assert!(!restored.contains("复制") && !restored.contains("粘贴"));
    }
}
