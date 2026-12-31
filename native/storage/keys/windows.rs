//! One create-only, user-scoped DPAPI envelope in the history directory.
use super::{Key, KeyError, Path};
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    ptr::{self, NonNull},
    slice,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, ERROR_LOGON_FAILURE,
        ERROR_NO_SUCH_LOGON_SESSION, ERROR_NOT_AUTHENTICATED, ERROR_NOT_LOGGED_ON,
        ERROR_PASSWORD_RESTRICTION, GetLastError, LocalFree, NTE_BAD_DATA, NTE_BAD_KEY_STATE,
        NTE_BAD_KEYSET, NTE_PERM, NTE_SILENT_CONTEXT, NTE_UI_REQUIRED,
    },
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    },
};
use zeroize::Zeroize;

// Bound malformed input before allocating. A protected 32-byte key is small.
const MAX_ENVELOPE: usize = 64 * 1024;

struct Output {
    ptr: NonNull<u8>,
    len: usize,
}

impl Output {
    fn bytes(&self) -> &[u8] {
        // SAFETY: DPAPI returned exactly len bytes owned by this object.
        unsafe { slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: exclusive access to the buffer allocated by DPAPI. Clear
        // even a malformed plaintext result before releasing it with LocalFree.
        unsafe {
            slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len).zeroize();
            LocalFree(self.ptr.as_ptr().cast());
        }
    }
}

fn dpapi(id: &str, bytes: &[u8], protect: bool) -> Result<Output, KeyError> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| KeyError::Invalid)?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    // Bind the envelope to its validated public ID, independent of directory.
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: id.len() as u32,
        pbData: id.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: both input blobs refer to live read-only bytes for the entire
    // call. No prompt, description, or machine-wide protection is requested.
    let success = unsafe {
        if protect {
            CryptProtectData(
                &input,
                ptr::null(),
                &entropy,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                &entropy,
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if success == 0 {
        // SAFETY: immediately after a failed DPAPI call on this thread.
        let code = unsafe { GetLastError() };
        return Err(match code {
            ERROR_ACCESS_DENIED
            | ERROR_LOGON_FAILURE
            | ERROR_NO_SUCH_LOGON_SESSION
            | ERROR_NOT_LOGGED_ON
            | ERROR_NOT_AUTHENTICATED
            | ERROR_PASSWORD_RESTRICTION => KeyError::Locked,
            ERROR_INVALID_DATA | ERROR_INVALID_PARAMETER if !protect => KeyError::Invalid,
            _ => match code as i32 {
                NTE_BAD_KEYSET | NTE_BAD_KEY_STATE | NTE_PERM | NTE_SILENT_CONTEXT
                | NTE_UI_REQUIRED => KeyError::Locked,
                NTE_BAD_DATA if !protect => KeyError::Invalid,
                _ => KeyError::Unavailable,
            },
        });
    }
    Ok(Output {
        ptr: NonNull::new(output.pbData).ok_or(KeyError::Invalid)?,
        len: output.cbData as usize,
    })
}

fn file_error(error: io::Error) -> KeyError {
    match error.kind() {
        io::ErrorKind::AlreadyExists => KeyError::Exists,
        io::ErrorKind::PermissionDenied => KeyError::Locked,
        io::ErrorKind::UnexpectedEof => KeyError::Invalid,
        _ => KeyError::Unavailable,
    }
}

pub(super) fn create(dir: &Path, id: &str, key: &[u8; 32]) -> Result<(), KeyError> {
    let envelope = dpapi(id, key, true)?;
    if !(1..=MAX_ENVELOPE).contains(&envelope.len) {
        return Err(KeyError::Invalid);
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(dir.join(format!("key-{id}.bin")))
        .map_err(file_error)?;
    file.write_all(envelope.bytes()).map_err(file_error)?;
    file.sync_all().map_err(file_error)
}

pub(super) fn load(dir: &Path, id: &str, _: bool) -> Result<Key, KeyError> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir.join(format!("key-{id}.bin")))
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => KeyError::Missing,
            _ => file_error(e),
        })?;
    let meta = file.metadata().map_err(file_error)?;
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !(1..=MAX_ENVELOPE as u64).contains(&meta.len())
    {
        return Err(KeyError::Invalid);
    }
    let mut envelope = vec![0; meta.len() as usize];
    file.read_exact(&mut envelope).map_err(file_error)?;
    let plain = dpapi(id, &envelope, false)?;
    let mut key = Key::new([0; 32]);
    if plain.len != key.len() {
        return Err(KeyError::Invalid);
    }
    key.copy_from_slice(plain.bytes());
    Ok(key)
}
