//! macOS single-image TIFF. ImageIO receives only bounded in-memory data.
//! Inspecting a representation never creates a decoded bitmap.
use super::{IMAGE_BYTES, MAX_EDGE, MAX_SIDE, Raster, bounds};
use crate::platform::Fault;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint,
    CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use std::ptr::NonNull;

type Dictionary = CFDictionary<CFString, CFType>;

// CGImageSource is an opaque CF object. Create/Copy results enter a
// CFRetained exactly once. No pointer or system object crosses threads.
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImageSourceShouldCache: &'static CFString;
    static kCGImageSourceShouldAllowFloat: &'static CFString;
    static kCGImageSourceTypeIdentifierHint: &'static CFString;
    static kCGImagePropertyPixelWidth: &'static CFString;
    static kCGImagePropertyPixelHeight: &'static CFString;
    static kCGImageSourceThumbnailMaxPixelSize: &'static CFString;
    static kCGImageSourceCreateThumbnailFromImageAlways: &'static CFString;
    static kCGImageSourceCreateThumbnailWithTransform: &'static CFString;
    fn CGImageSourceCreateWithData(data: &CFData, options: &Dictionary) -> Option<NonNull<CFType>>;
    fn CGImageSourceGetType(source: &CFType) -> *const CFString;
    fn CGImageSourceGetCount(source: &CFType) -> usize;
    fn CGImageSourceGetStatus(source: &CFType) -> i32;
    fn CGImageSourceGetStatusAtIndex(source: &CFType, index: usize) -> i32;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: &CFType,
        index: usize,
        options: &Dictionary,
    ) -> Option<NonNull<Dictionary>>;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: &CFType,
        index: usize,
        options: &Dictionary,
    ) -> Option<NonNull<CGImage>>;
}

// Strip and tile tables may be stored inline (up to four bytes) or at an
// offset. Read them lazily, without allocating according to a declared count.
fn numbers<'a>(
    bytes: &'a [u8],
    entry: &'a [u8; 12],
    short: fn([u8; 2]) -> u16,
    long: fn([u8; 4]) -> u32,
) -> Result<impl ExactSizeIterator<Item = usize> + 'a, Fault> {
    let size = match short([entry[2], entry[3]]) {
        3 => 2,
        4 => 4,
        _ => return Err(Fault::Invalid),
    };
    let n = long(entry[4..8].try_into().unwrap()) as usize;
    if n == 0 {
        return Err(Fault::Invalid);
    }
    // At most one strip per scanline per RGBA plane at the largest edge.
    if n > 4 * MAX_SIDE as usize {
        return Err(Fault::TooLarge);
    }
    let values = if n * size <= 4 {
        &entry[8..8 + n * size]
    } else {
        let offset = long(entry[8..12].try_into().unwrap()) as usize;
        bytes
            .get(offset..)
            .and_then(|s| s.get(..n * size))
            .ok_or(Fault::Invalid)?
    };
    Ok(values.chunks_exact(size).map(move |value| {
        if size == 2 {
            short([value[0], value[1]]) as usize
        } else {
            long(value.try_into().unwrap()) as usize
        }
    }))
}

