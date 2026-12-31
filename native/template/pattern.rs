//! A template is parsed once. Values are inserted as data, never interpreted
//! as more placeholders. The caller owns the date and all invocation state.
use std::net::{Ipv4Addr, Ipv6Addr};

const BODY_LIMIT: usize = 16 * 1024;
const FIELD_LIMIT: usize = 4 * 1024;
const TEXT_LIMIT: usize = 2 * 1024 * 1024;
const FIELD_COUNT: usize = 12;
const SLOT_COUNT: usize = 128;
const SYNTAX: &str = "请检查双花括号和占位符格式";
const MISMATCH: &str = "同名字段的格式、必填性和默认值必须一致";
const URL_ERROR: &str = "网址需要完整的 HTTP 或 HTTPS 链接";
const OUTPUT_LIMIT: &str = "模板结果超过 2 MiB，请缩短内容";

#[derive(Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub required: bool,
    pub default: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Plain,
    Markdown,
    Url,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Input,
    Date,
    Custom(usize),
}

#[derive(Clone)]
enum Part {
    Literal(String),
    Slot(Source, Format),
}

#[derive(Clone)]
pub struct Pattern {
    fields: Vec<Field>,
    parts: Vec<Part>,
}

fn invalid_text(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

fn slot(raw: &str, fields: &mut Vec<Field>) -> Result<(Source, Format), &'static str> {
    let (decl, format) = match raw.split_once('|') {
        None => (raw, Format::Plain),
        Some((decl, "md")) => (decl, Format::Markdown),
        Some((decl, "url")) => (decl, Format::Url),
        _ => return Err("仅支持 |md 和 |url 格式"),
    };
    if decl.contains(['{', '}']) || decl.chars().any(char::is_control) {
        return Err(SYNTAX);
    }
    let (name, required, default) = if let Some((name, value)) = decl.split_once('=') {
        if value.trim().is_empty() || value.starts_with('=') {
            return Err("请填写有效的默认值，允许留空请用问号");
        }
        if value.len() > FIELD_LIMIT {
            return Err("字段默认值超过 4 KiB");
        }
        (name, false, Some(value))
    } else if let Some(name) = decl.strip_suffix('?') {
        (name, false, None)
    } else {
        (decl, true, None)
    };
    let mut chars = name.chars();
    if !chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        || !chars.all(|c| c.is_alphanumeric() || c == '_')
        || name.chars().count() > 64
    {
        return Err("字段名限 1 至 64 个字母、汉字、数字或下划线，不能以数字开头");
    }
    match name {
        "日期" | "内容" if !required => return Err("日期与内容不能设置可选标记或默认值"),
        "日期" if format != Format::Plain => return Err("日期不支持格式修饰"),
        "日期" => return Ok((Source::Date, format)),
        "内容" => return Ok((Source::Input, format)),
        _ => (),
    }

    let index = if let Some(i) = fields.iter().position(|f| f.name == name) {
        if fields[i].required != required || fields[i].default.as_deref() != default {
            return Err(MISMATCH);
        }
        i
    } else {
        if fields.len() == FIELD_COUNT {
            return Err("模板最多使用 12 个自定义字段");
        }
        if format == Format::Url
            && let Some(value) = default
        {
            validate_url(value)?;
        }
        fields.push(Field {
            name: name.to_owned(),
            required,
            default: default.map(str::to_owned),
        });
        fields.len() - 1
    };
    Ok((Source::Custom(index), format))
}

pub fn parse(body: &str) -> Result<Pattern, &'static str> {
    if body.len() > BODY_LIMIT {
        return Err("模板定义超过 16 KiB");
    }
    if body.trim().is_empty() || invalid_text(body) {
        return Err("请填写有效的模板正文");
    }
    let mut pattern = Pattern {
        fields: Vec::new(),
        parts: Vec::new(),
    };
    let mut rest = body;
    let mut slots = 0;
    loop {
        let (literal, after) = rest
            .split_once("{{")
            .map_or((rest, None), |(a, b)| (a, Some(b)));
        if literal.contains("}}") {
            return Err(SYNTAX);
        }
        if !literal.is_empty() {
            pattern.parts.push(Part::Literal(literal.to_owned()));
        }
        let Some(after) = after else { break };
        slots += 1;
        if slots > SLOT_COUNT {
            return Err("模板最多使用 128 个占位符");
        }
        let (raw, next) = after.split_once("}}").ok_or(SYNTAX)?;
        if next.starts_with('}') {
            return Err(SYNTAX);
        }
        let (source, format) = slot(raw, &mut pattern.fields)?;
        if pattern
            .parts
            .iter()
            .any(|p| matches!(p, Part::Slot(prev, kind) if *prev == source && *kind != format))
        {
            return Err(MISMATCH);
        }
        pattern.parts.push(Part::Slot(source, format));
        rest = next;
    }
    Ok(pattern)
}

