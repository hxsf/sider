// Modified for Cliploom. See vendor/cpui/CLIPLOOM.md.
//! Presentation on Apple platforms: the CPU draws into an `IOSurface` shown by a `CALayer`
//! sublayer, without another copy.

#![allow(unsafe_code)] // IOSurface raw pointers and Objective-C messages

use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{MainThreadMarker, msg_send};
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect,
};
use objc2_core_graphics::kCGColorSpaceSRGB;
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfacePurgeabilityState, IOSurfaceRef, kIOSurfaceBytesPerElement,
    kIOSurfaceColorSpace, kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfaceWidth,
};
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityTopLeft};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::draw::canvas::Canvas;
use crate::region::Region;

/// `kCVPixelFormatType_32BGRA`, matching a little-endian `0xAARRGGBB`.
const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

/// The compositor may hold the displayed and the queued surface; the third is drawn.
const NORMAL_SURFACES: usize = 3;

/// The panel may publish several distinct states before Core Animation releases
/// its last frame. Allow one temporary buffer only after exhausting the wait.
/// Bound it by the actual IOSurface allocation, including alignment and scale.
const BURST_BYTES: usize = 16 * 1024 * 1024;

/// Longest wait for a free surface before skipping the frame.
const SURFACE_WAIT: Duration = Duration::from_millis(4);

/// Idle time before surfaces off screen become purgeable: they stop counting as process memory
/// and may be reclaimed. Longer than a frame, shorter than the caret blink.
const PURGEABLE_IDLE: Duration = Duration::from_millis(100);

/// Idle time before the spare becomes purgeable; longer than the caret blink.
const SPARE_IDLE: Duration = Duration::from_secs(2);

struct Surface {
    surface: CFRetained<IOSurfaceRef>,
    /// Pixels per row; alignment may pad beyond the width.
    stride: usize,
    purgeable: bool,
    /// Frame serial last drawn; 0 means never.
    drawn: u64,
}

impl Surface {
    /// `None` if the system cannot allocate it.
    fn new(width: u32, height: u32) -> Option<Self> {
        let values =
            [width as i32, height as i32, 4, PIXEL_FORMAT_BGRA as i32].map(CFNumber::new_i32);
        // SAFETY: constant strings exported by IOSurface.framework, valid for the whole process.
        let keys: [&CFString; 4] = unsafe {
            [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
            ]
        };
        let values: [&CFType; 4] = [&values[0], &values[1], &values[2], &values[3]];
        let properties = CFDictionary::from_slices(&keys, &values);
        // SAFETY: `CFString` keys and `CFNumber` values give width, height, element size and
        // pixel format, as `IOSurfaceCreate` requires. The dictionary outlives the call.
        let surface = unsafe { IOSurfaceRef::new(properties.as_opaque()) }?;
        // Tag as sRGB, or wide-gamut displays oversaturate it.

        // SAFETY: both are framework constant `CFString`s, as `IOSurfaceSetValue` requires.
        unsafe { surface.set_value(kIOSurfaceColorSpace, kCGColorSpaceSRGB) };
        let stride = surface.bytes_per_row() / 4;
        Some(Self {
            surface,
            stride,
            purgeable: false,
            drawn: 0,
        })
    }

    /// Returns whether the content was lost when becoming non-purgeable.
    fn set_purgeable(&mut self, purgeable: bool) -> bool {
        if self.purgeable == purgeable {
            return false;
        }
        let state = if purgeable {
            IOSurfacePurgeabilityState::PurgeableVolatile
        } else {
            IOSurfacePurgeabilityState::PurgeableNonVolatile
        };
        let mut old = 0u32;
        // SAFETY: the surface is valid, and `old` points to a `u32` used only during the call.
        unsafe { self.surface.set_purgeable(state.0, &mut old) };
        self.purgeable = purgeable;
        !purgeable && old == IOSurfacePurgeabilityState::PurgeableEmpty.0
    }

    fn in_use(&self) -> bool {
        self.surface.is_in_use()
    }
}

