//! Drive real CPUI frames while holding only the coordinator pump. The
//! isolated SQL owner remains free to admit or cancel the frozen change.
use super::*;

const SIZES: [(f32, f32); 3] = [(360., 324.), (768., 324.), (1244., 627.)];

fn pending_frame(f: &mut Fixture) {
    assert!(f.state().updating_rules());
    f.ctx.input.pointer = None;
    let out = f.ctx.frame(&mut f.surface, &mut f.shell);
    assert!(out.clipboard.is_none() && out.clipboard_image.is_none());
    let stats = cpui::isolation_stats();
    assert_eq!((stats.system_reads, stats.system_writes), (0, 0));
}

fn submitted(w: f32, h: f32) -> Fixture {
    let mut f = manager(768., 324., true);
    draft(&mut f, Spec::default());
    f.surface = Offscreen::new(w, h, 1.).unwrap().with_buffers(3);
    f.frame();
    f.frame();
    f.click("联测发布 · 整理网页链接");
    simulation(&mut f);
    let old = f.button("发布并启用");
    f.click("发布并启用");
    pending_frame(&mut f);
    assert!(f.exposed("正在确认规则变更") && !f.action(old, Action::Click));
    f
}

#[test]
fn t32_edited_sample_survives_the_publication_receipt_without_a_publish_button() {
    for (w, h) in SIZES {
        let mut f = submitted(w, h);
        assert!(f.action(f.button("名单样本"), Action::Click));
        pending_frame(&mut f);
        assert!(f.exposed("One") && f.state().simulation().is_none());
        settled(&mut f);
        assert!(f.exposed("One") && f.state().simulation().is_none());
        assert!(
            !f.ctx.accessibility().nodes.iter().any(|(_, node)| {
                node.label() == Some("发布并启用") && !node.is_disabled()
            })
        );
        simulation(&mut f);
        assert!(!f.state().simulation().unwrap().positive);
        untouched(&f);
    }
}

#[test]
fn t31_editor_while_publishing_keeps_its_text_until_an_explicit_draft_save() {
    for (w, h) in SIZES {
        let mut f = submitted(w, h);
        assert!(f.action(f.button("返回编辑"), Action::Click));
        pending_frame(&mut f);
        assert!(f.action(f.control(Role::TextInput, "规则名称"), Action::Focus));
        pending_frame(&mut f);
        f.ctx.input.push_shortcut(Shortcut::command('a'));
        pending_frame(&mut f);
        f.ctx.input.text.push_str("下一份草稿");
        pending_frame(&mut f);
        assert!(f.exposed("下一份草稿"));
        settled(&mut f);
        assert!(f.exposed("下一份草稿"));
        let old = f.state().rules().record(1).unwrap().clone();
        assert!(
            old.draft
                .as_ref()
                .is_none_or(|spec| spec.name != "下一份草稿")
        );
        applied(&mut f, "保存草稿");
        let new = f.state().rules().record(1).unwrap();
        assert!(new.versions == old.versions && new.active == old.active);
        assert_eq!(new.draft.as_ref().unwrap().name, "下一份草稿");
        untouched(&f);
    }
}
