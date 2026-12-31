//! One read, one supervised invocation of this executable. Only the two
//! anonymous pipe endpoints cross the process boundary. No clipboard bytes,
//! IPC addresses or credentials in the command line, environment or files.
use super::{Fault, Instant, MAX_REPLY, MAX_REQUEST, Permit};
use crate::model::IO_LIMIT;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType, ReadFile, WriteFile},
    System::{
        Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        Diagnostics::ToolHelp::*,
        JobObjects::*,
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        Pipes::*,
        Threading::*,
    },
    UI::WindowsAndMessaging::{GetClassNameW, GetWindowThreadProcessId},
};

const POLL: Duration = Duration::from_millis(2);
const REQUEST_CAPACITY: u32 = 8192;
const REPLY_CAPACITY: u32 = 64 * 1024;
const REQUEST_PREFIX: usize = size_of::<u64>();

fn counter() -> Option<u64> {
    let mut current = 0;
    (unsafe { QueryPerformanceCounter(&mut current) } != 0).then(|| u64::try_from(current).ok())?
}

// Windows' performance counter shares a monotonic time base across processes.
// Sample it first and round down so the wire deadline can only get shorter.
fn cutoff(deadline: Instant) -> Option<u64> {
    let mut frequency = 0;
    if unsafe { QueryPerformanceFrequency(&mut frequency) } == 0 || frequency <= 0 {
        return None;
    }
    let start = counter()?;
    let duration = deadline
        .saturating_duration_since(Instant::now())
        .min(IO_LIMIT);
    let ticks = duration.as_nanos() * frequency as u128 / 1_000_000_000;
    start.checked_add(u64::try_from(ticks).ok()?)
}

// SAFETY: callers pass a fresh, exclusively owned kernel handle or its
// documented failure sentinel. Standard handles are borrowed, never wrapped.
unsafe fn owned(handle: HANDLE) -> Result<OwnedHandle, Fault> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(Fault::Unavailable);
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn pipe(size: u32) -> Result<(OwnedHandle, OwnedHandle), Fault> {
    let (mut reader, mut writer) = (null_mut(), null_mut());
    // SAFETY: CreatePipe initializes both handles on success. Neither end
    // is inheritable until explicitly selected in spawn().
    unsafe {
        if CreatePipe(&mut reader, &mut writer, null(), size) == 0 {
            return Err(Fault::Unavailable);
        }
        Ok((owned(reader)?, owned(writer)?))
    }
}

fn job() -> Result<OwnedHandle, Fault> {
    // SAFETY: unnamed, no inheritable handle, no assignment to our own
    // process. The parent owns the only handle for the entire exchange.
    unsafe {
        let handle = owned(CreateJobObjectW(null(), null()))?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            handle.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ) == 0
        {
            return Err(Fault::Unavailable);
        }
        Ok(handle)
    }
}

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: constructed only after successful initialization.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) }
    }
}

fn image(process: HANDLE) -> Option<Vec<u16>> {
    let mut buffer = vec![0u16; 32768];
    let mut size = buffer.len() as u32;
    // SAFETY: size is the writable buffer length in wide characters.
    if unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) } == 0
        || size == 0
    {
        return None;
    }
    buffer.truncate(size as usize);
    Some(buffer)
}

fn spawn(job: &OwnedHandle, input: OwnedHandle, output: OwnedHandle) -> Result<OwnedHandle, Fault> {
    let handles = [input.as_raw_handle(), output.as_raw_handle()];
    // SAFETY: handle list, attribute buffer and command line live until the
    // synchronous CreateProcessW returns. The system, not a shell, launches
    // the absolute executable. No other inheritable handles are passed.
    unsafe {
        let mut path = image(GetCurrentProcess()).ok_or(Fault::Unavailable)?;
        let mut command: Vec<u16> = "\"".encode_utf16().collect();
        command.extend_from_slice(&path);
        command.extend("\" --m0-read-once\0".encode_utf16());
        path.push(0);
        let mut bytes = 0;
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
        if bytes == 0 || bytes > 65536 {
            return Err(Fault::Unavailable);
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        if InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), 1, 0, &mut bytes) == 0 {
            return Err(Fault::Unavailable);
        }
        let mut attributes = Attributes(storage);
        for handle in handles {
            if SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) == 0 {
                return Err(Fault::Unavailable);
            }
        }
        let list = attributes.0.as_mut_ptr().cast();
        if UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handles.as_ptr().cast(),
            size_of_val(&handles),
            null_mut(),
            null(),
        ) == 0
        {
            return Err(Fault::Unavailable);
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of_val(&startup) as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = handles[0];
        startup.StartupInfo.hStdOutput = handles[1];
        // Unexpected stderr output invalidates the framed reply.
        startup.StartupInfo.hStdError = handles[1];
        startup.lpAttributeList = list;
        let mut info = PROCESS_INFORMATION::default();
        if CreateProcessW(
            path.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            null(),
            null(),
            &startup.StartupInfo,
            &mut info,
        ) == 0
        {
            return Err(Fault::Unavailable);
        }
        let child = owned(info.hProcess)?;
        drop(owned(info.hThread)?);
        // The child runs only its bounded handshake while unassigned. If
        // we disappear here, stdin reaches EOF instead of orphaning a
        // suspended process. The first request byte is sent only on success.
        if AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) == 0 {
            TerminateProcess(child.as_raw_handle(), 1);
            return Err(Fault::Unavailable);
        }
        Ok(child)
    }
}

