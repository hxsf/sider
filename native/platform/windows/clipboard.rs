//! The CPUI thread never calls GetClipboardData. A delayed provider can block
//! that call. The one bounded reader in the coordinator owns this work.
use std::ptr;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use windows_sys::Win32::Foundation::{GetLastError, GlobalFree, HGLOBAL, HWND, SetLastError};
use windows_sys::Win32::System::{
    DataExchange::*,
    Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
    Ole::{CF_DIB, CF_DIBV5, CF_LOCALE, CF_OEMTEXT, CF_TEXT, CF_UNICODETEXT},
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

use super::{focus, wire};
use crate::picture::{IMAGE_BYTES, ImageKind};
use crate::platform::{
    Clipboard, FORMAT_LIMIT, Fault, Meta, Origin, Payload, Permit, WriteMode, Written,
};

const TEXT: u32 = CF_UNICODETEXT as u32;
const DIB: u32 = CF_DIB as u32;
const DIB_V5: u32 = CF_DIBV5 as u32;

fn image_format(kind: ImageKind, png: Option<u32>) -> Option<u32> {
    match kind {
        ImageKind::Png => png,
        ImageKind::DibV5 => Some(DIB_V5),
        ImageKind::Dib => Some(DIB),
        ImageKind::Tiff => None,
    }
}

fn offered(
    html_id: u32,
    png: Option<u32>,
    published: Option<u32>,
    available: impl Fn(u32) -> bool,
) -> (bool, bool, Option<ImageKind>) {
    let text = available(TEXT);
    let html = available(html_id);
    if text || html {
        return (text, html, None);
    }
    let image = [ImageKind::Png, ImageKind::DibV5, ImageKind::Dib]
        .into_iter()
        .find(|&kind| {
            image_format(kind, png)
                .is_some_and(|id| published.is_none_or(|original| original == id) && available(id))
        });
    (false, false, image)
}
// Windows may synthesize ANSI/OEM text and add the associated locale. No
// other format can be replaced automatically by our one plain-text output.
const PLAIN: [u32; 4] = [TEXT, CF_TEXT as u32, CF_OEMTEXT as u32, CF_LOCALE as u32];

fn plain_formats(ids: &[u32]) -> Option<u8> {
    let mut mask = 0u8;
    for id in ids {
        let bit = 1 << PLAIN.iter().position(|f| f == id)?;
        if mask & bit != 0 {
            return None;
        }
        mask |= bit;
    }
    (mask & 1 != 0).then_some(mask)
}

// A bounded metadata probe on the resident worker threads. Never open the
// board a second time or render delayed formats just for a possible rewrite.
fn read_formats() -> Option<u8> {
    let mut ids = [0u32; PLAIN.len() + 1];
    let mut count = 0;
    if unsafe { GetUpdatedClipboardFormats(ids.as_mut_ptr(), ids.len() as u32, &mut count) } == 0 {
        return None;
    }
    plain_formats(ids.get(..count as usize)?)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RuleSource {
    generation: u64,
    epoch: u64,
    owner: usize,
    pid: u32,
    tid: u32,
    formats: u8,
}

#[derive(Default)]
struct RuleRead {
    generation: u64,
    approved: Option<RuleSource>,
}

impl RuleRead {
    fn begin(&mut self, generation: u64) -> bool {
        self.approved = None;
        // Another read of this generation (e.g. direct enhancement) may
        // retire the first observation but cannot grant it a new owner.
        std::mem::replace(&mut self.generation, generation) != generation
    }

    fn finish(&mut self, before: RuleSource, after: Option<RuleSource>) {
        if self.generation == before.generation && after == Some(before) {
            self.approved = after;
        }
    }

    fn take(&mut self, generation: u64) -> Result<RuleSource, Fault> {
        let source = self.approved.take().ok_or(Fault::Unsupported)?;
        if source.generation != generation {
            return Err(Fault::Changed);
        }
        Ok(source)
    }
}

const MARKERS: [&str; 6] = [
    "ExcludeClipboardContentFromMonitorProcessing",
    "Clipboard Viewer Ignore",
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
    "org.nspasteboard.ConcealedType",
    "application/x-kde-passwordManagerHint",
];

pub(super) fn sequence() -> Option<u64> {
    // A zero return is indistinguishable from insufficient clipboard access.
    let value = unsafe { GetClipboardSequenceNumber() };
    (value != 0).then_some(value.into())
}

fn registered(name: &str) -> Result<u32, Fault> {
    let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
    let id = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    (id != 0).then_some(id).ok_or(Fault::Unavailable)
}

/// A lease is strictly stack-local: no UI wait, focus change or retry while open.
struct Lease;
impl Lease {
    fn open(owner: HWND) -> Result<Self, Fault> {
        if unsafe { OpenClipboard(owner) } == 0 {
            Err(Fault::Busy)
        } else {
            Ok(Self)
        }
    }

    fn unversioned_and_empty(&self) -> bool {
        // Only called while this thread owns the clipboard. A delayed or
        // unsupported format still counts, and enumeration must not fail.
        let empty = unsafe {
            SetLastError(0);
            EnumClipboardFormats(0) == 0 && GetLastError() == 0
        };
        empty && sequence().is_none()
    }
    fn plain_formats(&self) -> Option<u8> {
        let mut ids = [0; PLAIN.len() + 1];
        let mut previous = 0;
        for index in 0..ids.len() {
            // Zero can mean either completion or failure. The fifth entry
            // alone disproves eligibility, even if enumeration never ends.
            unsafe { SetLastError(0) };
            previous = unsafe { EnumClipboardFormats(previous) };
            if previous == 0 {
                if unsafe { GetLastError() } != 0 {
                    return None;
                }
                return plain_formats(&ids[..index]);
            }
            ids[index] = previous;
        }
        None
    }
    fn close(self) -> bool {
        std::mem::forget(self);
        unsafe { CloseClipboard() != 0 }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

/// Local ownership ends only on successful SetClipboardData.
struct Block(HGLOBAL);
impl Block {
    fn new(bytes: &[u8]) -> Result<Self, Fault> {
        Self::bounded(bytes, FORMAT_LIMIT)
    }
    fn bounded(bytes: &[u8], limit: usize) -> Result<Self, Fault> {
        if bytes.len() > limit {
            return Err(Fault::TooLarge);
        }
        // SAFETY: Text includes its terminator. Images have an exact binary
        // length. Initialize under GlobalLock and unlock before publication.
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len());
            if handle.is_null() {
                return Err(Fault::Unavailable);
            }
            let owner = Self(handle);
            let dst = GlobalLock(handle).cast::<u8>();
            if dst.is_null() {
                return Err(Fault::Unavailable);
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            GlobalUnlock(handle);
            Ok(owner)
        }
    }

    fn publish(self, format: u32) -> bool {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return false;
        }
        std::mem::forget(self);
        true
    }
}
impl Drop for Block {
    fn drop(&mut self) {
        unsafe {
            GlobalFree(self.0);
        }
    }
}

/// Copies a bounded byte buffer while Win32 owns its backing allocation.
fn read_format(
    _lease: &Lease,
    format: u32,
    limit: usize,
    recheck: impl FnOnce() -> Result<(), Fault>,
) -> Result<Vec<u8>, Fault> {
    // SAFETY: Only known HGLOBAL formats, never CF_BITMAP's GDI handle.
    // No pointer outlives the lock or clipboard lease.
    unsafe {
        let handle = GetClipboardData(format);
        if handle.is_null() {
            return Err(Fault::Unavailable);
        }
        // A delayed owner may have stalled past lock, cancellation or timeout.
        recheck()?;
        let len = GlobalSize(handle);
        if len == 0 {
            return Err(Fault::Invalid);
        }
        if len > limit {
            return Err(Fault::TooLarge);
        }
        let data = GlobalLock(handle).cast::<u8>();
        if data.is_null() {
            return Err(Fault::Unavailable);
        }
        let bytes = std::slice::from_raw_parts(data, len).to_vec();
        GlobalUnlock(handle);
        Ok(bytes)
    }
}

pub(super) struct Board {
    // HWND is an opaque USER handle, not dereferenced on worker threads.
    window: usize,
    enabled: AtomicBool,
    rule_epoch: AtomicU64,
    rule_read: Mutex<RuleRead>,
    html: u32,
    png: Option<u32>,
    published_image: AtomicU64,
    markers: Vec<u32>,
}

impl Board {
    pub(super) fn new(window: HWND) -> Result<Self, Fault> {
        Ok(Self {
            window: window as usize,
            enabled: AtomicBool::new(true),
            rule_epoch: AtomicU64::new(0),
            rule_read: Mutex::default(),
            html: registered("HTML Format")?,
            png: registered("PNG").ok(),
            published_image: AtomicU64::new(0),
            markers: MARKERS
                .iter()
                .map(|s| registered(s))
                .collect::<Result<_, _>>()?,
        })
    }

    pub(super) fn enable(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
        if !enabled {
            // Revocation must never make the UI wait on a reader or writer.
            self.rule_epoch.fetch_add(1, Ordering::AcqRel);
        }
    }

    /// A one-shot reader has a fresh Board. For a grant bound to the
    /// parent's own publication, retain the exact requested format instead
    /// of choosing a Windows-synthesized alternative. Metadata still checks
    /// the actual owner, generation and availability of this representation.
    #[cfg(not(test))]
    pub(super) fn for_reader(window: HWND, expected: &Meta) -> Result<Self, Fault> {
        let board = Self::new(window)?;
        if expected.own
            && let Some(kind) = expected.image
        {
            let format = image_format(kind, board.png).ok_or(Fault::Unsupported)?;
            board.published_image.store(
                (expected.generation << 32) | u64::from(format),
                Ordering::Release,
            );
        }
        Ok(board)
    }

    fn rule_source(&self, generation: u64, lease: Option<&Lease>) -> Option<RuleSource> {
        let epoch = self.rule_epoch.load(Ordering::Acquire);
        let owner = unsafe { GetClipboardOwner() };
        if generation == 0
            || owner.is_null()
            || owner as usize == self.window
            || !self.enabled.load(Ordering::Acquire)
            || sequence() != Some(generation)
        {
            return None;
        }
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(owner, &mut pid) };
        if tid == 0 || pid == 0 || pid == std::process::id() {
            return None;
        }
        // Use the same snapshot API before, after and at publication. Also
        // enumerate under the lock, including Windows' synthesized formats.
        let formats = read_formats()?;
        if let Some(lease) = lease
            && (lease.plain_formats()? & formats != formats
                || unsafe { GetOpenClipboardWindow() } as usize != self.window
                || !focus::is_ours(self.window as HWND))
        {
            return None;
        }
        if self.sensitive()
            || unsafe { IsClipboardFormatAvailable(TEXT) } == 0
            || unsafe { GetClipboardOwner() } != owner
            || sequence() != Some(generation)
            || self.rule_epoch.load(Ordering::Acquire) != epoch
        {
            return None;
        }
        Some(RuleSource {
            generation,
            epoch,
            owner: owner as usize,
            pid,
            tid,
            formats,
        })
    }

    fn sensitive(&self) -> bool {
        // Presence alone suppresses collection. Looking up the optional DWORD
        // values could itself invoke an untrusted delayed renderer.
        self.markers
            .iter()
            .any(|&id| unsafe { IsClipboardFormatAvailable(id) != 0 })
    }

    fn authorized(&self, permit: &Permit) -> bool {
        self.enabled.load(Ordering::Acquire) && focus::input_available() && permit()
    }

    fn verify(&self, expected: u64, permit: &Permit) -> Result<(), Fault> {
        if !self.authorized(permit) {
            return Err(Fault::Expired);
        }
        if sequence() != Some(expected) {
            return Err(Fault::Changed);
        }
        Ok(())
    }

    fn formats(&self, generation: u64, own: bool) -> (bool, bool, Option<ImageKind>) {
        // Windows can synthesize V5 from an ordinary DIB and vice versa.
        // For our own exact generation, verify the format we actually wrote.
        let stamp = self.published_image.load(Ordering::Acquire);
        let published = (own && stamp >> 32 == generation).then_some(stamp as u32);
        offered(self.html, self.png, published, |id| unsafe {
            IsClipboardFormatAvailable(id) != 0
        })
    }

    fn prepare(&self, payload: &Payload) -> Result<(u32, Block, Option<Block>), Fault> {
        if let Some(image) = &payload.image {
            if !payload.text.is_empty() || payload.html.is_some() {
                return Err(Fault::Invalid);
            }
            image.validate()?;
            let format = image_format(image.kind, self.png).ok_or(Fault::Unsupported)?;
            return Ok((format, Block::bounded(&image.bytes, IMAGE_BYTES)?, None));
        }
        if payload.text.is_empty()
            || payload.text.contains('\0')
            || payload.html.as_ref().is_some_and(|s| s.contains('\0'))
        {
            return Err(Fault::Invalid);
        }
        if payload.text.len() > FORMAT_LIMIT
            || payload
                .html
                .as_ref()
                .is_some_and(|s| s.len() > FORMAT_LIMIT)
        {
            return Err(Fault::TooLarge);
        }
        let text: Vec<u8> = payload
            .text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let text = Block::new(&text)?;
        let html = payload
            .html
            .as_deref()
            .map(|s| Block::new(&wire::encode_fragment(s)))
            .transpose()?;
        Ok((TEXT, text, html))
    }
}

impl Board {
    pub(super) fn read_local(
        &self,
        expected: &Meta,
        permit: &Permit,
        holder: HWND,
    ) -> Result<Payload, Fault> {
        if expected.sensitive {
            return Err(Fault::Sensitive);
        }
        let (format, limit) = match (expected.text, expected.html, expected.image) {
            (true, _, None) => (TEXT, FORMAT_LIMIT),
            (false, false, Some(kind)) => (
                image_format(kind, self.png).ok_or(Fault::Unsupported)?,
                IMAGE_BYTES,
            ),
            _ => return Err(Fault::Unsupported),
        };
        self.verify(expected.generation, permit)?;
        let lease = Lease::open(holder)?;
        let owner = unsafe { GetClipboardOwner() };
        // Delayed providers can change available formats without an immediate
        // sequence bump. Check the approved owner and formats inside the lease.
        if self.metadata()? != *expected {
            return Err(Fault::Changed);
        }
        let check = || {
            if self.sensitive() {
                return Err(Fault::Sensitive);
            }
            if unsafe { GetClipboardOwner() } != owner
                || self.formats(expected.generation, expected.own)
                    != (expected.text, expected.html, expected.image)
            {
                return Err(Fault::Changed);
            }
            self.verify(expected.generation, permit)
        };
        let fetch = |format, limit| {
            check()?;
            read_format(&lease, format, limit, check)
        };
        let primary = fetch(format, limit)?;
        let html = expected
            .html
            .then(|| fetch(self.html, FORMAT_LIMIT))
            .transpose()?;
        check()?;
        if !lease.close() {
            return Err(Fault::Unknown);
        }
        if let Some(kind) = expected.image {
            let image = Payload::picture(kind, primary)?;
            self.verify(expected.generation, permit)?;
            return Ok(image);
        }
        let text = wire::decode_text(&primary).ok_or(Fault::Invalid)?;
        if text.len() > FORMAT_LIMIT {
            return Err(Fault::TooLarge);
        }
        let html = html
            .as_deref()
            .map(|bytes| wire::decode_fragment(bytes).ok_or(Fault::Invalid))
            .transpose()?;
        self.verify(expected.generation, permit)?;
        Ok(Payload {
            text,
            html,
            image: None,
        })
    }
}

impl Board {
    fn publish_checked(
        &self,
        expected: Option<u64>,
        payload: &Payload,
        permit: &Permit,
        rule: Option<RuleSource>,
    ) -> Written {
        let (format, primary, html) = match self.prepare(payload) {
            Ok(blocks) => blocks,
            Err(fault) => return Written::Rejected(fault),
        };
        let window = self.window as HWND;
        if !self.enabled.load(Ordering::Acquire) || !focus::is_ours(window) {
            return Written::Rejected(Fault::Unavailable);
        }
        let lease = match Lease::open(window) {
            Ok(lease) => lease,
            Err(fault) => return Written::Rejected(fault),
        };
        // Comparison and clear are in the same Win32 clipboard critical section,
        // with a non-null owner and fully prepared movable allocations.
        if let Some(generation) = expected {
            if let Some(approved) = rule
                && self.rule_source(generation, Some(&lease)) != Some(approved)
            {
                return Written::Rejected(Fault::Changed);
            }
            if let Err(fault) = self.verify(generation, permit) {
                return Written::Rejected(fault);
            }
        } else {
            if !lease.unversioned_and_empty() {
                return Written::Rejected(Fault::Changed);
            }
            if !self.authorized(permit) {
                return Written::Rejected(Fault::Expired);
            }
        }
        if unsafe { EmptyClipboard() } == 0 {
            return Written::Rejected(Fault::Unavailable);
        }
        // The previous owner may have stalled EmptyClipboard. Revocation
        // now leaves a partial result. It never grants the next format.
        let allowed = || unsafe { GetClipboardOwner() == window } && self.authorized(permit);
        if !allowed()
            || !primary.publish(format)
            || html.is_some_and(|block| !allowed() || !block.publish(self.html))
        {
            // EmptyClipboard may already have removed the previous contents.
            return Written::Partial;
        }
        if !lease.close() {
            return Written::Unknown;
        }
        match sequence() {
            Some(after)
                if Some(after) != expected
                    && unsafe { GetClipboardOwner() } == window
                    && sequence() == Some(after) =>
            {
                let stamp = if payload.image.is_some() {
                    (after << 32) | u64::from(format)
                } else {
                    0
                };
                self.published_image.store(stamp, Ordering::Release);
                Written::Complete(after)
            }
            _ => Written::Unknown,
        }
    }
}

impl Clipboard for Board {
    fn confirms_empty_start(&self, permit: &Permit) -> bool {
        // Zero alone may mean access was denied. Never enumerate without
        // successfully opening the clipboard, and never request format data.
        if sequence().is_some() || !self.authorized(permit) {
            return false;
        }
        let Ok(lease) = Lease::open(self.window as HWND) else {
            return false;
        };
        let proven = lease.unversioned_and_empty();
        // A publication after close belongs to the new watch. A second
        // sequence check outside the lock would discard that first copy.
        lease.close() && proven && self.authorized(permit)
    }

    fn metadata(&self) -> Result<Meta, Fault> {
        if !self.enabled.load(Ordering::Acquire) {
            return Err(Fault::Denied);
        }
        let generation = sequence().ok_or(Fault::Unavailable)?;
        let owner = unsafe { GetClipboardOwner() };
        let own = owner as usize == self.window;
        // The clipboard owner can be an intermediary, so its image name is
        // evidence for exclusion, never proof for a positive source rule.
        let origin = focus::window_name(owner).map_or(Origin::Unknown, Origin::Inferred);
        let (text, html, image) = self.formats(generation, own);
        let meta = Meta {
            generation,
            own,
            origin,
            sensitive: self.sensitive(),
            text,
            html,
            image,
            // Metadata alone cannot prove that all offered formats are eager.
            complete: false,
        };
        if sequence() != Some(generation) || unsafe { GetClipboardOwner() } != owner {
            return Err(Fault::Changed);
        }
        Ok(meta)
    }

    fn read(&self, expected: &Meta, permit: &Permit) -> Result<Payload, Fault> {
        let generation = expected.generation;
        self.rule_epoch.fetch_add(1, Ordering::AcqRel);
        let fresh = self
            .rule_read
            .lock()
            .is_ok_and(|mut state| state.begin(generation));
        let before = if fresh
            && expected.text
            && !expected.html
            && expected.image.is_none()
            && !expected.own
            && !expected.sensitive
            && permit()
        {
            self.rule_source(generation, None)
        } else {
            None
        };
        // A release build never falls back to a potentially unbounded
        // GetClipboardData call in the resident process. Adapter unit tests
        // exercise that primitive directly on their disposable desktop.
        #[cfg(test)]
        let data = self.read_local(expected, permit, ptr::null_mut())?;
        #[cfg(not(test))]
        let data = {
            self.verify(expected.generation, permit)?;
            super::reader::read(self, self.window, expected, permit)?
        };
        // Both paths bind evidence to the same successful read. An unavailable
        // probe never invalidates an otherwise legitimate history capture.
        if let Some(source) = before
            && permit()
        {
            let after = self.rule_source(generation, None);
            if let Ok(mut state) = self.rule_read.lock() {
                state.finish(source, after);
            }
        }
        Ok(data)
    }

    fn write(&self, expected: u64, payload: &Payload, mode: WriteMode, permit: &Permit) -> Written {
        let rule = if mode == WriteMode::Rule {
            let source = self
                .rule_read
                .lock()
                .map_err(|_| Fault::Unavailable)
                .and_then(|mut state| state.take(expected));
            match source {
                Ok(source) => Some(source),
                Err(fault) => return Written::Rejected(fault),
            }
        } else {
            None
        };
        if mode != WriteMode::User && (payload.image.is_some() || payload.html.is_some()) {
            return Written::Rejected(Fault::Unsupported);
        }
        self.publish_checked(Some(expected), payload, permit, rule)
    }
    fn inspect_empty_destination(&self, permit: &Permit) -> bool {
        self.confirms_empty_start(permit)
    }
    fn fill_empty(&self, data: &Payload, permit: &Permit) -> Written {
        // prepare() validates either text with optional HTML or one image.
        // publish_checked(None, ..) reproves an empty, unversioned board
        // under the same exclusive lease immediately before clearing it.
        self.publish_checked(None, data, permit, None)
    }

    fn can_replace(&self) -> bool {
        true
    }
}

#[cfg(test)]
pub(super) fn seed(window: HWND, text: &str) -> u64 {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let block = Block::new(&bytes).unwrap();
    let lease = Lease::open(window).unwrap();
    assert_ne!(unsafe { EmptyClipboard() }, 0);
    assert!(block.publish(TEXT));
    assert!(lease.close());
    sequence().unwrap()
}

#[cfg(test)]
mod rule_tests {
    use super::*;

    #[test]
    fn image_metadata_preserves_text_priority_and_checks_the_actual_publication() {
        const HTML: u32 = 0xc001;
        const PNG: u32 = 0xc002;
        let select = |ids: &[u32], own| offered(HTML, Some(PNG), own, |id| ids.contains(&id));
        assert_eq!(select(&[TEXT, HTML, PNG, DIB], None), (true, true, None));
        assert_eq!(select(&[TEXT, DIB_V5], None), (true, false, None));
        assert_eq!(select(&[HTML, DIB], None), (false, true, None));
        assert_eq!(select(&[DIB, DIB_V5, PNG], None).2, Some(ImageKind::Png));
        assert_eq!(select(&[DIB, DIB_V5], None).2, Some(ImageKind::DibV5));
        assert_eq!(select(&[DIB], None).2, Some(ImageKind::Dib));
        assert_eq!(select(&[DIB, DIB_V5], Some(DIB)).2, Some(ImageKind::Dib));
        assert_eq!(select(&[DIB_V5], Some(PNG)).2, None);
        assert_eq!(select(&[2], None).2, None); // CF_BITMAP is not an HGLOBAL.
        assert_eq!(image_format(ImageKind::Tiff, Some(PNG)), None);
        assert_eq!(image_format(ImageKind::Png, None), None);
        for id in [DIB, DIB_V5, PNG] {
            assert!(plain_formats(&[TEXT, id]).is_none());
        }
    }

    #[test]
    fn only_the_plain_text_family_can_be_rewritten() {
        let [unicode, ansi, oem, locale] = PLAIN;
        assert_eq!(plain_formats(&[unicode]), Some(1));
        assert_eq!(plain_formats(&[ansi, locale, unicode, oem]), Some(15));
        assert_eq!(plain_formats(&[ansi, locale, oem]), None);
        assert_eq!(plain_formats(&[unicode, unicode]), None);
        for extra in [0, 8, 15, 0x200, 0xc001] {
            assert_eq!(plain_formats(&[unicode, extra]), None);
        }
    }

    #[test]
    fn a_changed_or_unverifiable_read_cannot_supply_a_write_grant() {
        let first = RuleSource {
            generation: 3,
            epoch: 2,
            owner: 5,
            pid: 7,
            tid: 11,
            formats: 1,
        };
        for changed in [
            None,
            Some(RuleSource {
                generation: 4,
                ..first
            }),
            Some(RuleSource { epoch: 3, ..first }),
            Some(RuleSource { owner: 6, ..first }),
            Some(RuleSource { pid: 8, ..first }),
            Some(RuleSource { tid: 12, ..first }),
            Some(RuleSource {
                formats: 15,
                ..first
            }),
        ] {
            let mut read = RuleRead::default();
            assert!(read.begin(3));
            read.finish(first, changed);
            assert!(read.take(3).is_err());
        }
        let mut read = RuleRead::default();
        assert!(read.begin(3));
        read.finish(first, Some(first));
        assert!(read.take(3).ok() == Some(first));
        assert!(read.take(3).is_err());
        assert!(!read.begin(3));
        assert!(read.begin(4));
        read.finish(first, Some(first));
        assert!(read.take(3).is_err());
    }
}

/// An opt-in integration test. Never run it on the user's desktop. Use a
/// disposable VM or a fresh Wine prefix on a private Xvfb server. This writes
/// *only* synthetic data and deliberately does not read previous contents.
#[cfg(test)]
mod tests {
    use super::super::Desktop;
    use super::*;
    use crate::platform::{Binding, Host, Key};
    use std::{
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use windows_sys::Win32::{
        Foundation::ERROR_HOTKEY_ALREADY_REGISTERED,
        UI::Input::KeyboardAndMouse::{
            MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
        },
    };

    // Thread registrations use a NULL owner and distinct IDs, independent
    // of Cliploom's hidden HWND. This is not a second process or a key press.
    struct Other(i32);
    impl Other {
        fn claim(id: i32, modifiers: u32, key: u8) -> Result<Self, u32> {
            // SAFETY: this disposable test owns the calling thread and IDs.
            if unsafe { RegisterHotKey(ptr::null_mut(), id, modifiers | MOD_NOREPEAT, key.into()) }
                == 0
            {
                return Err(unsafe { GetLastError() });
            }
            Ok(Self(id))
        }
    }
    impl Drop for Other {
        fn drop(&mut self) {
            // SAFETY: acquired by claim() on this same thread.
            let removed = unsafe { UnregisterHotKey(ptr::null_mut(), self.0) };
            assert!(removed != 0 || thread::panicking());
        }
    }

    fn competing_registration(host: &mut Desktop) {
        assert!(host.state.next_shortcut.get() < 0x6b01);
        let old = || Other::claim(0x6b02, MOD_CONTROL | MOD_ALT, b'K');
        let new = || Other::claim(0x6b01, MOD_CONTROL | MOD_ALT | MOD_SHIFT, b'G');
        let next = Some(Key::new(Key::CTRL | Key::ALT | Key::SHIFT, 'G').unwrap());
        let original_id = host.state.shortcuts[0].get().unwrap().id;
        let held = new().expect("T03 candidate was not free");
        assert_eq!(host.bind(Binding::Panel, next), Err(Fault::Conflict));
        assert_eq!(host.state.shortcuts[0].get().unwrap().id, original_id);
        assert!(matches!(old(), Err(ERROR_HOTKEY_ALREADY_REGISTERED)));
        drop(held);
        host.bind(Binding::Panel, next).unwrap();
        drop(old().expect("T03 previous key was not released"));
        assert!(matches!(new(), Err(ERROR_HOTKEY_ALREADY_REGISTERED)));
        host.bind(Binding::Panel, Some(Key::H)).unwrap();
        drop(new().expect("T03 new key was not released"));
    }

    fn pump_until<T>(worker: thread::JoinHandle<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !worker.is_finished() {
            assert!(Instant::now() < deadline, "clipboard worker timed out");
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
        worker.join().unwrap()
    }

    #[test]
    #[ignore = "overwrites the clipboard and registers hotkeys, disposable isolated desktop only"]
    fn isolated_windows_roundtrip() {
        assert_eq!(
            std::env::var("CLIPLOOM_DISPOSABLE_DESKTOP").as_deref(),
            Ok("1")
        );
        let mut host = Desktop::start(Arc::new(|_| {})).expect("create Win32 owner");
        host.bind(Binding::Panel, Some(Key::K)).unwrap();
        host.bind(Binding::Direct, Some(Key::J)).unwrap();
        assert_eq!(
            host.bind(Binding::Direct, Some(Key::K)),
            Err(Fault::Conflict)
        );
        assert_eq!(host.state.shortcuts[1].get().unwrap().key, u16::from(b'J'));
        competing_registration(&mut host);
        host.bind(Binding::Direct, Some(Key::K)).unwrap();
        let old_id = host.state.shortcuts[1].get().unwrap().id;
        host.bind(Binding::Direct, None).unwrap();
        host.bind(Binding::Direct, Some(Key::K)).unwrap();
        assert_ne!(host.state.shortcuts[1].get().unwrap().id, old_id);
        let window = host.state.hwnd;
        // Seed a brand new clipboard without reading any previous body.
        let start = seed(window, "a");
        let board = host.clipboard();
        let meta = pump_until(thread::spawn(move || {
            let allow: Permit = Arc::new(|| true);
            let deny: Permit = Arc::new(|| false);
            let payload = Payload {
                text: "两行\r\n🦀".into(),
                html: Some("<b>两行🦀</b>".into()),
                image: None,
            };
            assert_eq!(
                board.write(start, &payload, WriteMode::User, &deny),
                Written::Rejected(Fault::Expired)
            );
            assert_eq!(sequence(), Some(start));
            let result = board.write(start, &payload, WriteMode::User, &allow);
            let Written::Complete(after) = result else {
                panic!("write result: {result:?}")
            };
            let meta = board.metadata().unwrap();
            assert_eq!(meta.generation, after);
            assert!(meta.own && meta.text && meta.html && !meta.sensitive);
            assert!(matches!(board.read(&meta, &deny), Err(Fault::Expired)));
            assert!(board.read(&meta, &allow).unwrap() == payload);
            assert!(board.can_replace());
            for mode in [WriteMode::Rule, WriteMode::ReplaceOld] {
                assert_eq!(
                    board.write(after, &payload, mode, &allow),
                    Written::Rejected(Fault::Unsupported)
                );
            }
            assert_eq!(
                board.write(start, &Payload::plain("a"), WriteMode::ReplaceOld, &allow),
                Written::Rejected(Fault::Changed)
            );
            assert_eq!(sequence(), Some(after));
            meta
        }));
        host.state.suspend(super::super::LOCKED, true);
        assert_eq!(host.clipboard().metadata(), Err(Fault::Denied));
        host.state.suspend(super::super::LOCKED, false);
        assert_eq!(host.clipboard().metadata(), Ok(meta));
        // Authorize the clear and first format only. Once text is published
        // a withdrawal forbids the HTML write and any success receipt.
        let board = host.clipboard();
        pump_until(thread::spawn(move || {
            let checks = std::sync::atomic::AtomicUsize::new(0);
            let permit: Permit = Arc::new(move || checks.fetch_add(1, Ordering::SeqCst) < 2);
            let data = Payload {
                text: "first format".into(),
                html: Some("<b>second format</b>".into()),
                image: None,
            };
            let before = board.metadata().unwrap().generation;
            assert_eq!(
                board.write(before, &data, WriteMode::User, &permit),
                Written::Partial
            );
            let after = board.metadata().unwrap();
            assert!(after.own && after.text && !after.html);
            assert_ne!(after.generation, before);
        }));
        drop(host);
        // Resources, including both registrations, must have been released.
        let mut next = Desktop::start(Arc::new(|_| {})).unwrap();
        next.bind(Binding::Panel, Some(Key::H)).unwrap();
        next.bind(Binding::Direct, Some(Key::K)).unwrap();
        drop(next);
        println!(
            "\nPASS T03_HOTKEY os=windows other_registration=1 conflict=1 retained=1 rebound=1 released=1 sent=0"
        );
    }
}
