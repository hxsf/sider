//! Pure, local text actions. A request contains only an approved snapshot and
//! manual instructions. There are no platform, storage or dispatch handles.
pub mod json;
pub mod links;
mod markdown;
pub mod text;
pub use text::lines as physical_lines;

use crate::{
    model::{Policy, ViewKey},
    platform::Payload,
};
use std::sync::Arc;

pub const MAX_STEPS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Action {
    CleanLink,
    PrettyJson,
    CompactJson,
    Markdown,
    Template,
    Trim,
    TrimLines,
    RemoveEmpty,
    Deduplicate,
    JoinLines,
    Upper,
    Lower,
}
impl Action {
    pub fn title(self) -> &'static str {
        match self {
            Self::CleanLink => "清理跟踪参数",
            Self::PrettyJson => "JSON 排版",
            Self::CompactJson => "压缩 JSON",
            Self::Markdown => "HTML 转 Markdown",
            Self::Template => "套用模板",
            Self::Trim => "修剪首尾",
            Self::TrimLines => "逐行修剪",
            Self::RemoveEmpty => "删除空行",
            Self::Deduplicate => "去除重复行",
            Self::JoinLines => "合并断行",
            Self::Upper => "转为大写",
            Self::Lower => "转为小写",
        }
    }
}

#[derive(Clone)]
pub struct Param {
    pub index: usize,
    pub name: String,
    pub value: String,
    pub keep: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JsonCheck {
    pub fields: usize,
    pub before: usize,
    pub after: usize,
}

/// Display facts only. Never retain URLs, parameter values or rule answers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PasteAction {
    pub rule: crate::rules::Pin,
    pub action: Action,
    pub removed: Option<usize>,
}
pub struct Preview {
    pub request: u64,
    pub view: ViewKey,
    pub steps: Vec<Action>,
    pub bypass: bool,
    /// Only a complete result can provide a count. No old text, matched
    /// definition or form value is copied into a bypass for its label.
    pub(crate) verified_steps: Option<usize>,
    // Keep the rule prefix separate. A user can append steps before opening
    // a template, and some manual or workflow steps may have been skipped.
    verified_rule_steps: Option<usize>,
    pub result: Option<Arc<Payload>>,
    pub params: Vec<Param>,
    pub notice: Option<String>,
    pub error: Option<String>,
    // A successful manual text step can remove all characters. Keep this
    // distinct from a missing result, failed transform, or empty template.
    empty_cleanup: bool,
    pub pending: bool,
    pub automatic: bool,
    pub frozen: bool,
    pub matched: Vec<String>,
    pub matched_pins: Vec<crate::rules::Pin>,
    paste_revision: Option<u64>,
    paste_conditions: Vec<Option<usize>>,
    paste_actions: Vec<PasteAction>,
    json_check: Option<JsonCheck>,
    damaged_json: bool,
    /// Last permitted rule output upstream of a manual edit. Never a history item.
    pub automatic_result: Option<Arc<Payload>>,
    pub missing: Option<crate::rules::Missing>,
    pub transient: bool,
}
impl Preview {
    /// Evaluated with the pinned rule, never reconstructed from the result.
    /// An All match needs no single index, even for an empty condition set.
    pub fn paste_conditions(&self, book: &crate::rules::book::Book) -> &[Option<usize>] {
        if self.paste_revision == Some(book.revision)
            && !self.pending
            && !self.bypass
            && !self.frozen
        {
            &self.paste_conditions
        } else {
            &[]
        }
    }
    /// Executed, successful rule steps only. Never infer them from the
    /// number of matching rules, workflow pins or requested manual steps.
    pub fn verified_rule_steps(&self) -> Option<usize> {
        self.verified_rule_steps
            .filter(|_| self.ready() && self.automatic && !self.bypass && !self.frozen)
    }
    /// A failed post-mask JSON check is not a successful preview. Only the
    /// dedicated, explicitly reviewed plain-text copy may use these bytes.
    pub fn damaged_json_text(&self) -> bool {
        self.damaged_json
            && !self.pending
            && !self.frozen
            && !self.bypass
            && self.error.is_some()
            && self.missing.is_none()
            && matches!(
                self.steps.last(),
                Some(Action::PrettyJson | Action::CompactJson)
            )
            && self
                .result
                .as_ref()
                .is_some_and(|p| !p.text.is_empty() && p.html.is_none() && p.image.is_none())
    }
    pub fn checked_json(&self) -> Option<JsonCheck> {
        self.json_check
            .filter(|_| self.ready() && !self.bypass && !self.frozen)
    }
    pub fn paste_actions(&self) -> &[PasteAction] {
        if self.automatic && self.ready() && !self.bypass && !self.frozen {
            &self.paste_actions
        } else {
            &[]
        }
    }
    pub fn removed_tracking(&self) -> Option<usize> {
        self.paste_actions()
            .iter()
            .filter_map(|s| s.removed)
            .reduce(|n, count| n + count)
    }
    pub fn last_manual_step(&self) -> Option<usize> {
        let n = self.paste_actions().len() + self.steps.len();
        (!self.steps.is_empty()
            && self.ready()
            && !self.frozen
            && !self.bypass
            && self.verified_steps == Some(n))
        .then_some(n)
    }
    pub fn bypassed_steps(&self) -> Option<usize> {
        self.verified_steps
            .filter(|_| self.bypass && self.ready() && !self.frozen)
    }
    pub fn empty_cleanup(&self) -> bool {
        self.empty_cleanup
            && !self.pending
            && !self.bypass
            && self
                .result
                .as_ref()
                .is_some_and(|data| data.text.is_empty())
    }
    pub fn processed(&self) -> bool {
        !self.bypass && (!self.steps.is_empty() || !self.matched.is_empty())
    }
    pub fn has_steps(&self) -> bool {
        self.automatic || !self.steps.is_empty()
    }
    pub fn ready(&self) -> bool {
        !self.pending
            && self.error.is_none()
            && self.result.as_ref().is_some_and(|d| !d.text.is_empty())
    }
}

