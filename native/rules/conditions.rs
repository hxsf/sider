//! F29/T28. Conditions see the original approved payload and evidence only.
//! Unknown is sticky under negation. The caller may act on Yes alone.
use crate::{
    platform::{FORMAT_LIMIT, Origin, Payload},
    transform::links,
};
use caseless::Caseless;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

pub const MAX_TESTS: usize = 16;
pub const MAX_REGEX_BYTES: usize = 256;
pub const MAX_REGEX_INPUT: usize = 64 * 1024;
const MAX_REGEX_TESTS: usize = 4;
const MAX_REGEX_PRODUCT: usize = 8 * 1024 * 1024;
const MAX_VALUE_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MatchMode {
    #[default]
    All,
    Any,
}

impl MatchMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部满足",
            Self::Any => "满足任一",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Field {
    Source,
    Target,
    Kind,
    Contains,
    Regex,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::Source => "来源应用",
            Self::Target => "目标应用",
            Self::Kind => "内容类型",
            Self::Contains => "包含文字",
            Self::Regex => "正则表达式",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Source => "仅匹配已确认的来源，应用全名不区分大小写",
            Self::Target => "仅匹配已确认的粘贴目标，复制时不可用",
            Self::Kind => "同一条记录可同时包含文字和 HTML，也可识别为链接、JSON 或颜色",
            Self::Contains => "在文字中按原样查找，区分大小写",
            Self::Regex => "表达式最多 256 字节，正文超过 64 KiB 或匹配成本过高时无法判定",
        }
    }
}

/// Physical representations can coexist with a semantic classification.
/// JSON means an object or array, color means an exact six-digit RGB swatch.
pub const KINDS: [(&str, &str); 5] = [
    ("text", "文字"),
    ("link", "网页链接"),
    ("json", "JSON 对象或数组"),
    ("color", "颜色 #RRGGBB"),
    ("html", "含 HTML"),
];

pub fn kind_label(kind: &str) -> Option<&'static str> {
    KINDS
        .iter()
        .find_map(|&(key, label)| (kind == key).then_some(label))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Truth {
    Yes,
    No,
    Unknown,
}

impl Truth {
    pub fn label(self) -> &'static str {
        match self {
            Self::Yes => "命中",
            Self::No => "未命中",
            Self::Unknown => "无法判定",
        }
    }
}

impl From<bool> for Truth {
    fn from(value: bool) -> Self {
        if value { Self::Yes } else { Self::No }
    }
}

