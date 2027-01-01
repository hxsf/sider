//! Reproducible review frames. Uses only the fixture's synthetic board and
//! CPUI's in-memory PNG encoder, with no access to the desktop clipboard.
use super::{Fixture, InputKey, Recording, Screen, Session};
use cpui::{Bitmap, ClipboardImage};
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

#[test]
#[ignore = "exports synthetic start and example windows to a fresh CLIPLOOM_SETUP_REVIEW directory"]
fn export_setup() {
    let name = std::env::var_os("CLIPLOOM_SETUP_REVIEW").unwrap();
    let root = Path::new(&name);
    std::fs::create_dir(root).unwrap();
    for (tag, w, h) in [
        ("", 1044., 610.),
        ("-reference", 1030., 576.),
        ("-small", 900., 490.),
        ("-tablet", 768., 528.),
        ("-tiny", 360., 330.),
    ] {
        let mut f = Fixture::new_library(w, h);
        save(&mut f, root, &format!("u10{tag}"));
        f.click("试用示例");
        save(&mut f, root, &format!("u14{tag}"));
    }
}
