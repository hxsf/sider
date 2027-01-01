//! Inject the visible outcome of the SQL error exercised in session tests.
//! Retries run against the regular in-memory library and its real worker.
use super::*;

const QUERY: &str = "日程";
const RETRY: &str = "重试搜索";
const SURFACES: [(&str, f32, f32); 6] = [
    ("light", 1312., 324.),
    ("small", 360., 300.),
    ("dark", 1310., 330.),
    ("dark-compact", 768., 324.),
    ("archive", 1244., 627.),
    ("archive-small", 360., 300.),
];

fn failed(name: &str, w: f32, h: f32) -> Fixture {
    let mut f = normal(w, h);
    f.toggle();
    offer(&mut f, "备忘录", &format!("{}新日程", "长记录".repeat(180)));
    f.toggle();
    f.shell.panel.search_mode = name.starts_with("dark");
    if name.starts_with("archive") {
        f.shell.session.as_mut().unwrap().open_archive();
    }
    f.frame();
    let s = f.shell.session.as_mut().unwrap();
    s.query = "没有这段文字".into();
    s.apply_filter();
    f.wait(|s| !s.searching());
    assert!(f.state().matching().is_empty() && f.state().failed_search.is_none());
    assert!(f.exposed("没有匹配") && !f.exposed(RETRY), "{name}");
    let s = f.shell.session.as_mut().unwrap();
    s.query = QUERY.into();
    s.failed_search = Some(17);
    s.message = Some("在搜索框按回车可重试");
    f.frame();
    f
}

#[test]
fn t10_partial_search_never_claims_zero_results_and_retry_only_repeats_the_query() {
    for (name, w, h) in SURFACES {
        let mut f = failed(name, w, h);
        assert!(!f.exposed("没有匹配") && !f.exposed("匹配 0 条"), "{name}");
        assert!(f.exposed("搜索未完成") && f.exposed(QUERY), "{name}");
        // A later footer notice must not turn an error into an empty match.
        f.shell.session.as_mut().unwrap().message = None;
        f.frame();
        let old = f.button(RETRY);
        f.click(RETRY);
        f.wait(|s| !s.searching() && s.matching().len() == 1);
        assert_eq!(f.state().query, QUERY);
        assert!(!f.exposed(RETRY) && f.state().failed_search.is_none());
        assert!(f.state().selected.entry().is_none() && !f.action(old, Action::Click));
        assert_eq!(f.state().in_archive(), name.starts_with("archive"));
        untouched(&f, 4);
    }
}

#[test]
fn t10_old_retry_cannot_clear_a_genuine_empty_result() {
    let mut f = failed("light", 1312., 324.);
    let s = f.shell.session.as_mut().unwrap();
    s.query = "没有这段文字".into();
    f.frame();
    let old = f.button(RETRY);
    f.click(RETRY);
    f.wait(|s| s.results_ready());
    assert!(f.exposed("没有匹配") && f.state().matching().is_empty());
    assert!(!f.action(old, Action::Click));
    f.frame();
    assert_eq!(f.state().query, "没有这段文字");
    f.key(InputKey::Escape);
    f.wait(|s| s.query.is_empty() && s.matching().len() == 4);
    untouched(&f, 4);
}

#[test]
fn t10_a_failed_favorite_search_has_no_zero_count_after_switching_views() {
    let mut f = failed("small", 360., 300.);
    f.shell.session.as_mut().unwrap().set_favorites_only(true);
    f.wait(Session::results_ready);
    let s = f.shell.session.as_mut().unwrap();
    assert!(s.favorites_only() && s.matching().is_empty());
    s.failed_search = Some(19);
    s.open_archive();
    f.frame();
    assert!(f.state().in_archive() && f.exposed(RETRY));
    assert!(!f.exposed("匹配 0 条"));
    f.shell.session.as_mut().unwrap().close_archive();
    f.frame();
    assert!(f.state().favorites_only() && f.exposed(RETRY));
    assert!(!f.exposed("收藏 · 0 条"));
    f.toggle();
    f.toggle();
    assert!(f.state().query.is_empty() && f.state().results_ready());
    assert!(!f.exposed(RETRY));
}

#[test]
fn t10_retry_respects_ime_and_cannot_refresh_into_a_new_copy() {
    for name in ["light", "dark", "archive"] {
        let mut f = failed(name, 1244., 524.);
        offer(&mut f, "备忘录", "新日程 · 不在本页");
        assert_eq!(f.state().new_items(), 1);
        let id = f.control(Role::TextInput, "搜索文字或来源");
        f.press(id);
        f.release();
        f.ctx.input.preedit.push_str("xin");
        f.key(InputKey::Enter);
        assert!(
            f.state().failed_search.is_some() && !f.state().searching(),
            "{name}"
        );
        f.ctx.input.preedit.clear();
        f.frame();
        f.key(InputKey::Enter);
        f.wait(|s| s.results_ready());
        assert_eq!(f.state().query, QUERY);
        assert_eq!(f.state().matching().len(), 1);
        assert!(f.state().selected.entry().is_none());
        assert_eq!(f.state().new_items(), 1);
        untouched(&f, 5);
    }
}

#[test]
#[ignore = "exports isolated search failure surfaces"]
fn export_retry() {
    let root = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_RETRY_REVIEW").unwrap());
    std::fs::create_dir(&root).unwrap();
    for (name, w, h) in SURFACES {
        let mut f = failed(name, w, h);
        crate::offscreen::review::save(&mut f, &root, name);
    }
}
