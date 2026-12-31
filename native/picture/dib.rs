//! Packed Windows DIBs only. A clipboard block has no BITMAPFILEHEADER.
//! Validate the logical extent before reading rows. Preview sampling works
//! directly on the immutable bytes without allocating a full-size RGBA bitmap.
use super::{IMAGE_BYTES, ImageKind, MAX_PIXELS, Raster};
use crate::platform::Fault;

const INFO: usize = 40;
const V5: usize = 124;
const RGB: u32 = 0;
const BITFIELDS: u32 = 3;
const CHANNELS: [u32; 3] = [0xff0000, 0xff00, 0xff];

struct Layout {
    width: usize,
    height: usize,
    top_down: bool,
    alpha: bool,
    pixel_bytes: usize,
    stride: usize,
    start: usize,
    end: usize,
}

fn layout(kind: ImageKind, bytes: &[u8]) -> Result<Layout, Fault> {
    let header = match kind {
        ImageKind::Dib => INFO,
        ImageKind::DibV5 => V5,
        _ => return Err(Fault::Unsupported),
    };
    if bytes.len() > IMAGE_BYTES {
        return Err(Fault::TooLarge);
    }
    if bytes.len() < header {
        return Err(Fault::Invalid);
    }
    // All fixed offsets below lie within the validated header. A classic
    // BITFIELDS image additionally carries three DWORDs immediately after it.
    let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    if word(0) as usize != header || word(12) as u16 != 1 {
        return Err(Fault::Invalid);
    }
    let (width, height) = (word(4) as i32, word(8) as i32);
    if width <= 0 || height == 0 {
        return Err(Fault::Invalid);
    }
    let top_down = height < 0;
    let (width, height) = (width as usize, height.unsigned_abs() as usize);
    if width
        .checked_mul(height)
        .is_none_or(|pixels| pixels > MAX_PIXELS)
    {
        return Err(Fault::TooLarge);
    }
    // No palettes, compressed data, profile paths or embedded profiles.
    if word(32) != 0 {
        return Err(Fault::Unsupported);
    }
    if header == V5
        && (!matches!(word(56), 0 | 0x7352_4742 | 0x5769_6e20)
            || word(112) != 0
            || word(116) != 0
            || word(120) != 0)
    {
        return Err(Fault::Unsupported);
    }
    let (bits, compression) = (word(12) >> 16, word(16));
    let mut start = header;
    let alpha = match (bits, compression) {
        // In BI_RGB the fourth byte is reserved, even if some bytes look
        // like alpha. Only an explicit, known V5 alpha mask grants alpha.
        (24 | 32, RGB) => false,
        (32, BITFIELDS) => {
            if bytes.len() < 52 {
                return Err(Fault::Invalid);
            }
            if [word(40), word(44), word(48)] != CHANNELS {
                return Err(Fault::Unsupported);
            }
            if header == INFO {
                start += 12;
                false
            } else {
                match word(52) {
                    0 => false,
                    0xff00_0000 => true,
                    _ => return Err(Fault::Unsupported),
                }
            }
        }
        _ => return Err(Fault::Unsupported),
    };
    let pixel_bytes = (bits / 8) as usize;
    let stride = width
        .checked_mul(pixel_bytes)
        .and_then(|n| n.checked_add(3))
        .ok_or(Fault::TooLarge)?
        & !3;
    let size = stride.checked_mul(height).ok_or(Fault::TooLarge)?;
    if word(20) != 0 && word(20) as usize != size {
        return Err(Fault::Invalid);
    }
    // Some Windows-synthesized V5 blocks repeat the three masks in a
    // BITMAPINFO color table. Never remove matching pixels in an exact frame.
    if header == V5
        && compression == BITFIELDS
        && bytes.len() >= start + 12 + size
        && bytes[start..start + 12] == bytes[40..52]
    {
        start += 12;
    }
    let end = start.checked_add(size).ok_or(Fault::TooLarge)?;
    if end > IMAGE_BYTES {
        return Err(Fault::TooLarge);
    }
    if end > bytes.len() {
        return Err(Fault::Invalid);
    }
    Ok(Layout {
        width,
        height,
        top_down,
        alpha,
        pixel_bytes,
        stride,
        start,
        end,
    })
}

pub(super) fn inspect(kind: ImageKind, bytes: &[u8]) -> Result<(u32, u32, usize), Fault> {
    let frame = layout(kind, bytes)?;
    Ok((frame.width as u32, frame.height as u32, frame.end))
}

