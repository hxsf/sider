//! The coordinator test intercepts Loaded before first open, including a
//! dirty profile and a missing mask. Here feed those same static receipts
//! to the real paused panel on a synthetic, isolated in-memory library.
use super::*;

const PAUSED: &str = Session::<Desktop>::INTERRUPTED_PAUSE;
const MASK: &str = Session::<Desktop>::INTERRUPTED_MASK;
const RESET: &str = Session::<Desktop>::RESET_MASK;
const STOPPED: &str = "上次未正常退出，仍为全部停止";

fn recovered(count: usize, state: Recording) -> Fixture {
    let mut f = Fixture::new_library(768., 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    for i in 1..=count {
        let mut b = f.board.0.lock().unwrap();
        b.generation += 1;
        b.data = Payload::plain(format!("本周计划 {i}"));
        b.own = false;
        drop(b);
        (f.signal)(NativeEvent::Changed);
        f.wait(|s| s.count() == i && !s.is_saving());
    }
    f.shell.session.as_mut().unwrap().set_recording(state);
    f.wait(|s| !s.is_saving());
    f
}

fn show(f: &mut Fixture, w: f32, dark: bool, note: &'static str) {
    f.shell.session.as_mut().unwrap().dismiss();
    f.frame(); // Reset the old panel before selecting the test appearance.
    let s = f.shell.session.as_mut().unwrap();
    s.open(Invocation::default());
    s.message = Some(note);
    f.surface = Offscreen::new(w, if w == 360. { 300. } else { 324. }, 1.)
        .unwrap()
        .with_buffers(3);
    f.shell.panel.search_mode = dark;
    f.frame();
    assert_eq!(f.shell.panel.search_mode, dark);
}

// The AX value survives visual ellipsis in CPUI. Verify space for each
// full-width glyph and both lines rather than accepting the value alone.
fn assert_fits(f: &Fixture, w: f32, dark: bool, note: &str) {
    let tree = f.ctx.accessibility();
    let node = tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .find(|n| n.value() == Some(note) || n.description() == Some(note))
        .unwrap_or_else(|| panic!("missing recovery text at {w} dark={dark}"));
    let text = node.value().unwrap();
    let bounds = node.bounds().unwrap();
    let size = match (dark, w >= 1000.) {
        (true, true) => 16.,
        (true, false) | (false, true) => 14.,
        (false, false) => 13.,
    };
    let longest = text.lines().map(|line| line.chars().count()).max().unwrap() as f64;
    assert!(
        bounds.width() >= longest * size
            && bounds.height() >= text.lines().count() as f64 * 15.
            && bounds.x0 >= 0.
            && bounds.x1 <= w as f64
            && bounds.y1 <= f.surface.snapshot().height as f64,
        "{w} dark={dark} {text:?} {bounds:?}"
    );
    if text != note {
        assert_eq!(node.description(), Some(note));
    }
    if note != RESET {
        assert!(text.contains("暂停"), "{text}");
    }
    if note == MASK || note == RESET {
        assert!(text.contains("遮盖词"), "{text}");
    } else if note == PAUSED {
        assert!(text.contains("核对") && text.contains("退出"), "{text}");
    }
}

#[test]
fn startup_and_reopen_fit_without_hiding_the_recovery_action() {
    for count in [0, 1, 6] {
        let mut f = recovered(count, Recording::Paused);
        let stats = f.state().stats();
        for (w, dark) in [
            (360., false),
            (520., false),
            (745., false),
            (746., false),
            (768., false),
            (850., false),
            (900., false),
            (1000., false),
            (1244., false),
            (746., true),
            (768., true),
            (1244., true),
        ] {
            for note in [PAUSED, MASK, RESET] {
                show(&mut f, w, dark, note);
                assert_fits(&f, w, dark, note);
                f.frame();
                assert_fits(&f, w, dark, note);
                f.button("从下一次复制继续记录");
                if count > 0 {
                    f.button("复制纯文本");
                    f.button(if !dark && w >= 900. {
                        "预览  Space"
                    } else {
                        "预览"
                    });
                }
                assert_eq!(f.state().recording, Recording::Paused);
                assert_eq!(f.state().stats(), stats);
            }
        }
    }
}

#[test]
fn pending_delivery_and_capture_errors_keep_their_own_receipts() {
    let mut f = recovered(6, Recording::Paused);
    for (w, dark) in [(360., false), (768., false), (746., true)] {
        for fault in [Fault::ReadDenied, Fault::ReadStalled] {
            show(&mut f, w, dark, PAUSED);
            f.shell.session.as_mut().unwrap().capture_issue = Some(fault);
            f.frame();
            assert_fits(&f, w, dark, PAUSED);
            f.shell.session.as_mut().unwrap().message = None;
            f.frame();
            assert_fits(&f, w, dark, fault.message());
            f.shell.session.as_mut().unwrap().message = Some(Fault::Busy.message());
            f.frame();
            assert!(f.exposed(Fault::Busy.message()) && !f.exposed(fault.message()));
        }
    }
    let mut f = recovered(1, Recording::Stopped);
    show(&mut f, 360., false, STOPPED);
    assert!(f.exposed(STOPPED) && f.exposed("已全部停止"));
    f.button("恢复记录");
    assert!(!f.exposed("仅用一次剪贴板文字"));
}

fn show_with_target(f: &mut Fixture, w: f32, h: f32, fault: Fault) {
    f.shell.session.as_mut().unwrap().dismiss();
    f.frame();
    let s = f.shell.session.as_mut().unwrap();
    s.set_send(true);
    s.capture_issue = Some(fault);
    f.surface = Offscreen::new(w, h, 1.).unwrap().with_buffers(3);
    f.toggle();
    assert!(f.state().target_available());
    assert!(!f.state().can_use_once() && !f.state().can_ask_direct_once());
}

#[test]
fn read_pause_fits_with_the_original_target_and_both_actions() {
    for count in [1, 6] {
        let mut f = recovered(count, Recording::Paused);
        let before = f.state().stats();
        for (w, h) in [
            (360., 300.),
            (360., 360.),
            (409., 360.),
            (410., 360.),
            (499., 360.),
            (500., 360.),
            (745., 360.),
            (746., 324.),
            (850., 300.),
            (949., 324.),
            (950., 324.),
            (999., 324.),
            (1000., 324.),
            (1070., 324.),
            (1244., 324.),
        ] {
            for fault in [Fault::ReadStalled, Fault::ReadDenied] {
                show_with_target(&mut f, w, h, fault);
                assert_fits(&f, w, false, fault.message());
                f.frame();
                assert_fits(&f, w, false, fault.message());
                let tree = f.ctx.accessibility();
                let label = |value: &str| {
                    tree.nodes
                        .iter()
                        .find(|(_, n)| n.value() == Some(value))
                        .unwrap()
                        .1
                        .bounds()
                        .unwrap()
                };
                let button = |name: &str| {
                    let id = f.button(name);
                    tree.nodes
                        .iter()
                        .find(|(i, _)| *i == id)
                        .unwrap()
                        .1
                        .bounds()
                        .unwrap()
                };
                let title = label(&format!("本周计划 {count}"));
                let notice = label(fault.message());
                let star = button("收藏第 1 条");
                assert!(
                    title.height() >= 20. && title.y1 <= star.y0 && star.y1 <= notice.y0,
                    "{w}×{h} {title:?} {star:?} {notice:?}"
                );
                assert!(notice.y1 <= button("动作").y0);
                let mut left = 0.;
                for name in [
                    if w >= 900. { "预览  Space" } else { "预览" },
                    "复制纯文本",
                    "以纯文本粘贴到 合成验收接收端长名称测试",
                ] {
                    let b = button(name);
                    assert!(
                        b.x0 >= left
                            && b.x1 <= w as f64
                            && b.y1 <= h as f64
                            && b.height() >= 32.
                            && b.width() >= 32.,
                        "{w}×{h} {name} {b:?}"
                    );
                    left = b.x1;
                }
                assert_eq!(f.state().stats(), before);
                assert_eq!(f.state().sent_count, 0);
            }
        }
    }
}

#[test]
#[ignore = "isolated synthetic recovery frames"]
fn export_recovery() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_RECOVERY_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for count in [0, 6] {
        let mut f = recovered(count, Recording::Paused);
        for (w, theme, dark) in [
            (360., "narrow", false),
            (746., "edge", false),
            (768., "light", false),
            (768., "dark", true),
            (1244., "wide", false),
        ] {
            // Export only the unmasked state of this in-memory profile.
            // The masked startup policy is verified with Loaded above.
            show(&mut f, w, dark, PAUSED);
            crate::offscreen::review::save_current(&f, &dir, &format!("{theme}-{count}-pause"));
        }
        if count > 0 {
            for (w, h, tag) in [
                (360., 300., "min"),
                (360., 360., "narrow"),
                (410., 360., "icon"),
                (746., 324., "edge"),
                (950., 324., "inline"),
                (1244., 324., "wide"),
            ] {
                show_with_target(&mut f, w, h, Fault::ReadStalled);
                crate::offscreen::review::save_current(&f, &dir, &format!("target-{tag}"));
            }
        }
    }
    let mut f = recovered(1, Recording::Stopped);
    show(&mut f, 360., false, STOPPED);
    crate::offscreen::review::save_current(&f, &dir, "stopped");
}
