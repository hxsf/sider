//! Pure, local text actions. A request contains only an approved snapshot and
//! manual instructions. There are no platform, storage or dispatch handles.
pub mod json;
pub mod links;
mod markdown;
mod text;

use crate::{
    model::{Policy, ViewKey},
    platform::Payload,
};
use std::sync::Arc;

pub const MAX_STEPS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
pub struct Preview {
    pub request: u64,
    pub view: ViewKey,
    pub steps: Vec<Action>,
    pub bypass: bool,
    pub result: Option<Arc<Payload>>,
    pub params: Vec<Param>,
    pub notice: Option<String>,
    pub error: Option<String>,
    pub pending: bool,
}
impl Preview {
    pub fn ready(&self) -> bool {
        !self.pending
            && self.error.is_none()
            && self.result.as_ref().is_some_and(|d| !d.text.is_empty())
    }
}

#[derive(Clone)]
pub(crate) struct Instruction {
    pub action: Action,
    pub keep: Vec<usize>,
    pub template: Option<Arc<crate::template::Fill>>,
}

pub(crate) struct Work {
    pub request: u64,
    pub view: ViewKey,
    pub input: Arc<Payload>,
    pub plan: Vec<Instruction>,
    pub bypass: bool,
    pub policy: Policy,
}
impl Work {
    // An unmodified preview can borrow the existing immutable representation.
    // The delivery boundary always emits plain text, never the markup field.
    pub(crate) fn initial(&self) -> Preview {
        let pending = !self.bypass && !self.plan.is_empty();
        Preview {
            request: self.request,
            view: self.view,
            steps: self.plan.iter().map(|s| s.action).collect(),
            bypass: self.bypass,
            result: (!pending).then(|| self.input.clone()),
            params: Vec::new(),
            notice: None,
            error: None,
            pending,
        }
    }
    pub(crate) fn compute(self, live: impl Fn() -> bool) -> Option<Preview> {
        let mut preview = self.initial();
        if !preview.pending {
            return Some(preview);
        }
        let mut last = self.input.clone();
        let mut skipped = None;
        for step in &self.plan {
            if !live() {
                return None;
            }
            preview.params.clear();
            preview.notice = None;
            let result = match step.action {
                Action::CleanLink => match links::inspect(&last.text) {
                    Ok(fields) => {
                        let count = fields.len();
                        preview.params = fields
                            .into_iter()
                            .map(|field| Param {
                                index: field.index,
                                name: field.name,
                                value: field.value,
                                keep: step.keep.contains(&field.index),
                            })
                            .collect();
                        let removed = preview.params.iter().filter(|p| !p.keep).count();
                        preview.notice = Some(if count == 0 {
                            "未发现清单内的跟踪参数".into()
                        } else {
                            format!("移除 {removed} 项，保留 {} 项", count - removed)
                        });
                        links::clean(&last.text, &step.keep).map_err(|e| e.message().into())
                    }
                    Err(links::Skip::Unsupported) => {
                        Err("这一步需要一条完整的 HTTP 或 HTTPS 链接".into())
                    }
                    Err(skip) => {
                        skipped = Some(skip.message().to_owned());
                        continue;
                    }
                },
                Action::Template => match &step.template {
                    Some(fill) => {
                        preview.notice =
                            Some(format!("{} · 实填结果仅本次使用", fill.definition.name));
                        fill.render(&last.text).map_err(str::to_owned)
                    }
                    None => Err("请选择要使用的模板".into()),
                },
                Action::Markdown => {
                    preview.notice = Some("保留常用排版和链接文字，忽略样式及链接地址".into());
                    last.html
                        .as_deref()
                        .ok_or("没有可用的 HTML，请使用纯文本")
                        .and_then(markdown::convert)
                        .map_err(str::to_owned)
                }
                Action::PrettyJson | Action::CompactJson => {
                    json::format(&last.text, step.action == Action::PrettyJson)
                        .map_err(|e| e.message())
                }
                other => text::apply(&last.text, other).map_err(str::to_owned),
            };
            let next = match result {
                Err(error) => {
                    preview.error = Some(error);
                    break;
                }
                Ok(next) if next.is_empty() => {
                    last = Arc::new(Payload::plain(next));
                    preview.error = Some("处理结果为空，请撤销这一步再复制".into());
                    break;
                }
                Ok(next) => next,
            };
            if !live() {
                return None;
            }
            // A transform can itself introduce a protected literal. Check
            // each output before it becomes an input to another action.
            match self.policy.protect(Payload::plain(next)) {
                Ok(data) => last = Arc::new(data),
                Err(f) => {
                    preview.error = Some(f.message().to_owned());
                    break;
                }
            }
        }
        if let Some(info) = skipped {
            preview.notice = Some(info)
        } else if preview.error.is_none() && preview.notice.is_none() {
            let before = lines(&self.input.text);
            let after = lines(&last.text);
            preview.notice = Some(format!("{before} 行 → {after} 行"));
        }
        preview.pending = false;
        preview.result = Some(last);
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
