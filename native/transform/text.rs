//! F21. One explicit, reversible-in-preview text step. The caller owns
//! the original and decides whether an empty result may be committed.
use super::Action;
use std::collections::BTreeSet;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_LINES: usize = 65_536;

pub fn apply(input: &str, action: Action) -> Result<String, &'static str> {
    if input.len() > MAX_BYTES {
        return Err("输入超过 2 MiB");
    }
    if lines(input).nth(MAX_LINES).is_some() {
        return Err("输入超过 65536 行");
    }
    let result = match action {
        Action::Trim => input.trim().to_owned(),
        Action::TrimLines => {
            let mut output = String::with_capacity(input.len());
            for (line, ending) in lines(input) {
                output.push_str(line.trim());
                append_ending(&mut output, ending);
            }
            output
        }
        Action::RemoveEmpty => filter(input, |line| !line.trim().is_empty()),
        Action::Deduplicate => {
            let mut seen = BTreeSet::new();
            filter(input, |line| seen.insert(line))
        }
        Action::JoinLines => join(input),
        Action::Upper => input.to_uppercase(),
        // Keep the contextual Greek final sigma rule in str::to_lowercase.
        Action::Lower => input.to_lowercase(),
        _ => return Err("此操作不支持文本清洗"),
    };
    if result.len() > MAX_BYTES {
        return Err("清洗结果超过 2 MiB");
    }
    Ok(result)
}

// Keep LF, CRLF, or CR with its physical line. A final separator terminates
// that line; it does not invent another empty record for deduplication.
pub fn lines(mut rest: &str) -> impl Iterator<Item = (&str, &str)> {
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
        let (text, suffix) = rest.split_at(end);
        let length = if suffix.starts_with("\r\n") {
            2
        } else {
            usize::from(!suffix.is_empty())
        };
        let (ending, next) = suffix.split_at(length);
        rest = next;
        Some((text, ending))
    })
}

// A trim or deletion can bring distinct CR and LF breaks together. Extend
// the first to CRLF in that case so the later LF still marks its own line.
fn append_ending(output: &mut String, ending: &str) {
    if ending == "\n" && output.ends_with('\r') {
        output.push('\n');
    }
    output.push_str(ending);
}

fn filter<'a>(input: &'a str, mut keep: impl FnMut(&'a str) -> bool) -> String {
    let mut output = String::with_capacity(input.len());
    let mut separator = None;
    let mut tail = "";
    for (text, ending) in lines(input) {
        tail = ending;
        if keep(text) {
            if let Some(previous) = separator {
                append_ending(&mut output, previous);
            }
            output.push_str(text);
            separator = Some(ending);
        }
    }
    // Removing the last line must not add a trailing newline or change
    // its style. An entirely removed document stays empty.
    if separator.is_some() {
        append_ending(&mut output, tail);
    }
    output
}

