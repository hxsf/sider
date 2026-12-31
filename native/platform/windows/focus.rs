//! No window titles, keyboard interception, or global keystroke history.
//! Only a pending invocation tracks the original app's control-focus changes.
use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, GetLastError, HANDLE, HWND, RECT, SetLastError,
};
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::{StationsAndDesktops::*, Threading::*};
use windows_sys::Win32::UI::{
    Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*,
};

use super::clipboard::sequence;
use crate::platform::{Binding, Fault, Permit, Sent, Target};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn window_process(window: HWND) -> Option<(u32, u32)> {
    let mut pid = 0;
    let tid = unsafe { GetWindowThreadProcessId(window, &mut pid) };
    (pid != 0 && tid != 0).then_some((pid, tid))
}

pub(super) fn is_ours(window: HWND) -> bool {
    window_process(window).is_some_and(|(pid, _)| pid == std::process::id())
}

fn process(pid: u32) -> Option<Handle> {
    let p = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if p.is_null() { None } else { Some(Handle(p)) }
}

pub(super) fn process_image(pid: u32, path: &mut [u16]) -> Option<&[u16]> {
    let p = process(pid)?;
    let mut count = u32::try_from(path.len()).ok()?;
    if unsafe { QueryFullProcessImageNameW(p.0, 0, path.as_mut_ptr(), &mut count) } == 0 {
        return None;
    }
    path.get(..count as usize)
}

pub(super) fn window_name(window: HWND) -> Option<String> {
    let (pid, _) = window_process(window)?;
    let mut path = [0u16; 1024];
    let name = process_image(pid, &mut path)?
        .rsplit(|&u| u == b'\\' as u16)
        .next()?;
    (!name.is_empty()).then(|| String::from_utf16_lossy(name))
}

fn integrity(process: HANDLE) -> Option<u32> {
    // SAFETY: the aligned output buffer is larger than TOKEN_MANDATORY_LABEL
    // plus SECURITY_MAX_SID_SIZE, and stays live while reading its SID.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = Handle(token);
        let mut storage = [0usize; 32];
        let mut written = 0;
        if GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            storage.as_mut_ptr().cast(),
            size_of_val(&storage) as u32,
            &mut written,
        ) == 0
            || written < size_of::<TOKEN_MANDATORY_LABEL>() as u32
        {
            return None;
        }
        let sid = (*storage.as_ptr().cast::<TOKEN_MANDATORY_LABEL>())
            .Label
            .Sid;
        if sid.is_null() || IsValidSid(sid) == 0 {
            return None;
        }
        let index = (*GetSidSubAuthorityCount(sid)).checked_sub(1)?;
        Some(*GetSidSubAuthority(sid, index.into()))
    }
}

fn process_stamp(pid: u32) -> Option<u64> {
    let p = process(pid)?;
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        // Never try to send to a higher-integrity or uninspectable target.
        if integrity(p.0)? > integrity(GetCurrentProcess())?
            || GetProcessTimes(p.0, &mut creation, &mut exit, &mut kernel, &mut user) == 0
        {
            return None;
        }
    }
    Some(((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64)
}

fn desktop_name(desktop: HDESK) -> Option<[u16; 256]> {
    let mut name = [0u16; 256];
    let mut size = 0;
    let ok = unsafe {
        GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &mut size,
        )
    };
    (ok != 0 && size > 2).then_some(name)
}

pub(super) fn input_available() -> bool {
    // GetAsyncKeyState also returns zero when the caller cannot see the active
    // desktop. In that state zero must not be interpreted as proof of release.
    unsafe {
        let active = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if active.is_null() {
            return false;
        }
        let current = desktop_name(GetThreadDesktop(GetCurrentThreadId()));
        let actual = desktop_name(active);
        CloseDesktop(active);
        actual.is_some() && actual == current
    }
}

pub(super) fn keys_released(trigger: u16) -> bool {
    input_available()
        && [
            VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_RETURN, VK_SPACE, VK_V, trigger,
        ]
        .into_iter()
        .all(|key| unsafe { GetAsyncKeyState(key.into()) } >= 0)
}

// The recorder stays in this window. Return is the separate Save gesture
// and must be allowed to be down when its key-down reaches the UI.
pub(super) fn binding_released(trigger: u16) -> bool {
    input_available()
        && recording_keys_up(trigger, |key| unsafe { GetAsyncKeyState(key.into()) } < 0)
}

fn recording_keys_up(trigger: u16, down: impl Fn(u16) -> bool) -> bool {
    ![VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, trigger]
        .into_iter()
        .any(down)
}

#[derive(PartialEq)]
enum Control {
    Pending,
    Known(usize),
}

