//! Keep the link example on the actual AppKit surface while CPUI has laid
//! out the welcome page. A stale action must never enable the new reader.
use super::*;
use cpui::accesskit::Rect;

#[derive(Default, Debug, Clone, Copy, PartialEq)]
enum Step {
    #[default]
    Start,
    Demo,
    Return,
    Inject,
    Redrawn,
    Settle,
    FreshConsent,
}

#[derive(Default)]
pub(super) struct Missed {
    step: Step,
    sample: u8,
    old: Option<Rect>,
}

fn bounds(ctx: &Context, label: &str) -> Rect {
    let id = button(ctx, label);
    ctx.accessibility()
        .nodes
        .iter()
        .find(|(i, _)| *i == id)
        .unwrap()
        .1
        .bounds()
        .unwrap()
}

impl Missed {
    pub(super) fn skip(&mut self, screen: Screen) -> bool {
        if self.step == Step::Return && screen == Screen::Start {
            self.step = Step::Inject;
            return true;
        }
        false
    }

    pub(super) fn missed(&mut self, ctx: &mut Context) {
        if self.step != Step::Inject {
            return;
        }
        let before = self.old.unwrap();
        let after = bounds(ctx, "开启本次记录");
        let (x0, x1) = (before.x0.max(after.x0), before.x1.min(after.x1));
        let (y0, y1) = (before.y0.max(after.y0), before.y1.min(after.y1));
        assert!(
            x1 > x0 && y1 > y0,
            "fixture did not hit overlapping controls"
        );
        if self.sample == 2 {
            // Inject directly into this test context, after the missed draw.
            click(ctx, "开启本次记录");
        } else {
            ctx.input.pointer = Some((((x0 + x1) / 2.) as f32, ((y0 + y1) / 2.) as f32));
            ctx.input.pressed = true;
            ctx.input.down = self.sample == 1;
            ctx.input.released = self.sample == 0;
        }
        self.step = Step::Redrawn;
    }

    pub(super) fn shown(&mut self, ctx: &mut Context, s: &Session<Desktop>) -> bool {
        assert_eq!(s.stats(), (0, 0, 0));
        if self.step == Step::FreshConsent {
            if s.primed() && s.anchor_ready() {
                assert_eq!(s.count(), 0);
                println!("M0_MISSED prevented=3 fresh_consent=1 reads=0 writes=0");
                return true;
            }
            return false;
        }
        assert_eq!(s.recording, Recording::Off, "stale hit granted recording");
        match self.step {
            Step::Start => {
                assert_eq!(s.screen, Screen::Start);
                click(ctx, "试用示例");
                self.step = Step::Demo;
            }
            Step::Demo if s.screen == Screen::Demo => {
                // Both setup pages share a window size. The example return
                // and real consent controls must still overlap for this test.
                self.old = Some(bounds(ctx, "返回设置"));
                click(ctx, "返回设置");
                self.step = Step::Return;
            }
            Step::Redrawn => {
                assert_eq!(s.screen, Screen::Start);
                if self.sample == 1 {
                    ctx.input.down = false;
                    ctx.input.released = true;
                }
                self.step = Step::Settle;
            }
            Step::Settle => {
                self.sample += 1;
                if self.sample == 3 {
                    click(ctx, "开启本次记录");
                    self.step = Step::FreshConsent;
                } else {
                    click(ctx, "试用示例");
                    self.step = Step::Demo;
                }
            }
            _ => return false,
        }
        s.wake();
        false
    }
}
