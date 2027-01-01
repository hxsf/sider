//! Native windows, synthetic invocation and field edits. No desktop input or
//! screen recording. Only a successful presentation with matching state and
//! visible controls is timed, before this callback's validation work.
use super::{
    Desktop,
    fixture::Source,
    platform::{Surface, Usage},
    samples::*,
    shell,
};
use cliploom::{
    picture::Raster,
    platform::{Fault, Payload},
    session::{Recording, Screen, Session},
};
use cpui::{
    App, AppControl, Context, Key, Ui, Window,
    accesskit::{Action, ActionData, ActionRequest, NodeId, Role, TreeId},
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, Weak},
    thread,
    time::{Duration, Instant, SystemTime},
};

#[path = "mixed.rs"]
mod mixed;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mode {
    Quick,
    Burst,
    Mixed,
    First,
    Round,
}
impl Mode {
    fn timeout(self, idle: Duration) -> Duration {
        if self == Self::Mixed {
            Duration::from_secs(90)
        } else {
            idle + Duration::from_secs(180)
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Burst => "burst",
            Self::Mixed => "mixed",
            Self::First => "first",
            Self::Round => "round",
        }
    }
}
const WARM: usize = 5;
const FIELD: &str = "搜索文字或来源";
const MARKER: &str = "prior-private-edit";
const SECOND: &str = "second-private-edit";
type State = Session<Desktop>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Setup,
    Seed,
    Filling,
    Opening,
    Focus,
    Undo,
    FirstEdit,
    SecondEdit,
    UndoControl,
    Search,
    Closing,
    Settle,
    Idle,
    Restore,
    SlowStart,
    Select,
    SlowQuery,
    Cancel,
    Pause,
    Resume,
    Recovered,
    Finish,
}

#[derive(Default)]
struct Sample {
    open: u128,
    search: u128,
    hide: u128,
    open_frames: usize,
    search_frames: usize,
}

struct Idle {
    before: Usage,
    at: Instant,
    wall: SystemTime,
    draws: (usize, usize, usize),
    updates: usize,
}

struct Run {
    mode: Mode,
    round: usize,
    total: usize,
    idle_time: Duration,
    phase: Phase,
    launched: Instant,
    start: Instant,
    wake: cpui::Waker,
    source: Arc<Source>,
    window: Option<Surface>,
    shape: (f32, f32),
    updates: usize,
    offered: usize,
    layouts: usize,
    frames: usize,
    missed: usize,
    at_frame: usize,
    first_frame: bool,
    old: Option<(NodeId, NodeId)>,
    raster: Weak<Raster>,
    cycle: usize,
    rows: Vec<Sample>,
    idle: Option<Idle>,
    paused: Option<Instant>,
    mixed: Option<mixed::Load>,
}

fn delay(wake: &cpui::Waker, time: Duration) {
    let wake = wake.clone();
    thread::spawn(move || {
        thread::sleep(time);
        wake.wake()
    });
}

fn request(ctx: &mut Context, id: NodeId, action: Action, value: Option<&str>) -> bool {
    ctx.accessibility_action(ActionRequest {
        target_node: id,
        target_tree: TreeId::ROOT,
        action,
        data: value.map(|s| ActionData::Value(s.into())),
    })
}

fn input(ctx: &Context) -> NodeId {
    ctx.accessibility()
        .nodes
        .into_iter()
        .find(|(_, n)| n.role() == Role::TextInput && n.label() == Some(FIELD) && !n.is_disabled())
        .expect("missing search field")
        .0
}

fn edit(ctx: &mut Context, text: &str) {
    let id = input(ctx);
    assert!(request(ctx, id, Action::SetValue, Some(text)));
}

fn clean(ctx: &Context, s: &State) {
    let tree = ctx.accessibility();
    assert!(s.query.is_empty() && !s.searching() && s.matching().len() == COUNT);
    assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::TextInput
        && n.label() == Some(FIELD)
        && n.value().is_none_or(str::is_empty)));
    assert!(!tree.nodes.iter().any(|(_, n)| {
        [n.value(), n.description(), n.label()]
            .into_iter()
            .flatten()
            .any(|v| v.contains(MARKER) || v.contains(SECOND))
    }));
}

