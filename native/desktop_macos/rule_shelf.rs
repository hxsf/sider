//! U11/U24 on an unkeyed NSWindow. Only the fixture's named board is
//! readable. The synthetic target has no native handle or delivery path.
use super::*;
use cliploom::rules::{
    Hook, Pin, Sample, Spec,
    book::Change,
    conditions::{Field, Test},
};

#[path = "rule_pixels.rs"]
mod pixels;

pub(super) const TARGET: &str = "Obsidian";
pub(super) const LINK: &str = "https://example.com/guide?id=42&utm_source=newsletter#install";
const CLEAN: &str = "https://example.com/guide?id=42#install";
const HOLD: Duration = Duration::from_secs(5);
const HEIGHT: f64 = 519.;
const SHELF: f64 = 324.;
const RULE: Pin = Pin { id: 1, revision: 1 };

struct ReadOnly(Arc<board::Board>);
pub(super) fn read_only(private: &board::Private) -> Arc<dyn Clipboard> {
    Arc::new(ReadOnly(private.adapter()))
}
impl Clipboard for ReadOnly {
    fn metadata(&self) -> Result<Meta, Fault> {
        self.0.metadata()
    }
    fn capture_metadata(&self) -> Result<Meta, Fault> {
        self.0.capture_metadata()
    }
    fn read(&self, expected: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        self.0.read(expected, permit)
    }
    fn write(&self, _: u64, _: &Payload, _: WriteMode, _: &Permit) -> Written {
        panic!("unexpected rule shelf write")
    }
}

#[derive(Default, Debug, Clone, Copy)]
enum Step {
    #[default]
    Setup,
    Simulate(u64),
    Priming,
    Open,
    Preview,
    Hold(Instant),
    Skip,
    Restore,
}

#[derive(Default)]
pub(super) struct Review {
    step: Step,
    layout: (f32, f32),
    generation: u64,
    previous: Option<model::ViewKey>,
}

impl Review {
    pub(super) fn step_and_layout(&self) -> (&'static str, (f32, f32)) {
        let step = match self.step {
            Step::Setup => "setup",
            Step::Simulate(_) => "simulate",
            Step::Priming => "priming",
            Step::Open => "open",
            Step::Preview => "preview",
            Step::Hold(_) => "hold",
            Step::Skip => "skip",
            Step::Restore => "restore",
        };
        (step, self.layout)
    }

    pub(super) fn timeout(&self, missed: usize) {
        let (step, layout) = self.step_and_layout();
        eprintln!("RULE_SHELF_TIMEOUT step={step} layout={layout:?} missed={missed}");
    }

    pub(super) fn prepare(&mut self, s: &mut Session<Desktop>) {
        assert!(matches!(self.step, Step::Setup) && !s.is_saved());
        s.set_send(true);
        s.show_settings();
        let mut spec = Spec {
            name: "至 Obsidian 净化链接".into(),
            hook: Hook::Paste,
            ..Spec::default()
        };
        spec.conditions.tests.push(Test {
            field: Field::Target,
            value: TARGET.into(),
            not: false,
        });
        s.change_rule(Change::Draft { id: None, spec }).unwrap();
        let sample = Sample {
            text: LINK.into(),
            target: TARGET.into(),
            ..Sample::default()
        };
        self.step = Step::Simulate(s.simulate_rule(Change::Publish(RULE.id), &sample).unwrap());
    }

    pub(super) fn prepared(&mut self, s: &mut Session<Desktop>) -> bool {
        if let Step::Simulate(id) = self.step {
            let Some(result) = s.simulation() else {
                return false;
            };
            assert!(result.positive && result.request == id);
            s.publish_rule(id).unwrap();
            self.step = Step::Priming;
        }
        assert!(matches!(self.step, Step::Priming));
        s.primed()
    }

    pub(super) fn open(&mut self, b: &Bridge) {
        self.generation = b.private.generation().unwrap();
        self.step = Step::Open;
        b.event(NativeEvent::Panel(Invocation {
            generation: Some(self.generation),
            target: Some(Target {
                app: TARGET.into(),
                token: 1,
            }),
        }));
    }

    pub(super) fn layout(&mut self, ui: &mut Ui<'_>) {
        self.layout = ui.window_size();
        if let Step::Hold(until) = self.step {
            ui.request_repaint_after(until.saturating_duration_since(Instant::now()));
        }
    }

