//! U12, U25 and U37 in an isolated CPUI window. Only the operating system,
//! the sources of the event payloads and the forced appearance are fixtures.
use super::*;
#[cfg(any(windows, target_os = "macos"))]
mod hints;
#[cfg(any(windows, target_os = "macos"))]
mod retry;

const NOTES: &str = "项目交接要点\n整理工单、材料与交付记录。";
const COPY: &str = "复制纯文本";
const REFRESH: &str = "显示 2 条新记录";

fn offer(f: &mut Fixture, source: &str, text: &str) {
    let count = f.state().count();
    let mut board = f.board.0.lock().unwrap();
    board.generation += 1;
    board.origin = Origin::Verified(source.into());
    board.data = Payload::plain(text);
    board.own = false;
    drop(board);
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == count + 1 && !s.is_saving());
}

fn normal(w: f32, h: f32) -> Fixture {
    let mut f = Fixture::new_library(w, h);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    offer(
        &mut f,
        "文件资源管理器",
        "项目资料目录\n文档、计划表、上周纪要。",
    );
    offer(&mut f, "Word", "项目周报\n进度正常，周五复核数据。");
    offer(&mut f, "记事本", NOTES);
    f.toggle();
    f.shell.panel.search_mode = true;
    f.frame();
    f
}
fn search(f: &mut Fixture) -> NodeId {
    f.ctx.input.push_shortcut(Shortcut::command('f'));
    f.frame();
    let field = f.control(Role::TextInput, "搜索文字或来源");
    assert_eq!(f.ctx.accessibility().focus, field);
    let before = f.state().selected.ready();
    f.ctx.input.preedit.push_str("xiangmu");
    f.key(InputKey::Enter);
    assert_eq!(f.state().selected.ready(), before);
    f.ctx.input.preedit.clear();
    f.ctx.input.text.push_str("项目");
    f.key(InputKey::Enter);
    f.wait(|s| !s.searching() && s.matching().len() == 3);
    assert!(f.state().query == "项目" && f.state().selected.entry().is_none());
    assert_eq!(f.ctx.accessibility().focus, field);
    field
}
fn pending(w: f32, h: f32) -> Fixture {
    let mut f = normal(w, h);
    let field = search(&mut f);
    offer(&mut f, "日历", "周五下午开会");
    offer(&mut f, "表格", "项目进度表\n已复核 3 个里程碑。");
    assert_eq!(f.state().matching().len(), 3);
    assert_eq!(f.state().new_items(), 2);
    assert_eq!(f.ctx.accessibility().focus, field);
    assert!(f.exposed("匹配 3 条") && f.exposed("先选择一项"));
    f
}
fn refresh(f: &mut Fixture) {
    let field = f.control(Role::TextInput, "搜索文字或来源");
    f.key(InputKey::Tab);
    assert_eq!(
        f.ctx.accessibility().focus,
        f.button(REFRESH),
        "Tab must go to refresh"
    );
    f.key(InputKey::Enter);
    f.wait(|s| !s.searching() && s.new_items() == 0 && s.matching().len() == 4);
    assert_eq!(f.ctx.accessibility().focus, field);
    assert!(f.state().query == "项目" && f.state().selected.ready().is_none());
    assert!(f.exposed("匹配 4 条") && f.exposed("新增") && f.exposed("进入结果"));
    untouched(f, 5);
}
fn select_second(f: &mut Fixture) {
    f.key(InputKey::Enter);
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[0]));
    f.key(InputKey::Right);
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
    assert!(f.state().selected_row().unwrap().inline().unwrap().text == NOTES);
    f.key(InputKey::Enter);
    untouched(f, 5);
    f.key(InputKey::Tab);
    assert_eq!(
        f.ctx.accessibility().focus,
        f.button(COPY),
        "Tab must go to the explicit copy"
    );
    untouched(f, 5);
}
fn untouched(f: &Fixture, reads: usize) {
    assert_eq!(f.state().stats(), (reads, 0, 0));
    assert_eq!(f.state().sent_count, 0);
    assert!(!f.state().target_available() && !f.state().busy() && f.state().visible);
}

#[test]
fn capture_pressure_explains_the_skip_without_relabelling_a_busy_submission() {
    let mut f = normal(1244., 324.);
    for dark in [false, true] {
        f.shell.panel.search_mode = dark;
        let session = f.shell.session.as_mut().unwrap();
        session.capture_issue = Some(Fault::Busy);
        session.message = None;
        f.frame();
        assert!(f.exposed("处理繁忙，这一条未保存"));
        let session = f.shell.session.as_mut().unwrap();
        session.message = Some(Fault::Busy.message());
        f.frame();
        assert!(f.exposed("系统繁忙 · 请稍后重新选择") && !f.exposed("这一条未保存"));
        untouched(&f, 3);
    }
}