/// Bound the first directory and dimensions before handing bytes to ImageIO.
/// Only classic TIFF with one top-level image and no sub-images is in scope.
fn header(bytes: &[u8]) -> Result<(u32, u32), Fault> {
    if bytes.len() > IMAGE_BYTES {
        return Err(Fault::TooLarge);
    }
    let magic = bytes.get(..8).ok_or(Fault::Invalid)?;
    let little = match &magic[..4] {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return Err(Fault::Invalid),
    };
    let short = if little {
        u16::from_le_bytes
    } else {
        u16::from_be_bytes
    };
    let long = if little {
        u32::from_le_bytes
    } else {
        u32::from_be_bytes
    };
    let offset = long(magic[4..8].try_into().unwrap()) as usize;
    if offset < 8 {
        return Err(Fault::Invalid);
    }
    let directory = bytes.get(offset..).ok_or(Fault::Invalid)?;
    let count = short(*directory.first_chunk().ok_or(Fault::Invalid)?) as usize;
    let end = 2 + 12 * count;
    if directory.get(end..end + 4).ok_or(Fault::Invalid)? != [0; 4] {
        return Err(Fault::Unsupported);
    }
    let mut dimensions = [None; 2];
    let mut blocks = [None; 2];
    let mut tiled = None;
    for entry in directory[2..end].as_chunks::<12>().0 {
        let tag = short([entry[0], entry[1]]);
        if tag == 330 {
            // SubIFDs
            return Err(Fault::Unsupported);
        }
        if matches!(tag, 273 | 279 | 324 | 325) {
            let tile = tag >= 324;
            let slot = usize::from(matches!(tag, 279 | 325));
            if tiled.replace(tile).is_some_and(|mode| mode != tile)
                || blocks[slot].replace(entry).is_some()
            {
                return Err(Fault::Invalid);
            }
            continue;
        }
        if !matches!(tag, 256 | 257) {
            continue;
        }
        if long(entry[4..8].try_into().unwrap()) != 1 {
            return Err(Fault::Invalid);
        }
        let value = match short([entry[2], entry[3]]) {
            3 => u32::from(short([entry[8], entry[9]])),
            4 => long(entry[8..12].try_into().unwrap()),
            _ => return Err(Fault::Invalid),
        };
        if value == 0 || dimensions[usize::from(tag - 256)].replace(value).is_some() {
            return Err(Fault::Invalid);
        }
    }
    let [Some(w), Some(h)] = dimensions else {
        return Err(Fault::Invalid);
    };
    bounds(w, h)?;
    // ImageIO may return a thumbnail and Complete even when the last strip
    // is truncated. Require every advertised span to fit the original data.
    let [Some(offsets), Some(counts)] = blocks else {
        return Err(Fault::Invalid);
    };
    let offsets = numbers(bytes, offsets, short, long)?;
    let counts = numbers(bytes, counts, short, long)?;
    if offsets.len() != counts.len() {
        return Err(Fault::Invalid);
    }
    let mut remaining = IMAGE_BYTES;
    for (offset, size) in offsets.zip(counts) {
        if offset < 8 || size == 0 || size > bytes.len().saturating_sub(offset) {
            return Err(Fault::Invalid);
        }
        remaining = remaining.checked_sub(size).ok_or(Fault::TooLarge)?;
    }
    Ok((w, h))
}

fn options(tiff: &CFString) -> CFRetained<Dictionary> {
    let allowed = CFArray::from_objects(&[tiff]);
    // SAFETY: ImageIO keys are immortal CFStringRefs. The per-source allow
    // list is available from macOS 27. Resolve the optional exported pointer
    // at runtime to retain the existing deployment target; never mutate the
    // process-wide list used by unrelated system components.
    unsafe {
        let mut keys = vec![
            kCGImageSourceTypeIdentifierHint,
            kCGImageSourceShouldCache,
            kCGImageSourceShouldAllowFloat,
        ];
        let mut values: Vec<&CFType> = vec![tiff, CFBoolean::new(false), CFBoolean::new(false)];
        let key = libc::dlsym(libc::RTLD_DEFAULT, c"kCGImageSourceAllowableTypes".as_ptr())
            .cast::<*const CFString>();
        if let Some(key) = key.as_ref().and_then(|k| k.as_ref()) {
            keys.push(key);
            values.push(&allowed);
        }
        Dictionary::from_slices(&keys, &values)
    }
}

fn dimension(properties: &Dictionary, name: &CFString) -> Result<u32, Fault> {
    properties
        .get(name)
        .and_then(|value| value.downcast::<CFNumber>().ok())
        .and_then(|value| value.as_i64())
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(Fault::Invalid)
}

