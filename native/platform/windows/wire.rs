//! A CF_HTML record is a byte-addressed envelope. Never keep its SourceURL,
//! HTML context, or adjacent data as part of the user's selected fragment.

/// The caller limits GlobalSize before exposing the read-only block.
pub(super) fn decode_text(block: &[u8]) -> Option<String> {
    let mut units = Vec::with_capacity(block.len() / 2);
    for &pair in block.as_chunks::<2>().0 {
        let unit = u16::from_le_bytes(pair);
        if unit == 0 {
            return String::from_utf16(&units).ok();
        }
        units.push(unit);
    }
    None
}

/// Offsets are bytes, even for Chinese or non-BMP characters. Only a short
/// ASCII header is searched. Reject offsets pointing back into the header.
pub(super) fn decode_fragment(block: &[u8]) -> Option<String> {
    let prefix = block.get(..block.len().min(4096))?;
    let mut html_start = None;
    let mut html_end = None;
    let mut start = None;
    let mut end = None;
    let mut position = 0;
    for raw in prefix.split_inclusive(|b| *b == b'\n') {
        if !raw.ends_with(b"\n") {
            return None;
        }
        position += raw.len();
        let line = std::str::from_utf8(raw).ok()?.trim_end();
        let (key, value) = line.split_once(':')?;
        let field = match key {
            "StartHTML" => &mut html_start,
            "EndHTML" => &mut html_end,
            "StartFragment" => &mut start,
            "EndFragment" => &mut end,
            _ => continue,
        };
        if field.is_some() {
            return None;
        }
        *field = Some(value.trim().parse::<usize>().ok()?);
        if let (Some(open), Some(close), Some(a), Some(b)) = (html_start, html_end, start, end) {
            if open < position || a < open || b < a || close < b || close > block.len() {
                return None;
            }
            let fragment = block.get(a..b)?;
            if fragment.contains(&0) {
                return None;
            }
            return std::str::from_utf8(fragment).ok().map(str::to_owned);
        }
    }
    None
}

/// The fixed-width decimal fields are wide enough for the application limit.
pub(super) fn encode_fragment(fragment: &str) -> Vec<u8> {
    const OPEN: &str = "<html><body><!--StartFragment-->";
    const CLOSE: &str = "<!--EndFragment--></body></html>";
    fn header(a: usize, b: usize, c: usize, d: usize) -> String {
        format!(
            "Version:1.0\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n"
        )
    }
    let a = header(0, 0, 0, 0).len();
    let c = a + OPEN.len();
    let d = c + fragment.len();
    let b = d + CLOSE.len();
    let mut bytes = header(a, b, c, d).into_bytes();
    bytes.reserve(b - a + 1);
    bytes.extend_from_slice(OPEN.as_bytes());
    bytes.extend_from_slice(fragment.as_bytes());
    bytes.extend_from_slice(CLOSE.as_bytes());
    bytes.push(0);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_stops_at_utf16_nul_and_rejects_malformed_blocks() {
        let raw: Vec<u8> = "中文🦀\r\n\0not copied"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_text(&raw).as_deref(), Some("中文🦀\r\n"));
        assert_eq!(decode_text(&[1, 0, 4]), None);
        assert_eq!(decode_text(&[0, 0xd8, 0, 0]), None);
        assert_eq!(decode_text(&[]), None);
    }

    #[test]
    fn html_uses_byte_offsets_and_keeps_only_the_fragment() {
        for fragment in ["", "<em>示例 👌</em>", "a\r\nb"] {
            let mut bytes = encode_fragment(fragment);
            bytes.extend_from_slice(b"neighbor");
            assert_eq!(decode_fragment(&bytes).as_deref(), Some(fragment));
        }
    }

    #[test]
    fn html_rejects_offsets_outside_html_context() {
        let mut bytes = encode_fragment("z");
        let line = b"StartFragment:";
        let from = bytes.windows(line.len()).position(|s| s == line).unwrap() + line.len();
        bytes[from..from + 10].copy_from_slice(b"0000000001");
        assert!(decode_fragment(&bytes).is_none());
        let mut bytes = encode_fragment("abc");
        bytes.truncate(bytes.len() - 2);
        assert!(decode_fragment(&bytes).is_none());
    }

    #[test]
    fn html_rejects_truncated_utf8_and_embedded_nul() {
        for damaged in [0, 0xff] {
            let mut bytes = encode_fragment("aaa");
            let at = bytes.windows(3).position(|s| s == b"aaa").unwrap();
            bytes[at] = damaged;
            assert!(decode_fragment(&bytes).is_none());
        }
    }

    #[test]
    fn invalid_html_offsets_do_not_expose_the_header_or_invalid_utf8() {
        for bad in [
            b"StartFragment:0\nEndFragment:1\n".as_slice(),
            b"StartFragment:32\nEndFragment:99999\n",
            b"StartFragment:1000\nEndFragment:42\n",
            b"StartFragment:32\nEndFragment:33\n\xef",
            b"StartFragment:32\nEndFragment:33\n\0",
            b"Version:1.0\r\n",
        ] {
            assert_eq!(decode_fragment(bad), None);
        }
    }
}