#[test]
fn refresh_then_select_then_focus_then_confirm_are_separate() {
    for (w, h) in [(1310., 330.), (1310., 324.), (768., 324.), (746., 300.)] {
        let mut f = pending(w, h);
        assert_eq!(f.shell.panel.placed_size(1342., 1080.), (1310., 330.));
        assert_eq!(f.shell.panel.placed_size(800., 344.), (768., 320.));
        f.key(InputKey::Left);
        assert!(f.state().selected.entry().is_none());
        refresh(&mut f);
        select_second(&mut f);
        f.frame();
        let tree = f.ctx.accessibility();
        let focused = &tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .unwrap()
            .1;
        assert_eq!(focused.label(), Some(COPY));
        assert!(
            focused.description().is_some_and(|d| d.contains("回车键")
                && d.contains("纯文本")
                && d.contains("不发送"))
        );
        f.key(InputKey::Enter);
        f.wait(|s| !s.busy() && !s.visible);
        assert_eq!(f.state().stats(), (5, 1, 0));
        assert_eq!(f.state().sent_count, 0);
        assert!(f.board.0.lock().unwrap().data.text == NOTES);
    }
}

#[test]
fn a_loaded_dark_shelf_result_needs_a_new_tab_and_an_explicit_copy() {
    let mut f = normal(768., 324.);
    f.toggle();
    let long = format!("合成摘要\n{}末尾", "文本".repeat(120));
    offer(&mut f, "资料", &long);
    offer(&mut f, "记事本", "可立即读取");
    f.toggle();
    f.shell.panel.search_mode = true;
    f.frame();
    let prior = f.button(COPY);
    f.key(InputKey::Right);
    assert!(f.state().detail_loading() && f.exposed("正在读取正文"));
    assert!(!f.action(prior, Action::Click) && !f.exposed("末尾"));
    f.wait(|s| s.selected_row().is_some());
    assert_eq!(
        f.state().selected_row().unwrap().inline().unwrap().text,
        long
    );
    f.key(InputKey::Enter);
    untouched(&f, 5);
    f.key(InputKey::Tab);
    assert_eq!(f.ctx.accessibility().focus, f.button(COPY));
    f.key(InputKey::Enter);
    f.wait(|s| !s.visible && !s.busy());
    assert!(f.board.0.lock().unwrap().data == Payload::plain(long));
    assert_eq!(f.state().stats(), (5, 1, 0));
    assert_eq!(f.state().send_attempt_count, 0);
}

#[test]
fn actions_require_a_fresh_shortcut_after_a_targeted_card_loads() {
    queued_action(false);
}

#[test]
fn actions_require_a_fresh_shortcut_after_a_dark_shelf_card_loads() {
    queued_action(true);
}

fn queued_action(dark: bool) {
    let mut f = normal(768., 324.);
    if !dark {
        f.shell.session.as_mut().unwrap().set_send(true);
        f.wait(Session::primed);
    }
    f.toggle();
    let long = "sheet ".repeat(250);
    offer(&mut f, "资料", &long);
    offer(&mut f, "记事本", "ready");
    f.toggle();
    f.shell.panel.search_mode = dark;
    f.frame();
    assert_eq!(f.state().target_available(), !dark);
    f.key(InputKey::Right);
    let output = f.ctx.frame(&mut f.surface, &mut f.shell);
    assert!(output.clipboard.is_none() && f.state().detail_loading() && f.exposed("正在读取正文"));
    // Queue the command against the placeholder, then deliver the reply
    // without painting the new controls until the command is dispatched.
    f.ctx.input.push_shortcut(Shortcut::command('k'));
    let deadline = Instant::now() + Duration::from_secs(5);
    while f.state().detail_loading() {
        f.shell.session.as_mut().unwrap().pump();
        assert!(Instant::now() < deadline);
        if f.state().detail_loading() {
            thread::park_timeout(Duration::from_millis(10));
        }
    }
    f.frame();
    assert_eq!(f.state().screen, Screen::Cards);
    assert!(f.state().preview().is_none() && f.state().selected_row().is_some());
    f.ctx.input.push_shortcut(Shortcut::command('k'));
    f.frame();
    assert_eq!(f.state().screen, Screen::Preview);
    assert!(f.exposed("搜索动作") && f.state().output_text() == Some(long.as_str()));
    assert_eq!(f.state().target_available(), !dark);
    assert_eq!(f.state().stats(), (5, 0, 0));
}