#[derive(Clone)]
pub(crate) struct Instruction {
    pub action: Action,
    pub keep: Vec<links::Parameter>,
    pub template: Option<Arc<crate::template::Fill>>,
}

#[derive(Clone)]
pub(crate) struct Automatic {
    pub env: crate::rules::execute::Environment,
    pub input: crate::rules::execute::Input,
}
pub(crate) struct Work {
    pub automatic: Option<Automatic>,
    pub request: u64,
    pub view: ViewKey,
    pub input: Arc<Payload>,
    pub protected: bool,
    pub plan: Vec<Instruction>,
    pub bypass: bool,
    pub policy: Policy,
}
impl Work {
    // An unmodified preview can borrow the existing immutable representation.
    // The delivery boundary always emits plain text, never the markup field.
    pub(crate) fn initial(&self) -> Preview {
        let pending = !self.bypass && (!self.plan.is_empty() || self.automatic.is_some());
        Preview {
            automatic: self.automatic.is_some(),
            frozen: false,
            matched: vec![],
            matched_pins: vec![],
            paste_revision: None,
            paste_conditions: vec![],
            paste_actions: vec![],
            json_check: None,
            damaged_json: false,
            automatic_result: None,
            missing: None,
            transient: false,
            request: self.request,
            view: self.view,
            steps: self.plan.iter().map(|s| s.action).collect(),
            bypass: self.bypass,
            verified_steps: None,
            verified_rule_steps: None,
            result: (!pending).then(|| self.input.clone()),
            params: Vec::new(),
            notice: None,
            error: None,
            empty_cleanup: false,
            pending,
        }
    }
    pub(crate) fn compute(self, live: impl Fn() -> bool) -> Option<Preview> {
        let mut preview = self.initial();
        if !preview.pending {
            return Some(preview);
        }
        let mut last = self.input.clone();
        let mut completed = 0;
        if let Some(auto) = &self.automatic {
            let evaluated = auto
                .env
                .run(crate::rules::Hook::Paste, &auto.input, None, &live)?;
            preview.matched = evaluated.matched;
            preview.matched_pins = evaluated.matched_pins;
            preview.paste_revision = Some(auto.env.book.revision);
            preview.paste_conditions = evaluated.paste_conditions;
            preview.transient = evaluated.transient;
            if let Some(output) = evaluated.output {
                preview.paste_actions = evaluated.paste_actions;
                completed = evaluated.paste_steps;
                if !preview.matched.is_empty() {
                    preview.verified_rule_steps = Some(completed);
                }
                if !self.plan.is_empty() && !preview.matched.is_empty() {
                    preview.automatic_result = Some(output.clone());
                }
                last = output;
            } else {
                preview.pending = false;
                preview.error = evaluated.error;
                preview.missing = evaluated.missing;
                return live().then_some(preview);
            }
        }
        let mut skipped = None;
        for (index, step) in self.plan.iter().enumerate() {
            if !live() {
                return None;
            }
            preview.params.clear();
            preview.notice = None;
            let check_masked;
            let next = match render(step, &last) {
                Err(error) => {
                    preview.error = Some(error);
                    break;
                }
                Ok(out) => {
                    check_masked = out.json_will_change(&self.policy);
                    preview.params = out.params;
                    preview.notice = out.notice;
                    if index + 1 == self.plan.len()
                        && let Some(fields) = out.json_fields
                    {
                        if check_masked || self.protected {
                            preview.notice = Some("已检查脱敏后的 JSON，请核对实际内容".into());
                        } else {
                            preview.json_check = Some(JsonCheck {
                                fields,
                                before: lines(&last.text),
                                after: lines(&out.text),
                            });
                        }
                    }
                    if out.skipped {
                        skipped = preview.notice.take();
                        continue;
                    }
                    if out.text.is_empty() {
                        preview.empty_cleanup = index + 1 == self.plan.len()
                            && matches!(
                                step.action,
                                Action::Trim
                                    | Action::TrimLines
                                    | Action::RemoveEmpty
                                    | Action::Deduplicate
                                    | Action::JoinLines
                                    | Action::Upper
                                    | Action::Lower
                            );
                        preview.error = Some(if preview.empty_cleanup {
                            format!("处理结果为空 · {} 行 → 0 行", lines(&last.text))
                        } else {
                            "处理结果为空，请撤销这一步再复制".into()
                        });
                        last = Arc::new(Payload::plain(""));
                        break;
                    }
                    out.text
                }
            };
            if !live() {
                return None;
            }
            // A transform can itself introduce a protected literal. Check
            // each output before it becomes an input to another action.
            match self.policy.protect(Payload::plain(next)) {
                Ok(data) => {
                    if check_masked && !valid_after_mask(&data.text) {
                        preview.damaged_json = index + 1 == self.plan.len();
                        preview.notice = None;
                        preview.error = Some(
                            if preview.damaged_json {
                                "遮盖改变了 JSON 结构，仅可核对后复制纯文本"
                            } else {
                                "遮盖改变了 JSON 结构，后续步骤已停止"
                            }
                            .into(),
                        );
                        if preview.damaged_json {
                            last = Arc::new(data);
                        }
                        break;
                    }
                    last = Arc::new(data);
                    completed += 1;
                }
                Err(f) => {
                    preview.error = Some(f.message().to_owned());
                    break;
                }
            }
        }
        if let Some(info) = skipped {
            preview.notice = Some(info)
        } else if preview.error.is_none() && preview.notice.is_none() {
            let (before, after) = match preview.json_check {
                Some(stats) if !preview.automatic && self.plan.len() == 1 => {
                    (stats.before, stats.after)
                }
                _ => (lines(&self.input.text), lines(&last.text)),
            };
            preview.notice = Some(format!("{before} 行 → {after} 行"));
        }
        if preview.automatic && preview.error.is_none() {
            let label = if preview.matched.is_empty() {
                "未命中粘贴规则".into()
            } else if preview.paste_actions.is_empty() {
                "规则未执行转换".into()
            } else {
                format!("已应用 {}", preview.matched.join(" → "))
            };
            preview.notice = Some(match preview.notice.take() {
                Some(note) => format!("{label} · {note}"),
                None => label,
            });
        }
        preview.pending = false;
        preview.result = Some(last);
        if preview.ready() {
            preview.verified_steps = Some(completed);
        }
        live().then_some(preview)
    }
}
fn lines(s: &str) -> usize {
    if s.is_empty() {
        return 0;
    }
    let mut n = 0;
    let mut cr = false;
    for &b in s.as_bytes() {
        if b == b'\r' || (b == b'\n' && !cr) {
            n += 1;
        }
        cr = b == b'\r';
    }
    n + usize::from(!s.ends_with(['\r', '\n']))
}