impl std::ops::Not for Truth {
    type Output = Self;
    fn not(self) -> Self {
        match self {
            Self::Yes => Self::No,
            Self::No => Self::Yes,
            Self::Unknown => Self::Unknown,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Test {
    pub field: Field,
    pub value: String,
    pub not: bool,
}

// A rule may contain private app names or text. Diagnostics must omit values.
impl std::fmt::Debug for Test {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Test")
            .field("field", &self.field)
            .field("not", &self.not)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conditions {
    pub mode: MatchMode,
    pub tests: Vec<Test>,
}

impl Conditions {
    pub fn has_target(&self) -> bool {
        self.tests.iter().any(|t| t.field == Field::Target)
    }

    fn check_limits(&self) -> Result<(), &'static str> {
        if self.tests.len() > MAX_TESTS {
            return Err("每组最多 16 个条件");
        }
        if self
            .tests
            .iter()
            .filter(|t| t.field == Field::Regex)
            .count()
            > MAX_REGEX_TESTS
        {
            return Err("每组最多 4 个正则条件");
        }
        Ok(())
    }

    /// Save an unconfirmed application scope as a blank field. Never turn
    /// missing evidence into a wildcard or enable it without a new trial.
    pub fn validate_draft(&self, allow_target: bool) -> Result<(), &'static str> {
        self.check_limits()?;
        if !allow_target && self.has_target() {
            return Err("复制时没有粘贴目标，请移除目标应用条件");
        }
        let mut filled = self.clone();
        filled.tests.retain(|test| {
            !matches!(test.field, Field::Source | Field::Target) || !test.value.is_empty()
        });
        filled.validate(allow_target)
    }
    pub fn validate(&self, allow_target: bool) -> Result<(), &'static str> {
        self.check_limits()?;
        if !allow_target && self.has_target() {
            return Err("复制时没有粘贴目标，请移除目标应用条件");
        }
        for t in &self.tests {
            t.check_value()?;
            if t.field == Field::Regex {
                compile(&t.value)?;
            }
        }
        Ok(())
    }

    pub fn evaluate(&self, data: &Payload, source: &Origin, target: Option<&str>) -> Truth {
        self.evaluate_with_reason(data, source, target).0
    }

    /// The second result flags an Any match with no proven non-target match.
    /// All of zero tests is explicitly unconditional. Any of zero is false.
    pub fn evaluate_with_reason(
        &self,
        data: &Payload,
        source: &Origin,
        target: Option<&str>,
    ) -> (Truth, bool) {
        let (result, target_only, _) = self.decision(data, source, target);
        (result, target_only)
    }

    /// Preserve the decisive field during the same bounded evaluation. A
    /// diagnostic must not run the expression a second time.
    pub(super) fn decision(
        &self,
        data: &Payload,
        source: &Origin,
        target: Option<&str>,
    ) -> (Truth, bool, Option<Field>) {
        let (result, target_only, at) = self.decision_index(data, source, target);
        (result, target_only, at.map(|i| self.tests[i].field))
    }

    // Keep the exact row rather than just its field: several predicates
    // may concern the same application, text or regular expression.
    pub(super) fn decision_index(
        &self,
        data: &Payload,
        source: &Origin,
        target: Option<&str>,
    ) -> (Truth, bool, Option<usize>) {
        if self.check_limits().is_err() {
            return (Truth::Unknown, false, None);
        }
        let mut result = Truth::from(self.mode == MatchMode::All);
        let mut unknown = None;
        let mut target_match = None;
        for (index, test) in self.tests.iter().enumerate() {
            match (self.mode, test.evaluate(data, source, target)) {
                (MatchMode::All, Truth::No) => return (Truth::No, false, Some(index)),
                (MatchMode::Any, Truth::Yes) if test.field != Field::Target => {
                    return (Truth::Yes, false, Some(index));
                }
                (MatchMode::Any, Truth::Yes) => {
                    result = Truth::Yes;
                    target_match.get_or_insert(index);
                }
                (_, Truth::Unknown) if self.mode == MatchMode::All || result != Truth::Yes => {
                    result = Truth::Unknown;
                    unknown.get_or_insert(index);
                }
                _ => (),
            }
        }
        let target_only = self.mode == MatchMode::Any && result == Truth::Yes;
        (
            result,
            target_only,
            if target_only { target_match } else { unknown },
        )
    }
}

impl Test {
    fn check_value(&self) -> Result<(), &'static str> {
        if self.value.len() > MAX_VALUE_BYTES {
            return Err("单个条件值不能超过 4 KiB");
        }
        if self.value.is_empty() || self.value.contains('\0') {
            return Err("请填写有效的条件值");
        }
        match self.field {
            Field::Source | Field::Target if !valid_name(&self.value) => Err("请填写应用全名"),
            Field::Kind if kind_label(&self.value).is_none() => Err("请选择支持的内容类型"),
            Field::Regex if self.value.len() > MAX_REGEX_BYTES => {
                Err("正则表达式不能超过 256 字节")
            }
            _ => Ok(()),
        }
    }

    pub fn evaluate(&self, data: &Payload, source: &Origin, target: Option<&str>) -> Truth {
        if self.check_value().is_err() {
            return Truth::Unknown;
        }
        let result = match self.field {
            Field::Source => match source {
                Origin::Verified(name) => app(name, &self.value),
                Origin::Inferred(_) | Origin::Unknown | Origin::Manual => Truth::Unknown,
            },
            Field::Target => target.map_or(Truth::Unknown, |name| app(name, &self.value)),
            Field::Kind => classify(data, &self.value),
            Field::Contains | Field::Regex if data.image.is_some() => Truth::Unknown,
            Field::Contains if data.text.len() > FORMAT_LIMIT => Truth::Unknown,
            Field::Contains => data.text.contains(&self.value).into(),
            Field::Regex => regex_match(&self.value, &data.text),
        };
        if self.not { !result } else { result }
    }
}

