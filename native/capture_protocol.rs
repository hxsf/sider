//! One bounded request and one bounded response. No paths, policy literals,
//! targets, diagnostics, clipboard history or write instructions cross this
//! boundary. The first eight request bytes identify the parent's owner HWND.
use crate::{
    picture::{IMAGE_BYTES, ImageKind},
    platform::{FORMAT_LIMIT, Fault, Meta, Origin, Payload},
};

pub(crate) const MAX_REQUEST: usize = 2048;
const VERSION: u8 = 2;
const GRANT: usize = 28;
const TEXT_HEAD: usize = 11;
const IMAGE_HEAD: usize = 7;
pub(crate) const MAX_REPLY: usize = IMAGE_HEAD + IMAGE_BYTES;
const _: () = assert!(MAX_REPLY >= TEXT_HEAD + FORMAT_LIMIT * 2);

// Exactly one grant: Unicode text (optionally with HTML), or one image.
// No arbitrary native format numbers cross the process boundary.
const TEXT: u8 = 1;
const RICH: u8 = 3;
const PNG: u8 = 4;
const DIB: u8 = 8;
const DIB_V5: u8 = 16;

fn kind(text: bool, html: bool, image: Option<ImageKind>) -> Result<u8, Fault> {
    match (text, html, image) {
        (true, false, None) => Ok(TEXT),
        (true, true, None) => Ok(RICH),
        (false, false, Some(ImageKind::Png)) => Ok(PNG),
        (false, false, Some(ImageKind::Dib)) => Ok(DIB),
        (false, false, Some(ImageKind::DibV5)) => Ok(DIB_V5),
        _ => Err(Fault::Unsupported),
    }
}

pub(crate) fn max_reply(m: &Meta) -> Result<usize, Fault> {
    Ok(match kind(m.text, m.html, m.image)? {
        TEXT => TEXT_HEAD + FORMAT_LIMIT,
        RICH => TEXT_HEAD + FORMAT_LIMIT * 2,
        _ => MAX_REPLY,
    })
}

#[derive(PartialEq, Eq)]
pub(crate) struct Request {
    pub parent: u64,
    pub owner: u64,
    pub metadata: Meta,
}
pub(crate) fn request(parent: u64, owner: u64, m: &Meta) -> Result<Vec<u8>, Fault> {
    if m.sensitive {
        return Err(Fault::Sensitive);
    }
    // Win32 cannot verify that every format was eagerly rendered, nor
    // positively attest the originating application.
    if m.complete || matches!(m.origin, Origin::Verified(_)) {
        return Err(Fault::Unsupported);
    }
    let tag = kind(m.text, m.html, m.image)?;
    if m.generation == 0
        || m.generation > u32::MAX as u64
        || parent == 0
        || m.own != (parent == owner)
    {
        return Err(Fault::Invalid);
    }
    let source = match &m.origin {
        Origin::Inferred(s) if !s.is_empty() && !s.contains('\0') && owner != 0 => s.as_bytes(),
        Origin::Unknown => &[][..],
        _ => return Err(Fault::Invalid),
    };
    if source.len() > MAX_REQUEST - GRANT {
        return Err(Fault::TooLarge);
    }
    let mut bytes = Vec::with_capacity(GRANT + source.len());
    bytes.extend(parent.to_le_bytes());
    bytes.extend(owner.to_le_bytes());
    bytes.extend(m.generation.to_le_bytes());
    bytes.extend([VERSION, tag]);
    bytes.extend((source.len() as u16).to_le_bytes());
    bytes.extend_from_slice(source);
    Ok(bytes)
}

