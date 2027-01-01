//! Observe the rules actually reached in a dry run, including exclusions on
//! the transformed history candidate. Never use the comparison as a proof.
use super::{Outcome, Truth};
use crate::rules::{Invocation, SourceCheck, Spec, conditions::Field};

#[derive(Default)]
pub(super) struct Trial {
    pub(super) uses_source: bool,
    pub(super) selected: Option<Truth>,
    pub(super) target_only: bool,
    pub(super) field: Option<Field>,
    pub(super) completed: usize,
    pub(super) skipped: usize,
    pub(super) first_skip: Option<String>,
    pub(super) actions: Vec<String>,
    denied: bool,
    source_only_guard: bool,
    slots: Vec<(Invocation, usize)>,
    replay: bool,
    pub(super) primary: bool,
}

impl Trial {
    pub(super) fn primary() -> Self {
        Self {
            primary: true,
            ..Self::default()
        }
    }

    pub(super) fn replay(&mut self) -> Self {
        Self {
            replay: true,
            slots: std::mem::take(&mut self.slots),
            ..Self::default()
        }
    }

    // Earlier matches can change between runs. Only the exact invocation,
    // including every flow call and the output lane, can reuse its answers.
    pub(super) fn slot(&mut self, path: &Invocation, slot: usize, unanswered: usize) -> usize {
        if self.replay {
            self.slots
                .iter()
                .find(|(original, _)| original == path)
                .map_or(unanswered, |(_, start)| *start)
        } else {
            if self.primary {
                self.slots.push((path.clone(), slot));
            }
            slot
        }
    }

    pub(super) fn condition(
        &mut self,
        spec: &Spec,
        selected: bool,
        state: Truth,
        target_only: bool,
        field: Option<Field>,
    ) {
        self.uses_source |= spec
            .conditions
            .tests
            .iter()
            .any(|t| t.field == Field::Source);
        if selected {
            self.selected = Some(state);
            self.target_only = target_only;
            self.field = field;
        }
    }

    pub(super) fn guard(&mut self, spec: &Spec, selected: bool, states: [Truth; 3]) {
        let tests = &spec.conditions.tests;
        if selected && states == [Truth::No; 3] {
            self.selected = Some(Truth::No);
        }
        self.uses_source |= tests.iter().any(|t| t.field == Field::Source);
        self.denied |= states.contains(&Truth::Yes);
        self.source_only_guard |=
            !tests.is_empty() && tests.iter().all(|t| t.field == Field::Source);
    }

    fn label(&self, result: &Outcome) -> &'static str {
        if result.blocked {
            if self.denied {
                "命中禁止保存"
            } else {
                "禁存条件无法判定，阻止保存"
            }
        } else if result.missing.is_some() {
            "模板待补填"
        } else if result.error.is_some() {
            "处理失败，无输出"
        } else if result.positive && self.target_only {
            "仅目标命中，已执行"
        } else if result.positive {
            "所选规则已执行"
        } else {
            match self.selected {
                None => "所选规则未到达",
                Some(Truth::Unknown) => "无法判定，跳过所选规则",
                Some(Truth::No) => "所选规则未命中",
                Some(Truth::Yes) => "所选规则有步骤跳过",
            }
        }
    }

    pub(super) fn compare_denied(&self, sample: &Outcome) -> SourceCheck {
        SourceCheck {
            sample: self.label(sample),
            unverified: "严格模式拦截，未执行规则",
            reason: "仅按填写的模拟来源试算。实际来源未核实时，严格模式在读取前停止。",
            caution: true,
            hide_outputs: sample.blocked,
        }
    }

    pub(super) fn compare(&self, a: &Outcome, other: &Self, b: &Outcome) -> SourceCheck {
        let sample = self.label(a);
        let unverified = other.label(b);
        let hide_outputs = a.blocked || b.blocked;
        let history = a.history != b.history;
        let system = a.system != b.system;
        let different = history || system || a.output != b.output || a.save != b.save;
        let reason = if b.blocked && other.source_only_guard {
            "有禁存规则只看来源。来源未核实的复制一律不保存、不回写。"
        } else if b.blocked && !other.denied {
            "无法排除禁存条件时，不保存也不回写。"
        } else if hide_outputs {
            "至少一种情况触发禁止保存，已隐藏输出。"
        } else if b.missing.is_some() && a.missing.is_none() {
            "命中顺序改变，新到达的模板需要单独补填。"
        } else if other.selected == Some(Truth::Unknown) {
            "未核实的来源按未知处理，取反仍是未知。普通规则只在明确命中时执行。"
        } else if a.save != b.save {
            "未核实的来源会改变历史分组或保留格式。清空模拟来源可查看详情。"
        } else if history && system {
            "命中的规则有变化，历史和剪贴板候选都不同。清空模拟来源可查看详情。"
        } else if history {
            "命中的规则有变化，历史候选不同。清空模拟来源可查看详情。"
        } else if system {
            "命中的规则有变化，剪贴板候选不同。清空模拟来源可查看详情。"
        } else if different {
            "来源未核实会改变处理结果。清空模拟来源可查看详情。"
        } else if other.target_only && b.positive {
            "来源未知，但目标已满足「任一」条件。"
        } else if a.matched != b.matched {
            "命中的规则有变化。清空模拟来源可查看详情。"
        } else {
            "未核实的来源按未知处理。本样本的执行结果不变。"
        };
        SourceCheck {
            sample,
            unverified,
            reason,
            caution: hide_outputs || different || sample != unverified || a.matched != b.matched,
            hide_outputs,
        }
    }
}