impl Pattern {
    /// One definition per custom field in first occurrence order.
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    pub fn needs_input(&self) -> bool {
        self.parts
            .iter()
            .any(|p| matches!(p, Part::Slot(Source::Input, _)))
    }

    pub fn render(
        &self,
        input: &str,
        date: &str,
        values: &[Option<String>],
    ) -> Result<String, &'static str> {
        if input.len() > TEXT_LIMIT {
            return Err("上一步内容超过 2 MiB");
        }
        if self.needs_input() && (input.is_empty() || invalid_text(input)) {
            return Err("请先提供有效内容");
        }
        if values.len() != self.fields.len() {
            return Err("模板字段已变化，请重新填写");
        }
        let mut filled = Vec::with_capacity(values.len());
        for (field, supplied) in self.fields.iter().zip(values) {
            // An explicit empty string overrides a default.
            let value = supplied
                .as_deref()
                .or(field.default.as_deref())
                .unwrap_or("");
            if value.len() > FIELD_LIMIT {
                return Err("单个字段超过 4 KiB");
            }
            if field.required && value.trim().is_empty() {
                return Err("请填写全部必填字段，不能只输入空白");
            }
            if value.chars().any(char::is_control) {
                return Err("字段不能包含换行或控制字符");
            }
            filled.push(value);
        }
        let mut output = String::new();
        for part in &self.parts {
            match part {
                Part::Literal(text) => append(&mut output, text)?,
                Part::Slot(Source::Date, _) => {
                    if !valid_date(date) {
                        return Err("本次日期无效，请重新打开模板");
                    }
                    append(&mut output, date)?;
                }
                Part::Slot(Source::Input, format) => substitute(&mut output, input, *format)?,
                Part::Slot(Source::Custom(i), format) => {
                    substitute(&mut output, filled[*i], *format)?
                }
            }
        }
        Ok(output)
    }
}

fn valid_date(date: &str) -> bool {
    if date.len() != 10
        || !date.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 4 | 7) {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return false;
    }
    let year = date[..4].parse::<u16>().unwrap();
    let month = date[5..7].parse::<u8>().unwrap();
    let day = date[8..].parse::<u8>().unwrap();
    let last = match month {
        2 if year.is_multiple_of(400) || year.is_multiple_of(4) && !year.is_multiple_of(100) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    year != 0 && (1..=last).contains(&day)
}

fn valid_host(host: &str) -> bool {
    if let Some(ip) = host.strip_prefix('[') {
        return ip
            .strip_suffix(']')
            .is_some_and(|ip| ip.parse::<Ipv6Addr>().is_ok());
    }
    let host = host.strip_suffix('.').unwrap_or(host);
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

fn validate_url(value: &str) -> Result<(), &'static str> {
    let (scheme, rest) = value.split_once("://").ok_or(URL_ERROR)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority_ok = if authority.ends_with(']') {
        valid_host(authority)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        valid_host(host)
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|p| p > 0)
    } else {
        valid_host(authority)
    };
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || !authority_ok
        || value.contains(['\\', '<', '>', '"'])
        || value
            .chars()
            .any(|c| c.is_control() || (c != ' ' && c.is_whitespace()))
        || value.match_indices('%').any(|(i, _)| {
            !value
                .as_bytes()
                .get(i + 1..i + 3)
                .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return Err(URL_ERROR);
    }
    Ok(())
}

fn append(out: &mut String, piece: &str) -> Result<(), &'static str> {
    if piece.len() > TEXT_LIMIT - out.len() {
        return Err(OUTPUT_LIMIT);
    }
    out.push_str(piece);
    Ok(())
}

