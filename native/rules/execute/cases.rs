//! U07/U21 comparisons are observations, never candidates for activation.
//! The alternate inputs have no template answers or live destination.
use super::{Environment, Hook, Input, Meta, Origin, Outcome, Payload, Policy, Trial, Truth};
use crate::rules::{TrialRow, TrialValue, conditions::Field};
use crate::transform::links;
use std::sync::Arc;

pub(super) fn admits(policy: &Policy, origin: &Origin, html: bool) -> bool {
    policy
        .allows(&Meta {
            generation: 0,
            origin: origin.clone(),
            sensitive: false,
            own: false,
            text: true,
            html,
            image: None,
            complete: false,
        })
        .is_ok()
}

fn preview(data: &Payload, original: &Payload) -> TrialValue {
    let end = data.text.floor_char_boundary(512.min(data.text.len()));
    let mut excerpt = data.text[..end].to_owned();
    if end < data.text.len() {
        excerpt.push('…');
    }
    TrialValue {
        lines: crate::transform::physical_lines(&data.text).count(),
        changed: data != original,
        excerpt,
    }
}

fn denied(label: &'static str, reason: &'static str) -> TrialRow {
    TrialRow {
        save: Default::default(),
        label,
        condition: "隐私拦截",
        reason: reason.into(),
        caution: true,
        history: None,
        system: None,
        output: None,
        completed: 0,
        skipped: 0,
        planned: [0; 3],
    }
}

fn describe(t: &Trial, r: &Outcome) -> String {
    if r.blocked {
        return "禁存规则拦截，不保存也不回写".into();
    }
    if r.missing.is_some() {
        return "模板缺少必填项，已停止".into();
    }
    if r.error.is_some() {
        return "处理失败，已丢弃中间结果".into();
    }
    match t.selected {
        None => "前序命中后停止".into(),
        Some(Truth::No) => match t.field {
            Some(Field::Target) => "目标条件不符",
            Some(Field::Source) => "来源条件不符",
            Some(Field::Kind) => "类型不符",
            Some(Field::Contains) => "文字条件不符",
            Some(Field::Regex) => "正则条件不符",
            None => "没有条件命中",
        }
        .into(),
        Some(Truth::Unknown) => match t.field {
            Some(Field::Source) => "来源证据不足，跳过规则",
            Some(Field::Target) => "目标未知，跳过规则",
            _ => "无法确认条件，跳过规则",
        }
        .into(),
        Some(Truth::Yes) => {
            if let Some(why) = &t.first_skip {
                return format!("保护跳过 · {why}");
            }
            let title = t.actions.join(" → ");
            if t.target_only {
                format!("仅目标命中 · {title}")
            } else {
                title
            }
        }
    }
}

fn row(label: &'static str, input: &Input, t: &Trial, out: &Outcome, hide: bool) -> TrialRow {
    let candidate = |payload: &Option<Arc<Payload>>| {
        payload
            .as_ref()
            .filter(|_| !hide && !out.blocked)
            .map(|p| preview(p, &input.data))
    };
    let paste = out.output.is_some() && input.target.is_some();
    let rewrite = out.system.is_some() && input.data.html.is_none();
    TrialRow {
        save: if hide || out.blocked {
            Default::default()
        } else {
            out.save.clone()
        },
        label,
        condition: t.selected.map_or("未到达", Truth::label),
        reason: describe(t, out),
        caution: out.blocked
            || out.error.is_some()
            || out.missing.is_some()
            || t.skipped > 0
            || matches!(t.selected, None | Some(Truth::Unknown)),
        history: candidate(&out.history),
        system: candidate(&out.system),
        output: candidate(&out.output),
        completed: t.completed,
        skipped: t.skipped,
        planned: if hide || out.blocked {
            [0; 3]
        } else {
            [
                out.history.is_some() as u8,
                (paste || rewrite) as u8,
                paste as u8,
            ]
        },
    }
}

