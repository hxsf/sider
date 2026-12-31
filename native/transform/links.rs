//! F23. Inspect one absolute HTTP(S) link without resolving a host, following
//! redirects or reserializing its components. On Skip the caller keeps the input.
//! Signature detection is conservative, not a guarantee for custom schemes.
use std::net::{Ipv4Addr, Ipv6Addr};

const MAX_BYTES: usize = 16 * 1024;
const MAX_FIELDS: usize = 256;

// Explicit names only. An unfamiliar utm_* key or a generic "ref", "source"
// or "id" may carry application data.
const TRACKING: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "utm_source_platform",
    "utm_creative_format",
    "utm_marketing_tactic",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "fbclid",
    "msclkid",
    "ttclid",
    "mc_cid",
    "mc_eid",
];

#[derive(Clone, PartialEq, Eq)]
pub struct Parameter {
    /// Zero-based position among all original query fields, including repeats.
    pub index: usize,
    /// Both display strings use the original escaping. No form decoding.
    pub name: String,
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    Unsupported,
    Ambiguous,
    Signed,
    TooLarge,
    SelectionChanged,
}

impl Skip {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unsupported => "仅支持完整的 HTTP 或 HTTPS 链接，已保留原文",
            Self::Ambiguous => "链接解析有歧义，已保留原文",
            Self::Signed => "疑似签名链接，已保留原文",
            Self::TooLarge => "链接过长或参数过多，已保留原文",
            Self::SelectionChanged => "参数选择已变化，请重新核对",
        }
    }
}

fn signed(key: &str) -> bool {
    matches!(
        key,
        "sig"
            | "sign"
            | "signature"
            | "hmac"
            | "auth_key"
            | "authkey"
            | "token"
            | "access_token"
            | "oauth_signature_method"
            | "awsaccesskeyid"
            | "googleaccessid"
            | "ossaccesskeyid"
            | "key-pair-id"
            | "q-sign-algorithm"
            | "txsecret"
            | "wssecret"
            | "hdnts"
            | "hdnea"
    ) || key.ends_with("-signature")
        || key.ends_with("_signature")
        || key.starts_with("x-amz-")
        || key.starts_with("x-goog-")
        || key.starts_with("x-oss-")
}

fn valid_authority(value: &str) -> bool {
    let valid_port = |s: &str| {
        s.bytes().all(|c| c.is_ascii_digit()) && s.parse::<u16>().is_ok_and(|port| port != 0)
    };
    if let Some(rest) = value.strip_prefix('[') {
        return rest.split_once(']').is_some_and(|(host, suffix)| {
            host.parse::<Ipv6Addr>().is_ok()
                && (suffix.is_empty() || suffix.strip_prefix(':').is_some_and(valid_port))
        });
    }
    let (host, port) = value
        .split_once(':')
        .map_or((value, None), |(h, p)| (h, Some(p)));
    if port.is_some_and(|p| !valid_port(p)) {
        return false;
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    // Avoid treating shortened or differently based IPv4 spellings as DNS.
    let last = host.rsplit('.').next().unwrap_or_default();
    if last.bytes().all(|b| b.is_ascii_digit()) || last.to_ascii_lowercase().starts_with("0x") {
        return host.parse::<Ipv4Addr>().is_ok();
    }
    host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

// Compare decoded names only. Encoded delimiters, a second escaping layer,
// ambiguous form names and malformed escapes must not hide a signature.
fn removable(name: &str) -> Result<bool, Skip> {
    let mut bytes = name.bytes();
    let mut key = Vec::with_capacity(name.len());
    while let Some(byte) = bytes.next() {
        let b = if byte == b'%' {
            let mut digit = || {
                bytes
                    .next()
                    .and_then(|b| (b as char).to_digit(16))
                    .ok_or(Skip::Ambiguous)
            };
            (digit()? * 16 + digit()?) as u8
        } else {
            byte
        };
        key.push(b.to_ascii_lowercase());
    }
    let key = std::str::from_utf8(&key).map_err(|_| Skip::Ambiguous)?;
    if key.is_empty()
        || key.contains(['&', '=', '+', ';', '?', '#', '%'])
        || key.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(Skip::Ambiguous);
    }
    if signed(key.split('[').next().unwrap_or_default()) {
        return Err(Skip::Signed);
    }
    Ok(TRACKING.contains(&key))
}

struct Field<'a> {
    raw: &'a str,
    remove: bool,
}

