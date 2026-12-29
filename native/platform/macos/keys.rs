//! Carbon's two scoped registrations are delivered through AppKit's existing
//! event loop. Never monitor arbitrary keys or register the system paste chord.
use super::*;
use std::ffi::c_void;
use std::ptr::{NonNull, null_mut};

type Ref = *mut c_void;
type Handler = unsafe extern "C" fn(Ref, Ref, Ref) -> i32;

#[repr(C)]
struct Spec {
    class: u32,
    kind: u32,
}
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> Ref;
    fn InstallEventHandler(
        target: Ref,
        callback: Handler,
        n: u32,
        specs: *const Spec,
        user: Ref,
        handler: *mut Ref,
    ) -> i32;
    fn RemoveEventHandler(handler: Ref) -> i32;
    fn GetEventKind(event: Ref) -> u32;
    fn GetEventParameter(
        event: Ref,
        name: u32,
        ty: u32,
        actual: *mut u32,
        size: usize,
        written: *mut usize,
        data: Ref,
    ) -> i32;
    fn RegisterEventHotKey(
        code: u32,
        mods: u32,
        id: HotKeyId,
        target: Ref,
        options: u32,
        key: *mut Ref,
    ) -> i32;
    fn UnregisterEventHotKey(key: Ref) -> i32;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceFlagsState(state: i32) -> u64;
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
}

const SIGNATURE: u32 = u32::from_be_bytes(*b"CLom");
const KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
const PRESSED: u32 = 5;
const RELEASED: u32 = 6;
const NOT_HANDLED: i32 = -9874;
const CONTROL_OPTION: u32 = (1 << 12) | (1 << 11);
const EXCLUSIVE: u32 = 1;

pub(super) fn code(key: Key) -> u16 {
    match key {
        Key::V => 9,
        Key::B => 11,
        Key::K => 40,
        Key::J => 38,
        Key::H => 4,
        Key::Y => 16,
    }
}

// SAFETY: only installed on Carbon's main application event target. No Rust
// pointer is passed across the callback boundary or borrowed from user data.
unsafe extern "C" fn handler(_: Ref, event: Ref, _: Ref) -> i32 {
    let mut id = HotKeyId::default();
    // SAFETY: both events carry a typeEventHotKeyID direct object. The buffer
    // is a complete EventHotKeyID and the optional outputs can be null.
    let status = unsafe {
        GetEventParameter(
            event,
            u32::from_be_bytes(*b"----"),
            u32::from_be_bytes(*b"hkid"),
            null_mut(),
            size_of::<HotKeyId>(),
            null_mut(),
            (&raw mut id).cast(),
        )
    };
    if status != 0 || id.signature != SIGNATURE {
        return NOT_HANDLED;
    }
    // SAFETY: the Carbon event remains live until the handler returns.
    let pressed = unsafe { GetEventKind(event) } == PRESSED;
    with_state(|state| {
        if let Some(binding) = state.keys.edge(id.id, pressed) {
            state.hotkey(binding);
        }
    });
    0
}

#[derive(Clone, Copy)]
struct Slot {
    key: Key,
    id: u32,
    handle: NonNull<c_void>,
    down: bool,
}

pub(super) struct Keys {
    handler: Option<NonNull<c_void>>,
    slots: [Cell<Option<Slot>>; 2],
    next: Cell<u32>,
}

