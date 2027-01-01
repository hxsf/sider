//! Platform handles never cross the desktop boundary. The UI owns Desktop, the I/O
//! workers own the shared clipboard adapter. Neither layer can mint a paste ticket.
use std::sync::Arc;

mod application;
mod key;
mod notice;
pub use crate::engine::Receipt as Notice;
pub use application::application_name;
pub use key::Key;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Binding {
    Panel,
    Direct,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Target {
    /// Opaque identifier for the original foreground process/window/focus snapshot.
    pub token: u64,
    /// Application name only. Do not include the document or window title.
    pub app: String,
}
#[derive(Clone, Debug, Default)]
pub struct Invocation {
    pub target: Option<Target>,
    pub generation: Option<u64>,
}

#[derive(Clone, Debug)]
pub enum NativeEvent {
    /// An existing registration intercepted the chord during local recording.
    /// Never reinterpret a delayed recording as an action.
    Recorded(Key),
    Panel(Invocation),
    Direct(Invocation),
    /// Explicitly paused when the key was pressed. Never interpreted as an
    /// immediate request, even after a later transition back to recording.
    ConfirmDirect(Invocation),
    Changed,
    TogglePause,
    /// Revoke pending operations and suspend all clipboard access, retaining history.
    StopAll,
    /// Re-evaluate the available panel entry points without reading data.
    AccessChanged,
    Show,
    Hide,
    Quit,
    Lock,
    Unlock, // also used for sleep and session changes
}
pub type Sink = Arc<dyn Fn(NativeEvent) + Send + Sync>;
/// Called again in the platform thread immediately before irreversible work.
pub type Permit = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    Busy,
    Changed,
    Unavailable,
    Denied,
    ReadDenied,
    ReadStalled,
    Unsupported,
    TooLarge,
    Sensitive,
    UnverifiedOriginal,
    MissingLinkTitle,
    MissingRequired,
    RuleStopped,
    Invalid,
    Conflict,
    Expired,
    NoTarget,
    Unknown,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Origin {
    /// Deliberate local save. Never platform-supplied source evidence.
    Manual,
    Verified(String),
    Inferred(String),
    Unknown,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Meta {
    pub generation: u64, // no reliable identity => return Fault::Unavailable
    pub origin: Origin,
    pub sensitive: bool,
    pub own: bool,
    pub text: bool,
    pub html: bool,
    pub image: Option<crate::picture::ImageKind>,
    /// false for unchecked, delayed or unsupported representations.
    pub complete: bool,
}
#[derive(Clone, Eq, PartialEq)]
pub struct Payload {
    pub text: String,
    pub html: Option<String>,
    pub image: Option<Arc<crate::picture::Picture>>,
}
pub const FORMAT_LIMIT: usize = 2 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteMode {
    User,
    ReplaceOld,
    /// A separately enabled, single after-save update, with stronger source checks.
    Rule,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Written {
    Complete(u64),
    Partial,
    Unknown,
    Rejected(Fault),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sent {
    /// The whole paste request was posted. Insertion remains unverified.
    Dispatched,
    /// The platform declined before calling the system input API.
    None,
    /// The system input API was called and accepted zero events.
    Zero,
    /// An attempted request was partial or its result cannot be established.
    Unknown,
}

pub trait Clipboard: Send + Sync + 'static {
    /// A new capture lease may start on a provably empty, unversioned board.
    /// One nonblocking metadata probe only. Never a token for reading or writing.
    fn confirms_empty_start(&self, _permit: &Permit) -> bool {
        false
    }
    /// A separate, optional empty-destination operation. It is never inferred
    /// from a missing sequence, a capture baseline, or an unavailable provider.
    fn inspect_empty_destination(&self, _permit: &Permit) -> bool {
        false
    }
    /// Only an explicit copy. Recheck emptiness in the same exclusive section
    /// as publication or reject the operation without changing anything.
    fn fill_empty(&self, _data: &Payload, _permit: &Permit) -> Written {
        Written::Rejected(Fault::Unsupported)
    }
    /// No body access. Safe to call on a worker. Sensitive markers by format only.
    fn metadata(&self) -> Result<Meta, Fault>;
    /// A platform may deny reading while still permitting a deliberate copy.
    /// Query authorization before exposing a provider or any of its formats.
    fn capture_metadata(&self) -> Result<Meta, Fault> {
        self.metadata()
    }
    /// Return only one coherent snapshot, rechecking the permit and generation.
    fn read(&self, expected: &Meta, permit: &Permit) -> Result<Payload, Fault>;
    /// Prepare outside lock; reject stale results before clearing the clipboard.
    fn write(&self, expected: u64, payload: &Payload, mode: WriteMode, permit: &Permit) -> Written;
    fn can_replace(&self) -> bool {
        false
    }
}

/// This information is for display only. Each operation still has to
/// establish its own authorization, focus and clipboard identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceEvidence {
    #[default]
    Unknown,
    Foreground,
    Owner,
    Verified,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadAccess {
    #[default]
    Unknown,
    Ask,
    Allowed,
    Denied,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct PlatformStatus {
    pub observer: bool,
    pub read: ReadAccess,
    pub writer: bool,
    pub source: SourceEvidence,
    pub target: bool,
    pub release: bool,
    pub input_restricted: bool,
    pub send: bool,
}

/// Installed once on CPUI's main thread. Native callbacks only enqueue events.
/// Dropping the instance unregisters all shortcuts, listeners and tray resources.
pub trait Host: Sized + 'static {
    fn start(sink: Sink) -> Result<Self, Fault>;
    fn clipboard(&self) -> Arc<dyn Clipboard>;
    /// Register the new combination first. Conflicts must preserve old binding.
    fn bind(&mut self, binding: Binding, key: Option<Key>) -> Result<(), Fault>;
    /// Divert only this application's existing global registrations.
    fn set_binding_capture(&mut self, _active: bool) {}
    /// Recorder only. A registered hotkey may bypass the local CPUI key-up.
    /// This is not proof of a destination or permission to send input.
    fn binding_released(&self, _key: Key) -> bool {
        self.released()
    }
    /// A non-prompting status query. Never sample a body, a focused widget,
    /// or a keyboard state just to draw a settings page.
    fn platform_status(&self, _read_authorized: bool) -> PlatformStatus {
        let send = self.send_available();
        PlatformStatus {
            observer: true,
            writer: true,
            target: send,
            send,
            release: send,
            ..Default::default()
        }
    }
    fn tray_available(&self) -> bool;
    /// None = no consent, true = watching, false = paused.
    fn set_capture(&mut self, _active: Option<bool>) {}
    /// A stopped panel hotkey only shows the control page. Do not sample a
    /// clipboard generation or the focused application at invocation.
    fn set_stopped(&mut self, _stopped: bool) {}
    /// Only a fast generation token, never a body read. None requires an
    /// asynchronous anchor at open and fails closed at final settlement.
    fn current_generation(&self) -> Option<u64> {
        None
    }
    fn tick(&mut self) {}
    /// Brief status-only acknowledgement after a confirmed plain copy and hide.
    fn copy_feedback(&mut self) {}
    /// Status only. Never activate, hold a target or include any user data.
    fn show_notice(&mut self, notice: Notice) {
        if notice.is_copy() {
            self.copy_feedback();
        }
    }
    fn dismiss_notice(&mut self) {}
    /// Screen hint only. Physical desktop pixels on Windows, logical points on macOS.
    fn panel_point(&self) -> Option<(f32, f32)> {
        None
    }
    fn prepare_show(&mut self) {}
    /// Local application state only. No external target or input access.
    fn panel_is_key(&self) -> bool {
        false
    }
    /// Called once after CPUI has hidden a previously key panel.
    fn yield_panel_activation(&mut self) {}
    fn forget_target(&mut self) {}
    /// Foreground identity and accessibility probes are separately opt-in.
    fn set_send_enabled(&mut self, _enabled: bool) {}
    fn send_available(&self) -> bool;
    /// Only after a deliberate user action; no implicit permission prompts.
    fn request_send_access(&mut self) {}
    /// Open only on the user's explicit settings-page action.
    fn open_send_settings(&self) -> bool {
        false
    }
    fn released(&self) -> bool;
    /// A real card shortcut also needs a release check for its exact main-row
    /// key. Other hosts never advertise this path.
    fn can_check_digits(&self) -> bool {
        false
    }
    fn digit_release(&self, _key: Key) -> Option<Permit> {
        None
    }
    /// One allowed return from the panel to the captured target.
    fn restore(&mut self, target: &Target) -> Result<(), Fault>;
    /// False after unrelated focus changes, even if the old window returns.
    fn focused(&self, target: &Target) -> bool;
    /// An invalidation check safe to call on the writer thread.
    fn focus_permit(&self, target: &Target) -> Permit;
    /// Recheck target, release and generation at the actual platform boundary.
    fn send(&mut self, target: &Target, generation: u64, permit: &Permit) -> Sent;
}
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::Desktop;
#[cfg(all(target_os = "windows", not(test)))]
pub use windows::capture_child;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::Desktop;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Desktop;

/// Local application artwork in straight-alpha sRGB, in top-to-bottom order.
/// Only call from the dedicated icon worker, never during a clipboard read.
pub fn load_app_icon(identifier: &str, size: u32) -> Option<Vec<u8>> {
    if identifier.trim().is_empty() || identifier.len() > 512 || size != 64 {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        macos::load_app_icon(identifier, size)
    }
    #[cfg(windows)]
    {
        windows::load_app_icon(identifier, size)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}