fn source(bytes: &[u8]) -> Result<(CFRetained<CFType>, (u32, u32)), Fault> {
    let dims = header(bytes)?;
    let tiff = CFString::from_static_str("public.tiff");
    let data = CFData::from_bytes(bytes);
    let options = options(&tiff);
    // SAFETY: the input and dictionary outlive the Create call. The source
    // owns its data, and the borrowed UTI stays valid while we hold it.
    unsafe {
        let source = CFRetained::from_raw(
            CGImageSourceCreateWithData(&data, &options).ok_or(Fault::Invalid)?,
        );
        if CGImageSourceGetType(&source).as_ref() != Some(&*tiff) {
            return Err(Fault::Invalid);
        }
        if CGImageSourceGetCount(&source) != 1 {
            return Err(Fault::Unsupported);
        }
        let properties = CFRetained::from_raw(
            CGImageSourceCopyPropertiesAtIndex(&source, 0, &options).ok_or(Fault::Invalid)?,
        );
        if CGImageSourceGetStatus(&source) != 0
            || CGImageSourceGetStatusAtIndex(&source, 0) != 0
            || dimension(&properties, kCGImagePropertyPixelWidth)? != dims.0
            || dimension(&properties, kCGImagePropertyPixelHeight)? != dims.1
        {
            return Err(Fault::Invalid);
        }
        Ok((source, dims))
    }
}

pub(super) fn inspect(bytes: &[u8]) -> Result<(u32, u32), Fault> {
    source(bytes).map(|(_, dims)| dims)
}

pub(super) fn render(bytes: &[u8], edge: u32) -> Result<Raster, Fault> {
    if !(1..=MAX_EDGE).contains(&edge) {
        return Err(Fault::TooLarge);
    }
    let (source, _) = source(bytes)?;
    let max = CFNumber::new_i64(i64::from(edge));
    // SAFETY: the source has one verified page. Force a fresh, oriented
    // thumbnail from that page rather than trusting a separate preview.
    let image = unsafe {
        let options = Dictionary::from_slices(
            &[
                kCGImageSourceThumbnailMaxPixelSize,
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceShouldCache,
                kCGImageSourceShouldAllowFloat,
            ],
            &[
                &max,
                CFBoolean::new(true),
                CFBoolean::new(true),
                CFBoolean::new(false),
                CFBoolean::new(false),
            ],
        );
        CFRetained::from_raw(
            CGImageSourceCreateThumbnailAtIndex(&source, 0, &options).ok_or(Fault::Invalid)?,
        )
    };
    let width = CGImage::width(Some(&image));
    let height = CGImage::height(Some(&image));
    if width == 0 || height == 0 || width.max(height) > edge as usize {
        return Err(Fault::Invalid);
    }
    // SAFETY: sRGB is an immutable system color-space name.
    let space =
        CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or(Fault::Unavailable)?;
    let mut rgba = vec![0u8; width * height * 4];
    let layout = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    // SAFETY: the bounded RGBA buffer has exactly height rows of width*4
    // bytes, is never resized, and stays exclusive to the bitmap context
    // until that context has been released.
    let context = unsafe {
        CGBitmapContextCreate(
            rgba.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            Some(&space),
            layout,
        )
    }
    .ok_or(Fault::Unavailable)?;
    let rect = CGRect::new(CGPoint::ZERO, CGSize::new(width as f64, height as f64));
    CGContext::draw_image(Some(&context), rect, Some(&image));
    drop(context);
    // SAFETY: the image and its retained source are still alive after draw.
    if unsafe { CGImageSourceGetStatusAtIndex(&source, 0) } != 0 {
        return Err(Fault::Invalid);
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a == 0 {
            px[..3].fill(0);
        } else if a < 255 {
            for value in &mut px[..3] {
                *value = ((u32::from(*value) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Ok(Raster {
        width: width as u32,
        height: height as u32,
        rgba: rgba.into(),
    })
}
