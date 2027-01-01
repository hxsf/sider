//! Full panel against the real storage worker with a private in-memory database.
use super::*;

#[test]
fn loading_never_exposes_old_consent_or_activation() {
    let mut f = Fixture::new_library(360., 300.);
    let old = f.button("开启本次记录");
    f.shell.session.as_mut().unwrap().enable_library();
    // Draw without polling the worker: the loading state is deterministic
    // even if the in-memory worker has already queued a successful reply.
    assert!(f.state().library_loading());
    f.ctx.frame(&mut f.surface, &mut f.shell);
    assert!(f.exposed("正在启用本机历史"));
    f.button("退出 Cliploom");
    assert!(!f.exposed("试用示例") && !f.exposed("开启本次记录"));
    assert!(!f.action(old, Action::Click));
    assert_eq!(f.state().stats(), (0, 0, 0));
    f.wait(|s| s.is_saved() && s.primed());
    assert!(!f.exposed("正在启用本机历史"));
}

fn enable(f: &mut Fixture) {
    assert_eq!(f.state().recording, Recording::Off);
    assert!(!f.state().is_saved());
    f.click("在本机保留历史");
    f.wait(|s| s.is_saved() && !s.is_saving() && s.primed());
    assert_eq!(f.state().stats(), (0, 0, 0));
}

#[test]
fn only_explicit_enable_starts_the_local_history() {
    for (w, h) in [(1000., 460.), (768., 460.), (360., 300.)] {
        let mut f = Fixture::new_library(w, h);
        f.key(InputKey::Enter);
        assert_eq!(f.state().recording, Recording::Off);
        let local = f.button("在本机保留历史");
        f.click("试用示例");
        assert!(!f.action(local, Action::Click));
        assert!(!f.state().is_saved());
        f.click("返回设置");
        enable(&mut f);
        assert_eq!(f.state().count(), 0);
        assert_eq!(f.board.0.lock().unwrap().generation, 1);
    }
}

#[test]
fn hidden_group_draft_cannot_reopen_or_reuse_the_paste_target() {
    let mut f = ready(360., 360.);
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(Session::primed);
    f.toggle();
    f.toggle();
    f.wait(|s| s.selected_row().is_some());
    assert!(f.state().target_available());
    manage(&mut f, 360.);
    assert!(f.state().target_name().is_none());
    input(&mut f, "分组名称", "只在当前输入框");
    let apply = f.button("加入分组");
    f.key(InputKey::Enter);
    assert!(f.state().groups().is_empty());
    f.toggle();
    assert!(!f.state().visible);
    f.toggle();
    assert!(!f.exposed("只在当前输入框"));
    assert!(!f.action(apply, Action::Click));
    assert!(f.state().groups().is_empty() && f.state().saved_count() == 0);
    assert_eq!(f.state().sent_count, 0);
    assert_eq!(f.state().stats(), (6, 0, 0));
}

fn ready(w: f32, h: f32) -> Fixture {
    let mut f = Fixture::new_library(w, h);
    enable(&mut f);
    f.toggle();
    for text in [
        "#006D60",
        "{\n  \"theme\": \"forest\",\n  \"padding\": 16\n}",
        "出发前的清单\n备份照片和工作文档\n导出常用快捷键",
        "项目交接要点\n整理工单、材料与交付记录。",
        "项目交接要点\n整理工单、材料与交付记录。",
        "https://example.com/guide?id=42#install",
    ] {
        f.publish(text);
    }
    f.toggle();
    f.wait(|s| !s.is_saving() && s.matching().len() == 5 && s.selected_row().is_some());
    assert_eq!(f.state().count(), 6);
    let repeated = f.state().matching()[1];
    assert_eq!(f.state().repeat_count(repeated), 2);
    f
}

pub(super) fn input(f: &mut Fixture, label: &str, text: &str) {
    f.press(f.control(Role::TextInput, label));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('a'));
    f.frame();
    f.ctx.input.text.push_str(text);
    f.frame();
}

pub(super) fn choose_next(f: &mut Fixture, label: &str) {
    let picker = f.control(Role::ComboBox, label);
    assert!(f.action(picker, Action::Focus));
    f.frame();
    f.key(InputKey::Down);
}

fn manage(f: &mut Fixture, w: f32) {
    if w >= 1000. {
        f.click("更多操作");
        f.press(f.control(Role::MenuItem, "设置分组"));
        f.release();
    } else {
        f.click(if w > 745. {
            "设置分组"
        } else {
            "管理这条记录"
        });
    }
}

