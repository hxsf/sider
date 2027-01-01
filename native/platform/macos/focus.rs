//! A logical target contains no native address. All AX references and the
//! observer live on the AppKit thread. Event delivery to an unrelated app,
//! or an observed move to a different control, revokes the original lease.
use super::guard::{Change, Guard};
use super::*;
use objc2::{
    rc::{Retained, autoreleasepool},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSRunningApplication, NSWorkspace,
};
use objc2_foundation::{NSObjectProtocol, NSString, ns_string};
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};

type Ref = *mut c_void;
type ObserverFn = unsafe extern "C" fn(Ref, Ref, Ref, Ref);

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> u8;
    static kAXTrustedCheckOptionPrompt: Ref;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCreateSystemWide() -> Ref;
    fn AXUIElementGetTypeID() -> usize;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: Ref, kind: u32, out: Ref) -> u8;
    fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    fn AXUIElementGetPid(element: Ref, pid: *mut i32) -> i32;
    fn AXUIElementCopyAttributeValue(element: Ref, name: Ref, out: *mut Ref) -> i32;
    fn AXObserverCreate(pid: i32, callback: ObserverFn, out: *mut Ref) -> i32;
    fn AXObserverAddNotification(observer: Ref, app: Ref, name: Ref, refcon: Ref) -> i32;
    fn AXObserverGetRunLoopSource(observer: Ref) -> Ref;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: Ref);
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFEqual(one: Ref, other: Ref) -> u8;
    fn CFRunLoopGetMain() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFRunLoopRemoveSource(run_loop: Ref, source: Ref, mode: Ref);
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: Ref,
        value_callbacks: Ref,
    ) -> Ref;
    static kCFBooleanTrue: Ref;
    static kCFRunLoopCommonModes: Ref;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightPostEventAccess() -> bool;
    fn CGRequestPostEventAccess() -> bool;
    fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
    fn CGEventSetFlags(event: Ref, flags: u64);
    fn CGEventPostToPid(pid: i32, event: Ref);
}
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

pub(super) fn trusted() -> bool {
    // SAFETY: both are prompt-free preflight APIs.
    unsafe { AXIsProcessTrusted() != 0 && CGPreflightPostEventAccess() }
}

pub(super) fn ask() {
    // Called only from an explicit UI action, not from launch or a hotkey.
    // SAFETY: the key and value are immortal framework constants. Their
    // borrowed pointers remain valid throughout the synchronous API call.
    unsafe {
        if AXIsProcessTrusted() == 0 {
            let options = CFDictionaryCreate(
                null_mut(),
                &raw const kAXTrustedCheckOptionPrompt,
                &raw const kCFBooleanTrue,
                1,
                null_mut(),
                null_mut(),
            );
            if let Some(dict) = Owned::new(options) {
                AXIsProcessTrustedWithOptions(dict.raw());
            }
        } else if !CGPreflightPostEventAccess() {
            CGRequestPostEventAccess();
        }
    }
}

// Owning +1 references only. NonNull deliberately keeps these handles !Send.
struct Owned(NonNull<c_void>);
impl Owned {
    fn new(value: Ref) -> Option<Self> {
        NonNull::new(value).map(Self)
    }
    fn raw(&self) -> Ref {
        self.0.as_ptr()
    }

    fn same(&self, other: &Self) -> bool {
        // SAFETY: the two objects are live AX elements.
        unsafe { CFEqual(self.raw(), other.raw()) != 0 }
    }

    fn element_pid(&self) -> Option<i32> {
        let mut pid = 0;
        // SAFETY: AX attribute values can be arbitrary CF objects. Check
        // their exact dynamic type before handing them to an element API.
        unsafe {
            (CFGetTypeID(self.raw()) == AXUIElementGetTypeID()
                && AXUIElementGetPid(self.raw(), &mut pid) == 0)
                .then_some(pid)
        }
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: matching a successful Core Foundation Create or Copy call.
        unsafe { CFRelease(self.raw()) }
    }
}

// NSString and CFString are toll-free bridged. The caller supplies a
// constant identifier, never the text of a field or a document title.
fn name(value: &'static NSString) -> Ref {
    std::ptr::from_ref(value).cast_mut().cast()
}

