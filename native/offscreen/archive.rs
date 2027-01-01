//! F36. Traverse the same Panel and coordinator as the app. All content,
//! windows, input and the local database here are synthetic.
use super::*;

#[cfg(any(windows, target_os = "macos"))]
mod formats;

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
    offer_from(f, data, Origin::Unknown);
}

fn offer_from(f: &mut Fixture, data: Payload, origin: Origin) {
    let count = f.state().count();
    let mut b = f.board.0.lock().unwrap();
    b.generation += 1;
    b.own = false;
    b.origin = origin;
    b.data = data;
    drop(b);
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == count + 1 && !s.is_saving());
}

fn enter(f: &mut Fixture) {
    f.toggle();
    assert!(f.state().target_available());
    f.wait(|s| s.selected_row().is_some());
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

#[cfg(any(windows, target_os = "macos"))]
fn code_rows(w: f32, h: f32) -> Fixture {
    let mut f = started(w, h, true);
    for text in [
        r#"{"theme":"forest","padding":16}"#,
        "{\n  \"主题\": \"雪松\",\n  \"间距\": 12\n}",
        "[\r\n  {\r\n    \"主题\": \"海盐\",\r\n    \"间距\": 18\r\n  }\r\n]",
    ] {
        offer_from(
            &mut f,
            Payload::plain(text),
            Origin::Verified("VS Code".into()),
        );
    }
    enter(&mut f);
    f
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn t35_code_titles_distinguish_multiline_rows_before_opening_the_right_original() {
    for (w, h) in [(360., 360.), (768., 525.), (1244., 627.)] {
        let mut f = code_rows(w, h);
        for text in ["雪松", "海盐"] {
            assert!(f.exposed(text), "{w}x{h}: missing title for {text}");
        }
        f.click("查看第 2 条");
        f.wait(|s| s.selected_row().is_some());
        f.click("复制纯文本");
        f.wait(|s| !s.busy() && s.verified_writes() == 1);
        assert_eq!(
            f.board.0.lock().unwrap().data.text,
            "{\n  \"主题\": \"雪松\",\n  \"间距\": 12\n}"
        );
        assert!(f.state().in_archive());
        assert_eq!(f.state().stats(), (3, 1, 0));
    }
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn t35_unbroken_code_never_moves_the_favorite_button_out_of_its_column() {
    for (w, h) in [(360., 425.), (860., 360.), (860., 525.), (1244., 627.)] {
        let mut f = started(w, h, true);
        offer(
            &mut f,
            Payload::plain(format!(r#"{{"id":"{}","active":true}}"#, "x".repeat(180))),
        );
        offer(&mut f, Payload::plain("对照"));
        enter(&mut f);
        let selected = f.state().selected.entry();
        assert!(f.exposed(r#""active":true}"#));
        let buttons = f.ctx.accessibility();
        let right = |i| {
            let id = f.button(&format!("收藏第 {i} 条"));
            let node = buttons.nodes.iter().find(|n| n.0 == id).unwrap();
            node.1.bounds().unwrap().x1
        };
        assert_eq!(right(1), right(2), "{w}x{h}");
        f.click("收藏第 2 条");
        f.wait(|s| !s.is_saving() && s.saved_count() == 1);
        f.button("取消收藏第 2 条");
        assert_eq!(f.state().selected.entry(), selected);
        assert_eq!(f.state().stats(), (2, 0, 0));
    }
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn t35_two_line_title_does_not_split_a_comma_inside_an_escaped_string() {
    let mut f = started(360., 425., true);
    let snippet = r#"{"v":"a,\"b,c\"","padding":16}"#;
    offer(&mut f, Payload::plain(snippet));
    offer(&mut f, Payload::plain("对照"));
    enter(&mut f);
    assert!(f.exposed(r#"{"v":"a,\"b,c\"","#));
    let second = f
        .ctx
        .accessibility()
        .nodes
        .into_iter()
        .find(|(_, n)| [n.label(), n.value()].contains(&Some(r#""padding":16}"#)))
        .expect("missing line after the field delimiter")
        .0;
    f.press(second);
    f.release();
    f.wait(|s| s.selected_row().is_some());
    assert_eq!(
        f.state().selected_row().unwrap().inline().unwrap().text,
        snippet
    );
    assert_eq!(f.state().stats(), (2, 0, 0));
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
    f.wait(|s| s.selected_row().is_some());
    assert!(f.state().selected_row().unwrap().inline().unwrap().as_ref() == &data);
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

// Drive the actual UI before Session receives the storage reply. The worker
// may already have replied, but we never need to race it or use a sleep.
fn paint_pending(f: &mut Fixture) {
    let out = f.ctx.frame(&mut f.surface, &mut f.shell);
    assert!(out.drawn && out.clipboard.is_none() && out.clipboard_image.is_none());
    assert!(f.state().detail_loading() && f.state().selected_row().is_none());
    assert!(f.exposed("正在读取正文"));
    assert!(!f.exposed("复制纯文本") && !f.exposed("预览记录") && !f.exposed("保留格式"));
    assert_eq!(f.state().screen, Screen::Cards);
    assert!(!f.state().busy() && f.state().send_attempt_count == 0);
    assert_eq!(f.state().stats().1, 0);
}

#[test]
fn a_late_detail_does_not_spend_a_queued_key_or_an_old_button_after_reopening() {
    for w in [1120., 768., 360.] {
        let mut f = started(w, 360., true);
        let long = format!("首行\n{}正文末尾", "资料".repeat(320));
        offer(&mut f, Payload::plain(long.clone()));
        offer(&mut f, Payload::plain("立即可用"));
        for key in [InputKey::Enter, InputKey::Space] {
            f.toggle();
            assert!(f.state().target_available());
            let old = f.button("复制纯文本");
            let id = f.state().matching()[1];
            assert!(f.state().row(id).unwrap().inline().is_none());
            f.key(InputKey::Right);
            assert_eq!(f.state().selected.entry(), Some(id));
            paint_pending(&mut f);
            assert!(!f.action(old, Action::Click));
            assert!(!f.exposed("正文末尾"));
            let pending = f.state().selected.ready();
            f.ctx.input.push_shortcut(Shortcut::new(key));
            let deadline = Instant::now() + Duration::from_secs(5);
            while f.state().detail_loading() {
                f.shell.session.as_mut().unwrap().pump();
                assert!(Instant::now() < deadline, "no detail response");
                if f.state().detail_loading() {
                    thread::park_timeout(Duration::from_millis(10));
                }
            }
            assert_eq!(
                f.state().selected_row().unwrap().inline().unwrap().text,
                long
            );
            assert_ne!(f.state().selected.ready(), pending);
            f.frame();
            assert!(f.state().visible && f.state().target_available());
            assert_eq!(f.state().screen, Screen::Cards);
            assert!(!f.state().busy() && !f.action(old, Action::Click));
            assert_eq!(f.state().stats(), (2, 0, 0));
            // A separate, fresh press can open the hydrated preview.
            f.key(InputKey::Space);
            assert_eq!(f.state().screen, Screen::Preview);
            assert!(f.state().output_text() == Some(long.as_str()));
            assert!(f.state().row(id).unwrap().inline().is_none());
            f.toggle();
            assert!(!f.state().visible && f.state().selected_row().is_none());
        }
    }
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn rapid_archive_selection_preserves_the_requested_long_text_and_html_not_the_common_prefix() {
    for w in [1244., 768., 360.] {
        let mut f = started(w, 525., true);
        let prefix = format!("同名摘要\n{}", "资料".repeat(120));
        let first = Payload {
            text: format!("{prefix}最终选中"),
            html: Some(format!("<div>{prefix}<strong>最终选中</strong></div>")),
            image: None,
        };
        offer(&mut f, first.clone());
        offer(&mut f, Payload::plain(format!("{prefix}过时内容")));
        offer(&mut f, Payload::plain("最近一条"));
        enter(&mut f);
        let ids = f.state().matching();
        let (a, b) = (ids[2], ids[1]);
        let meta = f.state().row(a).unwrap();
        assert!(meta.inline().is_none() && meta.has_html());
        assert_eq!(meta.excerpt(), f.state().row(b).unwrap().excerpt());
        assert!(meta.excerpt().len() < meta.text_bytes());
        assert_eq!(meta.size(), first.size());
        f.click("查看第 2 条");
        paint_pending(&mut f);
        assert_eq!(f.state().selected.entry(), Some(b));
        f.ctx.input.push_shortcut(Shortcut::new(InputKey::Down));
        paint_pending(&mut f);
        paint_pending(&mut f);
        assert_eq!(f.state().selected.entry(), Some(a));
        assert!(f.exposed(&format!("HTML {} 字节", first.html.as_ref().unwrap().len())));
        assert!(!f.exposed("过时内容") && !f.exposed("最终选中"));
        f.wait(|s| {
            s.selected_row().is_some_and(|row| {
                assert_eq!(row.id, a);
                assert!(row.inline().unwrap().as_ref() == &first);
                true
            })
        });
        assert!(f.exposed("最终选中") && !f.exposed("过时内容"));
        assert!(!f.state().target_available() && !f.exposed("粘贴到"));
        f.click("预览记录");
        f.click("保留格式");
        assert!(f.exposed("<strong>最终选中</strong>"));
        f.board.0.lock().unwrap().expected_representation = Some(first.clone());
        f.click("复制富文本");
        f.wait(|s| !s.busy() && s.verified_writes() == 1);
        assert!(f.state().visible && f.state().in_archive());
        assert!(f.board.0.lock().unwrap().data == first);
        assert_eq!(f.state().stats(), (3, 1, 0));
        assert_eq!(f.state().send_attempt_count, 0);
    }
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
    f.wait(|s| !s.is_saving() && s.row(id).unwrap().group.as_ref() == Some(&group));
    assert_eq!(f.state().saved_count(), 0);
    f.click(&format!("筛选分组 · {group}"));
    f.click("查看第 1 条");
    f.wait(|s| s.selected_row().is_some());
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
            .is_some_and(|r| r.inline().unwrap().text.contains("新的外部记录"))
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
        assert!(!f.state().favorites_only());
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

#[cfg(any(windows, target_os = "macos"))]
fn last_action(w: f32, h: f32) -> Fixture {
    let mut f = started(w, h, true);
    f.shell.session.as_mut().unwrap().set_images(true);
    f.wait(|s| s.primed() && !s.is_saving());
    let mut publish = |source: &str, payload: Payload| {
        offer_from(&mut f, payload, Origin::Verified(source.into()));
    };
    publish("设计稿", Payload::plain("#006D60"));
    publish(
        "VS Code",
        Payload::plain(r#"{"theme":"forest","padding":16}"#),
    );
    publish("备忘录", Payload::plain("出发前的清单\n车票、证件和充电器"));
    publish("截图", super::pictures::landscape(640, 360));
    publish(
        "Chrome",
        Payload::plain("https://example.com/guide?id=42&utm_source=newsletter#install"),
    );
    f.toggle();
    f.key(InputKey::Space);
    f.click("清理跟踪参数");
    f.wait(|s| s.output_text() == Some("https://example.com/guide?id=42#install"));
    f.click("复制结果");
    f.wait(|s| !s.visible && !s.busy());
    enter(&mut f);
    f.click("查看第 1 条");
    assert!(f.exposed("上次手动动作") && f.exposed("清理跟踪参数"));
    assert_eq!(f.state().stats(), (5, 1, 0));
    f
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn only_the_original_event_can_reuse_or_clear_its_manual_steps() {
    let mut f = last_action(1244., 627.);
    let old = f.button("从动作创建规则");
    f.click("查看第 3 条");
    assert!(f.state().last_manual_rule().is_none());
    assert!(!f.exposed("上次手动动作") && !f.action(old, Action::Click));
    f.click("查看第 1 条");
    let before = f.state().stats();
    f.click("清除动作");
    assert!(f.state().last_manual_rule().is_none());
    assert!(!f.exposed("上次手动动作") && f.exposed("newsletter"));
    f.click("规则与流程");
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(f.state().last_manual_rule().is_none() && f.state().rules().entries.is_empty());
    assert_eq!(f.state().stats(), before);
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn create_rule_opens_an_unsaved_draft_without_copying_the_url() {
    let mut f = last_action(1250., 760.);
    let expected = f.state().last_manual_rule().unwrap();
    f.click("从动作创建规则");
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(f.state().target_name().is_none() && !f.exposed("newsletter"));
    assert!(f.state().rules().entries.is_empty());
    f.click("保存草稿");
    f.wait(|s| !s.is_saving() && s.rules().entries.len() == 1);
    let draft = &f.state().rules().entries[0];
    assert!(draft.draft.as_ref() == Some(&expected) && draft.active.is_none() && !draft.enabled);
    assert_eq!(f.state().stats(), (5, 1, 0));
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn last_action_editor_expires_immediately_when_its_configuration_is_forgotten() {
    let mut f = last_action(1160., 760.);
    f.click("从动作创建规则");
    let save = f.button("保存草稿");
    f.shell.session.as_mut().unwrap().forget_last_manual_rule();
    f.frame();
    assert!(!f.action(save, Action::Click));
    assert!(!f.exposed("Chrome") && !f.exposed("合成验收接收端长名称测试"));
    assert!(f.state().rules().entries.is_empty());
    assert_eq!(f.state().stats(), (5, 1, 0));
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn a_compact_archive_can_reach_the_action_and_leave_without_changing_the_clipboard() {
    for (w, h) in [(768., 525.), (360., 360.)] {
        let mut f = last_action(w, h);
        f.ctx.input.pointer = Some((w / 2., h * 0.75));
        f.ctx.input.scroll = 480.;
        f.frame();
        f.click("清除动作");
        assert!(f.state().last_manual_rule().is_none());
        f.click("返回列表");
        assert!(f.state().in_archive() && f.exposed("查看第 1 条"));
        assert_eq!(f.state().stats(), (5, 1, 0));
    }
}

#[test]
fn sidebar_opens_real_management_pages_and_retires_the_record_action() {
    for (section, destination) in [
        ("管理模板", "新建模板"),
        ("规则与流程", "新建规则"),
        ("隐私与权限", "只采集来源已核实的内容"),
        ("偏好设置", "录制面板快捷键"),
    ] {
        let mut f = started(1244., 627., true);
        offer(&mut f, Payload::plain("试用记录"));
        enter(&mut f);
        let stale = f.button("复制纯文本");
        f.click(section);
        assert_eq!(f.state().screen, Screen::Settings);
        assert!(f.exposed(destination), "missing destination for {section}");
        assert!(!f.action(stale, Action::Click) && f.state().target_name().is_none());
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn starring_a_list_row_and_filtering_by_favorites_never_selects_or_submits_it() {
    let mut f = ready(1244., 627.);
    let selected = f.state().selected.entry().unwrap();
    let second = f.state().matching()[1];
    f.click("收藏第 2 条");
    f.wait(|s| !s.is_saving() && s.row(second).is_some_and(|r| r.favorite));
    assert_eq!(f.state().selected.entry(), Some(selected));
    f.click("筛选");
    f.click("收藏");
    assert_eq!(f.state().matching(), &[second]);
    assert!(f.state().selected.ready().is_none());
    f.click("剪贴历史");
    assert_eq!(f.state().matching().len(), RECORDS.len());
    assert_eq!(f.state().stats(), (RECORDS.len(), 0, 0));
}

#[test]
fn ordinary_group_and_favorites_remain_distinct_in_the_archive() {
    for (w, h) in [(1244., 627.), (960., 580.), (768., 525.), (360., 360.)] {
        let mut f = mixed_group(w, h);
        let [ordinary, star] = *f.state().matching() else {
            panic!("expected two members")
        };
        assert!(!f.state().favorites_only() && f.state().selected.entry().is_none());
        assert!(f.exposed("分组 · 项目资料") && f.exposed("2 条"));
        assert!(!f.state().row(ordinary).unwrap().favorite);
        assert!(f.state().row(star).unwrap().favorite);
        for name in ["管理分组", "收藏第 1 条", "取消收藏第 2 条"] {
            let id = f.button(name);
            let tree = f.ctx.accessibility();
            let (_, control) = tree.nodes.iter().find(|(item, _)| *item == id).unwrap();
            let rect = control.bounds().unwrap();
            assert!(rect.width() >= 32. && rect.height() >= 32., "{name} at {w}");
            assert!(rect.x0 >= 0. && rect.x1 <= w as f64 && rect.y1 <= h as f64);
        }
        f.click("取消收藏第 2 条");
        f.wait(|s| !s.is_saving() && s.saved_count() == 0);
        assert_eq!(f.state().matching(), [ordinary, star]);
        f.click("管理分组");
        super::library::input(&mut f, "分组名称", "周会");
        f.click("重命名");
        f.wait(|s| !s.is_saving() && s.current_group() == Some("周会"));
        assert_eq!(f.state().group_counts().get("周会"), Some(&2));
        f.click("查看第 1 条");
        if w >= 860. {
            assert!(f.exposed("已选中"));
        }
        f.click("设置分组");
        super::library::input(&mut f, "分组名称", "计划");
        f.click("移动到分组");
        f.wait(|s| !s.is_saving() && s.matching() == [star]);
        assert!(f.state().selected.entry().is_none());
        assert_eq!(
            f.state().row(ordinary).unwrap().group.as_deref(),
            Some("计划")
        );
        assert_eq!(f.state().saved_count(), 0);
        f.click("收藏第 1 条");
        f.wait(|s| !s.is_saving() && s.saved_count() == 1);
        f.click(if w >= 1100. { "我的收藏" } else { "收藏" });
        assert!(f.state().favorites_only() && f.state().current_group().is_none());
        assert_eq!(f.state().matching(), [star]);
        assert_eq!(f.state().stats(), (RECORDS.len(), 0, 0));
    }
}

fn mixed_group(w: f32, h: f32) -> Fixture {
    let mut f = ready(w, h);
    let members = [f.state().matching()[0], f.state().matching()[1]];
    for id in members {
        f.shell
            .session
            .as_mut()
            .unwrap()
            .set_entry_group(id, Some("项目资料".into()));
        f.wait(|s| !s.is_saving());
    }
    f.click("收藏第 2 条");
    f.wait(|s| !s.is_saving() && s.saved_count() == 1);
    if w >= 1100. {
        f.click("筛选分组 · 项目资料");
    } else {
        super::library::choose_next(&mut f, "按组筛选");
    }
    f.frame();
    assert_eq!(f.state().current_group(), Some("项目资料"));
    f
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
    for (name, w, h) in [("reference", 1244., 627.), ("narrow", 360., 360.)] {
        let mut sample = started(w, h, true);
        let text = format!(
            "资料归档清单\n\n{}\n下周一确认最终版本。",
            "整理资料、检查附件、合并重复项。\n".repeat(16)
        );
        offer(
            &mut sample,
            Payload {
                html: Some(format!("<div>{text}</div>")),
                text,
                image: None,
            },
        );
        offer(&mut sample, Payload::plain("周五整理文档"));
        enter(&mut sample);
        sample.click("查看第 2 条");
        paint_pending(&mut sample);
        super::review::save_current(&sample, &dir, &format!("{name}-pending"));
        sample.wait(|s| s.selected_row().is_some());
        save(&mut sample, &dir, &format!("{name}-hydrated"));
    }
    let mut f = last_action(1244., 627.);
    wait_image(&mut f, false);
    save(&mut f, &dir, "u05");
    for (name, w, h) in [
        ("wide", 1244., 627.),
        ("compact", 860., 360.),
        ("narrow", 360., 425.),
    ] {
        save(&mut code_rows(w, h), &dir, &format!("{name}-code"));
    }
    for (name, w, h) in [
        ("reference", 1244., 627.),
        ("compact", 768., 525.),
        ("narrow", 360., 360.),
    ] {
        let mut f = mixed_group(w, h);
        f.click("查看第 1 条");
        if w < 860. {
            f.click("返回列表");
        }
        save(&mut f, &dir, &format!("{name}-group"));
        f.click("管理分组");
        save(&mut f, &dir, &format!("{name}-manage"));
    }
    let mut f = last_action(360., 360.);
    save(&mut f, &dir, "narrow-action");
    f.ctx.input.pointer = Some((160., 240.));
    f.ctx.input.scroll = 480.;
    f.frame();
    save(&mut f, &dir, "narrow-action-scrolled");
    let mut f = last_action(768., 525.);
    save(&mut f, &dir, "compact-action");
    for (name, w, h) in [
        ("large", 1250., 760.),
        ("reference", 1244., 627.),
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
        f.wait(|s| !s.is_saving() && s.groups() == ["项目资料"]);
        assert_eq!(f.state().saved_count(), 0);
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
