//! Icon resolution never selects a different card or changes stored sources.
//! The opt-in gallery loads only standard OS artwork into the shipping UI.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn cards(apps: &[(&str, &str)], target: Option<&str>) -> Fixture {
    let mut f = Fixture::new_library(1312., 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    if target.is_some() {
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
    }
    f.toggle();
    for (id, text) in apps.iter().rev() {
        let before = f.state().count();
        let mut board = f.board.0.lock().unwrap();
        board.generation += 1;
        board.origin = if id.is_empty() {
            Origin::Unknown
        } else {
            Origin::Inferred((*id).into())
        };
        board.data = Payload::plain(*text);
        board.own = false;
        drop(board);
        (f.signal)(NativeEvent::Changed);
        f.wait(|s| s.count() == before + 1 && !s.is_saving());
    }
    let generation = f.board.0.lock().unwrap().generation;
    (f.signal)(NativeEvent::Panel(Invocation {
        generation: Some(generation),
        target: target.map(|app| Target {
            token: 1,
            app: app.into(),
        }),
    }));
    f.ctx.input.pointer = None;
    f.frame();
    f
}

fn wait_icons(f: &mut Fixture, ids: &[&str]) {
    let stop = Instant::now() + Duration::from_secs(5);
    loop {
        f.frame();
        if ids.iter().all(|id| f.shell.panel.app_icons.loaded(id)) {
            break;
        }
        assert!(
            Instant::now() < stop,
            "missing artwork: {:?}",
            ids.iter()
                .filter(|id| !f.shell.panel.app_icons.loaded(id))
                .collect::<Vec<_>>()
        );
        thread::park_timeout(Duration::from_millis(8));
    }
    f.frame();
}

#[test]
fn one_icon_is_shared_between_types_and_the_target_and_does_not_change_the_selection() {
    static READS: AtomicUsize = AtomicUsize::new(0);
    let mut f = cards(
        &[
            ("Example", "https://example.com/guide"),
            ("Example", "正文"),
            ("", "未知来源样本"),
        ],
        Some("Example"),
    );
    let selected = f.state().selected.ready();
    f.shell.panel.app_icons.fixture(|id, size| {
        assert_eq!(id, "Example");
        READS.fetch_add(1, Ordering::SeqCst);
        Some([25, 106, 200, 255].repeat((size * size) as usize))
    });
    wait_icons(&mut f, &["Example"]);
    // A resolved bitmap and the fallback glyph must expose the same
    // position metadata without replacing the visible source text.
    let tree = f.ctx.accessibility();
    for position in ["本屏第 1 张，已选中", "本屏第 2 张", "本屏第 3 张"] {
        assert_eq!(
            tree.nodes
                .iter()
                .filter(|(_, n)| {
                    n.role() == Role::Label
                        && n.label() == Some(position)
                        && n.value() == Some(position)
                        && n.bounds()
                            .is_some_and(|b| b.width() > 0. && b.height() > 0.)
                })
                .count(),
            1,
            "{position}"
        );
    }
    for name in ["Example", "未知"] {
        assert!(tree.nodes.iter().any(|(_, n)| n.role() == Role::Label
            && n.value() == Some(name)
            && n.label().is_none_or(|label| label == name)));
    }
    let image = f.surface.snapshot();
    let pixel = |x: usize, y: usize| image.pixels[y * image.width as usize + x] & 0xff_ffff;
    // Flat portions of the bar and body. No text or antialiasing here.
    assert_eq!(pixel(173, 88), 0x196ac8);
    assert_eq!(pixel(173, 88), pixel(429, 88));
    assert_ne!(pixel(173, 88), pixel(685, 88));
    assert_ne!(pixel(27, 158), 0xffffff);
    assert_eq!(f.state().selected.ready(), selected);
    f.toggle();
    f.toggle();
    f.frame();
    assert!(f.shell.panel.app_icons.loaded("Example"));
    f.click("资料库");
    f.surface = Offscreen::new(1244., 627., 1.).unwrap().with_buffers(3);
    f.frame();
    f.click("查看第 2 条");
    assert_eq!(
        f.state().selected_row().unwrap().inline().unwrap().text,
        "正文"
    );
    assert_eq!(READS.load(Ordering::SeqCst), 1);
    assert_eq!(f.state().stats(), (3, 0, 0));
}

#[test]
#[ignore = "render local system app icons to CLIPLOOM_ICON_REVIEW without opening apps"]
#[cfg(any(target_os = "macos", windows))]
fn system_gallery() {
    let dir =
        std::path::PathBuf::from(std::env::var_os("CLIPLOOM_ICON_REVIEW").expect("new directory"));
    std::fs::create_dir(&dir).unwrap();
    #[cfg(target_os = "macos")]
    let (set, target) = (
        &[
            (
                "com.apple.Safari",
                "https://example.com/guide?id=42&utm_source=newsletter#install",
            ),
            ("com.apple.finder", "项目资料\n设计原稿与交付清单"),
            (
                "com.apple.Notes",
                "出发前的清单\n备份照片和工作文档\n导出常用快捷键\n整理设备安装笔记",
            ),
            (
                "com.apple.Terminal",
                "{\n  \"theme\": \"forest\",\n  \"padding\": 16,\n  \"compact\": true\n}",
            ),
            ("com.apple.TextEdit", "#006D60"),
        ][..],
        "访达",
    );
    #[cfg(windows)]
    let (set, target) = (
        &[
            (
                "notepad.exe",
                "出发前的清单\n备份照片和工作文档\n导出常用快捷键",
            ),
            ("powershell.exe", "git status"),
            ("explorer.exe", "项目资料\n设计原稿与交付清单"),
        ][..],
        "notepad.exe",
    );
    let mut f = cards(set, Some(target));
    f.shell.panel.app_icons.fixture(load_app_icon);
    let ids = set.iter().map(|r| r.0).chain([target]).collect::<Vec<_>>();
    wait_icons(&mut f, &ids);
    super::review::save(&mut f, &dir, "panel");
    f.click("资料库");
    f.surface = Offscreen::new(1244., 627., 1.).unwrap().with_buffers(3);
    f.frame();
    super::review::save(&mut f, &dir, "archive");
    f.click("返回快捷面板");
    f.surface = Offscreen::new(1312., 324., 1.).unwrap().with_buffers(3);
    f.shell.panel.search_mode = true;
    f.frame();
    super::review::save(&mut f, &dir, "dark");
    assert_eq!(f.state().stats().1, 0);
}

#[test]
fn missing_icons_are_cached_and_never_borrow_another_apps_picture() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let mut f = cards(
        &[
            ("missing.exe", "来自未安装应用"),
            ("available.exe", "来自现有应用"),
            ("", "没有来源"),
        ],
        None,
    );
    f.shell.panel.app_icons.fixture(|name, size| {
        CALLS.fetch_add(1, Ordering::SeqCst);
        (name == "available.exe").then(|| [25, 106, 200, 255].repeat((size * size) as usize))
    });
    wait_icons(&mut f, &["available.exe"]);
    let image = f.surface.snapshot();
    let header = |x: usize| image.pixels[88 * image.width as usize + x] & 0xff_ffff;
    assert_eq!(header(173), header(685));
    assert_ne!(header(173), header(429));
    assert!(f.exposed("missing") && f.exposed("未知"));
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    assert_eq!(f.state().stats(), (3, 0, 0));
}