struct Link<'a> {
    base: &'a str,
    fields: Vec<Field<'a>>,
    fragment: &'a str,
}

fn parse(input: &str) -> Result<Link<'_>, Skip> {
    if input.len() > MAX_BYTES {
        return Err(Skip::TooLarge);
    }
    if input.contains(['\\', '"', '<', '>'])
        || input.chars().any(|c| c.is_whitespace() || c.is_control())
        || input.match_indices('%').any(|(i, _)| {
            !input
                .as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|p| p.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return Err(Skip::Ambiguous);
    }
    let (before_hash, fragment) = input.split_at(input.find('#').unwrap_or(input.len()));
    let (base, query) = before_hash.split_once('?').unwrap_or((before_hash, ""));
    let (scheme, rest) = base.split_once("://").ok_or(Skip::Unsupported)?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return Err(Skip::Unsupported);
    }
    let authority = rest.split_once('/').map_or(rest, |(host, _)| host);
    // Reject credentials, alternate separators and unescaped nested links.
    if !valid_authority(authority) || query.contains([';', '?']) || query.contains("://") {
        return Err(Skip::Ambiguous);
    }
    let mut fields = Vec::new();
    if !query.is_empty() {
        for raw in query.split('&') {
            if fields.len() == MAX_FIELDS {
                return Err(Skip::TooLarge);
            }
            let name = raw.split_once('=').map_or(raw, |(key, _)| key);
            fields.push(Field {
                raw,
                remove: removable(name)?,
            });
        }
    }
    Ok(Link {
        base,
        fields,
        fragment,
    })
}

pub fn inspect(input: &str) -> Result<Vec<Parameter>, Skip> {
    Ok(parse(input)?
        .fields
        .into_iter()
        .enumerate()
        .filter(|(_, field)| field.remove)
        .map(|(index, field)| {
            let (name, value) = field.raw.split_once('=').unwrap_or((field.raw, ""));
            Parameter {
                index,
                name: name.to_owned(),
                value: value.to_owned(),
            }
        })
        .collect())
}

