//! A single non-activating layered popup. USER32 retains the last frame;
//! the only scheduled work is a one-shot dismissal on the existing UI loop.
use crate::platform::Notice;
use std::{
    cell::Cell,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT, RECT, SIZE},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::w,
};

const MILLIS: u32 = 2800;
const PASSIVE: u32 = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
const EX_STYLE: u32 = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
const TIMER: *const u16 = w!("Cliploom.Notice.Timer");

#[derive(Default)]
pub(super) struct Popup {
    window: Cell<HWND>,
    serial: Cell<usize>,
}

// A stale timer message may be queued even after KillTimer. No pointers to
// Rust objects are stored on the window, only the current nonzero timer ID.
unsafe extern "system" fn expire(hwnd: HWND, _: u32, id: usize, _: u32) {
    if id != 0 && unsafe { GetPropW(hwnd, TIMER) as usize } == id {
        hide(hwnd);
    }
}

fn hide(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe {
            let id = RemovePropW(hwnd, TIMER) as usize;
            if id != 0 {
                KillTimer(hwnd, id);
            }
            if id != 0 || IsWindowVisible(hwnd) != 0 {
                let flags = PASSIVE | SWP_HIDEWINDOW | SWP_NOZORDER;
                SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, flags);
            }
        }
    }
}

impl Popup {
    pub(super) fn hide(&self) {
        hide(self.window.get());
    }

    pub(super) fn show(&self, message: Notice) -> bool {
        self.hide();
        let mut cursor = POINT::default();
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: everything belongs to this UI thread. The monitor sample
        // does not inspect any other application's window or cursor contents.
        unsafe {
            GetPhysicalCursorPos(&mut cursor);
            let screen = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            if GetMonitorInfoW(screen, &mut monitor) == 0 {
                return false;
            }
            let area = monitor.rcWork;
            let mut hwnd = self.window.get();
            if hwnd.is_null() {
                hwnd = CreateWindowExW(
                    EX_STYLE,
                    w!("STATIC"),
                    null(),
                    WS_POPUP | WS_DISABLED,
                    area.left,
                    area.top,
                    1,
                    1,
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                );
                if hwnd.is_null() {
                    return false;
                }
                self.window.set(hwnd);
            }
            // Move while hidden so GetDpiForWindow refers to this monitor.
            let flags = SWP_NOACTIVATE | SWP_NOZORDER;
            if SetWindowPos(hwnd, null_mut(), area.left, area.top, 1, 1, flags) == 0 {
                return false;
            }
            let Some((pos, size, scale)) = place(area, GetDpiForWindow(hwnd)) else {
                return false;
            };
            if !present(hwnd, message, pos, size, scale) {
                return false;
            }
            let id = self.serial.get().wrapping_add(1).max(1);
            self.serial.set(id);
            if SetPropW(hwnd, TIMER, id as _) == 0
                || SetTimer(hwnd, id, MILLIS, Some(expire)) == 0
                || SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, PASSIVE | SWP_SHOWWINDOW) == 0
            {
                self.hide();
                return false;
            }
        }
        true
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        self.hide();
        let hwnd = self.window.take();
        if !hwnd.is_null() {
            unsafe { DestroyWindow(hwnd) };
        }
    }
}

fn place(area: RECT, dpi: u32) -> Option<(POINT, SIZE, f32)> {
    let w = area.right.checked_sub(area.left)?;
    let h = area.bottom.checked_sub(area.top)?;
    if w < 280 || h < 110 {
        return None;
    }
    // Leave room for two lines of explanation even with a narrow work area.
    let scale = (dpi.max(96) as f32 / 96.)
        .min(4.)
        .min(w as f32 / 360.)
        .min(h as f32 / 144.);
    let px = |v: f32| (v * scale).round() as i32;
    let size = SIZE {
        cx: px(520.).min(w - px(24.)),
        cy: px(96.),
    };
    let pos = POINT {
        x: area.left + (w - size.cx) / 2,
        y: area.bottom - size.cy - px(24.),
    };
    Some((pos, size, scale))
}

// GDI COLORREF has the opposite red/blue order from the design palette.
fn rgb(hex: u32) -> u32 {
    hex.swap_bytes() >> 8
}

