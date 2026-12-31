//! F22. A strict reader for previously approved static HTML fragments.
//! No browser, URL resolution, CSS evaluation, or implicit HTML error recovery.
use std::borrow::Cow;

type Parsed<T> = std::result::Result<T, &'static str>;
const LIMIT: usize = 2 * 1024 * 1024;
const TAG_LIMIT: usize = 32_768;
const DEPTH: usize = 32;
const UNSUPPORTED: &str = "HTML 含不支持或不可见的结构，请使用纯文本";
const ATTRIBUTE: &str = "HTML 含无法安全忽略的属性或样式，请使用纯文本";
const STRUCTURE: &str = "HTML 标签未闭合或嵌套有歧义，请使用纯文本";
const ENTITY: &str = "HTML 字符引用无效或不受支持，请使用纯文本";
const CONTROL: &str = "HTML 含控制字符或方向控制符，请使用纯文本";
const TOO_LARGE: &str = "HTML 或转换结果超过 2 MiB";
const COMPLEX: &str = "HTML 结构过于复杂，请使用纯文本";

fn space(ch: char) -> bool {
    matches!(ch, ' ' | '\r' | '\n' | '\t')
}

fn forbidden(ch: char) -> bool {
    ch.is_control() && !space(ch)
        || matches!(ch, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn entity(name: &str) -> Option<char> {
    let ch = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "ldquo" => '“',
        "rdquo" => '”',
        "lsquo" => '‘',
        "rsquo" => '’',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "bull" => '•',
        _ => {
            let digits = name.strip_prefix('#')?;
            let (digits, radix) = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => (hex, 16),
                None => (digits, 10),
            };
            if digits.starts_with('+') {
                return None;
            }
            char::from_u32(u32::from_str_radix(digits, radix).ok()?)?
        }
    };
    Some(ch)
}

fn decode(mut text: &str) -> Parsed<Cow<'_, str>> {
    if !text.contains('&') {
        return Ok(Cow::Borrowed(text));
    }
    let mut out = String::with_capacity(text.len());
    while let Some((before, rest)) = text.split_once('&') {
        out.push_str(before);
        if !rest.starts_with(|c: char| c == '#' || c.is_ascii_alphanumeric()) {
            out.push('&');
            text = rest;
            continue;
        }
        let n = rest
            .bytes()
            .take(16)
            .position(|b| b == b';')
            .ok_or(ENTITY)?;
        let ch = entity(&rest[..n]).ok_or(ENTITY)?;
        if forbidden(ch) {
            return Err(CONTROL);
        }
        out.push(ch);
        text = &rest[n + 1..];
    }
    out.push_str(text);
    Ok(Cow::Owned(out))
}

fn color(value: &str) -> bool {
    if let Some(hex) = value.strip_prefix('#') {
        return matches!(hex.len(), 3 | 6) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if let Some(rgb) = value.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        return rgb.split(',').count() == 3
            && rgb.split(',').all(|n| n.trim().parse::<u8>().is_ok());
    }
    matches!(
        value,
        "black" | "white" | "red" | "green" | "blue" | "gray" | "grey"
    )
}

// Allow only understood presentation wrappers. Reject declarations which
// could hide or inject content, load resources, or change whitespace rules.
fn decoration(style: &str) -> bool {
    style.to_ascii_lowercase().split(';').all(|decl| {
        if decl.trim().is_empty() {
            return true;
        }
        let Some((key, value)) = decl.split_once(':') else {
            return false;
        };
        let value = value.trim();
        match key.trim() {
            "color" => color(value),
            "background-color" => value == "transparent" || color(value),
            "font-family" => value
                .chars()
                .all(|c| c.is_alphanumeric() || " ,-'\"".contains(c)),
            "font-size" => ["px", "pt", "em", "rem", "%"].iter().any(|unit| {
                value
                    .strip_suffix(unit)
                    .and_then(|n| n.parse::<f32>().ok())
                    .is_some_and(|n| n > 0.0 && n.is_finite())
            }),
            "font-weight" => matches!(value, "normal" | "bold" | "400" | "700"),
            "font-style" => matches!(value, "normal" | "italic"),
            "white-space" | "font-variant" | "letter-spacing" | "word-spacing" => value == "normal",
            "display" => matches!(value, "inline" | "inline !important"),
            "float" | "text-transform" | "text-decoration" => value == "none",
            "-webkit-text-stroke-width" | "text-indent" => matches!(value, "0" | "0px"),
            _ => false,
        }
    })
}