pub(crate) struct Presenter {
    layer: Retained<CALayer>,
    /// Cleared on resize. Idle ones are kept, purgeable, to avoid recreating them.
    surfaces: Vec<Surface>,
    /// Where the search starts next.
    next: usize,
    width: u32,
    height: u32,
    /// The displayed surface, purgeable only while invisible.
    shown: Option<usize>,
    /// Only an explicit private-panel hide can arm one cold-pool restart.
    #[cfg(target_os = "macos")]
    detached: bool,
    /// The previously displayed surface, preferred next.
    spare: Option<usize>,
    /// Start of the idle period (last draw, or a postponed marking); `None` if nothing is pending.
    idle_since: Option<Instant>,
    /// Frames drawn, for buffer ages.
    serial: u64,
    /// Surfaces whose content the system reclaimed, since [`Self::take_reclaimed`].
    reclaimed: u32,
}

impl Presenter {
    /// Adds a dedicated sublayer to the window's view.
    ///
    /// # Errors
    ///
    /// Fails off the main thread, for a handle other than `AppKit` or `UIKit`, or without a view
    /// layer.
    pub(crate) fn new(window: &Window) -> Result<Self, String> {
        MainThreadMarker::new().ok_or("must be created on the main thread")?;

        let root: Retained<CALayer> =
            match window.window_handle().map_err(|e| e.to_string())?.as_raw() {
                // SAFETY: `ns_view` is a valid `NSView` of a live window on the main thread, and
                // the `setWantsLayer:` and `layer` signatures match AppKit.
                RawWindowHandle::AppKit(handle) => unsafe {
                    let view: &AnyObject = handle.ns_view.cast().as_ref();
                    let _: () = msg_send![view, setWantsLayer: Bool::YES];
                    let layer: Option<Retained<CALayer>> = msg_send![view, layer];
                    layer.ok_or("the view has no layer")?
                },
                // SAFETY: `ui_view` is a live `UIView` on the main thread; it always has a `layer`.
                RawWindowHandle::UiKit(handle) => unsafe {
                    let view: &AnyObject = handle.ui_view.cast().as_ref();
                    let layer: Option<Retained<CALayer>> = msg_send![view, layer];
                    layer.ok_or("the view has no layer")?
                },
                _ => return Err("an AppKit or UIKit window handle is required".into()),
            };

        let layer = CALayer::new();
        layer.setAnchorPoint(CGPoint::new(0.0, 0.0));
        // macOS layers have a bottom-left origin: flip it.
        layer.setGeometryFlipped(cfg!(target_os = "macos"));
        // SAFETY: a constant exported by QuartzCore.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        layer.setOpaque(true);
        root.addSublayer(&layer);

        let mut presenter = Self {
            layer,
            surfaces: Vec::new(),
            next: 0,
            width: 0,
            height: 0,
            shown: None,
            #[cfg(target_os = "macos")]
            detached: false,
            idle_since: None,
            spare: None,
            serial: 0,
            reclaimed: 0,
        };
        let size = super::surface_size(window);
        presenter.resize(size.width, size.height, window.scale_factor());
        Ok(presenter)
    }