// Dedicated anonymous byte pipes, one reader each. Never start a synchronous
// parent read for bytes that have not yet arrived. None means writer closed.
fn available(pipe: HANDLE) -> Result<Option<usize>, Fault> {
    let mut count = 0;
    unsafe {
        if PeekNamedPipe(pipe, null_mut(), 0, null_mut(), &mut count, null_mut()) != 0 {
            Ok(Some(count as usize))
        } else if matches!(GetLastError(), ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED) {
            Ok(None)
        } else {
            Err(Fault::Unavailable)
        }
    }
}

fn read_frame(
    pipe: HANDLE,
    limit: usize,
    check: impl Fn() -> Result<(), Fault>,
) -> Result<Vec<u8>, Fault> {
    let read = |mut dst: &mut [u8]| -> Result<(), Fault> {
        while !dst.is_empty() {
            check()?;
            let ready = available(pipe)?.ok_or(Fault::Invalid)?;
            if ready == 0 {
                std::thread::sleep(POLL);
                continue;
            }
            let n = ready.min(dst.len());
            let mut got = 0;
            // SAFETY: n is no larger than either the destination or the
            // queued bytes. Both protocol limits fit a DWORD.
            if unsafe { ReadFile(pipe, dst.as_mut_ptr(), n as u32, &mut got, null_mut()) } == 0
                || got == 0
            {
                return Err(Fault::Invalid);
            }
            dst = &mut dst[got as usize..];
        }
        Ok(())
    };
    let mut header = [0; 4];
    read(&mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    if !(1..=limit).contains(&len) {
        return Err(Fault::Invalid);
    }
    let mut bytes = vec![0; len];
    read(&mut bytes)?;
    Ok(bytes)
}

fn write_frame(pipe: HANDLE, bytes: &[u8]) -> Result<(), Fault> {
    let size = (bytes.len() as u32).to_le_bytes();
    for chunk in [&size[..], bytes] {
        // SAFETY: both protocol limits fit a DWORD. Only the disposable
        // child writes a frame larger than the capacity of its empty pipe.
        let mut written = 0;
        if unsafe {
            WriteFile(
                pipe,
                chunk.as_ptr(),
                chunk.len() as u32,
                &mut written,
                null_mut(),
            )
        } == 0
            || written as usize != chunk.len()
        {
            return Err(Fault::Unavailable);
        }
    }
    Ok(())
}

pub(super) fn exchange(
    request: &[u8],
    reply_limit: usize,
    permit: &Permit,
    deadline: Instant,
) -> Result<Vec<u8>, Fault> {
    const { assert!(MAX_REQUEST + REQUEST_PREFIX + 4 <= REQUEST_CAPACITY as usize) };
    if !(8..=MAX_REQUEST).contains(&request.len()) || !(2..=MAX_REPLY).contains(&reply_limit) {
        return Err(Fault::Invalid);
    }
    let check = || {
        if Instant::now() >= deadline {
            Err(Fault::ReadStalled)
        } else if !permit() {
            Err(Fault::Expired)
        } else {
            Ok(())
        }
    };
    check()?;
    let job = job()?;
    let (input, writer) = pipe(REQUEST_CAPACITY)?;
    let (reader, output) = pipe(REPLY_CAPACITY)?;
    check()?;
    let child = spawn(&job, input, output)?;
    let run = || {
        let mut frame = Vec::with_capacity(REQUEST_PREFIX + request.len());
        frame.extend(cutoff(deadline).ok_or(Fault::Unavailable)?.to_le_bytes());
        frame.extend_from_slice(request);
        check()?;
        write_frame(writer.as_raw_handle(), &frame)?;
        let data = read_frame(reader.as_raw_handle(), reply_limit, check)?;
        loop {
            check()?;
            let state = unsafe { WaitForSingleObject(child.as_raw_handle(), 2) };
            match state {
                WAIT_OBJECT_0 => break,
                WAIT_TIMEOUT if available(reader.as_raw_handle())?.unwrap_or(0) == 0 => (),
                _ => return Err(Fault::Invalid),
            }
        }
        let mut code = 0;
        if unsafe { GetExitCodeProcess(child.as_raw_handle(), &mut code) } == 0
            || code != 0
            || available(reader.as_raw_handle())?.is_some()
        {
            return Err(Fault::Invalid);
        }
        check()?;
        Ok(data)
    };
    let result = run().or_else(|e| check().and(Err(e)));
    if result.is_err() {
        drop(writer);
        // Only this read belongs to the job. Never terminate a worker thread
        // or try to close another thread's clipboard lease.
        unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
    }
    result
}

fn actual_parent() -> Option<u32> {
    // SAFETY: only process IDs are inspected. The snapshot is closed before
    // reading any request. No executable names from the list are retained.
    unsafe {
        let list = owned(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)).ok()?;
        let mut item = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(list.as_raw_handle(), &mut item);
        while more != 0 {
            if item.th32ProcessID == GetCurrentProcessId() {
                return Some(item.th32ParentProcessID);
            }
            more = Process32NextW(list.as_raw_handle(), &mut item);
        }
        None
    }
}