fn web_link(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && !host.is_empty()
        && !host.contains('@')
        && !value.contains(['\\', '<', '>'])
        && !value.contains(char::is_whitespace)
}

fn attributes(tag: &str, mut rest: &str) -> Parsed<()> {
    let mut names = Vec::new();
    while !rest.is_empty() {
        if !rest.starts_with(space) || names.len() >= 16 {
            return Err(ATTRIBUTE);
        }
        let (name, value) = rest.split_once('=').ok_or(ATTRIBUTE)?;
        let name = name.trim_matches(space).to_ascii_lowercase();
        if names.contains(&name) {
            return Err(ATTRIBUTE);
        }
        let value = value.trim_start_matches(space);
        let (raw, tail) = match value.as_bytes().first().copied() {
            Some(quote @ (b'"' | b'\'')) => {
                value[1..].split_once(char::from(quote)).ok_or(ATTRIBUTE)?
            }
            _ if tag == "meta" => (value, ""),
            _ => return Err(ATTRIBUTE),
        };
        let value = decode(raw)?;
        let allowed = match (tag, name.as_str()) {
            ("meta", "charset") => value.eq_ignore_ascii_case("utf-8"),
            ("meta", _) => false,
            ("a", "href") => web_link(&value),
            ("a", "target") => matches!(value.as_ref(), "_blank" | "_self"),
            ("a", "rel") => value
                .split_ascii_whitespace()
                .all(|s| matches!(s, "noopener" | "noreferrer" | "nofollow")),
            ("span", "class") => {
                matches!(value.as_ref(), "Apple-converted-space" | "Apple-style-span")
            }
            ("br", "class") => value == "Apple-interchange-newline",
            (_, "lang") => value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-'),
            (_, "style") => decoration(&value),
            _ => false,
        };
        if !allowed {
            return Err(ATTRIBUTE);
        }
        names.push(name);
        rest = tail;
    }
    if (tag == "a" && !names.iter().any(|name| name == "href"))
        || (tag == "meta" && names.is_empty())
    {
        return Err(ATTRIBUTE);
    }
    Ok(())
}

fn push(out: &mut String, value: &str) -> Parsed<()> {
    if value.len() > LIMIT - out.len() {
        return Err(TOO_LARGE);
    }
    out.push_str(value);
    Ok(())
}

fn emphasis(name: &str) -> &'static str {
    match name {
        "b" | "strong" => "**",
        "i" | "em" => "*",
        _ => "",
    }
}

fn heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn line_is_number(text: &str) -> bool {
    let n = text
        .bytes()
        .rev()
        .take(10)
        .take_while(u8::is_ascii_digit)
        .count();
    (1..=9).contains(&n) && (n == text.len() || text.as_bytes()[text.len() - n - 1] == b'\n')
}

struct Frame {
    name: String,
    visible: bool,
    number: usize,
}

#[derive(Default)]
struct Writer {
    stack: Vec<Frame>,
    out: String,
    breaks: usize,
    space: bool,
}

impl Writer {
    fn parent(&self) -> &str {
        self.stack.last().map_or("", |frame| &frame.name)
    }

    // Delay markers until the first text so that whitespace stays outside
    // emphasis and adjacent block boundaries coalesce.
    fn begin_text(&mut self) -> Parsed<()> {
        if !self.out.is_empty() {
            if self.breaks > 0 {
                let count = self
                    .out
                    .bytes()
                    .rev()
                    .take(2)
                    .take_while(|&b| b == b'\n')
                    .count();
                for _ in count..self.breaks {
                    push(&mut self.out, "\n")?;
                }
            } else if self.space && !self.out.ends_with('\n') {
                push(&mut self.out, " ")?;
            }
        }
        self.space = false;
        self.breaks = 0;
        if self.stack.last().is_some_and(|f| !f.visible) {
            for frame in self.stack.iter_mut().filter(|f| !f.visible) {
                frame.visible = true;
                if heading(&frame.name) {
                    let level = usize::from(frame.name.as_bytes()[1] - b'0');
                    push(&mut self.out, &"######"[..level])?;
                    push(&mut self.out, " ")?;
                } else if frame.name == "li" {
                    if frame.number == 0 {
                        push(&mut self.out, "- ")?;
                    } else {
                        push(&mut self.out, &format!("{}. ", frame.number))?;
                    }
                } else {
                    push(&mut self.out, emphasis(&frame.name))?;
                }
            }
        }
        Ok(())
    }

