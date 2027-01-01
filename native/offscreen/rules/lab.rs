//! The desktop laboratory uses the same worker, proof and raw sample as
//! the small panel. All fixtures below use an isolated in-memory board.
use super::*;

const WEB: &str = "https://example.com/guide?id=42&utm_source=newsletter#install";
const CLEAN: &str = "https://example.com/guide?id=42#install";
const LIST: &str = "会议要点\n    更新安装指南\n整理会议记录\n更新安装指南";

fn test(field: Field, value: &str) -> Test {
    Test {
        field,
        value: value.into(),
        not: false,
    }
}

fn desktop(w: f32, h: f32, spec: Spec) -> Fixture {
    let mut f = Fixture::new(w, h);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.click("资料库");
    f.click("规则与流程");
    let name = spec.name.clone();
    draft(&mut f, spec);
    f.click(&format!("联测发布 · {name}"));
    assert!(disabled(&f, "发布并启用"));
    f
}

fn text(f: &mut Fixture, value: &str) {
    f.press(f.control(Role::MultilineTextInput, "联测样本"));
    f.release();
    f.ctx.input.push_shortcut(Shortcut::command('a'));
    f.frame();
    f.ctx.input.text.push_str(value);
    f.frame();
}

fn paste(w: f32, h: f32) -> Fixture {
    let spec = Spec {
        name: "Chrome 至 Obsidian 净化链接".into(),
        hook: Hook::Paste,
        stop: true,
        conditions: Conditions {
            mode: MatchMode::All,
            tests: vec![
                test(Field::Source, "Chrome"),
                test(Field::Target, "Obsidian"),
                test(Field::Kind, "link"),
            ],
        },
        ..Spec::default()
    };
    let mut f = desktop(w, h, spec);
    text(&mut f, WEB);
    input(&mut f, "模拟来源", "Chrome");
    input(&mut f, "模拟目标", "Obsidian");
    simulation(&mut f);
    f
}

fn copy() -> Fixture {
    copy_at(1244., 627.)
}

fn copy_at(w: f32, h: f32) -> Fixture {
    let spec = Spec {
        save: Default::default(),
        name: "整理复制的会议要点".into(),
        hook: Hook::Copy,
        conditions: Conditions {
            mode: MatchMode::All,
            tests: vec![test(Field::Contains, "会议要点")],
        },
        steps: [
            Transform::TrimLines,
            Transform::RemoveEmpty,
            Transform::Deduplicate,
        ]
        .into_iter()
        .map(|action| Step::new(Op::Transform(action)))
        .collect(),
        stop: false,
    };
    let mut f = desktop(w, h, spec);
    text(&mut f, LIST);
    simulation(&mut f);
    f
}

#[test]
fn a_source_comparison_cannot_survive_an_edited_target_or_reopen() {
    for (w, h) in [(1244., 627.), (1100., 540.)] {
        let mut f = paste(w, h);
        let r = f.state().simulation().unwrap();
        assert!(r.positive && r.output.as_deref() == Some(CLEAN));
        assert!(f.exposed(CLEAN) && f.exposed("来源未核实时") && f.exposed("清理跟踪参数"));
        let publish = f.button("发布并启用");
        input(&mut f, "模拟目标", "另一窗口");
        assert!(!f.action(publish, Action::Click) && f.state().simulation().is_none());
        simulation(&mut f);
        assert!(!f.state().simulation().unwrap().positive && disabled(&f, "发布并启用"));
        f.click("返回编辑");
        f.control(Role::TextInput, "规则名称");
        assert!(!f.exposed("另一窗口") && f.state().simulation().is_none());
        f.click("模拟运行");
        f.wait(|s| !s.updating_rules());
        f.frame();
        assert!(disabled(&f, "发布并启用") && !f.exposed("另一窗口"));
        assert!(!f.state().rules().entries[0].enabled);
        untouched(&f);
    }
}

