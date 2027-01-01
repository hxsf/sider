//! §24 offscreen timing only. The synthetic panel event and committed field
//! text do not measure a native shortcut, IME, focus, window or pasteboard.
//! Run the ignored test in release with --exact --nocapture --test-threads=1.
//! Debug is a one-round preflight, clearly distinguished from release output.
use super::*;
use cliploom::model::PERSISTENT_LIMIT;

const WARM: usize = 5;
const RUNS: usize = 100;
const TEXTS: usize = 900;
const PICTURES: usize = 100;
const COUNT: usize = TEXTS + PICTURES;
const TIMEOUT: Duration = Duration::from_secs(5);

fn chinese(n: usize) -> String {
    let d = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    format!("文档{}{}{}号", d[n / 100], d[n / 10 % 10], d[n % 10])
}

fn english(n: usize) -> String {
    let letter = |i: usize| char::from(b'a' + (i % 26) as u8);
    format!("note{}{}{}", letter(n / 676), letter(n / 26), letter(n))
}

fn heading(n: usize) -> String {
    format!("{} · {}", chinese(n), english(n))
}

// Complete each synthetic observation before offering the next one. Fixture
// generation, validation, decoding and writes to the in-memory library are
// outside the measured interval.
fn offer(f: &mut Fixture, data: Payload) {
    let before = f.state().count();
    let mut board = f.board.0.lock().unwrap();
    board.generation += 1;
    board.data = data;
    board.own = false;
    drop(board);
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == before + 1 && !s.is_saving());
}