fn group_first(f: &mut Fixture, w: f32) {
    let stars = f.state().saved_count();
    manage(f, w);
    input(f, "分组名称", "  项目资料  ");
    f.click("加入分组");
    f.wait(|s| !s.is_saving() && !s.groups().is_empty());
    assert_eq!(f.state().saved_count(), stars);
    assert_eq!(f.state().groups(), ["项目资料"]);
}

fn star_first(f: &mut Fixture) {
    f.click("收藏第 1 条");
    f.wait(|s| !s.is_saving() && s.saved_count() == 1);
}

fn history_tab(f: &mut Fixture, w: f32, name: &str) {
    if w <= 745. {
        f.click("历史、收藏与分组");
    }
    f.click(name);
}

fn clear_page(f: &mut Fixture) {
    f.click("偏好设置");
    f.click("本机历史");
    f.click("清理记录…");
    assert_eq!(f.state().screen, Screen::Clear);
}

fn paused_masked_library() -> Fixture {
    let mut f = Fixture::new_library(1120., 380.);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .set_policy(cliploom::model::Policy {
            mask: Some("synthetic-token".into()),
            ..Default::default()
        });
    f.frame();
    enable(&mut f);
    f.toggle();
    f.publish("item synthetic-token");
    f.toggle();
    f.wait(|s| !s.is_saving() && s.matching().len() == 1);
    star_first(&mut f);
    group_first(&mut f, 1120.);
    f.click("暂停记录");
    f.wait(|s| s.recording == Recording::Paused && !s.is_saving());
    f.click("偏好设置");
    f.click("隐私与历史");
    f
}

