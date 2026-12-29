//! Optional release-level measurements on a disposable, private Linux X11
//! display. The parent never connects to a display or touches a clipboard.
//! The test binary and Cliploom itself are distinct processes, as is the
//! editor (xclip). None of the instrumentation is a shipping dependency.
#[cfg(target_os = "linux")]
#[path = "desktop/bench.rs"]
mod bench;

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    use std::{env, process::Command};
    let mode = env::args().nth(1);
    match mode.as_deref() {
        Some("--smoke" | "--baseline" | "--pressure") => {
            let long = mode.as_deref() == Some("--baseline");
            let status = Command::new("xvfb-run")
                .args([
                    "-a",
                    "-s",
                    "-screen 0 1280x800x24 -nolisten tcp",
                    "timeout",
                    if long { "2600" } else { "90" },
                ])
                .arg(env::current_exe().unwrap())
                .arg("--child")
                .env("CLIPLOOM_TEST_RUN", mode.unwrap().trim_start_matches("--"))
                .env_remove("DISPLAY")
                .env_remove("XAUTHORITY")
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("WAYLAND_SOCKET")
                .env_remove("DBUS_SESSION_BUS_ADDRESS")
                .env_remove("XMODIFIERS")
                .status()
                .expect("xvfb-run and timeout required");
            assert!(status.success(), "desktop suite failed {status}");
        }
        Some("--child") => {
            let auth = env::var("XAUTHORITY").unwrap();
            let mode = env::var("CLIPLOOM_TEST_RUN").unwrap();
            assert!(
                matches!(mode.as_str(), "smoke" | "baseline" | "pressure")
                    && env::var("DISPLAY").unwrap().starts_with(':')
                    && auth.contains("/xvfb-run.")
                    && auth.ends_with("/Xauthority")
                    && env::var_os("WAYLAND_DISPLAY").is_none()
            );
            if mode == "pressure" {
                bench::pressure::run()
            } else {
                bench::run(mode == "baseline")
            }
        }
        _ => println!(
            "desktop_x11 skipped. Pass --smoke, --pressure or --baseline for a dedicated Xvfb instance."
        ),
    }
}