pub(super) fn render(kind: ImageKind, bytes: &[u8], edge: u32) -> Result<Raster, Fault> {
    if !(1..=960).contains(&edge) {
        return Err(Fault::Invalid);
    }
    let f = layout(kind, bytes)?;
    let longest = f.width.max(f.height);
    let target = longest.min(edge as usize);
    let scale = |n: usize| ((n * target + longest / 2) / longest).max(1);
    let (width, height) = (scale(f.width), scale(f.height));
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let (y0, y1) = (y * f.height / height, (y + 1) * f.height / height);
        for x in 0..width {
            let (x0, x1) = (x * f.width / width, (x + 1) * f.width / width);
            // Area sampling in premultiplied space keeps invisible colors
            // from bleeding into the result. The returned RGBA is straight.
            let mut sum = [0_u64; 4];
            for row in y0..y1 {
                let row = if f.top_down { row } else { f.height - 1 - row };
                let at = f.start + row * f.stride;
                let line = &bytes[at + x0 * f.pixel_bytes..at + x1 * f.pixel_bytes];
                for px in line.chunks_exact(f.pixel_bytes) {
                    let a = if f.alpha { u64::from(px[3]) } else { 255 };
                    sum[0] += u64::from(px[2]) * a;
                    sum[1] += u64::from(px[1]) * a;
                    sum[2] += u64::from(px[0]) * a;
                    sum[3] += a;
                }
            }
            let count = ((x1 - x0) * (y1 - y0)) as u64;
            let color = |c| ((c + sum[3] / 2) / sum[3].max(1)) as u8;
            rgba.extend([
                color(sum[0]),
                color(sum[1]),
                color(sum[2]),
                ((sum[3] + count / 2) / count) as u8,
            ]);
        }
    }
    Ok(Raster {
        width: width as u32,
        height: height as u32,
        rgba: rgba.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::Picture;

    fn put(buf: &mut [u8], at: usize, n: u32) {
        buf[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }

    fn header(size: usize, w: i32, h: i32, bits: u32) -> Vec<u8> {
        let mut b = vec![0; size];
        put(&mut b, 0, size as u32);
        put(&mut b, 4, w as u32);
        put(&mut b, 8, h as u32);
        put(&mut b, 12, bits << 16 | 1);
        b
    }

    fn masked(header_size: usize) -> Vec<u8> {
        let mut b = header(header_size, 2, 1, 32);
        put(&mut b, 16, BITFIELDS);
        put(&mut b, 20, 8);
        if header_size == INFO {
            b.resize(52, 0);
        } else {
            put(&mut b, 52, 0xff00_0000);
            put(&mut b, 56, 0x7352_4742);
        }
        for (i, mask) in CHANNELS.into_iter().enumerate() {
            put(&mut b, 40 + 4 * i, mask);
        }
        b
    }

    #[test]
    fn padded_bgr_rows_keep_orientation_and_discard_only_the_allocator_tail() {
        let top = [0, 0, 255, 0, 255, 0, 7, 8];
        let bottom = [255, 0, 0, 255, 255, 255, 9, 10];
        for (h, rows) in [(2, [bottom, top]), (-2, [top, bottom])] {
            let mut b = header(INFO, 2, h, 24);
            b.extend(rows.into_iter().flatten());
            let exact = b.clone();
            b.extend([0xcc; 32]);
            assert_eq!(inspect(ImageKind::Dib, &b), Ok((2, 2, 56)));
            let pic = Picture::new(ImageKind::Dib, b).unwrap();
            assert_eq!(&*pic.bytes, exact);
            let preview = pic.render(320).unwrap();
            assert_eq!((preview.width, preview.height), (2, 2));
            assert_eq!(
                &*preview.rgba,
                &[
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255
                ]
            );
            assert_eq!(&*pic.render(1).unwrap().rgba, &[128, 128, 128, 255]);
        }
    }

    #[test]
    fn reserved_bytes_are_opaque_and_explicit_alpha_survives_sampling() {
        let pixels = [0, 0, 255, 0, 255, 0, 0, 255];
        for mut b in [header(INFO, 2, 1, 32), masked(INFO)] {
            b.extend(pixels);
            assert_eq!(
                &*render(ImageKind::Dib, &b, 2).unwrap().rgba,
                &[255, 0, 0, 255, 0, 0, 255, 255]
            );
        }
        for repeat in [false, true] {
            let mut b = masked(V5);
            if repeat {
                b.extend_from_within(40..52);
            }
            b.extend(pixels);
            let preview = render(ImageKind::DibV5, &b, 1).unwrap();
            assert_eq!(&*preview.rgba, &[0, 0, 255, 128]);
            *b.last_mut().unwrap() = 0;
            let transparent = render(ImageKind::DibV5, &b, 2).unwrap();
            assert!(
                transparent
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| p[3] == 0)
            );
        }
    }

    #[test]
    fn malformed_or_unsupported_layouts_cannot_reach_pixel_access() {
        let mut b = masked(V5);
        b.extend([0; 8]);
        for n in 0..b.len() {
            assert!(inspect(ImageKind::DibV5, &b[..n]).is_err());
        }
        for (offset, value) in [
            (0, 40),
            (4, 0),
            (4, u32::MAX),
            (8, 0),
            (8, i32::MIN as u32),
            (12, (32 << 16) | 2),
            (12, (16 << 16) | 1),
            (16, 1),
            (20, 12),
            (32, 1),
            (40, 0xff),
            (52, 0xff),
            (56, 0x4c49_4e4b),
            (112, 124),
            (116, 8),
            (120, 1),
        ] {
            let mut bad = b.clone();
            put(&mut bad, offset, value);
            assert!(render(ImageKind::DibV5, &bad, 320).is_err());
        }
        assert!(inspect(ImageKind::Dib, &b).is_err());
        assert!(inspect(ImageKind::Png, &b).is_err());
        for (w, h) in [(3840, 2160), (4001, 4000), (i32::MAX, i32::MAX)] {
            assert_eq!(
                inspect(ImageKind::Dib, &header(INFO, w, h, 32)),
                Err(Fault::TooLarge)
            );
        }
        assert!(render(ImageKind::DibV5, &b, 0).is_err());
        assert!(render(ImageKind::DibV5, &b, 961).is_err());
    }

    #[test]
    fn a_large_thumbnail_preserves_aspect_ratio_without_allocating_the_source_raster() {
        let mut b = header(INFO, 640, -360, 32);
        b.resize(INFO + 640 * 360 * 4, 0);
        let thumb = render(ImageKind::Dib, &b, 320).unwrap();
        assert_eq!((thumb.width, thumb.height), (320, 180));
        assert_eq!(thumb.rgba.len(), 320 * 180 * 4);
        assert!(
            thumb
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [0, 0, 0, 255])
        );
    }
}
