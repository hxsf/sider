//! Window lifecycle shared by the native application and isolated desktop tests.
use crate::{
    Desktop,
    ui::{self, Panel},
};
use cliploom::{instance::Instance, session::Session};
use cpui::{App, AppControl, Options, Ui, Window};

/// Only the Windows shelf follows the system's application appearance.
/// Keep the shared theme fixed for all other panels and their popups.
pub(crate) fn dark_shelf(ui: &Ui<'_>) -> bool {
    cfg!(windows) && ui.system_dark()
}

pub(crate) fn options(title: &str) -> Options {
    Options::new(title)
        // CPUI draws these windows synchronously on creation, before
        // App::update. Wait for a session to populate the first frame.
        .visible(!cfg!(any(target_os = "macos", windows)))
        .locale(cpui::Locale::zh_cn())
        .size(1000, 460)
        .decorations(false)
        // AppKit needs alpha all the way through the window and IOSurface.
        // Keep the Windows surface opaque so DWM can round its outer frame.
        .transparent(cfg!(target_os = "macos"))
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
    startup_checked: bool,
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
            "M0 transitions={} ui_passes={} hidden_passes={} resets={} widget_reads={} widget_writes={} adapter_reads={} adapter_writes={} dropped={} verified_writes={} dispatched={} send_unknown={} before_session={} initial_tray={} initial_panel_key={} send_attempts={} after_save={} after_paste={}",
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
            u8::from(self.initial_panel_key),
            s.send_attempt_count,
            s.save_count(),
            s.sent_count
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
        let pending = app.pending_panel_input(Window::MAIN)
            || s.awaiting_card_release() && app.pending_card_input(Window::MAIN);
        s.pump_with_pending_input(pending);
        // A real profile decides its initial registration asynchronously.
        // Keep the original counter format and never time a later recovery.
        if let Some(m) = &mut self.metrics
            && !m.startup_checked
            && !s.library_loading()
            && !s.quit
        {
            m.startup_checked = true;
            m.initial_tray = s.tray();
            m.initial_panel_key = s.panel_key.is_some();
            #[cfg(any(target_os = "macos", windows))]
            if !s.library_blocked() {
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
            // Never keep the old page exposed while waiting for the single
            // storage owner. The OS quit path below is not vetoed.
            if s.take_reset() {
                self.panel.clear();
            }
            if app.is_window_visible(Window::MAIN) {
                app.hide_window(Window::MAIN);
            }
            if !s.settle_exit() {
                return;
            }
            if let Some(m) = self.metrics.take() {
                m.report(s)
            }
            app.quit();
            return;
        }
        self.panel.prepare_icons(s, || app.waker());
        let showing = app.is_window_visible(Window::MAIN);
        s.settle_panel_activation(showing);
        if !showing && !s.visible {
            s.take_copy_feedback();
            s.show_pending_notice();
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

#[cfg(test)]
#[test]
fn shelf_appearance_tracks_the_system_without_changing_the_shared_palette() {
    struct Probe(bool);
    impl App for Probe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            assert!(!ui.theme().is_dark());
            assert_eq!(ui.system_dark(), self.0);
            assert_eq!(dark_shelf(ui), cfg!(windows) && self.0);
            ui.with_theme(cpui::Theme::dark(), |ui| {
                assert!(ui.theme().is_dark());
                assert_eq!(ui.system_dark(), self.0);
                assert_eq!(dark_shelf(ui), cfg!(windows) && self.0);
            });
        }
    }

    cpui::enable_input_isolation();
    let options = options("Synthetic appearance");
    let mut ctx = cpui::Context::new(options.themes.0);
    ctx.set_themes(options.themes.0, options.themes.1);
    let mut surface = cpui::Offscreen::new(80., 36., 1.).unwrap();
    for dark in [false, true, false] {
        ctx.set_system_dark(dark);
        assert!(ctx.frame(&mut surface, &mut Probe(dark)).drawn);
    }
    ctx.set_system_dark(true);
    ctx.reset_private_state();
    assert!(ctx.frame(&mut surface, &mut Probe(true)).drawn);
}

// The bin's test-only Desktop is an in-memory fixture. Exercise the real
// root panels with the same alpha mode as the AppKit presenter.
#[cfg(all(test, target_os = "macos"))]
#[test]
fn panel_frames_clear_each_outer_corner_at_both_backing_scales() {
    use cliploom::session::Recording;
    use cpui::{Context, Offscreen, Waker};

    cpui::enable_input_isolation();
    let options = options("Synthetic panel");
    assert!(options.transparent && !options.decorations);
    for scale in [1., 2.] {
        let mut shell = Shell::new(None, false);
        shell.session = Some(Session::start(Waker::new(|| {}), None).unwrap());
        let mut ctx = Context::new(ui::theme());
        ctx.set_locale(cpui::Locale::zh_cn());
        for (w, h) in [(940., 520.), (1920., 324.), (920., 584.)] {
            let mut surface = Offscreen::new_transparent(w, h, scale).unwrap();
            assert!(ctx.frame(&mut surface, &mut shell).drawn);
            let image = surface.snapshot();
            let width = image.width as usize;
            let height = image.height as usize;
            let alpha = |x: usize, y: usize| image.pixels[y * width + x] >> 24;
            let corners = |d: usize| {
                let (r, b) = (width - 1 - d, height - 1 - d);
                [alpha(d, d), alpha(r, d), alpha(r, b), alpha(d, b)]
            };
            assert_eq!(corners(0), [0; 4]);
            assert_eq!(corners(3 * scale as usize), [0; 4]);
            assert_eq!(corners(9 * scale as usize), [255; 4]);
            assert_eq!(alpha(width / 2, height / 2), 255);
            let s = shell.session.as_mut().unwrap();
            if s.recording == Recording::Off {
                s.set_recording(Recording::On);
            } else {
                s.show_settings();
            }
        }
    }
}
