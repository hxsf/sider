//! §24 guest workload. Use the real session for thumbnails and the memory
//! library. The scratch write is independent, never a profile or SQL file.
//! The preedit is CPUI input, not a physical key or an OS candidate window.
use super::*;
use std::{fs::File, io::Write, sync::mpsc};

#[path = "mixed_stats.rs"]
mod stats;
use stats::{Row, SAMPLES, SLOW_MS};

// Keep all images outside the first page. Twenty slow captures can commit
// without evicting any member of the original, frozen list.
pub(super) const SEED: usize = SAMPLES * 2 + 1;
pub(super) fn item(n: usize) -> Payload {
    if n < SAMPLES {
        landscape(1280 + n as u32, 720)
    } else {
        Payload::plain(format!("{}\n本机合成负载", heading(n - SAMPLES)))
    }
}

// Prepare a fresh scratch file before waiting for a pulse. Time only the
// fixed write + sync_data, never file creation, cleanup or message delivery.
fn disk_pulse(ticks: &mpsc::Receiver<()>) -> std::io::Result<(Instant, Instant)> {
    let nonce = getrandom::u64().map_err(|_| std::io::Error::other("nonce"))?;
    let path = std::env::temp_dir().join(format!("cliploom-mixed-{nonce:016x}.tmp"));
    let mut file = File::create_new(&path)?;
    if ticks.recv().is_err() {
        drop(file);
        std::fs::remove_file(path)?;
        return Err(std::io::Error::other("driver stopped"));
    }
    let start = Instant::now();
    let sync = file
        .write_all(&[0x5a; 65536])
        .and_then(|_| file.sync_data());
    let end = Instant::now();
    drop(file);
    std::fs::remove_file(path)?;
    sync?;
    Ok((start, end))
}

#[derive(Debug, Clone, Copy)]
enum Stage {
    Focus,
    Offer,
    Slow,
    Composing,
    Working,
    Search,
    Clear,
    Settle,
}

pub(super) struct Load {
    phase: Stage,
    pub(super) passed: bool,
    wake: cpui::Waker,
    pulse: mpsc::SyncSender<()>,
    disk: mpsc::Receiver<std::io::Result<(Instant, Instant)>>,
    sample: Row,
    rows: Vec<Row>,
}

fn full_list(ctx: &Context, s: &State) -> bool {
    if !s.query.is_empty() || s.searching() || s.matching().len() != SEED {
        return false;
    }
    let tree = ctx.accessibility();
    let title = heading(SAMPLES);
    let visible = |n: &cpui::accesskit::Node| {
        n.bounds()
            .is_some_and(|b| b.width() > 0. && b.height() > 0.)
    };
    tree.nodes.iter().any(|(_, n)| {
        n.role() == Role::TextInput
            && n.label() == Some(FIELD)
            && n.value().is_none_or(str::is_empty)
            && visible(n)
    }) && tree.nodes.iter().any(|(_, n)| {
        n.role() == Role::Label
            && (n.value() == Some(&title) || n.label() == Some(&title))
            && visible(n)
    })
}

impl Load {
    pub(super) fn start(wake: cpui::Waker) -> Self {
        let (pulse, ticks) = mpsc::sync_channel(3);
        let (done, disk) = mpsc::channel();
        let notify = wake.clone();
        thread::spawn(move || {
            for _ in 0..SAMPLES * 3 {
                let result = disk_pulse(&ticks);
                let failed = result.is_err();
                if done.send(result).is_err() {
                    break;
                }
                notify.wake();
                if failed {
                    break;
                }
            }
        });
        println!(
            "T24_BEGIN attempts={SAMPLES} seed={SEED} images={SAMPLES} slow_ms={SLOW_MS} input=cpui_preedit_commit key=synthetic_escape effect=clear_search library=memory_favorite disk=independent_sync_data pulse_bytes=65536 times=us_from_read_start"
        );
        Self {
            phase: Stage::Focus,
            passed: false,
            wake,
            pulse,
            disk,
            sample: Row::default(),
            rows: Vec::with_capacity(SAMPLES),
        }
    }

