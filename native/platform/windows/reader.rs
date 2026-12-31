//! A Win32 delayed renderer may hold a GetClipboardData caller indefinitely.
//! Only an authorised, pre-screened snapshot enters the disposable reader.
//! The resident process remains the only writer and the only sender.
use super::clipboard::Board;
use crate::{
    capture_protocol::{self as protocol, MAX_REPLY, MAX_REQUEST},
    model::IO_LIMIT,
    platform::{Clipboard, Fault, Meta, Payload, Permit},
};
use std::{
    ptr::{null, null_mut},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::{DataExchange::GetClipboardOwner, LibraryLoader::GetModuleHandleW},
    UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
};
use windows_sys::core::w;

mod process;

fn owner() -> u64 {
    // SAFETY: no data handle is retrieved or dereferenced.
    unsafe { GetClipboardOwner() as usize as u64 }
}

pub(super) fn read(
    board: &Board,
    parent: usize,
    expected: &Meta,
    permit: &Permit,
) -> Result<Payload, Fault> {
    let deadline = Instant::now() + IO_LIMIT;
    if !permit() {
        return Err(Fault::Expired);
    }
    let source = owner();
    let grant = protocol::request(parent as u64, source, expected)?;
    if &board.metadata()? != expected || owner() != source {
        return Err(Fault::Changed);
    }
    if !permit() {
        return Err(Fault::Expired);
    }
    let data = process::exchange(&grant, protocol::max_reply(expected)?, permit, deadline)?;
    if !permit() {
        return Err(Fault::Expired);
    }
    if owner() != source || &board.metadata()? != expected {
        return Err(Fault::Changed);
    }
    let payload = protocol::decode_response(&data, expected)?;
    if !permit() {
        return Err(Fault::Expired);
    }
    Ok(payload)
}

/// The reader uses a message-only HWND so a test observer can attribute a held
/// clipboard to its PID. It does not show a window, receive input or claim data.
struct ReaderWindow(HWND);
impl ReaderWindow {
    fn new() -> Result<Self, Fault> {
        // SAFETY: system static class, no user data, local to this thread.
        let handle = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            )
        };
        if handle.is_null() {
            Err(Fault::Unavailable)
        } else {
            Ok(Self(handle))
        }
    }
}
impl Drop for ReaderWindow {
    fn drop(&mut self) {
        // SAFETY: this thread created and exclusively owns the message window.
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

fn capture(input: &[u8], permit: Permit) -> Result<Payload, Fault> {
    let grant = protocol::decode_request(input)?;
    if !permit() {
        return Err(Fault::Expired);
    }
    let board = Board::for_reader(
        usize::try_from(grant.parent).map_err(|_| Fault::Invalid)? as HWND,
        &grant.metadata,
    )?;
    if owner() != grant.owner || board.metadata()? != grant.metadata {
        return Err(Fault::Changed);
    }
    let holder = ReaderWindow::new()?;
    // Bind the actual holder, not just its inferred process name. The local
    // adapter calls this gate under OpenClipboard and around every format.
    let approved_owner = grant.owner;
    let permit: Permit = std::sync::Arc::new(move || permit() && owner() == approved_owner);
    let data = board.read_local(&grant.metadata, &permit, holder.0)?;
    if !permit() {
        return Err(Fault::Expired);
    }
    if owner() != grant.owner || board.metadata()? != grant.metadata {
        return Err(Fault::Changed);
    }
    Ok(data)
}

/// Closed protocol. A direct command-line invocation cannot grant a request.
pub fn capture_child() -> bool {
    process::serve(|request, permit| protocol::response(capture(request, permit)))
}
