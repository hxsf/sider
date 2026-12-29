//! cargo test --test cpui_x11 -- --isolated
//! Only this opt-in runs a separate Xvfb display. The normal suite and all
//! non-Linux builds skip this program without connecting to any display.
//! CPUI needs the real main thread, hence the harness-free test executable.
#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    use std::{env, process::Command};
    match env::args().nth(1).as_deref() {
        Some("--isolated") => {
            let status = Command::new("xvfb-run")
                .args([
                    "-a",
                    "-s",
                    "-screen 0 1280x800x24 -nolisten tcp",
                    "timeout",
                    "30",
                ])
                .arg(env::current_exe().unwrap())
                .arg("--private-child")
                .env("CLIPLOOM_CHILD", "xvfb")
                .env_remove("DISPLAY")
                .env_remove("XAUTHORITY")
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("WAYLAND_SOCKET")
                .env_remove("DBUS_SESSION_BUS_ADDRESS")
                .env_remove("XMODIFIERS")
                .status()
                .expect("xvfb-run with xclip and xdotool required");
            assert!(status.success(), "isolated X11 probe failed");
        }
        Some("--private-child") => {
            let auth = env::var("XAUTHORITY").unwrap();
            assert!(
                env::var("CLIPLOOM_CHILD").as_deref() == Ok("xvfb")
                    && env::var("DISPLAY").unwrap().starts_with(':')
                    && auth.contains("/xvfb-run.")
                    && auth.ends_with("/Xauthority")
                    && env::var_os("WAYLAND_DISPLAY").is_none()
            );
            isolated::run();
        }
        _ => println!("CPUI X11 probe skipped. Run cargo test --test cpui_x11 -- --isolated"),
    }
}

#[cfg(target_os = "linux")]
mod isolated {
    use cpui::{App, AppControl, IsolationStats, Key, Options, Ui, Waker, Window};
    use std::{
        io::Write,
        process::{Command, Stdio},
        sync::mpsc::{self, Receiver, Sender},
        thread,
        time::{Duration, Instant},
    };

    const NAME: &str = "Cliploom-X11-Isolation";
    const SAMPLE: &str = "synthetic-data";
    const SENTINEL: &[u8] = b"synthetic clipboard sentinel";