fn masked_favorite(f: &Fixture) {
    let row = f.state().row(1).unwrap();
    assert!(row.favorite && row.protected && row.group.as_deref() == Some("项目资料"));
    assert!(row.inline().unwrap().text == "item •••" && !row.has_html());
    assert!(f.state().is_saved() && f.state().recording == Recording::Paused);
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
fn paused_mask_replacement_needs_the_reviewed_input_and_keeps_the_favorite() {
    let mut f = paused_masked_library();
    f.press(f.control(Role::PasswordInput, "要遮盖的文字"));
    f.release();
    f.ctx.input.text.push_str("next");
    f.frame();
    let old = f.button("核对并保留历史");
    f.ctx.input.text.push_str("-mask");
    assert!(f.action(old, Action::Click));
    f.frame();
    assert!(
        !f.state().checking_mask(),
        "a stale press started the check"
    );
    assert_eq!(f.state().screen, Screen::Settings);
    let inactive = |f: &Fixture| {
        f.ctx.accessibility().nodes.iter().any(|(_, n)| {
            n.role() == Role::Button && n.label() == Some("核对并保留历史") && n.is_disabled()
        })
    };
    f.ctx.input.preedit.push_str("候选");
    f.frame();
    assert!(inactive(&f));
    f.ctx.input.preedit.clear();
    f.ctx.input.text.push('词');
    f.key(InputKey::Enter);
    assert!(!f.state().checking_mask(), "composition submitted a mask");
    assert_eq!(f.state().screen, Screen::Settings);
    f.frame();
    f.click("核对并保留历史");
    f.wait(|s| !s.checking_mask() && !s.is_saving());
    assert!(f.state().policy.mask.as_deref() == Some("next-mask词"));
    assert!(f.state().screen == Screen::Cards && !f.exposed("next-mask"));
    assert!(!f.action(old, Action::Click));
    masked_favorite(&f);

    // Deliver lock before the next pump, even if the short check finished.
    // The in-memory store closes on lock and cannot model a disk reopen.
    f.click("偏好设置");
    f.click("隐私与历史");
    f.press(f.control(Role::PasswordInput, "要遮盖的文字"));
    f.release();
    f.ctx.input.text.push_str("pending");
    f.frame();
    f.frame();
    let pending = f.button("核对并保留历史");
    f.click("核对并保留历史");
    assert!(f.state().checking_mask());
    (f.signal)(NativeEvent::Lock);
    f.frame();
    assert!(!f.state().visible && !f.state().checking_mask() && f.state().policy.mask.is_none());
    assert!(!f.action(pending, Action::Click));
}

#[test]
fn paused_mask_opt_out_can_be_cancelled_and_never_reveals_previous_text() {
    let mut f = paused_masked_library();
    f.press(f.control(Role::CheckBox, "遮盖指定文字"));
    f.release();
    let old = f.button("停用遮盖并保留历史");
    f.press(old);
    f.ctx.input.push_shortcut(Shortcut::new(InputKey::Escape));
    f.release();
    assert!(
        f.state().policy.mask.is_some(),
        "Escape did not cancel opt-out"
    );
    assert_eq!(f.state().screen, Screen::Cards);
    f.frame();
    masked_favorite(&f);
    f.click("偏好设置");
    f.click("隐私与历史");
    assert!(!f.action(old, Action::Click));
    f.press(f.control(Role::CheckBox, "遮盖指定文字"));
    f.release();
    let keep = f.button("停用遮盖并保留历史");
    let strict = f.control(Role::CheckBox, "只采集来源已核实的内容");
    f.press(keep);
    assert!(f.action(strict, Action::Click));
    f.frame();
    f.button("应用并清空（含收藏）");
    f.release();
    assert!(f.state().policy.mask.is_some());
    f.button("应用并清空（含收藏）");
    assert!(!f.action(keep, Action::Click));
    masked_favorite(&f);
    f.press(strict);
    f.release();
    f.click("停用遮盖并保留历史");
    f.wait(|s| s.screen == Screen::Cards && !s.is_saving());
    assert!(f.state().policy.mask.is_none());
    assert!(f.exposed("item •••") && !f.exposed("synthetic-token"));
    masked_favorite(&f);
}

#[test]
fn favorites_and_groups_follow_the_event_across_filters() {
    for (w, h) in [(1280., 324.), (768., 324.), (360., 360.)] {
        let mut f = ready(w, h);
        let id = f.state().matching()[0];
        f.click("收藏第 1 条");
        f.wait(|s| !s.is_saving() && s.saved_count() == 1);
        assert!(f.state().row(id).unwrap().favorite);
        f.click("取消收藏第 1 条");
        f.wait(|s| !s.is_saving() && s.saved_count() == 0);
        group_first(&mut f, w);
        history_tab(&mut f, w, "收藏");
        assert!(f.state().matching().is_empty());
        assert!(f.state().favorites_only() && f.state().current_group().is_none());
        assert!(f.state().selected.ready().is_none());
        if w <= 745. {
            f.click("历史、收藏与分组");
        }
        choose_next(&mut f, "按组筛选");
        assert_eq!(f.state().current_group(), Some("项目资料"));
        assert!(!f.state().favorites_only());
        assert_eq!(f.state().matching(), [id]);
        star_first(&mut f);
        history_tab(&mut f, w, "收藏");
        assert_eq!(f.state().matching(), [id]);
        f.click("取消收藏第 1 条");
        f.wait(|s| !s.is_saving() && s.saved_count() == 0);
        assert!(f.state().matching().is_empty());
        assert_eq!(
            f.state().row(id).unwrap().group.as_deref(),
            Some("项目资料")
        );
        history_tab(&mut f, w, "历史");
        assert!(f.state().current_group().is_none());
        assert_eq!(f.state().matching().len(), 5);
        star_first(&mut f);
        f.click("偏好设置");
        f.click("本机历史");
        f.click("管理分组");
        input(&mut f, "分组名称", "参考链接");
        f.click("重命名");
        f.wait(|s| !s.is_saving() && s.groups() == ["参考链接"]);
        f.click("管理分组");
        f.click("解散分组");
        f.click("确认解散");
        f.wait(|s| !s.is_saving() && s.groups().is_empty());
        assert!(f.state().row(id).unwrap().favorite);
        assert_eq!(f.state().count(), 6);
        assert_eq!(f.state().stats(), (6, 0, 0));
    }
}

#[test]
fn history_groups_filter_unstarred_rows_without_changing_favorites() {
    for (w, dark) in [(1280., false), (768., false), (1280., true), (768., true)] {
        let mut f = ready(w, 324.);
        let first = f.state().matching()[0];
        group_first(&mut f, w);
        f.shell.panel.search_mode = dark;
        f.frame();
        if w >= 1000. && !dark {
            f.click("项目资料");
        } else {
            choose_next(&mut f, "按组筛选");
        }
        f.frame();
        assert_eq!(f.state().current_group(), Some("项目资料"));
        assert_eq!(f.state().matching(), [first]);
        assert!(!f.state().favorites_only());
        let star = f.button("收藏第 1 条");
        let tree = f.ctx.accessibility();
        let bounds = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == star)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert!(bounds.width() >= 32. && bounds.height() >= 32.);
        f.publish("其他未分组记录");
        assert_eq!(f.state().new_items(), 0);
        assert_eq!(f.state().saved_count(), 0);
        f.click("历史");
        f.frame();
        assert!(f.state().current_group().is_none() && !f.state().favorites_only());
        assert_eq!(f.state().matching().len(), 6);
        assert_eq!(f.state().stats(), (7, 0, 0));
    }
}

