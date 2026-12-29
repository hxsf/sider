//! Disposable desktop only. Each process inspects just its own test EDITs.
use super::*;
use std::{
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};

const SAMPLE: &str = "Cliploom synthetic 527";
const CHILD: &str = "CLIPLOOM_TEST_RECEIVER";
const OBSERVE_AFTER_MATCH: Duration = Duration::from_secs(3);

#[track_caller]
fn pump<T>(ready: impl FnMut() -> Option<T>) -> T {
    pump_observing(|_| (), ready)
}

#[track_caller]
fn pump_observing<T>(mut observe: impl FnMut(&MSG), mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                observe(&msg);
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if let Some(result) = ready() {
            return result;
        }
        assert!(Instant::now() < deadline, "disposable desktop timed out");
        thread::sleep(Duration::from_millis(2));
    }
}

struct Edit(HWND);
impl Edit {
    fn create(style: i32, activate: bool) -> Self {
        unsafe {
            let window = CreateWindowExW(
                0,
                w!("EDIT"),
                w!(""),
                WS_OVERLAPPEDWINDOW | style as u32 | if activate { WS_VISIBLE } else { 0 },
                if activate { 30 } else { 460 },
                30,
                410,
                100,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!window.is_null());
            if activate {
                SetForegroundWindow(window);
                SetFocus(window);
            } else {
                ShowWindow(window, SW_SHOWNOACTIVATE);
            }
            Self(window)
        }
    }

    fn empty(&self) -> bool {
        assert!(focus::is_ours(self.0), "test EDIT disappeared");
        unsafe {
            SetLastError(0);
            let empty = GetWindowTextLengthW(self.0) == 0;
            assert!(
                !empty || GetLastError() == 0,
                "test EDIT length unavailable"
            );
            empty
        }
    }
}
impl Drop for Edit {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

struct Receiver(Child);
impl Drop for Receiver {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn foreground(pid: u32) -> Option<HWND> {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut actual = 0;
        let tid = GetWindowThreadProcessId(hwnd, &mut actual);
        if tid == 0 || pid != actual {
            return None;
        }
        // A window can be in front before the new EDIT receives focus.
        // Wait for this synthetic window's readiness before issuing a shortcut.
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        (GetGUIThreadInfo(tid, &mut info) != 0 && info.hwndActive == hwnd && info.hwndFocus == hwnd)
            .then_some(hwnd)
    }
}

// Window managers may still apply the initial activation after the child
// has received focus. Simulate the time taken to choose a shortcut in an
// already active edit field before starting each new test invocation.
fn wait_for_active_edit(pid: u32, expected: Option<HWND>) -> HWND {
    let mut seen = None;
    pump(|| {
        let Some(hwnd) = foreground(pid).filter(|h| expected.is_none_or(|w| w == *h)) else {
            seen = None;
            return None;
        };
        let (current, start) = seen.get_or_insert_with(|| (hwnd, Instant::now()));
        if *current != hwnd {
            seen = None;
            return None;
        }
        (start.elapsed() >= Duration::from_millis(60)).then_some(hwnd)
    })
}

// A queued character and a paste message can belong to the same keystroke.
// Only the V keydown is required: EDIT may handle WM_PASTE synchronously.
#[derive(Default)]
struct PasteInput {
    key: Cell<bool>,
    character: Cell<bool>,
    paste: Cell<bool>,
}

impl PasteInput {
    fn observe(&self, message: &MSG, original: bool) -> Result<(), &'static str> {
        let seen = match message.message {
            WM_KEYDOWN | WM_SYSKEYDOWN if message.wParam == VK_V as usize => &self.key,
            WM_CHAR if message.wParam == 22 => &self.character,
            WM_PASTE => &self.paste,
            _ => return Ok(()),
        };
        if !original {
            return Err("paste input reached another EDIT");
        }
        // A single queued message can represent multiple key repeats.
        if message.message != WM_PASTE
            && (message.lParam & 0xffff != 1 || message.lParam & (1 << 30) != 0)
        {
            return Err("invalid or repeated paste input");
        }
        if seen.replace(true) {
            return Err("duplicate paste input");
        }
        Ok(())
    }
}