fn ideograph(ch: char) -> bool {
    matches!(ch, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{2fa1f}' | '\u{30000}'..='\u{3347f}')
}

fn needs_space(left: char, right: char) -> bool {
    if ideograph(left) && ideograph(right) {
        return false;
    }
    let tight = "，。、；：？！…（）《》〈〉【】「」『』“”‘’";
    !tight.contains(left)
        && !tight.contains(right)
        && !"([{</-".contains(left)
        && !")]}>,.;:!?%/".contains(right)
}

fn join(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rows = lines(input).peekable();
    let mut continuing = false;
    while let Some((raw, ending)) = rows.next() {
        let text = if continuing { raw.trim_start() } else { raw };
        // Strip only the seam. Preserve the whitespace at paragraph edges
        // and the complete contents of every blank separator line.
        let left = text.trim_end();
        if let Some(last) = left.chars().next_back()
            && let Some((next, _)) = rows.peek()
            && let Some(first) = next.trim_start().chars().next()
        {
            output.push_str(left);
            if needs_space(last, first) {
                output.push(' ');
            }
            continuing = true;
        } else {
            output.push_str(text);
            output.push_str(ending);
            continuing = false;
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    #[test]
    fn trimming_and_deduplication_have_distinct_composable_order() {
        let input = "  会议要点\r\n会议要点\n\nBuild\r\n Build \r\n";
        let trim = apply(input, TrimLines).unwrap();
        assert_eq!(
            apply(&trim, Deduplicate).unwrap(),
            "会议要点\r\n\nBuild\r\n"
        );
        let unique = apply(input, Deduplicate).unwrap();
        assert_eq!(
            apply(&unique, TrimLines).unwrap(),
            "会议要点\r\n会议要点\n\nBuild\r\nBuild\r\n"
        );
        assert_eq!(
            apply(input, Trim).unwrap(),
            "会议要点\r\n会议要点\n\nBuild\r\n Build"
        );
        assert_eq!(apply(&trim, TrimLines).unwrap(), trim);
    }

    #[test]
    fn spacing_and_line_endings_are_independent() {
        assert_eq!(
            apply("  甲 \r\n \t\rB\t\n", TrimLines).unwrap(),
            "甲\r\n\rB\n"
        );
        assert_eq!(
            apply(" \r\n  甲 \r\n\u{3000}\nB\t\r", RemoveEmpty).unwrap(),
            "  甲 \r\nB\t\r"
        );
        assert_eq!(apply("a\r\nb\n \t", RemoveEmpty).unwrap(), "a\r\nb");
        assert_eq!(apply("a\r\nA\ra\nA", Deduplicate).unwrap(), "a\r\nA");
        assert_eq!(apply("a\nb\nb\r\n", Deduplicate).unwrap(), "a\nb\r\n");
        assert_eq!(apply("\n\r\n\n", Deduplicate).unwrap(), "\n");
        assert_eq!(apply("é\ne\u{301}\né", Deduplicate).unwrap(), "é\ne\u{301}");
    }

    #[test]
    fn adjoining_cr_and_lf_cannot_swallow_a_retained_blank_line() {
        assert_eq!(apply("a\r \nb", TrimLines).unwrap(), "a\r\n\nb");
        assert_eq!(apply("a\ra\r\n\nb", Deduplicate).unwrap(), "a\r\n\nb");
        assert_eq!(apply("a\ra\r\n\n", Deduplicate).unwrap(), "a\r\n\n");
        assert_eq!(apply("a\r \nb", RemoveEmpty).unwrap(), "a\rb");
    }

    #[test]
    fn soft_wraps_keep_paragraphs_and_distinguish_chinese_from_words() {
        let input = "  中  \r\n 文\r\nRust\n 语言\n，\n好！  \r\n \t\r\n\r\n  Hello,\rworld\n!\n";
        let expected = "  中文 Rust 语言，好！  \r\n \t\r\n\r\n  Hello, world!\n";
        assert_eq!(apply(input, JoinLines).unwrap(), expected);
        assert_eq!(apply(expected, JoinLines).unwrap(), expected);
        assert_eq!(
            apply("𠀀\n字\nA\nB\n(1\n)\n", JoinLines).unwrap(),
            "𠀀字 A B (1)\n"
        );
        assert_eq!(apply("a-\nb\n\nc \t", JoinLines).unwrap(), "a-b\n\nc \t");
    }

    #[test]
    fn case_mapping_preserves_other_text_and_empty_is_a_valid_preview() {
        assert_eq!(
            apply("中文 Straße\r\na", Upper).unwrap(),
            "中文 STRASSE\r\nA"
        );
        assert_eq!(apply("İ ΟΣ\r\n中文", Lower).unwrap(), "i\u{307} ος\r\n中文");
        for action in [
            Trim,
            TrimLines,
            RemoveEmpty,
            Deduplicate,
            JoinLines,
            Upper,
            Lower,
        ] {
            assert_eq!(apply("", action).unwrap(), "");
        }
        assert_eq!(apply("\t\u{a0}\n  \r\n", RemoveEmpty).unwrap(), "");
        assert_eq!(apply("\u{3000}\t\r\n", Trim).unwrap(), "");
    }

    #[test]
    fn input_output_and_physical_line_limits_are_checked_separately() {
        let exact = "\r\n".repeat(MAX_LINES);
        assert_eq!(apply(&exact, TrimLines).unwrap(), exact);
        assert!(apply(&(exact + "x"), RemoveEmpty).is_err());
        let exact = "İ".repeat(MAX_BYTES / 2);
        assert_eq!(apply(&exact, Trim).unwrap().len(), MAX_BYTES);
        assert!(apply(&exact, Lower).is_err());
        assert!(apply(&(exact + "x"), Upper).is_err());
    }
}
