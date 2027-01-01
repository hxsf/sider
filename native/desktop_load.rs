//! T08 native window harness. Never launched from the application or an
//! ordinary test run. Requires both an isolated-guest opt-in and an exact mode.
#[cfg(not(any(target_os = "macos", windows)))]
fn main() {}
#[cfg(all(any(target_os = "macos", windows), not(test)))]
compile_error!("desktop_load is test-only");

#[cfg(any(target_os = "macos", windows))]
mod brand;
#[cfg(any(target_os = "macos", windows))]
#[path = "desktop_load/driver.rs"]
mod driver;
#[cfg(any(target_os = "macos", windows))]
#[path = "desktop_load/fixture.rs"]
mod fixture;
#[cfg(any(target_os = "macos", windows))]
#[path = "desktop_load/platform.rs"]
mod platform;
#[cfg(any(target_os = "macos", windows))]
#[path = "desktop_load/samples.rs"]
mod samples;
#[cfg(any(target_os = "macos", windows))]
mod shell;
#[cfg(any(target_os = "macos", windows))]
#[allow(
    unused_imports,
    reason = "libtest functions are not run by this standalone harness"
)]
mod ui;
#[cfg(any(target_os = "macos", windows))]
use fixture::Desktop;

#[cfg(any(target_os = "macos", windows))]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if std::env::var("CLIPLOOM_DISPOSABLE_DESKTOP").as_deref() != Ok("1") {
        println!("SKIP desktop_load (disposable desktop required)");
        return;
    }
    match args.as_slice() {
        [mode] if mode == "--quick" => driver::run(driver::Mode::Quick, 1),
        [mode] if mode == "--mixed" && cfg!(debug_assertions) => {
            panic!("mixed measurement requires release")
        }
        [mode] if mode == "--mixed" => driver::run(driver::Mode::Mixed, 1),
        [mode] if mode == "--burst" && !cfg!(debug_assertions) => {
            driver::run(driver::Mode::Burst, 1)
        }
        [mode, _] if (mode == "--round" || mode == "--first") && cfg!(debug_assertions) => {
            panic!("formal measurement requires release");
        }
        [mode, n]
            if (mode == "--round" || mode == "--first")
                && matches!(n.to_str(), Some("1" | "2" | "3")) =>
        {
            let mode = if mode == "--first" {
                driver::Mode::First
            } else {
                driver::Mode::Round
            };
            driver::run(mode, n.to_str().unwrap().parse().unwrap())
        }
        _ => println!(
            "SKIP desktop_load (use --quick, --burst, --mixed, --first or --round 1, 2, 3)"
        ),
    }
}