// Only private fonts, pens and bitmaps go here, never a GDI stock object.
// Restore the previous object before releasing the temporary one.
fn selected(dc: HDC, object: HGDIOBJ, draw: impl FnOnce() -> bool) -> bool {
    if object.is_null() {
        return false;
    }
    unsafe {
        let old = SelectObject(dc, object);
        let ok = !old.is_null() && draw();
        if !old.is_null() {
            SelectObject(dc, old);
        }
        DeleteObject(object);
        ok
    }
}

fn text(
    dc: HDC,
    value: &'static str,
    mut bounds: RECT,
    height: i32,
    weight: u32,
    color: u32,
) -> bool {
    let wide: Vec<_> = value.encode_utf16().collect();
    let mut font = LOGFONTW {
        lfHeight: -height,
        lfWeight: weight as i32,
        lfCharSet: DEFAULT_CHARSET,
        lfQuality: ANTIALIASED_QUALITY,
        ..Default::default()
    };
    for (unit, c) in font
        .lfFaceName
        .iter_mut()
        .zip("Microsoft YaHei UI".encode_utf16())
    {
        *unit = c;
    }
    // SAFETY: DrawTextW borrows exactly the supplied UTF-16 slice, without modification.
    unsafe {
        selected(dc, CreateFontIndirectW(&font), || {
            let flags = DT_NOPREFIX | DT_WORDBREAK;
            SetTextColor(dc, rgb(color)) != CLR_INVALID
                && DrawTextW(dc, wide.as_ptr(), wide.len() as i32, &mut bounds, flags) != 0
        })
    }
}

fn paint(dc: HDC, size: SIZE, scale: f32, notice: Notice) -> bool {
    let px = |v: i32| (v as f32 * scale).round() as i32;
    let (ink, tint) = if notice.warning() {
        (0xc14420, 0xffefe7)
    } else {
        (0x006d60, 0xdbf2e9)
    };
    let x = size.cx;
    let y = size.cy;
    // SAFETY: stock brush and pen remain owned by GDI. Destroy the single
    // custom pen only after restoring the previous object.
    unsafe {
        if SelectObject(dc, GetStockObject(DC_BRUSH)).is_null()
            || SelectObject(dc, GetStockObject(DC_PEN)).is_null()
            || SetBkMode(dc, TRANSPARENT as i32) == 0
            || PatBlt(dc, 0, 0, x, y, BLACKNESS) == 0
        {
            return false;
        }
        SetDCBrushColor(dc, rgb(0xffffff));
        SetDCPenColor(dc, rgb(0xc9dbd5));
        if RoundRect(dc, 0, 0, x, y, px(27), px(27)) == 0 {
            return false;
        }
        SetDCBrushColor(dc, rgb(tint));
        SetDCPenColor(dc, rgb(tint));
        if Ellipse(dc, px(20), px(27), px(62), px(69)) == 0 {
            return false;
        }
        if notice.is_copy() {
            let left = x - px(76);
            let right = x - px(18);
            let radius = px(11);
            let bounds = RECT {
                left: left + px(9),
                right,
                top: px(20),
                bottom: px(41),
            };
            if RoundRect(dc, left, px(18), right, bounds.bottom, radius, radius) == 0
                || !text(dc, "仅复制", bounds, px(13), FW_BOLD, ink)
            {
                return false;
            }
        }
        let mark = if notice.warning() {
            [(41, 38), (41, 50), (41, 50)]
        } else {
            [(32, 48), (38, 54), (50, 41)]
        }
        .map(|(x, y)| POINT { x: px(x), y: px(y) });
        let pen = CreatePen(PS_SOLID, px(3), rgb(ink));
        if !selected(dc, pen, || {
            Polyline(dc, mark.as_ptr(), if notice.warning() { 2 } else { 3 }) != 0
        }) {
            return false;
        }
        if notice.warning() {
            SetDCPenColor(dc, rgb(ink));
            SetDCBrushColor(dc, rgb(ink));
            Ellipse(dc, px(39), px(54), px(44), px(59));
        }
    }
    let line = |top, bottom| RECT {
        left: px(79),
        top: px(top),
        right: x - px(16),
        bottom: px(bottom),
    };
    text(
        dc,
        notice.title(),
        line(14, 43),
        px(19),
        FW_BOLD,
        notice.title_rgb(),
    ) && text(
        dc,
        notice.detail(),
        line(47, 91),
        px(14),
        FW_NORMAL,
        0x526665,
    )
}