    /// Matches the sublayer to the root; a new size discards the surfaces.
    pub(crate) fn resize(&mut self, width: u32, height: u32, scale: f64) {
        // Disable implicit animations.
        CATransaction::begin();
        CATransaction::setDisableActions(true);

        if let Some(root) = self.layer.superlayer() {
            self.layer.setFrame(CGRect {
                origin: CGPoint::new(0.0, 0.0),
                size: root.bounds().size,
            });
        }

        self.layer.setContentsScale(scale);
        CATransaction::commit();

        let size = (width.max(1), height.max(1));

        if size != (self.width, self.height) {
            (self.width, self.height) = size;
            self.surfaces.clear();
            self.next = 0;
            (self.shown, self.spare) = (None, None);
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Draws a free surface with `paint` and shows it.
    ///
    /// The second argument of `paint` is the buffer's age, `None` if unknown; what it returns is
    /// unused here. Returns `false`
    /// without calling `paint` when no surface can be had (all busy, or allocation or locking
    /// fails). Retry at the next refresh.
    ///
    /// # Panics
    ///
    /// Panics if the `IOSurface` base address is not aligned for `u32`, which should not happen.
    pub(crate) fn frame(
        &mut self,
        paint: impl FnOnce(Canvas<'_>, Option<u32>) -> Option<Region>,
    ) -> bool {
        let Some(index) = self.acquire() else {
            return false;
        };
        let lost = self.surfaces[index].set_purgeable(false);
        self.reclaimed += u32::from(lost);
        let drawn = self.surfaces[index].drawn;
        let age = (!lost && drawn != 0).then(|| (self.serial + 1 - drawn) as u32);
        let surface = &self.surfaces[index];
        // SAFETY: the surface is valid and `seed` may be null. Until unlocked below, only the
        // canvas given to `paint` writes it.
        let locked =
            unsafe { surface.surface.lock(IOSurfaceLockOptions::empty(), std::ptr::null_mut()) };
        /// From `<mach/kern_return.h>`.
        const KERN_SUCCESS: i32 = 0;
        // The base address is unusable: drop this surface and skip the frame.
        if locked != KERN_SUCCESS {
            self.discard(index);
            return false;
        }

        let len = surface.stride * self.height as usize;
        let base = surface.surface.base_address().as_ptr().cast::<u32>();
        assert!(
            base.is_aligned(),
            "the IOSurface base address is not aligned for `u32`"
        );
        // SAFETY: the surface is locked, so the base is valid, and aligned as asserted. `len` comes
        // from its row bytes and height, within the mapping. `paint` accepts any lifetime, so it
        // cannot keep the slice past the unlock.
        let px = unsafe { std::slice::from_raw_parts_mut(base, len) };
        let _ = paint(
            Canvas::new(
                px,
                self.width as usize,
                self.height as usize,
                surface.stride,
            ),
            age,
        );

        let surface = &surface.surface;
        // SAFETY: locked above, not yet unlocked; `seed` may be null.
        unsafe { surface.unlock(IOSurfaceLockOptions::empty(), std::ptr::null_mut()) };

        CATransaction::begin();
        CATransaction::setDisableActions(true);
        // Setting the same `contents` object does not refresh, so clear it first.
        // SAFETY: `IOSurfaceRef` is toll-free bridged to `IOSurface`, which `CALayer` accepts, and
        // `surface` is alive here.
        unsafe {
            let contents: &AnyObject = &*CFRetained::as_ptr(surface).as_ptr().cast::<AnyObject>();
            self.layer.setContents(None);
            self.layer.setContents(Some(contents));
        }
        CATransaction::commit();
        self.serial += 1;
        self.surfaces[index].drawn = self.serial;
        self.spare = self.shown.filter(|&k| k != index);
        self.shown = Some(index);
        self.idle_since = Some(Instant::now());
        true
    }

    /// Called only once AppKit has ordered out this isolated window. Do
    /// not detach a covered window which might be revealed without a draw.
    #[cfg(target_os = "macos")]
    pub(crate) fn detach_hidden_panel(&mut self) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        // SAFETY: nil is valid for layer contents. No compositor-owned
        // surface is mapped, unlocked or forced out of use here.
        unsafe { self.layer.setContents(None) };
        CATransaction::commit();
        (self.shown, self.spare) = (None, None);
        self.detached = true;
        // Give Core Animation one idle interval to retire outstanding
        // frames. An immediate reopen still reuses the ordinary pool.
        self.idle_since = (!self.surfaces.is_empty()).then(Instant::now);
    }

    /// Picks a surface, creating or waiting for one; `None` if none can be had.
    fn acquire(&mut self) -> Option<usize> {
        // WindowServer may keep every old surface busy until the next
        // orderFront. That in turn requires a successfully drawn first
        // frame. Retire the detached pool once, only when fully blocked.
        // As on resize, Core Animation keeps its own references alive.
        #[cfg(target_os = "macos")]
        if std::mem::take(&mut self.detached)
            && self.surfaces.len() >= NORMAL_SURFACES
            && self.surfaces.iter().all(Surface::in_use)
        {
            self.surfaces.clear();
            self.next = 0;
            self.idle_since = None;
        }
        if self.surfaces.iter().all(Surface::in_use) {
            if self.surfaces.len() < NORMAL_SURFACES {
                // If allocation fails, wait for an existing surface.
                match Surface::new(self.width, self.height) {
                    Some(surface) => self.surfaces.push(surface),
                    None if self.surfaces.is_empty() => return None,
                    None => self.wait_for_free(),
                }
            } else {
                self.wait_for_free();
                if cfg!(target_os = "macos")
                    && self.surfaces.len() == NORMAL_SURFACES
                    && !self.layer.isOpaque()
                    && self.surfaces[0].surface.alloc_size() <= BURST_BYTES
                    && self.surfaces.iter().all(Surface::in_use)
                    && let Some(extra) = Surface::new(self.width, self.height)
                    && extra.surface.alloc_size() <= BURST_BYTES
                {
                    self.surfaces.push(extra);
                }
            }
        }

        let count = self.surfaces.len();
        let spare = self.spare.filter(|&k| k < count && !self.surfaces[k].in_use());
        let mut others = (0..count).map(|k| (self.next + k) % count);
        let index = spare.or_else(|| others.find(|&k| !self.surfaces[k].in_use()))?;
        self.next = (index + 1) % count;
        Some(index)
    }

    fn discard(&mut self, index: usize) {
        self.surfaces.remove(index);
        let after = |at: Option<usize>| match at {
            Some(k) if k == index => None,
            Some(k) if k > index => Some(k - 1),
            at => at,
        };
        (self.shown, self.spare) = (after(self.shown), after(self.spare));
        self.next = 0;
    }

    fn wait_for_free(&self) {
        let deadline = Instant::now() + SURFACE_WAIT;
        while self.surfaces.iter().all(Surface::in_use) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    /// Going to the background marks idle surfaces purgeable at once.
    pub(crate) fn set_foreground(&mut self, foreground: bool) {
        #[cfg(target_os = "macos")]
        if self.detached {
            return;
        }
        if !foreground {
            self.idle_since = None;
            self.make_idle_purgeable();
        }
    }

    /// While invisible, the displayed surface is purgeable too; redraw once visible. Returns
    /// whether its content was lost.
    pub(crate) fn set_occluded(&mut self, occluded: bool) -> bool {
        // A late orderOut or deactivation notification must not restart or
        // bypass the single detached cleanup deadline.
        #[cfg(target_os = "macos")]
        if self.detached {
            return false;
        }
        if occluded {
            self.idle_since = None;
            self.make_idle_purgeable();
        }
        let shown = self.shown.and_then(|k| self.surfaces.get_mut(k));
        shown.is_some_and(|surface| surface.set_purgeable(occluded))
    }

    /// Returns and resets the count of surfaces whose content the system reclaimed.
    pub(crate) fn take_reclaimed(&mut self) -> u32 {
        std::mem::take(&mut self.reclaimed)
    }

    /// Shows the alpha of the frames, which are premultiplied, or covers what is behind the
    /// layer; returns `transparent`. The window shows through only if it is not opaque either.
    pub(crate) fn set_transparent(&mut self, transparent: bool) -> bool {
        self.layer.setOpaque(!transparent);
        transparent
    }

    /// Nothing to do: the layer keeps showing its surface whatever the window's state.
    pub(crate) fn restore(&mut self) {}

    /// Whether the last frame is still shown, so an unchanged one can be skipped.
    pub(crate) fn retains(&self) -> bool {
        self.shown.is_some()
    }

    /// When to mark idle surfaces purgeable; `None` once all are.
    ///
    /// Drawing may stop, so schedule a call to [`Self::make_idle_purgeable`] then.
    pub(crate) fn purgeable_at(&self) -> Option<Instant> {
        #[cfg(target_os = "macos")]
        if self.detached {
            return self.idle_since.map(|start| start + PURGEABLE_IDLE);
        }
        let pending = |k: usize| Some(k) != self.shown && !self.surfaces[k].purgeable;
        let spare = self.spare.filter(|&k| k < self.surfaces.len() && pending(k));
        let others = (0..self.surfaces.len()).any(|k| Some(k) != spare && pending(k));
        let wait = match (others, spare) {
            _ if self.surfaces.len() > NORMAL_SURFACES => PURGEABLE_IDLE,
            (true, _) => PURGEABLE_IDLE,
            (false, Some(_)) => SPARE_IDLE,
            (false, None) => return None,
        };
        Some(self.idle_since.map_or_else(Instant::now, |t| t + wait))
    }

    /// Marks idle surfaces purgeable: the spare after [`SPARE_IDLE`], others after
    /// [`PURGEABLE_IDLE`], all at once without an idle start. Busy ones are retried.
    pub(crate) fn make_idle_purgeable(&mut self) {
        let now = Instant::now();
        let idle = self.idle_since.map(|t| now.duration_since(t));
        if idle.is_some_and(|idle| idle < PURGEABLE_IDLE) {
            return;
        }
        #[cfg(target_os = "macos")]
        if self.detached {
            // No presented frame or spare is live after orderOut. As on
            // resize, drop our references to any surfaces still retained by
            // the compositor. Never relock them or keep polling a hidden
            // window. Reuse up to three free, purgeable slots on next show.
            self.surfaces.retain(|surface| !surface.in_use());
            self.surfaces.truncate(NORMAL_SURFACES);
            for surface in &mut self.surfaces {
                surface.set_purgeable(true);
            }
            self.next = 0;
            self.idle_since = None;
            return;
        }
        if self.surfaces.len() > NORMAL_SURFACES {
            // The extra slot may be on screen. Retire an older free surface,
            // preserving the age of the displayed buffer and its spare.
            let free = self.surfaces.iter().enumerate()
                .filter(|(i, s)| Some(*i) != self.shown && !s.in_use())
                .min_by_key(|(i, s)| (Some(*i) == self.spare, s.drawn))
                .map(|(i, _)| i);
            if let Some(i) = free {
                self.discard(i);
            } else {
                self.idle_since = Some(now);
                return;
            }
        }
        let (mut retry, mut kept) = (false, false);
        for (k, surface) in self.surfaces.iter_mut().enumerate() {
            if Some(k) == self.shown || surface.purgeable {
                continue;
            }
            if Some(k) == self.spare && idle.is_some_and(|idle| idle < SPARE_IDLE) {
                kept = true;
            } else if surface.in_use() {
                retry = true;
            } else {
                surface.set_purgeable(true);
            }
        }
        if retry {
            self.idle_since = Some(now);
        } else if !kept {
            self.idle_since = None;
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod burst {
    use super::*;

    // Real, private IOSurfaces. No window, screen capture or event loop.
    struct Busy(CFRetained<IOSurfaceRef>);

    impl Busy {
        fn new(surface: &Surface) -> Self {
            let handle = surface.surface.clone();
            handle.increment_use_count();
            Self(handle)
        }
    }

    impl Drop for Busy {
        fn drop(&mut self) {
            self.0.decrement_use_count();
        }
    }

    fn pool(size: u32) -> Presenter {
        let layer = CALayer::new();
        layer.setOpaque(false);
        Presenter {
            layer,
            surfaces: Vec::new(),
            next: 0,
            width: size,
            height: size,
            shown: None,
            #[cfg(target_os = "macos")]
            detached: false,
            spare: None,
            idle_since: None,
            serial: 0,
            reclaimed: 0,
        }
    }

    fn occupy(p: &mut Presenter, slots: usize) -> Vec<Busy> {
        (0..slots)
            .map(|i| {
                assert_eq!(p.acquire(), Some(i));
                let held = Busy::new(&p.surfaces[i]);
                assert!(p.surfaces[i].in_use());
                p.surfaces[i].drawn = i as u64 + 1;
                p.serial += 1;
                held
            })
            .collect()
    }

    #[test]
    fn busy_pool_is_bounded_and_retires_an_old_slot_while_showing_the_extra_surface() {
        let mut p = pool(64);
        let mut active = occupy(&mut p, 4);
        p.shown = Some(3);
        p.spare = Some(2);
        assert_eq!(p.acquire(), None);
        assert_eq!(p.surfaces.len(), 4);
        let t = Instant::now();
        p.make_idle_purgeable();
        assert!(p.purgeable_at().unwrap() >= t + PURGEABLE_IDLE);
        drop(active.remove(0));
        p.idle_since = Some(t - PURGEABLE_IDLE);
        p.make_idle_purgeable();
        assert_eq!(p.surfaces.len(), 3);
        assert_eq!((p.shown, p.spare, p.next), (Some(2), Some(1), 0));
        assert_eq!((p.surfaces[2].drawn, p.surfaces[1].drawn, p.serial), (4, 3, 4));
        drop(active);
        p.set_foreground(false);
        assert!(p.purgeable_at().is_none());
    }

    #[test]
    fn idle_reclamation_can_release_the_spare_without_losing_the_displayed_frame() {
        let mut p = pool(64);
        let mut active = occupy(&mut p, 4);
        p.shown = Some(3);
        p.spare = Some(2);
        drop(active.remove(2));
        p.make_idle_purgeable();
        assert_eq!((p.surfaces.len(), p.shown, p.spare), (3, Some(2), None));
        assert_eq!(p.surfaces[2].drawn, 4);
    }

    #[test]
    fn an_ordered_out_panel_can_draw_again_even_when_the_old_pool_stays_busy() {
        let mut p = pool(64);
        let held = occupy(&mut p, 4);
        p.shown = Some(3);
        p.spare = Some(2);
        p.set_occluded(true);
        p.set_occluded(false);
        assert_eq!(p.acquire(), None, "coverage alone must not retire the pool");
        p.detach_hidden_panel();
        assert!(!p.retains());
        assert_eq!(p.acquire(), Some(0));
        assert_eq!(p.surfaces.len(), 1);
        assert!(held.iter().all(|h| h.0.is_in_use()));
        assert!(!p.surfaces[0].in_use() && !p.detached);
        let next = occupy(&mut p, 4);
        assert_eq!(p.acquire(), None, "no unbounded replacement on retries");
        drop(next);
    }

    #[test]
    fn a_free_slot_survives_panel_hide_even_with_the_other_slots_in_use() {
        let mut p = pool(64);
        let mut held = occupy(&mut p, 3);
        p.shown = Some(2);
        p.detach_hidden_panel();
        drop(held.remove(1));
        assert_eq!(p.acquire(), Some(1));
        assert_eq!(p.surfaces.len(), 3);
        assert_eq!(p.surfaces[1].drawn, 2);
        assert!(!p.detached);
    }

    #[test]
    fn detached_busy_pool_has_one_deadline_and_never_waits_on_window_server() {
        let mut p = pool(64);
        let held = occupy(&mut p, 4);
        p.shown = Some(3);
        p.spare = Some(2);
        p.set_occluded(true);
        p.detach_hidden_panel();
        let deadline = p.purgeable_at().unwrap();
        p.set_foreground(false);
        p.set_occluded(true);
        p.make_idle_purgeable();
        assert_eq!(p.purgeable_at(), Some(deadline));
        assert_eq!(p.surfaces.len(), 4);
        p.idle_since = Some(Instant::now() - PURGEABLE_IDLE);
        p.make_idle_purgeable();
        assert!(p.surfaces.is_empty() && p.purgeable_at().is_none());
        assert!(held.iter().all(|h| h.0.is_in_use()));
        p.set_occluded(true);
        assert!(p.purgeable_at().is_none());
        assert_eq!(p.acquire(), Some(0));
    }

    #[test]
    fn detached_cleanup_keeps_only_the_free_normal_slots() {
        for busy in 0..=3 {
            let mut p = pool(64);
            let mut held = occupy(&mut p, 4);
            p.shown = Some(3);
            p.spare = Some(2);
            p.detach_hidden_panel();
            held.truncate(busy);
            p.idle_since = Some(Instant::now() - PURGEABLE_IDLE);
            p.make_idle_purgeable();
            assert_eq!(p.surfaces.len(), (4 - busy).min(NORMAL_SURFACES));
            assert!(p.surfaces.iter().all(|s| s.purgeable && !s.in_use()));
            assert_eq!(p.surfaces[0].drawn, busy as u64 + 1);
            assert!(p.purgeable_at().is_none());
            assert_eq!(p.acquire(), Some(0));
        }
    }

    #[test]
    fn free_slots_are_reused_and_opaque_or_oversized_layers_do_not_expand() {
        for (size, opaque) in [(64, true), (2049, false)] {
            let mut p = pool(size);
            p.layer.setOpaque(opaque);
            let mut active = occupy(&mut p, 3);
            assert_eq!(p.acquire(), None);
            drop(active.remove(1));
            assert_eq!(p.acquire(), Some(1));
            assert_eq!(p.surfaces.len(), 3);
        }
    }
}
