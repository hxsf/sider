//! A single, main-thread-only receipt. Never activate or unhide NSApp to show it.
use super::Notice;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{
    NSBackingStoreType, NSBezierPath, NSColor, NSEvent, NSFloatingWindowLevel, NSFont,
    NSLineCapStyle, NSPanel, NSScreen, NSTextField, NSView, NSWindowAnimationBehavior,
    NSWindowCollectionBehavior as Behavior, NSWindowStyleMask,
};
use objc2_foundation::{
    NSArray, NSObject, NSObjectNSDelayedPerforming, NSPoint, NSRect, NSRunLoopCommonModes, NSSize,
    NSString, ns_string,
};
use std::cell::{Cell, OnceCell};

const HEIGHT: f64 = 96.;
const WIDTH: f64 = 518.;
const LIFETIME: f64 = 2.8;

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn placement(visible: NSRect) -> Option<NSRect> {
    let size = visible.size;
    let w = (size.width - 32.).min(WIDTH);
    if w < 360. || size.height < HEIGHT + 40. {
        return None;
    }
    Some(rect(
        (visible.origin.x + (size.width - w) / 2.).round(),
        visible.origin.y + 24.,
        w,
        HEIGHT,
    ))
}

fn screen(mtm: MainThreadMarker) -> Option<NSRect> {
    let p = NSEvent::mouseLocation();
    NSScreen::screens(mtm)
        .to_vec()
        .into_iter()
        .find(|s| {
            let r = s.frame();
            p.x >= r.origin.x
                && p.x < r.origin.x + r.size.width
                && p.y >= r.origin.y
                && p.y < r.origin.y + r.size.height
        })
        .or_else(|| NSScreen::mainScreen(mtm))
        .and_then(|s| placement(s.visibleFrame()))
}

fn color(rgb: u32) -> Retained<NSColor> {
    let c = |shift: u32| f64::from((rgb >> shift) & 255) / 255.;
    NSColor::colorWithSRGBRed_green_blue_alpha(c(16), c(8), c(0), 1.)
}

// objc2 derives unique class names from the module path. The standalone
// desktop test includes this source and also links the production library.
define_class!(
    // SAFETY: NSPanel permits subclassing. Explicitly refuse both key roles,
    // including when no other window of this accessory app is visible.
    #[unsafe(super = NSPanel)]
    #[thread_kind = MainThreadOnly]
    struct PassivePanel;

    impl PassivePanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_key(&self) -> bool { false }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_main(&self) -> bool { false }
    }
);

define_class!(
    // SAFETY: AppKit calls drawRect: on the main thread with a current
    // graphics context. Only fixed receipt state is retained by the view.
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Notice>]
    struct Body;

    impl Body {
        #[unsafe(method(drawRect:))]
        fn draw(&self, _: NSRect) {
            let n = self.ivars().get();
            let w = self.bounds().size.width;
            let card = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                rect(0.5, 0.5, w - 1., HEIGHT - 1.), 18., 18.);
            NSColor::whiteColor().setFill();
            card.fill();
            color(0xCFDED8).setStroke();
            card.stroke();

            let badge = NSBezierPath::bezierPathWithOvalInRect(rect(20., 29., 38., 38.));
            color(if n.warning() { 0xFFECE1 } else { 0xDDF3EB }).setFill();
            badge.fill();
            let icon = NSBezierPath::bezierPath();
            icon.setLineCapStyle(NSLineCapStyle::Round);
            icon.setLineWidth(2.7);
            if n.warning() {
                let amber = color(0xA5431E);
                amber.setFill();
                amber.setStroke();
                icon.moveToPoint(NSPoint::new(39., 56.));
                icon.lineToPoint(NSPoint::new(39., 46.));
                NSBezierPath::bezierPathWithOvalInRect(rect(37.4, 38.5, 3.2, 3.2)).fill();
            } else {
                color(0x006D60).setStroke();
                icon.moveToPoint(NSPoint::new(31., 48.));
                icon.lineToPoint(NSPoint::new(37., 42.));
                icon.lineToPoint(NSPoint::new(47., 54.));
            }
            icon.stroke();
            if n.is_copy() {
                color(0xDDF3EB).setFill();
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                    rect(w - 83., 54., 62., 23.), 7., 7.).fill();
            }
        }
    }
);