pub(crate) fn decode_request(bytes: &[u8]) -> Result<Request, Fault> {
    if !(GRANT..=MAX_REQUEST).contains(&bytes.len())
        || bytes[24] != VERSION
        || u16::from_le_bytes([bytes[26], bytes[27]]) as usize != bytes.len() - GRANT
    {
        return Err(Fault::Invalid);
    }
    let word = |i| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
    let (parent, owner, generation) = (word(0), word(8), word(16));
    let source = std::str::from_utf8(&bytes[GRANT..]).map_err(|_| Fault::Invalid)?;
    let metadata = Meta {
        generation,
        own: owner == parent,
        text: matches!(bytes[25], TEXT | RICH),
        html: bytes[25] == RICH,
        image: match bytes[25] {
            TEXT | RICH => None,
            PNG => Some(ImageKind::Png),
            DIB => Some(ImageKind::Dib),
            DIB_V5 => Some(ImageKind::DibV5),
            _ => return Err(Fault::Invalid),
        },
        sensitive: false,
        complete: false,
        origin: if source.is_empty() {
            Origin::Unknown
        } else {
            Origin::Inferred(source.into())
        },
    };
    request(parent, owner, &metadata)?;
    Ok(Request {
        parent,
        owner,
        metadata,
    })
}

fn code(f: Fault) -> u8 {
    match f {
        Fault::Busy => 1,
        Fault::Changed => 2,
        Fault::Denied => 3,
        Fault::Expired => 4,
        Fault::Invalid => 5,
        Fault::ReadDenied => 6,
        Fault::ReadStalled => 7,
        Fault::Sensitive => 8,
        Fault::TooLarge => 9,
        Fault::Unsupported => 10,
        _ => 11,
    }
}
fn fault(c: u8) -> Fault {
    match c {
        1 => Fault::Busy,
        2 => Fault::Changed,
        3 => Fault::Denied,
        4 => Fault::Expired,
        5 => Fault::Invalid,
        6 => Fault::ReadDenied,
        7 => Fault::ReadStalled,
        8 => Fault::Sensitive,
        9 => Fault::TooLarge,
        10 => Fault::Unsupported,
        11 => Fault::Unavailable,
        _ => Fault::Invalid,
    }
}