impl Keys {
    pub(super) fn install() -> Self {
        let specs = [
            Spec {
                class: KEYBOARD,
                kind: PRESSED,
            },
            Spec {
                class: KEYBOARD,
                kind: RELEASED,
            },
        ];
        let mut h = null_mut();
        // SAFETY: AppKit is running on the calling thread. Carbon copies specs.
        let result = unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                handler,
                2,
                specs.as_ptr(),
                null_mut(),
                &mut h,
            )
        };
        let handler = if result == 0 { NonNull::new(h) } else { None };
        Self {
            handler,
            slots: Default::default(),
            next: Cell::new(1),
        }
    }

    pub(super) fn bind(&self, binding: Binding, key: Option<Key>) -> Result<(), Fault> {
        let index = usize::from(binding == Binding::Direct);
        let slot = &self.slots[index];
        let old = slot.get();
        if old.map(|s| s.key) == key {
            return Ok(());
        }
        if key.is_some() && old.is_some_and(|k| k.down) {
            return Err(Fault::Busy);
        }
        if self.handler.is_none() {
            return Err(Fault::Unavailable);
        }
        let next = if let Some(key) = key {
            if self.slots[1 - index].get().is_some_and(|s| s.key == key) {
                return Err(Fault::Conflict);
            }
            let id = self.next.get();
            self.next.set(id.checked_add(1).ok_or(Fault::Unavailable)?);
            let mut raw = null_mut();
            // SAFETY: registration and removal both run on the owning thread.
            let result = unsafe {
                RegisterEventHotKey(
                    code(key).into(),
                    CONTROL_OPTION,
                    HotKeyId {
                        signature: SIGNATURE,
                        id,
                    },
                    GetApplicationEventTarget(),
                    EXCLUSIVE,
                    &mut raw,
                )
            };
            if result != 0 {
                return Err(Fault::Conflict);
            }
            let handle = NonNull::new(raw).ok_or(Fault::Unavailable)?;
            Some(Slot {
                key,
                id,
                handle,
                down: false,
            })
        } else {
            None
        };

        // Replace only after success. An old queued event has a different ID.
        if let Some(s) = old {
            // SAFETY: these handles came from successful registrations above.
            unsafe {
                if UnregisterEventHotKey(s.handle.as_ptr()) != 0 {
                    if let Some(n) = next {
                        UnregisterEventHotKey(n.handle.as_ptr());
                    }
                    return Err(Fault::Unavailable);
                }
            }
        }
        slot.set(next);
        Ok(())
    }

    fn edge(&self, id: u32, pressed: bool) -> Option<Binding> {
        for (index, cell) in self.slots.iter().enumerate() {
            if let Some(mut slot) = cell.get().filter(|s| s.id == id) {
                if slot.down == pressed {
                    return None;
                }
                slot.down = pressed;
                cell.set(Some(slot));
                return pressed.then_some(if index == 0 {
                    Binding::Panel
                } else {
                    Binding::Direct
                });
            }
        }
        None
    }

    pub(super) fn resume(&self) {
        // Carbon can omit a release while the session is inactive. Do not
        // clear a held key merely because the screen was just unlocked.
        for slot in &self.slots {
            if let Some(mut s) = slot.get()
                && s.down
                // SAFETY: instantaneous state of a registered trigger only.
                && !unsafe { CGEventSourceKeyState(0, code(s.key)) }
            {
                s.down = false;
                slot.set(Some(s));
            }
        }
    }

    pub(super) fn released(&self) -> bool {
        self.probe().released()
    }

    pub(super) fn probe(&self) -> Probe {
        Probe(
            self.slots
                .each_ref()
                .map(|s| s.get().map(|key| (code(key.key), key.down))),
        )
    }
}

// No Carbon handles or UI state leave the main thread. A queued worker must
// also reject a fresh keypress after the main loop already observed release.
pub(super) struct Probe([Option<(u16, bool)>; 2]);

impl Probe {
    pub(super) fn released(&self) -> bool {
        // kCGEventSourceStateCombinedSessionState. Never read typed text.
        // SAFETY: these functions read fixed-position binary key states only.
        unsafe {
            self.check(CGEventSourceFlagsState(0), |key| {
                CGEventSourceKeyState(0, key)
            })
        }
    }

    fn check(&self, flags: u64, held: impl Fn(u16) -> bool) -> bool {
        const MODS: u64 = (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20) | (1 << 23);
        // CPUI also accepts Space on focused buttons. Returning the focus
        // while it repeats would insert spaces into the receiving editor.
        const CONFIRM: [u16; 3] = [36, 76, 49]; // Return, keypad Enter, Space
        flags & MODS == 0
            && CONFIRM.into_iter().all(|key| !held(key))
            && !held(code(Key::V))
            && self
                .0
                .iter()
                .flatten()
                .all(|&(key, down)| !down && !held(key))
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        // SAFETY: each registration and handler is owned by this instance.
        unsafe {
            for s in self.slots.iter().filter_map(Cell::take) {
                UnregisterEventHotKey(s.handle.as_ptr());
            }
            if let Some(h) = self.handler.take() {
                RemoveEventHandler(h.as_ptr());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_physical_confirm_keys_and_registered_triggers_must_be_up() {
        let keys = Probe([Some((code(Key::K), false)), Some((code(Key::J), false))]);
        assert!(keys.check(0, |_| false));
        for pressed in [36, 49, 76, code(Key::V), code(Key::K), code(Key::J)] {
            assert!(!keys.check(0, |key| pressed == key));
        }
        for bit in [17, 18, 19, 20, 23] {
            assert!(!keys.check(1 << bit, |_| false));
        }
        let awaiting_carbon = Probe([Some((code(Key::K), true)), None]);
        assert!(!awaiting_carbon.check(0, |_| false));
    }
}
