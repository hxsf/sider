//! F36. Traverse the same Panel and coordinator as the app. All content,
//! windows, input and the local database here are synthetic.
use super::*;

const RECORDS: [&str; 11] = [
    "项目 · 整理发布说明",
    "项目 · 清点设备",
    "项目 · 交付检查",
    "项目 · 备份资料",
    "项目 · 更新里程碑",
    "https://example.com/guide?id=42#install",
    "#006D60",
    r#"{"theme":"forest","padding":16}"#,
    "周五行程\n下午三点从车站出发，周日返程。",
    "阅读摘录\n整理收藏夹里的参考资料。",
    "项目会议记录\n\n本周完成\n· 整理安装说明\n· 校对帮助文档\n· 确认下一轮试用时间\n\n下周计划\n邀请同事试用并收集反馈。",
];

fn started(w: f32, h: f32, local: bool) -> Fixture {
    let mut f = if local {
        Fixture::new_library(w, h)
    } else {
        Fixture::new(w, h)
    };
    f.click(if local {
        "在本机保留历史"
    } else {
        "开启本次记录"
    });
    f.wait(|s| s.primed() && !s.is_saving());
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    f
}

fn offer(f: &mut Fixture, data: Payload) {
    let count = f.state().count();
    let mut b = f.board.0.lock().unwrap();
    b.generation += 1;
    b.own = false;
    b.data = data;
    drop(b);
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == count + 1 && !s.is_saving());
}

fn enter(f: &mut Fixture) {
    f.toggle();
    assert!(f.state().target_available());
    let old = f.button("复制纯文本");
    f.click("资料库");
    assert!(f.state().in_archive() && f.state().target_name().is_none());
    assert!(!f.action(old, Action::Click));
    assert!(!f.exposed("粘贴到") && !f.exposed("预览粘贴规则"));
}

fn ready(w: f32, h: f32) -> Fixture {
    let mut f = started(w, h, true);
    for text in RECORDS {
        offer(&mut f, Payload::plain(text));
    }
    enter(&mut f);
    f
}

fn input(f: &mut Fixture, name: &str, value: &str) {
    f.press(f.control(Role::TextInput, name));
    f.release();
    f.ctx.input.text.push_str(value);
    f.frame();
}

fn search(f: &mut Fixture, q: &str) {
    input(f, "搜索文字或来源", q);
    f.wait(|s| !s.searching());
    assert_eq!(f.state().query, q);
}

fn visible_rows(f: &Fixture) -> Vec<usize> {
    f.ctx
        .accessibility()
        .nodes
        .iter()
        .filter_map(|(_, n)| {
            n.label()?
                .strip_prefix("查看第 ")?
                .strip_suffix(" 条")?
                .parse()
                .ok()
        })
        .collect()
}