fn present(hwnd: HWND, notice: Notice, pos: POINT, size: SIZE, scale: f32) -> bool {
    // SAFETY: only a window-compatible bitmap in a private memory DC is
    // drawn. USER32 copies its pixels before return. Black is reserved for
    // the transparent corners; every foreground color is non-black.
    unsafe {
        let target = GetDC(hwnd);
        if target.is_null() {
            return false;
        }
        let dc = CreateCompatibleDC(target);
        if dc.is_null() {
            ReleaseDC(hwnd, target);
            return false;
        }
        let bitmap = CreateCompatibleBitmap(target, size.cx, size.cy);
        ReleaseDC(hwnd, target);
        let zero = POINT::default();
        let shown = selected(dc, bitmap, || {
            paint(dc, size, scale, notice)
                && UpdateLayeredWindow(
                    hwnd,
                    null_mut(),
                    &pos,
                    &size,
                    dc,
                    &zero,
                    0,
                    null(),
                    ULW_COLORKEY,
                ) != 0
        });
        DeleteDC(dc);
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Fault;
    use std::{
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;

    #[test]
    fn work_area_includes_taskbar_offsets_and_hidpi_limits() {
        for (w, h, dpi) in [
            (800, 556, 96),
            (800, 556, 144),
            (800, 556, 192),
            (320, 200, 144),
            (1920, 1032, 144),
        ] {
            let area = RECT {
                left: -w,
                top: 37,
                right: 0,
                bottom: 37 + h,
            };
            let (p, size, scale) = place(area, dpi).unwrap();
            assert!(
                p.x > area.left
                    && p.y > area.top
                    && p.x + size.cx < area.right
                    && p.y + size.cy < area.bottom
            );
            assert!(((p.x - area.left) - (area.right - p.x - size.cx)).abs() <= 1);
            assert!(size.cx as f32 / scale >= 335.);
            if dpi == 96 {
                assert_eq!((size.cx, size.cy), (520, 96));
            }
        }
        assert!(place(RECT::default(), 96).is_none());
        assert!(Notice::Rejected(Fault::MissingRequired).warning());
    }

    #[test]
    #[ignore = "disposable Windows session only, four fixed notices for about twelve seconds"]
    fn stock_notices() {
        assert!(std::env::var("CLIPLOOM_DISPOSABLE_DESKTOP").as_deref() == Ok("1"));
        let popup = Popup::default();
        // No Desktop adapter, clipboard connection, input injection or
        // additional process. Observe identity changes, never print handles.
        let before = unsafe { GetForegroundWindow() };
        let focus = unsafe { GetFocus() };
        assert!(!before.is_null());
        for (tag, msg) in [
            ("U27", Notice::CopiedNotSent),
            ("U34", Notice::Dispatched),
            ("U36", Notice::Rejected(Fault::MissingLinkTitle)),
            ("U38", Notice::Copied),
        ] {
            let previous = popup.serial.get();
            assert!(popup.show(msg));
            let start = Instant::now();
            let hwnd = popup.window.get();
            unsafe {
                expire(hwnd, WM_TIMER, previous, 0);
                assert!(IsWindowVisible(hwnd) != 0);
                let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                assert_eq!(style & EX_STYLE, EX_STYLE);
                let mut rect = RECT::default();
                assert_ne!(GetWindowRect(hwnd, &mut rect), 0);
                let center = POINT {
                    x: rect.left + (rect.right - rect.left) / 2,
                    y: rect.top + (rect.bottom - rect.top) / 2,
                };
                assert!(WindowFromPoint(center) != hwnd);
                println!("{tag} shown");
                loop {
                    let mut queue = MSG::default();
                    while PeekMessageW(&mut queue, hwnd, 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&queue);
                    }
                    assert!(
                        GetForegroundWindow() == before && GetFocus() == focus,
                        "focus changed"
                    );
                    if IsWindowVisible(hwnd) == 0 {
                        break;
                    }
                    assert!(
                        start.elapsed() < Duration::from_secs(5),
                        "notice still visible"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                assert!(GetPropW(hwnd, TIMER).is_null());
            }
            assert!(start.elapsed() >= Duration::from_millis(2500));
            println!("{tag} hidden after {} ms", start.elapsed().as_millis());
            thread::sleep(Duration::from_millis(200));
        }
    }
}
