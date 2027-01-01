//! The real controls, synthetic board, local in-memory storage and CPUI input.
use super::*;
const STOP: &str = "全部停止并保留历史";

fn full_stop(f: &mut Fixture) {
    f.click("偏好设置");
    if f.exposed("全部设置") {
        f.click("全部设置");
    } else {
        f.click("本机历史");
    }
    f.click(STOP);
    f.wait(|s| s.recording == Recording::Stopped && !s.settling_stop());
    assert!(f.exposed("已全部停止") && f.exposed("切到暂停记录"));
    assert!(!f.exposed("存档文字") && !f.exposed("仅用一次") && !f.exposed("复制纯文本"));
    assert!(!f.state().target_available() && !f.state().anchor_ready());
}

#[test]
fn stop_preserves_history_and_requires_an_explicit_choice_to_use_it() {
    for (w, h, local) in [(1120., 460., true), (768., 324., true), (360., 300., false)] {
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
        f.wait(Session::primed);
        f.toggle();
        f.publish("存档文字");
        f.toggle();
        f.wait(|s| s.selected_row().is_some());
        let old = f.button("复制纯文本");
        full_stop(&mut f);
        assert!(!f.action(old, Action::Click));
        f.key(InputKey::Enter);
        assert_eq!(f.state().recording, Recording::Stopped);
        f.toggle();
        f.toggle();
        assert!(f.exposed("已全部停止") && !f.exposed("存档文字"));
        f.click("管理历史");
        assert!(f.state().in_archive() && !f.state().target_available());
        f.click("查看第 1 条");
        f.wait(|s| s.selected_row().is_some());
        assert!(f.exposed("存档文字") && f.exposed("仅管理"));
        assert!(!f.exposed("复制纯文本") && !f.exposed("预览记录") && !f.exposed("以纯文本粘贴到"));
        f.key(InputKey::Space);
        assert_eq!(f.state().screen, Screen::Cards);
        f.click("返回快捷面板");
        assert!(f.exposed("已全部停止") && !f.exposed("存档文字"));
        f.click("切到暂停记录");
        f.wait(|s| !s.is_saving() && s.recording == Recording::Paused);
        assert!(f.state().can_use_once() && !f.state().is_draft());
        assert!(!f.state().send_enabled && f.state().direct_key.is_none());
        assert_eq!(f.state().stats(), (1, 0, 0));
        full_stop(&mut f);
        f.click("恢复记录");
        f.wait(|s| s.primed() && !s.is_saving());
        assert_eq!(f.state().recording, Recording::On);
        assert!(!f.state().send_enabled && f.state().direct_key.is_none());
        assert_eq!(f.state().count(), 1);
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().send_attempt_count, 0);
    }
}

#[test]
fn stopped_management_can_clear_records_without_resuming_or_enabling_output() {
    let mut f = Fixture::new_library(1120., 598.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    for body in ["普通", "保留"] {
        f.publish(body);
    }
    f.toggle();
    f.wait(|s| s.selected_row().is_some());
    full_stop(&mut f);
    f.click("管理历史");
    f.click("收藏第 1 条");
    f.wait(|s| s.saved_count() == 1 && !s.is_saving());
    f.click("清理记录…");
    f.click("确认清理未收藏记录");
    f.wait(|s| s.count() == 1 && !s.is_saving());
    assert_eq!(f.state().recording, Recording::Stopped);
    assert_eq!(f.state().saved_count(), 1);
    assert_eq!(f.state().stats(), (2, 0, 0));
}

#[test]
#[ignore = "export isolated full-stop pages to a fresh CLIPLOOM_STOP_REVIEW directory"]
fn export_stop_pages() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_STOP_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (w, h, local) in [(580., 360., true), (360., 300., false)] {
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
        f.toggle();
        f.publish("存档文字");
        f.toggle();
        f.click("偏好设置");
        f.click("本机历史");
        super::review::save(&mut f, &dir, &format!("settings-{w}"));
        f.click(STOP);
        f.wait(|s| !s.settling_stop());
        super::review::save(&mut f, &dir, &format!("stopped-{w}"));
    }
}