struct Card {
    panel: Retained<PassivePanel>,
    body: Retained<Body>,
    title: Retained<NSTextField>,
    detail: Retained<NSTextField>,
    badge: Retained<NSTextField>,
}

impl Card {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Option<Self> {
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        // SAFETY: designated NSPanel initializer. This object owns its
        // lifetime, so closing it must not cause a second release.
        let panel: Retained<PassivePanel> = unsafe {
            let p: Option<Retained<PassivePanel>> = msg_send![PassivePanel::alloc(mtm),
                initWithContentRect: frame, styleMask: style,
                backing: NSBackingStoreType::Buffered, defer: false];
            let panel = p?;
            panel.setReleasedWhenClosed(false);
            panel
        };
        panel.setBecomesKeyOnlyIfNeeded(true);
        panel.setIgnoresMouseEvents(true);
        panel.setCanHide(false);
        panel.setHidesOnDeactivate(false);
        panel.setExcludedFromWindowsMenu(true);
        panel.setLevel(NSFloatingWindowLevel);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setCollectionBehavior(
            Behavior::Transient
                | Behavior::IgnoresCycle
                | Behavior::CanJoinAllSpaces
                | Behavior::FullScreenAuxiliary,
        );
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setOpaque(false);
        panel.setHasShadow(true);
        let bounds = rect(0., 0., frame.size.width, HEIGHT);
        let this = Body::alloc(mtm).set_ivars(Cell::new(Notice::Copied));
        // SAFETY: designated NSView initializer, main thread only.
        let body: Retained<Body> = unsafe { msg_send![super(this), initWithFrame: bounds] };
        let title = NSTextField::labelWithString(ns_string!(""), mtm);
        let detail = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        let badge = NSTextField::labelWithString(ns_string!("仅复制"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(18.)));
        detail.setFont(Some(&NSFont::systemFontOfSize(14.)));
        detail.setTextColor(Some(&color(0x526665)));
        detail.setSelectable(false);
        detail.setMaximumNumberOfLines(2);
        badge.setFont(Some(&NSFont::boldSystemFontOfSize(12.)));
        badge.setTextColor(Some(&color(0x006D60)));
        for label in [&title, &detail, &badge] {
            body.addSubview(label);
        }
        panel.setContentView(Some(&body));
        Some(Self {
            panel,
            body,
            title,
            detail,
            badge,
        })
    }

    fn cancel(&self) {
        // SAFETY: cancel only our nil-argument orderOut: on this window.
        unsafe {
            NSObject::cancelPreviousPerformRequestsWithTarget_selector_object(
                &self.panel,
                sel!(orderOut:),
                None,
            );
        }
    }

    fn show(&self, frame: NSRect, notice: Notice) -> bool {
        self.cancel();
        self.panel.setFrame_display(frame, false);
        let width = frame.size.width;
        self.body.ivars().set(notice);
        self.body.setNeedsDisplay(true);
        self.title
            .setStringValue(&NSString::from_str(notice.title()));
        self.title.setTextColor(Some(&color(notice.title_rgb())));
        self.title.setFrame(rect(71., 50., width - 93., 27.));
        self.detail
            .setStringValue(&NSString::from_str(notice.detail()));
        self.detail.setFrame(rect(71., 9., width - 91., 38.));
        self.badge.setHidden(!notice.is_copy());
        self.badge.setFrame(rect(width - 72., 56., 48., 18.));
        self.panel.display();
        self.panel.orderFrontRegardless();
        if !self.panel.isVisible() || !self.panel.isOnActiveSpace() {
            self.panel.orderOut(None);
            return false;
        }
        // SAFETY: inherited NSWindow.orderOut: takes one optional sender.
        // A one-shot main-loop request also runs while a menu is tracking.
        unsafe {
            self.panel.performSelector_withObject_afterDelay_inModes(
                sel!(orderOut:),
                None,
                LIFETIME,
                &NSArray::from_slice(&[NSRunLoopCommonModes]),
            );
        }
        true
    }
}

#[derive(Default)]
pub(super) struct Banner(OnceCell<Option<Card>>);

impl Banner {
    pub(super) fn show(&self, notice: Notice) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let Some(frame) = screen(mtm) else {
            self.dismiss();
            return false;
        };
        self.0
            .get_or_init(|| Card::new(mtm, frame))
            .as_ref()
            .is_some_and(|card| card.show(frame, notice))
    }

    pub(super) fn dismiss(&self) {
        if let Some(Some(card)) = self.0.get() {
            card.cancel();
            if card.panel.isVisible() {
                card.panel.orderOut(None);
            }
        }
    }
}

