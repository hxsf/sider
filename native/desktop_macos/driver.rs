use super::*;
use cliploom::session::{Recording, Screen, Session};
use cpui::{
    App, AppControl, Context, Ui, Window,
    accesskit::{Action, ActionRequest, NodeId, Role, TreeId},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
};
use objc2::{
    MainThreadMarker,
    rc::{Retained, autoreleasepool},
    runtime::ProtocolObject,
};
use objc2_app_kit::{NSPasteboardItem, NSPasteboardWriting, NSView, NSWindow};
use objc2_foundation::{NSArray, NSData, ns_string};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

#[path = "baseline.rs"]
mod baseline;
#[path = "flow.rs"]
mod flow;
#[path = "missed.rs"]
mod missed;
#[path = "placement.rs"]
mod placement;
#[path = "rule_shelf.rs"]
mod rule_shelf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mode {
    Smoke,
    Flow,
    Placement,
    RuleShelf,
    Missed,
    First,
    Quick,
    Round,
}

pub(crate) const FIRST: &str = "合成记录一号 🧪\nLine two";
pub(crate) const SECOND: &str = "合成记录二号 🌿";
const SEED: &str = "synthetic before consent";

struct Bridge {
    private: board::Private,
    synthetic_target: bool,
    signal: RefCell<Option<Sink>>,
    complete: Cell<bool>,
}

impl Bridge {
    fn event(&self, event: NativeEvent) {
        (self.signal.borrow().as_ref().expect("missing event stream"))(event)
    }
    fn publish(&self, text: &str, html: bool) {
        let item = NSPasteboardItem::new();
        assert!(item.setData_forType(
            &NSData::with_bytes(text.as_bytes()),
            ns_string!("public.utf8-plain-text")
        ));
        if html {
            assert!(item.setData_forType(
                &NSData::with_bytes(b"<b>synthetic</b>"),
                ns_string!("public.html")
            ));
        }
        let obj: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*item);
        let board = self.private.pasteboard();
        board.clearContents();
        assert!(board.writeObjects(&NSArray::from_slice(&[obj])));
    }

    fn toggle(&self) {
        let generation = self
            .private
            .generation()
            .expect("missing private generation");
        self.event(NativeEvent::Panel(Invocation {
            target: None,
            generation: Some(generation),
        }));
    }
}

thread_local! {
    static START: RefCell<Option<Rc<Bridge>>> = const {RefCell::new(None)};
}

