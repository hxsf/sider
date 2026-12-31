//! The OS lock is authoritative. The empty marker carries a single coalesced
//! activation request, never clipboard content, commands, paths or credentials.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind},
    path::PathBuf,
};

pub struct Instance {
    _lock: File,
    marker: PathBuf,
    pub(crate) library: Option<PathBuf>,
}

impl Instance {
    pub fn enter() -> io::Result<Option<Self>> {
        let base = state_root().ok_or_else(|| {
            io::Error::new(ErrorKind::NotFound, "no per-user application directory")
        })?;
        let root = base.join("Cliploom");
        let mut instance = Self::at(root.join("M0").join(session_name()?))?;
        if cfg!(any(windows, target_os = "macos"))
            && let Some(i) = &mut instance
        {
            i.library = Some(root.join("M1"));
        }
        Ok(instance)
    }
    pub fn at(dir: PathBuf) -> io::Result<Option<Self>> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid application directory",
            ));
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .truncate(false)
            .create(true)
            .open(dir.join("instance.lock"))?;
        let marker = dir.join("activate");
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self {
                _lock: lock,
                marker,
                library: None,
            })),
            Err(fs::TryLockError::WouldBlock) => {
                match File::create_new(marker) {
                    Ok(_) => (),
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                    Err(e) => return Err(e),
                }
                Ok(None)
            }
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }
    pub fn activation(&self) -> bool {
        fs::remove_file(&self.marker).is_ok()
    }
}

fn state_root() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let dir = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let dir =
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"));
    #[cfg(target_os = "linux")]
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .or_else(|| std::env::var_os("XDG_STATE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")));
    dir.filter(|d| d.is_absolute())
}

// Distinguish concurrent desktop sessions under the same user account.
// Never put an application title, clipboard value or network address in the path.
#[cfg(target_os = "windows")]
fn session_name() -> io::Result<String> {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let mut session = 0;
    // SAFETY: querying this PID, with one valid writable session ID.
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(format!("session-{session}"))
}

#[cfg(target_os = "macos")]
fn session_name() -> io::Result<String> {
    use objc2_security::{SessionGetInfo, callerSecuritySession};
    let mut session = 0;
    // SAFETY: only the current login session ID is requested. Attribute output
    // is optional, and no keychain identity or authentication is involved.
    let status =
        unsafe { SessionGetInfo(callerSecuritySession, &mut session, std::ptr::null_mut()) };
    if status != 0 {
        return Err(io::Error::other(
            "unable to identify the current login session",
        ));
    }
    Ok(format!("session-{session}"))
}

#[cfg(target_os = "linux")]
fn session_name() -> io::Result<String> {
    let local = std::env::var("DISPLAY")
        .ok()
        .and_then(|v| v.strip_prefix(':')?.split('.').next()?.parse::<u32>().ok());
    Ok(match local {
        Some(display) => format!("x11-{display}"),
        None => "desktop".to_owned(),
    })
}