fn loaded() -> Fixture {
    assert_eq!(PERSISTENT_LIMIT, COUNT);
    let mut f = Fixture::new_library(1120., 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.shell.session.as_mut().unwrap().set_images(true);
    f.wait(|s| s.primed() && s.images_enabled() && !s.is_saving());
    f.toggle();
    assert!(!f.state().visible);
    for group in 0..PICTURES {
        for i in 0..9 {
            let title = heading(group * 9 + i);
            offer(
                &mut f,
                Payload::plain(format!(
                    "{title}\n更新安排，核对资料和交付日期。\nReview the changes before distribution."
                )),
            );
        }
        // The distinct width is part of each PNG. The newest item is an
        // image, so every re-open actually waits for the thumbnail worker.
        offer(&mut f, super::pictures::landscape(128 + group as u32, 96));
    }
    let s = f.state();
    assert!(s.is_saved() && s.count() == COUNT && s.primed());
    assert_eq!(s.stats(), (COUNT, 0, 0));
    f
}

fn painted(f: &Fixture, title: &str) -> bool {
    let shot = f.surface.snapshot();
    let tree = f.ctx.accessibility();
    let Some(rect) = tree.nodes.iter().find_map(|(_, node)| {
        (node.role() == Role::Label && (node.value() == Some(title) || node.label() == Some(title)))
            .then(|| node.bounds())
            .flatten()
    }) else {
        return false;
    };
    // Text must be in the viewport, with actual ink in its laid-out box.
    let (w, h) = (shot.width as usize, shot.height as usize);
    let x1 = (rect.x1.ceil() as usize).min(w);
    let y1 = (rect.y1.ceil() as usize).min(h);
    let x0 = rect.x0 as usize;
    x0 < x1
        && (rect.y0 as usize..y1).any(|y| {
            shot.pixels[y * w + x0..y * w + x1]
                .iter()
                .any(|p| (p & 0x00ff_ffff) < 0x0060_0000)
        })
}

fn opened(f: &Fixture, title: &str) -> bool {
    let s = f.state();
    if s.screen != Screen::Cards
        || s.selected.ready().is_none()
        || !s.can_copy_image()
        || !s.query.is_empty()
        || s.matching().len() != COUNT
        || !painted(f, title)
    {
        return false;
    }
    let tree = f.ctx.accessibility();
    let Some(rect) = tree
        .nodes
        .iter()
        .find_map(|(_, n)| (n.role() == Role::Image).then(|| n.bounds()).flatten())
    else {
        return false;
    };
    // Sample the interior of the orange disk in the fixture. Blank frames
    // and layout-only placeholders cannot satisfy this test.
    let x = (rect.x0 + rect.width() * 0.69) as usize;
    let y = (rect.y0 + rect.height() * 0.29) as usize;
    let shot = f.surface.snapshot();
    x < shot.width as usize
        && y < shot.height as usize
        && shot.pixels[y * shot.width as usize + x] & 0x00ff_ffff == 0x00f8_8e38
        && tree.nodes.iter().any(|(_, n)| {
            n.role() == Role::Button && !n.is_disabled() && n.label() == Some("复制图片")
        })
}

fn presented(f: &mut Fixture, start: Instant, ready: impl Fn(&Fixture) -> bool) -> u128 {
    loop {
        // Match Fixture::frame's visible, idle path, retaining FrameOutput
        // so the end timestamp can be rejected if no frame was drawn.
        let s = f.shell.session.as_mut().unwrap();
        s.pump_with_pending_input(f.ctx.pending_panel_input());
        assert!(s.visible && !s.busy() && !s.take_reset());
        let out = f.ctx.frame(&mut f.surface, &mut f.shell);
        let elapsed = start.elapsed();
        assert!(out.clipboard.is_none() && out.clipboard_image.is_none());
        let iso = cpui::isolation_stats();
        assert_eq!((iso.system_reads, iso.system_writes), (0, 0));
        assert!(elapsed < TIMEOUT, "offscreen result timeout");
        if out.drawn && ready(f) {
            // Use the end of this particular valid frame. Do not include
            // pixel/AX verification of that frame in the timing.
            return elapsed.as_nanos().div_ceil(1000);
        }
        // The real worker waker unparks this thread when results arrive.
        thread::park_timeout(Duration::from_millis(5));
    }
}

fn summarize(mode: &str, round: usize, phase: &str, mut us: Vec<u128>, target: u128) {
    us.sort_unstable();
    let n = us.len();
    assert!(n > 0);
    let median = (us[(n - 1) / 2] + us[n / 2]) / 2;
    let p95 = us[(95 * n).div_ceil(100) - 1];
    let max = us[n - 1];
    let over = us.iter().filter(|&&v| target > 0 && v > target).count();
    println!(
        "M1_LOAD_TIME mode={mode} round={round} phase={phase} n={n} median_us={median} p95_us={p95} max_us={max} target_us={target} over={over}"
    );
}

#[test]
#[ignore = "§24 optional release-only daily load timing; debug runs a single preflight round"]
fn daily_archive_latency() {
    let (rounds, mode) = if cfg!(debug_assertions) {
        (1, "debug_preflight")
    } else {
        (3, "release")
    };
    let latest = heading(TEXTS - 1);
    for round in 1..=rounds {
        let mut f = loaded();
        let generation = f.board.0.lock().unwrap().generation;
        let bytes = f.state().history_bytes();
        let mut open = Vec::with_capacity(RUNS);
        let mut search = Vec::with_capacity(RUNS);
        let mut hide = Vec::with_capacity(RUNS);
        let mut by_kind: [Vec<u128>; 3] = Default::default();
        let mut previous = None;
        for i in 0..WARM + RUNS {
            let start = Instant::now();
            (f.signal)(NativeEvent::Panel(Invocation {
                generation: Some(generation),
                target: None,
            }));
            let show_us = presented(&mut f, start, |f| opened(f, &latest));
            if let Some(old) = previous {
                assert!(!f.action(old, Action::Click));
            }
            previous = Some(f.button("复制图片"));
            let id = f.state().selected.entry().unwrap();
            let raster = Arc::downgrade(
                &f.shell
                    .session
                    .as_mut()
                    .unwrap()
                    .picture(id, false)
                    .unwrap(),
            );
            if i == 0 {
                let ids = f.state().matching();
                let mut widths = std::collections::BTreeSet::new();
                let mut texts = 0;
                for &id in ids {
                    let row = f.state().row(id).unwrap();
                    if let Some(pic) = row.picture_meta() {
                        assert!(pic.kind == cliploom::picture::ImageKind::Png);
                        widths.insert(pic.width);
                    } else {
                        texts += 1;
                    }
                }
                assert_eq!((texts, widths.len()), (TEXTS, PICTURES));
            }
            f.ctx.input.push_shortcut(Shortcut::command('f'));
            f.frame();
            assert_eq!(
                f.ctx.accessibility().focus,
                f.control(Role::TextInput, "搜索文字或来源")
            );
            // Rotate through all rows with a coprime stride. Chinese and
            // English searches each have one known hit; every third has none.
            let n = (i * 137 + round * 53) % TEXTS;
            let which = (i + 1) % 3;
            let q = match which {
                0 => chinese(n),
                1 => english(n),
                _ => format!("absent{n}"),
            };
            let expected = if which == 2 {
                "没有匹配的记录".to_owned()
            } else {
                heading(n)
            };
            let start = Instant::now();
            f.ctx.input.text.push_str(&q);
            let search_us = presented(&mut f, start, |f| {
                let s = f.state();
                !s.searching()
                    && s.query == q
                    && s.selected.entry().is_none()
                    && (if which == 2 {
                        s.matching().is_empty()
                    } else {
                        s.matching().len() == 1
                            && s.row(s.matching()[0])
                                .is_some_and(|r| r.excerpt().lines().next() == Some(&expected))
                    })
                    && painted(f, &expected)
                    && !f.exposed(&latest)
            });
            let start = Instant::now();
            f.toggle();
            let hide_us = start.elapsed().as_nanos().div_ceil(1000);
            assert!(
                !f.state().visible && f.state().matching().is_empty() && f.state().query.is_empty()
            );
            assert!(f.state().selected.entry().is_none() && raster.upgrade().is_none());
            assert_eq!(f.ctx.accessibility().nodes.len(), 1);
            if i >= WARM {
                open.push(show_us);
                search.push(search_us);
                by_kind[which].push(search_us);
                hide.push(hide_us);
            }
        }
        assert_eq!((open.len(), search.len(), hide.len()), (RUNS, RUNS, RUNS));
        assert_eq!(f.state().stats(), (COUNT, 0, 0));
        assert_eq!((f.state().verified_writes(), f.state().sent_count), (0, 0));
        assert_eq!(f.board.0.lock().unwrap().generation, generation);
        println!(
            "M1_LOAD mode={mode} round={round} offscreen=1120x324 scale=1 records={COUNT} texts={TEXTS} png={PICTURES} bytes={bytes} warmup={WARM} attempts={RUNS} completed={RUNS} failures=0 reads={COUNT} writes=0 sent=0"
        );
        summarize(mode, round, "open", open, 50_000);
        summarize(mode, round, "search", search, 30_000);
        for (phase, data) in ["zh", "en", "empty"].into_iter().zip(by_kind) {
            summarize(mode, round, phase, data, 30_000);
        }
        summarize(mode, round, "hide", hide, 0);
    }
}