// A closed host. Only the harness itself can emit the synthetic panel event.
pub(crate) struct Desktop(Rc<Bridge>);
impl Host for Desktop {
    fn start(signal: Sink) -> Result<Self, Fault> {
        let bridge = START.take().ok_or(Fault::Unavailable)?;
        bridge.signal.replace(Some(signal));
        Ok(Self(bridge))
    }
    fn clipboard(&self) -> Arc<dyn Clipboard> {
        if self.0.synthetic_target {
            rule_shelf::read_only(&self.0.private)
        } else {
            self.0.private.adapter()
        }
    }
    fn bind(&mut self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        if key.is_none() || (binding == Binding::Panel && key == Some(Key::DEFAULT_PANEL)) {
            Ok(())
        } else {
            Err(Fault::Denied)
        }
    }
    fn tray_available(&self) -> bool {
        false
    }
    fn current_generation(&self) -> Option<u64> {
        self.0.private.generation()
    }
    fn send_available(&self) -> bool {
        // The opt-in review fixture can hold a synthetic target. There is
        // still no route to an OS window, keyboard or writable adapter.
        self.0.synthetic_target
    }
    fn request_send_access(&mut self) {
        panic!("unexpected permission prompt")
    }
    fn released(&self) -> bool {
        false
    }
    fn restore(&mut self, _: &Target) -> Result<(), Fault> {
        panic!("unexpected return")
    }
    fn focused(&self, _: &Target) -> bool {
        panic!("unexpected target inspection")
    }
    fn focus_permit(&self, _: &Target) -> Permit {
        panic!("unexpected target permit")
    }
    fn send(&mut self, _: &Target, _: u64, _: &Permit) -> Sent {
        panic!("unexpected dispatch")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Start,
    FirstExample,
    Demo,
    Back,
    Priming,
    Closing,
    First,
    Second,
    Open,
    Select,
    Copy,
    Flow,
    Placement,
    RuleSetup,
    RuleShelf,
    Bench,
    Finish,
}

struct Probe {
    bridge: Rc<Bridge>,
    shell: shell::Shell,
    stage: Phase,
    window: Option<Retained<NSWindow>>,
    presented: usize,
    missed: usize,
    seed: u64,
    started: Instant,
    updates: usize,
    time_limit: Duration,
    mtm: MainThreadMarker,
    bench: Option<baseline::Baseline>,
    flow: Option<flow::Flow>,
    placement: Option<placement::Placement>,
    rule: Option<rule_shelf::Review>,
    trace: FrameTrace,
    fault: Option<missed::Missed>,
}

#[derive(Default)]
struct FrameTrace {
    layout: (f32, f32),
    resizing: Option<Phase>,
    attempts: usize,
    start: Option<Instant>,
    last_shown: Option<(Instant, usize, usize)>,
    failed_at: Option<Instant>,
}

impl Probe {
    // Log only misses and the first subsequent visible presentation. A
    // successful draw held for resizing is an attempt but not a presentation.
    fn rule_frame(&mut self, ctx: &Context, success: bool) {
        let Some(rule) = self.rule.as_ref() else {
            return;
        };
        let now = Instant::now();
        let trace = &mut self.trace;
        let frames = self.presented + usize::from(success);
        if !success || trace.failed_at.is_some() {
            let (step, (w, h)) = rule.step_and_layout();
            let zoom = ctx.zoom();
            let window = self.window.as_ref().unwrap();
            let size = window.frame().size;
            let state = self.shell.session.as_ref().unwrap();
            let since = |at: Instant| now.duration_since(at).as_micros();
            let (previous, update, last) = trace
                .last_shown
                .map_or((0, 0, 0), |(at, a, u)| (a, u, since(at)));
            let kind = if success { "RECOVER" } else { "MISS" };
            eprintln!(
                "RULE_{kind} phase={:?} step={step} screen={:?} t_us={} draw_to_callback_us={} recovery_us={} previous_us={last} attempt={} previous_attempt={previous} frames={frames} missed={} updates={} previous_update={update} layout={:.0}x{:.0} window={:.0}x{:.0} visible={}",
                self.stage,
                state.screen,
                since(self.started),
                trace.start.map_or(0, since),
                trace.failed_at.map_or(0, since),
                trace.attempts,
                self.missed,
                self.updates,
                w * zoom,
                h * zoom,
                size.width,
                size.height,
                window.isVisible()
            );
        }
        if success {
            trace.last_shown = Some((now, trace.attempts, self.updates));
            trace.failed_at = None;
        } else {
            trace.failed_at.get_or_insert(now);
        }
    }
}

fn delay(wake: cpui::Waker, duration: Duration) {
    thread::spawn(move || {
        thread::sleep(duration);
        wake.wake();
    });
}

fn button(ctx: &Context, label: &str) -> NodeId {
    ctx.accessibility()
        .nodes
        .into_iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some(label) && !n.is_disabled())
        .unwrap_or_else(|| panic!("missing enabled fixture button {label}"))
        .0
}

fn click(ctx: &mut Context, label: &str) -> NodeId {
    let id = button(ctx, label);
    assert!(ctx.accessibility_action(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: None,
    }));
    id
}

