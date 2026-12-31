//! OS custody of one random history key. A load never creates or replaces a key.
use std::path::Path;
use zeroize::Zeroizing;

#[cfg(target_os = "macos")]
#[path = "keys/macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "keys/windows.rs"]
mod platform;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub(super) enum KeyError {
    Unavailable,
    Locked,
    Missing,
    Invalid,
    Exists,
}

type Key = Zeroizing<[u8; 32]>;

fn validate(id: &str) -> Result<(), KeyError> {
    if id.len() != 32 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(KeyError::Invalid);
    }
    Ok(())
}

/// Only on explicit enablement, with a fresh ID chosen by the storage worker.
pub(super) fn create(dir: &Path, id: &str, key: &[u8; 32]) -> Result<(), KeyError> {
    validate(id)?;
    platform::create(dir, id, key)
}

pub(super) fn load(dir: &Path, id: &str) -> Result<Key, KeyError> {
    validate(id)?;
    platform::load(dir, id, false)
}

/// Only for the user's explicit retry. Never fall back to this from startup.
pub(super) fn load_interactive(dir: &Path, id: &str) -> Result<Key, KeyError> {
    validate(id)?;
    platform::load(dir, id, true)
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use super::*;

    pub(super) fn create(_: &Path, _: &str, _: &[u8; 32]) -> Result<(), KeyError> {
        Err(KeyError::Unavailable)
    }

    pub(super) fn load(_: &Path, _: &str, _: bool) -> Result<Key, KeyError> {
        Err(KeyError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_history_ids_may_reach_the_os() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(validate(id), Ok(()));
        for invalid in [
            &id[1..],
            &format!("{id}0"),
            &id.to_uppercase(),
            &format!("/{}", &id[1..]),
        ] {
            assert_eq!(validate(invalid), Err(KeyError::Invalid));
        }
    }
}
