//! Window lifecycle shared by the native application and isolated desktop tests.
use crate::{
    Desktop,
    ui::{self, Panel},
};
use cliploom::{instance::Instance, session::Session};
use cpui::{App, AppControl, Options, Ui, Window};

pub(crate) fn options(title: &str) -> Options {
    Options::new(title)
        // CPUI draws these windows synchronously on creation, before
        // App::update. Wait for a session to populate the first frame.
        .visible(!cfg!(any(target_os = "macos", windows)))
        .locale(cpui::Locale::zh_cn())
        .size(1000, 460)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .theme(ui::theme())
        .icon(ui::logo().clone())
}

pub(crate) struct Shell {
    instance: Option<Instance>,
    pub(crate) session: Option<Session<Desktop>>,
    pub(crate) panel: Panel,
    metrics: Option<Metrics>,
}

impl Shell {
    pub(crate) fn new(instance: Option<Instance>, counters: bool) -> Self {
        Self {
            instance,
            session: None,
            panel: Panel::default(),
            metrics: counters.then(Metrics::default),
        }
    }
}

// Opt-in test evidence. Never record input values, selections, app names,
// timestamps, OS handles or clipboard generations. The shipping default is off.
#[derive(Default)]
struct Metrics {
    visible: bool,
    passes: u64,
    hidden_passes: u64,
    transitions: u64,
    before_session: u64,
    initial_tray: bool,
    initial_panel_key: bool,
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
            "M0 transitions={} ui_passes={} hidden_passes={} resets={} widget_reads={} widget_writes={} adapter_reads={} adapter_writes={} dropped={} verified_writes={} dispatched={} send_unknown={} before_session={} initial_tray={} initial_panel_key={}",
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
            s.send_unknown_count,
            self.before_session,
            u8::from(self.initial_tray),
            u8::from(self.initial_panel_key)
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
                Ok(s) => {
                    if let Some(m) = &mut self.metrics {
                        m.initial_tray = s.tray();
                        m.initial_panel_key = s.panel_key.is_some();
                        #[cfg(any(target_os = "macos", windows))]
                        {
                            // Cold start is timed by the caller. This marker
                            // means registrations completed, not a visible frame.
                            use std::io::Write;
                            let mut out = std::io::stdout().lock();
                            let _ = writeln!(
                                out,
                                "M0_READY tray={} panel_key={} recording_off={}",
                                u8::from(m.initial_tray),
                                u8::from(m.initial_panel_key),
                                u8::from(s.recording == cliploom::session::Recording::Off)
                            );
                            let _ = out.flush();
                        }
                    }
                    self.session = Some(s)
                }
                Err(_) => {
                    eprintln!("Cliploom could not start its workers.");
                    app.quit();
                    return;
                }
            }
        }
        let s = self.session.as_mut().unwrap();
        let pending = app.pending_panel_input(Window::MAIN);
        s.pump_with_pending_input(pending);
        if app.reopened() && !s.quit {
            s.native_event(cliploom::platform::NativeEvent::Show)
        }
        if app.reopened() || app.panel_copy_interrupted(Window::MAIN) || pending {
            s.cancel_copy_dismissal();
        }
        s.settle_copy_dismissal(app.panel_confirmation_down(Window::MAIN));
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
        let showing = app.is_window_visible(Window::MAIN);
        s.settle_panel_activation(showing);
        if !showing && !s.visible && s.take_copy_feedback() {
            s.show_copy_feedback();
        }
        let reset = s.take_reset();
        let raise = s.take_raise();
        if reset || !s.visible {
            self.panel.clear();
            if showing {
                app.hide_window(Window::MAIN);
                // One update after CPUI has applied the hide, even on a quiet desktop.
                s.wake();
            }
            if reset && showing && s.visible {
                // The runner applies hide and scrubs the old frame after update.
                // Do not unhide AppKit until that has actually happened.
                return;
            }
        }
        if s.visible && (reset || !showing || raise) {
            s.prepare_show();
            // The native test driver shows only its own non-activating window.
            #[cfg(test)]
            app.show_window(Window::MAIN);
            #[cfg(not(test))]
            app.focus_window(Window::MAIN);
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(m) = &mut self.metrics {
            m.passes += 1;
            if self.session.is_none() {
                m.before_session += 1;
            }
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