fn signed(text: &str) -> String {
    if links::inspect(text).is_ok() {
        let (base, tail) = text.split_at(text.find('#').unwrap_or(text.len()));
        let sep = if base.contains('?') { '&' } else { '?' };
        let candidate = format!("{base}{sep}signature=sample{tail}");
        if matches!(links::inspect(&candidate), Err(links::Skip::Signed)) {
            return candidate;
        }
    }
    "https://example.com/document?utm_source=sample&signature=sample#intro".into()
}

impl Environment {
    pub(super) fn compare_cases(
        &self,
        hook: Hook,
        selected: u64,
        original: (&Input, &Trial, &Outcome),
        hidden: bool,
        live: &impl Fn() -> bool,
    ) -> Option<Vec<TrialRow>> {
        if !matches!(hook, Hook::Copy | Hook::Paste | Hook::Save) {
            return Some(vec![]);
        }
        let (primary, t, r) = original;
        let mut rows = vec![row("主样本", primary, t, r, hidden)];
        let other = |label, source: Origin, target: Option<String>, text: Option<String>| {
            if !live() {
                return None;
            }
            if !admits(
                &self.policy,
                &source,
                text.is_none() && primary.data.html.is_some(),
            ) {
                return Some(denied(
                    label,
                    if self.policy.strict && !matches!(source, Origin::Verified(_)) {
                        "严格模式在读取前拦截"
                    } else {
                        "来源已排除，未读取正文"
                    },
                ));
            }
            let data = if let Some(text) = text {
                match self.policy.protect(Payload::plain(text)) {
                    Ok(data) => Arc::new(data),
                    Err(_) => return Some(denied(label, "样本未通过保护检查")),
                }
            } else {
                primary.data.clone()
            };
            let input = Input {
                data,
                source,
                target,
                answers: vec![],
            };
            let mut trial = Trial::default();
            let out = self.evaluate(hook, &input, Some(selected), Some(&mut trial), live)?;
            Some(row(label, &input, &trial, &out, hidden))
        };
        if hook == Hook::Paste {
            let wechat = if cfg!(windows) {
                "WeChat.exe"
            } else {
                "微信"
            };
            // Avoid offering the same simulated destination under another
            // platform's spelling. Aliases never enter predicate matching.
            let same_app = primary.target.as_deref().is_some_and(|id| {
                let name = crate::platform::application_name(id);
                ["微信", "WeChat", "Weixin", "xinWeChat", "WeChatAppEx"]
                    .iter()
                    .any(|known| name.eq_ignore_ascii_case(known))
            });
            let (target, label) = if same_app {
                if cfg!(windows) {
                    ("notepad.exe", "改投记事本")
                } else {
                    ("文本编辑", "改投文本编辑")
                }
            } else {
                (wechat, "改投微信")
            };
            rows.push(other(
                label,
                primary.source.clone(),
                Some(target.into()),
                None,
            )?);
            let source = if primary.source == Origin::Unknown {
                Origin::Inferred("模拟浏览器".into())
            } else {
                Origin::Unknown
            };
            rows.push(other("来源未核实时", source, primary.target.clone(), None)?);
            rows.push(other(
                "签名参数样本",
                primary.source.clone(),
                primary.target.clone(),
                Some(signed(&primary.data.text)),
            )?);
        } else {
            let (label, text) = if primary.data.text.contains("购物清单") {
                ("改用阅读计划", "阅读计划\n安装指南")
            } else {
                ("改用购物清单", "购物清单\n牛奶\n苹果")
            };
            rows.push(other(
                label,
                primary.source.clone(),
                None,
                Some(text.into()),
            )?);
            // Only an exclusion marker enters this branch: no user text, no
            // synthesized body. A hypothetical list is local and labelled.
            let mut policy = self.policy.clone();
            let (label, name) =
                if let Some(pattern) = policy.excluded.iter().find(|p| !p.trim().is_empty()) {
                    ("按排除名单模拟", pattern.trim().to_owned())
                } else {
                    let marker = "模拟排除应用".to_owned();
                    policy.excluded.push(marker.clone());
                    ("假设已排除来源", marker)
                };
            if !admits(&policy, &Origin::Verified(name), false) {
                rows.push(denied(label, "读取前拦截，不保存"));
            }
        }
        live().then_some(rows)
    }
}
