#[path = "pressure.rs"]
pub(super) mod pressure;

use std::{
    fs,
    io::Write,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, xtest::ConnectionExt as _},
    rust_connection::RustConnection,
};

const BIN: &str = env!("CARGO_BIN_EXE_cliploom");
const TEAL: u32 = 0x006d60;
const WAIT: Duration = Duration::from_secs(5);

struct PrivateDir(PathBuf);
impl PrivateDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("cliploom-x11-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
    fn launch(&self, binary: &str) -> Command {
        let mut cmd = if binary == BIN {
            Command::new(self.0.join("cliploom"))
        } else {
            Command::new(binary)
        };
        cmd.env("XDG_RUNTIME_DIR", &self.0)
            .env("HOME", &self.0)
            .env("XDG_STATE_HOME", &self.0);
        cmd
    }
}
impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Desktop {
    x: RustConnection,
    root: Window,
    dir: PrivateDir,
    _wm: Guard,
    keys: [u8; 3],
    id: Window,
    offset: (i16, i16),
}
fn ms(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}
fn quantile(data: &[u64], pct: usize) -> f64 {
    let mut sorted = data.to_vec();
    sorted.sort_unstable();
    sorted[(pct * data.len()).div_ceil(100).saturating_sub(1)] as f64 / 1000.
}

