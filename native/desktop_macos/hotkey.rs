//! T03. Two independent Carbon registrations in one process, no key events.
use cliploom::platform::{Binding, Desktop, Fault, Host, Key};
use objc2::{MainThreadMarker, rc::autoreleasepool};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    sync::Arc,
};

#[repr(C)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: HotKeyId,
        target: *mut c_void,
        options: u32,
        handle: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(handle: *mut c_void) -> i32;
}

const EXISTS: i32 = -9878; // eventHotKeyExistsErr
const MODIFIERS: u32 = (1 << 12) | (1 << 11) | (1 << 9); // Control + Option + Shift
const G: u32 = 5;
const U: u32 = 32;

struct Other(NonNull<c_void>);
impl Other {
    fn claim(code: u32) -> Result<Self, i32> {
        let id = HotKeyId {
            signature: u32::from_be_bytes(*b"CT03"),
            id: code,
        };
        let mut handle = ptr::null_mut();
        // SAFETY: main thread, live AppKit target, kEventHotKeyExclusive.
        let status = unsafe {
            RegisterEventHotKey(
                code,
                MODIFIERS,
                id,
                GetApplicationEventTarget(),
                1,
                &mut handle,
            )
        };
        if status != 0 {
            return Err(status);
        }
        Ok(Self(
            NonNull::new(handle).expect("missing Carbon registration"),
        ))
    }
}
impl Drop for Other {
    fn drop(&mut self) {
        // SAFETY: this object owns exactly one main-thread registration.
        let status = unsafe { UnregisterEventHotKey(self.0.as_ptr()) };
        assert!(status == 0 || std::thread::panicking());
    }
}

pub(super) fn probe() {
    autoreleasepool(|_| {
        let mtm = MainThreadMarker::new().expect("AppKit main thread");
        let app = NSApplication::sharedApplication(mtm);
        let policy = NSApplicationActivationPolicy::Prohibited;
        assert!(app.activationPolicy() == policy || app.setActivationPolicy(policy));
        assert!(!app.isActive() && app.keyWindow().is_none());

        // The actual adapter owns the registrations, but no Session or
        // clipboard worker runs. Never try to activate another application.
        let mut host = Desktop::start(Arc::new(|_| {})).unwrap();
        host.set_binding_capture(true);
        let chord = |c| Some(Key::new(Key::CTRL | Key::ALT | Key::SHIFT, c).unwrap());
        host.bind(Binding::Panel, chord('U')).unwrap();
        let held = Other::claim(G).expect("T03 candidate was not free");
        assert_eq!(host.bind(Binding::Panel, chord('G')), Err(Fault::Conflict));
        assert!(matches!(Other::claim(U), Err(EXISTS)));
        drop(held);
        host.bind(Binding::Panel, chord('G')).unwrap();
        drop(Other::claim(U).expect("T03 previous key was not released"));
        assert!(matches!(Other::claim(G), Err(EXISTS)));
        drop(host);
        drop(Other::claim(G).expect("T03 new key was not released"));
        assert!(!app.isActive() && app.keyWindow().is_none());
    });
    println!(
        "PASS T03_HOTKEY os=macos other_registration=1 conflict=1 retained=1 rebound=1 released=1 sent=0"
    );
}
