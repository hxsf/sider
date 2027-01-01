use super::*;
const INPUT: &str = " 设计审查  \n设计审查\n 整理说明 ";

fn entered(w: f32, h: f32) -> Fixture {
    let mut f = targeted(w, h, INPUT, false);
    for step in [Step::TrimLines, Step::Deduplicate] {
        f.shell.session.as_mut().unwrap().apply_step(step);
        wait_preview(&mut f);
    }
    assert_eq!(f.state().output_text(), Some("设计审查\n整理说明"));
    visible(&f, "调整手动步骤");
    f
}

#[test]
fn list_adjustment_is_explicit_cancellable_and_recomputes_from_the_stored_input() {
    for (w, h) in [(1146., 586.), (880., 400.), (768., 324.), (360., 300.)] {
        let mut f = entered(w, h);
        let shown = f.state().selected.ready().unwrap();
        let old_copy = f.button("复制结果");
        f.click("调整手动步骤");
        f.assert_window(690., 314.);
        assert!(f.exposed("应用并重算") && !f.exposed("粘贴至"));
        assert!(!f.action(old_copy, Action::Click));
        visible(&f, "第 2 步 · 去除重复行 · 上移");
        f.click("第 2 步 · 去除重复行 · 上移");
        let draft = f.button("应用并重算");
        f.click("还原顺序");
        assert!(!f.action(draft, Action::Click));
        f.click("第 2 步 · 去除重复行 · 上移");
        f.key(InputKey::Escape);
        assert_eq!(f.state().selected.ready(), Some(shown));
        assert_eq!(f.state().output_text(), Some("设计审查\n整理说明"));
        f.click("调整手动步骤");
        f.click("第 1 步 · 逐行修剪 · 下移");
        f.click("应用并重算");
        wait_preview(&mut f);
        assert_ne!(f.state().selected.ready(), Some(shown));
        assert_eq!(
            f.state().output_text(),
            Some("设计审查\n设计审查\n整理说明")
        );
        f.click("调整手动步骤");
        f.click("第 2 步 · 逐行修剪 · 移除");
        f.assert_window(690., 314.);
        f.click("应用并重算");
        wait_preview(&mut f);
        assert_eq!(f.state().preview().unwrap().steps, [Step::Deduplicate]);
        assert!(!f.exposed("调整手动步骤"));
        assert_eq!(f.state().output_text(), Some(INPUT));
        assert_eq!(f.state().stats(), (1, 0, 0));
        assert_eq!(f.state().sent_count, 0);
    }
}

#[test]
fn moved_templates_identify_the_original_step_without_showing_answers() {
    for (w, h) in [(690., 314.), (360., 300.)] {
        let mut f = Fixture::new(w, h);
        f.click("开启本次记录");
        f.wait(Session::primed);
        let s = f.shell.session.as_mut().unwrap();
        s.show_settings();
        s.change_template(cliploom::template::catalog::Change::Create {
            name: "引用".into(),
            body: "{{标题}} / {{内容}}".into(),
        })
        .unwrap();
        f.wait(|s| !s.updating_templates() && s.primed());
        let d = f.state().templates().current()[0].clone();
        f.toggle();
        f.publish("正文");
        f.toggle();
        f.click("动作");
        wait_preview(&mut f);
        for note in ["说明甲", "说明乙"] {
            f.shell
                .session
                .as_mut()
                .unwrap()
                .try_template(d.id, d.revision, &[Some(note.into())])
                .unwrap();
            wait_preview(&mut f);
            f.shell
                .session
                .as_mut()
                .unwrap()
                .confirm_template()
                .unwrap();
            f.frame();
        }
        assert_eq!(f.state().output_text(), Some("说明乙 / 说明甲 / 正文"));
        f.click("调整手动步骤");
        let stale = f.button("第 2 步 · 套用模板 · 移除");
        f.click("第 2 步 · 套用模板 · 上移");
        assert!(!f.action(stale, Action::Click));
        assert!(!f.exposed("说明甲") && !f.exposed("说明乙"));
        visible(&f, "第 1 步 · 套用模板 · 原第 2 步 · 移除");
        visible(&f, "第 2 步 · 套用模板 · 原第 1 步 · 上移");
        f.click("应用并重算");
        wait_preview(&mut f);
        assert_eq!(f.state().output_text(), Some("说明甲 / 说明乙 / 正文"));
        assert_eq!(f.state().stats(), (1, 0, 0));
    }
}

#[test]
fn queued_apply_cannot_replace_a_confirmation_after_the_preview_changes() {
    let mut f = entered(1146., 586.);
    f.click("调整手动步骤");
    f.click("第 1 步 · 逐行修剪 · 下移");
    let apply = f.button("应用并重算");
    f.press(apply);
    f.shell.session.as_mut().unwrap().undo_step();
    f.release();
    wait_preview(&mut f);
    assert!(!f.action(apply, Action::Click));
    assert_eq!(f.state().preview().unwrap().steps, [Step::TrimLines]);
    assert_eq!(f.state().stats(), (1, 0, 0));
    assert!(!f.exposed("应用并重算"));
}

#[test]
#[ignore = "export synthetic manual order views only"]
fn export_manual_order() {
    let root = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_ORDER_REVIEW").unwrap());
    std::fs::create_dir(&root).unwrap();
    for (tag, w, h) in [
        ("desktop", 1146., 586.),
        ("compact", 768., 324.),
        ("small", 360., 300.),
    ] {
        let mut f = entered(w, h);
        super::super::review::save(&mut f, &root, &format!("{tag}-steps"));
        f.click("调整手动步骤");
        f.assert_window(690., 314.);
        f.surface = Offscreen::new(w.min(690.), h.min(314.), 1.)
            .unwrap()
            .with_buffers(3);
        f.frame();
        f.click("第 1 步 · 逐行修剪 · 下移");
        super::super::review::save(&mut f, &root, &format!("{tag}-order"));
        f.click("应用并重算");
        wait_preview(&mut f);
        f.surface = Offscreen::new(w, h, 1.).unwrap().with_buffers(3);
        f.frame();
        super::super::review::save(&mut f, &root, &format!("{tag}-result"));
    }
}
