//! Own the notification-area icon and recreate it after Explorer restarts.
use crate::platform::NativeEvent;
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

/// Generate a small BGRA clipboard glyph without relying on an external icon file.
fn glyph(active: Option<bool>) -> HICON {
    let mut rgba = [0u32; 16 * 16];
    let mut mask = [0xffu8; 32];
    for y in 0..16 {
        for x in 0..16 {
            if !(1..=14).contains(&x) || (x == 1 || x == 14) && (y == 0 || y == 15) {
                continue;
            }
            let ink = (y == 2 && (5..=10).contains(&x))
                || ((y == 6 || y == 9) && (4..=11).contains(&x))
                || (y == 12 && (4..=8).contains(&x));
            let index = (15 - y) * 16 + x;
            rgba[index] = if ink {
                0xffffffff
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
    v4: Cell<bool>,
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
        self.present.set(false);
        self.refresh(window);
    }

    pub(super) fn remove(&self, window: HWND) {
        if self.present.replace(false) {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &descriptor(window));
            }
        }
    }

    pub(super) fn capture(&self, window: HWND, active: Option<bool>) {
        if self.active.replace(active) != active {
            self.refresh(window);
        }
    }

    fn refresh(&self, window: HWND) {
        let active = self.active.get();
        let tip = match active {
            None => "Cliploom · 记录未开启",
            Some(false) => "Cliploom · 已暂停",
            Some(true) => "Cliploom · 正在记录",
        };
        let icon = glyph(active);
        if icon.is_null() {
            self.remove(window);
            return;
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
        // this call. Try installing once if an update no longer finds our icon.
        let update = self.present.get() && unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 };
        let success = update || unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
        unsafe {
            DestroyIcon(icon);
        }
        if !success {
            self.remove(window);
            return;
        }
        self.present.set(true);
        if !update {
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            self.v4
                .set(unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) != 0 });
        }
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
                None => w!("开启记录…"),
                Some(false) => w!("继续记录"),
                Some(true) => w!("暂停记录"),
            };
            AppendMenuW(menu, MF_STRING, 2, pause);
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
            2 => Some(NativeEvent::TogglePause),
            3 => Some(NativeEvent::Quit),
            _ => None,
        }
    }
}