fn control(window: HWND, thread: u32) -> Option<Control> {
    let mut ui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetGUIThreadInfo(thread, &mut ui) } == 0
        || ui.hwndActive != window
        || ui.flags & (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE)
            != 0
    {
        return None;
    }
    if ui.hwndFocus.is_null() {
        return Some(Control::Pending);
    }
    if window_process(ui.hwndFocus)?.0 != window_process(window)?.0 {
        return None;
    }
    let mut class = [0u16; 128];
    let n = unsafe { GetClassNameW(ui.hwndFocus, class.as_mut_ptr(), class.len() as i32) };
    if n <= 0 {
        return None;
    }
    let class = String::from_utf16_lossy(&class[..n as usize]).to_ascii_lowercase();
    if class == "edit" || class.starts_with("richedit") {
        unsafe {
            SetLastError(0);
            let style = GetWindowLongW(ui.hwndFocus, GWL_STYLE);
            // Reject known non-writable EDITs before acquiring a target and
            // again on each later probe, including just before publication.
            if (style == 0 && GetLastError() != 0) || style & (ES_PASSWORD | ES_READONLY) != 0 {
                return None;
            }
        }
    }
    Some(Control::Known(ui.hwndFocus as usize))
}

#[cfg(test)]
pub(super) fn eligible_test_edit(edit: HWND) -> bool {
    let (_, thread) = window_process(edit).expect("test edit must exist");
    matches!(control(edit, thread), Some(Control::Known(id)) if id == edit as usize)
}

#[derive(Clone, Copy)]
struct Snapshot {
    window: usize,
    pid: u32,
    thread: u32,
    created: u64,
    control: usize,
    trigger: u16,
}

impl Snapshot {
    fn capture(trigger: u16) -> Option<Self> {
        let window = unsafe { GetForegroundWindow() };
        let (pid, thread) = window_process(window)?;
        if pid == std::process::id() || !input_available() {
            return None;
        }
        let Control::Known(control) = control(window, thread)? else {
            return None;
        };
        let snapshot = Self {
            window: window as usize,
            pid,
            thread,
            trigger,
            created: process_stamp(pid)?,
            control,
        };
        snapshot.focused().then_some(snapshot)
    }

    fn same_window(self) -> bool {
        let window = self.window as HWND;
        window_process(window) == Some((self.pid, self.thread))
            && process_stamp(self.pid) == Some(self.created)
            && unsafe { IsWindowVisible(window) != 0 && IsIconic(window) == 0 }
    }

    fn focused(self) -> bool {
        matches!(self.probe(), Probe::Exact)
    }

    fn probe(self) -> Probe {
        let front = unsafe { GetForegroundWindow() };
        if front as usize != self.window {
            return if front.is_null() || is_ours(front) {
                Probe::Pending
            } else {
                Probe::Changed
            };
        }
        if !self.same_window() {
            return Probe::Changed;
        }
        let focused = control(front, self.thread);
        if unsafe { GetForegroundWindow() } != front {
            return Probe::Changed;
        }
        match focused {
            Some(Control::Pending) => Probe::Pending,
            Some(Control::Known(id)) if id == self.control => Probe::Exact,
            _ => Probe::Changed,
        }
    }
}

enum Probe {
    Pending,
    Exact,
    Changed,
}

// The first exact sample may precede delivery of queued activation events.
// The coordinator already polls pending work, so this never sleeps on the UI.
const STABLE_FOR: Duration = Duration::from_millis(20);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    AwaitPanel,
    Panel,
    Returning,
    Settling { since: Instant, parent_seen: bool },
    External,
}

impl Phase {
    /// The only permitted detour from the target is through our own panel.
    fn transition(self, original: bool, ours: bool) -> Option<Self> {
        match (self, original, ours) {
            (Self::AwaitPanel, true, false) => Some(Self::AwaitPanel),
            (Self::AwaitPanel | Self::Panel, false, true) => Some(Self::Panel),
            (Self::Returning | Self::Settling { .. } | Self::External, true, false) => Some(self),
            _ => None,
        }
    }

    /// The foreground change can precede WM_SETFOCUS. Only an explicit
    /// return may wait for it, and a different control is always terminal.
    fn verify(self, probe: Probe, now: Instant) -> Option<Self> {
        match (self, probe) {
            (Self::Returning, Probe::Pending) => Some(Self::Returning),
            (Self::Returning, Probe::Exact) => Some(Self::Settling {
                since: now,
                parent_seen: false,
            }),
            (Self::Settling { since, .. }, Probe::Exact)
                if now.duration_since(since) < STABLE_FOR =>
            {
                Some(self)
            }
            (Self::Settling { .. } | Self::External, Probe::Exact) => Some(Self::External),
            _ => None,
        }
    }

