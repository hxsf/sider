//! Resolve an executable basename on demand, only on the icon worker. An icon
//! is decoration, never evidence for a source rule or a paste destination.
use super::focus;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    Graphics::Gdi::*,
    Storage::FileSystem::*,
    System::{
        Diagnostics::ToolHelp::*,
        RemoteDesktop::ProcessIdToSessionId,
        SystemInformation::{GetSystemDirectoryW, GetSystemWindowsDirectoryW},
    },
    UI::WindowsAndMessaging::{DI_NORMAL, DestroyIcon, DrawIconEx, HICON, PrivateExtractIconsW},
};

pub(super) fn load(id: &str, size: u32) -> Option<Vec<u8>> {
    if !(16..=128).contains(&size) || !executable(id) {
        return None;
    }
    running_image(id)
        .and_then(|path| extract(&path, size))
        .or_else(|| system_icon(id, size))
}

// A label from an old profile must never name a path, search pattern, device,
// alternate stream or environment substitution.
fn executable(id: &str) -> bool {
    let Some((stem, extension)) = id.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && extension.eq_ignore_ascii_case("exe")
        && id.encode_utf16().take(256).count() <= 255
        && component(id)
}

fn component(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with([' ', '.'])
        || name.contains([':', '\\', '/', '<', '>', '|', '?', '*', '"', '%'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let port = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"));
    !matches!(
        base.as_str(),
        "" | "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !port.is_some_and(|n| n.chars().count() == 1 && "123456789¹²³".contains(n))
}

fn session(pid: u32) -> Option<u32> {
    let mut current = 0;
    (unsafe { ProcessIdToSessionId(pid, &mut current) } != 0).then_some(current)
}

fn running_image(id: &str) -> Option<String> {
    let ours = session(std::process::id())?;
    let name_len = id.encode_utf16().count();
    // Only look up a path for a basename match in our own logon session.
    // Nothing from this snapshot is retained or sent to the clipboard reader.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return None;
    }
    // SAFETY: fresh successful snapshot, exclusively owned here.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut next = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    let mut found = None;
    let mut buffer = [0; 1024];
    while next != 0 {
        let pid = entry.th32ProcessID;
        if entry.szExeFile.iter().position(|&u| u == 0) == Some(name_len)
            && String::from_utf16(&entry.szExeFile[..name_len])
                .is_ok_and(|s| s.eq_ignore_ascii_case(id))
            && session(pid) == Some(ours)
            && let Some(image) = focus::process_image(pid, &mut buffer)
            && let Ok(path) = String::from_utf16(image)
            && path.rsplit('\\').next()?.eq_ignore_ascii_case(id)
        {
            // Identical names in different installations are ambiguous.
            if found
                .as_ref()
                .is_some_and(|old: &String| !old.eq_ignore_ascii_case(&path))
            {
                return None;
            }
            found = Some(path);
        }
        next = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
    }
    found
}

// Older history may outlive the process. Use OS directories, never the current
// directory, PATH, the shell's file associations or an executable search.
fn system_icon(id: &str, size: u32) -> Option<Vec<u8>> {
    let mut buf = [0u16; 1024];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    let root = String::from_utf16(&buf[..n]).ok()?;
    if id.eq_ignore_ascii_case("powershell.exe") || id.eq_ignore_ascii_case("powershell_ise.exe") {
        return extract(&format!(r"{root}\WindowsPowerShell\v1.0\{id}"), size);
    }
    extract(&format!(r"{root}\{id}"), size).or_else(|| {
        let n = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        let root = String::from_utf16(&buf[..n]).ok()?;
        extract(&format!(r"{root}\{id}"), size)
    })
}

fn local_device(name: &str) -> bool {
    name.strip_prefix(r"\Device\HarddiskVolume")
        .is_some_and(|tail| !tail.is_empty() && tail.bytes().all(|c| c.is_ascii_digit()))
}

fn local_file(path: &str) -> Option<Vec<u16>> {
    let [letter, b':', b'\\', ..] = *path.as_bytes() else {
        return None;
    };
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    let drive = [letter as u16, b':' as u16, 0];
    let mut mapping = [0u16; 1024];
    // Check the local DOS device mapping before any filesystem call, so a
    // mapped network drive cannot trigger a connection.
    if unsafe { QueryDosDeviceW(drive.as_ptr(), mapping.as_mut_ptr(), mapping.len() as u32) } == 0 {
        return None;
    }
    let end = mapping.iter().position(|&c| c == 0)?;
    if !local_device(&String::from_utf16(&mapping[..end]).ok()?) {
        return None;
    }
    let mut wide = drive[..2].to_vec();
    let mut parts = path[3..].split('\\').peekable();
    while let Some(part) = parts.next() {
        if !component(part) {
            return None;
        }
        wide.push(b'\\' as u16);
        wide.extend(part.encode_utf16());
        wide.push(0);
        let flags = unsafe { GetFileAttributesW(wide.as_ptr()) };
        let skip = FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
        if flags == INVALID_FILE_ATTRIBUTES
            || flags & skip != 0
            || (flags & FILE_ATTRIBUTE_DIRECTORY != 0) != parts.peek().is_some()
        {
            return None;
        }
        if parts.peek().is_none() {
            return Some(wide);
        }
        wide.pop();
    }
    None
}

fn extract(path: &str, size: u32) -> Option<Vec<u8>> {
    let file = local_file(path)?;
    let edge = size as i32;
    let mut icon = null_mut();
    // SAFETY: a NUL-terminated absolute path, one output slot, no shared
    // handle. Ask USER32 only for the embedded icon, not the shell's fallback.
    let result =
        unsafe { PrivateExtractIconsW(file.as_ptr(), 0, edge, edge, &mut icon, null_mut(), 1, 0) };
    if icon.is_null() {
        return None;
    }
    let image = if result == 1 {
        raster(icon, edge)
    } else {
        None
    };
    unsafe { DestroyIcon(icon) };
    image
}

fn raster(icon: HICON, edge: i32) -> Option<Vec<u8>> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: edge,
            biHeight: -2 * edge,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: a private memory DC, no window/screen capture. Two contiguous
    // top-down 32-bit DIBs, each exactly edge² pixels. Finish and flush GDI
    // writes before borrowing the bytes. Release every selected object here.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut image = None;
        if !bitmap.is_null() {
            let old = SelectObject(dc, bitmap);
            if !old.is_null() && !bits.is_null() {
                let count = edge as usize * edge as usize;
                let pixels = bits.cast::<[u8; 4]>();
                pixels.write_bytes(0, count);
                pixels.add(count).write_bytes(255, count);
                let drawn = [0, edge]
                    .into_iter()
                    .all(|y| DrawIconEx(dc, 0, y, icon, edge, edge, 0, null_mut(), DI_NORMAL) != 0);
                if GdiFlush() != 0 && drawn {
                    let pair = std::slice::from_raw_parts(pixels, count * 2);
                    image = rgba(&pair[..count], &pair[count..]);
                }
            }
            if !old.is_null() {
                SelectObject(dc, old);
            }
            DeleteObject(bitmap);
        }
        DeleteDC(dc);
        image
    }
}