#[derive(Default)]
pub(crate) struct Render {
    pub text: String,
    pub skipped: bool,
    pub params: Vec<Param>,
    pub notice: Option<String>,
    json_fields: Option<usize>,
}

impl Render {
    pub(crate) fn json_will_change(&self, policy: &Policy) -> bool {
        self.json_fields.is_some()
            && policy
                .mask
                .as_ref()
                .is_some_and(|mask| self.text.contains(mask))
    }
}

pub(crate) fn valid_after_mask(text: &str) -> bool {
    json::checked(text, false).is_ok()
}
/// Used by manual editing, rule previews, simulation and live execution.
pub(crate) fn render(step: &Instruction, last: &Payload) -> Result<Render, String> {
    let mut out = Render::default();
    let result: Result<String, String> = match step.action {
        Action::CleanLink => match links::inspect(&last.text) {
            Ok(fields) => {
                // A later automatic prefix can change a manual step's URL.
                // Never transfer a checked box to another occurrence by index.
                if !step.keep.iter().all(|old| fields.contains(old)) {
                    return Err("链接参数已变化，请撤销清理后重新选择".into());
                }
                let keep: Vec<usize> = step.keep.iter().map(|p| p.index).collect();
                let count = fields.len();
                out.params = fields
                    .into_iter()
                    .map(|field| Param {
                        index: field.index,
                        name: field.name,
                        value: field.value,
                        keep: keep.contains(&field.index),
                    })
                    .collect();
                let removed = out.params.iter().filter(|p| !p.keep).count();
                out.notice = Some(if count == 0 {
                    "未发现清单内的跟踪参数".into()
                } else {
                    format!("移除 {removed} 项，保留 {} 项", count - removed)
                });
                links::clean(&last.text, &keep).map_err(|e| e.message().into())
            }
            Err(links::Skip::Unsupported) => Err("这一步需要一条完整的 HTTP 或 HTTPS 链接".into()),
            Err(skip) => {
                out.notice = Some(skip.message().to_owned());
                out.skipped = true;
                return Ok(out);
            }
        },
        Action::Template => match &step.template {
            Some(fill) => {
                out.notice = Some(format!("{} · 实填结果仅本次使用", fill.definition.name));
                fill.render(&last.text).map_err(str::to_owned)
            }
            None => Err("请选择要使用的模板".into()),
        },
        Action::Markdown => {
            out.notice = Some("保留常用排版和链接文字，忽略样式及链接地址".into());
            last.html
                .as_deref()
                .ok_or("没有可用的 HTML，请使用纯文本")
                .and_then(markdown::convert)
                .map_err(str::to_owned)
        }
        Action::PrettyJson | Action::CompactJson => {
            json::checked(&last.text, step.action == Action::PrettyJson)
                .map(|(text, fields)| {
                    out.json_fields = Some(fields);
                    text
                })
                .map_err(|e| e.message())
        }
        other => text::apply(&last.text, other).map_err(str::to_owned),
    };

    out.text = result?;
    Ok(out)
}

/// Limit for replaying a stored HTML fragment, independent of capture size.
pub const KEEP_HTML_LIMIT: usize = 64 * 1024;

/// Offer raw-format output only for the same bounded static subset as the
/// offline converter. Other fragments remain available as approved text.
pub(crate) fn can_keep_markup(html: &str) -> bool {
    html.len() <= KEEP_HTML_LIMIT && markdown::convert(html).is_ok()
}

#[cfg(test)]
mod binding_tests {
    use super::*;
    #[test]
    fn a_different_url_cannot_inherit_a_manually_kept_parameter_by_position() {
        let old = "https://example.com/?id=2&utm_source=chosen";
        let step = Instruction {
            action: Action::CleanLink,
            keep: links::inspect(old).unwrap(),
            template: None,
        };
        for changed in [
            "https://example.com/?id=2&utm_source=other",
            "https://example.com/?id=2&utm_campaign=chosen",
        ] {
            assert!(render(&step, &Payload::plain(changed)).is_err());
        }
        assert_eq!(render(&step, &Payload::plain(old)).unwrap().text, old);
    }
}
