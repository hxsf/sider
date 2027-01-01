//! U26. The worker may finish the write before the coordinator accepts its
//! receipt. Render the production panel in precisely that interval.
use super::*;
use cliploom::engine::Receipt;

const KEEP: &str = "返回并保留当前内容";
const REPLACE: &str = "覆盖并仅复制";
const OLD: &str = "上次保留的文本";

fn armed(w: f32, h: f32) -> Fixture {
    let mut f = conflict_without_actions(w, h);
    f.click("仅复制旧结果…");
    assert_eq!(f.state().screen, Screen::ConfirmReplace);
    assert_eq!(f.ctx.accessibility().focus, f.button(KEEP));
    assert!(f.exposed(OLD) && !f.exposed(NEW));
    f
}

fn successful_write_before_receipt(f: &mut Fixture) {
    f.board.0.lock().unwrap().expected_mode = WriteMode::ReplaceOld;
    f.click(REPLACE);
    // Do not pump: the acknowledgement cannot be consumed while we wait
    // for the worker's metadata verification of this one in-memory write.
    let deadline = Instant::now() + Duration::from_secs(5);
    while f.state().verified_writes() == 0 {
        thread::park_timeout(
            deadline
                .checked_duration_since(Instant::now())
                .expect("no verified replacement"),
        );
    }
    assert_eq!(f.board.0.lock().unwrap().data.text, OLD);
    draw_before_receipt(f);
}

fn draw_before_receipt(f: &mut Fixture) {
    assert!(f.state().busy() && f.state().selected.ready().is_none());
    assert_eq!(f.state().screen, Screen::ConfirmReplace);
    let out = f.ctx.frame(&mut f.surface, &mut f.shell);
    assert!(out.drawn && out.clipboard.is_none() && out.clipboard_image.is_none());
    assert!(f.state().busy());
}

#[test]
fn an_in_flight_replacement_never_announces_a_rejection_or_success_early() {
    for (w, h) in [
        (768., 324.),
        (360., 300.),
        (768., 507.),
        (850., 440.),
        (920., 507.),
    ] {
        let mut f = armed(w, h);
        let old = f.button(REPLACE);
        successful_write_before_receipt(&mut f);
        assert!(
            !f.exposed("确认已失效") && !f.exposed("本次没有写入"),
            "{w}x{h}: verified_writes={}, expired={}, claimed_no_write={}",
            f.state().verified_writes(),
            f.exposed("确认已失效"),
            f.exposed("本次没有写入")
        );
        assert!(f.exposed("正在核对剪贴板") && !f.exposed("已复制"));
        assert!(!f.exposed(OLD) && !f.exposed(NEW) && !f.action(old, Action::Click));
        f.wait(|s| !s.busy());
        assert_eq!(f.state().screen, Screen::Cards);
        assert_eq!(f.state().message, Some(Receipt::Copied.summary()));
        assert!(!f.action(old, Action::Click));
        assert_eq!(f.state().stats(), (2, 1, 0));
        assert_eq!(f.state().send_attempt_count, 0);
    }
}

#[test]
fn rejection_is_only_shown_after_the_receipt_and_never_retried() {
    for (w, h) in [(768., 324.), (920., 507.)] {
        let mut f = armed(w, h);
        let old = f.button(REPLACE);
        {
            let mut board = f.board.0.lock().unwrap();
            board.expected_mode = WriteMode::ReplaceOld;
            board.reject_next_write = Some(Fault::Busy);
        }
        f.click(REPLACE);
        draw_before_receipt(&mut f);
        assert!(f.exposed("正在核对剪贴板") && !f.exposed(Fault::Busy.message()));
        assert!(!f.exposed("确认已失效") && !f.exposed("本次没有写入"));
        f.wait(|s| !s.busy());
        assert_eq!(f.state().screen, Screen::Cards);
        assert!(f.exposed(Fault::Busy.message()) && !f.exposed("已复制"));
        assert!(!f.action(old, Action::Click));
        assert_eq!(f.state().stats(), (2, 1, 0));
        assert_eq!(f.state().verified_writes(), 0);
        assert_eq!(f.state().send_attempt_count, 0);
        assert_eq!(f.board.0.lock().unwrap().data.text, NEW);
    }
}

#[test]
fn a_new_generation_before_or_after_the_write_never_inherits_the_confirmation() {
    for (w, h) in [(768., 324.), (360., 300.), (920., 507.)] {
        for written in [false, true] {
            let mut f = armed(w, h);
            let old = f.button(REPLACE);
            if written {
                successful_write_before_receipt(&mut f);
            } else {
                f.press(old);
            }
            {
                let mut board = f.board.0.lock().unwrap();
                board.generation += 1;
                board.data = Payload::plain("unrelated third copy");
                board.own = false;
            }
            if written {
                f.wait(|s| !s.busy());
                assert_eq!(f.state().screen, Screen::Cards);
                assert_eq!(f.state().message, Some(Receipt::Replaced.summary()));
                assert!(!f.exposed("已复制"));
            } else {
                f.release();
                f.frame();
                assert_eq!(f.state().screen, Screen::Conflict);
                assert!(!f.exposed("正在核对剪贴板") && !f.exposed("unrelated third copy"));
                f.button("返回历史并刷新");
            }
            assert!(!f.action(old, Action::Click));
            assert_eq!(f.state().stats().1, usize::from(written));
            assert_eq!(f.state().send_attempt_count, 0);
            assert_eq!(f.board.0.lock().unwrap().data.text, "unrelated third copy");
        }
    }
}

#[test]
#[ignore = "exports isolated U26 confirmation and pending receipt frames"]
fn export_pending_replacement() {
    let path = std::path::PathBuf::from(std::env::var_os("CLIPLOOM_CONFIRM_REVIEW").unwrap());
    std::fs::create_dir(&path).unwrap();
    for (name, w, h) in [
        ("compact", 768., 324.),
        ("small", 360., 300.),
        ("guest", 768., 507.),
        ("wide", 920., 507.),
    ] {
        let mut f = armed(w, h);
        crate::offscreen::review::save_current(&f, &path, &format!("{name}-confirm"));
        successful_write_before_receipt(&mut f);
        crate::offscreen::review::save_current(&f, &path, &format!("{name}-pending"));
        f.wait(|s| !s.busy());
        assert_eq!(f.state().stats(), (2, 1, 0));
    }
}