fn authorized_owner(window: usize, pid: u32) -> bool {
    let mut observed = 0;
    let mut class = [0u16; 64];
    unsafe {
        let window = window as HWND;
        if GetWindowThreadProcessId(window, &mut observed) == 0 || observed != pid {
            return false;
        }
        let n = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        n > 0
            && class[..n as usize]
                .iter()
                .copied()
                .eq("Cliploom.M0.DesktopOwner".encode_utf16())
    }
}

fn receive(handler: impl FnOnce(&[u8], Permit) -> Vec<u8>) -> Option<()> {
    let deadline = Instant::now() + IO_LIMIT;
    // SAFETY: these are borrowed standard handles valid for the lifetime of
    // the one-shot process. Both remote endpoints must belong to the actual
    // parent, whose image identity we check using a retained process handle.
    let (input, output, pid, parent) = unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE);
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        let (mut client, mut server) = (0, 0);
        if GetFileType(input) != FILE_TYPE_PIPE
            || GetFileType(output) != FILE_TYPE_PIPE
            || GetNamedPipeClientProcessId(input, &mut client) == 0
            || GetNamedPipeServerProcessId(output, &mut server) == 0
            || client == 0
            || client != server
            || Some(client) != actual_parent()
        {
            return None;
        }
        let parent = owned(OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            client,
        ))
        .ok()?;
        if image(parent.as_raw_handle())? != image(GetCurrentProcess())? {
            return None;
        }
        (input, output, client, parent)
    };
    let frame = read_frame(input, MAX_REQUEST + REQUEST_PREFIX, || {
        if Instant::now() >= deadline
            || unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) } != WAIT_TIMEOUT
        {
            Err(Fault::Expired)
        } else {
            Ok(())
        }
    })
    .ok()?;
    let mut assigned = 0;
    if unsafe { IsProcessInJob(GetCurrentProcess(), null_mut(), &mut assigned) } == 0
        || assigned == 0
    {
        return None;
    }
    let (prefix, request) = frame.split_at_checked(REQUEST_PREFIX)?;
    let expires = u64::from_le_bytes(prefix.try_into().ok()?);
    let window = usize::try_from(u64::from_le_bytes(request.get(..8)?.try_into().ok()?)).ok()?;
    let input_id = input as usize;
    let gate: Permit = Arc::new(move || {
        (unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) } == WAIT_TIMEOUT)
            && available(input_id as HANDLE) == Ok(Some(0))
            && authorized_owner(window, pid)
            && Instant::now() < deadline
            && counter().is_some_and(|now| now < expires)
    });
    if !gate() {
        return None;
    }
    let reply = handler(request, gate.clone());
    if !gate() || !(1..=MAX_REPLY).contains(&reply.len()) {
        return None;
    }
    write_frame(output, &reply).ok()
}

pub(super) fn serve(handler: impl FnOnce(&[u8], Permit) -> Vec<u8>) -> bool {
    receive(handler).is_some()
}