fn hit(ctx: &Context, s: &State, q: &str, n: Option<usize>) -> bool {
    if s.searching() || s.query != q {
        return false;
    }
    assert!(s.selected.entry().is_none());
    let title = if let Some(n) = n {
        let title = heading(n);
        assert!(
            s.matching().len() == 1
                && s.row(s.matching()[0]).unwrap().excerpt().lines().next() == Some(title.as_str())
        );
        title
    } else {
        assert!(s.matching().is_empty());
        "没有匹配的记录".into()
    };
    let tree = ctx.accessibility();
    tree.nodes.iter().any(|(_, node)| {
        node.role() == Role::TextInput && node.label() == Some(FIELD) && node.value() == Some(q)
    }) && tree.nodes.iter().any(|(_, node)| {
        node.role() == Role::Label
            && (node.label() == Some(&title) || node.value() == Some(&title))
            && node
                .bounds()
                .is_some_and(|r| r.width() > 0. && r.height() > 0.)
    }) && !tree.nodes.iter().any(|(_, node)| {
        node.role() == Role::Image
            && node
                .label()
                .is_some_and(|text| text.starts_with("静态图片"))
    })
}

fn idle_guard(s: &State) {
    assert!(
        s.has_platform() && !s.send_enabled && s.target_name().is_none() && !s.library_blocked()
    );
    let counters = cpui::isolation_stats();
    assert_eq!(
        (
            counters.system_reads,
            counters.system_writes,
            s.stats().1,
            s.stats().2,
            s.verified_writes()
        ),
        (0, 0, 0, 0, 0)
    );
    assert_eq!(
        (s.send_attempt_count, s.sent_count, s.send_unknown_count),
        (0, 0, 0)
    );
}