#[test]
fn a_paste_requires_one_nonrepeated_keydown_at_the_original_edit() {
    let input = PasteInput::default();
    let mut msg = MSG {
        message: WM_KEYDOWN,
        wParam: VK_V as usize,
        lParam: 1,
        ..Default::default()
    };
    assert!(input.observe(&msg, false).is_err());
    for invalid in [0, 2, (1 << 30) | 1] {
        msg.lParam = invalid;
        assert!(input.observe(&msg, true).is_err());
    }
    assert!(!input.key.get());
    msg.lParam = 1;
    input.observe(&msg, true).unwrap();
    assert!(input.key.get());
    assert!(input.observe(&msg, true).is_err());
    msg.message = WM_CHAR;
    msg.wParam = 22;
    input.observe(&msg, true).unwrap();
    msg.message = WM_PASTE;
    msg.wParam = 0;
    msg.lParam = 0;
    input.observe(&msg, true).unwrap();
    assert!(input.observe(&msg, true).is_err());
}

fn check_sample(
    text: &[u16],
    other_empty: bool,
    saw_v: bool,
    first: &mut Option<Instant>,
    now: Instant,
) -> Result<bool, &'static str> {
    if !other_empty {
        return Err("another test EDIT changed");
    }
    if text.is_empty() && first.is_none() {
        return Ok(false);
    }
    if !saw_v {
        return Err("test EDIT changed without receiving the paste key");
    }
    if !text.iter().copied().eq(SAMPLE.encode_utf16()) {
        return Err("unexpected, lost or repeated insertion");
    }
    Ok(now.duration_since(*first.get_or_insert(now)) >= OBSERVE_AFTER_MATCH)
}

#[test]
fn exact_match_must_survive_the_observation_window_alone() {
    let mut first = None;
    let now = Instant::now();
    let later = now + OBSERVE_AFTER_MATCH;
    let expected: Vec<_> = SAMPLE.encode_utf16().collect();
    assert_eq!(check_sample(&[], true, false, &mut first, now), Ok(false));
    assert!(check_sample(&expected, true, false, &mut first, now).is_err());
    assert_eq!(
        check_sample(&expected, true, true, &mut first, now),
        Ok(false)
    );
    assert!(check_sample(&expected.repeat(2), true, true, &mut first, later).is_err());
    assert!(check_sample(&[], true, true, &mut first, later).is_err());
    assert!(check_sample(&expected, false, true, &mut first, later).is_err());
    assert_eq!(
        check_sample(&expected, true, true, &mut first, later),
        Ok(true)
    );
}

fn observe_receiver() {
    let receiver = Edit::create(0, true);
    let other = Edit::create(0, false);
    let mut first = None;
    let input = PasteInput::default();
    pump_observing(
        |message| {
            if message.hwnd != receiver.0 && message.hwnd != other.0 {
                return;
            }
            input
                .observe(message, message.hwnd == receiver.0)
                .expect("test input mismatch");
        },
        || {
            assert!(focus::is_ours(receiver.0), "test EDIT disappeared");
            let mut text = [0u16; 128];
            let len = unsafe { GetWindowTextW(receiver.0, text.as_mut_ptr(), text.len() as i32) };
            if first.is_none() && len > 0 {
                assert!(foreground(std::process::id()) == Some(receiver.0));
            }
            check_sample(
                &text[..len as usize],
                other.empty(),
                input.key.get(),
                &mut first,
                Instant::now(),
            )
            .expect("test receiver mismatch")
            .then_some(())
        },
    );

    // Only after observing the complete positive case. These are local
    // eligibility checks, never attempts to paste into protected fields.
    assert!(focus::eligible_test_edit(receiver.0));
    for style in [ES_READONLY, ES_PASSWORD] {
        let blocked = Edit::create(style, true);
        wait_for_active_edit(std::process::id(), Some(blocked.0));
        assert_eq!(
            unsafe { GetWindowLongW(blocked.0, GWL_STYLE) } & style,
            style
        );
        assert!(!focus::eligible_test_edit(blocked.0));
    }
}