// DrawIconEx handles both modern alpha icons and older AND/XOR masks. The
// difference of white and black backdrops is the uncovered fraction. The
// black rendering is premultiplied BGR; return straight RGBA.
fn rgba(black: &[[u8; 4]], white: &[[u8; 4]]) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(black.len() * 4);
    let mut visible = false;
    for (b, w) in black.iter().zip(white) {
        let mut uncovered = 0u32;
        for i in 0..3 {
            uncovered += u32::from(w[i].checked_sub(b[i])?);
        }
        let alpha = 255 - (uncovered + 1) / 3;
        visible |= alpha > 0;
        for i in [2, 1, 0] {
            let channel = u32::from(b[i]) * 255 + alpha / 2;
            output.push(channel.checked_div(alpha).unwrap_or(0).min(255) as u8);
        }
        output.push(alpha as u8);
    }
    visible.then_some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_never_specify_a_path_or_a_device() {
        for ok in ["notepad.exe", "POWerShell.EXE", "会议工具 2.exe", "a.b.exe"] {
            assert!(executable(ok));
        }
        for invalid in [
            "",
            ".exe",
            "note",
            "calc.dll",
            "cmd.exe.",
            r"C:\app.exe",
            r"\\server\app.exe",
            "../app.exe",
            "a:b.exe",
            "bad\0.exe",
            "*.exe",
            "%HOMEPATH%.exe",
            "CON.exe",
            "NUL.data.exe",
            "LPT1.exe",
            "COM².exe",
        ] {
            assert!(!executable(invalid));
        }
        assert!(!executable(&format!("{}.exe", "a".repeat(252))));
        assert!(local_device(r"\Device\HarddiskVolume4"));
        for device in [
            r"\Device\Mup\server\files",
            r"\Device\LanmanRedirector",
            r"\??\C:\",
            r"\Device\HarddiskVolume1\foo",
        ] {
            assert!(!local_device(device));
        }
        assert!(load("notepad.exe", u32::MAX).is_none());
    }

    #[test]
    fn icons_keep_row_order_and_straight_alpha_including_legacy_masks() {
        let black = [[0, 0, 128, 0], [0, 0, 0, 255], [255, 0, 0, 0], [0, 0, 0, 0]];
        let white = [[127, 127, 255, 0], [255; 4], [255, 0, 0, 255], [0; 4]];
        assert_eq!(
            rgba(&black, &white).unwrap(),
            [255, 0, 0, 128, 0, 0, 0, 0, 0, 0, 255, 255, 0, 0, 0, 255]
        );
        assert!(rgba(&[[0; 4]], &[[255; 4]]).is_none());
        assert!(rgba(&[[255; 4]], &[[0; 4]]).is_none());
    }

    #[test]
    #[ignore = "Windows guest with Notepad and Windows PowerShell installed"]
    fn stock_icons() {
        // Exercise the live-image resolver even if neither stock app is running.
        let mut buffer = [0; 1024];
        let own =
            focus::process_image(std::process::id(), &mut buffer).expect("test process image");
        let path = String::from_utf16(own).unwrap();
        let name = path.rsplit('\\').next().unwrap();
        assert!(running_image(name).is_some_and(|p| p.eq_ignore_ascii_case(&path)));
        let mut images = Vec::new();
        for name in ["notepad.exe", "PowerShell.EXE"] {
            let old =
                system_icon(name, 64).unwrap_or_else(|| panic!("missing system icon: {name}"));
            let public = crate::platform::load_app_icon(name, 64)
                .unwrap_or_else(|| panic!("missing resolved icon: {name}"));
            for pixels in [&old, &public] {
                assert_eq!(pixels.len(), 64 * 64 * 4);
                let (pixels, _) = pixels.as_chunks::<4>();
                assert!(pixels.iter().any(|p| p[3] == 0));
                assert!(pixels.iter().any(|p| p[3] > 180 && p[2] != p[0]));
            }
            images.push(public);
        }
        assert!(images[0] != images[1]);
        assert!(load("Cliploom.Nonexistent.App.4527.exe", 64).is_none());
    }
}