impl Desktop {
    fn new() -> Self {
        let dir = PrivateDir::new();
        // Rebuilds during long tests cannot change subsequent cold launches.
        fs::copy(BIN, dir.0.join("cliploom")).unwrap();
        let wm = Guard(
            dir.launch("openbox")
                .arg("--sm-disable")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("Openbox required"),
        );
        let (x, screen) = x11rb::connect(None).unwrap();
        let root = x.setup().roots[screen].root;
        let keycode = |sym: u32| {
            let start = x.setup().min_keycode;
            let keys = x
                .get_keyboard_mapping(start, x.setup().max_keycode - start + 1)
                .unwrap()
                .reply()
                .unwrap();
            start
                + keys
                    .keysyms
                    .chunks(keys.keysyms_per_keycode as usize)
                    .position(|k| k.first() == Some(&sym))
                    .expect("no matching key") as u8
        };
        let keys = [keycode(0xffe3), keycode(0xffe9), keycode(b'v' as u32)];
        let a = x
            .intern_atom(false, b"_NET_SUPPORTING_WM_CHECK")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let start = Instant::now();
        while x
            .get_property(false, root, a, AtomEnum::WINDOW, 0, 1)
            .unwrap()
            .reply()
            .unwrap()
            .value
            .is_empty()
        {
            assert!(start.elapsed() < WAIT, "Openbox failed to start");
            sleep(Duration::from_millis(10))
        }
        Self {
            x,
            root,
            dir,
            _wm: wm,
            keys,
            id: 0,
            offset: (0, 0),
        }
    }
    fn key(&self, code: u8, down: bool) {
        self.x
            .xtest_fake_input(
                if down {
                    KEY_PRESS_EVENT
                } else {
                    KEY_RELEASE_EVENT
                },
                code,
                0,
                self.root,
                0,
                0,
                0,
            )
            .unwrap();
    }
    fn chord(&self) {
        for &k in &self.keys {
            self.key(k, true)
        }
        for &k in self.keys.iter().rev() {
            self.key(k, false)
        }
        self.x.flush().unwrap()
    }
    fn move_cursor(&self, x: i16, y: i16) {
        self.x
            .xtest_fake_input(
                MOTION_NOTIFY_EVENT,
                0,
                0,
                self.root,
                self.offset.0 + x,
                self.offset.1 + y,
                0,
            )
            .unwrap();
        self.x.flush().unwrap()
    }
    fn click(&self, x: i16, y: i16) {
        self.move_cursor(x, y);
        self.x
            .xtest_fake_input(BUTTON_PRESS_EVENT, 1, 0, self.root, 0, 0, 0)
            .unwrap();
        self.x.flush().unwrap();
        sleep(Duration::from_millis(18));
        self.x
            .xtest_fake_input(BUTTON_RELEASE_EVENT, 1, 0, self.root, 0, 0, 0)
            .unwrap();
        self.x.flush().unwrap()
    }
    fn shown(&self) -> bool {
        self.x
            .get_window_attributes(self.id)
            .unwrap()
            .reply()
            .is_ok_and(|a| a.map_state == MapState::VIEWABLE)
    }
    fn pixel(&self, x: i16, y: i16) -> Option<u32> {
        let image = self
            .x
            .get_image(ImageFormat::Z_PIXMAP, self.id, x, y, 1, 1, !0)
            .ok()?
            .reply()
            .ok()?;
        let bytes = image.data.first_chunk::<4>()?;
        Some(u32::from_le_bytes(*bytes) & 0xff_ffff)
    }
    fn wait(&self, label: &str, mut condition: impl FnMut() -> bool) {
        let start = Instant::now();
        while !condition() {
            assert!(start.elapsed() < WAIT, "timed out awaiting {label}");
            sleep(Duration::from_micros(750))
        }
    }
    fn identify(&mut self, pid: u32) {
        let start = Instant::now();
        loop {
            let out = Command::new("xdotool")
                .args([
                    "search",
                    "--all",
                    "--onlyvisible",
                    "--pid",
                    &pid.to_string(),
                    "--name",
                    "^Cliploom$",
                ])
                .output()
                .expect("xdotool required");
            if let Some(id) = String::from_utf8_lossy(&out.stdout)
                .lines()
                .find_map(|s| s.parse().ok())
            {
                self.id = id;
                if self
                    .x
                    .get_geometry(id)
                    .unwrap()
                    .reply()
                    .is_ok_and(|g| g.width == 1120 && g.height == 380)
                {
                    let loc = self
                        .x
                        .translate_coordinates(id, self.root, 0, 0)
                        .unwrap()
                        .reply()
                        .unwrap();
                    self.offset = (loc.dst_x, loc.dst_y);
                    if self.offset == (80, 404) && self.pixel(1020, 327) == Some(TEAL) {
                        break;
                    }
                }
            }
            assert!(
                start.elapsed() < WAIT,
                "no interactive consent screen {:?}",
                self.offset
            );
            sleep(Duration::from_millis(5));
        }
    }
    fn copy(&self, body: &str) -> Guard {
        let atom = self
            .x
            .intern_atom(false, b"CLIPBOARD")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let owner = || {
            self.x
                .get_selection_owner(atom)
                .unwrap()
                .reply()
                .unwrap()
                .owner
        };
        let previous = owner();
        let mut clip = self
            .dir
            .launch("xclip")
            .args(["-in", "-selection", "clipboard", "-quiet"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("xclip required");
        clip.stdin
            .take()
            .unwrap()
            .write_all(body.as_bytes())
            .unwrap();
        self.wait("clipboard owner", || {
            let current = owner();
            current != 0 && current != previous
        });
        Guard(clip)
    }
    fn read(&self) -> String {
        let out = self
            .dir
            .launch("xclip")
            .args(["-out", "-selection", "clipboard"])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    }
    fn cold(&mut self) -> (Guard, u64) {
        let start = Instant::now();
        let app = Guard(
            self.dir
                .launch(BIN)
                .arg("--m0-counters")
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        self.identify(app.0.id());
        let elapsed = ms(start);
        self.click(1040, 340);
        self.wait("active history", || self.pixel(341, 36) == Some(0x173f3b));
        sleep(Duration::from_millis(130));
        (app, elapsed)
    }
    fn hide(&self) {
        self.move_cursor(210, 58);
        self.chord();
        self.wait("hide", || !self.shown());
        sleep(Duration::from_millis(35));
    }
    fn ready(&self) -> bool {
        // A mapped window, a selected text card and an enabled primary action.
        // Never count the first blank/splash surface as a successful wake.
        self.shown()
            && self
                .x
                .get_input_focus()
                .unwrap()
                .reply()
                .is_ok_and(|f| f.focus == self.id)
            && self.pixel(18, 180) == Some(TEAL)
            && self.pixel(39, 88) == Some(0x976227)
            && matches!(self.pixel(1010, 327), Some(TEAL | 0x00584d))
    }
    fn show(&self) -> u64 {
        let start = Instant::now();
        self.chord();
        self.wait("selectable text card", || self.ready());
        ms(start)
    }
    fn quit(&self, mut app: Guard) -> String {
        self.click(1044, 37);
        let mut success = false;
        self.wait("graceful exit", || {
            app.0.try_wait().unwrap().is_some_and(|s| {
                success = s.success();
                true
            })
        });
        assert!(success);
        let mut text = String::new();
        std::io::Read::read_to_string(&mut app.0.stdout.take().unwrap(), &mut text).unwrap();
        let mut reports = text.lines().filter(|s| s.starts_with("M0 "));
        let stats = reports.next().expect("missing aggregate metrics");
        assert!(reports.next().is_none(), "duplicate shutdown report");
        for token in [
            "hidden_passes=0",
            "widget_reads=0",
            "widget_writes=0",
            "dropped=0",
        ] {
            assert!(stats.split_whitespace().any(|w| w == token), "{stats}")
        }
        stats.to_string()
    }
    fn smoke(&mut self) {
        let before = self.copy("NOT AUTHORIZED");
        let (app, _) = self.cold();
        let first = self.copy("SELECTED");
        drop(before);
        sleep(Duration::from_millis(250));
        self.hide();
        assert!(self.dir.launch(BIN).status().unwrap().success());
        self.wait("second launch reuses first window", || self.ready());
        // Ctrl+V here must be satisfied by the protected in-memory row.
        // A leak through CPUI or an extra adapter read fails the end counters.
        let keys = |key: &str| {
            assert!(
                Command::new("xdotool")
                    .args(["key", key])
                    .status()
                    .unwrap()
                    .success()
            );
            sleep(Duration::from_millis(50));
        };
        keys("ctrl+f");
        keys("ctrl+v");
        self.wait("protected paste produced matching unselected card", || {
            self.pixel(18, 180) == Some(0xd4e1dc) && self.pixel(39, 88) == Some(0x976227)
        });
        keys("ctrl+a");
        keys("ctrl+x");
        assert_eq!(self.read(), "SELECTED");
        keys("Return");
        self.wait("select match without copying", || self.ready());
        let next = self.copy("PROTECT ME");
        drop(first);
        sleep(Duration::from_millis(280));
        self.click(1036, 340);
        self.wait("conflict", || {
            self.pixel(18, 180) == Some(0xd4e1dc)
                && self.pixel(39, 88) == Some(0xffffff)
                && matches!(self.pixel(1010, 327), Some(TEAL | 0x00584d))
        });
        sleep(Duration::from_millis(60));
        assert_eq!(self.read(), "PROTECT ME");
        self.click(941, 340);
        self.wait("search remains effective", || {
            self.pixel(39, 88) == Some(0x976227)
        });
        keys("Escape");
        self.wait("reselected list", || self.pixel(260, 88) == Some(0x976227));
        sleep(Duration::from_millis(80));
        self.click(293, 165);
        self.wait("second item selected", || {
            self.pixel(236, 180) == Some(TEAL)
        });
        self.click(1034, 340);
        sleep(Duration::from_millis(200));
        assert_eq!(self.read(), "SELECTED");
        drop(next);
        self.hide();
        let first = self.show();
        let mut warm = vec![];
        for _ in 0..12 {
            self.hide();
            warm.push(self.show())
        }
        let stats = self.quit(app);
        for token in ["adapter_reads=2", "adapter_writes=1"] {
            assert!(stats.split_whitespace().any(|w| w == token), "{stats}")
        }
        println!("smoke warm_us={warm:?}");
        println!(
            "smoke PASS first_after_copy={:.3}ms warm_p95={:.3}ms {stats}",
            first as f64 / 1000.,
            quantile(&warm, 95)
        );
    }
}

fn process(pid: u32) -> (u64, u64, u64, u64) {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    let read = |key: &str| -> u64 {
        status
            .lines()
            .find(|line| line.starts_with(key))
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap()
    };
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let ticks = stat
        .split_whitespace()
        .skip(13)
        .take(2)
        .map(|t| t.parse::<u64>().unwrap())
        .sum();
    // /proc/task/.../children is optional (CONFIG_CHECKPOINT_RESTORE).
    for task in fs::read_dir("/proc").unwrap().flatten() {
        if task.file_name().to_string_lossy().parse::<u32>().is_ok()
            && let Ok(data) = fs::read_to_string(task.path().join("status"))
            && let Some(parent) = data.lines().find_map(|l| l.strip_prefix("PPid:"))
        {
            assert_ne!(parent.trim(), pid.to_string(), "unexpected child process");
        }
    }
    (read("VmRSS:"), read("RssAnon:"), read("Threads:"), ticks)
}

pub fn run(long: bool) {
    assert!(
        !long || !cfg!(debug_assertions),
        "use --release for a baseline"
    );
    let mut d = Desktop::new();
    d.smoke();
    if !long {
        return;
    }
    let hz = Command::new("getconf").arg("CLK_TCK").output().unwrap();
    let hz: f64 = String::from_utf8(hz.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    for round in 1..=3 {
        let mut cold = vec![];
        let mut first = vec![];
        let mut session = None;
        for i in 1..=20 {
            let (app, t) = d.cold();
            cold.push(t);
            d.hide();
            let clip = d.copy("Clipboard M0 test");
            sleep(Duration::from_millis(450));
            first.push(d.show());
            if i == 20 {
                session = Some((app, clip));
                break;
            }
            let stats = d.quit(app);
            assert!(stats.contains("adapter_reads=1 "));
            drop(clip);
        }
        let (app, _clipboard) = session.unwrap();
        for _ in 0..5 {
            d.hide();
            d.show();
        }
        let mut warm = vec![];
        for _ in 0..100 {
            d.hide();
            warm.push(d.show());
        }
        println!(
            "round={round} cold_n=20 cold_p95_ms={:.3} first_n=20 first_p95_ms={:.3} warm_n=100 warm_p50_ms={:.3} warm_p95_ms={:.3} warm_max_ms={:.3}",
            quantile(&cold, 95),
            quantile(&first, 95),
            quantile(&warm, 50),
            quantile(&warm, 95),
            quantile(&warm, 100)
        );
        println!("round={round} cold_us={cold:?} first_us={first:?} warm_us={warm:?}");
        d.hide();
        sleep(Duration::from_secs(3));
        let pid = app.0.id();
        let (rss0, anon0, _, cpu0) = process(pid);
        let start = Instant::now();
        sleep(Duration::from_secs(600));
        assert!(!d.shown());
        let (rss1, anon1, threads, cpu1) = process(pid);
        let seconds = start.elapsed().as_secs_f64();
        let wake = d.show();
        let stats = d.quit(app);
        assert!(stats.contains("adapter_reads=1 "));
        println!(
            "round={round} hidden_s={seconds:.2} rss_kib={rss0}->{rss1} anonymous_kib={anon0}->{anon1} threads={threads} cpu_one_core_pct={:.4} wake_ms={:.3} {stats}",
            (cpu1 - cpu0) as f64 * 100. / (seconds * hz),
            wake as f64 / 1000.
        );
    }
}