#[test]
fn copy_trace_describes_only_the_requested_outputs_and_rechecks_the_sample() {
    let mut f = copy();
    let r = f.state().simulation().unwrap();
    assert!(r.positive && r.history.as_deref().unwrap().lines().count() == 3 && r.system.is_none());
    assert!(f.exposed("历史候选") && f.exposed("不回写"));
    assert!(f.exposed("删除空行") && f.exposed("去除重复行"));
    f.click("输出对照");
    assert!(f.exposed("没有剪贴板改动"));
    f.click("执行轨迹");
    let stale = f.button("发布并启用");
    f.click("名单样本");
    assert!(f.state().simulation().is_none() && !f.action(stale, Action::Click));
    simulation(&mut f);
    assert!(f.exposed("未命中") && disabled(&f, "发布并启用"));
    untouched(&f);
}

#[test]
fn a_protected_comparison_never_exposes_the_output_body_on_either_tab() {
    let mut f = desktop(
        1244.,
        627.,
        Spec {
            save: Default::default(),
            name: "禁止保存内部资料".into(),
            hook: Hook::Block,
            conditions: Conditions {
                mode: MatchMode::All,
                tests: vec![test(Field::Source, "Private")],
            },
            steps: vec![],
            stop: false,
        },
    );
    input(&mut f, "模拟来源", "Private");
    simulation(&mut f);
    assert!(
        f.state()
            .simulation()
            .unwrap()
            .source_check
            .as_ref()
            .unwrap()
            .hide_outputs
    );
    for tab in ["输出对照", "执行轨迹"] {
        f.click(tab);
        assert!(f.exposed("已隐藏输出正文") && !f.exposed("历史候选") && !f.exposed("剪贴板候选"));
    }
    applied(&mut f, "发布并启用");
    assert!(f.state().rules().entries[0].enabled);
    untouched(&f);
}

#[test]
fn excluded_and_strict_unknown_sources_cannot_reuse_or_create_publication_proof() {
    let mut f = Fixture::new(1244., 627.);
    f.click("开启本次记录");
    f.wait(Session::primed);
    f.shell
        .session
        .as_mut()
        .unwrap()
        .set_policy(cliploom::model::Policy {
            strict: true,
            excluded: vec!["记事本".into()],
            ..Default::default()
        });
    f.wait(Session::primed);
    f.click("资料库");
    f.click("规则与流程");
    draft(&mut f, Spec::default());
    f.click("联测发布 · 整理网页链接");
    text(&mut f, WEB);
    simulation(&mut f);
    assert!(f.exposed("严格模式要求确认来源") && disabled(&f, "发布并启用"));
    assert!(f.exposed(WEB) && !f.exposed(CLEAN));
    input(&mut f, "模拟来源", "Other.exe");
    simulation(&mut f);
    assert!(f.state().simulation().unwrap().positive && f.exposed(CLEAN));
    let old = f.button("发布并启用");
    input(&mut f, "模拟来源", "notepad.exe");
    assert!(!f.action(old, Action::Click) && f.state().simulation().is_none());
    simulation(&mut f);
    for tab in ["输出对照", "执行轨迹"] {
        f.click(tab);
        assert!(f.exposed("该来源已排除") && disabled(&f, "发布并启用"));
        assert!(f.exposed(WEB) && !f.exposed(CLEAN) && !f.exposed("历史候选"));
        assert!(!f.action(old, Action::Click));
    }
    let rejected = f.state().simulation().unwrap().request;
    assert!(
        f.shell
            .session
            .as_mut()
            .unwrap()
            .publish_rule(rejected)
            .is_err()
    );
    assert!(!f.state().rules().entries[0].enabled);
    input(&mut f, "模拟来源", "Other.exe");
    simulation(&mut f);
    assert!(f.state().simulation().unwrap().positive && f.exposed(CLEAN));
    applied(&mut f, "发布并启用");
    untouched(&f);
}