#[test]
fn deletion_cannot_follow_another_selection() {
    let mut f = ready(768., 324.);
    let first = f.state().matching()[0];
    let second = f.state().matching()[1];
    f.click("删除此条");
    let stale = f.button("确认删除");
    f.press(stale);
    f.shell.session.as_mut().unwrap().select(second);
    f.release();
    assert_eq!(f.state().count(), 6);
    f.wait(|s| s.selected_row().is_some());
    f.click("删除此条");
    assert!(!f.action(stale, Action::Click));
    f.click("取消");
    assert_eq!(f.state().count(), 6);
    f.click("删除此条");
    assert!(f.exposed("只删除当前这一次"));
    f.click("确认删除");
    f.wait(|s| !s.is_saving() && s.count() == 5);
    assert!(f.state().row(first).is_some() && f.state().row(second).is_none());
    assert!(f.state().selected.ready().is_none());
    assert_eq!(f.state().stats(), (6, 0, 0));
}

#[test]
fn clear_preserves_favorites_until_explicitly_included() {
    let mut f = ready(360., 300.);
    star_first(&mut f);
    group_first(&mut f, 360.);
    let ordinary = f.state().matching()[1];
    f.shell
        .session
        .as_mut()
        .unwrap()
        .set_entry_group(ordinary, Some("普通分组".into()));
    f.wait(|s| !s.is_saving() && s.groups().len() == 2);
    clear_page(&mut f);
    assert!(f.exposed("未收藏的记录即使已分组也会删除"));
    f.click("确认清理未收藏记录");
    f.wait(|s| !s.is_saving() && s.count() == 1);
    assert!(f.state().row(ordinary).is_none());
    assert_eq!(f.state().saved_count(), 1);
    assert_eq!(f.state().groups(), ["项目资料"]);
    clear_page(&mut f);
    choose_next(&mut f, "清理范围");
    f.click("确认清空（含收藏）");
    f.wait(|s| !s.is_saving() && s.count() == 0);
    assert_eq!(f.state().saved_count(), 0);
    assert!(f.state().is_saved());
    assert_eq!(f.state().recording, Recording::On);
    assert_eq!(f.state().stats(), (6, 0, 0));
}

