//! Recreate the approved walkthrough as operating states of the shipping UI.
//! Only the operating system, applications and their sample data are fixtures.
use super::review::save;
use super::*;
use std::path::Path;
mod bypass;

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
    shelf_state(w, h, target, false)
}

fn shelf_state(w: f32, h: f32, target: bool, rule: bool) -> Fixture {
    let mut f = Fixture::new_library(w, h);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.shell.session.as_mut().unwrap().set_images(true);
    f.wait(|s| s.primed() && s.images_enabled() && !s.is_saving());
    if target {
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
    }
    if rule {
        let s = f.shell.session.as_mut().unwrap();
        s.show_settings();
        use cliploom::rules::{Hook, Sample, Spec, book::Change};
        let spec = Spec {
            name: "Chrome 至 Obsidian 净化链接".into(),
            hook: Hook::Paste,
            stop: true,
            ..Spec::default()
        };
        s.change_rule(Change::Draft { id: None, spec }).unwrap();
        f.wait(|s| !s.updating_rules() && !s.is_saving());
        let request = f
            .shell
            .session
            .as_mut()
            .unwrap()
            .simulate_rule(
                Change::Publish(1),
                &Sample {
                    text: ORIGINAL.into(),
                    source: "Chrome".into(),
                    target: "Obsidian".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        f.wait(|s| s.simulation().is_some_and(|r| r.positive));
        f.shell
            .session
            .as_mut()
            .unwrap()
            .publish_rule(request)
            .unwrap();
        f.wait(|s| !s.updating_rules() && !s.is_saving() && s.primed());
    }
    f.toggle();
    offer(&mut f, "设计稿", Payload::plain("#006D60"));
    f.toggle();
    let id = f.state().selected.entry().unwrap();
    f.shell.session.as_mut().unwrap().toggle_favorite(id);
    f.wait(|s| s.saved_count() == 1 && !s.is_saving());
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
    offer(&mut f, "Chrome", Payload::plain(ORIGINAL));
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

const ORIGINAL: &str = "https://example.com/guide?id=42&utm_source=newsletter#install";
const CLEAN: &str = "https://example.com/guide?id=42#install";

pub(super) fn review(w: f32, h: f32, scale: f32) -> Fixture {
    let mut f = shelf_state(w, 324., true, true);
    f.click("预览粘贴规则");
    f.surface = Offscreen::new_transparent(w, h, scale)
        .unwrap()
        .with_buffers(3);
    f.ctx.input.pointer = None;
    f.wait(|s| s.output_text() == Some(CLEAN));
    f.frame();
    f.button("查看规则");
    assert!(f.exposed("将移除 1 个跟踪参数"));
    f
}

fn skip(f: &mut Fixture) {
    f.ctx
        .input
        .push_shortcut(Shortcut::new(InputKey::Enter).shift());
    f.frame();
}

#[test]
fn the_review_strip_never_writes_on_bypass_or_reuses_a_submission_between_states() {
    let mut f = review(1312., 519., 1.);
    let processed = f.button("复制结果");
    let before = f.state().selected.ready();
    let request = f.state().preview().unwrap().request;
    skip(&mut f);
    assert_eq!(f.state().output_text(), Some(ORIGINAL));
    let p = f.state().preview().unwrap();
    assert_eq!(p.bypassed_steps(), Some(1));
    assert!(p.request > request && p.matched.is_empty() && p.matched_pins.is_empty());
    let skipped = p.request;
    assert!(f.exposed("本次跳过 1 步") && f.exposed("本次使用原文"));
    assert!(f.exposed("可确认复制或粘贴") && f.exposed("恢复后可调整步骤"));
    assert_ne!(f.state().selected.ready(), before);
    assert!(!f.action(processed, Action::Click));
    let old = f.button("复制纯文本");
    f.click("恢复处理");
    f.wait(|s| s.output_text() == Some(CLEAN));
    let restored = f.state().preview().unwrap();
    assert!(!f.exposed("恢复后可调整步骤"));
    assert!(restored.request > skipped && restored.bypassed_steps().is_none());
    assert!(!f.action(old, Action::Click));
    assert_eq!(f.state().stats(), (5, 0, 0));
    f.click("复制结果");
    f.wait(|s| !s.visible && s.verified_writes() == 1);
    assert_eq!(f.state().sent_count, 0);
    assert_eq!(f.board.0.lock().unwrap().data.text, CLEAN);
}

#[test]
fn bypass_keeps_a_restore_action_when_opening_the_action_list() {
    let mut f = review(1312., 519., 1.);
    f.surface = Offscreen::new_transparent(1000., 506., 1.)
        .unwrap()
        .with_buffers(3);
    f.frame();
    f.click("跳过处理");
    assert!(f.exposed("恢复后可调整步骤"));
    f.click("动作");
    f.frame();
    assert!(f.exposed("恢复后可继续添加动作"));
    assert_eq!(f.state().output_text(), Some(ORIGINAL));
    f.click("恢复处理");
    f.wait(|s| s.output_text() == Some(CLEAN));
    assert_eq!(f.state().stats(), (5, 0, 0));
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn bypass_is_local_to_one_card_and_details_expire_the_target() {
    let mut f = review(1312., 519., 1.);
    f.click("跳过处理");
    assert_eq!(f.state().output_text(), Some(ORIGINAL));
    f.key(InputKey::Right);
    assert_eq!(f.state().screen, Screen::Cards);
    assert!(f.state().preview().is_none());
    f.key(InputKey::Left);
    f.click("预览粘贴规则");
    f.wait(|s| s.output_text() == Some(CLEAN));
    let stale = f.button("复制结果");
    f.click("查看规则");
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(f.state().preview().is_none() && !f.state().target_available());
    assert!(!f.action(stale, Action::Click));
    assert_eq!(f.state().stats(), (5, 0, 0));
}

#[test]
#[cfg(target_os = "macos")]
fn transparent_rule_strip_does_not_shift_the_shelf_or_leave_a_square_backdrop() {
    for scale in [1., 2.] {
        let mut f = review(1312., 519., scale);
        for skip in [false, true] {
            if skip {
                f.click("跳过处理");
            }
            f.frame();
            let image = f.surface.snapshot();
            let unit = scale as usize;
            let alpha =
                |x: usize, y: usize| image.pixels[unit * (y * image.width as usize + x)] >> 24;
            assert_eq!(
                [
                    alpha(24, 80),
                    alpha(1294, 80),
                    alpha(753, 186),
                    alpha(1, 196)
                ],
                [0; 4]
            );
            assert_eq!([alpha(710, 80), alpha(511, 318)], [255; 2]);
            let id = f.button("资料库");
            let tree = f.ctx.accessibility();
            let rect = tree
                .nodes
                .iter()
                .find(|(key, _)| *key == id)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            assert!((rect.y0 - 209.).abs() < 4., "toolbar drifted: {rect:?}");
        }
    }
}

#[test]
#[ignore = "export the two active rule shelf states"]
fn export_rule_shelf() {
    let dest = std::env::var_os("CLIPLOOM_PASTE_STRIP").unwrap();
    let d = Path::new(&dest);
    std::fs::create_dir(d).unwrap();
    let mut f = review(1312., 519., 1.);
    for (name, bypass) in [("u11", false), ("u24", true)] {
        if bypass {
            f.click("跳过处理");
        }
        f.ctx.input.pointer = None;
        f.frame();
        let image = f.surface.snapshot();
        let rgba: Vec<u8> = image
            .pixels
            .iter()
            .flat_map(|px| {
                let [a, r, g, b] = px.to_be_bytes();
                let channel = |v: u8| {
                    if a == 0 {
                        0
                    } else {
                        ((v as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8
                    }
                };
                [channel(r), channel(g), channel(b), a]
            })
            .collect();
        let bitmap = cpui::Bitmap::from_rgba(image.width, image.height, rgba).unwrap();
        let png = cpui::ClipboardImage::from_bitmap(&bitmap).unwrap();
        std::fs::write(d.join(format!("{name}.png")), png.png()).unwrap();
    }
}

#[test]
fn a_focused_rule_button_cannot_turn_enter_into_paste_and_search_retires_its_output() {
    let mut f = review(1312., 519., 1.);
    let old = f.button("复制结果");
    assert!(f.action(f.button("跳过处理"), Action::Focus));
    f.frame();
    f.key(InputKey::Enter);
    f.frame();
    assert_eq!(f.state().output_text(), Some(ORIGINAL));
    assert!(!f.action(old, Action::Click));
    assert!(!f.state().busy());
    assert!(f.action(f.button("恢复处理"), Action::Focus));
    f.frame();
    f.key(InputKey::Space);
    f.wait(|s| s.output_text() == Some(CLEAN));
    f.ctx.input.text.push_str("清单");
    f.frame();
    f.wait(|s| !s.searching() && s.matching().len() == 1);
    assert_eq!(f.state().screen, Screen::Cards);
    assert!(f.state().preview().is_none() && f.state().selected.entry().is_none());
    assert_eq!(f.state().stats(), (5, 0, 0));
}

#[test]
fn opening_the_action_editor_from_the_shelf_preserves_the_verified_rule_input() {
    let mut f = review(1312., 519., 1.);
    let active = f.state().selected.ready();
    let stale = f.button("跳过处理");
    f.ctx.input.push_shortcut(Shortcut::command('k'));
    f.frame();
    f.button("套用 Markdown 链接模板");
    assert_eq!(f.state().selected.ready(), active);
    assert!(!f.action(stale, Action::Click));
    assert_eq!(f.state().output_text(), Some(CLEAN));
    assert_eq!(f.state().stats(), (5, 0, 0));
}

#[test]
fn search_from_a_rule_preview_preserves_focus_and_enter_only_selects() {
    for method in ["typing", "shortcut", "click"] {
        let mut f = review(1312., 519., 1.);
        let first = f.button("复制结果");
        let field = |f: &Fixture| f.control(Role::TextInput, "搜索文字或来源");
        match method {
            "shortcut" => {
                f.ctx.input.push_shortcut(Shortcut::command('f'));
                f.frame();
            }
            "click" => {
                f.press(field(&f));
                f.release();
            }
            _ => (),
        }
        f.ctx.input.text.push_str("VS");
        f.frame();
        f.wait(|s| !s.searching() && s.matching().len() == 1);
        assert_eq!(f.state().screen, Screen::Cards);
        assert!(!f.action(first, Action::Click));
        assert_eq!(
            f.ctx.accessibility().focus,
            field(&f),
            "{method} lost search after VS"
        );
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Cards);
        f.ctx.input.text.push_str("Code");
        f.frame();
        f.wait(|s| !s.searching());
        assert_eq!(f.state().query, "VS Code");
        assert_eq!(f.state().matching().len(), 1);
        assert!(f.state().selected.ready().is_none());
        f.key(InputKey::Enter);
        assert_eq!(f.state().selected.entry(), Some(f.state().matching()[0]));
        assert_eq!(f.state().screen, Screen::Cards);
        assert_eq!(f.state().stats(), (5, 0, 0));
    }
}
