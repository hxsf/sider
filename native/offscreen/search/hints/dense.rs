//! U12 compact, with the desktop's actual font metrics. The accessibility
//! value alone cannot tell an intact label from a drawn ellipsis.
use super::*;
use cpui::{Font, FontSet, FontSystem, FontWeight};

fn two_columns(repeats: usize) -> Fixture {
    let mut f = Fixture::new_library(410., 324.);
    f.click("在本机保留历史");
    f.wait(|s| s.primed() && !s.is_saving());
    f.toggle();
    offer(&mut f, "Delta.exe", "脚本输出\n今天的任务已完成");
    // Keep the source hit alongside the maximum run of ordinary records.
    if repeats == 1000 {
        f.toggle();
        f.click("收藏第 1 条");
        f.wait(|s| s.saved_count() == 1 && !s.is_saving());
        f.toggle();
    }
    let long = long_note();
    for _ in 0..repeats {
        offer(&mut f, "PowerShell", &long);
    }
    f.toggle();
    type_query(&mut f, "delta");
    assert_eq!(f.state().matching().len(), 2);
    assert_eq!(f.state().repeat_count(f.state().matching()[0]), repeats);
    f
}

fn check(f: &Fixture, repeats: usize, numbered: bool) {
    let tree = f.ctx.accessibility();
    let fonts = FontSystem::new(&FontSet::default()).unwrap();
    let font = Font::ui(12.).weight(FontWeight::MEDIUM);
    let key = Font::ui(13.).weight(FontWeight::MEDIUM);
    for (slot, hint, short) in [('1', BODY, "全文"), ('2', SOURCE, "来源")] {
        let caption = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(hint))
            .unwrap();
        let bounds = caption.1.bounds().unwrap();
        let actual = format!("{} 选中", Shortcut::command(slot));
        // On Mac also charge the extra width of the Ctrl caption. The native
        // Windows run checks the real layout without a platform adjustment.
        let extra = (fonts.measure(key, &format!("Ctrl+{slot} 选中"))
            - fonts.measure(key, &actual))
        .max(0.);
        let need = fonts.measure(font, short);
        assert!(
            bounds.width() as f32 - extra >= need - 0.5,
            "{hint} needs {need}pt, measured {:?} less {extra}pt",
            bounds.width()
        );
        assert_eq!(caption.1.value(), Some(short));
        let keycap = tree.nodes.iter().find(|(_, n)| n.value() == Some(&actual));
        assert_eq!(keycap.is_some(), numbered);
        if let Some((_, keycap)) = keycap {
            let rect = keycap.bounds().unwrap();
            assert!(rect.width() as f32 >= fonts.measure(key, &actual) - 0.5);
            assert!(rect.height() < 24. && rect.x1 <= if slot == '1' { 198. } else { 398. });
        }
        assert!(f.exposed(&format!("本屏第 {slot} 张")));
        if slot == '1' {
            let count = format!("×{repeats}");
            let (_, node) = tree
                .nodes
                .iter()
                .find(|(_, n)| n.value() == Some(&count))
                .unwrap();
            let rect = node.bounds().unwrap();
            assert!(rect.y0 >= bounds.y1 - 0.5 && rect.height() <= 16.);
            assert!(rect.width() as f32 - extra >= fonts.measure(Font::ui(12.), &count) - 0.5);
        }
    }
}

#[test]
fn two_columns_keep_complete_hints_and_the_same_favorite_hit_area() {
    let mut f = two_columns(2);
    check(&f, 2, false);
    let star = f.button("收藏第 1 条");
    let bounds = |f: &Fixture| {
        f.ctx
            .accessibility()
            .nodes
            .iter()
            .find(|(id, _)| *id == star)
            .unwrap()
            .1
            .bounds()
            .unwrap()
    };
    let before = bounds(&f);
    f.key(InputKey::Enter);
    f.wait(|s| s.selected_row().is_some());
    check(&f, 2, true);
    let after = bounds(&f);
    assert!(
        (before.x0 - after.x0).abs() <= 1.,
        "{before:?} -> {after:?}"
    );
    f.ctx.input.push_shortcut(Shortcut::command('2'));
    f.frame();
    assert_eq!(f.state().selected.entry(), Some(f.state().matching()[1]));
    let first = f.state().matching()[0];
    f.click("收藏第 1 条");
    f.wait(|s| s.saved_count() == 1 && !s.is_saving() && s.results_ready());
    assert!(f.state().row(first).unwrap().favorite);
    untouched(&f, 3);
}

#[test]
#[ignore = "exports two-column result cards, including 1000 actual copies, to a fresh CLIPLOOM_DENSE_REVIEW directory"]
fn export_dense() {
    use crate::offscreen::review::save;
    let dir = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_DENSE_REVIEW").unwrap());
    std::fs::create_dir(&dir).unwrap();
    for repeats in [2, 1000] {
        let mut f = two_columns(repeats);
        save(&mut f, &dir, &format!("dense-{repeats}-focused"));
        check(&f, repeats, false);
        f.key(InputKey::Enter);
        f.wait(|s| s.selected_row().is_some());
        save(&mut f, &dir, &format!("dense-{repeats}-selected"));
        check(&f, repeats, true);
    }
}
