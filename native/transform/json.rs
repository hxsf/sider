//! F22. Validate and copy JSON tokens verbatim. Only object keys need a
//! decoded representation, and only for the lifetime of their own object.
use std::{borrow::Cow, collections::BTreeSet};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Issue {
    line: usize,
    column: usize,
    reason: &'static str,
}

impl Issue {
    fn at(input: &str, offset: usize, reason: &'static str) -> Self {
        // Compute positions only on failure. A byte limit can split a scalar.
        let mut line = 1;
        let mut column = 1;
        let mut cr = false;
        for ch in input[..input.floor_char_boundary(offset)].chars() {
            match ch {
                '\n' if cr => (),
                '\r' | '\n' => {
                    line += 1;
                    column = 1;
                }
                _ => column += 1,
            }
            cr = ch == '\r';
        }
        Self {
            line,
            column,
            reason,
        }
    }

    pub fn message(&self) -> String {
        format!(
            "JSON 第 {} 行第 {} 列 · {}",
            self.line, self.column, self.reason
        )
    }
}

pub fn format(input: &str, pretty: bool) -> Result<String, Issue> {
    checked(input, pretty).map(|(text, _)| text)
}

/// Count each member of each object (including nested objects) only in a
/// completely validated document. Arrays themselves do not add fields.
pub(super) fn checked(input: &str, pretty: bool) -> Result<(String, usize), Issue> {
    if input.len() > MAX_BYTES {
        return Err(Issue::at(input, MAX_BYTES, "输入超过 2 MiB"));
    }
    let mut parser = Parser {
        input,
        pos: 0,
        output: String::with_capacity(input.len()),
        fields: 0,
        pretty,
    };
    parser.value(0)?;
    parser.whitespace();
    if parser.peek().is_some() {
        return Err(parser.error("值后有多余内容"));
    }
    Ok((parser.output, parser.fields))
}

struct Parser<'a> {
    input: &'a str,
    pos: usize,
    output: String,
    pretty: bool,
    fields: usize,
}

impl<'a> Parser<'a> {
    fn error(&self, reason: &'static str) -> Issue {
        Issue::at(self.input, self.pos, reason)
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }

    fn take(&mut self, byte: u8) -> bool {
        if self.peek() != Some(byte) {
            return false;
        }
        self.pos += 1;
        true
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn push(&mut self, text: &str) -> Result<(), Issue> {
        if text.len() > MAX_BYTES - self.output.len() {
            return Err(self.error("排版结果超过 2 MiB"));
        }
        self.output.push_str(text);
        Ok(())
    }

    fn line(&mut self, depth: usize) -> Result<(), Issue> {
        if self.pretty {
            self.push("\n")?;
            for _ in 0..depth {
                self.push("  ")?;
            }
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<(), Issue> {
        self.whitespace();
        let start = self.pos;
        match self.peek() {
            Some(b'{' | b'[') => return self.container(depth),
            Some(b'"') => return self.string(false).map(|_| ()),
            Some(b'-' | b'0'..=b'9') => self.number()?,
            Some(b't') => self.keyword(b"true")?,
            Some(b'f') => self.keyword(b"false")?,
            Some(b'n') => self.keyword(b"null")?,
            _ => return Err(self.error("需要有效的 JSON 值")),
        }
        self.push(&self.input[start..self.pos])
    }

    fn container(&mut self, depth: usize) -> Result<(), Issue> {
        if depth >= MAX_DEPTH {
            return Err(self.error("嵌套超过 64 层"));
        }
        let object = self.peek() == Some(b'{');
        let close = if object { b'}' } else { b']' };
        self.pos += 1;
        self.push(if object { "{" } else { "[" })?;
        self.whitespace();
        if !self.take(close) {
            let mut names = BTreeSet::new();
            loop {
                self.line(depth + 1)?;
                if object {
                    let start = self.pos;
                    let name = self.string(true)?;
                    if !names.insert(name) {
                        return Err(Issue::at(self.input, start, "重复键会产生歧义"));
                    }
                    self.whitespace();
                    if !self.take(b':') {
                        return Err(self.error("键名后缺少冒号"));
                    }
                    self.push(if self.pretty { ": " } else { ":" })?;
                }
                self.value(depth + 1)?;
                self.fields += usize::from(object);
                self.whitespace();
                if self.take(close) {
                    break;
                }
                if !self.take(b',') {
                    return Err(self.error(if object {
                        "需要逗号或右花括号"
                    } else {
                        "需要逗号或右方括号"
                    }));
                }
                self.push(",")?;
                self.whitespace();
            }
            self.line(depth)?;
        }
        self.push(if object { "}" } else { "]" })
    }

    fn keyword(&mut self, word: &[u8]) -> Result<(), Issue> {
        for &byte in word {
            if !self.take(byte) {
                return Err(self.error("关键字拼写错误"));
            }
        }
        Ok(())
    }

    fn digits(&mut self) -> Result<(), Issue> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error("缺少数字"));
        }
        Ok(())
    }

