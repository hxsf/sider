#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]
//! Cliploom M0. A single native event loop owns every window and OS registration.
mod brand;
#[cfg(test)]
mod offscreen;
mod ui;

#[cfg(not(test))]
use cliploom::platform::Desktop;
use cliploom::{instance::Instance, session::Session};
use cpui::{App, AppControl, Options, Ui, Window};
#[cfg(test)]
use offscreen::Desktop;
use ui::Panel;

struct Shell {
    instance: Option<Instance>,
    session: Option<Session<Desktop>>,
    panel: Panel,
    metrics: Option<Metrics>,
}

// Opt-in test evidence. Never record input values, selections, app names,
// timestamps, OS handles or clipboard generations. The shipping default is off.
#[derive(Default)]
struct Metrics {
    visible: bool,
    passes: u64,
    hidden_passes: u64,
    transitions: u64,
}
impl Metrics {
    fn visibility(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.transitions += 1;
        }
    }
    fn report(&self, s: &Session<Desktop>) {
        use std::io::Write;
        let iso = cpui::isolation_stats();
        let verified = s.verified_writes();
        let (reads, writes, missed) = s.stats();
        let _ = writeln!(
            std::io::stdout(),
            "M0 transitions={} ui_passes={} hidden_passes={} resets={} widget_reads={} widget_writes={} adapter_reads={} adapter_writes={} dropped={} verified_writes={} dispatched={} send_unknown={}",
            self.transitions,
            self.passes,
            self.hidden_passes,
            iso.resets,
            iso.system_reads,
            iso.system_writes,
            reads,
            writes,
            missed,
            verified,
            s.sent_count,
            s.send_unknown_count
        );
    }
}

impl App for Shell {
    fn private_scope(&self, _: Window) -> u64 {
        self.session.as_ref().map_or(0, |s| self.panel.scope(s))
    }
    fn update(&mut self, app: &mut AppControl<'_>) {
        if self.session.is_none() {
            match Session::start(app.waker(), self.instance.take()) {
                Ok(s) => self.session = Some(s),
                Err(_) => {
                    eprintln!("Cliploom could not start its workers.");
                    app.quit();
                    return;
                }
            }
        }
        let s = self.session.as_mut().unwrap();
        s.pump_with_pending_input(app.pending_panel_input(Window::MAIN));
        if app.reopened() && !s.quit {
            s.native_event(cliploom::platform::NativeEvent::Show)
        }
        if let Some(m) = &mut self.metrics {
            m.visibility(s.visible);
        }
        if s.quit {
            if let Some(m) = self.metrics.take() {
                m.report(s)
            }
            app.quit();
            return;
        }
        let reset = s.take_reset();
        let raise = s.take_raise();
        let showing = app.is_window_visible(Window::MAIN);
        if reset || !s.visible {
            self.panel.clear();
            if showing {
                app.hide_window(Window::MAIN)
            }
            if reset && showing && s.visible {
                // The runner applies hide and scrubs the old frame after update.
                // Do not unhide AppKit until that has actually happened.
                s.wake();
                return;
            }
        }
        if s.visible && (reset || !showing || raise) {
            s.prepare_show();
            app.focus_window(Window::MAIN)
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(m) = &mut self.metrics {
            m.passes += 1;
            if !m.visible {
                m.hidden_passes += 1
            }
        }
        if let Some(s) = self.session.as_mut()
            && s.visible
        {
            self.panel.draw(ui, s)
        }
    }

    fn quit_requested(&mut self, _: Window) -> bool {
        if let Some(s) = self.session.as_mut() {
            s.stop();
            if let Some(m) = self.metrics.take() {
                m.report(s)
            }
        }
        true
    }
    fn close_requested(&mut self, _: Window) -> bool {
        if let Some(s) = self.session.as_mut() {
            s.request_hide();
            false
        } else {
            true
        }
    }
}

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
    let options = Options::new("Cliploom")
        .locale(cpui::Locale::zh_cn())
        .size(1120, 380)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .theme(ui::theme())
        .icon(ui::logo().clone());
    let metrics = std::env::args_os()
        .any(|arg| arg == "--m0-counters")
        .then(Metrics::default);
    cpui::run(
        options,
        Shell {
            instance: Some(instance),
            session: None,
            panel: Panel::default(),
            metrics,
        },
    )?;
    Ok(())
}
