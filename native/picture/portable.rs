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
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    let mut pixel_row = |row: &[u8]| -> Result<(), Fault> {
        if row.len() != pic.width as usize * channels {
            return Err(Fault::Invalid);
        }
        for col in 0..width {
            let x = ((2 * col + 1) * pic.width / (2 * width)) as usize;
            let p = &row[x * channels..];
            match color {
                ColorType::Rgba => bytes.extend_from_slice(&p[..4]),
                ColorType::Rgb => bytes.extend_from_slice(&[p[0], p[1], p[2], 255]),
                ColorType::Grayscale => bytes.extend_from_slice(&[p[0], p[0], p[0], 255]),
                ColorType::GrayscaleAlpha => bytes.extend_from_slice(&[p[0], p[0], p[0], p[1]]),
                ColorType::Indexed => return Err(Fault::Unsupported),
            }
        }
        Ok(())
    };
    let source_row = |y: u32| (2 * y + 1) * pic.height / (2 * height);
    if reader.info().interlaced {
        let n = reader
            .output_buffer_size()
            .filter(|&n| n <= super::MAX_PIXELS * 4)
            .ok_or(Fault::TooLarge)?;
        let mut rows = vec![0; n];
        let frame = reader.next_frame(&mut rows).map_err(|_| Fault::Invalid)?;
        if frame.width != pic.width
            || frame.height != pic.height
            || frame.line_size != pic.width as usize * channels
        {
            return Err(Fault::Invalid);
        }
        for y in 0..height {
            let offset = frame.line_size * source_row(y) as usize;
            pixel_row(
                rows.get(offset..offset + frame.line_size)
                    .ok_or(Fault::Invalid)?,
            )?;
        }
    } else {
        // Common screenshots stream by row, including the rows not shown.
        let mut wanted = 0;
        for y in 0..pic.height {
            let row = reader
                .next_row()
                .map_err(|_| Fault::Invalid)?
                .ok_or(Fault::Invalid)?;
            if wanted < height && source_row(wanted) == y {
                pixel_row(row.data())?;
                wanted += 1;
            }
        }
        if wanted != height || reader.next_row().map_err(|_| Fault::Invalid)?.is_some() {
            return Err(Fault::Invalid);
        }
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