    // Activating a top-level window can notify EVENT_OBJECT_FOCUS for
    // that window before its focused child. Ignore this one notification
    // only during our own return and only if the live child already matches.
    fn control_event(self, original_window: bool, probe: Probe, now: Instant) -> Option<Self> {
        match (self, original_window, probe) {
            (
                Self::Returning
                | Self::Settling {
                    parent_seen: false, ..
                },
                true,
                Probe::Exact,
            ) => Some(Self::Settling {
                since: now,
                parent_seen: true,
            }),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Focus {
    token: Arc<AtomicU64>,
    watch: Cell<Option<(Snapshot, Phase)>>,
    control_hook: Cell<HWINEVENTHOOK>,
}

// The callback runs on the same message loop that installed it. Its source
// is restricted to the target process, and no contents or keys are queried.
unsafe extern "system" fn control_changed(
    hook: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if let Some(state) = super::state()
        && state.focus.control_hook.get() == hook
        && let Some((snapshot, phase)) = state.focus.watch.get()
        && snapshot.control != window as usize
    {
        let matches = snapshot.window == window as usize;
        let next = phase.control_event(matches, snapshot.probe(), Instant::now());
        if state.focus.control_hook.get() == hook {
            if let Some(next) = next {
                state.focus.watch.set(Some((snapshot, next)));
            } else {
                state.focus.clear();
            }
        }
    }
}

impl Focus {
    pub(super) fn panel_center(&self) -> Option<(f32, f32)> {
        let (s, Phase::AwaitPanel | Phase::Panel) = self.watch.get()? else {
            return None;
        };
        let mut rect = RECT::default();
        // The CPUI/winit event thread uses per-monitor DPI awareness.
        if !s.same_window()
            || unsafe { GetWindowRect(s.window as HWND, &mut rect) } == 0
            || rect.left >= rect.right
            || rect.top >= rect.bottom
        {
            return None;
        }
        Some((
            (rect.left as f32 + rect.right as f32) / 2.0,
            (rect.top as f32 + rect.bottom as f32) / 2.0,
        ))
    }

    pub(super) fn clear(&self) {
        self.watch.set(None);
        self.token.fetch_add(1, Ordering::AcqRel);
        let hook = self.control_hook.replace(null_mut());
        if !hook.is_null() {
            unsafe {
                UnhookWinEvent(hook);
            }
        }
    }

    pub(super) fn capture(&self, binding: Binding, trigger: u16) -> Option<Target> {
        if self.watch.get().is_some() {
            return None; // A repeated shortcut cannot retarget a live operation.
        }
        let snapshot = Snapshot::capture(trigger)?;
        let app = window_name(snapshot.window as HWND)?;
        let phase = if binding == Binding::Panel {
            Phase::AwaitPanel
        } else {
            Phase::External
        };
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_FOCUS,
                EVENT_OBJECT_FOCUS,
                null_mut(),
                Some(control_changed),
                snapshot.pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_null() {
            return None;
        }
        if !snapshot.focused() || self.watch.get().is_some() {
            unsafe {
                UnhookWinEvent(hook);
            }
            return None;
        }
        let token = self.token.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.control_hook.set(hook);
        self.watch.set(Some((snapshot, phase)));
        Some(Target { token, app })
    }

    pub(super) fn changed(&self, window: HWND) {
        let Some((s, phase)) = self.watch.get() else {
            return;
        };
        match phase.transition(s.window == window as usize, is_ours(window)) {
            Some(next) => self.watch.set(Some((s, next))),
            None => self.clear(),
        }
    }

    pub(super) fn released(&self) -> bool {
        self.watch
            .get()
            .is_some_and(|(s, _)| keys_released(s.trigger))
    }

    fn snapshot(&self, target: &Target) -> Option<(Snapshot, Phase)> {
        if self.token.load(Ordering::Acquire) != target.token {
            return None;
        }
        self.watch.get()
    }

    pub(super) fn restore(&self, target: &Target) -> Result<(), Fault> {
        let Some((s, Phase::Panel | Phase::AwaitPanel)) = self.snapshot(target) else {
            return Err(Fault::NoTarget);
        };
        if !input_available() || !s.same_window() || !is_ours(unsafe { GetForegroundWindow() }) {
            self.clear();
            return Err(Fault::NoTarget);
        }
        self.watch.set(Some((s, Phase::Returning)));
        // Activation is asynchronous. A positive result does not prove focus.
        if unsafe { SetForegroundWindow(s.window as HWND) } == 0 {
            self.clear();
            return Err(Fault::NoTarget);
        }
        Ok(())
    }

    pub(super) fn focused(&self, target: &Target) -> bool {
        let Some((s, phase)) = self.snapshot(target) else {
            return false;
        };
        let next = phase.verify(s.probe(), Instant::now());
        if self.token.load(Ordering::Acquire) != target.token {
            return false;
        }
        match next {
            Some(phase) => {
                self.watch.set(Some((s, phase)));
                phase == Phase::External
            }
            _ => {
                self.clear();
                false
            }
        }
    }

    pub(super) fn permit(&self, target: &Target) -> Permit {
        let expected = target.token;
        let epoch = self.token.clone();
        let state = self.snapshot(target);
        Arc::new(move || {
            let Some((s, Phase::External)) = state else {
                return false;
            };
            epoch.load(Ordering::Acquire) == expected
                && keys_released(s.trigger)
                && s.focused()
                && epoch.load(Ordering::Acquire) == expected
        })
    }

    pub(super) fn send(&self, target: &Target, generation: u64, permit: &Permit) -> Sent {
        let keys = [
            input(VK_CONTROL, 0),
            input(VK_V, 0),
            input(VK_V, KEYEVENTF_KEYUP),
            input(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        if !self.focused(target)
            || !self.released()
            || sequence() != Some(generation)
            || self.token.load(Ordering::Acquire) != target.token
            || !permit()
        {
            return Sent::None;
        }
        // No automatic fallback, extra input, or repeated request on partial delivery.
        match unsafe { SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32) } {
            4 => Sent::Dispatched,
            0 => Sent::None,
            _ => Sent::Unknown,
        }
    }
}

fn input(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Instant, Phase::*, Probe::*, STABLE_FOR};

    #[test]
    fn saving_a_recorded_chord_accepts_return_down_but_requires_the_candidate_up() {
        use super::{
            VK_CONTROL, VK_K, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT, VK_SPACE, VK_V,
            recording_keys_up,
        };
        for primary in [VK_K, VK_SPACE, VK_V] {
            assert!(recording_keys_up(primary, |key| key == VK_RETURN));
            for held in [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, primary] {
                assert!(!recording_keys_up(primary, |key| key == VK_RETURN || key == held));
            }
        }
    }

    #[test]
    fn panel_must_explicitly_authorize_return() {
        assert_eq!(AwaitPanel.transition(false, true), Some(Panel));
        assert_eq!(Panel.transition(true, false), None);
        assert_eq!(Returning.transition(true, false), Some(Returning));
        assert_eq!(Panel.transition(false, false), None);
        assert_eq!(Returning.transition(false, false), None);
    }

    #[test]
    fn direct_mode_forbids_every_detour() {
        assert_eq!(External.transition(true, false), Some(External));
        assert_eq!(External.transition(false, true), None);
        assert_eq!(External.transition(false, false), None);
    }

    #[test]
    fn changed_control_during_return_cannot_be_revalidated() {
        let now = Instant::now();
        assert_eq!(Returning.verify(Pending, now), Some(Returning));
        assert_eq!(External.verify(Pending, now), None);
        let settling = Returning.verify(Exact, now).unwrap();
        for phase in [Returning, settling, External] {
            let revoked = phase.verify(Changed, now);
            assert_eq!(revoked, None);
            assert_eq!(revoked.and_then(|p| p.verify(Exact, now)), None);
        }
    }

    #[test]
    fn only_the_panel_path_waits_for_two_stable_samples() {
        let now = Instant::now();
        assert_eq!(External.verify(Exact, now), Some(External));
        let settling = Returning.verify(Exact, now).unwrap();
        assert_ne!(settling, External);
        assert_eq!(settling.verify(Exact, now), Some(settling));
        assert_eq!(settling.verify(Exact, now + STABLE_FOR), Some(External));
        assert_eq!(settling.verify(Pending, now), None);
        assert_eq!(settling.transition(false, false), None);
    }

    #[test]
    fn only_a_verified_return_can_consume_one_parent_notification() {
        let now = Instant::now();
        let early = Returning.control_event(true, Exact, now).unwrap();
        let late = Returning
            .verify(Exact, now)
            .unwrap()
            .control_event(true, Exact, now);
        assert_eq!(late, Some(early));
        assert_eq!(early.control_event(true, Exact, now), None);
        assert_eq!(External.control_event(true, Exact, now), None);
        assert_eq!(Returning.control_event(true, Pending, now), None);
        assert_eq!(Returning.control_event(true, Changed, now), None);
        assert_eq!(Returning.control_event(false, Exact, now), None);
        assert_eq!(Panel.control_event(true, Exact, now), None);
    }
}
