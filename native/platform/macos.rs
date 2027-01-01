//! macOS adapter. AppKit/Carbon lifetimes and the target lease belong to
//! CPUI's main thread. A clipboard worker holds no window or focus handles.
use super::*;
use objc2::MainThreadMarker;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

mod app_icon;
mod board;
mod display;
mod focus;
mod guard;
mod keys;
mod menu;
mod notice;
mod ownership;

pub(super) fn load_app_icon(id: &str, size: u32) -> Option<Vec<u8>> {
    app_icon::load(id, size)
}

thread_local! {
    static ACTIVE: RefCell<Weak<State>> = const { RefCell::new(Weak::new()) };
}

fn with_state(action: impl FnOnce(&State)) {
    let state = ACTIVE
        .try_with(|active| active.borrow().upgrade())
        .ok()
        .flatten();
    if let Some(state) = state {
        action(&state);
    }
}

struct State {
    keys: keys::Keys,
    sink: Sink,
    active: RefCell<Option<Rc<focus::Session>>>,
    serial: Cell<u64>,
    suspended: Cell<u8>,
    // System Accessibility consent may outlive an app session. It does not
    // by itself authorise target inspection for this session.
    send_enabled: Cell<bool>,
    stopped: Cell<bool>,
    binding_capture: Cell<bool>,
    ask_before_direct: Cell<bool>,
    feedback_expired: Cell<bool>,
    notice: notice::Banner,
}

impl State {
    fn current(&self) -> Option<Rc<focus::Session>> {
        self.active.borrow().clone()
    }
    fn lease(&self, target: &Target) -> Option<Rc<focus::Session>> {
        self.current().filter(|session| session.matches(target))
    }
    fn forget(&self) {
        // A lock or cancellation delivered by a nested native loop must
        // also invalidate an invocation whose capture has not yet returned.
        self.serial.set(self.serial.get().saturating_add(1));
        let old = self.active.take();
        if let Some(session) = old {
            session.invalidate();
        }
    }
    fn suspend(&self, bit: u8, active: bool) {
        let old = self.suspended.get();
        let new = if active { old | bit } else { old & !bit };
        self.suspended.set(new);
        if old == 0 && new != 0 {
            self.notice.dismiss();
            self.feedback_expired.set(true);
            self.binding_capture.set(false);
            self.forget();
            (self.sink)(NativeEvent::Lock);
        } else if old != 0 && new == 0 {
            self.keys.resume();
            (self.sink)(NativeEvent::Unlock);
        }
    }

    fn hotkey(&self, binding: Binding, key: Key) {
        if self.suspended.get() != 0 {
            return;
        }
        if self.binding_capture.get() {
            (self.sink)(NativeEvent::Recorded(key));
            return;
        }
        if self.stopped.get() {
            if binding == Binding::Panel {
                (self.sink)(NativeEvent::Panel(Invocation::default()));
            }
            return;
        }
        let enabled = self.send_enabled.get();
        let confirm = binding == Binding::Direct && self.ask_before_direct.get();
        if binding == Binding::Direct && !enabled {
            return;
        }
        // Do not replace an in-flight target or derive a second operation
        // from a repeat. A second panel press is a request to close it.
        if self.current().is_some() {
            if binding == Binding::Panel {
                (self.sink)(NativeEvent::Panel(Invocation::default()));
            }
            return;
        }
        let Some(next) = self.serial.get().checked_add(1) else {
            return;
        };
        self.serial.set(next);
        let superseded = || self.suspended.get() != 0 || self.serial.get() != next;
        // Copy-only panels still require a change token, but have no reason
        // to ask for another application's focused window or control.
        let front = enabled.then(focus::front).flatten();
        if superseded() {
            return;
        }
        if front
            .as_ref()
            .is_some_and(|app| focus::ours(app.processIdentifier()))
        {
            if binding == Binding::Panel {
                (self.sink)(NativeEvent::Panel(Invocation::default()));
            }
            return;
        }
        let generation = board::generation();
        if superseded() {
            return;
        }
        let session = front.filter(|_| generation.is_some()).and_then(|app| {
            focus::Session::capture(app, next, if confirm { Binding::Panel } else { binding })
        });
        let target = session.as_ref().map(focus::Session::target);
        // A native call may pump a nested run loop. A newer invocation
        // owns its lease, even if this callback is the last to return.
        if superseded() || self.current().is_some() {
            return;
        }
        self.active.replace(session.map(Rc::new));
        let event = Invocation { generation, target };
        (self.sink)(match binding {
            Binding::Panel => NativeEvent::Panel(event),
            Binding::Direct if confirm => NativeEvent::ConfirmDirect(event),
            Binding::Direct => NativeEvent::Direct(event),
        });
    }
}

