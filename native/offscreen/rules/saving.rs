//! Simulation must not reserve a membership or save an example.
use super::*;
use cliploom::rules::SaveOptions;

const GROUP: &str = "稍后阅读";

fn rule() -> Spec {
    Spec {
        name: "整理摘录".into(),
        hook: Hook::Save,
        conditions: Conditions {
            mode: MatchMode::All,
            tests: vec![Test {
                field: Field::Kind,
                value: "html".into(),
                not: false,
            }],
        },
        steps: vec![],
        stop: true,
        save: SaveOptions {
            group: GROUP.into(),
            plain_text: true,
        },
    }
}

fn preview(w: f32, h: f32) -> Fixture {
    let mut f = manager(768., 324., true);
    draft(&mut f, rule());
    f.surface = Offscreen::new(w, h, 1.).unwrap().with_buffers(3);
    f.frame();
    f.frame();
    f.click("联测发布 · 整理摘录");
    assert!(disabled(&f, "发布并启用"));
    simulation(&mut f);
    let report = f.state().simulation().unwrap();
    assert!(report.positive && report.system.is_none() && report.output.is_none());
    assert_eq!(report.history.as_deref(), Some("阅读指南"));
    assert!(report.save.plain_text && report.save.group == GROUP);
    assert!(f.state().groups().is_empty());
    untouched(&f);
    f
}

#[test]
fn temporary_history_cannot_install_a_before_save_draft() {
    let mut f = manager(768., 324., false);
    let s = f.shell.session.as_mut().unwrap();
    let version = s.rules().revision;
    for group in [GROUP, ""] {
        let mut spec = rule();
        spec.save.group = group.into();
        let request = Change::Draft { id: None, spec };
        assert_eq!(s.change_rule(request), Err("保存前整理仅可用于本机历史"));
        assert!(s.rules().entries.is_empty() && s.rules().revision == version);
    }
    untouched(&f);
}

#[test]
fn group_and_format_follow_this_sample_only_at_all_widths() {
    for (w, h) in [(1244., 627.), (768., 324.), (360., 324.)] {
        let mut f = preview(w, h);
        f.click("输出对照");
        f.frame();
        assert!(f.exposed("历史分组「稍后阅读」") && f.exposed("仅保留纯文本"));
        assert!(!f.exposed("粘贴候选"));
        if w >= 640. {
            let stale = f.button("发布并启用");
            f.click("网址样本");
            f.frame();
            assert!(!f.action(stale, Action::Click));
            assert!(f.state().simulation().is_none());
            assert!(!f.exposed("历史分组「稍后阅读」"));
            simulation(&mut f);
            let r = f.state().simulation().unwrap();
            assert!(!r.positive && r.save.is_empty());
            assert!(disabled(&f, "发布并启用"));
        }
        untouched(&f);
    }
}

#[test]
fn expanding_a_save_case_explains_only_the_system_effect_for_that_row() {
    for (w, h) in [(1244., 627.), (1100., 540.), (768., 528.), (360., 300.)] {
        let mut f = preview(w, h);
        f.click("验证样本");
        f.click("查看01  主样本候选");
        f.frame();
        assert!(f.exposed("按此结果只存历史，不回写剪贴板"));
        assert!(!f.exposed("获准才可回写"));
        assert!(f.exposed("仅保留纯文本"));
        f.click("收起样本候选");
        f.click("查看03  假设已排除来源候选");
        f.frame();
        assert!(f.exposed("本次不保存，也不回写剪贴板"));
        assert!(!f.exposed("按此结果只存历史"));
        assert!(disabled(&f, "发布并启用"));
        untouched(&f);
    }
}

#[test]
fn publishing_while_paused_keeps_the_actual_pause_visible_including_current_version_trials() {
    let mut f = manager(768., 324., true);
    draft(&mut f, rule());
    applied(&mut f, "暂停普通规则");
    f.click("联测发布 · 整理摘录");
    simulation(&mut f);
    assert!(f.exposed("保留暂停状态"));
    assert!(!f.exposed("发布并启用"));
    applied(&mut f, "发布并保持暂停");
    assert!(f.state().rules().paused && f.state().rules().entries[0].enabled);
    assert!(f.exposed("已发布，恢复普通规则后生效"));
    f.click("查看版本 · 整理摘录");
    f.click("联测当前版");
    simulation(&mut f);
    assert!(f.exposed("普通规则已暂停，按恢复后的顺序试算"));
    assert!(!f.exposed("确认切换"));
    f.key(InputKey::Escape);
    applied(&mut f, "停用 · 整理摘录");
    f.click("联测启用 · 整理摘录");
    simulation(&mut f);
    applied(&mut f, "启用并保持暂停");
    assert!(f.state().rules().paused && f.exposed("恢复普通规则后生效"));
    untouched(&f);
    f.toggle();
    f.publish("暂停期间的富文本");
    assert!(f.state().groups().is_empty());
}