    fn text(&mut self, raw: &str) -> Parsed<()> {
        let text = decode(raw)?;
        if self.parent() == "code" {
            return self.code(&text);
        }
        if matches!(self.parent(), "ul" | "ol") {
            return if text.trim_matches(space).is_empty() {
                Ok(())
            } else {
                Err(STRUCTURE)
            };
        }
        let mut start = true;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if space(ch) {
                self.space = true;
                continue;
            }
            if start || self.space {
                self.begin_text()?;
                start = false;
            }
            // Only our renderer creates Markdown delimiters. Decoded text
            // cannot introduce raw HTML, image/link labels, or code fences.
            match ch {
                '<' => push(&mut self.out, "&lt;")?,
                '>' => push(&mut self.out, "&gt;")?,
                _ => {
                    if "\\*_`[]|~".contains(ch)
                        || (self.out.is_empty() || self.out.ends_with('\n')) && "#-+=".contains(ch)
                        || matches!(ch, '.' | ')')
                            && line_is_number(&self.out)
                            && chars.peek().is_none_or(|next| space(*next))
                    {
                        push(&mut self.out, "\\")?;
                    }
                    push(&mut self.out, ch.encode_utf8(&mut [0; 4]))?;
                }
            }
        }
        Ok(())
    }

    fn code(&mut self, text: &str) -> Parsed<()> {
        // Plain text only. Refuse tag-like or image-like content even in a
        // code span, so a consumer stripping our delimiters cannot revive it.
        if text.contains(['\r', '\n'])
            || text.contains("![")
            || text
                .split('<')
                .skip(1)
                .any(|s| s.starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c)))
        {
            return Err(UNSUPPORTED);
        }
        self.begin_text()?;
        if self.out.ends_with('`') {
            return Err(STRUCTURE);
        }
        let mut run = 0;
        let mut fence = 1;
        for ch in text.chars() {
            run = if ch == '`' { run + 1 } else { 0 };
            fence = fence.max(run + 1);
        }
        if fence > 32 {
            return Err(COMPLEX);
        }
        let delimiter = "`".repeat(fence);
        let pad = text.starts_with('`')
            || text.ends_with('`')
            || text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty();
        push(&mut self.out, &delimiter)?;
        if pad {
            push(&mut self.out, " ")?;
        }
        push(&mut self.out, text)?;
        if pad {
            push(&mut self.out, " ")?;
        }
        push(&mut self.out, &delimiter)
    }

    fn close(&mut self, name: &str) -> Parsed<()> {
        let frame = self.stack.pop().ok_or(STRUCTURE)?;
        if name != frame.name {
            return Err(STRUCTURE);
        }
        if !frame.visible {
            return if matches!(name, "ul" | "ol" | "li" | "code") || heading(name) {
                Err(STRUCTURE)
            } else {
                Ok(())
            };
        }
        push(&mut self.out, emphasis(name))?;
        if name == "li" {
            self.breaks = 1;
        } else if matches!(name, "div" | "p" | "ul" | "ol") || heading(name) {
            self.breaks = 2;
        }
        Ok(())
    }

    fn tag(&mut self, tag: &str) -> Parsed<()> {
        let tag = tag.trim_end_matches(space);
        if let Some(end) = tag.strip_prefix('/') {
            return self.close(&end.to_ascii_lowercase());
        }
        let plain = tag.strip_suffix('/').unwrap_or(tag).trim_end_matches(space);
        let split = plain.find(space).unwrap_or(plain.len());
        let name = plain[..split].to_ascii_lowercase();
        let kind = name.as_str();
        if self.parent() == "code" || (tag.ends_with('/') && !matches!(kind, "br" | "meta")) {
            return Err(STRUCTURE);
        }
        if matches!(self.parent(), "ul" | "ol") != (kind == "li") {
            return Err(STRUCTURE);
        }
        let mut number = 0;
        match kind {
            "meta" if self.stack.is_empty() && self.out.is_empty() => {
                return attributes(kind, &plain[split..]);
            }
            "br" => {
                attributes(kind, &plain[split..])?;
                self.space = false;
                self.begin_text()?;
                return push(&mut self.out, "  \n");
            }
            "li" => {
                let list = self.stack.last_mut().ok_or(STRUCTURE)?;
                list.number += 1;
                if list.name == "ol" {
                    number = list.number;
                }
            }
            "div" | "p" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                if !matches!(self.parent(), "" | "div") {
                    return Err(STRUCTURE);
                }
                self.breaks = 2;
            }
            "a" if self.stack.iter().any(|f| f.name == "a") => return Err(STRUCTURE),
            "b" | "strong" | "em" | "i" | "code" | "span" | "a" => (),
            _ => return Err(UNSUPPORTED),
        }
        attributes(kind, &plain[split..])?;
        if self.stack.len() >= DEPTH {
            return Err(COMPLEX);
        }
        self.stack.push(Frame {
            name,
            visible: false,
            number,
        });
        Ok(())
    }
}