fn substitute(out: &mut String, text: &str, format: Format) -> Result<(), &'static str> {
    if text.is_empty() || format == Format::Plain {
        return append(out, text);
    }
    if text.len() > TEXT_LIMIT - out.len() {
        return Err(OUTPUT_LIMIT);
    }
    if format == Format::Url {
        validate_url(text)?;
    } else if text.chars().any(char::is_control) {
        return Err("Markdown 标题不能包含换行或控制字符");
    }
    let mut start = 0;
    for (i, b) in text.bytes().enumerate() {
        let escape = match (format, b) {
            (Format::Url, b' ') => "%20",
            (Format::Url, b'(') => "%28",
            (Format::Url, b')') => "%29",
            (
                Format::Markdown,
                b'\\' | b'[' | b']' | b'(' | b')' | b'!' | b'*' | b'_' | b'\x60' | b'~' | b'<'
                | b'>' | b'&' | b'|',
            ) => {
                append(out, &text[start..i])?;
                append(out, "\\")?;
                start = i;
                continue;
            }
            _ => continue,
        };
        append(out, &text[start..i])?;
        append(out, escape)?;
        start = i + 1;
    }
    append(out, &text[start..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t23_repeated_fields_share_one_value_and_do_not_leak_between_invocations() {
        let p = parse("{{日期}} {{姓名}}\n{{内容}}\n{{姓名}} · {{日期}}").unwrap();
        assert!(p.needs_input());
        assert_eq!(p.fields().len(), 1);
        assert!(p.fields()[0].required && p.fields()[0].name == "姓名");
        let result = p
            .render("{{姓名}}", "2024-02-29", &[Some("{{日期}}".into())])
            .unwrap();
        assert_eq!(
            result,
            "2024-02-29 {{日期}}\n{{姓名}}\n{{日期}} · 2024-02-29"
        );
        assert!(p.render("fresh", "2025-01-01", &[None]).is_err());
        let result = p
            .clone()
            .render("fresh", "2025-01-01", &[Some("小明".into())])
            .unwrap();
        assert_eq!(result, "2025-01-01 小明\nfresh\n小明 · 2025-01-01");
    }

    #[test]
    fn t24_absence_defaults_and_explicit_empty_are_distinct() {
        let p = parse("{{称呼=朋友}}·{{姓名}}·{{备注?}}·{{称呼=朋友}}").unwrap();
        assert!(!p.needs_input());
        assert_eq!(p.fields().len(), 3);
        assert_eq!(p.fields()[0].default.as_deref(), Some("朋友"));
        assert!(!p.fields()[0].required && p.fields()[1].required && !p.fields()[2].required);
        assert_eq!(
            p.render("", "", &[None, Some("甲".into()), None]).unwrap(),
            "朋友·甲··朋友"
        );
        assert_eq!(
            p.render(
                "",
                "",
                &[Some(String::new()), Some("乙".into()), Some(" ".into())]
            )
            .unwrap(),
            "·乙· ·"
        );
        for missing in [None, Some(String::new()), Some("　 ".into())] {
            assert!(p.render("", "", &[None, missing, None]).is_err());
        }
        assert!(p.render("", "", &[None, Some("甲".into())]).is_err());
        assert!(
            p.render("", "", &[None, Some("甲".into()), None, None])
                .is_err()
        );
    }

    #[test]
    fn guide_template_escapes_the_label_and_preserves_the_original_destination_bytes() {
        let p = parse("[{{标题|md}}]({{内容|url}})").unwrap();
        assert_eq!(
            p.render(
                "https://example.com/guide?id=42#install",
                "",
                &[Some("设备安装指南".into())]
            )
            .unwrap(),
            "[设备安装指南](https://example.com/guide?id=42#install)"
        );
        let result = p
            .render(
                "HTTPS://[::1]:8080/a (指南)/%28?q=%2f+%2F&q=2#(top)",
                "",
                &[Some(r"A[新]*_\!(甲)".into())],
            )
            .unwrap();
        assert_eq!(
            result,
            r"[A\[新\]\*\_\\\!\(甲\)](HTTPS://[::1]:8080/a%20%28指南%29/%28?q=%2f+%2F&q=2#%28top%29)"
        );
        assert!(
            p.render("https://e.test", "", &[Some("   ".into())])
                .is_err()
        );
        assert!(
            p.render("https://e.test", "", &[Some("a\nb".into())])
                .is_err()
        );
    }

    #[test]
    fn unsupported_or_ambiguous_references_never_form_an_executable_pattern() {
        for bad in [
            "",
            "　",
            "{{",
            "}}",
            "{{}}",
            "{{名称}",
            "名称}}",
            "{{{姓名}}}",
            "{{姓名}}}",
            "{{x={{内容}}}}",
            "{{1+2}}",
            "{{f()}}",
            "{{user.name}}",
            "{{姓名??}}",
            "{{姓名?=朋友}}",
            "{{姓名=}}",
            "{{日期=今天}}",
            "{{日期|url}}",
            "{{内容?}}",
            "{{甲|xml}}",
            "{{甲|md|url}}",
            "a\u{0000}b",
            "{{甲}}{{甲?}}",
            "{{甲=一}}{{甲=二}}",
            "{{甲|md}}{{甲|url}}",
            "{{网址=relative|url}}",
        ] {
            assert!(parse(bad).is_err());
        }
        assert!(parse("{{甲|md}}-{{甲|md}}").is_ok());
    }

    #[test]
    fn dates_and_web_addresses_are_checked_without_a_system_lookup() {
        let p = parse("{{日期}}").unwrap();
        for invalid in [
            "",
            "2025-02-29",
            "2100-02-29",
            "2025-12-00",
            "2025-04-31",
            "2026-6-02",
            "2025-0冲",
        ] {
            assert!(p.render("", invalid, &[]).is_err());
        }
        assert_eq!(p.render("", "2000-02-29", &[]).unwrap(), "2000-02-29");
        let p = parse("{{内容|url}}").unwrap();
        for invalid in [
            "",
            "ftp://e.test/",
            "javascript:void(0)",
            "//e.test/path",
            "https:///path",
            "https://invalid host",
            "https://user@e.test",
            "https://example..org",
            "https://127.1/",
            "https://[broken]/",
            "https://e.test:70000",
            "https://e.test/a%2",
            "https://e.test/line\nbreak",
            "https://e.test/\\",
        ] {
            assert!(p.render(invalid, "", &[]).is_err());
        }
        assert_eq!(
            p.render("http://127.0.0.1/a", "", &[]).unwrap(),
            "http://127.0.0.1/a"
        );
    }

    #[test]
    fn definitions_fields_and_expanded_results_have_independent_byte_limits() {
        assert!(parse(&"x".repeat(BODY_LIMIT)).is_ok());
        assert!(parse(&"字".repeat(BODY_LIMIT / 3 + 1)).is_err());
        let names: String = (0..FIELD_COUNT)
            .map(|n| format!("{{{{字段{n}}}}}"))
            .collect();
        assert_eq!(parse(&names).unwrap().fields().len(), FIELD_COUNT);
        assert!(parse(&(names + "{{另一个}}")).is_err());
        assert!(parse(&"{{姓名}}".repeat(SLOT_COUNT)).is_ok());
        assert!(parse(&"{{姓名}}".repeat(SLOT_COUNT + 1)).is_err());
        let p = parse("{{姓名}}").unwrap();
        assert!(p.render("", "", &[Some("a".repeat(FIELD_LIMIT))]).is_ok());
        assert!(
            p.render("", "", &[Some("字".repeat(FIELD_LIMIT / 3 + 1))])
                .is_err()
        );
        let too_long = "x".repeat(FIELD_LIMIT + 1);
        assert!(parse(&format!("{{{{名字={too_long}}}}}")).is_err());
        let exact = "a".repeat(TEXT_LIMIT);
        let input = parse("{{内容}}").unwrap();
        assert_eq!(input.render(&exact, "", &[]).unwrap().len(), TEXT_LIMIT);
        assert!(
            parse("{{内容}}{{内容}}")
                .unwrap()
                .render(&exact, "", &[])
                .is_err()
        );
        assert!(input.render(&(exact + "x"), "", &[]).is_err());
        let markdown = parse("{{内容|md}}").unwrap();
        assert!(
            markdown
                .render(&"*".repeat(TEXT_LIMIT / 2 + 1), "", &[])
                .is_err()
        );
    }
}