impl Run {
    fn mode(&self) -> &'static str {
        self.mode.label()
    }
    fn begin(&mut self, phase: Phase) {
        self.phase = phase;
        self.start = Instant::now();
        self.at_frame = self.frames;
    }
    fn toggle(&mut self, phase: Phase) {
        self.first_frame = true;
        self.begin(phase);
        self.source.toggle();
    }
    fn update(&mut self, s: &mut State, shown: bool) {
        self.updates += 1;
        idle_guard(s);
        assert!(
            self.launched.elapsed() < self.mode.timeout(self.idle_time),
            "timeout phase={:?} round={} cycles={} records={} frames={} missed={}",
            self.phase,
            self.round,
            self.cycle,
            s.count(),
            self.frames,
            self.missed
        );
        if s.quit {
            assert_eq!(self.phase, Phase::Finish);
            return;
        }
        if !shown && !s.visible {
            self.window
                .as_ref()
                .expect("missing original window")
                .check(false);
            assert!(s.query.is_empty() && s.selected.entry().is_none() && s.matching().is_empty());
            match self.phase {
                Phase::Seed | Phase::Filling
                    if s.count() == self.offered
                        && !s.is_saving()
                        && s.save_count() == s.stats().0 as u64 =>
                {
                    let count = s.count();
                    assert_eq!(count, s.stats().0);
                    let mixed = self.mode == Mode::Mixed;
                    let seed = if mixed { mixed::SEED } else { COUNT };
                    if count < seed {
                        let data = if mixed {
                            mixed::item(count)
                        } else {
                            item(count)
                        };
                        self.source.offer(data, None);
                        self.offered += 1;
                        self.phase = Phase::Filling;
                    } else if mixed {
                        assert!(s.primed() && s.is_saved() && s.images_enabled());
                        self.mixed = Some(mixed::Load::start(self.wake.clone()));
                        self.toggle(Phase::Opening);
                    } else {
                        assert!(s.primed() && s.is_saved() && s.images_enabled());
                        assert_eq!(s.history_bytes(), BYTES);
                        println!(
                            "T08_READY mode={} round={} records={} texts=900 images=100 bytes={} preload_us={}",
                            self.mode(),
                            self.round,
                            count,
                            BYTES,
                            self.start.elapsed().as_micros()
                        );
                        self.toggle(Phase::Opening);
                    }
                }
                Phase::Closing => {
                    self.rows.last_mut().unwrap().hide = self.start.elapsed().as_micros();
                    assert!(self.raster.upgrade().is_none());
                    if self.cycle < WARM + self.total {
                        self.cycle += 1;
                        self.toggle(Phase::Opening);
                    } else {
                        self.begin(Phase::Settle);
                        delay(&self.wake, Duration::from_secs(3));
                    }
                }
                Phase::Settle if self.start.elapsed() >= Duration::from_secs(3) => {
                    self.idle = Some(Idle {
                        before: Usage::sample(),
                        at: Instant::now(),
                        wall: SystemTime::now(),
                        draws: (self.frames, self.layouts, self.missed),
                        updates: self.updates,
                    });
                    println!("T08_IDLE_BEGIN seconds={}", self.idle_time.as_secs());
                    self.phase = Phase::Idle;
                    delay(&self.wake, self.idle_time);
                }
                Phase::Idle if self.idle.as_ref().unwrap().at.elapsed() >= self.idle_time => {
                    let idle = self.idle.take().unwrap();
                    let elapsed = idle.at.elapsed();
                    let wall = idle.wall.elapsed().unwrap();
                    let after = Usage::sample();
                    assert_eq!(idle.draws, (self.frames, self.layouts, self.missed));
                    assert_eq!(s.stats(), (COUNT, 0, 0));
                    let cpu = after.cpu_ns.checked_sub(idle.before.cpu_ns).unwrap();
                    idle.before.report(after);
                    println!(
                        "T08_IDLE active_us={} wall_us={} cpu_ns={cpu} single_core_pct={:.5} updates={} hidden_frames=0 hidden_passes=0",
                        elapsed.as_micros(),
                        wall.as_micros(),
                        cpu as f64 * 100. / elapsed.as_nanos() as f64,
                        self.updates - idle.updates
                    );
                    assert!(
                        wall.abs_diff(elapsed) < Duration::from_secs(3),
                        "guest clock jump"
                    );
                    self.toggle(Phase::Restore);
                }
                _ => (),
            }
        }
        match self.phase {
            Phase::SlowStart if self.source.timing().0.is_some() => {
                self.begin(Phase::Select);
                s.move_selection(1);
                s.wake();
            }
            Phase::Pause => {
                if s.recording == Recording::Paused && s.capture_issue == Some(Fault::ReadStalled) {
                    self.paused.get_or_insert_with(Instant::now);
                }
                if let (Some(paused), (Some(start), Some(end))) =
                    (self.paused, self.source.timing())
                    && !s.is_saving()
                {
                    assert!(end.duration_since(start) >= Duration::from_secs(2));
                    assert_eq!(s.save_count(), COUNT as u64);
                    println!(
                        "T08_SLOW timeout_us={} returned_us={} late_saved=0",
                        paused.duration_since(start).as_micros(),
                        end.duration_since(start).as_micros()
                    );
                    self.phase = Phase::Resume;
                    s.set_recording(Recording::On);
                }
            }
            Phase::Resume if s.primed() && !s.is_saving() => {
                assert_eq!(s.save_count(), COUNT as u64);
                self.source
                    .offer(Payload::plain("recovery synthetic"), None);
                self.phase = Phase::Recovered;
            }
            Phase::Recovered
                if s.save_count() == COUNT as u64 + 1 && !s.is_saving() && s.new_items() == 1 =>
            {
                assert_eq!(s.count(), COUNT);
                assert_eq!(s.stats(), (COUNT + 2, 0, 0));
                let latest = s.row(s.last_saved_event().unwrap()).unwrap();
                assert_eq!(latest.inline().unwrap().text, "recovery synthetic");
                self.report();
                self.phase = Phase::Finish;
                self.source.quit();
            }
            _ => (),
        }
    }

    fn presented(&mut self, s: &mut State, ctx: &mut Context) {
        let stop = Instant::now();
        let elapsed = stop.duration_since(self.start).as_nanos().div_ceil(1000);
        self.frames += 1;
        self.window.as_ref().unwrap().check(true);
        idle_guard(s);
        match self.phase {
            Phase::Setup if !s.library_loading() && !s.is_saving() => {
                if !s.is_saved() {
                    assert_eq!(s.recording, Recording::Off);
                    s.enable_library();
                } else if s.primed() && !s.images_enabled() {
                    s.set_images(true);
                } else if s.primed() && s.images_enabled() {
                    assert_eq!(s.stats(), (0, 0, 0));
                    self.toggle(Phase::Seed);
                } else {
                    return;
                }
            }
            Phase::Opening if self.mode == Mode::Mixed => {
                let load = self.mixed.as_mut().unwrap();
                if load.presented(s, ctx, &self.source, stop) {
                    println!(
                        "T24_WINDOW native={}x{} same_window=1",
                        self.shape.0, self.shape.1
                    );
                    load.report(self.frames, self.missed);
                    self.phase = Phase::Finish;
                    self.source.quit();
                }
                return;
            }
            Phase::Opening | Phase::Restore => {
                assert!(s.visible && s.screen == Screen::Cards && s.primed() && s.anchor_ready());
                assert_eq!(s.stats(), (COUNT, 0, 0));
                clean(ctx, s);
                if std::mem::take(&mut self.first_frame)
                    && let Some((field, copy)) = self.old.take()
                {
                    assert!(!request(ctx, field, Action::SetValue, Some(MARKER)));
                    assert!(!request(ctx, copy, Action::Click, None));
                }
                if !s.can_copy_image() {
                    return;
                }
                let tree = ctx.accessibility();
                let Some((copy, _)) = tree.nodes.iter().find(|(_, n)| {
                    n.role() == Role::Button && n.label() == Some("复制图片") && !n.is_disabled()
                }) else {
                    return;
                };
                if !tree.nodes.iter().any(|(_, n)| {
                    n.role() == Role::Image
                        && n.label() == Some("静态图片 · PNG · 227 × 96 像素")
                        && n.bounds()
                            .is_some_and(|r| r.width() > 0. && r.height() > 0.)
                }) {
                    return;
                }
                let id = s.selected.ready().unwrap().entry;
                assert_eq!(id, COUNT as u64);
                let raster = s.picture(id, false).unwrap();
                let x = raster.width * 69 / 100;
                let y = raster.height * 29 / 100;
                let pixel = ((y * raster.width + x) * 4) as usize;
                assert_eq!(raster.rgba[pixel..pixel + 4], [248, 142, 56, 255]);
                self.raster = Arc::downgrade(&raster);
                if self.phase == Phase::Restore {
                    println!(
                        "T08_RESTORE restore_us={elapsed} frames={} same_window=1",
                        self.frames - self.at_frame
                    );
                    self.phase = Phase::SlowStart;
                    self.source.offer(
                        Payload::plain("synthetic blocked publication"),
                        Some((self.wake.clone(), Duration::from_secs(2))),
                    );
                    return;
                }
                if self.cycle == 0 {
                    let mut widths = std::collections::BTreeSet::new();
                    for &id in s.matching() {
                        if let Some(p) = s.row(id).unwrap().picture_meta() {
                            widths.insert(p.width);
                        }
                    }
                    assert!(widths.into_iter().eq(128..228));
                    println!(
                        "T08_FIRST native={}x{} first_us={elapsed} frame={} missed={}",
                        self.shape.0, self.shape.1, self.frames, self.missed
                    );
                    if self.mode == Mode::First {
                        // Use this mode for the first 19 fresh processes.
                        // Process 20 runs --round through the same checks and
                        // keeps its original window for all warm samples.
                        self.phase = Phase::Finish;
                        self.source.quit();
                        return;
                    }
                }
                self.rows.push(Sample {
                    open: elapsed,
                    open_frames: self.frames - self.at_frame,
                    ..Default::default()
                });
                let field = input(ctx);
                self.old = Some((field, *copy));
                assert!(request(ctx, field, Action::Focus, None));
                self.phase = Phase::Focus;
            }
            Phase::Focus => {
                assert_eq!(ctx.accessibility().focus, input(ctx));
                if self.cycle == 0 {
                    edit(ctx, MARKER);
                    self.phase = Phase::FirstEdit;
                } else {
                    ctx.input.push_key(Key::Undo);
                    self.phase = Phase::Undo;
                }
            }
            Phase::FirstEdit if hit(ctx, s, MARKER, None) => {
                edit(ctx, SECOND);
                self.phase = Phase::SecondEdit;
            }
            Phase::SecondEdit if hit(ctx, s, SECOND, None) => {
                assert_eq!(ctx.accessibility().focus, input(ctx));
                ctx.input.push_key(Key::Undo);
                self.phase = Phase::UndoControl;
            }
            Phase::UndoControl if hit(ctx, s, MARKER, None) => {
                self.toggle(Phase::Closing);
            }
            Phase::Undo => {
                clean(ctx, s);
                assert_eq!(ctx.accessibility().focus, input(ctx));
                let (q, _) = query(self.cycle - 1, self.round);
                self.begin(Phase::Search);
                ctx.input.text.push_str(&q);
            }
            Phase::Search => {
                let (q, n) = query(self.cycle - 1, self.round);
                if !hit(ctx, s, &q, n) {
                    return;
                }
                let row = self.rows.last_mut().unwrap();
                row.search = elapsed;
                row.search_frames = self.frames - self.at_frame;
                self.toggle(Phase::Closing);
            }
            Phase::Select => {
                assert!(
                    s.selected_row().is_some_and(|v| v
                        .inline()
                        .unwrap()
                        .text
                        .starts_with(&heading(TEXTS - 1)))
                );
                assert!(self.source.timing().1.is_none());
                println!("T08_STRESS selected_us={elapsed}");
                self.begin(Phase::SlowQuery);
                edit(ctx, &chinese(418));
            }
            Phase::SlowQuery if hit(ctx, s, &chinese(418), Some(418)) => {
                assert!(self.source.timing().1.is_none());
                println!("T08_STRESS search_us={elapsed}");
                self.begin(Phase::Cancel);
                ctx.input.push_key(Key::Escape);
            }
            Phase::Cancel if s.query.is_empty() && !s.searching() => {
                clean(ctx, s);
                assert!(self.source.timing().1.is_none());
                println!("T08_STRESS cancel_us={elapsed}");
                self.phase = Phase::Pause;
            }
            _ => return,
        }
        s.wake();
    }
    fn report(&self) {
        assert_eq!(self.rows.len(), 1 + WARM + self.total);
        println!("T08_CSV,index,warmup,kind,open_us,search_us,hide_us,open_frames,search_frames");
        for (i, r) in self.rows.iter().skip(1).enumerate() {
            let kind = ["zh", "en", "empty"][(i + 1) % 3];
            assert!(r.open_frames > 0 && r.search_frames > 0);
            println!(
                "T08_ROW,{},{},{kind},{},{},{},{},{}",
                i + 1,
                u8::from(i < WARM),
                r.open,
                r.search,
                r.hide,
                r.open_frames,
                r.search_frames
            );
        }
        for (name, target) in [("open", 50000), ("search", 30000), ("hide", 0)] {
            let mut us = self
                .rows
                .iter()
                .skip(1 + WARM)
                .map(|r| match name {
                    "open" => r.open,
                    "search" => r.search,
                    _ => r.hide,
                })
                .collect::<Vec<_>>();
            us.sort_unstable();
            let n = us.len();
            println!(
                "T08_TIME phase={name} n={n} median_us={} p95_us={} max_us={} target_us={target} over={}",
                (us[(n - 1) / 2] + us[n / 2]) / 2,
                us[(95 * n).div_ceil(100) - 1],
                us[n - 1],
                us.iter().filter(|&&t| target > 0 && t > target).count()
            );
        }
        println!(
            "T08_DONE mode={} round={} warmup={WARM} completed={} frames={} missed={} same_window=1 after_save=1001 synthetic_reads=1002 writes=0 sends=0 undo=checked old_nodes=rejected",
            self.mode(),
            self.round,
            self.total,
            self.frames,
            self.missed
        );
    }
}

