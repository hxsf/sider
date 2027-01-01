//! Status item and session notifications share AppKit's main run loop.
//! No second application delegate, event tap, helper, or login item.
use super::*;
use objc2::{
    AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::AnyObject, sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationDidHideNotification, NSMenu, NSMenuItem, NSRunningApplication,
    NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSWorkspace, NSWorkspaceApplicationKey,
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSCopying, NSDictionary, NSDistributedNotificationCenter, NSKeyValueObservingOptions,
    NSNotification, NSNotificationCenter, NSNotificationSuspensionBehavior, NSObject,
    NSObjectNSDelayedPerforming, NSObjectNSKeyValueObserverRegistration, NSObjectProtocol,
    NSString, ns_string,
};
use std::ffi::c_void;

const LOCK: u8 = 1;
const SLEEP: u8 = 2;
const INACTIVE: u8 = 4;

define_class!(
    // SAFETY: NSObject has no subclassing restrictions. KVO can deliver on
    // the thread that changed the property. Only the thread-safe sink is
    // accessible here; all status item queries stay on the main loop.
    #[unsafe(super = NSObject)]
    #[name = "CliploomM0StatusVisibility"]
    #[ivars = Sink]
    struct VisibilityObserver;

    impl VisibilityObserver {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn changed(
            &self,
            path: Option<&NSString>,
            object: Option<&AnyObject>,
            change: Option<&NSDictionary<NSString, AnyObject>>,
            context: *mut c_void,
        ) {
            if context == self.context() && path == Some(ns_string!("visible")) {
                (self.ivars())(NativeEvent::AccessChanged);
            } else {
                // SAFETY: forward the original KVO arguments unchanged.
                unsafe {
                    let _: () = msg_send![super(self), observeValueForKeyPath: path,
                        ofObject: object, change: change, context: context];
                }
            }
        }
    }
);

impl VisibilityObserver {
    fn context(&self) -> *mut c_void {
        std::ptr::from_ref(self).cast_mut().cast()
    }

    fn install(item: &NSObject, sink: Sink) -> Retained<Self> {
        let this = Self::alloc().set_ivars(sink);
        // SAFETY: NSObject init, then observe the documented KVO-compliant
        // NSStatusItem.visible key. Menu retains both objects until remove.
        unsafe {
            let observer: Retained<Self> = msg_send![super(this), init];
            item.addObserver_forKeyPath_options_context(
                &observer,
                ns_string!("visible"),
                NSKeyValueObservingOptions::empty(),
                observer.context(),
            );
            observer
        }
    }

    fn remove(&self, item: &NSObject) {
        // SAFETY: pair the exact registration before removing the status item.
        unsafe {
            item.removeObserver_forKeyPath_context(self, ns_string!("visible"), self.context());
        }
    }
}

define_class!(
    // SAFETY: no subclass restrictions for NSObject. This delegate is
    // created and registered with the two notification centers on main.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "CliploomM0Actions"]
    struct Actions;

    unsafe impl NSObjectProtocol for Actions {}

    impl Actions {
        // The hidden panel has no periodic UI tick. Schedule one update on
        // the ordinary event loop, without activating the application.
        #[unsafe(method(cliploomCopyExpired:))]
        fn copy_expired(&self, _: Option<&AnyObject>) {
            with_state(|s| {
                s.feedback_expired.set(true);
                (s.sink)(NativeEvent::AccessChanged);
            });
        }

        // SAFETY: selectors below match their NSMenuItem and NSNotification
        // callbacks. Only an application menu item can have a key equivalent.
        #[unsafe(method(cliploomMenu:))]
        fn action(&self, sender: &NSMenuItem) {
            let action = match sender.tag() {
                1 => NativeEvent::Panel(Invocation::default()),
                2 => NativeEvent::TogglePause,
                3 => NativeEvent::Quit,
                4 => NativeEvent::Hide,
                5 => NativeEvent::StopAll,
                _ => return,
            };
            with_state(|s| {
                if matches!(action, NativeEvent::StopAll) {
                    s.stopped.set(true);
                    (s.sink)(action);
                    s.send_enabled.set(false);
                    s.notice.dismiss();
                    s.forget();
                    return;
                }
                if s.stopped.get() && matches!(action, NativeEvent::TogglePause) {
                    (s.sink)(NativeEvent::Show);
                    return;
                }
                if matches!(action, NativeEvent::Quit) {
                    // A menu can still be tracking before winit next pumps.
                    // Do not let this interval retain or inspect a target.
                    s.send_enabled.set(false);
                    s.notice.dismiss();
                    s.forget();
                }
                (s.sink)(action)
            });
        }

        #[unsafe(method(cliploomHidden:))]
        fn hidden(&self, _: &NSNotification) {
            // Hide Others in another app can hide NSApp without ever
            // calling the window's close delegate. Reset the same session.
            with_state(|s| {
                s.forget();
                (s.sink)(NativeEvent::Hide)
            });
        }

        #[unsafe(method(cliploomActivation:))]
        fn activation(&self, note: &NSNotification) {
            with_state(|s| {
                let Some(session) = s.current() else { return };
                // SAFETY: this is the published NSWorkspace activation key.
                let key = unsafe { NSWorkspaceApplicationKey };
                let pid = note.userInfo().and_then(|info| info.objectForKey(key))
                    .and_then(|item| item.downcast::<NSRunningApplication>().ok())
                    .map(|app| app.processIdentifier());
                session.activation(pid);
            });
        }

        #[unsafe(method(cliploomSession:))]
        fn session(&self, note: &NSNotification) {
            let name = note.name();
            // SAFETY: workspace notification name constants are immutable.
            let (bit, active) = unsafe {
                if *name == *NSWorkspaceWillSleepNotification { (SLEEP, true) }
                else if *name == *NSWorkspaceDidWakeNotification { (SLEEP, false) }
                else if *name == *NSWorkspaceSessionDidResignActiveNotification { (INACTIVE, true) }
                else if *name == *NSWorkspaceSessionDidBecomeActiveNotification { (INACTIVE, false) }
                else if *name == *ns_string!("com.apple.screenIsLocked") { (LOCK, true) }
                else if *name == *ns_string!("com.apple.screenIsUnlocked") { (LOCK, false) }
                else { return; }
            };
            with_state(|s| s.suspend(bit, active));
        }
    }
);

