//! B13. Reuse the same AppKit window across a tall preview, copy dismissal
//! and a single re-open. Only the private board and our own AccessKit tree
//! are used. The first presented frame must already clear the Dock.
use super::*;
use cliploom::transform::Action as Transform;
use cpui::accesskit::ActionData;
use objc2::{
    msg_send,
    runtime::{AnyObject, Bool},
};

pub(super) const LINK: &str = "https://example.com/visit?id=42&utm_source=test#intro";
const CLEAN: &str = "https://example.com/visit?id=42#intro";
const OUTPUT: &str = "[示例](https://example.com/visit?id=42#intro)";
const ORIGINAL: (f64, f64) = (1026., 519.);
const ACTIONS: (f64, f64) = (1146., 586.);
const FORM: (f64, f64) = (1044., 556.);

#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Step {
    #[default]
    Open,
    Preview,
    Clean,
    Fill,
    Typed,
    Applied,
    Copy,
    Reopened,
}

#[derive(Default, Debug)]
pub(super) struct Placement {
    step: Step,
    pub(super) layout: (f32, f32),
    resizing: usize,
}

fn close(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= 1.,
        "{label}: expected {expected} pt, observed {actual} pt"
    );
}

// Query our own presented NSWindow and its layer, without a desktop capture
// or an accessibility permission. Pixel compositing is checked separately.
fn check_corners(window: &NSWindow) {
    assert!(!window.isOpaque() && window.hasShadow());
    let view = window.contentView().expect("missing panel content view");
    // SAFETY: the named fixture runs on AppKit's main thread. NSWindow and
    // NSView retain the queried NSColor and CALayer for these synchronous
    // property reads. CGFloat is an f64 on Apple Silicon.
    unsafe {
        let color: *mut AnyObject = msg_send![window, backgroundColor];
        let layer: *mut AnyObject = msg_send![&*view, layer];
        let color = color.as_ref().expect("missing panel background");
        let layer = layer.as_ref().expect("missing panel layer");
        let alpha: f64 = msg_send![color, alphaComponent];
        let radius: f64 = msg_send![layer, cornerRadius];
        let clip: Bool = msg_send![layer, masksToBounds];
        let opaque: Bool = msg_send![layer, isOpaque];
        assert!(alpha == 0. && clip.as_bool() && !opaque.as_bool());
        assert_eq!(radius, 19.);
    }
}

fn check_window(window: &NSWindow, centered: Option<(f64, f64)>) -> f64 {
    check_corners(window);
    let visible = window.screen().expect("screen missing").visibleFrame();
    let frame = window.frame();
    assert!(
        visible.size.width >= 1178. && visible.size.height >= 610.,
        "placement needs room for the 1146 × 586 action panel"
    );
    let (width, height) = centered.unwrap_or((visible.size.width - 32., 324.));
    close(frame.size.width, width, "window width");
    close(frame.size.height, height, "window height");
    let margin = if centered.is_some() {
        (visible.size.width - width) / 2.
    } else {
        16.
    };
    close(frame.origin.x - visible.origin.x, margin, "left margin");
    close(
        visible.origin.x + visible.size.width - frame.origin.x - frame.size.width,
        margin,
        "right margin",
    );
    // Both rectangles have bottom-left origins, in AppKit points.
    let gap = frame.origin.y - visible.origin.y;
    close(
        gap,
        if centered.is_some() {
            (visible.size.height - height) / 2.
        } else {
            12.
        },
        "bottom margin",
    );
    gap
}

fn check_footer(window: &NSWindow, ctx: &Context) -> (f64, f64) {
    let gap = check_window(window, None);
    let frame = window.frame();
    let tree = ctx.accessibility();
    let mut clearance = f64::INFINITY;
    for label in ["动作", "预览  Space", "复制纯文本"] {
        let id = button(ctx, label);
        let rect = tree
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        // AccessKit descendants are in top-left logical coordinates.
        // Only the root transforms them to backing pixels.
        let zoom = f64::from(ctx.zoom());
        assert!(
            rect.width() >= 24.
                && rect.height() >= 24.
                && rect.x0 >= 0.
                && rect.x1 * zoom <= frame.size.width
                && rect.y0 * zoom > frame.size.height / 2.
                && rect.y1 * zoom <= frame.size.height,
            "clipped footer button {label}: {rect:?}"
        );
        clearance = clearance.min(gap + frame.size.height - rect.y1 * zoom);
    }
    assert!(clearance > 0., "footer extends below the work area");
    (gap, clearance)
}