#[test]
fn changing_modes_requires_confirmation_and_never_imports_temporary_rows() {
    let mut f = Fixture::new_library(768., 324.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.toggle();
    f.publish("不迁入");
    f.toggle();
    assert!(!f.state().is_saved() && !f.exposed("收藏第 1 条"));
    f.click("在本机保留历史");
    assert!(f.exposed("重新复制"));
    f.key(InputKey::Escape);
    assert!(!f.state().is_saved() && f.state().count() == 1);
    f.click("在本机保留历史");
    f.click("确认开启本机历史");
    f.wait(|s| s.is_saved() && s.primed() && !s.is_saving());
    assert_eq!(f.state().count(), 0);
    assert!(!f.exposed("不迁入"));
    assert_eq!(f.state().stats(), (1, 0, 0));
    f.publish("重新复制");
    f.click("显示 1 条新记录");
    assert_eq!(f.state().matching().len(), 1);
    assert!(f.state().selected.ready().is_none());
    assert_eq!(f.state().stats(), (2, 0, 0));
}

#[test]
fn identical_copy_only_increments_the_card_badge_after_refresh() {
    let mut f = Fixture::new_library(768., 324.);
    enable(&mut f);
    f.toggle();
    f.publish("周会记录");
    f.publish("周会记录");
    f.toggle();
    f.wait(|s| s.selected_row().is_some());
    let old = f.state().selected.ready().unwrap();
    assert!(f.exposed("×2"));

    f.publish("周会记录");
    assert_eq!(f.state().selected.ready(), Some(old));
    assert_eq!(f.state().matching(), [old.entry]);
    assert!(f.exposed("×2") && !f.exposed("×3"));
    f.click("1 条新记录");
    f.frame();
    assert!(f.exposed("×3") && !f.exposed("×2"));
    assert_eq!(f.state().matching().len(), 1);
    assert_ne!(f.state().matching()[0], old.entry);
    assert!(f.state().selected.ready().is_none());
    assert_eq!(f.state().stats(), (3, 0, 0));
}

#[test]
fn search_refresh_and_pause_leave_favorites_and_clipboard_independent() {
    let mut f = ready(1280., 324.);
    let first = f.state().selected.entry().unwrap();
    f.click("收藏第 3 条");
    f.wait(|s| !s.is_saving() && s.saved_count() == 1);
    assert_eq!(f.state().selected.entry(), Some(first));
    input(&mut f, "搜索文字或来源", "项目");
    f.wait(|s| !s.searching() && s.matching().len() == 1);
    f.key(InputKey::Enter);
    let selected = f.state().selected.entry().unwrap();
    f.publish("项目清单");
    assert_eq!(f.state().selected.entry(), Some(selected));
    assert_eq!(f.state().matching().len(), 1);
    f.click("1 条新记录");
    f.wait(|s| !s.searching() && s.matching().len() == 2);
    assert_eq!(f.state().query, "项目");
    assert!(f.state().selected.ready().is_none());
    f.click("暂停记录");
    f.wait(|s| s.recording == Recording::Paused && !s.is_saving());
    assert!(f.state().is_saved() && f.state().saved_count() == 1);
    f.click("从下一次复制继续记录");
    f.wait(|s| s.primed() && !s.is_saving());
    assert_eq!(f.state().stats(), (7, 0, 0));
    assert_eq!(f.state().sent_count, 0);
}

#[test]
fn stopping_requires_its_own_explicit_confirmation() {
    let mut f = ready(768., 324.);
    star_first(&mut f);
    group_first(&mut f, 768.);
    clear_page(&mut f);
    choose_next(&mut f, "清理范围");
    let all = f.button("确认清空（含收藏）");
    f.key(InputKey::Down);
    assert!(!f.action(all, Action::Click));
    f.click("取消");
    assert!(f.state().is_saved() && f.state().saved_count() == 1);
    f.click("完成");
    clear_page(&mut f);
    choose_next(&mut f, "清理范围");
    f.key(InputKey::Down);
    f.click("确认停止并清空（含收藏）");
    f.wait(|s| !s.is_saved() && !s.is_saving() && s.recording == Recording::Off);
    assert_eq!(f.state().count(), 0);
    assert_eq!(f.state().screen, Screen::Start);
    assert_eq!(f.state().stats(), (6, 0, 0));
}

#[test]
#[ignore = "renders synthetic library panels to a fresh CLIPLOOM_M1_REVIEW directory"]
fn export_library_ui() {
    use super::review::save;
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_M1_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for w in [768., 1280.] {
        let mut dark = ready(w, 324.);
        group_first(&mut dark, w);
        dark.shell.panel.search_mode = true;
        dark.frame();
        choose_next(&mut dark, "按组筛选");
        save(&mut dark, &dir, &format!("dark-{w}-group"));
    }
    for (name, w, h) in [
        ("wide", 1280_f32, 324.),
        ("compact", 768., 324.),
        ("narrow", 360., 360.),
    ] {
        let capture = |f: &mut Fixture, page: &str| save(f, &dir, &format!("{name}-{page}"));
        let mut setup = Fixture::new_library(w.min(1000.), if w < 600. { 300. } else { 460. });
        capture(&mut setup, "start");
        let mut f = ready(w, h);
        star_first(&mut f);
        group_first(&mut f, w);
        f.key(InputKey::Right);
        f.key(InputKey::Right);
        f.click("收藏第 3 条");
        f.wait(|s| !s.is_saving() && s.saved_count() == 2);
        f.key(InputKey::Left);
        f.publish("项目清单");
        capture(&mut f, "cards");
        history_tab(&mut f, w, "收藏");
        assert_eq!(f.state().matching().len(), 2);
        capture(&mut f, "favorites");
        if w <= 745. {
            f.click("历史、收藏与分组");
        }
        choose_next(&mut f, "按组筛选");
        assert_eq!(f.state().current_group(), Some("项目资料"));
        capture(&mut f, "group");
        history_tab(&mut f, w, "历史");
        input(&mut f, "搜索文字或来源", "项目");
        f.wait(|s| !s.searching() && s.matching().len() == 2);
        f.key(InputKey::Enter);
        f.wait(|s| s.selected_row().is_some());
        capture(&mut f, "search");
        manage(&mut f, w);
        capture(&mut f, "organize");
        f.click("删除此条");
        capture(&mut f, "delete");
        f.click("取消");
        f.click("偏好设置");
        f.click("本机历史");
        capture(&mut f, "library");
        f.click("清理记录…");
        capture(&mut f, "clear");
        assert_eq!(f.state().stats(), (7, 0, 0));
        assert_eq!(f.state().sent_count, 0);
    }
}