#[test]
#[ignore = "uses clipboard and SendInput, private disposable desktop with clipboard sharing disabled only"]
fn isolated_receiver() {
    assert_eq!(
        std::env::var("CLIPLOOM_DISPOSABLE_DESKTOP").as_deref(),
        Ok("1")
    );
    if std::env::var_os(CHILD).is_some() {
        observe_receiver();
        return;
    }

    let (tx, rx) = std::sync::mpsc::channel();
    let mut host = Desktop::start(Arc::new(move |event| {
        let _ = tx.send(event);
    }))
    .unwrap();
    assert!(host.state.hook.get().is_null());
    let generation = clipboard::seed(host.state.hwnd, SAMPLE);
    let mut child = Receiver(
        Command::new(std::env::current_exe().unwrap())
            .env(CHILD, "1")
            .args([
                "--exact",
                "platform::windows::delivery::isolated_receiver",
                "--ignored",
            ])
            .spawn()
            .unwrap(),
    );
    let pid = child.0.id();
    let original = wait_for_active_edit(pid, None);
    host.bind(Binding::Panel, Some(Key::K)).unwrap();
    let shortcut = host.state.shortcuts[0].get().unwrap();
    host.state
        .hot_key(shortcut.id, HOT_MODS | (u32::from(VK_K) << 16));
    let invocation = rx
        .try_iter()
        .find_map(|event| match event {
            NativeEvent::Panel(invocation) => Some(invocation),
            _ => None,
        })
        .unwrap();
    assert_eq!(invocation.generation, Some(generation));
    assert!(invocation.target.is_none());
    assert!(host.state.hook.get().is_null());
    let mut cursor = POINT::default();
    assert_ne!(unsafe { GetPhysicalCursorPos(&mut cursor) }, 0);
    assert_eq!(host.panel_point(), Some((cursor.x as f32, cursor.y as f32)));
    host.set_send_enabled(true);
    assert!(host.send_available());
    host.state.suspend(LOCKED, true);
    assert!(host.state.hook.get().is_null());
    assert_eq!(host.panel_point(), None);
    host.state.suspend(LOCKED, false);
    assert!(host.send_available());
    let capture = |host: &Desktop, binding| {
        assert_eq!(foreground(pid), Some(original));
        host.state
            .focus
            .capture(binding, VK_K)
            .expect("synthetic target")
    };
    let direct = capture(&host, Binding::Direct);
    let old_permit = host.focus_permit(&direct);
    assert!(old_permit());
    let panel = Edit::create(0, true);
    wait_for_active_edit(std::process::id(), Some(panel.0));
    assert!(!host.focused(&direct));
    assert_ne!(unsafe { SetForegroundWindow(original) }, 0);
    wait_for_active_edit(pid, Some(original));
    assert!(!old_permit());
    host.forget_target();

    let target = capture(&host, Binding::Panel);
    let mut rect = windows_sys::Win32::Foundation::RECT::default();
    assert_ne!(unsafe { GetWindowRect(original, &mut rect) }, 0);
    assert_eq!(
        host.panel_point(),
        Some((
            (rect.left + rect.right) as f32 / 2.0,
            (rect.top + rect.bottom) as f32 / 2.0,
        ))
    );
    unsafe {
        SetForegroundWindow(panel.0);
    }
    wait_for_active_edit(std::process::id(), Some(panel.0));
    host.restore(&target).unwrap();
    unsafe {
        ShowWindow(panel.0, SW_HIDE);
    }
    pump(|| (host.focused(&target) && host.released()).then_some(()));
    assert_eq!(foreground(pid), Some(original));
    let permit = host.focus_permit(&target);
    assert_eq!(host.send(&target, generation - 1, &permit), Sent::None);
    assert_eq!(foreground(pid), Some(original));
    assert_eq!(host.send(&target, generation, &permit), Sent::Dispatched);
    host.set_send_enabled(false);
    assert!(host.state.hook.get().is_null());
    assert!(!permit());
    let result = pump(|| {
        assert!(panel.empty(), "paste changed the test panel");
        child.0.try_wait().unwrap()
    });
    assert!(
        result.success(),
        "receiver did not acknowledge the synthetic paste"
    );
}