pub(crate) fn response(result: Result<Payload, Fault>) -> Vec<u8> {
    let data = match result {
        Ok(data) => data,
        Err(e) => return vec![VERSION, code(e)],
    };
    let tag = match kind(
        !data.text.is_empty(),
        data.html.is_some(),
        data.image.as_ref().map(|p| p.kind),
    ) {
        Ok(tag) => tag,
        Err(e) => return vec![VERSION, code(e)],
    };
    if let Some(pic) = data.image {
        if let Err(e) = pic.validate() {
            return vec![VERSION, code(e)];
        }
        let mut bytes = Vec::with_capacity(IMAGE_HEAD + pic.bytes.len());
        bytes.extend([VERSION, 0, tag]);
        bytes.extend((pic.bytes.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&pic.bytes);
        return bytes;
    }
    if data.text.len() > FORMAT_LIMIT || data.html.as_ref().is_some_and(|s| s.len() > FORMAT_LIMIT)
    {
        return vec![VERSION, code(Fault::TooLarge)];
    }
    let mut bytes = Vec::with_capacity(TEXT_HEAD + data.size());
    bytes.extend([VERSION, 0, tag]);
    bytes.extend((data.text.len() as u32).to_le_bytes());
    bytes.extend(
        data.html
            .as_ref()
            .map_or(0, |v| v.len() as u32)
            .to_le_bytes(),
    );
    bytes.extend(data.text.as_bytes());
    if let Some(html) = data.html {
        bytes.extend(html.as_bytes())
    }
    bytes
}

pub(crate) fn decode_response(data: &[u8], expected: &Meta) -> Result<Payload, Fault> {
    if data.len() == 2 && data[0] == VERSION {
        return Err(fault(data[1]));
    }
    let tag = kind(expected.text, expected.html, expected.image)?;
    if data.len() > max_reply(expected)? || !data.starts_with(&[VERSION, 0, tag]) {
        return Err(Fault::Invalid);
    }
    let length = |offset| {
        let bytes = data.get(offset..offset + 4).ok_or(Fault::Invalid)?;
        Ok::<_, Fault>(u32::from_le_bytes(bytes.try_into().unwrap()) as usize)
    };
    let first = length(3)?;
    if let Some(format) = expected.image {
        if first == 0 || first > IMAGE_BYTES || IMAGE_HEAD + first != data.len() {
            return Err(Fault::Invalid);
        }
        // Reinspect in the parent. The reader must have already discarded
        // any allocator padding. No extra bytes are valid on the wire.
        let payload = Payload::picture(format, data[IMAGE_HEAD..].to_vec())?;
        if payload
            .image
            .as_ref()
            .is_none_or(|pic| pic.bytes.len() != first)
        {
            return Err(Fault::Invalid);
        }
        return Ok(payload);
    }
    let html = length(7)?;
    if first == 0
        || first > FORMAT_LIMIT
        || html > FORMAT_LIMIT
        || (!expected.html && html != 0)
        || TEXT_HEAD + first + html != data.len()
    {
        return Err(Fault::Invalid);
    }
    let parse = |s: &[u8]| {
        if s.contains(&0) {
            return Err(Fault::Invalid);
        }
        std::str::from_utf8(s)
            .map(str::to_owned)
            .map_err(|_| Fault::Invalid)
    };
    Ok(Payload {
        text: parse(&data[TEXT_HEAD..TEXT_HEAD + first])?,
        html: expected
            .html
            .then(|| parse(&data[TEXT_HEAD + first..]))
            .transpose()?,
        image: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decode_plain(bytes: &[u8], html: bool) -> Result<Payload, Fault> {
        decode_response(bytes, &Meta { html, ..sample() })
    }
    fn sample() -> Meta {
        Meta {
            generation: 42,
            origin: Origin::Inferred("编辑器.exe".into()),
            sensitive: false,
            own: false,
            text: true,
            html: true,
            image: None,
            complete: false,
        }
    }

    fn picture_meta(kind: ImageKind) -> Meta {
        Meta {
            text: false,
            html: false,
            image: Some(kind),
            ..sample()
        }
    }

    fn picture_bytes(kind: ImageKind) -> Vec<u8> {
        match kind {
            ImageKind::Png => {
                let mut data = Vec::new();
                let mut encoder = png::Encoder::new(&mut data, 1, 1);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&[1, 2, 3, 255])
                    .unwrap();
                data
            }
            ImageKind::Dib | ImageKind::DibV5 => {
                let header: u32 = if kind == ImageKind::Dib { 40 } else { 124 };
                let mut data = vec![0; header as usize + 256 * 65 * 4];
                for (offset, word) in [(0, header), (4, 256), (8, 65), (12, 32 << 16 | 1)] {
                    data[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
                }
                data
            }
            ImageKind::Tiff => unreachable!(),
        }
    }

    #[test]
    fn a_picture_grant_transports_only_its_one_canonical_representation() {
        for image in [ImageKind::Png, ImageKind::Dib, ImageKind::DibV5] {
            let meta = picture_meta(image);
            let grant = request(11, 12, &meta).unwrap();
            assert_eq!(decode_request(&grant).unwrap().metadata, meta);
            assert_eq!(max_reply(&meta), Ok(IMAGE_BYTES + IMAGE_HEAD));
            let data = Payload::picture(image, picture_bytes(image)).unwrap();
            let frame = response(Ok(data.clone()));
            assert!(decode_response(&frame, &meta).unwrap() == data);
            if image != ImageKind::Png {
                assert!(frame.len() > 64 * 1024);
            }
            for len in [0, 1, 2, 3, 4, 5, 6, 7, frame.len() - 1] {
                assert!(decode_response(&frame[..len], &meta).is_err());
            }
            for other in [ImageKind::Png, ImageKind::Dib, ImageKind::DibV5] {
                if other != image {
                    assert!(decode_response(&frame, &picture_meta(other)).is_err());
                }
            }
            assert!(decode_response(&frame, &sample()).is_err());
            assert!(decode_response(&response(Ok(Payload::plain("text"))), &meta).is_err());
            let mut altered = frame.clone();
            altered[3..7].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(decode_response(&altered, &meta).is_err());
            // A matching frame length does not authorize bytes after IEND
            // or the last aligned DIB row.
            let mut padded = frame;
            padded.push(0);
            let len = (padded.len() - IMAGE_HEAD) as u32;
            padded[3..7].copy_from_slice(&len.to_le_bytes());
            assert!(decode_response(&padded, &meta).is_err());
        }
    }

    #[test]
    fn unsupported_carriers_and_mixed_frames_do_not_expand_the_requested_budget() {
        let meta = picture_meta(ImageKind::Dib);
        for invalid in [
            Meta {
                text: true,
                ..meta.clone()
            },
            Meta {
                html: true,
                ..meta.clone()
            },
            Meta {
                image: None,
                ..meta.clone()
            },
            picture_meta(ImageKind::Tiff),
        ] {
            assert!(request(11, 12, &invalid).is_err());
            assert!(max_reply(&invalid).is_err());
        }
        let mut grant = request(11, 12, &meta).unwrap();
        for flags in [0, TEXT | DIB, PNG | DIB_V5, 255] {
            grant[25] = flags;
            assert!(decode_request(&grant).is_err());
        }
        let mut mixed = Payload::picture(ImageKind::Dib, picture_bytes(ImageKind::Dib)).unwrap();
        mixed.html = Some("<b>ignored</b>".into());
        assert_eq!(
            response(Ok(mixed.clone())),
            [VERSION, code(Fault::Unsupported)]
        );
        mixed.html = None;
        mixed.text = "ignored".into();
        assert_eq!(response(Ok(mixed)), [VERSION, code(Fault::Unsupported)]);
        assert_eq!(max_reply(&sample()), Ok(TEXT_HEAD + 2 * FORMAT_LIMIT));
        assert_eq!(
            max_reply(&Meta {
                html: false,
                ..sample()
            }),
            Ok(TEXT_HEAD + FORMAT_LIMIT)
        );
    }

    #[test]
    fn one_exact_request_binds_version_source_and_both_windows() {
        let m = sample();
        let bytes = request(11, 12, &m).unwrap();
        for n in 0..bytes.len() {
            assert!(decode_request(&bytes[..n]).is_err())
        }
        let r = decode_request(&bytes).unwrap();
        assert_eq!((r.parent, r.owner), (11, 12));
        assert_eq!(r.metadata, m);
        for (offset, bad) in [(24, 0), (25, 2), (26, 0), (27, 0xff), (28, 0xff), (29, 0)] {
            let mut altered = bytes.clone();
            altered[offset] = bad;
            assert!(decode_request(&altered).is_err());
        }
        let mut invalid = bytes.clone();
        invalid.push(1);
        assert!(decode_request(&invalid).is_err());
        assert!(request(11, 11, &m).is_err());
        assert!(
            request(
                11,
                12,
                &Meta {
                    sensitive: true,
                    ..sample()
                }
            )
            .is_err()
        );
        assert!(
            request(
                11,
                12,
                &Meta {
                    generation: 0,
                    ..sample()
                }
            )
            .is_err()
        );
        assert!(
            request(
                11,
                12,
                &Meta {
                    origin: Origin::Verified("other".into()),
                    ..sample()
                }
            )
            .is_err()
        );
        assert!(
            request(
                11,
                12,
                &Meta {
                    origin: Origin::Inferred("x".repeat(MAX_REQUEST)),
                    ..sample()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn missing_owner_cannot_claim_a_source_or_replace_the_parent() {
        let mut m = sample();
        assert!(request(11, 0, &m).is_err());
        let mut frame = request(11, 12, &m).unwrap();
        frame[8..16].fill(0);
        assert!(decode_request(&frame).is_err());
        m.origin = Origin::Unknown;
        assert!(request(0, 12, &m).is_err());
        let shortest = request(11, 0, &m).unwrap();
        assert_eq!(shortest.len(), GRANT);
        assert_eq!(decode_request(&shortest).unwrap().metadata, m);
    }

    #[test]
    fn grants_bound_the_source_in_bytes_and_use_win32_generations() {
        let mut m = sample();
        m.generation = u32::MAX.into();
        let max = MAX_REQUEST - GRANT;
        m.origin = Origin::Inferred(format!("{}界", "x".repeat(max - 3)));
        let full = request(11, 12, &m).unwrap();
        assert_eq!(full.len(), MAX_REQUEST);
        assert_eq!(decode_request(&full).unwrap().metadata, m);
        m.generation += 1;
        assert_eq!(request(11, 12, &m).err(), Some(Fault::Invalid));
        m.generation = 1;
        m.origin = Origin::Inferred("x".repeat(max + 1));
        assert_eq!(request(11, 12, &m).err(), Some(Fault::TooLarge));
    }

    #[test]
    fn a_status_never_yields_data_even_with_a_success_prefix_or_trailing_bytes() {
        for status in 0..=u8::MAX {
            assert!(decode_plain(&[VERSION, status], false).is_err());
            assert!(decode_plain(&[VERSION, status, 0], true).is_err());
        }
        let mut frame = response(Ok(Payload::plain("fixture")));
        frame[1] = code(Fault::Expired);
        assert!(decode_plain(&frame, false).is_err());
    }

    #[test]
    fn codec_accepts_full_frames_across_64_kib_and_rejects_truncation() {
        // Encoding contract only. The Windows integration probe exercises OS I/O.
        for size in [65_535, 65_536, 65_537, 131_073] {
            let data = Payload::plain("x".repeat(size - TEXT_HEAD));
            let frame = response(Ok(data.clone()));
            assert_eq!(frame.len(), size);
            assert!(decode_plain(&frame, false).unwrap() == data);
            assert!(decode_plain(&frame[..size - 1], false).is_err());
        }
    }

    #[test]
    fn all_frames_are_length_delimited_and_utf8_checked() {
        for html in [None, Some(String::new()), Some("<b>示例</b>".into())] {
            let data = Payload {
                text: "多行\n🌿".into(),
                html,
                image: None,
            };
            let expected = data.html.is_some();
            let buf = response(Ok(data.clone()));
            assert!(decode_plain(&buf, expected).unwrap() == data);
            assert!(decode_plain(&buf, !expected).is_err());
            for len in 0..buf.len() {
                assert!(decode_plain(&buf[..len], expected).is_err())
            }
            for (offset, bad) in [(0, 0), (1, 0xff), (4, 0xff), (9, 0x7f), (11, 0), (12, 255)] {
                let mut altered = buf.clone();
                altered[offset] = bad;
                assert!(decode_plain(&altered, expected).is_err());
            }
            let mut extra = buf;
            extra.push(0);
            assert!(decode_plain(&extra, expected).is_err());
        }
    }
    #[test]
    fn failures_never_turn_into_partial_data_and_limits_are_per_format() {
        for e in [
            Fault::Busy,
            Fault::Changed,
            Fault::ReadDenied,
            Fault::ReadStalled,
            Fault::Expired,
            Fault::Denied,
            Fault::Sensitive,
            Fault::Unsupported,
            Fault::TooLarge,
            Fault::Unavailable,
            Fault::Invalid,
        ] {
            assert_eq!(decode_plain(&response(Err(e)), false).err(), Some(e));
        }
        let payload = Payload {
            text: "t".repeat(FORMAT_LIMIT),
            html: Some("h".repeat(FORMAT_LIMIT)),
            image: None,
        };
        let buf = response(Ok(payload.clone()));
        assert!(buf.len() <= MAX_REPLY);
        assert!(decode_plain(&buf, true).unwrap() == payload);
        let invalid = response(Ok(Payload::plain("q".repeat(FORMAT_LIMIT + 1))));
        assert_eq!(decode_plain(&invalid, false).err(), Some(Fault::TooLarge));
    }
}