#[test]
fn new_input_during_confirmation_revokes_the_old_button() {
    let mut f = pending(768., 324.);
    refresh(&mut f);
    select_second(&mut f);
    let old = f.button(COPY);
    f.press(old);
    offer(&mut f, "记事本", "项目变更");
    f.release();
    assert!(!f.action(old, Action::Click));
    untouched(&f, 6);
}

#[test]
#[ignore = "exports synthetic U12/U25/U37 frames to a new CLIPLOOM_SEARCH_REVIEW directory"]
fn export_search() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_SEARCH_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (tag, w, h) in [
        ("", 1310., 330.),
        ("-shelf", 1310., 324.),
        ("-compact", 768., 324.),
    ] {
        let mut f = pending(w, h);
        super::review::save(&mut f, &dir, &format!("u12{tag}"));
        refresh(&mut f);
        super::review::save(&mut f, &dir, &format!("u25{tag}"));
        select_second(&mut f);
        super::review::save(&mut f, &dir, &format!("u37{tag}"));
    }
}

fn menu(f: &mut Fixture, label: &str) {
    f.click("更多操作");
    let item = f.control(Role::MenuItem, label);
    f.press(item);
    f.release();
    f.frame();
}

#[test]
fn the_idle_shelf_keeps_history_controls_templates_and_private_entries() {
    for w in [1310., 768.] {
        let mut f = normal(w, 324.);
        f.click("收藏第 1 条");
        f.wait(|s| s.saved_count() == 1 && !s.is_saving());
        f.click("收藏");
        assert_eq!(f.state().matching().len(), 1);
        f.click("历史");
        assert_eq!(f.state().matching().len(), 3);
        f.click("暂停记录");
        f.wait(|s| s.recording == Recording::Paused && !s.is_saving());
        f.button("仅用一次剪贴板文字");
        f.click("从下一次复制继续记录");
        f.wait(|s| s.primed() && !s.is_saving());
        menu(&mut f, "手动录入");
        assert!(f.exposed("预览副本"));
        f.key(InputKey::Escape);
        f.click("模板");
        f.button("新建模板");
        f.key(InputKey::Escape);
        f.key(InputKey::Escape);
        f.click("资料库");
        assert!(f.state().in_archive());
        f.key(InputKey::Escape);
        assert!(!f.state().in_archive());
        untouched(&f, 3);
        menu(&mut f, "退出 Cliploom");
        assert!(f.state().quit);
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn image_handling_still_uses_explicit_picture_copy() {
    let mut f = normal(768., 324.);
    f.shell.session.as_mut().unwrap().set_images(true);
    f.wait(|s| s.primed() && !s.is_saving());
    let image = super::pictures::landscape(96, 64);
    {
        let mut board = f.board.0.lock().unwrap();
        board.generation += 1;
        board.data = image.clone();
        board.expected_representation = Some(image);
    }
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == 4 && !s.is_saving());
    f.click("显示 1 条新记录");
    f.wait(|s| !s.searching() && s.new_items() == 0);
    f.click("进入结果");
    f.wait(|s| s.picture_selected() && s.can_copy_image());
    f.click("复制图片");
    f.wait(|s| !s.visible && !s.busy());
    assert_eq!(f.state().stats(), (4, 1, 0));
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn tab_and_return_in_one_batch_cannot_confirm_on_the_new_button() {
    let mut f = pending(768., 324.);
    refresh(&mut f);
    f.key(InputKey::Enter);
    f.ctx.input.push_shortcut(Shortcut::new(InputKey::Tab));
    f.key(InputKey::Enter);
    f.frame();
    assert_eq!(f.ctx.accessibility().focus, f.button(COPY));
    untouched(&f, 5);
    f.key(InputKey::Enter);
    f.wait(|s| !s.visible && !s.busy());
    assert_eq!(f.state().stats(), (5, 1, 0));
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn ordinary_preview_and_action_shortcuts_are_local() {
    let mut f = normal(768., 324.);
    f.key(InputKey::Right);
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
    f.key(InputKey::Space);
    assert_eq!(f.state().screen, Screen::Preview);
    f.key(InputKey::Escape);
    f.ctx.input.push_shortcut(Shortcut::command('k'));
    f.frame();
    assert_eq!(f.state().screen, Screen::Preview);
    f.key(InputKey::Escape);
    assert_eq!(f.state().screen, Screen::Cards);
    f.click("偏好设置");
    assert_eq!(f.state().screen, Screen::Settings);
    untouched(&f, 3);
}
