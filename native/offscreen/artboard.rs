//! Recreate the approved walkthrough as operating states of the shipping UI.
//! Only the operating system, applications and their sample data are fixtures.
use super::review::save;
use super::*;
use std::path::Path;

fn offer(f: &mut Fixture, name: &str, data: Payload) {
    let before = f.state().count();
    let mut board = f.board.0.lock().unwrap();
    board.generation += 1;
    board.origin = Origin::Verified(name.into());
    board.data = data;
    board.own = false;
    drop(board);
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == before + 1 && !s.is_saving());
}

fn shelf(w: f32, h: f32, target: bool) -> Fixture {
    let mut f = Fixture::new_library(w, h);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.shell.session.as_mut().unwrap().set_images(true);
    f.wait(|s| s.primed() && s.images_enabled() && !s.is_saving());
    if target {
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
    }
    f.toggle();
    offer(&mut f, "设计稿", Payload::plain("#006D60"));
    f.toggle();
    let id = f.state().selected.entry().unwrap();
    f.shell
        .session
        .as_mut()
        .unwrap()
        .set_entry_group(id, Some("工作".into()));
    f.wait(|s| s.saved_count() == 1 && !s.is_saving());
    f.toggle();
    offer(
        &mut f,
        "VS Code",
        Payload::plain("{\n  \"theme\": \"forest\",\n  \"padding\": 16,\n  \"compact\": true\n}"),
    );
    offer(
        &mut f,
        "备忘录",
        Payload::plain("出发前的清单\n备份照片和工作文档\n导出常用快捷键\n整理设备安装笔记"),
    );
    offer(&mut f, "截图", super::pictures::landscape(440, 216));
    offer(
        &mut f,
        "Chrome",
        Payload::plain("https://example.com/guide?id=42&utm_source=newsletter#install"),
    );
    let generation = f.board.0.lock().unwrap().generation;
    (f.signal)(NativeEvent::Panel(Invocation {
        generation: Some(generation),
        target: target.then(|| Target {
            token: 5,
            app: "Obsidian".into(),
        }),
    }));
    f.frame();
    if w >= 640. {
        let end = Instant::now() + Duration::from_secs(4);
        while !f.ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.role() == Role::Image && n.label().is_some_and(|t| t.contains("静态图片"))
        }) {
            assert!(Instant::now() < end, "image missing");
            thread::park_timeout(Duration::from_millis(5));
            f.frame();
        }
    }
    assert_eq!(f.state().stats(), (5, 0, 0));
    f
}

#[test]
#[ignore = "render at the 0.2 design's actual window sizes to CLIPLOOM_ARTBOARD_REVIEW"]
fn render_ux() {
    let dest = std::env::var_os("CLIPLOOM_ARTBOARD_REVIEW").unwrap();
    let d = Path::new(&dest);
    std::fs::create_dir(d).unwrap();
    for (name, w, h) in [
        ("u01", 1312., 324.),
        ("wide", 1888., 324.),
        ("medium", 1100., 324.),
        ("small", 768., 324.),
        ("tiny", 360., 360.),
    ] {
        let mut f = shelf(w, h, true);
        save(&mut f, d, name);
    }
    for (name, w, h) in [
        ("u10", 1044., 610.),
        ("compact-start", 768., 528.),
        ("narrow-start", 360., 330.),
    ] {
        let mut f = Fixture::new_library(w, h);
        save(&mut f, d, name);
    }
    let mut f = shelf(1112., 598., false);
    f.click("偏好设置");
    save(&mut f, d, "u20");
    f.click("录制面板快捷键");
    save(&mut f, d, "record");
}

#[test]
fn wide_actions_bind_to_the_shown_card_and_can_be_cancelled() {
    let mut f = shelf(1312., 324., false);
    let original = f.state().selected.ready().unwrap();
    f.click("更多操作");
    let delete = f.control(Role::MenuItem, "删除此条");
    f.press(delete);
    let other = f.state().matching()[2];
    f.shell.session.as_mut().unwrap().select(other);
    f.release();
    f.frame();
    assert!(!f.action(delete, Action::Click) && !f.exposed("确认删除"));
    assert_ne!(f.state().selected.ready(), Some(original));
    f.click("更多操作");
    f.press(f.control(Role::MenuItem, "设置分组"));
    f.release();
    f.control(Role::TextInput, "分组名称");
    f.key(InputKey::Escape);
    f.click("更多操作");
    f.press(f.control(Role::MenuItem, "手动录入"));
    f.release();
    assert!(f.state().editing_copy());
    f.key(InputKey::Escape);
    assert!(!f.state().editing_copy() && f.state().visible);
    assert_eq!(f.state().stats(), (5, 0, 0));
}

