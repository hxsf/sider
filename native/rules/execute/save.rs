//! The history candidate is frozen on entry. Only the eventual history
//! representation and its metadata can change; the system lane is separate.
use super::{Environment, Hook, Input, Outcome, Payload, Pin, Trial, Truth, plan};
use std::sync::Arc;

impl Environment {
    pub(super) fn finish_save(
        &self,
        input: &Input,
        proposal: Option<u64>,
        result: &mut Outcome,
        mut trial: Option<&mut Trial>,
        live: &impl Fn() -> bool,
    ) -> Option<()> {
        let candidate = result.history.clone()?;
        let mut stopped = false;
        if proposal.is_some() || !self.book.paused {
            for record in &self.book.entries {
                let Some(spec) = record.published().filter(|s| s.hook == Hook::Save) else {
                    continue;
                };
                if !live() {
                    return None;
                }
                let selected = proposal == Some(record.id);
                let pin = Pin {
                    id: record.id,
                    revision: record.active?,
                };
                let heading = || format!("{} · v{} · 保存前整理", spec.name, pin.revision);
                if !record.enabled && !selected || stopped {
                    if proposal.is_some() {
                        let reason = if !record.enabled && !selected {
                            "已停用"
                        } else {
                            "未到达"
                        };
                        result.trace.push(format!("{} · {reason}", heading()));
                    }
                    continue;
                }
                let (state, _, field) = spec.conditions.decision(&candidate, &input.source, None);
                if let Some(t) = &mut trial {
                    t.condition(spec, selected, state, false, field);
                }
                if proposal.is_some() {
                    result
                        .trace
                        .push(format!("{} · {}", heading(), state.label()));
                }
                if state != Truth::Yes {
                    continue;
                }
                if let Err(error) = plan::resolve(spec, &self.book, &self.templates) {
                    result.fail(error);
                    return Some(());
                }
                // A true condition stops later save rules even if this
                // format needs no change. Mandatory guards run below.
                stopped = spec.stop;
                let group = !spec.save.group.is_empty();
                let plain = spec.save.plain_text && candidate.image.is_none();
                if !group && !plain {
                    if proposal.is_some() {
                        result.trace.push("图片不适用纯文本限制，已跳过".into());
                    }
                    if let Some(t) = &mut trial {
                        t.skipped += 1;
                    }
                    continue;
                }
                let removed = plain && !result.save.plain_text && candidate.html.is_some();
                let replace = group && !result.save.group.is_empty();
                if group {
                    result.save.group.clone_from(&spec.save.group);
                }
                if removed {
                    result.history = Some(Arc::new(Payload::plain(candidate.text.clone())));
                    // Group assignment alone is never a transformed body.
                    result.applied.push(pin);
                }
                result.save.plain_text |= plain;
                result.matched.push(spec.name.clone());
                result.matched_pins.push(pin);
                if selected {
                    result.positive = true;
                }
                if proposal.is_some() {
                    // Group names are carried by the revocable metadata,
                    // never copied into a trace or a comparison explanation.
                    let mut actions = vec![];
                    if group {
                        actions.push(if replace {
                            "更新分组"
                        } else {
                            "设置分组"
                        });
                    }
                    if plain {
                        actions.push(if removed {
                            "已移除 HTML"
                        } else {
                            "已是纯文本"
                        });
                    }
                    let label = actions.join(" · ");
                    result.trace.push(format!("仅历史 · {label} · 已执行"));
                    if let Some(t) = &mut trial {
                        t.completed += 1;
                        if selected {
                            t.actions.push(label);
                        }
                    }
                }
            }
        }
        self.exclusions(input, &candidate, proposal, result, trial, live)
    }
}