fn valid_name(s: &str) -> bool {
    s.len() <= MAX_VALUE_BYTES && !s.trim().is_empty() && !s.trim().chars().any(char::is_control)
}

fn app(observed: &str, expected: &str) -> Truth {
    if !valid_name(observed) {
        return Truth::Unknown;
    }
    observed
        .trim()
        .chars()
        .default_caseless_match(expected.trim().chars())
        .into()
}

fn classify(data: &Payload, kind: &str) -> Truth {
    if data.text.len() > FORMAT_LIMIT || data.html.as_ref().is_some_and(|s| s.len() > FORMAT_LIMIT)
    {
        return Truth::Unknown;
    }
    let text = data.text.trim();
    match kind {
        "text" => (!data.text.is_empty()).into(),
        "html" => data.html.is_some().into(),
        "color" => text
            .strip_prefix('#')
            .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .into(),
        "json" => (text.starts_with(['{', '['])
            && serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok())
        .into(),
        "link" => {
            if !text.split_once("://").is_some_and(|(scheme, _)| {
                scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
            }) {
                return Truth::No;
            }
            match links::inspect(text) {
                Ok(_) | Err(links::Skip::Signed) => Truth::Yes,
                Err(_) => Truth::Unknown,
            }
        }
        _ => Truth::Unknown,
    }
}

fn compile(pattern: &str) -> Result<Regex, &'static str> {
    RegexBuilder::new(pattern)
        .nest_limit(32)
        .size_limit(128 * 1024)
        .dfa_size_limit(256 * 1024)
        .build()
        .map_err(|e| match e {
            regex::Error::CompiledTooBig(_) => "正则展开后过大，请简化重复次数和字符类",
            _ => "正则表达式无效，请检查括号、转义或嵌套层数",
        })
}