// A wide shelf with every result visible has no next-arrow button.
// Hit the actual card at its on-screen ordinal in the isolated CPUI input,
// never a session shortcut or a native mouse event.
fn next_card(ctx: &mut Context, ordinal: usize) {
    let tree = ctx.accessibility();
    if tree
        .nodes
        .iter()
        .any(|(_, n)| n.role() == Role::Button && n.label() == Some("下一条"))
    {
        click(ctx, "下一条");
        return;
    }
    let label = format!("本屏第 {ordinal} 张");
    let rect = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Label && n.label() == Some(&label))
        .and_then(|(_, n)| n.bounds())
        .expect("missing unselected card");
    assert!(rect.width() > 0. && rect.height() > 0.);
    ctx.input.pointer = Some((
        ((rect.x0 + rect.x1) / 2.) as f32,
        ((rect.y0 + rect.y1) / 2.) as f32,
    ));
    ctx.input.pressed = true;
    ctx.input.released = true;
    ctx.input.down = false;
}

fn check(s: &Session<Desktop>, synthetic_target: bool) {
    if synthetic_target {
        assert!(s.has_platform() && s.target_name().is_none_or(|t| t == rule_shelf::TARGET));
        assert_eq!((s.stats().1, s.verified_writes()), (0, 0));
    } else {
        assert!(s.has_platform() && s.target_name().is_none() && !s.send_enabled);
    }
    assert_eq!((s.sent_count, s.send_unknown_count), (0, 0));
    let iso = cpui::isolation_stats();
    assert_eq!(
        (iso.system_reads, iso.system_writes, s.stats().2),
        (0, 0, 0)
    );
}