    pub(super) fn shown(
        &mut self,
        window: &NSWindow,
        ctx: &mut Context,
        s: &Session<Desktop>,
        b: &Bridge,
    ) -> bool {
        assert_eq!(b.private.generation(), Some(self.generation));
        assert_eq!((s.stats(), s.count()), ((1, 0, 0), 1));
        assert!(s.target_available() && s.target_name() == Some(TARGET));
        assert!(
            s.selected_row()
                .is_some_and(|row| row.inline().unwrap().text == LINK)
        );
        let frame = window.frame();
        let work = window.screen().unwrap().visibleFrame();
        assert!(
            work.size.width >= 1032. && work.size.height >= 543.,
            "rule shelf needs a 1000 × 519 content area"
        );
        let zoom = f64::from(ctx.zoom());
        let (width, height) = (
            f64::from(self.layout.0) * zoom,
            f64::from(self.layout.1) * zoom,
        );
        let near = |a: f64, b: f64| (a - b).abs() <= 1.;
        let stable = near(width, frame.size.width) && near(height, frame.size.height);
        if matches!(self.step, Step::Open) {
            assert!(stable && near(height, SHELF));
            assert_eq!(s.screen, Screen::Cards);
            assert!(s.paste_review_required());
            click(ctx, "预览粘贴规则");
            self.step = Step::Preview;
            s.wake();
            return false;
        }
        assert_eq!(s.screen, Screen::Preview);
        let p = s.preview().expect("preview lost");
        assert!(p.automatic && p.steps.is_empty() && !p.frozen && p.error.is_none());
        if matches!(self.step, Step::Preview) {
            let tree = ctx.accessibility();
            assert!(
                tree.nodes.iter().any(
                    |(_, n)| n.role() == Role::TextInput && n.label() == Some("搜索文字或来源")
                ),
                "shelf was replaced while growing the window"
            );
            assert!(
                !tree
                    .nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some("搜索动作")),
                "unexpected intermediate action editor"
            );
        }
        // The request to grow an already shown window can itself be drawn
        // at shelf height. Never queue an AX action against this old tree.
        if !stable && matches!(self.step, Step::Preview) && near(height, SHELF) {
            assert!(near(frame.size.height, HEIGHT));
            return false;
        }
        assert!(
            stable && near(height, HEIGHT),
            "unexpected rule shelf layout {:?}",
            self.layout
        );
        assert!(near(frame.origin.x - work.origin.x, 16.) && near(width, work.size.width - 32.));
        assert!(near(frame.origin.y - work.origin.y, 12.));
        if matches!(self.step, Step::Preview) {
            // The very first full-size frame counts, even if rule processing
            // is pending. A later good result cannot mask an opaque flash.
            pixels::check(window, width, false);
        }
        if p.pending {
            return false;
        }
        assert!(p.ready() && Some(p.view) == s.selected.ready());
        let skip = p.bypass;
        let marker = if skip { "恢复处理" } else { "跳过处理" };
        // A click can update the model at the end of a frame. Only the
        // next rendered tree advertises the new decision.
        if !ctx
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some(marker) && !n.is_disabled())
        {
            return false;
        }
        let (expected, label) = if skip {
            (LINK, "复制纯文本")
        } else {
            assert_eq!(p.matched_pins, [RULE]);
            (CLEAN, "复制结果")
        };
        assert!(s.output_text() == Some(expected));
        check_positions(ctx, width, zoom, skip, label);
        match self.step {
            Step::Preview => {
                assert!(!skip);
                println!(
                    "M1_RULE_SHELF U11 hold_ms=5000 layout=519 strip=663x157 gap=25 alpha=0/255"
                );
                self.step = Step::Hold(Instant::now() + HOLD);
            }
            Step::Hold(until) => {
                if Instant::now() < until {
                    return false;
                }
                assert!(!skip);
                self.previous = Some(p.view);
                click(ctx, "跳过处理");
                self.step = Step::Skip;
            }
            Step::Skip if skip => {
                assert_ne!(Some(p.view), self.previous);
                pixels::check(window, width, skip);
                self.previous = Some(p.view);
                click(ctx, "恢复处理");
                self.step = Step::Restore;
            }
            Step::Restore if !skip => {
                assert_ne!(Some(p.view), self.previous);
                pixels::check(window, width, skip);
                println!(
                    "M1_RULE_SHELF U11-U24-U11 layout=519 shelf=324 bottom_pt=12 alpha=0/255 adapter=1/0 dispatched=0"
                );
                return true;
            }
            _ => return false,
        }
        s.wake();
        false
    }
}

fn check_positions(ctx: &Context, width: f64, zoom: f64, skip: bool, copy: &str) {
    let tree = ctx.accessibility();
    let bounds = |label: &str| {
        let id = button(ctx, label);
        let r = tree
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert!(
            r.width() >= 24.
                && r.height() >= 24.
                && r.x0 >= 0.
                && r.x1 * zoom <= width
                && r.y0 >= 0.
                && r.y1 * zoom <= HEIGHT,
            "clipped {label} {r:?}"
        );
        r
    };
    for label in ["动作", "预览  Space", copy] {
        let r = bounds(label);
        assert!(
            r.y0 * zoom >= HEIGHT - 66. && r.y1 * zoom <= HEIGHT - 4.,
            "wrong footer position: {r:?}"
        );
    }
    let (x, y, w, h) = if skip {
        (width - 77. - 892., 0., 892., 174.)
    } else {
        (width - 161. - 663., 13., 663., 157.)
    };
    let inside = |label: &str| {
        let r = bounds(label);
        assert!(
            r.x0 * zoom >= x && r.x1 * zoom <= x + w && r.y0 * zoom >= y && r.y1 * zoom <= y + h,
            "outside strip {label} {r:?}"
        );
        r
    };
    if skip {
        inside("恢复处理");
    } else {
        assert!(inside("跳过处理").x1 < inside("查看规则").x0);
    }
}