impl Drop for Banner {
    fn drop(&mut self) {
        self.dismiss();
        if let Some(Some(card)) = self.0.get() {
            card.panel.close();
        }
    }
}

#[test]
fn receipt_uses_the_visible_work_area_or_falls_back_to_the_menu() {
    assert_eq!(
        placement(rect(-1920., 68., 1920., 984.)),
        Some(rect(-1219., 92., 518., 96.))
    );
    assert_eq!(
        placement(rect(48., -900., 480., 820.)),
        Some(rect(64., -876., 448., 96.))
    );
    assert!(placement(rect(0., 0., 320., 640.)).is_none());
    assert!(placement(rect(0., 0., 800., 128.)).is_none());
}

#[cfg(test)]
#[allow(
    dead_code,
    reason = "only the standalone main-thread AppKit test runs this"
)]
pub(super) fn probe() {
    use super::Fault;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use objc2_foundation::{NSDate, NSRunLoop};
    use std::time::Instant;
    let mtm = MainThreadMarker::new().expect("AppKit main thread");
    let app = NSApplication::sharedApplication(mtm);
    let policy = NSApplicationActivationPolicy::Accessory;
    assert!(app.activationPolicy() == policy || app.setActivationPolicy(policy));
    assert!(!app.isActive() && app.keyWindow().is_none());
    let banner = Banner::default();
    let wait = |seconds| {
        NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds))
    };
    // Model the production yield without activating a test or target app.
    // Report what AppKit actually did: a windowless launch can ignore hide.
    app.hide(None);
    wait(0.08);
    let hidden = app.isHidden();
    assert!(!app.isActive() && app.keyWindow().is_none());
    println!("M1_NOTICE before_hidden={} active=0", u8::from(hidden));
    let start = Instant::now();
    let mut first = None;
    for (step, item) in [
        ("U38", Notice::Copied),
        ("U27", Notice::CopiedNotSent),
        ("U34", Notice::Dispatched),
        ("U36", Notice::Rejected(Fault::MissingLinkTitle)),
    ] {
        assert!(banner.show(item));
        let card = banner.0.get().unwrap().as_ref().unwrap();
        let panel = &card.panel;
        let bounds = panel.frame();
        let expected = placement(panel.screen().unwrap().visibleFrame()).unwrap();
        assert_eq!(bounds.size, expected.size);
        assert!((bounds.origin.x - expected.origin.x).abs() <= 1.);
        assert!((bounds.origin.y - expected.origin.y).abs() <= 1.);
        assert_eq!(
            *first.get_or_insert(panel.windowNumber()),
            panel.windowNumber()
        );
        assert!(
            panel.ignoresMouseEvents()
                && !panel.canBecomeKeyWindow()
                && !panel.canBecomeMainWindow()
        );
        assert!(panel.isVisible() && !panel.isKeyWindow() && !panel.isMainWindow());
        assert!(!app.isActive() && app.keyWindow().is_none());
        assert!(!panel.canHide() && !panel.hidesOnDeactivate());
        assert!(
            panel
                .styleMask()
                .contains(NSWindowStyleMask::NonactivatingPanel)
        );
        assert_eq!(card.title.stringValue().to_string(), item.title());
        assert_eq!(card.detail.stringValue().to_string(), item.detail());
        assert_eq!(card.badge.isHidden(), !item.is_copy());
        println!(
            "M1_NOTICE step={step} elapsed_ms={} size={}x{} bottom=24 visible=1 key=0 click_through=1",
            start.elapsed().as_millis(),
            bounds.size.width,
            bounds.size.height
        );
        wait(2.1);
        assert!(panel.isVisible() && !app.isActive() && app.keyWindow().is_none());
    }
    let card = banner.0.get().unwrap().as_ref().unwrap();
    wait(0.42);
    assert!(card.panel.isVisible());
    wait(0.68);
    assert!(!card.panel.isVisible());
    assert!(banner.show(Notice::Copied));
    banner.dismiss();
    assert!(!card.panel.isVisible() && !app.isActive() && app.keyWindow().is_none());
    println!("PASS desktop_macos notice=4 reused=1 expired=1 dismissed=1");
}