/// Keep specific occurrences offered by inspect on this same immutable input.
pub fn clean(input: &str, keep: &[usize]) -> Result<String, Skip> {
    let mut link = parse(input)?;
    for &index in keep {
        let Some(field) = link.fields.get_mut(index).filter(|f| f.remove) else {
            return Err(Skip::SelectionChanged);
        };
        field.remove = false;
    }
    if !link.fields.iter().any(|field| field.remove) {
        return Ok(input.to_owned());
    }
    let mut output = String::with_capacity(input.len());
    output.push_str(link.base);
    let mut delimiter = '?';
    for field in link.fields {
        if !field.remove {
            output.push(delimiter);
            output.push_str(field.raw);
            delimiter = '&';
        }
    }
    output.push_str(link.fragment);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t22_retains_original_octets_and_query_order() {
        let url = "HTTPS://Example.org:8443/指南%2f?id=42&utm_source=newsletter&id=7&flag&empty=&v=a+b%20%2F%26%3d%23#install?utm_medium=y";
        let items = inspect(url).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].index, 1);
        assert_eq!(items[0].name, "utm_source");
        assert_eq!(items[0].value, "newsletter");
        assert_eq!(
            clean(url, &[]).unwrap(),
            "HTTPS://Example.org:8443/指南%2f?id=42&id=7&flag&empty=&v=a+b%20%2F%26%3d%23#install?utm_medium=y"
        );
        assert_eq!(clean(url, &[1]).unwrap(), url);
    }

    #[test]
    fn decisions_are_per_occurrence_in_the_original_query() {
        let input = "http://[::1]:8080/?utm_source=&id=&utm_source=a=b&%75TM_medium=%2F+中#top";
        let rows = inspect(input).unwrap();
        let display = rows
            .iter()
            .map(|e| (e.index, e.name.as_str(), e.value.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            display,
            [
                (0, "utm_source", ""),
                (2, "utm_source", "a=b"),
                (3, "%75TM_medium", "%2F+中")
            ]
        );
        assert_eq!(
            clean(input, &[2]).unwrap(),
            "http://[::1]:8080/?id=&utm_source=a=b#top"
        );
        assert_eq!(
            clean(input, &[3, 0]).unwrap(),
            "http://[::1]:8080/?utm_source=&id=&%75TM_medium=%2F+中#top"
        );
        assert_eq!(clean(input, &[0, 2, 3]).unwrap(), input);
        for stale in [&[1][..], &[0, 0], &[usize::MAX]] {
            assert_eq!(clean(input, stale), Err(Skip::SelectionChanged));
        }
    }

    #[test]
    fn only_named_fields_are_removed_and_only_an_emptied_query_loses_its_marker() {
        for original in [
            "https://example.org?#top",
            "https://example.org/#/?utm_source=test",
            "https://example.org/?ref=x&source=y&utm_internal=z&my_fbclid=3&signature_hint=v",
        ] {
            assert!(inspect(original).unwrap().is_empty());
            assert_eq!(clean(original, &[]).unwrap(), original);
        }
        assert_eq!(
            clean("https://127.0.0.1?gclid=abc&fbclid=x&utm_campaign=c#s", &[]).unwrap(),
            "https://127.0.0.1#s"
        );
        assert_eq!(
            clean("https://e.test/a?x=sig=abc&gclid=a#sig=value", &[]).unwrap(),
            "https://e.test/a?x=sig=abc#sig=value"
        );
    }

    #[test]
    fn a_signature_anywhere_in_the_query_stops_even_partial_cleanup() {
        for key in [
            "X-Amz-Signature",
            "X-Goog-Credential",
            "Signature",
            "sig",
            "s%49g",
            "%58-amz-SignedHeaders",
            "oauth_signature",
            "q-signature",
            "auth_key",
            "Key-Pair-Id",
            "sig[]",
            "hmac",
            "token",
        ] {
            let url = format!("https://e.test/x?utm_source=y&id=1&{key}=");
            assert!(matches!(inspect(&url), Err(Skip::Signed)));
            assert_eq!(clean(&url, &[]), Err(Skip::Signed));
            assert_eq!(clean(&url, &[0]), Err(Skip::Signed));
        }
    }

    #[test]
    fn ambiguous_input_is_never_partially_rewritten() {
        for url in [
            "//e.test?utm_source=x",
            "file:///test?utm_source=x",
            "https://?utm_source=x",
            "https://user@e.test?utm_source=x",
            "https://a..b?utm_source=x",
            "https://[bad]:40?utm_source=x",
            "https://e.test:65536?utm_source=x",
            "https://127.1?utm_source=x",
            "https://e.test\\x?utm_source=x",
            "https://e.test?utm_source=x\ntrailing",
            "https://e.test?utm_source=x&=test",
            "https://e.test?utm_source=x&&id=y",
            "https://e.test?utm_source=x;id=1",
            "https://e.test?utm_source=x&amp;id=1",
            "https://e.test?utm_source=x&next=https://other.test",
            "https://e.test?utm_source=x&next=a?b=c",
            "https://e.test?utm_source=x&%2573ig=z",
            "https://e.test?utm_source=x&x%26sig=z",
            "https://e.test?utm_source=x&broken=%2",
            "https://e.test?utm_source=x#bad%z1",
        ] {
            assert!(inspect(url).is_err());
            assert!(clean(url, &[]).is_err());
        }
    }

    #[test]
    fn length_and_field_budgets_are_inclusive_without_truncation() {
        let base = "https://e.test?utm_source=";
        let exact = format!("{base}{}", "a".repeat(MAX_BYTES - base.len()));
        assert_eq!(clean(&exact, &[]).unwrap(), "https://e.test");
        assert_eq!(clean(&(exact + "a"), &[]), Err(Skip::TooLarge));
        let fields = format!("{base}x{}", "&id=1".repeat(MAX_FIELDS - 1));
        assert_eq!(inspect(&fields).unwrap().len(), 1);
        assert!(matches!(inspect(&(fields + "&b")), Err(Skip::TooLarge)));
    }
}