pub(super) struct Menu {
    actions: Retained<Actions>,
    item: Retained<NSStatusItem>,
    pause: Retained<NSMenuItem>,
    stop: Retained<NSMenuItem>,
    inherited: Option<Retained<NSMenu>>,
    services: Option<Retained<NSMenu>>,
    visibility: Retained<VisibilityObserver>,
    feedback_active: Cell<bool>,
}

impl Menu {
    pub(super) fn new(mtm: MainThreadMarker, sink: Sink) -> Self {
        // SAFETY: standard inherited NSObject initialization, no ivars.
        let actions: Retained<Actions> = unsafe { objc2::msg_send![Actions::alloc(mtm), init] };
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(mtm) {
            button.setTitle(ns_string!("Cliploom"));
        }
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Cliploom"));
        menu.setAutoenablesItems(false);
        let make = |menu: &NSMenu, tag, title: &NSString, key: &NSString| {
            // SAFETY: the retained Actions instance implements cliploomMenu:
            // and lives at least as long as the status item and its menu.
            unsafe {
                let entry = menu.addItemWithTitle_action_keyEquivalent(
                    title,
                    Some(sel!(cliploomMenu:)),
                    key,
                );
                entry.setTag(tag);
                entry.setTarget(Some(&actions));
                entry
            }
        };
        let no_key = ns_string!("");
        make(&menu, 1, ns_string!("显示 / 收起"), no_key);
        let pause = make(&menu, 2, ns_string!("开启记录…"), no_key);
        let stop = make(&menu, 5, ns_string!("全部停止并保留历史"), no_key);
        stop.setEnabled(false);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        make(&menu, 3, ns_string!("退出 Cliploom"), no_key);
        item.setMenu(Some(&menu));
        let visibility = VisibilityObserver::install(&item, sink);

        // winit installs a general-purpose app menu at launch. Do not offer
        // Services a route to the private editor. Both app-specific keyboard
        // equivalents go through the coordinator, not directly to AppKit.
        let app = NSApplication::sharedApplication(mtm);
        let inherited = app.mainMenu();
        let services = app.servicesMenu();
        let bar = NSMenu::new(mtm);
        let root = NSMenuItem::new(mtm);
        let local = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Cliploom"));
        local.setAutoenablesItems(false);
        make(&local, 4, ns_string!("收起面板"), ns_string!("h"));
        // Preserve standard Hide Others and Show All shortcuts and targets.
        if let Some(previous) = inherited
            .as_ref()
            .filter(|bar| bar.numberOfItems() > 0)
            .and_then(|bar| bar.itemAtIndex(0))
            .and_then(|root| root.submenu())
        {
            for entry in previous.itemArray().to_vec() {
                if entry.action().is_some_and(|a| {
                    a == sel!(hideOtherApplications:) || a == sel!(unhideAllApplications:)
                }) {
                    local.addItem(&entry.copy());
                }
            }
        }
        local.addItem(&NSMenuItem::separatorItem(mtm));
        make(&local, 3, ns_string!("退出 Cliploom"), ns_string!("q"));
        bar.addItem(&root);
        root.setSubmenu(Some(&local));
        app.setServicesMenu(None);
        app.setMainMenu(Some(&bar));

        // SAFETY: documented notifications post an NSNotification. No raw
        // callback references outlive the observer, removed in Drop.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &actions,
                sel!(cliploomHidden:),
                Some(NSApplicationDidHideNotification),
                Some(&app),
            );
            let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
            workspace.addObserver_selector_name_object(
                &actions,
                sel!(cliploomActivation:),
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
            );
            for name in [
                NSWorkspaceWillSleepNotification,
                NSWorkspaceDidWakeNotification,
                NSWorkspaceSessionDidResignActiveNotification,
                NSWorkspaceSessionDidBecomeActiveNotification,
            ] {
                workspace.addObserver_selector_name_object(
                    &actions,
                    sel!(cliploomSession:),
                    Some(name),
                    None,
                );
            }
            let center = NSDistributedNotificationCenter::defaultCenter();
            for name in [
                ns_string!("com.apple.screenIsLocked"),
                ns_string!("com.apple.screenIsUnlocked"),
            ] {
                center.addObserver_selector_name_object_suspensionBehavior(
                    &actions,
                    sel!(cliploomSession:),
                    Some(name),
                    None,
                    NSNotificationSuspensionBehavior::DeliverImmediately,
                );
            }
        }
        Self {
            actions,
            item,
            pause,
            stop,
            inherited,
            services,
            visibility,
            feedback_active: Cell::new(false),
        }
    }

    pub(super) fn available(&self) -> bool {
        // A status item may keep its button after removal. Use its logical
        // visibility, not window geometry or temporary menu bar occlusion.
        let mtm = self.actions.mtm();
        self.item.isVisible()
            && self.item.statusBar().is_some()
            && self.item.button(mtm).is_some_and(|b| b.isEnabled())
            && self
                .item
                .menu(mtm)
                .and_then(|menu| menu.itemWithTag(1))
                .is_some_and(|entry| entry.isEnabled() && !entry.isHidden())
    }
    pub(super) fn capture(&self, active: Option<bool>, stopped: bool) {
        self.stop.setEnabled(active.is_some() && !stopped);
        if active.is_none() {
            self.restore_title();
        }
        self.pause.setTitle(match active {
            _ if stopped => ns_string!("已全部停止 · 查看选项…"),
            None => ns_string!("开启记录…"),
            Some(true) => ns_string!("暂停记录"),
            Some(false) => ns_string!("继续记录"),
        });
    }

    fn cancel_expiry(&self) {
        // SAFETY: this matches only our own main-loop request with a nil argument.
        unsafe {
            NSObject::cancelPreviousPerformRequestsWithTarget_selector_object(
                &self.actions,
                sel!(cliploomCopyExpired:),
                None,
            );
        }
    }

    pub(super) fn show_copy(&self) {
        self.show_status("已复制 · ⌘V");
    }

    pub(super) fn show_status(&self, title: &'static str) {
        if let Some(button) = self.item.button(self.actions.mtm()) {
            self.cancel_expiry();
            self.feedback_active.set(true);
            button.setTitle(&NSString::from_str(title));
            // SAFETY: Actions implements the one-argument selector above.
            // Both scheduling and cancellation occur on the main thread.
            unsafe {
                self.actions.performSelector_withObject_afterDelay(
                    sel!(cliploomCopyExpired:),
                    None,
                    2.8,
                );
            }
        }
    }

    pub(super) fn restore_title(&self) {
        if !self.feedback_active.replace(false) {
            return;
        }
        self.cancel_expiry();
        if let Some(button) = self.item.button(self.actions.mtm()) {
            button.setTitle(ns_string!("Cliploom"));
        }
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        self.cancel_expiry();
        self.visibility.remove(&self.item);
        // SAFETY: unregister before the Objective-C observer is released.
        unsafe {
            NSNotificationCenter::defaultCenter().removeObserver(&self.actions);
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .removeObserver(&self.actions);
            NSDistributedNotificationCenter::defaultCenter().removeObserver(&self.actions);
        }
        let app = NSApplication::sharedApplication(self.actions.mtm());
        app.setMainMenu(self.inherited.as_deref());
        app.setServicesMenu(self.services.as_deref());
        self.item.setMenu(None);
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    define_class!(
        // SAFETY: Foundation-only fixture with the same KVO key and BOOL
        // accessors as NSStatusItem. No app, status bar or GUI session.
        #[unsafe(super = NSObject)]
        #[name = "CliploomM0VisibilityFixture"]
        #[ivars = Cell<bool>]
        struct Fixture;

        impl Fixture {
            #[unsafe(method(isVisible))]
            fn visible(&self) -> bool {
                self.ivars().get()
            }

            #[unsafe(method(setVisible:))]
            fn set_visible(&self, value: bool) {
                self.ivars().set(value);
            }
        }
    );

    #[test]
    fn visibility_changes_wake_the_coordinator_until_detached() {
        objc2::rc::autoreleasepool(|_| {
            let (tx, rx) = mpsc::channel();
            let sink: Sink = Arc::new(move |event| {
                let _ = tx.send(event);
            });
            let this = Fixture::alloc().set_ivars(Cell::new(true));
            // SAFETY: NSObject initialization followed by the fixture's own
            // setter via Objective-C dispatch so Foundation KVO can intercept.
            let item: Retained<Fixture> = unsafe { msg_send![super(this), init] };
            let set = |value: bool| unsafe {
                let _: () = msg_send![&*item, setVisible: value];
            };
            let observer = VisibilityObserver::install(&item, sink);
            assert!(rx.try_recv().is_err());
            for value in [false, true] {
                set(value);
                assert!(matches!(rx.try_recv(), Ok(NativeEvent::AccessChanged)));
            }
            observer.remove(&item);
            set(false);
            assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        });
    }
}
