//! Reproducible review frames. Uses only the fixture's synthetic board and
//! CPUI's in-memory PNG encoder, with no access to the desktop clipboard.
use super::{
    Action, Binding, Fixture, InputKey, Key, NativeEvent, Recording, Role, Screen, Session,
};
use cliploom::rules::{Spec, book::Change};
use cpui::{Bitmap, ClipboardImage};
use std::fmt::Write;
use std::path::Path;

pub(super) fn save(f: &mut Fixture, dir: &Path, name: &str) {
    f.ctx.input.pointer = None;
    f.frame();
    save_current(f, dir, name);
}

// Capture an already rendered pass, without pumping the detail reader.
pub(super) fn save_current(f: &Fixture, dir: &Path, name: &str) {
    let image = f.surface.snapshot();
    let pixels: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|pixel| {
            let [_, r, g, b] = pixel.to_be_bytes();
            [r, g, b, 255]
        })
        .collect();
    let bitmap = Bitmap::from_rgba(image.width, image.height, pixels).unwrap();
    let png = ClipboardImage::from_bitmap(&bitmap).unwrap();
    std::fs::write(dir.join(format!("{name}.png")), png.png()).unwrap();
}

#[test]
#[ignore = "exports synthetic PNGs to a new CLIPLOOM_M0_REVIEW directory"]
fn export_ui() {
    let root = std::env::var_os("CLIPLOOM_M0_REVIEW").expect("set a fresh review directory");
    let dir = Path::new(&root);
    std::fs::create_dir(dir).expect("a new directory with an existing parent is required");

    for (name, w, h) in [
        ("wide", 1000., 460.),
        ("compact", 768., 460.),
        ("narrow", 360., 300.),
    ] {
        let mut f = Fixture::new(w, h);
        save(&mut f, dir, &format!("{name}-start"));
        f.click("试用示例");
        save(&mut f, dir, &format!("{name}-example"));
        f.click("返回设置");
        assert_eq!(f.state().screen, Screen::Start);
        assert_eq!(f.state().recording, Recording::Off);
        assert_eq!(f.state().stats(), (0, 0, 0));
    }
    for (name, w, h) in [
        ("wide", 1280., 324.),
        ("compact", 768., 324.),
        ("narrow", 360., 360.),
    ] {
        let mut f = Fixture::new(w, h);
        f.click("开启本次记录");
        f.wait(Session::primed);
        f.toggle();
        for text in [
            "#006D60",
            "{\n  \"theme\": \"forest\",\n  \"padding\": 16\n}",
            "出发前的清单\n备份照片和工作文档\n导出常用快捷键",
            "项目交接要点\n整理工单、材料与交付记录。",
            "https://example.com/guide?id=42#install",
        ] {
            f.publish(text);
        }
        f.toggle();
        f.key(InputKey::Right);
        save(&mut f, dir, &format!("{name}-cards"));
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Preview);
        save(&mut f, dir, &format!("{name}-preview"));
        f.click("复制纯文本");
        f.wait(|s| !s.visible && !s.busy());
        assert_eq!(f.state().verified_writes(), 1);
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
fn setup_and_example_keep_both_history_choices_and_demo_isolation() {
    for (w, h) in [(1044., 610.), (900., 490.), (768., 528.), (360., 330.)] {
        let mut f = Fixture::new_library(w, h);
        f.button("偏好设置");
        f.button("退出 Cliploom");
        f.button("开启本次记录");
        f.button("在本机保留历史");
        f.click("录制面板快捷键");
        assert!(f.state().recording_key().is_some());
        f.key(InputKey::Escape);
        let key = f.state().panel_key;
        f.assert_window(1044., 610.);
        f.click("试用示例");
        f.assert_window(1030., 576.);
        assert!(f.exposed("示例输入") && f.exposed("示例结果"));
        assert!(f.exposed("utm_source=newsletter") && f.exposed("id=42#install"));
        f.click("返回设置");
        f.assert_window(1044., 610.);
        assert_eq!(f.state().screen, Screen::Start);
        assert_eq!(f.state().panel_key, key);
        assert_eq!(f.state().recording, Recording::Off);
        assert_eq!(f.state().stats(), (0, 0, 0));
        f.click("试用示例");
        f.click("查看示例卡片");
        assert!(f.state().demo && f.exposed("模拟复制"));
        f.key(InputKey::Escape);
        assert_eq!(f.state().stats(), (0, 0, 0));
        f.click("在本机保留历史");
        f.wait(|s| s.is_saved() && s.primed());
        assert_eq!(f.state().count(), 0);
    }
}

fn lock_temporary_rules(f: &mut Fixture) {
    f.wait(Session::primed);
    f.publish("temporary event");
    let s = f.shell.session.as_mut().unwrap();
    s.show_settings();
    s.change_rule(Change::Draft {
        id: None,
        spec: Spec::default(),
    })
    .unwrap();
    assert!(!s.rules().entries.is_empty());
    (f.signal)(NativeEvent::Lock);
    f.frame();
    assert!(!f.state().visible);
    (f.signal)(NativeEvent::Unlock);
    f.frame();
    f.toggle();
    assert_eq!(f.state().screen, Screen::Start);
    assert_eq!(f.state().count(), 0);
    assert_eq!(f.state().recording, Recording::Off);
    assert!(f.state().temporary_rules_ended() && f.state().rules().entries.is_empty());
}

// Stable names for review scripts. Exercise both sides of the changes in
// root padding, privacy note, shortcut layout, label width and desktop page.
const SETUP_SIZES: &[(&str, f32, f32)] = &[
    ("-min", 360., 300.),
    ("-tiny", 360., 330.),
    ("-pre-edge", 360., 351.),
    ("-edge", 360., 352.),
    ("-pre-portrait", 360., 369.),
    ("-portrait", 360., 370.),
    ("-tight", 360., 389.),
    ("-normal", 360., 390.),
    ("-pre-buttons", 484., 300.),
    ("-buttons", 485., 300.),
    ("-pre-split", 639., 300.),
    ("-split", 640., 300.),
    ("-split-pad", 640., 352.),
    ("-pre-caps", 640., 419.),
    ("-caps", 640., 420.),
    ("-pre-type", 749., 300.),
    ("-type", 750., 300.),
    ("-short", 768., 324.),
    ("-tablet", 768., 528.),
    ("-pre-inset", 849., 352.),
    ("-inset", 850., 352.),
    ("-pre-wide", 899., 490.),
    ("-wide-short", 900., 300.),
    ("-pre-small", 900., 489.),
    ("-small", 900., 490.),
    ("-reference", 1030., 576.),
    ("", 1044., 610.),
];

#[derive(Default)]
struct SetupReport {
    csv: String,
    issues: Vec<String>,
}

impl SetupReport {
    // Only synthetic frame IDs, control IDs and coordinates are exported.
    // Report every failure together so a single run can compare platforms.
    fn check(&mut self, f: &Fixture, name: &str, ended: bool) {
        let frame = f.surface.snapshot();
        let (w, h) = (frame.width as f64, frame.height as f64);
        let tree = f.ctx.accessibility();
        let mut record = |id: &str, role: Role, expected: &str, left: f64, top: f64| {
            let button = role == Role::Button;
            let bounds = tree
                .nodes
                .iter()
                .find(|(_, n)| {
                    n.role() == role
                        && if button {
                            n.label() == Some(expected) && !n.is_disabled()
                        } else {
                            n.value()
                                .or_else(|| n.label())
                                .is_some_and(|value| value.contains(expected))
                        }
                })
                .and_then(|(_, n)| n.bounds());
            let Some(b) = bounds else {
                writeln!(self.csv, "{name},{w},{h},{id},,,,,missing").unwrap();
                self.issues.push(format!("{name} ({w}×{h}) missing {id}"));
                return (left, top);
            };
            let pass = b.x0 >= left
                && b.x1 <= w
                && b.y0 >= top
                && if button {
                    b.height() >= 32. && b.width() >= 32. && b.y1 <= h - 6.
                } else {
                    b.height() >= 12. && b.y1 < h
                };
            writeln!(
                self.csv,
                "{name},{w},{h},{id},{},{},{},{},{}",
                b.x0,
                b.y0,
                b.x1,
                b.y1,
                if pass { "ok" } else { "fail" }
            )
            .unwrap();
            if !pass {
                self.issues
                    .push(format!("{name} ({w}×{h}) {id} {b:?} after {left},{top}"));
            }
            (b.x1, b.y1)
        };
        let full = w >= 900. && h >= 490.;
        let (_, mut bottom) = record(
            "title",
            Role::Label,
            if ended {
                "记录已关闭"
            } else {
                "从下一次复制开始记录"
            },
            0.,
            0.,
        );
        for (id, text) in [
            (
                "reason",
                if ended {
                    "已清除临时规则"
                } else {
                    "开启前"
                },
            ),
            ("session", "锁屏或退出清空"),
            ("local", "64 MiB"),
            ("resume", "继续记录或保持暂停"),
            ("privacy", "已排除"),
            ("paste", "原生粘贴键"),
        ] {
            if full && id == "resume" {
                continue;
            }
            bottom = record(id, Role::Label, text, 0., bottom).1;
        }
        if full {
            bottom = record("resume", Role::Label, "继续记录或保持暂停", 0., bottom).1;
        }
        let (_, key_end) = record(
            "record",
            Role::Button,
            "录制面板快捷键",
            0.,
            if w < 640. { bottom } else { 0. },
        );
        let mut left = 0.;
        for (id, button) in [
            ("later", "暂不开启"),
            ("example", "试用示例"),
            ("memory", "开启本次记录"),
            ("library", "在本机保留历史"),
        ] {
            left = record(id, Role::Button, button, left, bottom.max(key_end)).0;
        }
    }

    fn verify(self) {
        assert!(self.issues.is_empty(), "{}", self.issues.join("\n"));
    }

    fn shortcuts(&mut self, root: Option<&Path>) {
        for (name, w, h, key) in [
            ("u10-unbound", 360., 300., None),
            (
                "u10-chord",
                360.,
                300.,
                Some(Key::CTRL | Key::ALT | Key::SHIFT),
            ),
            ("u10-chord-caps", 640., 420., Some(Key::CTRL | Key::SHIFT)),
            (
                "u10-chord-wide",
                900.,
                352.,
                Some(Key::CTRL | Key::ALT | Key::SHIFT),
            ),
        ] {
            let mut f = Fixture::new_library(w, h);
            let key = key.map(|mods| Key::new(mods, ' ').unwrap());
            f.shell
                .session
                .as_mut()
                .unwrap()
                .set_binding(Binding::Panel, key)
                .unwrap();
            f.wait(|s| !s.is_saving());
            assert_eq!(f.state().panel_key, key);
            self.check(&f, name, false);
            if let Some(root) = root {
                save(&mut f, root, name);
            } else {
                f.click("录制面板快捷键");
                assert_eq!(f.state().recording_key(), Some(Binding::Panel));
                f.key(InputKey::Escape);
                assert_eq!(f.state().panel_key, key);
            }
            assert_eq!(f.state().stats(), (0, 0, 0));
        }
    }
}

#[test]
fn setup_explains_retention_and_why_temporary_recording_stopped() {
    let mut report = SetupReport::default();
    for &(tag, w, h) in SETUP_SIZES {
        let mut f = Fixture::new_library(w, h);
        assert!(!f.exposed("已清除临时规则"));
        report.check(&f, &format!("u10{tag}"), false);
        f.click("开启本次记录");
        lock_temporary_rules(&mut f);
        report.check(&f, &format!("u10-ended{tag}"), true);
        let before = f.state().stats();
        f.click("开启本次记录");
        f.wait(Session::primed);
        assert!(!f.state().temporary_rules_ended());
        assert_eq!(f.state().count(), 0);
        assert_eq!(f.state().stats(), before);
    }
    report.shortcuts(None);
    report.verify();
}

#[test]
#[ignore = "exports synthetic start and example windows to a fresh CLIPLOOM_SETUP_REVIEW directory"]
fn export_setup() {
    let name = std::env::var_os("CLIPLOOM_SETUP_REVIEW").unwrap();
    let root = Path::new(&name);
    std::fs::create_dir(root).unwrap();
    let mut report = SetupReport {
        csv: "frame,width,height,control,x0,y0,x1,y1,status\n".into(),
        ..Default::default()
    };
    for &(tag, w, h) in SETUP_SIZES {
        let mut f = Fixture::new_library(w, h);
        let name = format!("u10{tag}");
        save(&mut f, root, &name);
        report.check(&f, &name, false);
        // Export via accessible activation even if the bounds check has
        // found a clipped pointer target. The normal test clicks by location.
        for button in ["试用示例", "返回设置", "开启本次记录"] {
            assert!(f.action(f.button(button), Action::Click));
            f.frame();
            if button == "试用示例" {
                assert_eq!(f.state().screen, Screen::Demo);
                save(&mut f, root, &format!("u14{tag}"));
            }
        }
        lock_temporary_rules(&mut f);
        let name = format!("u10-ended{tag}");
        save(&mut f, root, &name);
        report.check(&f, &name, true);
    }
    report.shortcuts(Some(root));
    std::fs::write(root.join("setup-bounds.csv"), &report.csv).unwrap();
    report.verify();
}
