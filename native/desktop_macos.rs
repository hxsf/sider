//! Named modes use in-process commands and a fresh, unique pasteboard.
//! Only the separate, double opt-in hotkey probe registers global shortcuts.
//! No general-board access, keystrokes, AX probes or instance handoff.
#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(all(target_os = "macos", not(test)))]
compile_error!("desktop_macos requires Cargo's test-only configuration");

#[cfg(target_os = "macos")]
use {
    cliploom::{engine, model, picture, platform::*, runtime},
    driver::{Desktop, FIRST, SECOND},
    std::sync::Arc,
};

#[cfg(target_os = "macos")]
#[path = "platform/macos/board.rs"]
mod board;
#[cfg(target_os = "macos")]
mod brand;
#[cfg(target_os = "macos")]
#[path = "desktop_macos/driver.rs"]
mod driver;
#[cfg(target_os = "macos")]
#[path = "desktop_macos/hotkey.rs"]
mod hotkey;
#[cfg(target_os = "macos")]
#[path = "platform/macos/notice.rs"]
mod notice;
#[cfg(target_os = "macos")]
#[path = "platform/macos/ownership.rs"]
mod ownership;
#[cfg(target_os = "macos")]
#[path = "desktop_macos/receiver.rs"]
mod receiver;
#[cfg(target_os = "macos")]
mod shell;
#[cfg(target_os = "macos")]
#[allow(
    unused_imports,
    reason = "libtest cases do not run in the standalone harness"
)]
mod ui;

#[cfg(target_os = "macos")]
fn main() {
    use std::env;
    let args: Vec<_> = env::args_os().skip(1).collect();
    if env::var("CLIPLOOM_TEST_MACOS_PASTEBOARD").as_deref() != Ok("named-only") {
        println!("SKIP desktop_macos (named-only opt-in required)");
        return;
    }
    if matches!(args.as_slice(), [arg] if arg == "--isolated-hotkey") {
        if env::var("CLIPLOOM_DISPOSABLE_DESKTOP").as_deref() != Ok("1") {
            println!("SKIP desktop_macos (disposable desktop required)");
            return;
        }
        return hotkey::probe();
    }
    if matches!(args.as_slice(), [arg] if arg == "--named-notice") {
        return notice::probe();
    }
    if matches!(args.as_slice(), [arg] if arg == "--named-external") {
        return board::Private::verify_external();
    }
    if matches!(args.as_slice(), [arg] if arg == "--named-receiver") {
        return receiver::verify_peer();
    }
    let mode = match args.as_slice() {
        [arg] if arg == "--named-smoke" => Some(driver::Mode::Smoke),
        [arg] if arg == "--named-flow" => Some(driver::Mode::Flow),
        [arg] if arg == "--named-placement" => Some(driver::Mode::Placement),
        [arg] if arg == "--named-rule-shelf" => Some(driver::Mode::RuleShelf),
        [arg] if arg == "--named-missed" => Some(driver::Mode::Missed),
        [arg] if arg == "--named-first" => Some(driver::Mode::First),
        [arg] if arg == "--named-quick" => Some(driver::Mode::Quick),
        [arg] if arg == "--named-round" => Some(driver::Mode::Round),
        _ => None,
    };
    if let Some(mode) = mode {
        driver::run(mode);
    } else {
        println!("SKIP desktop_macos (requires named-only and one explicit test mode)");
    }
}