pub struct Desktop {
    state: Rc<State>,
    menu: menu::Menu,
    board: Arc<board::Board>,
}

impl Host for Desktop {
    fn start(sink: Sink) -> Result<Self, Fault> {
        let mtm = MainThreadMarker::new().ok_or(Fault::Unavailable)?;
        if ACTIVE.with(|slot| slot.borrow().strong_count() > 0) {
            return Err(Fault::Conflict);
        }
        let state = Rc::new(State {
            keys: keys::Keys::install(),
            sink: sink.clone(),
            active: RefCell::new(None),
            serial: Cell::new(0),
            suspended: Cell::new(0),
            send_enabled: Cell::new(false),
            stopped: Cell::new(false),
            binding_capture: Cell::new(false),
            ask_before_direct: Cell::new(false),
            feedback_expired: Cell::new(false),
            notice: notice::Banner::default(),
        });
        ACTIVE.with(|slot| slot.replace(Rc::downgrade(&state)));
        Ok(Self {
            state,
            menu: menu::Menu::new(mtm, sink),
            board: Arc::default(),
        })
    }

    fn clipboard(&self) -> Arc<dyn Clipboard> {
        self.board.clone()
    }
    fn bind(&mut self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        self.state.keys.bind(binding, key)
    }
    fn can_check_digits(&self) -> bool {
        self.state.suspended.get() == 0 && self.state.keys.installed()
    }
    fn digit_release(&self, key: Key) -> Option<Permit> {
        (self.can_check_digits()
            && key.modifiers() == Key::CMD
            && ('1'..='9').contains(&key.primary()))
        .then(|| keys::digit_release(key))
    }
    fn binding_released(&self, key: Key) -> bool {
        self.state.suspended.get() == 0 && self.state.keys.binding_released(key)
    }
    fn set_binding_capture(&mut self, active: bool) {
        self.state
            .binding_capture
            .set(active && self.state.suspended.get() == 0);
    }
    fn platform_status(&self, read_authorized: bool) -> PlatformStatus {
        let active = self.state.suspended.get() == 0;
        let allowed = self.send_available();
        let input_restricted = allowed && focus::input_restricted();
        let target = allowed && !input_restricted;
        PlatformStatus {
            observer: active,
            input_restricted,
            read: if read_authorized && active {
                self.board.read_status()
            } else {
                ReadAccess::Unknown
            },
            writer: active,
            source: SourceEvidence::Foreground,
            target,
            release: active && self.state.keys.installed(),
            send: target,
        }
    }
    fn tray_available(&self) -> bool {
        self.menu.available()
    }
    fn set_capture(&mut self, active: Option<bool>) {
        self.state.ask_before_direct.set(active == Some(false));
        self.menu.capture(active, self.state.stopped.get())
    }
    fn set_stopped(&mut self, stopped: bool) {
        self.state.stopped.set(stopped)
    }
    fn copy_feedback(&mut self) {
        if self.state.suspended.get() == 0 && self.menu.available() {
            self.state.feedback_expired.set(false);
            self.menu.show_copy();
        }
    }
    fn show_notice(&mut self, notice: Notice) {
        if self.state.suspended.get() != 0 {
            return;
        }
        let serial = self.state.serial.get();
        self.state.feedback_expired.set(false);
        self.menu.restore_title();
        let visible = self.state.notice.show(notice);
        // A nested AppKit callback can lock and unlock, or begin a new
        // invocation, before the call returns. Never restore the old receipt.
        if self.state.suspended.get() != 0 || self.state.serial.get() != serial {
            self.state.notice.dismiss();
        } else if !visible && self.menu.available() {
            if notice.is_copy() {
                self.copy_feedback();
            } else {
                self.menu.show_status(notice.title());
            }
        }
    }
    fn dismiss_notice(&mut self) {
        self.state.notice.dismiss();
        self.state.feedback_expired.set(false);
        self.menu.restore_title();
    }
    fn tick(&mut self) {
        if self.state.feedback_expired.replace(false) {
            self.menu.restore_title();
        }
    }
    fn set_send_enabled(&mut self, enabled: bool) {
        if self.state.send_enabled.replace(enabled) != enabled {
            self.state.forget();
        }
    }
    fn panel_is_key(&self) -> bool {
        self.state.suspended.get() == 0
            && MainThreadMarker::new().is_some_and(|mtm| {
                let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
                app.isActive() && !app.isHidden() && app.keyWindow().is_some()
            })
    }
    fn yield_panel_activation(&mut self) {
        // orderOut alone can leave an accessory app active without a key
        // window. Hide only ourselves. AppKit chooses the next application.
        if self.state.suspended.get() == 0
            && self.state.current().is_none()
            && let Some(mtm) = MainThreadMarker::new()
        {
            let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            if app.isActive() && !app.isHidden() && app.keyWindow().is_none() {
                app.hide(None);
            }
        }
    }
    fn prepare_show(&mut self) {
        self.dismiss_notice();
        if self.state.suspended.get() == 0
            && let Some(mtm) = MainThreadMarker::new()
        {
            // An external "Hide Others" can hide NSApp independently from
            // winit's window. Let CPUI issue the only activation request.
            let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            if app.isHidden() {
                app.unhideWithoutActivation();
            }
        }
    }
    fn panel_point(&self) -> Option<(f32, f32)> {
        if self.state.suspended.get() != 0 {
            return None;
        }
        // Prefer the target's display, sampled before taking focus. A
        // copy-only invocation still never inspects any external window.
        if let Some(center) = self.state.current().and_then(|target| target.panel_point()) {
            return Some(center);
        }
        let screens = objc2_app_kit::NSScreen::screens(MainThreadMarker::new()?);
        let primary = screens.firstObject()?.frame();
        let mouse = objc2_app_kit::NSEvent::mouseLocation();
        let bounds = screens.to_vec().into_iter().map(|s| {
            let r = s.frame();
            (r.origin.x, r.origin.y, r.size.width, r.size.height)
        });
        display::pointer_screen(
            primary.origin.y + primary.size.height,
            (mouse.x, mouse.y),
            bounds,
        )
    }
    fn current_generation(&self) -> Option<u64> {
        if self.state.suspended.get() != 0 || self.state.stopped.get() {
            return None;
        }
        board::generation()
    }
    fn forget_target(&mut self) {
        self.state.forget()
    }
    fn send_available(&self) -> bool {
        self.state.send_enabled.get() && self.state.suspended.get() == 0 && focus::trusted()
    }
    fn open_send_settings(&self) -> bool {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSURL, ns_string};
        if !self.state.send_enabled.get()
            || self.state.suspended.get() != 0
            || self.state.stopped.get()
        {
            return false;
        }
        NSURL::URLWithString(ns_string!(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        ))
        .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
    }
    fn request_send_access(&mut self) {
        self.state.forget();
        if self.state.send_enabled.get() && self.state.suspended.get() == 0 {
            focus::ask();
        }
    }
    fn released(&self) -> bool {
        self.state.keys.released()
    }
    fn restore(&mut self, target: &Target) -> Result<(), Fault> {
        self.state.lease(target).ok_or(Fault::NoTarget)?.restore()
    }
    fn focused(&self, target: &Target) -> bool {
        self.state.lease(target).is_some_and(|s| s.focused())
    }
    fn focus_permit(&self, target: &Target) -> Permit {
        match self.state.lease(target) {
            Some(s) => s.permit(self.state.keys.probe()),
            None => Arc::new(|| false),
        }
    }
    fn send(&mut self, target: &Target, generation: u64, permit: &Permit) -> Sent {
        self.state
            .lease(target)
            .map_or(Sent::None, |s| s.post(&self.state.keys, generation, permit))
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        self.dismiss_notice();
        let _ = ACTIVE.try_with(|slot| slot.replace(Weak::new()));
        self.state.forget();
    }
}