struct Probe {
    shell: shell::Shell,
    run: Option<Run>,
    mode: Mode,
    round: usize,
    complete: Rc<Cell<bool>>,
}

impl App for Probe {
    fn private_scope(&self, w: Window) -> u64 {
        self.shell.private_scope(w)
    }
    fn update(&mut self, c: &mut AppControl<'_>) {
        if self.run.is_none() {
            let wake = c.waker();
            let launched = Instant::now();
            let idle_time = Duration::from_secs(if self.mode == Mode::Round { 600 } else { 2 });
            delay(&wake, self.mode.timeout(idle_time));
            self.shell.session = Some(State::start_library_fixture(wake.clone()).unwrap());
            self.run = Some(Run {
                round: self.round,
                mode: self.mode,
                total: if self.mode == Mode::Quick { 6 } else { 100 },
                idle_time,
                phase: Phase::Setup,
                launched,
                start: launched,
                wake,
                source: Source::take(),
                window: None,
                shape: (0., 0.),
                updates: 0,
                offered: 0,
                layouts: 0,
                frames: 0,
                missed: 0,
                at_frame: 0,
                first_frame: true,
                old: None,
                raster: Weak::new(),
                cycle: 0,
                rows: vec![],
                idle: None,
                paused: None,
                mixed: None,
            });
        }
        self.shell.update(c);
        let run = self.run.as_mut().unwrap();
        let s = self.shell.session.as_mut().unwrap();
        run.update(s, c.is_window_visible(Window::MAIN));
        if s.quit {
            if let Some(load) = &mut run.mixed
                && load.passed
                && run.source.unconfirmed()
            {
                println!("T24_INCOMPLETE reason=unconfirmed_exit");
                load.passed = false;
            }
            self.complete
                .set(run.mixed.as_ref().is_none_or(|load| load.passed));
        }
    }
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let run = self.run.as_mut().expect("layout before synthetic session");
        Surface::track(&mut run.window, ui);
        run.shape = ui.window_size();
        run.layouts += 1;
        self.shell.ui(ui);
    }
    fn presented(&mut self, w: Window, ctx: &mut Context) {
        assert_eq!(w, Window::MAIN);
        self.run
            .as_mut()
            .unwrap()
            .presented(self.shell.session.as_mut().unwrap(), ctx);
    }
    fn missed_frame(&mut self, w: Window, _: &mut Context) {
        assert_eq!(w, Window::MAIN);
        self.run.as_mut().unwrap().missed += 1;
    }
}

pub(super) fn run(mode: Mode, round: usize) {
    cpui::enable_input_isolation();
    let complete = Rc::new(Cell::new(false));
    let options = shell::options("Cliploom · T08 synthetic")
        .focused(false)
        .click_through(true)
        .always_on_top(false);
    println!(
        "T08_BEGIN mode={} round={round} os={} arch={} native=1 input=synthetic board=memory library=memory hotkey=0 physical_scanout=0",
        mode.label(),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    cpui::run(
        options,
        Probe {
            shell: shell::Shell::new(None, false),
            run: None,
            mode,
            round,
            complete: complete.clone(),
        },
    )
    .unwrap();
    assert!(complete.get(), "window closed without completion");
    println!(
        "PASS desktop_load mode={} round={round} exit=1",
        mode.label()
    );
}
