//! Disposable desktop only. The receiver is a second invocation of this test
//! binary. It owns the only edit field whose contents are inspected.
use super::*;
use std::{
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

const SAMPLE: &str = "Cliploom synthetic 527";
const CHILD: &str = "CLIPLOOM_TEST_RECEIVER";

#[track_caller]
fn pump<T>(mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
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
    fn create() -> Self {
        unsafe {
            let window = CreateWindowExW(
                0,
                w!("EDIT"),
                w!(""),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                30,
                30,
                410,
                100,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!window.is_null());
            SetForegroundWindow(window);
            SetFocus(window);
            Self(window)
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

#[test]
#[ignore = "uses clipboard and SendInput, private disposable desktop with clipboard sharing disabled only"]
fn isolated_receiver() {
    assert_eq!(
        std::env::var("CLIPLOOM_DISPOSABLE_DESKTOP").as_deref(),
        Ok("1")
    );
    if std::env::var_os(CHILD).is_some() {
        let receiver = Edit::create();
        let inserted = pump(|| {
            let mut text = [0u16; 128];
            let len = unsafe { GetWindowTextW(receiver.0, text.as_mut_ptr(), text.len() as i32) };
            (len > 0).then(|| String::from_utf16_lossy(&text[..len as usize]))
        });
        assert!(inserted == SAMPLE, "unexpected receiver content");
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
    let panel = Edit::create();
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
    let result = pump(|| child.0.try_wait().unwrap());
    assert!(
        result.success(),
        "receiver did not acknowledge the synthetic paste"
    );
}
