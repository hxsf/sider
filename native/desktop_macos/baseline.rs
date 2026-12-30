//! One native, non-activating window. Input is directed at our own event
//! stream and AccessKit tree, never a physical key or the active application.
use super::*;
use cpui::accesskit::ActionData;
use std::{mem::MaybeUninit, time::SystemTime};

#[derive(Debug, Clone, Copy)]
struct Usage {
    monotonic: Instant,
    wall: SystemTime,
    cpu_ns: u64,
    footprint: u64,
}
impl Usage {
    fn sample() -> Self {
        let mut info = MaybeUninit::<libc::rusage_info_v0>::uninit();
        let mut time = MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: The V0 flavor and buffer match. Only sample our own
        // process. CLOCK_PROCESS_CPUTIME_ID returns seconds/nanoseconds,
        // independent of the hardware units in ri_user_time.
        let (info, time) = unsafe {
            assert_eq!(
                libc::proc_pid_rusage(
                    libc::getpid(),
                    libc::RUSAGE_INFO_V0,
                    info.as_mut_ptr().cast()
                ),
                0
            );
            assert_eq!(
                libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, time.as_mut_ptr()),
                0
            );
            (info.assume_init(), time.assume_init())
        };
        assert!(info.ri_phys_footprint > 0);
        Self {
            monotonic: Instant::now(),
            wall: SystemTime::now(),
            cpu_ns: time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64,
            footprint: info.ri_phys_footprint,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Interval {
    Opening,
    Closing,
    Settle,
    Idle(Usage, usize, usize),
    Restore,
    Fill(usize),
    Full,
    Search,
    Cancel,
    Complete,
}

#[derive(Debug)]
pub(super) struct Baseline {
    step: Interval,
    start: Instant,
    idle: Duration,
    cycle: usize,
    cycles: usize,
    search: usize,
    queries: usize,
    generation: u64,
    old_button: Option<NodeId>,
    samples: Vec<(u128, u128)>,
    timings: Vec<(u128, u128)>,
    last: u128,
}

fn delay(wake: cpui::Waker, duration: Duration) {
    thread::spawn(move || {
        thread::sleep(duration);
        wake.wake();
    });
}

impl Baseline {
    pub(super) fn new(mode: Mode) -> Option<Self> {
        let (cycles, queries, idle) = match mode {
            Mode::Smoke | Mode::Missed => return None,
            Mode::First => (0, 0, 0),
            Mode::Quick => (10, 8, 2),
            Mode::Round => (105, 100, 600),
        };
        Some(Self {
            step: Interval::Opening,
            start: Instant::now(),
            idle: Duration::from_secs(idle),
            cycle: 0,
            cycles,
            search: 0,
            queries,
            generation: 0,
            old_button: None,
            samples: Vec::with_capacity(cycles),
            timings: Vec::with_capacity(queries),
            last: 0,
        })
    }

    pub(super) fn open(&mut self, b: &Bridge) {
        self.start = Instant::now();
        b.toggle();
    }

    pub(super) fn hidden(
        &mut self,
        b: &Bridge,
        s: &Session<Desktop>,
        wake: cpui::Waker,
        frames: usize,
        missed: usize,
    ) {
        assert!(s.primed() && s.query.is_empty() && s.selected.ready().is_none());
        match self.step {
            Interval::Closing => {
                if self.cycle > 0 {
                    self.samples
                        .push((self.last, self.start.elapsed().as_micros()));
                }
                if self.cycle < self.cycles {
                    self.cycle += 1;
                    self.step = Interval::Opening;
                    self.open(b);
                } else {
                    self.step = Interval::Settle;
                    self.start = Instant::now();
                    self.generation = b.private.generation().expect("private token missing");
                    delay(wake, Duration::from_secs(3));
                }
            }
            Interval::Settle if self.start.elapsed() >= Duration::from_secs(3) => {
                assert_eq!(s.stats(), (1, 0, 0));
                assert_eq!(b.private.generation(), Some(self.generation));
                for (i, (show, hide)) in self.samples.iter().enumerate() {
                    println!("M0_WINDOW,{},{show},{hide}", i + 1);
                }
                println!("M0_IDLE_BEGIN seconds={}", self.idle.as_secs());
                self.step = Interval::Idle(Usage::sample(), frames, missed);
                delay(wake, self.idle);
            }
            Interval::Idle(before, prior, failures) if before.monotonic.elapsed() >= self.idle => {
                let after = Usage::sample();
                assert_eq!(
                    (frames, missed),
                    (prior, failures),
                    "hidden window attempted a frame"
                );
                assert_eq!(s.stats(), (1, 0, 0));
                assert_eq!(b.private.generation(), Some(self.generation));
                let duration = after.monotonic.duration_since(before.monotonic);
                let wall = after
                    .wall
                    .duration_since(before.wall)
                    .expect("wall clock regressed");
                let cpu = after.cpu_ns.checked_sub(before.cpu_ns).unwrap();
                println!(
                    "M0_IDLE active_us={} wall_us={} cpu_ns={cpu} footprint_start={} footprint_end={} hidden_frames=0",
                    duration.as_micros(),
                    wall.as_micros(),
                    before.footprint,
                    after.footprint
                );
                self.step = Interval::Restore;
                self.open(b);
            }
            Interval::Fill(count) if s.count() == count => {
                if count == 24 {
                    self.step = Interval::Full;
                    b.toggle();
                } else {
                    // 23 large dual-format cards plus the original, within M0.
                    let next = count + 1;
                    b.publish(
                        &format!(
                            "样本 #{next:02}#\n{}",
                            "中文 sample 1234 🧪 ".repeat(14_000)
                        ),
                        true,
                    );
                    self.step = Interval::Fill(next);
                }
            }
            _ => (),
        }
    }

    fn issue(&mut self, ctx: &mut Context, s: &Session<Desktop>) {
        let (field, _) = ctx
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, n)| {
                n.role() == Role::TextInput
                    && n.label() == Some("搜索文字或来源")
                    && !n.is_disabled()
            })
            .expect("search field missing");
        let query = format!("#{:02}#", 2 + self.search % 23);
        self.start = Instant::now();
        assert!(ctx.accessibility_action(ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: field,
            data: Some(ActionData::Value(query.into())),
        }));
        self.step = Interval::Search;
        s.wake();
    }

    pub(super) fn shown(
        &mut self,
        ctx: &mut Context,
        b: &Bridge,
        s: &Session<Desktop>,
        missed: usize,
    ) -> bool {
        assert!(s.primed() && s.anchor_ready() && !s.busy());
        match self.step {
            Interval::Opening | Interval::Restore => {
                assert_eq!(s.screen, Screen::Cards);
                assert_eq!((s.stats(), s.verified_writes()), ((1, 0, 0), 0));
                assert!(
                    s.query.is_empty() && s.selected.ready().is_some() && s.matching().len() == 1
                );
                assert!(
                    s.selected_row()
                        .is_some_and(|row| row.data.text == FIRST && row.data.html.is_some())
                );
                let copy = button(ctx, "复制纯文本");
                assert!(ctx.accessibility().nodes.iter().any(|(_, n)| {
                    n.value().is_some_and(|t| t.contains("合成记录一号"))
                        || n.label().is_some_and(|t| t.contains("合成记录一号"))
                }));
                let elapsed = self.start.elapsed().as_micros();
                if let Some(old) = self.old_button.replace(copy) {
                    assert!(
                        !ctx.accessibility_action(ActionRequest {
                            action: Action::Click,
                            target_node: old,
                            target_tree: TreeId::ROOT,
                            data: None
                        }),
                        "stale button survived hide"
                    );
                }
                if self.cycle == 0 {
                    println!("M0_FIRST first_us={elapsed} missed={missed}");
                    if self.cycles == 0 {
                        return true;
                    }
                }
                if matches!(self.step, Interval::Restore) {
                    println!("M0_RESTORE restore_us={elapsed} missed={missed}");
                    self.step = Interval::Fill(1);
                } else {
                    self.last = elapsed;
                    self.step = Interval::Closing;
                }
                self.start = Instant::now();
                b.toggle();
            }
            Interval::Full => {
                assert_eq!(s.matching().len(), 24);
                let bytes: usize = s
                    .matching()
                    .iter()
                    .map(|id| s.row(*id).unwrap().data.size())
                    .sum();
                assert_eq!(bytes, 7_728_692);
                assert!(bytes <= cliploom::model::HISTORY_BYTES);
                assert!(
                    s.matching()
                        .iter()
                        .all(|id| s.row(*id).unwrap().data.html.is_some())
                );
                println!("M0_LOAD count=24 bytes={bytes}");
                self.issue(ctx, s);
            }
            Interval::Search if !s.searching() && !s.query.is_empty() => {
                let expected = format!("#{:02}#", 2 + self.search % 23);
                assert!(s.query == expected && s.matching().len() == 1);
                assert!(
                    s.row(s.matching()[0])
                        .unwrap()
                        .data
                        .text
                        .starts_with(&format!("样本 {expected}"))
                );
                assert!(ctx.accessibility().nodes.iter().any(|(_, n)| {
                    n.value()
                        .is_some_and(|v| v.starts_with("样本 ") && v.contains(&expected))
                }));
                self.last = self.start.elapsed().as_micros();
                self.start = Instant::now();
                ctx.input.push_key(cpui::Key::Escape);
                self.step = Interval::Cancel;
                s.wake();
            }
            Interval::Cancel if !s.searching() && s.query.is_empty() => {
                assert_eq!(s.matching().len(), 24);
                let tree = ctx.accessibility();
                assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::TextInput
                    && n.label() == Some("搜索文字或来源")
                    && n.value().is_none_or(str::is_empty)));
                assert!(
                    tree.nodes
                        .iter()
                        .any(|(_, n)| n.value().is_some_and(|v| v.starts_with("样本 #24#")))
                );
                self.timings
                    .push((self.last, self.start.elapsed().as_micros()));
                self.search += 1;
                if self.search < self.queries {
                    self.issue(ctx, s);
                } else {
                    self.step = Interval::Complete;
                    assert_eq!(s.stats(), (24, 0, 0));
                    assert_eq!(self.samples.len(), self.cycles);
                    for (i, (search, clear)) in self.timings.iter().enumerate() {
                        println!("M0_QUERY,{},{search},{clear}", i + 1);
                    }
                    println!(
                        "M0_DONE cycles={} queries={} missed={missed} reads=24 writes=0 sends=0",
                        self.samples.len(),
                        self.timings.len()
                    );
                    return true;
                }
            }
            _ => (),
        }
        false
    }
}