#[test]
fn changing_a_group_warns_before_recreating_it_and_leaves_rule_versions_untouched() {
    let mut f = preview(768., 324.);
    applied(&mut f, "发布并启用");
    f.wait(Session::primed);
    let revision = f.state().rules().revision;
    f.toggle();
    f.publish("自动分组的富文本");
    f.toggle();
    f.wait(|s| !s.is_saving() && s.selected.ready().is_some());
    assert_eq!(f.state().groups(), [GROUP]);
    let first = f.state().selected.entry().unwrap();
    f.click("偏好设置");
    f.click("本机历史");
    f.click("管理分组");
    assert!(f.exposed("仍使用原组名"));
    f.click("解散分组");
    assert!(f.exposed("新记录命中时会重新建组"));
    f.click("确认解散");
    f.wait(|s| !s.is_saving() && s.groups().is_empty());
    assert_eq!(f.state().count(), 1);
    assert!(f.state().group_has_rule(GROUP));
    assert_eq!(f.state().rules().revision, revision);
    assert!(f.state().row(first).unwrap().group.is_none());
    f.toggle();
    f.publish("再次复制的富文本");
    assert_eq!(f.state().group_counts().get(GROUP), Some(&1));
    assert!(f.state().row(first).unwrap().group.is_none());
    assert_eq!(f.state().count(), 2);
    assert_eq!(f.state().stats(), (2, 0, 0));
}

#[test]
fn only_the_committed_copy_is_grouped_and_its_origin_keeps_the_original_html() {
    let mut f = preview(1244., 627.);
    applied(&mut f, "发布并启用");
    f.wait(Session::primed);
    assert!(f.state().group_has_rule(GROUP));
    assert!(f.state().groups().is_empty());
    f.toggle();
    let body = Payload {
        text: "本次摘录".into(),
        html: Some("<p>本次<strong>摘录</strong></p>".into()),
        image: None,
    };
    {
        let mut b = f.board.0.lock().unwrap();
        b.generation += 1;
        b.origin = Origin::Inferred("Reader".into());
        b.own = false;
        b.data = body.clone();
    }
    (f.signal)(NativeEvent::Changed);
    f.wait(|s| s.count() == 1 && !s.is_saving());
    assert_eq!(f.state().group_counts().get(GROUP), Some(&1));
    assert_eq!(f.state().saved_count(), 0);
    f.toggle();
    f.wait(|s| s.selected_row().is_some_and(|row| row.inline().is_some()));
    let r = f.state().selected_row().unwrap();
    assert!(r.group.as_deref() == Some(GROUP) && !r.has_html());
    assert_eq!(r.inline().unwrap().text, "本次摘录");
    assert!(f.board.0.lock().unwrap().data == body);
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert_eq!(f.state().sent_count, 0);
    f.key(InputKey::Space);
    f.frame();
    assert!(f.exposed("保存时已移除 HTML"));
    f.click("查看保存规则");
    f.frame();
    assert_eq!(f.state().screen, Screen::Settings);
    assert!(f.exposed("整理摘录"));
    assert!(f.board.0.lock().unwrap().data == body);
    assert_eq!(f.state().stats(), (1, 0, 0));
}

#[test]
#[ignore = "synthetic beforeSave previews for a fresh review folder only"]
fn export_saving_previews() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_SAVING_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (tag, w, h) in [
        ("wide", 1244., 627.),
        ("short", 1100., 540.),
        ("compact", 768., 324.),
        ("narrow", 360., 324.),
        ("min", 360., 300.),
    ] {
        let mut f = preview(w, h);
        super::super::review::save(&mut f, &dir, &format!("summary-{tag}"));
        f.click("输出对照");
        super::super::review::save(&mut f, &dir, &format!("details-{tag}"));
        f.click("验证样本");
        super::super::review::save(&mut f, &dir, &format!("matrix-{tag}"));
        f.click("查看01  主样本候选");
        super::super::review::save(&mut f, &dir, &format!("expanded-{tag}"));
        untouched(&f);
    }
}

