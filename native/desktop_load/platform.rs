//! Observe this process and its own CPUI window only. No screenshots or
//! enumeration of user windows. App::presented is not a physical scanout.
use cpui::{
    Ui,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
};

#[derive(Clone, Copy)]
pub(super) struct Usage {
    pub cpu_ns: u64,
    #[cfg(target_os = "macos")]
    footprint: u64,
    #[cfg(target_os = "macos")]
    interrupts: u64,
    #[cfg(target_os = "macos")]
    package: u64,
    #[cfg(windows)]
    private_ws: usize,
    #[cfg(windows)]
    commit: usize,
}

#[cfg(target_os = "macos")]
pub(super) struct Surface(objc2::rc::Retained<objc2_app_kit::NSWindow>);
#[cfg(windows)]
pub(super) struct Surface(windows_sys::Win32::Foundation::HWND);

impl Surface {
    pub fn track(window: &mut Option<Self>, ui: &Ui<'_>) {
        let handle = ui.window_handle().expect("missing native handle");
        #[cfg(target_os = "macos")]
        {
            let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
                panic!("expected AppKit")
            };
            // SAFETY: CPUI owns this view on the AppKit thread for this pass.
            let view: &objc2_app_kit::NSView = unsafe { raw.ns_view.cast().as_ref() };
            let current = view.window().expect("detached view");
            let first = window.get_or_insert_with(|| Self(current.clone()));
            assert!(std::ptr::eq(&*first.0, &*current), "window was replaced");
        }
        #[cfg(windows)]
        {
            let RawWindowHandle::Win32(raw) = handle.as_raw() else {
                panic!("expected Win32")
            };
            let hwnd = raw.hwnd.get() as _;
            let first = window.get_or_insert(Self(hwnd));
            assert!(first.0 == hwnd, "window was replaced");
        }
    }

    pub fn check(&self, visible: bool) {
        #[cfg(target_os = "macos")]
        {
            assert_eq!(self.0.isVisible(), visible);
            assert!(!self.0.isKeyWindow() && !self.0.isMiniaturized());
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            // SAFETY: only compare our handle, on its owning UI thread.
            unsafe {
                assert_ne!(IsWindow(self.0), 0);
                assert_eq!(IsWindowVisible(self.0) != 0, visible);
                assert!(IsIconic(self.0) == 0 && GetForegroundWindow() != self.0);
            }
        }
    }
}

#[cfg(target_os = "macos")]
impl Usage {
    pub fn sample() -> Self {
        use std::mem::MaybeUninit;
        let mut info = MaybeUninit::<libc::rusage_info_v0>::uninit();
        let mut time = MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: same-process counters, matching the declared V0 buffer.
        let (info, time) = unsafe {
            assert_eq!(
                libc::proc_pid_rusage(
                    libc::getpid(),
                    libc::RUSAGE_INFO_V0,
                    info.as_mut_ptr().cast()
                ),
                0
            );
            assert_eq!(
                libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, time.as_mut_ptr()),
                0
            );
            (info.assume_init(), time.assume_init())
        };
        assert!(info.ri_phys_footprint > 0);
        Self {
            cpu_ns: time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64,
            footprint: info.ri_phys_footprint,
            interrupts: info.ri_interrupt_wkups,
            package: info.ri_pkg_idle_wkups,
        }
    }
    pub fn report(self, after: Self) {
        println!(
            "T08_MEMORY platform=macos footprint_start={} footprint_end={} interrupt_wakeups={} package_wakeups={}",
            self.footprint,
            after.footprint,
            after.interrupts.checked_sub(self.interrupts).unwrap(),
            after.package.checked_sub(self.package).unwrap()
        );
    }
}

#[cfg(windows)]
impl Usage {
    pub fn sample() -> Self {
        use windows_sys::Win32::{
            Foundation::FILETIME,
            System::{
                ProcessStatus::*,
                SystemInformation::{GetSystemInfo, SYSTEM_INFO},
                Threading::{GetCurrentProcess, GetProcessTimes},
            },
        };
        let ticks = |v: FILETIME| (u64::from(v.dwHighDateTime) << 32) | u64::from(v.dwLowDateTime);
        let [mut created, mut exited, mut system, mut user] = [FILETIME::default(); 4];
        let mut info = PROCESS_MEMORY_COUNTERS_EX2::default();
        let len = size_of_val(&info) as u32;
        // SAFETY: use our own pseudo-handle and correctly sized native buffers.
        unsafe {
            let process = GetCurrentProcess();
            assert_ne!(
                GetProcessTimes(process, &mut created, &mut exited, &mut system, &mut user),
                0
            );
            let ok = K32GetProcessMemoryInfo(process, (&raw mut info).cast(), len);
            if ok == 0 || info.PrivateWorkingSetSize == 0 {
                // Some builds accept only EX. Never report the total resident
                // set as private. Count non-shared resident pages explicitly.
                let mut old = PROCESS_MEMORY_COUNTERS_EX::default();
                assert_ne!(
                    K32GetProcessMemoryInfo(
                        process,
                        (&raw mut old).cast(),
                        size_of_val(&old) as u32
                    ),
                    0
                );
                let mut system = SYSTEM_INFO::default();
                GetSystemInfo(&mut system);
                let page = system.dwPageSize as usize;
                let mut pages = vec![0usize; 2 * old.WorkingSetSize / page + 4096];
                let bytes = u32::try_from(size_of_val(pages.as_slice())).unwrap();
                assert_ne!(
                    K32QueryWorkingSet(process, pages.as_mut_ptr().cast(), bytes),
                    0
                );
                // PSAPI_WORKING_SET_BLOCK.Shared is bit 8 after Protection:5, ShareCount:3.
                info.PrivateWorkingSetSize = pages[1..=pages[0]]
                    .iter()
                    .filter(|&&v| v & (1 << 8) == 0)
                    .count()
                    * page;
                info.PrivateUsage = old.PrivateUsage;
            }
        }
        assert!(info.PrivateWorkingSetSize > 0 && info.PrivateUsage > 0);
        Self {
            cpu_ns: (ticks(system) + ticks(user)) * 100,
            private_ws: info.PrivateWorkingSetSize,
            commit: info.PrivateUsage,
        }
    }
    pub fn report(self, after: Self) {
        println!(
            "T08_MEMORY platform=windows private_ws_start={} private_ws_end={} private_commit_start={} private_commit_end={} process_wakeups=unavailable",
            self.private_ws, after.private_ws, self.commit, after.commit
        );
    }
}
