//! A settings redraw must never request a sample body or an external target.
use super::*;

fn open(width: f32, height: f32) -> Fixture {
    let mut f = Fixture::new(width, height);
    f.click("偏好设置");
    if f.exposed("全部设置") {
        f.click("全部设置");
    }
    for title in [
        "快捷键与粘贴",
        "隐私与历史",
        "系统能力",
        "运行状态",
        "本机历史",
        "管理模板",
        "规则与流程",
    ] {
        let id = f.button(title);
        let r = f
            .ctx
            .accessibility()
            .nodes
            .iter()
            .find(|item| item.0 == id)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert!(
            r.width() >= 32.
                && r.height() >= 32.
                && r.x0 >= 0.
                && r.x1 <= f64::from(width)
                && r.y0 >= 0.
                && r.y1 <= f64::from(height),
            "{title} clipped on {width}x{height}: {r:?}"
        );
    }
    f.click("系统能力");
    f
}

#[test]
fn t02_independent_status_rows_have_check_time_and_cannot_start_recording() {
    for (w, h) in [(360., 300.), (768., 324.), (768., 528.), (1112., 598.)] {
        let mut f = open(w, h);
        assert!(f.exposed("核对时间"));
        for item in [
            "监听变化",
            "读取内容",
            "写入剪贴板",
            "目标识别",
            "来源识别",
            "全局快捷键",
            "松键核验",
            "发送按键",
        ] {
            assert!(f.exposed(item), "{item}");
        }
        assert_eq!(f.state().recording, Recording::Off);
        f.click("运行状态");
        assert!(f.exposed("确认保存 0 次") && f.exposed("尝试发送 0 次"));
        assert_eq!(f.state().stats(), (0, 0, 0));
    }
}

#[test]
#[ignore = "exports synthetic device capability rows"]
fn export_capabilities() {
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_ACCESS_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for (w, h) in [(360., 300.), (768., 324.), (768., 528.), (1112., 598.)] {
        let mut f = open(w, h);
        super::review::save(&mut f, &dir, &format!("status-{w}-{h}"));
    }
}