impl Placement {
    pub(super) fn hidden(&mut self, window: &NSWindow, b: &Bridge, s: &Session<Desktop>) {
        assert_eq!(self.step, Step::Copy);
        // A prior redraw at card height would bypass the regression.
        close(window.frame().size.height, 586., "height while hidden");
        assert!(!s.visible && !s.busy() && s.selected.entry().is_none());
        assert_eq!((s.stats(), s.verified_writes()), ((1, 1, 0), 1));
        let meta = b.private.adapter().metadata().unwrap();
        assert!(meta.own && !meta.sensitive && meta.text && !meta.html);
        let bytes = b
            .private
            .pasteboard()
            .dataForType(ns_string!("public.utf8-plain-text"))
            .unwrap();
        assert!(bytes.to_vec() == OUTPUT.as_bytes());
        assert_eq!(Some(meta.generation), b.private.generation());
        self.step = Step::Reopened;
        b.toggle();
    }

    pub(super) fn shown(
        &mut self,
        window: &NSWindow,
        ctx: &mut Context,
        s: &Session<Desktop>,
    ) -> bool {
        // CPUI can apply a resize after drawing but before presented(). An AX
        // click queued against that compact tree is stale on the next pass.
        // Wait for the resized tree before sending the *first* request, never
        // replay a click, and never defer either shelf's first-frame checks.
        let zoom = f64::from(ctx.zoom());
        let drawn = (
            f64::from(self.layout.0) * zoom,
            f64::from(self.layout.1) * zoom,
        );
        let frame = window.frame().size;
        let same_size = (drawn.0 - frame.width).abs() <= 1. && (drawn.1 - frame.height).abs() <= 1.;
        let centered = match self.step {
            Step::Preview => Some(ORIGINAL),
            Step::Clean | Step::Applied => Some(ACTIONS),
            Step::Fill | Step::Typed => Some(FORM),
            Step::Open | Step::Reopened => {
                assert!(
                    same_size,
                    "first shelf tree {drawn:?} differs from its native window"
                );
                None
            }
            Step::Copy => None,
        };
        if let Some(size) = centered {
            if !same_size {
                self.resizing += 1;
                return false;
            }
            check_window(window, Some(size));
        }
        match self.step {
            Step::Open => {
                assert_eq!(s.screen, Screen::Cards);
                assert_eq!(s.stats(), (1, 0, 0));
                assert!(
                    s.selected_row()
                        .is_some_and(|row| row.inline().unwrap().text == LINK)
                );
                check_footer(window, ctx);
                click(ctx, "预览  Space");
                self.step = Step::Preview;
            }
            Step::Preview if s.screen == Screen::Preview => {
                assert!(s.output_text() == Some(LINK));
                assert!(s.preview().is_some_and(|p| p.ready() && p.steps.is_empty()));
                click(ctx, "清理跟踪参数");
                self.step = Step::Clean;
            }
            Step::Clean if s.output_text() == Some(CLEAN) => {
                assert!(
                    s.preview()
                        .is_some_and(|p| p.steps == [Transform::CleanLink])
                );
                click(ctx, "套用模板");
                self.step = Step::Fill;
            }
            Step::Fill if s.trying_template() => {
                let (field, _) = ctx
                    .accessibility()
                    .nodes
                    .into_iter()
                    .find(|(_, n)| {
                        n.role() == Role::TextInput && n.label() == Some("标题") && !n.is_disabled()
                    })
                    .expect("missing title field");
                assert!(ctx.accessibility_action(ActionRequest {
                    action: Action::SetValue,
                    target_tree: TreeId::ROOT,
                    target_node: field,
                    data: Some(ActionData::Value("示例".into())),
                }));
                self.step = Step::Typed;
            }
            Step::Typed if s.trying_template() && s.output_text() == Some(OUTPUT) => {
                click(ctx, "继续处理");
                self.step = Step::Applied;
            }
            Step::Applied if !s.trying_template() && s.output_text() == Some(OUTPUT) => {
                assert!(
                    s.preview()
                        .is_some_and(|p| p.steps == [Transform::CleanLink, Transform::Template])
                );
                assert!(s.transient_output());
                assert_eq!(s.stats(), (1, 0, 0));
                click(ctx, "复制结果");
                self.step = Step::Copy;
            }
            Step::Reopened => {
                // No second toggle, wait, or subsequent frame can turn a bad
                // first placement into a passing result.
                assert_eq!(s.screen, Screen::Cards);
                assert!(s.visible && s.preview().is_none() && s.count() == 1);
                assert!(
                    s.selected_row()
                        .is_some_and(|row| row.inline().unwrap().text == LINK)
                );
                assert_eq!((s.stats(), s.verified_writes()), ((1, 1, 0), 1));
                let (gap, clearance) = check_footer(window, ctx);
                println!(
                    "M1_PLACEMENT heights=324/586/324 reopen=1 bottom_pt={gap:.1} footer_pt={clearance:.1} verified=1 dispatched=0 sides_pt=16/16 radius_pt=19 alpha=0 shadow=1"
                );
                return true;
            }
            _ => return false,
        }
        s.wake();
        false
    }
}