fn regex_match(pattern: &str, text: &str) -> Truth {
    // Source length alone does not account for counted repeats. Also bound
    // the compiled automaton above and never test a truncated body.
    if text.len() > MAX_REGEX_INPUT || pattern.len() * text.len() > MAX_REGEX_PRODUCT {
        return Truth::Unknown;
    }
    compile(pattern).map_or(Truth::Unknown, |re| re.is_match(text).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test(field: Field, value: &str) -> Test {
        Test {
            field,
            value: value.into(),
            not: false,
        }
    }

    fn group(mode: MatchMode, tests: Vec<Test>) -> Conditions {
        Conditions { mode, tests }
    }

    #[test]
    fn all_and_any_resolve_all_pairs_including_unknown_in_both_orders() {
        use Truth::{No, Unknown, Yes};
        let data = Payload::plain("yes");
        let inputs = [
            test(Field::Contains, "yes"),
            test(Field::Contains, "no"),
            test(Field::Source, "Editor"),
        ];
        let all = [[Yes, No, Unknown], [No, No, No], [Unknown, No, Unknown]];
        let any = [[Yes, Yes, Yes], [Yes, No, Unknown], [Yes, Unknown, Unknown]];
        for (mode, table) in [(MatchMode::All, all), (MatchMode::Any, any)] {
            for (i, a) in inputs.iter().enumerate() {
                for (j, b) in inputs.iter().enumerate() {
                    let c = group(mode, vec![a.clone(), b.clone()]);
                    assert_eq!(c.evaluate(&data, &Origin::Unknown, None), table[i][j]);
                }
            }
        }
        assert_eq!(
            Conditions::default().evaluate(&data, &Origin::Unknown, None),
            Yes
        );
        assert_eq!(
            group(MatchMode::Any, vec![]).evaluate(&data, &Origin::Unknown, None),
            No
        );
    }

    #[test]
    fn application_conditions_require_evidence_and_the_whole_name() {
        let data = Payload::plain("Editor");
        let mut source = test(Field::Source, "  STRASSE  ");
        let known = Origin::Verified("Straße".into());
        let other = Origin::Verified("Straße Pro".into());
        assert_eq!(source.evaluate(&data, &known, None), Truth::Yes);
        assert_eq!(source.evaluate(&data, &other, None), Truth::No);
        source.not = true;
        assert_eq!(source.evaluate(&data, &known, None), Truth::No);
        assert_eq!(source.evaluate(&data, &other, None), Truth::Yes);
        for evidence in [
            Origin::Unknown,
            Origin::Manual,
            Origin::Inferred("Editor".into()),
            Origin::Verified(" ".into()),
        ] {
            assert_eq!(source.evaluate(&data, &evidence, None), Truth::Unknown);
        }
        let target = Test {
            not: true,
            ..test(Field::Target, "Editor")
        };
        for name in [None, Some("  "), Some("x\0y")] {
            assert_eq!(target.evaluate(&data, &known, name), Truth::Unknown);
        }
        assert_eq!(target.evaluate(&data, &known, Some(" editor ")), Truth::No);
        assert_eq!(
            target.evaluate(&data, &known, Some("Editor Helper")),
            Truth::Yes
        );
    }

    #[test]
    fn t28_copy_refuses_target_tests_and_only_a_proven_target_gets_the_reason() {
        let data = Payload::plain("approved");
        let target = test(Field::Target, "Notes");
        let source = test(Field::Source, "Editor");
        for tests in [
            vec![source.clone(), target.clone()],
            vec![target.clone(), source.clone()],
        ] {
            let c = group(MatchMode::Any, tests);
            assert!(c.has_target() && c.validate(false).is_err());
            assert!(c.validate(true).is_ok());
            assert_eq!(
                c.evaluate_with_reason(&data, &Origin::Unknown, Some("Notes")),
                (Truth::Yes, true)
            );
            assert_eq!(
                c.evaluate_with_reason(&data, &Origin::Verified("Editor".into()), Some("Notes")),
                (Truth::Yes, false)
            );
            assert_eq!(
                c.evaluate_with_reason(&data, &Origin::Unknown, Some("Other")),
                (Truth::Unknown, false)
            );
        }
        let c = group(MatchMode::All, vec![target, source]);
        assert_eq!(
            c.evaluate_with_reason(&data, &Origin::Unknown, Some("Notes")),
            (Truth::Unknown, false)
        );
    }

    #[test]
    fn reason_keeps_the_actual_predicate_without_mistaking_unknown_for_a_negated_match() {
        let data = Payload::plain("approved");
        let unknown = Test {
            not: true,
            ..test(Field::Source, "Private")
        };
        let target = Test {
            not: true,
            ..test(Field::Target, "Other")
        };
        let mut c = group(
            MatchMode::Any,
            vec![unknown, target, test(Field::Target, "Notes")],
        );
        assert_eq!(
            c.decision_index(&data, &Origin::Unknown, None),
            (Truth::Unknown, false, Some(0))
        );
        assert_eq!(
            c.decision_index(&data, &Origin::Unknown, Some("Notes")),
            (Truth::Yes, true, Some(1))
        );
        c.tests.extend([
            test(Field::Contains, "missing"),
            test(Field::Contains, "approved"),
            test(Field::Contains, "app"),
        ]);
        assert_eq!(
            c.decision_index(&data, &Origin::Unknown, Some("Notes")),
            (Truth::Yes, false, Some(4))
        );
        c.mode = MatchMode::All;
        assert_eq!(
            c.decision_index(&data, &Origin::Unknown, Some("Notes")),
            (Truth::No, false, Some(3))
        );
        c.tests.remove(3);
        assert_eq!(
            c.decision_index(&data, &Origin::Unknown, Some("Notes")),
            (Truth::Unknown, false, Some(0))
        );
    }

    #[test]
    fn text_search_is_literal_and_kinds_can_coexist_without_inspecting_markup() {
        let data = Payload {
            image: None,
            text: "aXb".into(),
            html: Some("<b>other</b>".into()),
        };
        let check = |field, value| test(field, value).evaluate(&data, &Origin::Manual, None);
        assert_eq!(check(Field::Contains, "a.b"), Truth::No);
        assert_eq!(check(Field::Contains, "axb"), Truth::No);
        assert_eq!(check(Field::Contains, "other"), Truth::No);
        assert_eq!(check(Field::Regex, "^a.b$"), Truth::Yes);
        assert_eq!(check(Field::Kind, "html"), Truth::Yes);
        assert_eq!(check(Field::Kind, "text"), Truth::Yes);
        for (kind, yes, no) in [
            ("link", "HTTPS://e.test/a?sig=x", "web page"),
            ("json", r#"{"id":[1,2]}"#, r#"{"id":1,}"#),
            ("color", " #AbC123 ", "#0000ZZ"),
        ] {
            let c = test(Field::Kind, kind);
            assert_eq!(
                c.evaluate(&Payload::plain(yes), &Origin::Unknown, None),
                Truth::Yes
            );
            assert_eq!(
                c.evaluate(&Payload::plain(no), &Origin::Unknown, None),
                Truth::No
            );
        }
    }

    #[test]
    fn regex_failures_and_cost_limits_never_turn_into_negative_matches() {
        let small = Payload::plain("x");
        for pattern in [
            "private marker(".into(),
            "a{1000000}".into(),
            "字".repeat(86),
            format!("{}x{}", "(".repeat(40), ")".repeat(40)),
        ] {
            let mut item = test(Field::Regex, &pattern);
            item.not = true;
            let c = group(MatchMode::All, vec![item]);
            let error = c.validate(false).unwrap_err();
            assert!(
                !error.contains("private marker") && !format!("{c:?}").contains("private marker")
            );
            assert_eq!(c.evaluate(&small, &Origin::Unknown, None), Truth::Unknown);
        }
        let mut full = Payload::plain("x".repeat(MAX_REGEX_INPUT));
        let re = Test {
            not: true,
            ..test(Field::Regex, "^x+$")
        };
        assert_eq!(re.evaluate(&full, &Origin::Unknown, None), Truth::No);
        full.text.push('x');
        assert_eq!(re.evaluate(&full, &Origin::Unknown, None), Truth::Unknown);
        let long = test(Field::Regex, &"x".repeat(MAX_REGEX_BYTES));
        let mut text = Payload::plain("x".repeat(MAX_REGEX_PRODUCT / MAX_REGEX_BYTES));
        assert_eq!(long.evaluate(&text, &Origin::Unknown, None), Truth::Yes);
        text.text.push('x');
        assert_eq!(long.evaluate(&text, &Origin::Unknown, None), Truth::Unknown);
        let mut many = group(MatchMode::All, vec![re; MAX_REGEX_TESTS + 1]);
        assert!(many.validate(true).is_err());
        assert_eq!(
            many.evaluate(&small, &Origin::Unknown, None),
            Truth::Unknown
        );
        many.tests = vec![test(Field::Contains, "x"); MAX_TESTS + 1];
        assert!(many.validate(true).is_err());
    }

    #[test]
    fn saved_conditions_require_all_fields_and_valid_argument_domains() {
        let saved = group(
            MatchMode::Any,
            vec![test(Field::Kind, "link"), test(Field::Regex, r"^\p{Han}+$")],
        );
        assert!(saved.validate(false).is_ok());
        let bytes = serde_json::to_vec(&saved).unwrap();
        assert_eq!(serde_json::from_slice::<Conditions>(&bytes).unwrap(), saved);
        for bad in [
            r#"{}"#,
            r#"{"mode":"All"}"#,
            r#"{"mode":"All","tests":[],"typo":true}"#,
            r#"{"mode":"Other","tests":[]}"#,
            r#"{"mode":"All","tests":[{"field":"Source","value":"a"}]}"#,
            r#"{"mode":"Any","tests":[{"field":"Image","value":"a","not":false}]}"#,
        ] {
            assert!(serde_json::from_str::<Conditions>(bad).is_err());
        }
        for item in [
            test(Field::Source, " "),
            test(Field::Target, ""),
            test(Field::Kind, "image"),
            test(Field::Contains, ""),
            test(Field::Regex, ""),
        ] {
            assert!(group(MatchMode::All, vec![item]).validate(true).is_err());
        }
    }
}