    pub(super) fn presented(
        &mut self,
        s: &mut State,
        ctx: &mut Context,
        source: &Source,
        now: Instant,
    ) -> bool {
        use Stage::*;
        let i = self.rows.len();
        let picture = i as u64 + 1;
        let star = (SAMPLES + i + 1) as u64;
        let r = &mut self.sample;
        let (start, end) = source.timing();
        let us = |t: Instant| t.duration_since(start.unwrap()).as_nanos().div_ceil(1000);
        for result in self.disk.try_iter() {
            let (a, b) = result.expect("T24_FAILED scratch write");
            r.disk.push((us(a), us(b)));
        }
        assert!(
            s.visible && s.screen == Screen::Cards && s.primed() && s.capture_issue.is_none(),
            "T24_FAILED window or reader sample={} phase={:?}",
            i + 1,
            self.phase
        );
        match self.phase {
            Focus => {
                if !full_list(ctx, s) || s.is_saving() {
                    return false;
                }
                assert!(request(ctx, input(ctx), Action::Focus, None));
                self.phase = Offer;
            }
            Offer => {
                assert_eq!(ctx.accessibility().focus, input(ctx));
                assert_eq!(s.count(), SEED + i);
                println!("T24_ATTEMPT index={}", i + 1);
                self.phase = Slow;
                source.offer(
                    Payload::plain(format!("synthetic read {i}")),
                    Some((self.wake.clone(), Duration::from_millis(SLOW_MS))),
                );
                return false;
            }
            Slow => {
                if start.is_none() {
                    return false;
                }
                assert_eq!(ctx.accessibility().focus, input(ctx));
                ctx.input.preedit.push_str("wen");
                self.phase = Composing;
            }
            Composing => {
                assert!(ctx.input.preedit == "wen" && full_list(ctx, s));
                assert_eq!(ctx.accessibility().focus, input(ctx));
                assert!(!s.row(star).unwrap().favorite && !s.is_saving());
                // An update inside an existing composition. Require the cold
                // image and real SQL transaction to finish before commit.
                r.mark = us(Instant::now());
                ctx.input.preedit.push_str("dang");
                assert!(
                    s.picture(picture, false).is_none(),
                    "T24_FAILED image already cached"
                );
                s.toggle_favorite(star);
                assert!(s.is_saving());
                self.pulse.try_send(()).unwrap();
                self.phase = Working;
            }
            Working => {
                assert!(ctx.input.preedit == "wendang" && full_list(ctx, s));
                assert_eq!(ctx.accessibility().focus, input(ctx));
                if r.marked == 0 {
                    r.marked = us(now);
                }
                if r.image == 0
                    && let Some(raster) = s.picture(picture, false)
                {
                    let x = raster.width * 69 / 100;
                    let y = raster.height * 29 / 100;
                    let pixel = ((y * raster.width + x) * 4) as usize;
                    assert_eq!(raster.rgba[pixel..pixel + 4], [248, 142, 56, 255]);
                    r.image = us(now);
                }
                if r.star == 0 && s.row(star).unwrap().favorite {
                    r.star = us(now);
                }
                if r.image == 0 || r.star == 0 || r.disk.is_empty() {
                    return false;
                }
                let q = chinese(i);
                r.commit = us(Instant::now());
                ctx.input.preedit.clear();
                ctx.input.text.push_str(&q);
                self.pulse.try_send(()).unwrap();
                self.phase = Search;
            }
            Search => {
                if !hit(ctx, s, &chinese(i), Some(i)) {
                    return false;
                }
                assert!(ctx.input.preedit.is_empty() && ctx.accessibility().focus == input(ctx));
                r.found = us(now);
                r.cancel = us(Instant::now());
                ctx.input.push_key(Key::Escape);
                self.pulse.try_send(()).unwrap();
                self.phase = Clear;
            }
            Clear => {
                if !full_list(ctx, s) {
                    return false;
                }
                assert!(ctx.input.preedit.is_empty() && s.selected.entry().is_none());
                r.cleared = us(now);
                self.phase = Settle;
            }
            Settle => {
                let Some(end) = end else {
                    return false;
                };
                if s.count() != SEED + i + 1 || s.is_saving() || r.disk.len() != 3 {
                    return false;
                }
                assert_eq!(s.new_items(), i + 1);
                assert_eq!(s.saved_count(), i + 1);
                assert_eq!(s.save_count(), (SEED + i + 1) as u64);
                assert_eq!(s.stats(), (SEED + i + 1, 0, 0));
                r.read = us(end);
                r.log(i + 1);
                self.rows.push(std::mem::take(r));
                if self.rows.len() == SAMPLES {
                    return true;
                }
                self.phase = Focus;
            }
        }
        s.wake();
        false
    }

    pub(super) fn report(&mut self, frames: usize, missed: usize) {
        self.passed = stats::report(&self.rows, frames, missed);
        if !self.passed {
            println!("T24_INCOMPLETE reason=insufficient_overlap");
        }
    }
}