pub fn convert(html: &str) -> Result<String, &'static str> {
    if html.len() > LIMIT {
        return Err(TOO_LARGE);
    }
    if html.chars().any(forbidden) {
        return Err(CONTROL);
    }
    let mut rest = html
        .strip_prefix('\u{feff}')
        .unwrap_or(html)
        .trim_matches(space);
    // Only the adapter may extract CF_HTML by its checked byte offsets.
    if rest.starts_with("Version:")
        && rest
            .lines()
            .take(8)
            .any(|line| line.starts_with("StartHTML:"))
    {
        return Err(STRUCTURE);
    }
    if let Some(body) = rest.strip_prefix("<!--StartFragment-->") {
        rest = body.strip_suffix("<!--EndFragment-->").ok_or(STRUCTURE)?;
    }
    let mut writer = Writer::default();
    let mut tags = 0;
    while !rest.is_empty() {
        if let Some(markup) = rest.strip_prefix('<') {
            tags += 1;
            if tags > TAG_LIMIT {
                return Err(COMPLEX);
            }
            let (tag, after) = markup.split_once('>').ok_or(STRUCTURE)?;
            if tag.len() > 8192 {
                return Err(COMPLEX);
            }
            if tag.contains('<') {
                return Err(STRUCTURE);
            }
            writer.tag(tag)?;
            rest = after;
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            writer.text(&rest[..end])?;
            rest = &rest[end..];
        }
    }
    if !writer.stack.is_empty() {
        return Err(STRUCTURE);
    }
    if writer.out.trim().is_empty() {
        return Err("HTML 没有可转换的可见文字，请使用纯文本");
    }
    Ok(writer.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_browser_fragments_preserve_structure_and_visible_link_text() {
        let chrome = r#"<meta charset='UTF-8'><DIV><H2>笔记 🧪</H2>
            <p>先 <strong>保存</strong>，再 <em>检查</em>。<br/>下一行</p>
            <ul><li>一</li><li><b>二</b></li></ul>
            <ol><li><i>甲</i></li><li><a href="https://example.invalid/p?q=private&amp;v=1"
                rel="noopener noreferrer" target="_blank">网页文字</a></li></ol></DIV>"#;
        assert_eq!(
            convert(chrome).unwrap(),
            "## 笔记 🧪\n\n先 **保存**，再 *检查*。  \n下一行\n\n- 一\n- **二**\n\n1. *甲*\n2. 网页文字"
        );
        let safari = r#"<span style="color: rgb(10, 20, 30); font-family: 'A B'; font-size: 16px; display: inline !important;">Mac</span><span class="Apple-converted-space">&nbsp;</span>OS<br class="Apple-interchange-newline">测试"#;
        assert_eq!(convert(safari).unwrap(), "Mac\u{a0}OS  \n测试");
        assert_eq!(
            convert("<!--StartFragment--><P>A &amp; &#20013; &#x1f9ea;</P><!--EndFragment-->")
                .unwrap(),
            "A & 中 🧪"
        );
    }

    #[test]
    fn plain_text_cannot_create_markup_after_entity_decoding() {
        let raw = r#"<p>&lt;img src=&quot;test&quot;&gt; &lt;script&gt; &#33;&#91;x&#93;(file:///a)</p>
            <p>[title](https://example.invalid) *raw* &#96;tick&#96;</p>
            <p># no heading<br>1. no list<br>3.14</p>"#;
        let md = convert(raw).unwrap();
        assert!(!md.contains('<') && !md.contains("![") && !md.contains("[title]("));
        assert!(md.contains(r#"&lt;img src="test"&gt; &lt;script&gt; !\[x\](file:///a)"#));
        assert!(md.contains(r"\[title\](https://example.invalid) \*raw\*"));
        assert!(md.ends_with("\\# no heading  \n1\\. no list  \n3.14"));
    }

    #[test]
    fn inline_code_uses_longer_delimiters_and_pads_literal_ticks() {
        assert_eq!(
            convert("<p><code>a&lt;2 &amp;&amp; b&gt;1</code> <code>&#96;x&#96;</code></p>")
                .unwrap(),
            "\x60a<2 && b>1\x60 \x60\x60 \x60x\x60 \x60\x60"
        );
        assert_eq!(convert("<code>&lt;img src=x&gt;</code>"), Err(UNSUPPORTED));
        assert_eq!(
            convert("<code>&#33;[x](https://example.invalid)</code>"),
            Err(UNSUPPORTED)
        );
    }

    #[test]
    fn active_hidden_and_sensitive_content_rejects_the_entire_fragment() {
        for bad in [
            "<script>ignored</script>",
            "<STYLE>p{display:none}</STYLE>",
            "<img src='file:///x'>",
            "<iframe src='https://example.invalid'></iframe>",
            "<svg><use/></svg>",
            "<object></object>",
            "<form><input type=password></form>",
            "<textarea>secret</textarea>",
            "<template>x</template>",
            "<span hidden>x</span>",
            "<span aria-hidden='true'>x</span>",
            "<div onClick='x'>x</div>",
            "<span style='background:url(https://example.invalid)'>x</span>",
            "<span style='display:none'>x</span>",
            "<span style='font-size:0px'>x</span>",
            "<span style='color:transparent'>x</span>",
            "<meta http-equiv='refresh' content='0;url=https://example.invalid'>",
            "<a href='javascript:alert(1)'>x</a>",
            "<a href='javascript&#58;alert(1)'>x</a>",
            "<a href='data:text/html,x'>x</a>",
            "<a href='file:///a'>x</a>",
            "<a href='//remote'>x</a>",
            "<a href='https://example.invalid' HREF='file:///x'>x</a>",
            "<a href='https://example.invalid' ping='x'>x</a>",
        ] {
            let err = convert(&format!("<p>valid</p>{bad}")).unwrap_err();
            assert!(!err.contains("secret") && !err.contains("example.invalid"));
        }
    }

    #[test]
    fn malformed_or_ambiguous_input_does_not_get_browser_recovery() {
        for bad in [
            "",
            "  \t\r\n",
            "<",
            "<p>unclosed",
            "<p><b>x</p></b>",
            "<p>x</p></p>",
            "<p><div>x</div></p>",
            "<li>stray</li>",
            "<ul>loose</ul>",
            "<ol><li>x</ol>",
            "<span/><b>x</b>",
            "<code><b>x</b></code>",
            "<!--not text-->x",
            "<!--StartFragment-->x",
            "Version:1.0\r\nStartHTML:0000030\r\n<p>x</p>",
            "<a href='https://missing>text</a>",
            "<a href='https://x'><a href='https://y'>x</a></a>",
            "&bogus;",
            "&#0;",
            "&#xD800;",
            "&#x110000;",
            "&#x;",
            "&#x202E;",
            "\0",
        ] {
            assert!(convert(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn input_depth_tag_and_render_limits_are_independent() {
        let nested = |n| format!("{}字{}", "<span>".repeat(n), "</span>".repeat(n));
        assert_eq!(convert(&nested(DEPTH)).unwrap(), "字");
        assert_eq!(convert(&nested(DEPTH + 1)), Err(COMPLEX));
        assert_eq!(convert(&"<br>".repeat(TAG_LIMIT + 1)), Err(COMPLEX));
        assert_eq!(
            convert(&format!("<span lang='{}'>x</span>", "a".repeat(8192))),
            Err(COMPLEX)
        );
        assert_eq!(convert(&"a".repeat(LIMIT + 1)), Err(TOO_LARGE));
        assert_eq!(convert(&"*".repeat(LIMIT / 2 + 1)), Err(TOO_LARGE));
    }
}
