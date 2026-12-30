//! Test-only capability. Neither the caller nor the environment can supply
//! a pasteboard name. Only the issued name crosses worker boundaries.
use super::*;
use objc2_app_kit::{
    NSPasteboardNameDrag, NSPasteboardNameFind, NSPasteboardNameFont, NSPasteboardNameGeneral,
    NSPasteboardNameRuler,
};

fn reserved() -> [&'static NSString; 5] {
    // SAFETY: constant AppKit names. Reading them opens no pasteboard.
    unsafe {
        [
            NSPasteboardNameGeneral,
            NSPasteboardNameDrag,
            NSPasteboardNameFind,
            NSPasteboardNameFont,
            NSPasteboardNameRuler,
        ]
    }
}

fn validate(name: &NSString) -> Result<String, Fault> {
    let value = name.to_string();
    if value.is_empty()
        || value.contains('\0')
        || reserved().contains(&name)
        || *NSString::from_str(&value) != *name
    {
        return Err(Fault::Denied);
    }
    Ok(value)
}

pub(super) struct Name {
    value: String,
    active: AtomicBool,
    // Only the child-process fixture below can construct a borrowed name.
    borrowed: Option<(u64, String)>,
}

impl Name {
    fn lookup(&self) -> Result<Retained<NSPasteboard>, Fault> {
        let name = NSString::from_str(&self.value);
        let board = NSPasteboard::pasteboardWithName(&name);
        if board.name() != name {
            return Err(Fault::Denied);
        }
        Ok(board)
    }

    pub(super) fn open(&self) -> Result<Retained<NSPasteboard>, Fault> {
        if !self.active.load(Ordering::Acquire) {
            return Err(Fault::Denied);
        }
        let board = self.lookup()?;
        if let Some((generation, marker)) = &self.borrowed
            && (count(&board)? != *generation
                || !names(&board)?.contains(marker)
                || count(&board)? != *generation)
        {
            return Err(Fault::Changed);
        }
        Ok(board)
    }
}

impl Drop for Name {
    fn drop(&mut self) {
        if self.borrowed.is_some() {
            return; // The issuing child alone clears and releases its board.
        }
        // The last adapter reference is gone. A finishing worker can no
        // longer race cleanup and recreate the private resource by name.
        autoreleasepool(|_| {
            if let Ok(board) = self.lookup() {
                board.clearContents();
                // SAFETY: release precisely the unique, validated board. The
                // oneway void selector has no generated objc2 binding.
                unsafe {
                    let _: () = objc2::msg_send![&*board, releaseGlobally];
                }
            }
        });
    }
}

pub(crate) struct Private {
    board: Retained<NSPasteboard>,
    adapter: Arc<Board>,
}

impl Private {
    pub(crate) fn new() -> Result<Self, Fault> {
        let board = NSPasteboard::pasteboardWithUniqueName();
        let value = validate(&board.name())?;
        let adapter = Arc::new(Board {
            test_name: Some(Name {
                value,
                active: AtomicBool::new(true),
                borrowed: None,
            }),
            ..Board::default()
        });
        Ok(Self { board, adapter })
    }

    pub(crate) fn pasteboard(&self) -> &NSPasteboard {
        &self.board
    }

    pub(crate) fn adapter(&self) -> Arc<Board> {
        self.adapter.clone()
    }

    pub(crate) fn generation(&self) -> Option<u64> {
        count(&self.board).ok()
    }
}

#[path = "isolated_external.rs"]
#[allow(
    dead_code,
    reason = "the external owner only runs in the standalone main-thread test"
)]
mod isolated_external;

impl Drop for Private {
    fn drop(&mut self) {
        if let Some(name) = &self.adapter.test_name {
            name.active.store(false, Ordering::Release);
        }
    }
}

#[test]
fn invalid_names_are_refused_without_opening_a_pasteboard() {
    autoreleasepool(|_| {
        for name in reserved() {
            assert_eq!(validate(name).err(), Some(Fault::Denied));
        }
        for name in ["", "invalid\0name"] {
            assert_eq!(
                validate(&NSString::from_str(name)).err(),
                Some(Fault::Denied)
            );
        }
        assert!(validate(ns_string!("synthetic-test-name")).is_ok());
    });
}