#[test]
fn only_one_page_is_drawn_at_the_full_history_limit() {
    use cliploom::model::PERSISTENT_LIMIT;
    let mut f = started(1160., 760., true);
    for i in 0..PERSISTENT_LIMIT {
        offer(&mut f, Payload::plain(format!("记录 {i:04}")));
    }
    enter(&mut f);
    assert_eq!(f.state().matching().len(), PERSISTENT_LIMIT);
    let visible = visible_rows(&f);
    assert!(visible.len() <= 12 && visible.first() == Some(&1));
    assert!(!f.exposed("记录 0000"));
    let last = *f.state().matching().last().unwrap();
    f.shell.session.as_mut().unwrap().select(last);
    f.frame();
    let visible = visible_rows(&f);
    assert!(visible.len() <= 12 && visible.last() == Some(&PERSISTENT_LIMIT));
    assert!(f.exposed("记录 0000"));
    f.click("上一页");
    assert!(!f.exposed("记录 0000"));
    assert_eq!(f.state().stats(), (PERSISTENT_LIMIT, 0, 0));
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn clicking_the_row_body_then_choosing_rich_text_returns_to_the_open_archive() {
    let mut f = started(768., 525., true);
    let data = Payload {
        text: "原始会议记录".into(),
        html: Some("<p><strong>原始会议记录</strong></p>".into()),
        image: None,
    };
    offer(&mut f, data.clone());
    offer(&mut f, Payload::plain("other"));
    enter(&mut f);
    let title = f
        .ctx
        .accessibility()
        .nodes
        .into_iter()
        .find(|(_, node)| {
            node.label() == Some("原始会议记录") || node.value() == Some("原始会议记录")
        })
        .expect("missing record title")
        .0;
    f.press(title);
    f.release();
    assert!(
        f.state()
            .selected_row()
            .is_some_and(|row| row.data == Arc::new(data.clone()))
    );
    f.click("预览记录");
    f.click("保留格式");
    assert!(f.state().in_archive() && f.state().rich_output());
    assert!(f.state().target_name().is_none() && !f.exposed("粘贴到"));
    f.board.0.lock().unwrap().expected_representation = Some(data.clone());
    f.click("复制富文本");
    f.wait(|s| !s.busy() && s.verified_writes() == 1);
    assert!(f.state().visible && f.state().in_archive());
    assert!(f.board.0.lock().unwrap().data == data);
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn long_groups_and_long_single_lines_do_not_displace_the_detail_actions() {
    let mut f = started(1160., 760., true);
    let long = format!("https://example.com/{}", "path".repeat(5_000));
    offer(&mut f, Payload::plain(long.clone()));
    enter(&mut f);
    let group = "旅行".repeat(32);
    let id = f.state().selected.entry().unwrap();
    f.shell
        .session
        .as_mut()
        .unwrap()
        .set_entry_group(id, Some(group.clone()));
    f.wait(|s| !s.is_saving() && s.saved_count() == 1);
    f.click(&format!("筛选分组 · {group}"));
    f.click("查看第 1 条");
    f.frame();
    assert!(f.exposed("仅显示前 16 KiB"));
    f.click("复制纯文本");
    f.wait(|s| !s.busy() && s.verified_writes() == 1);
    assert!(f.board.0.lock().unwrap().data.text == long);
    assert!(f.state().visible && f.state().in_archive());
}

#[test]
fn browse_only_entry_discards_the_old_target_and_copy_keeps_the_window_open() {
    for (w, h) in [(1160., 760.), (960., 560.), (768., 525.), (360., 360.)] {
        let mut f = ready(w, h);
        let rows = visible_rows(&f);
        assert!(!rows.is_empty() && rows.len() < RECORDS.len());
        f.key(InputKey::Enter);
        assert!(!f.state().busy() && f.state().stats().1 == 0);
        f.click("查看第 1 条");
        assert!(f.exposed("项目会议记录") && f.exposed("历史副本"));
        let old = f.button("复制纯文本");
        f.click("复制纯文本");
        f.wait(|s| !s.busy() && s.verified_writes() == 1);
        assert!(f.state().visible && f.state().in_archive() && f.state().target_name().is_none());
        assert!(
            f.board.0.lock().unwrap().data == Payload::plain(RECORDS.last().unwrap().to_string())
        );
        assert_eq!(f.state().sent_count, 0);
        assert!(!f.action(old, Action::Click));
        f.click("返回快捷面板");
        assert!(!f.state().in_archive() && f.state().target_name().is_none());
    }
}

#[test]
fn compact_detail_and_preview_restore_the_same_filtered_page_and_selection() {
    for (w, h) in [(768., 525.), (360., 360.), (360., 300.)] {
        let mut f = ready(w, h);
        search(&mut f, "项目");
        assert_eq!(f.state().matching().len(), 6);
        assert!(f.state().selected.ready().is_none());
        let first = visible_rows(&f);
        f.click("下一页");
        let second = visible_rows(&f);
        assert_eq!(second[0], first.len() + 1);
        let old = f.state().selected.entry();
        f.click(&format!("查看第 {} 条", second[0]));
        f.click("预览记录");
        assert_eq!(f.state().screen, Screen::Preview);
        assert!(!f.exposed("粘贴到"));
        f.key(InputKey::Escape);
        assert!(f.state().in_archive());
        f.click("返回列表");
        assert_eq!(f.state().query, "项目");
        assert_eq!(f.state().selected.entry(), old);
        assert_eq!(visible_rows(&f), second);
        f.click("上一页");
        assert_eq!(visible_rows(&f), first);
        assert_eq!(f.state().stats(), (RECORDS.len(), 0, 0));
    }
}

#[test]
fn new_copies_do_not_move_the_selection_and_refresh_cannot_rearm_an_old_button() {
    let mut f = ready(1160., 760.);
    search(&mut f, "项目");
    f.key(InputKey::Enter);
    let previous = f.state().selected.ready().unwrap();
    let prior_copy = f.button("复制纯文本");
    let visible = visible_rows(&f);
    offer(&mut f, Payload::plain("项目 · 新的外部记录"));
    assert_eq!(f.state().new_items(), 1);
    assert_eq!(f.state().selected.ready(), Some(previous));
    assert_eq!(visible_rows(&f), visible);
    f.click("刷新资料库");
    f.wait(|s| !s.searching());
    assert_eq!(f.state().query, "项目");
    assert_eq!(f.state().matching().len(), 7);
    assert!(f.state().selected.ready().is_none());
    assert!(!f.action(prior_copy, Action::Click));
    f.click("查看第 1 条");
    assert!(
        f.state()
            .selected_row()
            .is_some_and(|r| r.data.text.contains("新的外部记录"))
    );
    assert_eq!(f.state().stats(), (RECORDS.len() + 1, 0, 0));
}

#[cfg(any(windows, target_os = "macos"))]
fn illustrated(w: f32, h: f32) -> Fixture {
    let mut f = started(w, h, true);
    f.shell.session.as_mut().unwrap().set_images(true);
    f.wait(|s| s.primed() && !s.is_saving());
    for text in &RECORDS[..RECORDS.len() - 1] {
        offer(&mut f, Payload::plain(*text));
    }
    offer(&mut f, super::pictures::landscape(640, 360));
    offer(&mut f, Payload::plain(*RECORDS.last().unwrap()));
    enter(&mut f);
    f
}

#[cfg(any(windows, target_os = "macos"))]
fn wait_image(f: &mut Fixture, detail: bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        f.frame();
        if f.ctx.accessibility().nodes.iter().any(|(_, node)| {
            node.role() == Role::Image
                && node
                    .label()
                    .is_some_and(|label| label.contains("640 × 360"))
                && node.bounds().is_some_and(|rect| {
                    if detail {
                        rect.width() > 48.
                    } else {
                        rect.width() <= 36.
                    }
                })
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "archive image preview never arrived"
        );
        thread::park_timeout(Duration::from_millis(10));
    }
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn picture_details_copy_the_selected_image_only_and_never_close_the_browser() {
    for (w, h) in [(1160., 760.), (768., 525.), (360., 360.)] {
        let mut f = illustrated(w, h);
        wait_image(&mut f, false);
        f.click("查看第 2 条");
        wait_image(&mut f, true);
        assert!(f.state().picture_selected() && !f.exposed("粘贴到"));
        let copy = f.button("复制图片");
        f.key(InputKey::Enter);
        assert_eq!(f.state().stats().1, 0);
        f.key(InputKey::Up);
        f.frame();
        assert!(!f.state().picture_selected() && !f.action(copy, Action::Click));
        f.key(InputKey::Down);
        wait_image(&mut f, true);
        let original = super::pictures::landscape(640, 360);
        f.board.0.lock().unwrap().expected_representation = Some(original.clone());
        f.click("复制图片");
        f.wait(|s| !s.busy() && s.verified_writes() == 1);
        assert!(f.state().in_archive() && f.state().visible);
        assert!(f.board.0.lock().unwrap().data == original);
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
fn star_group_filter_delete_and_clean_use_the_existing_confirmations() {
    for (w, h) in [(1160., 760.), (768., 525.)] {
        let mut f = ready(w, h);
        f.click("查看第 1 条");
        let id = f.state().selected.entry().unwrap();
        f.click("收藏此条");
        f.wait(|s| !s.is_saving() && s.saved_count() == 1);
        f.click("设置分组");
        input(&mut f, "分组名称", "项目资料");
        f.click("加入分组");
        f.wait(|s| {
            !s.is_saving()
                && s.row(id)
                    .is_some_and(|r| r.group.as_deref() == Some("项目资料"))
        });
        if w >= 1100. {
            f.click("我的收藏");
            f.click("筛选分组 · 项目资料");
        } else {
            f.click("返回列表");
            f.click("收藏");
            let picker = f.control(Role::ComboBox, "按组筛选");
            assert!(f.action(picker, Action::Focus));
            f.frame();
            f.key(InputKey::Down);
        }
        assert_eq!(f.state().current_group(), Some("项目资料"));
        assert_eq!(f.state().matching(), &[id]);
        f.click("查看第 1 条");
        f.click("删除此条");
        let delete = f.button("确认删除");
        f.key(InputKey::Escape);
        assert!(f.state().row(id).is_some() && !f.action(delete, Action::Click));
        f.click("删除此条");
        f.click("确认删除");
        f.wait(|s| !s.is_saving() && s.row(id).is_none());
        assert!(f.state().in_archive());
        f.click("清理记录…");
        assert_eq!(f.state().screen, Screen::Clear);
        f.click("取消");
        assert_eq!(f.state().count(), RECORDS.len() - 1);
        assert_eq!(f.state().stats(), (RECORDS.len(), 0, 0));
    }
}

#[test]
fn search_undo_and_held_selection_are_scrubbed_on_hide() {
    let mut f = ready(768., 525.);
    search(&mut f, "摘录");
    let old = f.button("查看第 1 条");
    f.ctx.input.push_shortcut(Shortcut::command('v'));
    f.frame();
    assert_eq!(f.state().query, "摘录");
    assert_eq!(f.state().stats(), (RECORDS.len(), 0, 0));
    f.toggle();
    assert!(f.ctx.accessibility().nodes.len() == 1);
    f.toggle();
    f.click("资料库");
    f.press(f.control(Role::TextInput, "搜索文字或来源"));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('z'));
    f.frame();
    assert!(f.state().query.is_empty() && !f.action(old, Action::Click));
    assert!(f.state().target_name().is_none());
}

#[test]
fn the_browser_identifies_the_rule_version_and_only_exposes_stored_content() {
    use cliploom::rules::{Sample, Spec, book::Change};
    let mut f = Fixture::new(1160., 760.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    let s = f.shell.session.as_mut().unwrap();
    s.show_settings();
    s.change_rule(Change::Draft {
        id: None,
        spec: Spec::default(),
    })
    .unwrap();
    let sample = Sample {
        text: "https://example.com/guide?utm_source=simulation".into(),
        ..Sample::default()
    };
    let request = s.simulate_rule(Change::Publish(1), &sample).unwrap();
    f.wait(|s| s.simulation().is_some_and(|r| r.positive));
    f.shell
        .session
        .as_mut()
        .unwrap()
        .publish_rule(request)
        .unwrap();
    f.wait(Session::primed);
    f.toggle();
    offer(
        &mut f,
        Payload::plain("https://example.com/guide?id=42&utm_source=only-outside"),
    );
    f.toggle();
    f.click("资料库");
    assert!(f.exposed("复制时整理 · 整理网页链接 v1"));
    assert!(!f.exposed("only-outside") && !f.exposed("simulation"));
    f.click("复制纯文本");
    f.wait(|s| !s.busy() && s.verified_writes() == 1);
    assert!(f.board.0.lock().unwrap().data.text == "https://example.com/guide?id=42");
    assert!(f.state().in_archive() && f.state().visible);
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
#[ignore = "exports isolated archive panels into a fresh CLIPLOOM_ARCHIVE_REVIEW directory"]
fn export_archive_ui() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_ARCHIVE_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (name, w, h) in [
        ("wide", 1160., 760.),
        ("middle", 960., 580.),
        ("compact", 768., 525.),
        ("narrow", 360., 360.),
    ] {
        let capture = |f: &mut Fixture, page: &str| save(f, &dir, &format!("{name}-{page}"));
        let mut f = illustrated(w, h);
        wait_image(&mut f, false);
        f.click("查看第 1 条");
        f.click("设置分组");
        input(&mut f, "分组名称", "项目资料");
        f.click("加入分组");
        f.wait(|s| !s.is_saving() && s.saved_count() == 1);
        capture(&mut f, "detail");
        if w < 860. {
            f.click("返回列表");
        }
        capture(&mut f, "list");
        f.click("查看第 2 条");
        wait_image(&mut f, true);
        capture(&mut f, "image");
        if w < 860. {
            f.click("返回列表");
        }
        search(&mut f, "项目");
        capture(&mut f, "search");
        if visible_rows(&f).len() == f.state().matching().len() {
            f.key(InputKey::Escape);
        }
        f.click("下一页");
        capture(&mut f, "more");
        assert_eq!(f.state().stats(), (RECORDS.len() + 1, 0, 0));
    }
}
