#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]
//! Cliploom M0. A single native event loop owns every window and OS registration.
mod brand;
#[cfg(test)]
mod offscreen;
mod shell;
mod ui;

use cliploom::instance::Instance;
#[cfg(not(test))]
use cliploom::platform::Desktop;
#[cfg(test)]
use offscreen::Desktop;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The one-shot reader can only process a private, parent-granted request.
    // It never enters CPUI, registers keys or activates the existing instance.
    #[cfg(target_os = "windows")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--m0-read-once")) {
        std::process::exit(if cliploom::platform::capture_child() {
            0
        } else {
            1
        });
    }
    let Some(instance) = Instance::enter()? else {
        return Ok(());
    };
    cpui::enable_input_isolation();
    let counters = std::env::args_os().any(|arg| arg == "--m0-counters");
    cpui::run(
        shell::options("Cliploom"),
        shell::Shell::new(Some(instance), counters),
    )?;
    Ok(())
}
