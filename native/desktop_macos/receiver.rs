//! Synchronous, in-process insertion into two unattached AppKit editors.
//! One observed character-edit batch is evidence for this specific read.
//! It cannot prove keyboard delivery, cross-app focus, or later changes.
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{
    NSTextStorage, NSTextStorageDidProcessEditingNotification, NSTextStorageEditActions, NSTextView,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSObject, NSPoint, NSRange, NSRect, NSSize, NSString,
    ns_string,
};
use std::cell::Cell;

struct Edits {
    storage: Retained<NSTextStorage>,
    characters: Cell<usize>,
}

define_class!(
    // SAFETY: NSObject allows subclassing. The only observed text storage
    // belongs to our own main-thread view and is edited synchronously below.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "CliploomM0ReceiverEdits"]
    #[ivars = Edits]
    struct Observer;

    impl Observer {
        #[unsafe(method(cliploomEdited:))]
        fn edited(&self, _: &NSNotification) {
            let edits = self.ivars();
            if edits.storage.editedMask().contains(NSTextStorageEditActions::EditedCharacters) {
                edits.characters.set(edits.characters.get().saturating_add(1));
            }
        }
    }
);

struct Watch(Retained<Observer>);

impl Watch {
    fn new(mtm: MainThreadMarker, view: &NSTextView) -> Result<Self, &'static str> {
        // SAFETY: initWithFrame: created the view's own text system. Keep
        // both the view and its storage alive for the entire observation.
        let storage = unsafe { view.textStorage() }.ok_or("missing test text storage")?;
        let this = Observer::alloc(mtm).set_ivars(Edits {
            storage,
            characters: Cell::new(0),
        });
        // SAFETY: NSObject init, then register our one-argument selector
        // only for this exact storage. Drop removes it on every return path.
        unsafe {
            let observer: Retained<Observer> = msg_send![super(this), init];
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &observer,
                sel!(cliploomEdited:),
                Some(NSTextStorageDidProcessEditingNotification),
                Some(&observer.ivars().storage),
            );
            Ok(Self(observer))
        }
    }

    fn count(&self) -> usize {
        self.0.ivars().characters.get()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: this observer was created for exactly one registration.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(&self.0) }
    }
}

fn editor(mtm: MainThreadMarker, text: &NSString) -> Retained<NSTextView> {
    let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(480., 96.));
    let view = NSTextView::initWithFrame(NSTextView::alloc(mtm), frame);
    view.setRichText(false);
    view.setEditable(true);
    view.setAllowsUndo(false);
    view.setString(text);
    view
}

pub(super) fn verify(
    mtm: MainThreadMarker,
    guard: &crate::board::Private,
    expected: &str,
) -> Result<(), &'static str> {
    if expected != crate::FIRST || expected.is_empty() || expected == crate::SECOND {
        return Err("invalid synthetic receiver sample");
    }
    // Private::new issues a unique board and rejects all system names.
    // No name, external window or responder can be supplied to this probe.
    let board = guard.pasteboard();
    let generation = board.changeCount();
    let plain = ns_string!("public.utf8-plain-text");
    let items = board.pasteboardItems().ok_or("missing private item")?;
    if generation < 0 || items.len() != 1 || !items.objectAtIndex(0).types().containsObject(plain) {
        return Err("expected one private UTF-8 item");
    }
    let second = NSString::from_str(crate::SECOND);
    let sentinel = ns_string!("Cliploom M0 · other editor");
    let target = editor(mtm, &second);
    let other = editor(mtm, sentinel);
    // AppKit ranges are measured in UTF-16 code units.
    let range = NSRange::new(0, second.length());
    target.setSelectedRange(range);
    if target.selectedRange() != range || target.string() != second || *other.string() != *sentinel
    {
        return Err("receiver setup failed");
    }
    let edits = Watch::new(mtm, &target)?;
    let side = Watch::new(mtm, &other)?;
    if board.changeCount() != generation {
        return Err("private board changed before insertion");
    }
    if !target.readSelectionFromPasteboard_type(board, plain) {
        return Err("receiver refused private plain text");
    }
    if board.changeCount() != generation {
        return Err("private board changed during insertion");
    }
    if side.count() != 0 || *other.string() != *sentinel {
        return Err("other test editor changed");
    }
    if target.string().to_string() != expected {
        return Err("receiver text mismatch");
    }
    match edits.count() {
        1 => Ok(()),
        0 => Err("receiver change was not observed"),
        _ => Err("multiple receiver character edits"),
    }
}