impl App for Probe {
    fn private_scope(&self, w: Window) -> u64 {
        self.shell.private_scope(w)
    }
    fn update(&mut self, c: &mut AppControl<'_>) {
        if self.updates == 0 {
            delay(c.waker(), self.time_limit);
        }
        self.updates += 1;
        self.shell.update(c);
        let s = self
            .shell
            .session
            .as_mut()
            .expect("native session required");
        check(s, self.bridge.synthetic_target);
        if self.started.elapsed() >= self.time_limit {
            if let Some(rule) = &self.rule
                && !s.quit
            {
                rule.timeout(self.missed);
            }
            if let Some(placement) = &self.placement
                && !s.quit
            {
                let frame = self.window.as_ref().map(|w| {
                    let size = w.frame().size;
                    (size.width, size.height)
                });
                let preview = s
                    .preview()
                    .map(|p| (p.steps.len(), p.ready(), p.pending, p.error.is_some()));
                eprintln!(
                    "PLACEMENT_TIMEOUT {placement:?} native={frame:?} steps_ready_pending_error={preview:?} filling={} busy={} missed={}",
                    s.trying_template(),
                    s.busy(),
                    self.missed
                );
            }
            eprintln!(
                "TIMEOUT stage={:?} screen={:?} recording={:?} ready={} anchor={} count={} frames={} updates={} fault={:?}",
                self.stage,
                s.screen,
                s.recording,
                s.primed(),
                s.anchor_ready(),
                s.count(),
                self.presented,
                self.updates,
                s.capture_issue
            );
            s.stop();
            c.quit();
            return;
        }
        if s.quit {
            assert_eq!(self.stage, Phase::Finish);
            self.bridge.complete.set(true);
            return;
        }
        if !s.visible && !c.is_window_visible(Window::MAIN) {
            let w = self.window.as_ref().expect("missing hidden window");
            assert!(!w.isVisible());
            match self.stage {
                Phase::Closing => {
                    if self.rule.is_some() {
                        self.bridge.publish(rule_shelf::LINK, false);
                    } else if self.placement.is_some() {
                        self.bridge.publish(placement::LINK, false);
                    } else {
                        self.bridge.publish(FIRST, true);
                    }
                    self.stage = Phase::First;
                }
                Phase::First if s.count() == 1 && self.rule.is_some() => {
                    self.stage = Phase::RuleShelf;
                    self.rule.as_mut().unwrap().open(&self.bridge);
                }
                Phase::First if s.count() == 1 && self.placement.is_some() => {
                    self.stage = Phase::Placement;
                    self.bridge.toggle();
                }
                Phase::Placement => self.placement.as_mut().unwrap().hidden(w, &self.bridge, s),
                Phase::First if s.count() == 1 && self.bench.is_some() => {
                    self.stage = Phase::Bench;
                    self.bench.as_mut().unwrap().open(&self.bridge);
                }
                Phase::Bench => self.bench.as_mut().unwrap().hidden(
                    &self.bridge,
                    s,
                    c.waker(),
                    self.presented,
                    self.missed,
                ),
                Phase::First if s.count() == 1 && self.flow.is_some() => {
                    self.stage = Phase::Flow;
                    self.bridge.toggle();
                }
                Phase::Flow => self
                    .flow
                    .as_mut()
                    .unwrap()
                    .hidden(&self.bridge, s, c.waker()),
                Phase::First if s.count() == 1 => {
                    self.bridge.publish(SECOND, false);
                    self.stage = Phase::Second;
                }
                Phase::Second if s.count() == 2 => {
                    self.stage = Phase::Open;
                    self.bridge.toggle();
                }
                Phase::Copy => {
                    assert!(!s.busy() && s.selected.entry().is_none());
                    assert_eq!((s.stats(), s.verified_writes()), ((2, 1, 0), 1));
                    let meta = self.bridge.private.adapter().metadata().unwrap();
                    assert!(meta.own && !meta.sensitive && meta.text && !meta.html);
                    assert_eq!(Some(meta.generation), self.bridge.private.generation());
                    receiver::verify(self.mtm, &self.bridge.private, FIRST)
                        .expect("private receiver failed");
                    println!(
                        "M0_NATIVE frames={} missed={} controls=0/0 adapter=2/1 verified=1 insertions=1 other=0 dispatched=0",
                        self.presented, self.missed
                    );
                    self.stage = Phase::Finish;
                    self.bridge.event(NativeEvent::Quit);
                }
                _ => (),
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.trace.layout = ui.window_size();
        if let Some(rule) = &mut self.rule {
            rule.layout(ui);
        }
        if let Some(placement) = &mut self.placement {
            placement.layout = ui.window_size();
        }
        let Some(s) = self.shell.session.as_ref() else {
            panic!("blank layout before session")
        };
        let handle = ui.window_handle().expect("no appkit handle");
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            panic!("non-AppKit surface")
        };
        // SAFETY: CPUI supplies its own live view on AppKit's main thread.
        let view: &NSView = unsafe { raw.ns_view.cast().as_ref() };
        let window = view.window().expect("unattached native view");
        // A button can dismiss the session during layout. CPUI clears the
        // old page in this same frame, before AppKit hides on the next update.
        if !s.visible {
            assert!(
                self.flow.as_ref().is_some_and(flow::Flow::closing) && window.isVisible(),
                "unexpected hidden pass"
            );
        }
        if let Some(prior) = &self.window {
            assert!(std::ptr::eq(&**prior, &*window), "window replaced");
        } else {
            self.window = Some(window);
        }
        self.shell.ui(ui)
    }

    fn skip_test_frame(&mut self) -> bool {
        if self.rule.is_some() {
            self.trace.attempts += 1;
            self.trace.start = Some(Instant::now());
        }
        self.fault
            .as_mut()
            .is_some_and(|f| f.skip(self.shell.session.as_ref().unwrap().screen))
    }
    fn missed_frame(&mut self, window: Window, ctx: &mut Context) {
        assert_eq!(window, Window::MAIN);
        self.missed += 1;
        self.rule_frame(ctx, false);
        if let Some(fault) = &mut self.fault {
            fault.missed(ctx);
        }
    }

    fn presented(&mut self, window: Window, ctx: &mut Context) {
        assert_eq!(window, Window::MAIN);
        self.rule_frame(ctx, true);
        let native = self.window.as_ref().unwrap();
        assert!(native.isVisible() && !native.isMiniaturized());
        assert!(
            !native.isKeyWindow(),
            "private fixture unexpectedly has keyboard focus"
        );
        self.presented += 1;
        let s = self.shell.session.as_mut().unwrap();
        check(s, self.bridge.synthetic_target);
        if let Some(fault) = &mut self.fault {
            assert_eq!(self.bridge.private.generation(), Some(self.seed));
            if fault.shown(ctx, s) {
                self.stage = Phase::Finish;
                self.bridge.event(NativeEvent::Quit);
            }
            return;
        }
        let stage = self.stage;
        if matches!(
            stage,
            Phase::Start | Phase::FirstExample | Phase::Demo | Phase::Back | Phase::Priming
        ) {
            assert_eq!(self.bridge.private.generation(), Some(self.seed));
            assert_eq!(s.stats(), (0, 0, 0));
        }
        // AppKit can resize the window after painting the old layout. In
        // particular the compact and wide setup pages have distinct AX IDs.
        // Defer the first action until the matching tree, never replay it.
        if s.visible && matches!(stage, Phase::Demo | Phase::Back | Phase::Flow) {
            let zoom = f64::from(ctx.zoom());
            let (w, h) = self.trace.layout;
            let frame = native.frame().size;
            if (f64::from(w) * zoom - frame.width).abs() > 1.
                || (f64::from(h) * zoom - frame.height).abs() > 1.
            {
                if self.trace.resizing != Some(stage) {
                    self.trace.resizing = Some(stage);
                    println!(
                        "WAIT_LAYOUT stage={stage:?} layout={w}x{h} native={}x{}",
                        frame.width, frame.height
                    );
                    s.wake();
                }
                return;
            }
            self.trace.resizing = None;
        }
        match stage {
            Phase::Start => {
                assert_eq!(s.screen, Screen::Start);
                assert_eq!(s.recording, Recording::Off);
                assert_eq!(s.stats(), (0, 0, 0));
                button(ctx, "开启本次记录");
                println!(
                    "FIRST_FRAME start_us={} scale={} key={}",
                    self.started.elapsed().as_micros(),
                    native.backingScaleFactor(),
                    u8::from(native.isKeyWindow())
                );
                if self.bench.is_some() || self.placement.is_some() || self.rule.is_some() {
                    click(ctx, "开启本次记录");
                    self.stage = Phase::Priming;
                } else {
                    click(ctx, "试用示例");
                    self.stage = Phase::FirstExample;
                }
            }
            Phase::FirstExample if s.screen == Screen::Demo => {
                assert!(s.demo && s.recording == Recording::Off);
                button(ctx, "返回设置");
                click(ctx, "查看示例卡片");
                self.stage = Phase::Demo;
            }
            Phase::Demo if s.screen == Screen::Demo => {
                assert_eq!(s.stats(), (0, 0, 0));
                assert!(s.demo && !s.matching().is_empty());
                assert_eq!(s.matching().len(), s.examples.len());
                click(ctx, "返回首页");
                self.stage = Phase::Back;
            }
            Phase::Back if s.screen == Screen::Start => {
                assert_eq!(s.stats(), (0, 0, 0));
                click(ctx, "开启本次记录");
                self.stage = Phase::Priming;
            }
            Phase::Priming if s.primed() && s.anchor_ready() => {
                assert_eq!((s.stats(), s.count()), ((0, 0, 0), 0));
                if let Some(rule) = &mut self.rule {
                    rule.prepare(s);
                    self.stage = Phase::RuleSetup;
                } else {
                    self.stage = Phase::Closing;
                    self.bridge.toggle();
                }
            }
            Phase::RuleSetup => {
                if !self.rule.as_mut().unwrap().prepared(s) {
                    return;
                }
                assert_eq!(self.bridge.private.generation(), Some(self.seed));
                assert_eq!((s.stats(), s.count()), ((0, 0, 0), 0));
                self.stage = Phase::Closing;
                self.bridge.toggle();
            }
            Phase::RuleShelf => {
                if self
                    .rule
                    .as_mut()
                    .unwrap()
                    .shown(native, ctx, s, &self.bridge)
                {
                    assert_eq!(self.missed, 0);
                    self.stage = Phase::Finish;
                    self.bridge.event(NativeEvent::Quit);
                }
                return;
            }
            Phase::Bench => {
                if self
                    .bench
                    .as_mut()
                    .unwrap()
                    .shown(ctx, &self.bridge, s, self.missed)
                {
                    self.stage = Phase::Finish;
                    self.bridge.event(NativeEvent::Quit);
                }
                return;
            }
            Phase::Placement => {
                if self.placement.as_mut().unwrap().shown(native, ctx, s) {
                    assert_eq!(self.missed, 0);
                    self.stage = Phase::Finish;
                    self.bridge.event(NativeEvent::Quit);
                }
                return;
            }
            Phase::Flow => {
                if self.flow.as_mut().unwrap().shown(ctx, &self.bridge, s) {
                    self.stage = Phase::Finish;
                    self.bridge.event(NativeEvent::Quit);
                }
                return;
            }
            Phase::Open if s.screen == Screen::Cards && s.count() == 2 => {
                assert!(
                    s.selected_row()
                        .is_some_and(|r| r.inline().unwrap().text == SECOND)
                );
                assert_eq!(s.stats(), (2, 0, 0));
                next_card(ctx, 2);
                self.stage = Phase::Select;
            }
            Phase::Select
                if s.selected_row()
                    .is_some_and(|r| r.inline().unwrap().text == FIRST && r.has_html()) =>
            {
                click(ctx, "复制纯文本");
                self.stage = Phase::Copy;
            }
            _ => return,
        }
        s.wake();
    }
}

pub(super) fn run(mode: Mode) {
    let started = Instant::now();
    let mtm = MainThreadMarker::new().expect("requires AppKit main thread");
    cpui::enable_input_isolation();
    let bridge = autoreleasepool(|_| {
        let b = Rc::new(Bridge {
            private: board::Private::new().expect("unique pasteboard unavailable"),
            synthetic_target: mode == Mode::RuleShelf,
            signal: RefCell::new(None),
            complete: Cell::new(false),
        });
        b.publish(SEED, false);
        b
    });
    START.replace(Some(bridge.clone()));
    let probe = Probe {
        bridge: bridge.clone(),
        shell: shell::Shell::new(None, false),
        stage: Phase::Start,
        window: None,
        presented: 0,
        missed: 0,
        seed: bridge.private.generation().expect("seed generation"),
        started,
        updates: 0,
        time_limit: Duration::from_secs(match mode {
            Mode::Round => 840,
            Mode::Quick => 55,
            Mode::RuleShelf => 22,
            _ => 12,
        }),
        bench: baseline::Baseline::new(mode),
        flow: (mode == Mode::Flow).then(flow::Flow::default),
        placement: (mode == Mode::Placement).then(placement::Placement::default),
        rule: (mode == Mode::RuleShelf).then(rule_shelf::Review::default),
        trace: FrameTrace::default(),
        fault: (mode == Mode::Missed).then(missed::Missed::default),
        mtm,
    };
    let options = shell::options("Cliploom M0 · Named test")
        .focused(false)
        .click_through(true)
        .always_on_top(false);
    cpui::run(options, probe).expect("CPUI run failed");
    bridge.signal.take();
    let observer = bridge.private.adapter();
    let deadline = Instant::now() + Duration::from_secs(3);
    while Arc::strong_count(&observer) > 2 {
        assert!(
            Instant::now() < deadline,
            "reader or writer still owns board"
        );
        thread::sleep(Duration::from_millis(10));
    }
    drop(observer);
    let complete = bridge.complete.get();
    drop(bridge);
    assert!(complete, "test interrupted");
    println!("PASS desktop_macos");
}
