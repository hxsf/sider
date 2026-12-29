//! One bounded request and one bounded response. No paths, policy literals,
//! targets, diagnostics, clipboard history or write instructions cross this
//! boundary. The first eight request bytes identify the parent's owner HWND.
use crate::platform::{FORMAT_LIMIT, Fault, Meta, Origin, Payload};

pub(crate) const MAX_REQUEST: usize = 2048;
pub(crate) const MAX_REPLY: usize = FORMAT_LIMIT * 2 + 64;
const VERSION: u8 = 1;
const GRANT: usize = 28;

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
    if !m.text || m.complete || matches!(m.origin, Origin::Verified(_)) {
        return Err(Fault::Unsupported);
    }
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
    bytes.extend([VERSION, u8::from(m.html)]);
    bytes.extend((source.len() as u16).to_le_bytes());
    bytes.extend_from_slice(source);
    Ok(bytes)
}

pub(crate) fn decode_request(bytes: &[u8]) -> Result<Request, Fault> {
    if !(GRANT..=MAX_REQUEST).contains(&bytes.len())
        || bytes[24] != VERSION
        || bytes[25] > 1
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
        text: true,
        html: bytes[25] != 0,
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
    if data.text.len() > FORMAT_LIMIT || data.html.as_ref().is_some_and(|s| s.len() > FORMAT_LIMIT)
    {
        return vec![VERSION, code(Fault::TooLarge)];
    }
    let mut bytes = Vec::with_capacity(10 + data.size());
    bytes.extend([VERSION, 0]);
    bytes.extend((data.text.len() as u32).to_le_bytes());
    bytes.extend(
        data.html
            .as_ref()
            .map_or(u32::MAX, |v| v.len() as u32)
            .to_le_bytes(),
    );
    bytes.extend(data.text.as_bytes());
    if let Some(html) = data.html {
        bytes.extend(html.as_bytes())
    }
    bytes
}

pub(crate) fn decode_response(data: &[u8], expect_html: bool) -> Result<Payload, Fault> {
    if data.len() == 2 && data[0] == VERSION {
        return Err(fault(data[1]));
    }
    if !(10..=MAX_REPLY).contains(&data.len()) || data[..2] != [VERSION, 0] {
        return Err(Fault::Invalid);
    }
    let size = |offset| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
    let text = size(2) as usize;
    let html = (size(6) != u32::MAX).then(|| size(6) as usize);
    if text == 0
        || text > FORMAT_LIMIT
        || html.is_some_and(|v| v > FORMAT_LIMIT)
        || html.is_some() != expect_html
        || 10 + text + html.unwrap_or_default() != data.len()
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
        text: parse(&data[10..10 + text])?,
        html: html.map(|_| parse(&data[10 + text..])).transpose()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Meta {
        Meta {
            generation: 42,
            origin: Origin::Inferred("编辑器.exe".into()),
            sensitive: false,
            own: false,
            text: true,
            html: true,
            complete: false,
        }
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
            assert!(decode_response(&[VERSION, status], false).is_err());
            assert!(decode_response(&[VERSION, status, 0], true).is_err());
        }
        let mut frame = response(Ok(Payload::plain("fixture")));
        frame[1] = code(Fault::Expired);
        assert!(decode_response(&frame, false).is_err());
    }

    #[test]
    fn codec_accepts_full_frames_across_64_kib_and_rejects_truncation() {
        // Encoding contract only. The Windows integration probe exercises OS I/O.
        for size in [65_535, 65_536, 65_537, 131_073] {
            let data = Payload::plain("x".repeat(size - 10));
            let frame = response(Ok(data.clone()));
            assert_eq!(frame.len(), size);
            assert!(decode_response(&frame, false).unwrap() == data);
            assert!(decode_response(&frame[..size - 1], false).is_err());
        }
    }

    #[test]
    fn all_frames_are_length_delimited_and_utf8_checked() {
        for html in [None, Some(String::new()), Some("<b>示例</b>".into())] {
            let data = Payload {
                text: "多行\n🌿".into(),
                html,
            };
            let expected = data.html.is_some();
            let buf = response(Ok(data.clone()));
            assert!(decode_response(&buf, expected).unwrap() == data);
            assert!(decode_response(&buf, !expected).is_err());
            for len in 0..buf.len() {
                assert!(decode_response(&buf[..len], expected).is_err())
            }
            for (offset, bad) in [(0, 0), (1, 0xff), (4, 0xff), (9, 0x7f), (10, 0), (11, 255)] {
                let mut altered = buf.clone();
                altered[offset] = bad;
                assert!(decode_response(&altered, expected).is_err());
            }
            let mut extra = buf;
            extra.push(0);
            assert!(decode_response(&extra, expected).is_err());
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
            assert_eq!(decode_response(&response(Err(e)), false).err(), Some(e));
        }
        let payload = Payload {
            text: "t".repeat(FORMAT_LIMIT),
            html: Some("h".repeat(FORMAT_LIMIT)),
        };
        let buf = response(Ok(payload.clone()));
        assert!(buf.len() <= MAX_REPLY);
        assert!(decode_response(&buf, true).unwrap() == payload);
        let invalid = response(Ok(Payload::plain("q".repeat(FORMAT_LIMIT + 1))));
        assert_eq!(
            decode_response(&invalid, false).err(),
            Some(Fault::TooLarge)
        );
    }
}
