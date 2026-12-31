//! Run only in a disposable logon session. This test replaces the clipboard
//! with its own synthetic data. It never saves or attempts to restore old data.
//! The integration target links the normal library, including the production
//! one-shot reader. Never enable this as part of an ordinary cargo test run.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--m0-read-once" {
        std::process::exit(i32::from(!cliploom::platform::capture_child()));
    }
    if args.len() != 1
        || (args[0] != "--isolated" && args[0] != "--isolated-pictures")
        || std::env::var("CLIPLOOM_DISPOSABLE_DESKTOP").as_deref() != Ok("1")
    {
        println!("SKIP desktop_windows (requires a disposable session and two explicit opt-ins)");
        return;
    }
    if args[0] == "--isolated-pictures" {
        isolated::pictures();
    } else {
        isolated::run();
    }
}

#[cfg(windows)]
mod isolated {
    use cliploom::platform::{
        Clipboard, Desktop, Fault, Host, Meta, Payload, Permit, WriteMode, Written,
    };
    use std::{
        process::{Command, Stdio},
        ptr::{null, null_mut},
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
        },
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::{
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, WPARAM},
            System::{DataExchange::*, LibraryLoader::GetModuleHandleW},
            UI::WindowsAndMessaging::*,
        },
        core::w,
    };

    const TEXT: u32 = 13; // CF_UNICODETEXT
    static REVOKE_ON_RENDER: AtomicBool = AtomicBool::new(false);
    static GRANTED: AtomicBool = AtomicBool::new(false);
    static CALLS: AtomicU32 = AtomicU32::new(0);
    static READER: AtomicU32 = AtomicU32::new(0);
    static STUCK: AtomicBool = AtomicBool::new(false);

    // The synthetic owner never supplies data. A failed test must not hang the
    // desktop: even this intentionally slow callback has its own hard deadline.
    unsafe extern "system" fn owner_proc(
        hwnd: HWND,
        message: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        if message == WM_RENDERFORMAT {
            CALLS.fetch_add(1, SeqCst);
            let mut pid = 0;
            let holder = unsafe { GetOpenClipboardWindow() };
            if holder.is_null() {
                return 0;
            }
            unsafe {
                GetWindowThreadProcessId(holder, &mut pid);
            }
            READER.store(pid, SeqCst);
            if REVOKE_ON_RENDER.load(SeqCst) {
                GRANTED.store(false, SeqCst);
            }
            let start = Instant::now();
            while unsafe { GetOpenClipboardWindow() } == holder {
                if start.elapsed() >= Duration::from_secs(4) {
                    STUCK.store(true, SeqCst);
                    break;
                }
                thread::sleep(Duration::from_millis(4));
            }
            return 0;
        }
        if message == WM_RENDERALLFORMATS {
            return 0;
        }
        unsafe { DefWindowProcW(hwnd, message, wp, lp) }
    }

    struct Owner(HWND);
    impl Owner {
        fn new() -> Self {
            // The class and hidden window live entirely on this test thread.
            unsafe {
                let class = WNDCLASSW {
                    lpfnWndProc: Some(owner_proc),
                    hInstance: GetModuleHandleW(null()),
                    lpszClassName: w!("Cliploom.Disposable.TestOwner"),
                    ..Default::default()
                };
                assert_ne!(RegisterClassW(&class), 0);
                let window = CreateWindowExW(
                    0,
                    class.lpszClassName,
                    null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    class.hInstance,
                    null(),
                );
                assert!(!window.is_null());
                Self(window)
            }
        }
        fn offer(&self, delayed: bool, marked: bool) {
            unsafe {
                assert_ne!(OpenClipboard(self.0), 0, "clipboard lock was not released");
                assert_ne!(EmptyClipboard(), 0);
                if delayed {
                    if marked {
                        let id = RegisterClipboardFormatW(w!(
                            "ExcludeClipboardContentFromMonitorProcessing"
                        ));
                        assert_ne!(id, 0);
                        SetClipboardData(id, null_mut());
                        assert_ne!(IsClipboardFormatAvailable(id), 0);
                    }
                    SetClipboardData(TEXT, null_mut());
                    assert_ne!(IsClipboardFormatAvailable(TEXT), 0);
                }
                assert_ne!(CloseClipboard(), 0);
            }
        }
    }
    impl Drop for Owner {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }

    // A clipboard owner must service window messages while another process
    // reads. Production also runs the reader on its own worker.
    fn pump<T>(worker: thread::JoinHandle<T>) -> T {
        let start = Instant::now();
        while !worker.is_finished() {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "reader did not retire"
            );
            thread::sleep(Duration::from_millis(2));
        }
        worker.join().unwrap()
    }

    fn delayed(board: Arc<dyn Clipboard>, owner: &Owner, revoke: bool) {
        owner.offer(true, false);
        let before = board.metadata().unwrap();
        assert!(before.text && !before.own && !before.sensitive);
        REVOKE_ON_RENDER.store(revoke, SeqCst);
        GRANTED.store(true, SeqCst);
        CALLS.store(0, SeqCst);
        READER.store(0, SeqCst);
        let start = Instant::now();
        let worker = thread::spawn(move || {
            let permit: Permit = Arc::new(|| GRANTED.load(SeqCst));
            board.read(&before, &permit).err()
        });
        let fault = pump(worker);
        let pid = READER.load(SeqCst);
        assert_ne!(pid, 0, "WM_RENDERFORMAT never arrived, result={fault:?}");
        assert_eq!(CALLS.load(SeqCst), 1, "a single read must not retry");
        assert_ne!(pid, std::process::id(), "resident owns a stalled read");
        assert!(!STUCK.load(SeqCst), "reader still held the clipboard at 4s");
        assert_eq!(
            fault,
            Some(if revoke {
                Fault::Expired
            } else {
                Fault::ReadStalled
            })
        );
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "timeout exceeded scheduling allowance"
        );
        owner.offer(false, false);
        println!(
            "PASS delayed renderer revoke={revoke} elapsed_ms={} released=true",
            start.elapsed().as_millis()
        );
    }

    // This branch uses the same executable for both ends of the authenticated
    // one-shot read. Only synthetic clipboard owners are used as sources.
    fn read_once(board: &Arc<dyn Clipboard>, meta: &Meta) -> Result<Payload, Fault> {
        let (reader, expected) = (board.clone(), meta.clone());
        pump(thread::spawn(move || {
            let permit: Permit = Arc::new(|| true);
            reader.read(&expected, &permit)
        }))
    }

    fn png() -> Vec<u8> {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[255, 0, 0, 128, 0, 0, 255, 255])
            .unwrap();
        writer.finish().unwrap();
        data
    }

    fn dib(v5: bool) -> Vec<u8> {
        let (header, bits) = if v5 { (124usize, 32usize) } else { (40, 24) };
        let stride = (257 * bits).div_ceil(32) * 4;
        let size = stride * 100;
        assert!(size > 64 * 1024);
        let mut data = vec![0; header + size];
        let mut put =
            |at: usize, value: u32| data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        put(0, header as u32);
        put(4, 257);
        put(8, 100);
        put(12, (bits as u32) << 16 | 1);
        put(20, size as u32);
        if v5 {
            put(16, 3);
            put(40, 0xff0000);
            put(44, 0xff00);
            put(48, 0xff);
            put(52, 0xff000000);
            put(56, 0x7352_4742);
            put(108, 4);
        }
        for row in data[header..].chunks_exact_mut(stride) {
            for pixel in row[..257 * (bits / 8)].chunks_exact_mut(bits / 8) {
                pixel.copy_from_slice(&[20, 110, 160, 192][..bits / 8]);
            }
        }
        data
    }

    // Independent of the adapter writer: this also permits malformed input
    // that a validated Payload could never produce. An empty slice offers a
    // delayed marker. Retrieving that body would trip the owner callback.
    fn native_sample(owner: &Owner, formats: &[(u32, &[u8])]) {
        use windows_sys::Win32::{
            Foundation::GlobalFree,
            System::Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock},
        };
        // SAFETY: Only our synthetic bytes are published. HGLOBAL ownership
        // transfers on a successful SetClipboardData, never before.
        unsafe {
            assert_ne!(OpenClipboard(owner.0), 0);
            assert_ne!(EmptyClipboard(), 0);
            for &(format, bytes) in formats {
                if bytes.is_empty() {
                    SetClipboardData(format, null_mut());
                } else {
                    let handle = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len());
                    assert!(!handle.is_null());
                    let target = GlobalLock(handle).cast::<u8>();
                    if target.is_null() {
                        GlobalFree(handle);
                        panic!("fixture lock failed");
                    }
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
                    GlobalUnlock(handle);
                    if SetClipboardData(format, handle).is_null() {
                        GlobalFree(handle);
                        panic!("fixture publication failed");
                    }
                }
                assert_ne!(IsClipboardFormatAvailable(format), 0);
            }
            assert_ne!(CloseClipboard(), 0);
            assert!(GetClipboardOwner() == owner.0);
        }
    }

    pub(super) fn pictures() {
        use cliploom::picture::{IMAGE_BYTES, ImageKind};
        let host = Desktop::start(Arc::new(|_| {})).unwrap();
        let board = host.clipboard();
        let owner = Owner::new();
        let grant: Permit = Arc::new(|| true);
        let png_id = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        assert_ne!(png_id, 0);
        let png_bytes = png();
        native_sample(&owner, &[(png_id, &png_bytes)]);
        let meta = board.metadata().unwrap();
        assert!(unsafe { GetClipboardOwner() } == owner.0 && !meta.own);
        assert_eq!(meta.image, Some(ImageKind::Png));
        let from_owner = read_once(&board, &meta).expect("read external PNG");
        assert!(from_owner.image.as_ref().unwrap().bytes.as_ref() == png_bytes);

        for (kind, format, mut data) in [
            (ImageKind::Png, png_id, from_owner),
            (
                ImageKind::Dib,
                8,
                Payload::picture(ImageKind::Dib, dib(false)).unwrap(),
            ),
            (
                ImageKind::DibV5,
                17,
                Payload::picture(ImageKind::DibV5, dib(true)).unwrap(),
            ),
        ] {
            let mut current = board.metadata().unwrap();
            for _ in 0..2 {
                let status = board.write(current.generation, &data, WriteMode::User, &grant);
                let Written::Complete(generation) = status else {
                    panic!("manual image publication failed: {status:?}");
                };
                current = board.metadata().unwrap();
                assert!(
                    current.own
                        && current.generation == generation
                        && !current.text
                        && !current.html
                );
                assert_eq!(current.image, Some(kind));
                assert_ne!(unsafe { IsClipboardFormatAvailable(format) }, 0);
                let reply = read_once(&board, &current).expect("image reader");
                assert!(reply == data, "retained representation changed");
                data = reply;
            }
            for mode in [WriteMode::Rule, WriteMode::ReplaceOld] {
                assert!(matches!(
                    board.write(current.generation, &data, mode, &grant),
                    Written::Rejected(_)
                ));
            }
            assert_eq!(board.metadata().unwrap().generation, current.generation);
            println!(
                "PASS image={} bytes={} manual_roundtrip=true",
                kind.label(),
                data.size()
            );
        }

        let text: Vec<_> = "synthetic text"
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        CALLS.store(0, SeqCst);
        native_sample(&owner, &[(TEXT, &text), (png_id, &[])]);
        let mixed = board.metadata().unwrap();
        assert!(unsafe { GetClipboardOwner() } == owner.0);
        assert!(mixed.text && mixed.image.is_none());
        let value = read_once(&board, &mixed).expect("read mixed text");
        assert!(value == Payload::plain("synthetic text"));
        assert_eq!(CALLS.load(SeqCst), 0);
        println!("PASS mixed text preferred image_reads=0");

        for (data, fault) in [
            (vec![1, 2, 3, 4], Fault::Invalid),
            (vec![0; IMAGE_BYTES + 1], Fault::TooLarge),
        ] {
            native_sample(&owner, &[(png_id, &data)]);
            let before = board.metadata().unwrap();
            assert!(unsafe { GetClipboardOwner() } == owner.0);
            assert_eq!(before.image, Some(ImageKind::Png));
            assert_eq!(read_once(&board, &before).err(), Some(fault));
            assert_eq!(board.metadata().unwrap().generation, before.generation);
            println!("PASS rejected image={fault:?}");
        }
        owner.offer(false, false);
        println!("PASS desktop_windows isolated-pictures");
    }

    pub(super) fn run() {
        let child = Command::new(std::env::current_exe().unwrap())
            .arg("--m0-read-once")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(child.code(), Some(1), "standalone reader must refuse");
        let host = Desktop::start(Arc::new(|_| {})).unwrap();
        let board = host.clipboard();
        let owner = Owner::new();
        owner.offer(false, false);
        let grant: Permit = Arc::new(|| true);
        let deny: Permit = Arc::new(|| false);
        for n in [1, 480_000] {
            let data = Payload {
                image: None,
                text: "🌱".repeat(n),
                html: Some(format!("<b>{}</b>", "四".repeat(n))),
            };
            let current = board.metadata().unwrap();
            let result = board.write(current.generation, &data, WriteMode::User, &grant);
            assert!(
                matches!(result, Written::Complete(_)),
                "failed synthetic write: {result:?}"
            );
            let after = board.metadata().unwrap();
            assert!(after.own && after.text && after.html);
            assert!(matches!(board.read(&after, &deny), Err(Fault::Expired)));
            let start = Instant::now();
            let reader = board.clone();
            let allow = grant.clone();
            let reply =
                pump(thread::spawn(move || reader.read(&after, &allow))).expect("child round trip");
            assert!(reply == data, "text/HTML mismatch");
            assert!(matches!(board.read(&current, &grant), Err(Fault::Changed)));
            println!(
                "PASS dual formats bytes={} elapsed_ms={}",
                data.text.len() + data.html.unwrap().len(),
                start.elapsed().as_millis()
            );
        }
        owner.offer(true, true);
        let marked = board.metadata().unwrap();
        assert!(marked.sensitive);
        assert!(matches!(board.read(&marked, &grant), Err(Fault::Sensitive)));
        assert_eq!(CALLS.load(SeqCst), 0, "protected renderer was invoked");
        delayed(board.clone(), &owner, true);
        delayed(board, &owner, false);
        println!("PASS desktop_windows");
    }
}