struct Element(Owned);
impl Element {
    fn new(raw: Ref) -> Option<Self> {
        let this = Self(Owned::new(raw)?);
        // SAFETY: valid AXUIElement. Do not let an unresponsive process
        // impose the system default multi-second timeout on our UI.
        (unsafe { AXUIElementSetMessagingTimeout(this.0.raw(), 0.015) } == 0).then_some(this)
    }

    fn attr(&self, attr: &'static NSString) -> Result<Owned, i32> {
        let mut out = null_mut();
        // SAFETY: out is a writable AX value slot. Read it only on success.
        let err = unsafe { AXUIElementCopyAttributeValue(self.0.raw(), name(attr), &mut out) };
        if err != 0 {
            return Err(err);
        }
        Owned::new(out).ok_or(-25200)
    }

    fn elements(&self, pid: i32) -> Option<(Owned, Owned)> {
        let window = self.attr(ns_string!("AXFocusedWindow")).ok()?;
        let focus = self.attr(ns_string!("AXFocusedUIElement")).ok()?;
        if window.element_pid() != Some(pid) || focus.element_pid() != Some(pid) {
            return None;
        }
        // SAFETY: both objects passed the AX type and PID check above.
        if unsafe { AXUIElementSetMessagingTimeout(focus.raw(), 0.015) } != 0 {
            return None;
        }
        let focus = Element(focus);
        match focus.attr(ns_string!("AXSubrole")) {
            Ok(subrole) => {
                // SAFETY: AXSubrole is a CFString.
                if unsafe { CFEqual(subrole.raw(), name(ns_string!("AXSecureTextField"))) } != 0 {
                    return None;
                }
            }
            // Some standard text controls have no subrole. An actual IPC
            // error, including timeout, is not an absent subrole.
            Err(-25205 | -25212) => {}
            Err(_) => return None,
        }
        Some((window, focus.0))
    }
}