    enum Control {
        Hide,
        Show(bool),
        IgnorePaste(bool, Sender<()>),
        Delay(Sender<()>, Receiver<()>),
        Probe(Sender<Snapshot>),
        Quit,
    }
    #[derive(Debug, Default, Clone, Copy)]
    struct Actions {
        pastes: usize,
        ignored: usize,
        enters: usize,
        escapes: usize,
        spaces: usize,
        lefts: usize,
        backs: usize,
        clicks: [usize; 2],
        centers: [(u32, u32); 2],
    }
    #[derive(Debug)]
    struct Snapshot {
        bytes: usize,
        frames: usize,
        counters: IsolationStats,
        actions: Actions,
    }
    struct Field {
        input: String,
        focus: bool,
        controls: Receiver<Control>,
        started: Option<Sender<Waker>>,
        font_revision: Option<u64>,
        actions: Actions,
        buttons: bool,
        changed_scope: bool,
        place: bool,
        ignore: Option<(usize, bool)>,
        frames: usize,
    }
    impl App for Field {
        fn private_scope(&self, _: Window) -> u64 {
            u64::from(self.buttons) + u64::from(self.changed_scope) * 2
        }
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let revision = ui.font_system().revision();
            assert_eq!(*self.font_revision.get_or_insert(revision), revision);
            if std::mem::take(&mut self.place) {
                let screen = ui.monitor_at_physical(0., 0.).expect("Xvfb monitor");
                ui.set_window_position_on_monitor(screen, 213. / screen.scale, 169. / screen.scale);
            }
            if self.frames == 0 {
                let monitor = ui.monitor_at_physical(0., 0.).expect("Xvfb monitor");
                assert_eq!(ui.monitor_at_physical(1279., 799.), Some(monitor));
                assert_eq!(ui.monitor_at_physical(1280., 799.), None);
                assert_eq!(ui.monitor_at_physical(-1., 0.), None);
                assert_eq!(ui.monitor_at_physical(f32::NAN, 0.), None);
            }
            self.frames += 1;
            if let Some((before, switch)) = self.ignore
                && cpui::isolation_stats().blocked_reads > before
            {
                // Deliberately do not consume this pass. A relayout (including
                // a navigation) may not receive the stale intent.
                self.ignore = None;
                self.changed_scope |= switch;
                self.actions.ignored += 1;
                ui.request_repaint();
            } else {
                self.actions.pastes += usize::from(ui.take_isolated_paste());
                assert!(!ui.take_isolated_paste());
            }
            for key in &ui.input().keys {
                match key {
                    Key::Enter => self.actions.enters += 1,
                    Key::Escape => self.actions.escapes += 1,
                    Key::Space => self.actions.spaces += 1,
                    Key::Left => self.actions.lefts += 1,
                    Key::Backspace => self.actions.backs += 1,
                    _ => (),
                }
            }
            if self.buttons {
                for i in 0..2 {
                    let button = ui.button(["A", "B"][i]).w(120).response();
                    let r = button.rect();
                    self.actions.centers[i] = ((r.x + r.w / 2.) as u32, (r.y + r.h / 2.) as u32);
                    if button.clicked() {
                        self.actions.clicks[i] += 1
                    }
                    if i == 0 && std::mem::take(&mut self.focus) {
                        ui.focus(&button)
                    }
                }
                return;
            }
            let field = ui.text_input(&mut self.input).response();
            if field.submitted() {
                self.input = String::new();
                self.buttons = true;
                self.focus = true;
                return;
            }
            if std::mem::take(&mut self.focus) {
                ui.focus(&field)
            }
        }
        fn update(&mut self, app: &mut AppControl<'_>) {
            if let Some(tx) = self.started.take() {
                tx.send(app.waker()).unwrap()
            }
            while let Ok(control) = self.controls.try_recv() {
                match control {
                    Control::Hide => {
                        self.input = String::new();
                        self.focus = true;
                        app.hide_window(Window::MAIN)
                    }
                    Control::Show(place) => {
                        self.place = place;
                        app.show_window(Window::MAIN)
                    }
                    Control::IgnorePaste(switch, ready) => {
                        self.ignore = Some((cpui::isolation_stats().blocked_reads, switch));
                        let _ = ready.send(());
                    }
                    Control::Delay(started, resume) => {
                        let _ = started.send(());
                        let _ = resume.recv_timeout(Duration::from_secs(2));
                    }
                    Control::Probe(tx) => {
                        let _ = tx.send(Snapshot {
                            bytes: self.input.len(),
                            frames: self.frames,
                            counters: cpui::isolation_stats(),
                            actions: self.actions,
                        });
                    }
                    Control::Quit => app.quit(),
                }
            }
        }
    }

    fn drive(send: &impl Fn(Control)) {
        let xdo = |args: &[&str]| {
            let status = Command::new("xdotool").args(args).status().unwrap();
            assert!(status.success(), "xdotool failed");
        };
        let visible = |expected: bool| {
            let until = Instant::now() + Duration::from_secs(3);
            loop {
                let output = Command::new("xdotool")
                    .args(["search", "--onlyvisible", "--name", NAME])
                    .output()
                    .unwrap();
                let id = String::from_utf8(output.stdout).unwrap().trim().to_owned();
                if !id.is_empty() == expected {
                    return id;
                }
                assert!(
                    Instant::now() < until,
                    "window visibility transition timed out"
                );
                thread::sleep(Duration::from_millis(15));
            }
        };
        let stats = || {
            let (tx, rx) = mpsc::channel();
            send(Control::Probe(tx));
            let state = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert_eq!(state.counters.system_reads, 0);
            assert_eq!(state.counters.system_writes, 0);
            state
        };
        let wait = |check: &dyn Fn(&Snapshot) -> bool| {
            let until = Instant::now() + Duration::from_secs(2);
            loop {
                let state = stats();
                if check(&state) {
                    return state;
                }
                assert!(Instant::now() < until, "unexpected field state {state:?}");
                thread::sleep(Duration::from_millis(15));
            }
        };
        let window = visible(true);
        let position = || {
            let output = Command::new("xdotool")
                .args(["getwindowgeometry", "--shell", &window])
                .output()
                .unwrap();
            assert!(output.status.success());
            let geometry = String::from_utf8(output.stdout).unwrap();
            let coordinate = |key| {
                geometry
                    .lines()
                    .find_map(|line| line.strip_prefix(key))
                    .unwrap()
                    .parse::<i32>()
                    .unwrap()
            };
            (coordinate("X="), coordinate("Y="))
        };
        xdo(&["windowfocus", "--sync", &window]);
        xdo(&["type", "--delay", "12", SAMPLE]);
        wait(&|s| s.bytes == SAMPLE.len());
        for chord in [
            "ctrl+a",
            "ctrl+v",
            "ctrl+alt+v",
            "ctrl+shift+v",
            "ctrl+super+v",
            "ctrl+c",
            "ctrl+x",
            "shift+Insert",
            "ctrl+Insert",
            "shift+Delete",
        ] {
            xdo(&["key", chord]);
        }
        let state = wait(&|s| s.counters.blocked_reads >= 5 && s.counters.blocked_writes >= 4);
        assert_eq!(state.bytes, SAMPLE.len());
        assert_eq!(state.actions.pastes, 1);
        for cycle in 1..=6 {
            let moved = (80 + cycle as i32, 62);
            xdo(&["windowmove", "--sync", &window, &moved.0.to_string(), "62"]);
            assert_eq!(position(), moved);
            send(Control::Hide);
            visible(false);
            let hidden = wait(&|s| s.counters.resets == cycle);
            assert_eq!(hidden.bytes, 0);
            xdo(&["key", "--window", &window, "a"]);
            xdo(&["key", "--window", &window, "ctrl+v"]);
            thread::sleep(Duration::from_millis(75));
            assert_eq!(stats().frames, hidden.frames);
            // Override the remembered location only on alternate reopens.
            let place = cycle % 2 == 1;
            send(Control::Show(place));
            assert_eq!(visible(true), window);
            assert_eq!(position(), if place { (213, 169) } else { moved });
            xdo(&["windowfocus", "--sync", &window]);
            xdo(&["key", "ctrl+z"]);
            thread::sleep(Duration::from_millis(50));
            assert_eq!(stats().bytes, 0);
            assert_eq!(stats().actions.pastes, 1);
            xdo(&["type", "--delay", "12", "next"]);
            wait(&|s| s.bytes == 4);
        }
        // X server autorepeat, not a sequence of independent key presses.
        assert!(
            Command::new("xset")
                .args(["r", "rate", "125", "30"])
                .status()
                .unwrap()
                .success()
        );
        let hold = |key: &str| {
            xdo(&["keydown", key]);
            thread::sleep(Duration::from_millis(420));
            // xdotool releases ctrl+v left-to-right. A repeat after Ctrl
            // is up would be ordinary typed text, outside this chord test.
            let mut release = vec!["keyup"];
            release.extend(key.split('+').rev());
            xdo(&release);
            thread::sleep(Duration::from_millis(80));
            stats()
        };
        let held_paste = hold("ctrl+v");
        assert!(held_paste.counters.blocked_reads > state.counters.blocked_reads + 1);
        assert_eq!(held_paste.actions.pastes, 2);
        assert_eq!(held_paste.bytes, 4);
        let typed = hold("space");
        assert!(typed.bytes > 5 && typed.actions.spaces == 1, "{typed:?}");
        assert!(hold("Left").actions.lefts > 1);
        xdo(&["key", "End"]);
        assert!(hold("BackSpace").actions.backs > 1);
        // Enter submits the text field and shifts focus to an action. Holding
        // that same physical key must never activate the newly focused button.
        let submitted = hold("Return");
        assert!(
            submitted.actions.enters == 1 && submitted.actions.clicks == [0, 0],
            "{submitted:?}"
        );
        wait(&|s| s.actions.centers[1].1 > 0);
        let enter = hold("Return");
        assert!(
            enter.actions.enters == 2 && enter.actions.clicks == [1, 0],
            "{enter:?}"
        );
        let space = hold("space");
        assert!(
            space.actions.spaces == 2 && space.actions.clicks == [2, 0],
            "{space:?}"
        );
        let escape = hold("Escape");
        assert_eq!(escape.actions.escapes, 1);

        // Queue down on A and up on B while the main loop is deliberately busy.
        let point = |p: (u32, u32)| {
            xdo(&[
                "mousemove",
                "--window",
                &window,
                &p.0.to_string(),
                &p.1.to_string(),
            ])
        };
        point(escape.actions.centers[0]);
        let (ready, waiting) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        send(Control::Delay(ready, resume));
        waiting.recv_timeout(Duration::from_secs(2)).unwrap();
        xdo(&["mousedown", "1"]);
        point(escape.actions.centers[1]);
        xdo(&["mouseup", "1"]);
        drop(release);
        thread::sleep(Duration::from_millis(120));
        assert_eq!(stats().actions.clicks, [2, 0]);
        xdo(&["click", "1"]);
        wait(&|s| s.actions.clicks == [2, 1]);

        for (index, switch) in [false, true].into_iter().enumerate() {
            let (ready, waiting) = mpsc::channel();
            send(Control::IgnorePaste(switch, ready));
            waiting.recv_timeout(Duration::from_secs(2)).unwrap();
            xdo(&["key", "ctrl+v"]);
            let ignored = wait(&|s| s.actions.ignored == index + 1);
            let next = wait(&|s| s.frames > ignored.frames);
            assert_eq!(next.actions.pastes, 2);
        }
        xdo(&["key", "ctrl+v"]);
        wait(&|s| s.actions.pastes == 3);

        let out = Command::new("xclip")
            .args(["-selection", "clipboard", "-out"])
            .output()
            .unwrap();
        assert!(out.status.success() && out.stdout == SENTINEL);
        println!(
            "CPUI X11 isolation passed, 6 hide/show cycles, same window. {:?}",
            stats().counters
        );
    }

    pub fn run() {
        cpui::enable_input_isolation();
        let mut peer = Command::new("xclip")
            .args(["-selection", "clipboard", "-quiet"])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        peer.stdin.take().unwrap().write_all(SENTINEL).unwrap();
        let (tx, controls) = mpsc::channel();
        let (started, ready) = mpsc::channel::<Waker>();
        let driver = thread::spawn(move || {
            let wake = ready.recv_timeout(Duration::from_secs(5)).unwrap();
            let send = |control| {
                tx.send(control).unwrap();
                wake.wake();
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drive(&send)));
            send(Control::Quit);
            result
        });
        let app = Field {
            input: String::new(),
            focus: true,
            controls,
            started: Some(started),
            font_revision: None,
            actions: Actions::default(),
            buttons: false,
            changed_scope: false,
            place: false,
            ignore: None,
            frames: 0,
        };
        let result = cpui::run(Options::new(NAME).size(420., 240.), app);
        let _ = peer.kill();
        let _ = peer.wait();
        result.unwrap();
        if let Err(error) = driver.join().unwrap() {
            std::panic::resume_unwind(error)
        }
    }
}