#[test]
#[ignore = "export U07/U21 reports to a new CLIPLOOM_LAB_ARTBOOK_REVIEW directory"]
fn export_lab_artbook() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("CLIPLOOM_LAB_ARTBOOK_REVIEW").expect("set a fresh directory"),
    );
    std::fs::create_dir(&dir).unwrap();
    for (label, mut f) in [
        ("u07", paste(1244., 627.)),
        ("u21", copy()),
        ("short", paste(1100., 540.)),
        ("short-copy", copy_at(1100., 540.)),
    ] {
        super::super::review::save(&mut f, &dir, label);
        let last = if label == "u21" || label == "short-copy" {
            "查看03  假设已排除来源候选"
        } else {
            "查看04  签名参数样本候选"
        };
        f.click(last);
        super::super::review::save(&mut f, &dir, &format!("{label}-detail"));
        f.click("收起样本候选");
        f.click("输出对照");
        super::super::review::save(&mut f, &dir, &format!("{label}-outputs"));
        untouched(&f);
    }
    let mut f = exact_target();
    f.click("模拟目标 · 选择应用标识");
    super::super::review::save(&mut f, &dir, "target-picker");
    choose_target(&mut f);
    simulation(&mut f);
    super::super::review::save(&mut f, &dir, "target-matched");
    untouched(&f);
}

#[test]
fn checking_a_comparison_disarms_publication_and_all_rows_fit_the_desktop() {
    for (w, h) in [(1244., 627.), (1100., 540.)] {
        for (mut f, last) in [
            (paste(w, h), "查看04  签名参数样本候选"),
            (copy_at(w, h), "查看03  假设已排除来源候选"),
        ] {
            let approve = f.button("发布并启用");
            assert!(f.exposed("拟存 / 写 / 发"));
            f.click(last);
            f.frame();
            assert!(f.exposed("本链已执行") && disabled(&f, "发布并启用"));
            assert!(
                f.exposed("主样本通过") && (f.exposed("主样本历史候选") || f.exposed("主样本输出"))
            );
            assert!(!f.action(approve, Action::Click));
            assert!(f.state().simulation().unwrap().positive);
            f.click("输出对照");
            f.frame();
            assert!(!disabled(&f, "发布并启用"));
            let approval = f.button("发布并启用");
            f.click("JSON样本");
            assert!(f.state().simulation().is_none() && !f.action(approval, Action::Click));
            assert!(!f.exposed("拟存 / 写 / 发"));
            untouched(&f);
        }
    }
}

#[test]
fn alternate_tables_are_available_in_compact_and_narrow_reports() {
    for (w, h) in [(360., 324.), (768., 324.)] {
        let mut f = manager(w, h, false);
        draft(&mut f, Spec::default());
        f.click("联测发布 · 整理网页链接");
        simulation(&mut f);
        f.click("验证样本");
        f.frame();
        assert!(
            f.exposed("假设已排除来源") && f.exposed("改用购物清单") && f.exposed("拟存 / 写 / 发")
        );
        f.click("执行轨迹");
        assert!(f.exposed("清理跟踪参数"));
        untouched(&f);
    }
}

fn exact_target() -> Fixture {
    let mut f = desktop(
        1244.,
        627.,
        Spec {
            hook: Hook::Paste,
            conditions: Conditions {
                mode: MatchMode::All,
                tests: vec![test(Field::Target, "Obsidian.exe")],
            },
            ..Spec::default()
        },
    );
    input(&mut f, "模拟目标", "Obsidian");
    simulation(&mut f);
    assert!(!f.state().simulation().unwrap().positive);
    f
}

fn choose_target(f: &mut Fixture) {
    let id = f.control(Role::MenuItem, "Obsidian.exe");
    assert!(f.state().simulation().is_some());
    f.press(id);
    f.release();
    f.frame();
    assert!(f.state().simulation().is_none() && disabled(f, "发布并启用"));
}

#[test]
fn the_explicit_target_picker_uses_the_rule_identifier_and_retires_the_old_sample() {
    let mut f = exact_target();
    f.click("模拟目标 · 选择应用标识");
    assert!(f.exposed("曾用标识") && f.exposed("来源未核实时"));
    choose_target(&mut f);
    simulation(&mut f);
    assert!(f.state().simulation().unwrap().positive && f.state().target_name().is_none());
    untouched(&f);
}