struct Watch {
    observer: Owned,
}
impl Watch {
    fn install(pid: i32, app: &Element) -> Option<Self> {
        let mut raw = null_mut();
        // SAFETY: no context pointer escapes. Both registrations use the
        // same retained observer, delivered only on the main run loop.
        unsafe {
            if AXObserverCreate(pid, changed, &mut raw) != 0 {
                return None;
            }
            let observer = Owned::new(raw)?;
            for event in [
                ns_string!("AXFocusedWindowChanged"),
                ns_string!("AXFocusedUIElementChanged"),
            ] {
                if AXObserverAddNotification(observer.raw(), app.0.raw(), name(event), null_mut())
                    != 0
                {
                    return None;
                }
            }
            let source = AXObserverGetRunLoopSource(observer.raw());
            if source.is_null() {
                return None;
            }
            CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
            Some(Self { observer })
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: pair with install before releasing the observer. AX
        // unregisters its outstanding notifications upon final release.
        unsafe {
            CFRunLoopRemoveSource(
                CFRunLoopGetMain(),
                AXObserverGetRunLoopSource(self.observer.raw()),
                kCFRunLoopCommonModes,
            );
        }
    }
}

unsafe extern "C" fn changed(observer: Ref, element: Ref, notification: Ref, _: Ref) {
    with_state(|state| {
        if let Some(s) = state.current()
            && s.watch.observer.raw() == observer
        {
            s.focus_change(element, notification);
        }
    });
}

pub(super) struct Session {
    token: u64,
    pid: i32,
    app: Retained<NSRunningApplication>,
    element: Element,
    window: Owned,
    panel_center: Option<(f32, f32)>,
    control: Owned,
    watch: Watch,
    guard: Guard,
}

pub(super) fn front() -> Option<Retained<NSRunningApplication>> {
    NSWorkspace::sharedWorkspace().frontmostApplication()
}

pub(super) fn ours(pid: i32) -> bool {
    pid as u32 == std::process::id()
}

fn front_matches(app: &NSRunningApplication) -> bool {
    !app.isTerminated() && app.isActive() && front().as_deref() == Some(app)
}

fn ax_front_pid() -> Option<i32> {
    // SAFETY: the system-wide element and the focused app are retained
    // only for the duration of this identity check.
    let system = Element::new(unsafe { AXUIElementCreateSystemWide() })?;
    let focused = system.attr(ns_string!("AXFocusedApplication")).ok()?;
    focused.element_pid()
}

pub(super) fn input_restricted() -> bool {
    // SAFETY: query the system's secure-input flag, without reading any keys.
    unsafe { IsSecureEventInputEnabled() != 0 }
}
fn input_available() -> bool {
    trusted() && !input_restricted()
}

// Geometry is optional and only taken from the already identified focused
// window. There is no window enumeration and no request for document data.
fn panel_center(window: &Element) -> Option<(f32, f32)> {
    use objc2_foundation::{NSPoint, NSSize};
    let screens = objc2_app_kit::NSScreen::screens(MainThreadMarker::new()?);
    if screens.len() < 2 {
        return None;
    }
    // SAFETY: capture checked that the value was an AX window of the live
    // process. Limit each of the two geometry probes to a short IPC timeout.
    if unsafe { AXUIElementSetMessagingTimeout(window.0.raw(), 0.005) } != 0 {
        return None;
    }
    let pos = window.attr(ns_string!("AXPosition")).ok()?;
    let size = window.attr(ns_string!("AXSize")).ok()?;
    let mut p = NSPoint::new(0., 0.);
    let mut s = NSSize::new(0., 0.);
    // SAFETY: check the CF types before unwrapping. AXValueGetValue verifies
    // the requested type (CGPoint = 1, CGSize = 2) before writing the result.
    unsafe {
        if CFGetTypeID(pos.raw()) != AXValueGetTypeID()
            || CFGetTypeID(size.raw()) != AXValueGetTypeID()
            || AXValueGetValue(pos.raw(), 1, (&raw mut p).cast()) == 0
            || AXValueGetValue(size.raw(), 2, (&raw mut s).cast()) == 0
        {
            return None;
        }
    }
    let primary = screens.firstObject()?.frame();
    let bounds = screens.to_vec().into_iter().map(|screen| {
        let r = screen.frame();
        (r.origin.x, r.origin.y, r.size.width, r.size.height)
    });
    display::target_screen(
        primary.origin.y + primary.size.height,
        (p.x, p.y, s.width, s.height),
        bounds,
    )
}

impl Session {
    pub(super) fn capture(
        app: Retained<NSRunningApplication>,
        token: u64,
        binding: Binding,
    ) -> Option<Self> {
        let pid = app.processIdentifier();
        if pid <= 0
            || ours(pid)
            || !input_available()
            || !front_matches(&app)
            || ax_front_pid() != Some(pid)
        {
            return None;
        }
        // SAFETY: positive pid of the identified active application.
        let element = Element::new(unsafe { AXUIElementCreateApplication(pid) })?;
        let watch = Watch::install(pid, &element)?;
        let (window, control) = element.elements(pid)?;
        let window = Element(window);
        let center = if binding == Binding::Panel {
            panel_center(&window)
        } else {
            None
        };
        if !front_matches(&app) || ax_front_pid() != Some(pid) {
            return None;
        }
        Some(Self {
            token,
            pid,
            app,
            element,
            window: window.0,
            panel_center: center,
            control,
            watch,
            guard: Guard::new(binding == Binding::Panel),
        })
    }

    pub(super) fn panel_point(&self) -> Option<(f32, f32)> {
        self.guard.active().then_some(self.panel_center).flatten()
    }
    pub(super) fn target(&self) -> Target {
        Target {
            token: self.token,
            app: self
                .app
                .localizedName()
                .or_else(|| self.app.bundleIdentifier())
                .map_or_else(|| "macOS".into(), |s| s.to_string()),
        }
    }

    pub(super) fn matches(&self, target: &Target) -> bool {
        self.token == target.token && self.guard.active()
    }

    pub(super) fn invalidate(&self) {
        self.guard.revoke();
    }

    // Activation notifications carry the actual activated application. Do
    // not substitute a later observation of a window switched back into view.
    pub(super) fn activation(&self, activated: Option<i32>) {
        self.guard
            .activate(activated.is_some_and(ours), activated == Some(self.pid));
    }

    fn same_focus(&self) -> bool {
        ax_front_pid() == Some(self.pid)
            && self
                .element
                .elements(self.pid)
                .is_some_and(|(w, c)| w.same(&self.window) && c.same(&self.control))
    }