const PREVIEWS: [(&str, f32, f32); 3] = [
    ("wide", 1070., 581.),
    ("compact", 768., 528.),
    ("narrow", 360., 300.),
];

fn saved_record(w: f32, h: f32) -> Fixture {
    let mut f = preview(768., 324.);
    applied(&mut f, "发布并启用");
    f.shell.session.as_mut().unwrap().set_send(true);
    f.wait(Session::primed);
    f.toggle();
    f.publish("设备安装指南");
    f.wait(|s| !s.is_saving());
    f.surface = Offscreen::new(w, h, 1.).unwrap().with_buffers(3);
    f.toggle();
    f.wait(|s| s.selected_row().is_some());
    assert!(f.state().target_available());
    f
}

fn open_detail(f: &mut Fixture, w: f32) {
    f.click("资料库");
    if w < 860. {
        f.click("查看第 1 条");
    }
    assert!(f.state().in_archive() && !f.state().target_available());
}

fn delete_rule(f: &mut Fixture) {
    let s = f.shell.session.as_mut().unwrap();
    s.show_settings();
    s.change_rule(Change::Delete(1)).unwrap();
    f.wait(|s| !s.updating_rules() && s.primed());
    f.toggle();
    f.toggle();
    f.wait(|s| s.selected_row().is_some());
}

#[test]
fn compact_history_and_archive_reopen_the_exact_version_without_reviving_the_target() {
    for (_, w, h) in PREVIEWS {
        let mut f = saved_record(w, h);
        f.key(InputKey::Space);
        let copy = f.button(if w < 850. {
            "复制纯文本"
        } else {
            "复制历史副本"
        });
        let old = f.button("查看保存规则");
        assert!(f.exposed("保存时已移除 HTML") && !f.exposed("查看复制规则"));
        f.click("查看保存规则");
        assert_eq!(f.state().screen, Screen::Settings);
        assert!(!f.state().target_available() && !f.action(copy, Action::Click));
        assert!(f.exposed("整理摘录"));
        let mut changed = rule();
        changed.name = "新配置".into();
        let s = f.shell.session.as_mut().unwrap();
        s.change_rule(Change::Draft {
            id: Some(1),
            spec: changed,
        })
        .unwrap();
        settled(&mut f);
        let request = f
            .shell
            .session
            .as_mut()
            .unwrap()
            .simulate_rule(
                Change::Publish(1),
                &cliploom::rules::Sample {
                    text: "另一份样本".into(),
                    html: Some("<b>独立样本</b>".into()),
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
        f.wait(|s| !s.updating_rules() && s.primed());
        f.toggle();
        f.toggle();
        f.wait(|s| s.selected_row().is_some());
        open_detail(&mut f, w);
        assert!(f.exposed("保存时已移除 HTML · 整理摘录 v1"));
        f.click("预览记录");
        assert!(!f.action(old, Action::Click));
        f.click("查看保存规则");
        assert!(f.exposed("历史版 v1") && f.exposed("整理摘录"));
        assert!(!f.exposed("新配置") && !f.exposed("独立样本"));
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
fn a_deleted_save_rule_cannot_be_relabelled_as_a_copy_rule() {
    for (_, w, h) in PREVIEWS {
        let mut f = saved_record(w, h);
        f.key(InputKey::Space);
        let old = f.button("查看保存规则");
        delete_rule(&mut f);
        open_detail(&mut f, w);
        assert!(f.exposed("历史副本 · 原规则已删除 · v1 · #1") && !f.exposed("复制时整理"));
        f.click("预览记录");
        assert!(f.exposed("历史副本") && f.exposed("原规则已删除 · v1 · #1"));
        assert!(!f.exposed("复制时已整理") && !f.exposed("保存时已移除 HTML"));
        assert!(!f.exposed("查看保存规则") && !f.exposed("查看复制规则"));
        assert!(!f.action(old, Action::Click));
        assert_eq!(f.state().output_text(), Some("设备安装指南"));
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
#[ignore = "exports only synthetic stored history and missing-version states"]
fn export_saved_histories() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_SAVED_HISTORY_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (tag, w, h) in PREVIEWS {
        let mut f = saved_record(w, h);
        f.key(InputKey::Space);
        super::super::review::save(&mut f, &dir, &format!("{tag}-preview"));
        delete_rule(&mut f);
        open_detail(&mut f, w);
        super::super::review::save(&mut f, &dir, &format!("{tag}-archive"));
        f.click("预览记录");
        super::super::review::save(&mut f, &dir, &format!("{tag}-deleted"));
    }
}