    fn number(&mut self) -> Result<(), Issue> {
        self.take(b'-');
        if self.take(b'0') {
            if matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("整数部分不能有前导零"));
            }
        } else {
            self.digits()?;
        }
        if self.take(b'.') {
            self.digits()?;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            self.digits()?;
        }
        Ok(())
    }

    fn string(&mut self, key: bool) -> Result<Cow<'a, str>, Issue> {
        let start = self.pos;
        if !self.take(b'"') {
            return Err(self.error("对象键名必须用双引号括起"));
        }
        let mut span = self.pos;
        let mut decoded: Option<String> = None;
        while let Some(byte) = self.peek() {
            match byte {
                b'"' => {
                    let tail = &self.input[span..self.pos];
                    self.pos += 1;
                    self.push(&self.input[start..self.pos])?;
                    return Ok(match decoded {
                        Some(mut name) => {
                            name.push_str(tail);
                            Cow::Owned(name)
                        }
                        None => Cow::Borrowed(tail),
                    });
                }
                b'\\' => {
                    let slash = self.pos;
                    self.pos += 1;
                    let ch = self.escape()?;
                    if key {
                        let name = decoded.get_or_insert_with(String::new);
                        name.push_str(&self.input[span..slash]);
                        name.push(ch);
                        span = self.pos;
                    }
                }
                0..=31 => return Err(self.error("字符串中有未转义的控制字符")),
                // input is UTF-8. Only ASCII quotes or escapes end a span.
                _ => self.pos += 1,
            }
        }
        Err(self.error("字符串缺少结束引号"))
    }

    fn hex4(&mut self) -> Result<u32, Issue> {
        let mut code = 0;
        for _ in 0..4 {
            let digit = self
                .peek()
                .and_then(|b| char::from(b).to_digit(16))
                .ok_or_else(|| self.error("Unicode 转义需要四位十六进制数字"))?;
            code = code * 16 + digit;
            self.pos += 1;
        }
        Ok(code)
    }

    fn escape(&mut self) -> Result<char, Issue> {
        let ch = match self.peek() {
            Some(b @ (b'"' | b'\\' | b'/')) => char::from(b),
            Some(b'b') => '\x08',
            Some(b'f') => '\x0c',
            Some(b'n') => '\n',
            Some(b'r') => '\r',
            Some(b't') => '\t',
            Some(b'u') => {
                let slash = self.pos - 1;
                self.pos += 1;
                let mut code = self.hex4()?;
                if (0xd800..=0xdbff).contains(&code) {
                    if !self.take(b'\\') || !self.take(b'u') {
                        return Err(Issue::at(self.input, slash, "高代理项缺少配对的低代理项"));
                    }
                    let low = self.hex4()?;
                    if !(0xdc00..=0xdfff).contains(&low) {
                        return Err(Issue::at(self.input, self.pos - 6, "此处需要低代理项"));
                    }
                    code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                }
                return char::from_u32(code)
                    .ok_or_else(|| Issue::at(self.input, slash, "低代理项缺少配对的高代理项"));
            }
            _ => return Err(self.error("无效的转义字符")),
        };
        self.pos += 1;
        Ok(ch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_layouts_preserve_tokens_and_field_order() {
        let compact = r#"{"乙":9007199254740993,"a":[-0,0.1000,2e+0001,-7.5E-99999,true,false,null,{},[]],"\u4E2D":" 🧪 , : \" \\ \/ \b \f \n \r \t \uD83e\uDDEA "}"#;
        let pretty = r#"{
  "乙": 9007199254740993,
  "a": [
    -0,
    0.1000,
    2e+0001,
    -7.5E-99999,
    true,
    false,
    null,
    {},
    []
  ],
  "\u4E2D": " 🧪 , : \" \\ \/ \b \f \n \r \t \uD83e\uDDEA "
}"#;
        for original in [compact, pretty] {
            assert_eq!(format(original, true).unwrap(), pretty);
            assert_eq!(format(original, false).unwrap(), compact);
        }
        assert_eq!(
            format("\r\n 9007199254740993 \t", true).unwrap(),
            "9007199254740993"
        );
        assert_eq!(format(" { \r\n } ", true).unwrap(), "{}");
        assert_eq!(
            format(r#" "\uD800\uDC00\uDBFF\uDFFF" "#, false).unwrap(),
            r#""\uD800\uDC00\uDBFF\uDFFF""#
        );
    }

    #[test]
    fn duplicate_keys_are_compared_after_decoding_within_one_object() {
        for original in [
            r#"{"x":1,"x":2}"#,
            r#"{"":0,"":1}"#,
            r#"{"头中尾":1,"头\u4e2D尾":2}"#,
            r#"{"x\/y\nz":0,"x/y\u000az":1}"#,
            r#"[{"🧪":1,"\uD83E\uDDEA":2}]"#,
            r#"{"\u0000":0,"\u0000":1}"#,
        ] {
            for pretty in [false, true] {
                assert!(
                    format(original, pretty)
                        .unwrap_err()
                        .message()
                        .contains("重复键")
                );
            }
        }
        let distinct = r#"{"a":{"a":0},"A":{"\u0061":1},"é":2,"e\u0301":3}"#;
        assert_eq!(format(distinct, false).unwrap(), distinct);
    }

    #[test]
    fn malformed_syntax_never_returns_partial_output() {
        for original in [
            "",
            " \r\t\n",
            "{}[]",
            "false true",
            "[",
            "[1,]",
            "[,2]",
            "[0 1]",
            "[1}",
            "{x:1}",
            r#"{"x" 0}"#,
            r#"{"x":1,}"#,
            r#"{"x":}"#,
            "nUll",
            "tru",
            "/*x*/0",
            "NaN",
            "Infinity",
            "-Infinity",
            "-",
            "+1",
            "01",
            "-01",
            "0.",
            ".1",
            "0e",
            "1e-",
            "1E++2",
            "0x1",
            "\u{a0}0",
            "\"\n\"",
            "\"\0\"",
            r#"""#,
            r#""\q""#,
            r#""\中""#,
            r#""\u01xy""#,
            r#""\uD800""#,
            r#""\uDFFF""#,
            r#""\ud800z""#,
            r#""\ud800\u1234""#,
            r#""\ud800\udbff""#,
        ] {
            for pretty in [false, true] {
                assert!(format(original, pretty).is_err(), "{original:?}");
            }
        }
    }

    #[test]
    fn diagnostics_count_scalars_and_crlf_without_echoing_input() {
        let issue = format("{\r\n  \"🧪中\": [1,]}", true).unwrap_err();
        assert_eq!((issue.line, issue.column), (2, 12));
        let issue = format("{\r\"secret\":null,\n  \"secret\":0}", false).unwrap_err();
        assert_eq!((issue.line, issue.column), (3, 3));
        let message = issue.message();
        assert!(message.contains("第 3 行第 3 列") && !message.contains("secret"));
    }

    #[test]
    fn limits_bound_depth_input_and_indentation_independently() {
        let nested = |n| format!("{}0{}", "[".repeat(n), "]".repeat(n));
        assert!(format(&nested(MAX_DEPTH), true).is_ok());
        assert!(format(&nested(MAX_DEPTH + 1), false).is_err());
        let maximal = format!("\"{}\"", "a".repeat(MAX_BYTES - 2));
        assert_eq!(format(&maximal, true).unwrap().len(), MAX_BYTES);
        let split = format!("\"{}🧪\"", "a".repeat(MAX_BYTES - 2));
        assert!(
            format(&split, false)
                .unwrap_err()
                .message()
                .contains("输入超过")
        );
        let wide = format!(
            "{}{}0{}",
            "[".repeat(MAX_DEPTH),
            "0,".repeat(16000),
            "]".repeat(MAX_DEPTH)
        );
        assert!(
            format(&wide, true)
                .unwrap_err()
                .message()
                .contains("排版结果超过")
        );
        assert_eq!(format(&wide, false).unwrap(), wide);
    }
}