    fn focus_change(&self, element: Ref, notification: Ref) {
        if element.is_null() || notification.is_null() {
            self.invalidate();
            return;
        }
        // The observer may receive either the application or the element
        // concerned. Never erase evidence of another control by looking only
        // at the current focus after a rapid switch back.
        // SAFETY: AX lends these references for this callback only.
        let related = unsafe {
            let expected = if CFEqual(notification, name(ns_string!("AXFocusedWindowChanged"))) != 0
            {
                &self.window
            } else {
                &self.control
            };
            CFEqual(element, self.element.0.raw()) != 0 || CFEqual(element, expected.raw()) != 0
        };
        let evidence = if !related {
            Change::Other
        } else if front().is_some_and(|a| ours(a.processIdentifier())) {
            Change::ToPanel
        } else if self.guard.accepts_return_event() && front_matches(&self.app) && self.same_focus()
        {
            Change::ToOriginal
        } else {
            Change::Other
        };
        self.guard.focus_change(evidence);
    }

    pub(super) fn restore(&self) -> Result<(), Fault> {
        let Some(panel) = front().filter(|app| ours(app.processIdentifier())) else {
            self.invalidate();
            return Err(Fault::NoTarget);
        };
        if !input_available() || self.app.isTerminated() || !self.guard.begin_return(true) {
            self.invalidate();
            return Err(Fault::NoTarget);
        }
        // The cooperative activation API is available starting with macOS 14.
        // Both branches send a single request; a denial never falls back to
        // forced activation or raising all windows of the application.
        let mtm = MainThreadMarker::new().ok_or(Fault::NoTarget)?;
        let current = NSApplication::sharedApplication(mtm);
        let options = NSApplicationActivationOptions::empty();
        let accepted = if current.respondsToSelector(sel!(yieldActivationToApplication:))
            && self
                .app
                .respondsToSelector(sel!(activateFromApplication:options:))
        {
            current.yieldActivationToApplication(&self.app);
            self.app.activateFromApplication_options(&panel, options)
        } else {
            self.app.activateWithOptions(options)
        };
        if !accepted {
            self.invalidate();
            return Err(Fault::NoTarget);
        }
        Ok(())
    }

    pub(super) fn focused(&self) -> bool {
        if !self.guard.active() || !input_available() {
            self.invalidate();
            return false;
        }
        if !front_matches(&self.app) {
            if !self.guard.waiting_for_return()
                || !front().is_some_and(|a| ours(a.processIdentifier()))
            {
                self.invalidate();
            }
            return false;
        }
        self.guard.verified(self.same_focus())
    }

    pub(super) fn permit(&self, keys: keys::Probe) -> Permit {
        let alive = self.guard.latch();
        let app = self.app.clone();
        // NSRunningApplication is thread safe. The worker also consults
        // the invalidation latch; raw AX elements stay on the AppKit thread.
        Arc::new(move || {
            autoreleasepool(|_| {
                if !alive.active() || !input_available() || !keys.released() || !front_matches(&app)
                {
                    alive.revoke();
                    return false;
                }
                alive.active()
            })
        })
    }

    pub(super) fn post(&self, keys: &keys::Keys, generation: u64, permit: &Permit) -> Sent {
        // SAFETY: create a matched key pair with the Command flag. Posting
        // directly to the validated PID avoids retargeting a new application.
        unsafe {
            let make = |down| {
                Owned::new(CGEventCreateKeyboardEvent(
                    null_mut(),
                    keys::code(Key::V),
                    down,
                ))
            };
            let (Some(down), Some(up)) = (make(true), make(false)) else {
                return Sent::None;
            };
            for event in [&down, &up] {
                CGEventSetFlags(event.raw(), 1 << 20);
            }
            if !self.focused()
                || !keys.released()
                || board::generation() != Some(generation)
                || !permit()
                || !self.guard.spend()
            {
                return Sent::None;
            }
            CGEventPostToPid(self.pid, down.raw());
            CGEventPostToPid(self.pid, up.raw());
        }
        // CGEventPostToPid returns void. This is never an insertion receipt.
        Sent::Dispatched
    }
}
