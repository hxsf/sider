//! The ad hoc build has no provisioned keychain access group. Use a local
//! generic password and let the user's file keychain enforce its normal ACL.
use super::{Key, KeyError, Path};
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::*;
use std::ptr::{self, NonNull};
use std::sync::Mutex;

const SERVICE: &str = "org.cliploom.desktop.history.v1";

#[allow(non_upper_case_globals, reason = "Apple OSStatus constants")]
fn check(status: i32) -> Result<(), KeyError> {
    match status {
        0 => Ok(()),
        errSecDuplicateItem => Err(KeyError::Exists),
        errSecItemNotFound => Err(KeyError::Missing),
        errSecInteractionNotAllowed
        | errSecInteractionRequired
        | errSecAuthFailed
        | errSecUserCanceled
        | errSecNoAccessForItem
        | errSecDataNotAvailable => Err(KeyError::Locked),
        errSecDecode | errSecInvalidData => Err(KeyError::Invalid),
        _ => Err(KeyError::Unavailable),
    }
}

fn query(id: &str, add: Option<&CFData>) -> CFRetained<CFDictionary<CFString, CFType>> {
    let service = CFString::from_static_str(SERVICE);
    let account = CFString::from_str(id);
    // SAFETY: Security.framework exports immutable, process-lifetime CFString
    // constants. The dictionary retains all of its keys and values.
    unsafe {
        let (field, value): (&CFString, &CFType) = match add {
            Some(data) => (kSecValueData, data),
            None => (kSecReturnData, CFBoolean::new(true)),
        };
        CFDictionary::<CFString, CFType>::from_slices(
            &[
                kSecClass,
                kSecAttrService,
                kSecAttrAccount,
                kSecUseDataProtectionKeychain,
                kSecAttrSynchronizable,
                field,
            ],
            &[
                kSecClassGenericPassword,
                &service,
                &account,
                CFBoolean::new(false),
                CFBoolean::new(false),
                value,
            ],
        )
    }
}

// The file-keychain interaction switch is process-wide. Serialize every
// Cliploom keychain operation. Suppress UI only across a silent lookup,
// never enable UI over an existing restriction or change an item's ACL.
static KEYCHAIN: Mutex<()> = Mutex::new(());
struct RestoreInteraction(bool);

#[allow(deprecated, reason = "the file keychain has no per-query UI switch")]
impl RestoreInteraction {
    fn silent() -> Result<Self, KeyError> {
        let mut allowed = 0;
        // SAFETY: the out parameter is valid until the synchronous call returns.
        check(unsafe { SecKeychain::user_interaction_allowed(NonNull::from(&mut allowed)) })?;
        if allowed != 0 {
            // SAFETY: KEYCHAIN serializes changes to the process preference.
            check(unsafe { SecKeychain::set_user_interaction_allowed(false) })?;
        }
        Ok(Self(allowed != 0))
    }

    fn restore(&mut self) -> Result<(), KeyError> {
        if self.0 {
            // SAFETY: still under KEYCHAIN, restoring exactly the observed value.
            check(unsafe { SecKeychain::set_user_interaction_allowed(true) })?;
            self.0 = false;
        }
        Ok(())
    }
}

impl Drop for RestoreInteraction {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

pub(super) fn create(_: &Path, id: &str, key: &[u8; 32]) -> Result<(), KeyError> {
    let attributes = query(id, Some(&CFData::from_bytes(key)));
    let _lock = KEYCHAIN.try_lock().map_err(|_| KeyError::Unavailable)?;
    // SAFETY: a generic-password attribute dictionary and no requested result.
    // Add is create-only. A duplicate is never followed by update or deletion.
    check(unsafe { SecItemAdd(attributes.as_opaque(), ptr::null_mut()) })
}

pub(super) fn load(_: &Path, id: &str, interactive: bool) -> Result<Key, KeyError> {
    let attributes = query(id, None);
    let data = {
        let _lock = KEYCHAIN.try_lock().map_err(|_| KeyError::Unavailable)?;
        let mut guard = if interactive {
            None
        } else {
            Some(RestoreInteraction::silent()?)
        };
        let mut result = ptr::null();
        // SAFETY: this query returns a single retained CF object on success.
        let status = unsafe { SecItemCopyMatching(attributes.as_opaque(), &mut result) };
        // SAFETY: adopt the Copy reference once, including on an early return.
        let data =
            NonNull::new(result.cast_mut()).map(|item| unsafe { CFRetained::from_raw(item) });
        if let Some(guard) = &mut guard {
            guard.restore()?;
        }
        check(status)?;
        data.ok_or(KeyError::Invalid)?
            .downcast::<CFData>()
            .map_err(|_| KeyError::Invalid)?
    };
    let mut key = Key::new([0; 32]);
    if data.len() != key.len() {
        return Err(KeyError::Invalid);
    }
    // SAFETY: we have a retained, immutable result for this immediate copy.
    key.copy_from_slice(unsafe { data.as_bytes_unchecked() });
    Ok(key)
}
