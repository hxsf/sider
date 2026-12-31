//! Inspect only the CPUI-owned backing of this test's own NSWindow. Read
//! alpha at a handful of known synthetic positions. No screen capture,
//! foreign layer lookup, global surface lookup, or RGB read is involved.
use super::*;
use objc2::{
    class, msg_send,
    runtime::{AnyObject, Bool},
};
use std::{ffi::c_void, ptr::null_mut};

const READ_ONLY: u32 = 1; // IOSurfaceTypes.h, kIOSurfaceLockReadOnly

fn own_surface(window: &NSWindow) -> Retained<AnyObject> {
    assert!(!window.isOpaque() && window.hasShadow());
    let view = window.contentView().expect("test panel has no view");
    // SAFETY: AppKit's main thread owns this NSWindow, view and layers.
    // Only our direct sublayer backed by an IOSurface is eligible. The
    // retained object remains valid through the whole read-only lock.
    unsafe {
        let color: Retained<AnyObject> = msg_send![window, backgroundColor];
        let alpha: f64 = msg_send![&*color, alphaComponent];
        assert_eq!(alpha, 0.);
        let root: Retained<AnyObject> = msg_send![&*view, layer];
        let opaque: Bool = msg_send![&*root, isOpaque];
        assert!(!opaque.as_bool());
        let children: Retained<NSArray<AnyObject>> = msg_send![&*root, sublayers];
        let mut found = None;
        for child in children.to_vec() {
            let value: Option<Retained<AnyObject>> = msg_send![&*child, contents];
            let Some(surface) = value else { continue };
            let matches: Bool = msg_send![&*surface,isKindOfClass:class!(IOSurface)];
            if matches.as_bool() {
                let opaque: Bool = msg_send![&*child, isOpaque];
                assert!(!opaque.as_bool() && found.is_none());
                found = Some(surface);
            }
        }
        found.expect("missing CPUI IOSurface")
    }
}

pub(super) fn check(window: &NSWindow, width: f64, skip: bool) {
    let surface = own_surface(window);
    let scale = window.backingScaleFactor();
    let (left, right, top, bottom) = if skip {
        (width - 969., width - 77., 0., 174.)
    } else {
        (width - 824., width - 161., 13., 170.)
    };
    let mid = (left + right) / 2.;
    let points = [
        (left - 4., 80., 0),
        (left + 4., 80., 255),
        (right - 4., 80., 255),
        (right + 4., 80., 0),
        (mid, top + 4., 255),
        (mid, bottom - 4., 255),
        (mid, bottom + 4., 0),
        (mid, 6., if skip { 255 } else { 0 }),
        (mid, HEIGHT - SHELF - 4., 0),
        (mid, HEIGHT - SHELF + 4., 255),
        (width / 2., HEIGHT - 20., 255),
    ];
    // SAFETY: IOSurfaceObjC.h declares these layout fields as NSInteger,
    // the packed pixel format as OSType, and the lock status as kern_return_t.
    // Check each byte offset against the packed BGRA row and allocation before
    // locking. Only nonpanicking pointer loads occur between lock and unlock.
    unsafe {
        let format: u32 = msg_send![&*surface, pixelFormat];
        let w: isize = msg_send![&*surface, width];
        let h: isize = msg_send![&*surface, height];
        let stride: isize = msg_send![&*surface, bytesPerRow];
        let size: isize = msg_send![&*surface, allocationSize];
        assert_eq!(format, u32::from_be_bytes(*b"BGRA"));
        assert_eq!(
            (w, h),
            (
                (width * scale).round() as isize,
                (HEIGHT * scale).round() as isize
            )
        );
        assert!(
            w > 0
                && h > 0
                && stride >= w.checked_mul(4).unwrap()
                && size >= stride.checked_mul(h).unwrap()
        );
        let offsets = points.map(|(x, y, _)| {
            let x = (x * scale).round() as isize;
            let y = (y * scale).round() as isize;
            assert!((0..w).contains(&x) && (0..h).contains(&y));
            (y * stride + x * 4 + 3) as usize
        });
        let status: i32 = msg_send![&*surface,lockWithOptions: READ_ONLY, seed: null_mut::<u32>()];
        assert_eq!(status, 0, "cannot read own frame");
        let base: *mut c_void = msg_send![&*surface, baseAddress];
        let values = (!base.is_null()).then(|| offsets.map(|i| *base.cast::<u8>().add(i)));
        let status: i32 =
            msg_send![&*surface,unlockWithOptions: READ_ONLY, seed: null_mut::<u32>()];
        assert_eq!(status, 0);
        for ((x, y, expected), actual) in points.into_iter().zip(values.expect("unmapped surface"))
        {
            assert_eq!(
                actual, expected,
                "unexpected alpha at ({x}, {y}) skip={skip}"
            );
        }
    }
}