#[test]
fn library_sections_keep_workflows_separate_and_settings_return_to_the_same_session() {
    let mut f = Fixture::new_library(1244., 627.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.click("资料库");
    f.click("工作流");
    f.click("新建工作流");
    let stale = f.button("模拟运行");
    f.click("保存草稿");
    f.wait(|s| !s.updating_rules() && !s.is_saving() && s.rules().entries.len() == 1);
    f.frame();
    f.button("编辑草稿 · 我的工作流");
    f.click("规则与流程");
    assert!(!f.exposed("编辑草稿 · 我的工作流"));
    f.click("新建规则");
    f.click("保存草稿");
    f.wait(|s| !s.updating_rules() && !s.is_saving() && s.rules().entries.len() == 2);
    f.frame();
    assert!(!f.exposed("编辑草稿 · 我的工作流"));
    f.click("工作流");
    f.button("编辑草稿 · 我的工作流");
    f.click("管理模板");
    f.button("新建模板");
    assert!(!f.action(stale, Action::Click));
    f.click("我的收藏");
    assert!(f.state().favorites_only() && f.state().in_archive());
    f.click("偏好设置");
    f.button("录制面板快捷键");
    f.click("全部设置");
    f.click("快捷键与粘贴");
    f.click("完成");
    assert_eq!(f.state().screen, Screen::Cards);
    assert!(
        f.state()
            .rules()
            .entries
            .iter()
            .all(|r| r.active.is_none() && !r.enabled && r.draft.is_some())
    );
    assert_eq!(f.state().stats(), (0, 0, 0));
}

#[test]
fn u01_keeps_the_control_groups_and_five_card_columns_at_the_design_size() {
    // Cliploom-UX.pdf p. 1. The panel is at (64, 492) on a 1440×1000
    // artboard. Compare local logical coordinates, allowing font differences.
    let mut f = shelf(1312., 324., true);
    f.ctx.input.pointer = None;
    f.frame();
    let tree = f.ctx.accessibility();
    for (label, x, y, w, h) in [
        // AccessKit exposes the editable area within the 297pt field. The
        // leading magnifier and the trailing inset are outside this node.
        ("搜索文字或来源", 54., 15., 254., 37.),
        ("历史", 346., 15., 74., 37.),
        ("资料库", 1054., 14., 103., 37.),
        ("偏好设置", 1169., 14., 122., 37.),
        ("预览  Space", 628., 278., 117., 36.),
        ("动作", 763., 278., 117., 36.),
        ("复制纯文本", 896., 278., 117., 36.),
        ("以纯文本粘贴到 Obsidian", 1027., 278., 261., 36.),
    ] {
        let role = if label == "搜索文字或来源" {
            Role::TextInput
        } else {
            Role::Button
        };
        let id = f.control(role, label);
        let r = tree
            .nodes
            .iter()
            .find(|(key, _)| *key == id)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert!(
            (r.x0 - x).abs() <= 8.
                && (r.y0 - y).abs() <= 4.
                && (r.width() - w).abs() <= 4.
                && (r.height() - h).abs() <= 4.,
            "{label} drifted from U01: {r:?}"
        );
    }
    // Sample only flat fills, away from typography and antialiased edges.
    let image = f.surface.snapshot();
    let pixel = |x: usize, y: usize| image.pixels[y * image.width as usize + x] & 0xff_ffff;
    for col in 0..5 {
        let x = 21 + 256 * col;
        assert_eq!(pixel(x + 5, 161), 0xffffff, "card {}", col + 1);
        assert_eq!(pixel(x + 250, 161), 0xf5f8f5, "gap after card {}", col + 1);
    }
    assert_eq!(pixel(25, 33), 0xffffff);
    assert_eq!(pixel(312, 33), 0xffffff);
    assert_eq!(pixel(362, 33), 0x153c38);
    assert_eq!(pixel(1070, 296), 0x006d60);
    assert_eq!(f.state().stats(), (5, 0, 0));
}
