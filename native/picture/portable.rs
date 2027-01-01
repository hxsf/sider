//! Bounded static PNG reader. Count and validate original chunks before
//! allocating any raster. Clipboard allocators may pad after the actual IEND.
use super::{Fault, Picture, Raster, bounds};
use png::{BitDepth, ColorType, Decoder, Limits, Transformations};
use std::io::Cursor;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
fn number(b: &[u8]) -> Result<u32, Fault> {
    Ok(u32::from_be_bytes(
        b.try_into().map_err(|_| Fault::Invalid)?,
    ))
}
pub(super) fn inspect(bytes: &[u8]) -> Result<(u32, u32, usize), Fault> {
    if !bytes.starts_with(SIGNATURE) {
        return Err(Fault::Invalid);
    }
    let mut cursor = 8;
    let mut info = None;
    let mut seen_data = false;
    for index in 0..16_384 {
        let remaining = bytes.get(cursor..).ok_or(Fault::Invalid)?;
        if remaining.len() < 12 {
            return Err(Fault::Invalid);
        }
        let size = number(&remaining[..4])? as usize;
        if size > remaining.len() - 12 {
            return Err(Fault::Invalid);
        }
        let kind = &remaining[4..8];
        let data = &remaining[8..8 + size];
        let crc = number(&remaining[8 + size..12 + size])?;
        if crc32fast::hash(&remaining[4..8 + size]) != crc
            || !kind.iter().all(u8::is_ascii_alphabetic)
        {
            return Err(Fault::Invalid);
        }
        if index == 0 && kind != b"IHDR" {
            return Err(Fault::Invalid);
        }
        cursor += size + 12;
        match kind {
            b"IHDR" => {
                if size != 13 || index != 0 {
                    return Err(Fault::Invalid);
                }
                let w = number(&data[..4])?;
                let h = number(&data[4..8])?;
                bounds(w, h)?;
                info = Some((w, h));
            }
            b"acTL" | b"fcTL" | b"fdAT" => return Err(Fault::Unsupported),
            b"IDAT" => seen_data = true,
            b"IEND" => {
                if !seen_data || size != 0 {
                    return Err(Fault::Invalid);
                }
                let (w, h) = info.ok_or(Fault::Invalid)?;
                return Ok((w, h, cursor));
            }
            _ => {}
        }
    }
    Err(Fault::TooLarge)
}
// Source start and stride in each direction, in PNG Adam7 pass order.
// The decoder supplies the de-filtered rows and verifies their stream.
const PASSES: [(u32, u32, u32, u32); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

pub(super) fn render(pic: &Picture, edge: u32) -> Result<Raster, Fault> {
    let mut decoder = Decoder::new(Cursor::new(pic.bytes.as_ref()));
    decoder.set_limits(Limits {
        bytes: 6 * 1024 * 1024,
    });
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(|_| Fault::Invalid)?;
    if reader.info().animation_control.is_some()
        || reader.info().width != pic.width
        || reader.info().height != pic.height
    {
        return Err(Fault::Invalid);
    }
    let (color, depth) = reader.output_color_type();
    if depth != BitDepth::Eight || color == ColorType::Indexed {
        return Err(Fault::Unsupported);
    }
    let channels = color.samples();
    let max = pic.width.max(pic.height);
    let scale = |v: u32| ((v * edge.min(max) + max / 2) / max).max(1);
    let (width, height) = (scale(pic.width), scale(pic.height));
    // An interlaced 16 MP image used to need a 64 MB scratch frame. Map
    // only the same pixel centres as a full decode into the output buffer.
    // Consume every row (including unsampled passes) before exposing pixels.
    let mut bytes = vec![0; (width * height * 4) as usize];
    let interlaced = reader.info().interlaced;
    let passes: &[_] = if interlaced { &PASSES } else { &[(0, 0, 1, 1)] };
    let source_row = |y: u32| (2 * y + 1) * pic.height / (2 * height);
    let mut sampled = 0;
    for (i, &(x0, y0, dx, dy)) in passes.iter().enumerate() {
        if pic.width <= x0 || pic.height <= y0 {
            continue;
        }
        let columns: Vec<_> = (0..width)
            .filter_map(|col| {
                let x = ((2 * col + 1) * pic.width / (2 * width)).checked_sub(x0)?;
                x.is_multiple_of(dx)
                    .then(|| (col as usize * 4, (x / dx) as usize * channels))
            })
            .collect();
        let row_len = (pic.width - x0).div_ceil(dx) as usize * channels;
        let mut wanted = 0;
        for (line, y) in (y0..pic.height).step_by(dy as usize).enumerate() {
            let row = reader
                .next_interlaced_row()
                .map_err(|_| Fault::Invalid)?
                .ok_or(Fault::Invalid)?;
            let matches = match row.interlace() {
                png::InterlaceInfo::Adam7(info) => {
                    interlaced && *info == png::Adam7Info::new(i as u8 + 1, line as u32, pic.width)
                }
                png::InterlaceInfo::Null(_) => !interlaced,
            };
            if !matches || row.data().len() != row_len {
                return Err(Fault::Invalid);
            }
            while wanted < height && source_row(wanted) < y {
                wanted += 1;
            }
            if wanted >= height || source_row(wanted) != y {
                continue;
            }
            let start = (wanted * width * 4) as usize;
            for &(col, x) in &columns {
                let p = &row.data()[x..];
                let pixel = match color {
                    ColorType::Rgba => [p[0], p[1], p[2], p[3]],
                    ColorType::Rgb => [p[0], p[1], p[2], 255],
                    ColorType::Grayscale => [p[0], p[0], p[0], 255],
                    ColorType::GrayscaleAlpha => [p[0], p[0], p[0], p[1]],
                    ColorType::Indexed => return Err(Fault::Unsupported),
                };
                bytes[start + col..start + col + 4].copy_from_slice(&pixel);
            }
            sampled += columns.len();
            wanted += 1;
        }
    }
    if sampled != bytes.len() / 4 || reader.next_row().map_err(|_| Fault::Invalid)?.is_some() {
        return Err(Fault::Invalid);
    }
    reader.finish().map_err(|_| Fault::Invalid)?;
    Ok(Raster {
        width,
        height,
        rgba: bytes.into(),
    })
}

#[cfg(test)]
pub(crate) fn fixture() -> Vec<u8> {
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut output, 2, 2);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[
                21, 23, 45, 0, 47, 90, 96, 120, 210, 36, 67, 255, 19, 59, 175, 221,
            ])
            .unwrap();
        writer.finish().unwrap();
    }
    output
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{HISTORY_BYTES, History},
        picture::ImageKind,
        platform::{Origin, Payload},
    };
    fn chunk(name: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
        let mut out = (bytes.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(bytes);
        out.extend_from_slice(&crc32fast::hash(&out[4..]).to_be_bytes());
        out
    }
    fn checked(bytes: Vec<u8>) -> Result<std::sync::Arc<Picture>, Fault> {
        Picture::new(ImageKind::Png, bytes)
    }
    #[test]
    fn normalized_png_keeps_original_bytes_alpha_and_an_exact_bounded_thumbnail() {
        let mut padded = fixture();
        padded.extend_from_slice(&[0; 28]);
        let pic = checked(padded).unwrap();
        assert_eq!(pic.bytes.as_ref(), &fixture());
        let raster = pic.render(320).unwrap();
        assert_eq!((raster.width, raster.height), (2, 2));
        assert_eq!(
            raster.rgba.as_ref(),
            [
                21, 23, 45, 0, 47, 90, 96, 120, 210, 36, 67, 255, 19, 59, 175, 221
            ]
        );
        let small = pic.render(1).unwrap();
        assert_eq!(small.rgba.as_ref(), [19, 59, 175, 221]);
        assert!(pic.render(0).is_err() && pic.render(961).is_err());
    }
    fn interlaced(w: u32, h: u32, truncate: bool) -> (Vec<u8>, Vec<u8>) {
        // The encoder only writes progressive PNG. Use its unfiltered
        // single-row stream to encode a sequence of complete Adam7 rows.
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|n| {
                let (x, y) = (n % w, n / w);
                [x as u8, y as u8, (x + y) as u8, (x * 13 + y * 29) as u8]
            })
            .collect();
        let mut raw = Vec::new();
        for (x0, y0, dx, dy) in PASSES {
            if x0 >= w {
                continue;
            }
            for y in (y0..h).step_by(dy as usize) {
                raw.push(0);
                for x in (x0..w).step_by(dx as usize) {
                    let offset = ((y * w + x) * 4) as usize;
                    raw.extend_from_slice(&rgba[offset..offset + 4]);
                }
            }
        }
        if truncate {
            raw.pop();
        }
        let mut data = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut data, (raw.len() - 1) as u32, 1);
            enc.set_filter(png::Filter::NoFilter);
            enc.write_header()
                .unwrap()
                .write_image_data(&raw[1..])
                .unwrap();
        }
        let mut header = w.to_be_bytes().to_vec();
        header.extend(h.to_be_bytes());
        header.extend([8, 6, 0, 0, 1]);
        data.splice(8..33, chunk(b"IHDR", &header));
        (data, rgba)
    }

    #[test]
    fn streamed_adam7_matches_full_rgba_and_rejects_a_truncated_unsampled_row() {
        for (w, h) in [(1, 1), (1, 32768), (32768, 1), (3, 2), (9, 17), (47, 29)] {
            let (bytes, pixels) = interlaced(w, h, false);
            let mut reference = Decoder::new(Cursor::new(&bytes)).read_info().unwrap();
            let mut full = vec![0; pixels.len()];
            reference.next_frame(&mut full).unwrap();
            assert_eq!(full, pixels);
            let image = checked(bytes).unwrap();
            for edge in [1, 4, 320, 960] {
                let raster = image.render(edge).unwrap();
                let (ow, oh) = (raster.width, raster.height);
                for (n, px) in raster.rgba.as_chunks::<4>().0.iter().enumerate() {
                    let n = n as u32;
                    let x = (2 * (n % ow) + 1) * w / (2 * ow);
                    let y = (2 * (n / ow) + 1) * h / (2 * oh);
                    let offset = ((y * w + x) * 4) as usize;
                    assert_eq!(px, &full[offset..offset + 4]);
                }
            }
        }
        let (bad, _) = interlaced(47, 29, true);
        assert!(checked(bad).unwrap().render(1).is_err());
    }
    #[test]
    fn reject_animation_bad_crc_truncation_huge_dimensions_and_empty_deflate() {
        let mut animated = fixture();
        animated.splice(33..33, chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
        assert!(matches!(checked(animated), Err(Fault::Unsupported)));
        let mut bad = fixture();
        bad[27] ^= 1;
        assert!(matches!(checked(bad), Err(Fault::Invalid)));
        let mut truncated = fixture();
        truncated.pop();
        assert!(checked(truncated).is_err());
        let mut huge = fixture();
        let mut header = huge[16..29].to_vec();
        header[..4].copy_from_slice(&4096u32.to_be_bytes());
        header[4..8].copy_from_slice(&4096u32.to_be_bytes());
        huge.splice(8..33, chunk(b"IHDR", &header));
        assert!(matches!(checked(huge), Err(Fault::TooLarge)));
        let mut undecodable = fixture()[..33].to_vec();
        undecodable.extend(chunk(b"IDAT", &[0]));
        undecodable.extend(chunk(b"IEND", &[]));
        assert!(checked(undecodable).unwrap().render(320).is_err());
    }
    #[test]
    fn oversize_image_never_evicts_the_previous_temporary_items() {
        let mut h = History::default();
        let id = h
            .insert(Payload::plain("earlier"), Origin::Unknown, false)
            .unwrap();
        let mut bytes = fixture();
        bytes.splice(33..33, chunk(b"npAg", &vec![0; HISTORY_BYTES]));
        let big = Payload::picture(ImageKind::Png, bytes).unwrap();
        assert_eq!(h.insert(big, Origin::Unknown, false), Err(Fault::TooLarge));
        assert_eq!((h.newest(), h.total_bytes(), h.len()), (id, 7, 1));
        assert_eq!(h.get(id).unwrap().inline().unwrap().text, "earlier");
    }
}
