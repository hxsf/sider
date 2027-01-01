//! A deterministic evaluation of an immutable rule book. Simulation and
//! actual events call this same function. It cannot perform IO.
use super::{
    Execution, Hook, Invocation, Lane, Missing, Op, Pin, Report, Sample, Shape, TrialStep,
    book::Book, conditions::Truth, plan,
};
use crate::{
    model::Policy,
    platform::{Meta, Origin, Payload},
    template::{Fill, catalog::Catalog, pattern},
    transform::{self, Action, Instruction},
};
use std::sync::Arc;
use zeroize::Zeroize;

mod cases;
mod save;
mod source_check;
use source_check::Trial;

#[derive(Clone)]
pub(crate) struct Environment {
    pub book: Arc<Book>,
    pub templates: Catalog,
    pub policy: Policy,
    pub date: String,
}

#[derive(Clone)]
pub(crate) struct Input {
    pub data: Arc<Payload>,
    pub source: Origin,
    pub target: Option<String>,
    pub answers: Vec<Answer>,
}

#[derive(Clone, Default)]
pub(crate) struct Answer {
    pub invocation: Option<Invocation>,
    pub values: Vec<Option<String>>,
}

impl Drop for Answer {
    fn drop(&mut self) {
        for value in self.values.iter_mut().flatten() {
            value.zeroize();
        }
    }
}

pub(crate) struct Outcome {
    pub save: super::SaveOptions,
    pub history: Option<Arc<Payload>>,
    pub system: Option<Arc<Payload>>,
    pub output: Option<Arc<Payload>>,
    pub trace: Vec<String>,
    pub matched: Vec<String>,
    pub matched_pins: Vec<Pin>,
    // One condition index per matched paste rule. All has no single
    // decisive predicate. Never persist these indices or sample values.
    pub paste_conditions: Vec<Option<usize>>,
    /// Successful expanded steps in the paste preview, excluding protection skips.
    pub paste_steps: usize,
    pub paste_actions: Vec<transform::PasteAction>,
    pub applied: Vec<Pin>,
    pub missing: Option<Missing>,
    pub error: Option<String>,
    pub transient: bool,
    pub blocked: bool,
    positive: bool,
    steps: Vec<TrialStep>,
    first_output: Option<String>,
    stopped_by: Option<Pin>,
}
impl Outcome {
    fn empty() -> Self {
        Self {
            save: Default::default(),
            history: None,
            system: None,
            output: None,
            trace: vec![],
            matched: vec![],
            matched_pins: vec![],
            paste_conditions: vec![],
            paste_steps: 0,
            paste_actions: vec![],
            applied: vec![],
            missing: None,
            error: None,
            transient: false,
            blocked: false,
            positive: false,
            steps: vec![],
            first_output: None,
            stopped_by: None,
        }
    }
    fn fail(&mut self, e: impl Into<String>) {
        // No partial output is usable even when an earlier step succeeded.
        self.save = Default::default();
        self.applied.clear();
        self.history = None;
        self.system = None;
        self.output = None;
        self.paste_steps = 0;
        self.paste_actions.clear();
        self.first_output = None;
        self.positive = false;
        self.stopped_by = None;
        self.error = Some(e.into());
    }
    fn report(self, request: u64) -> Report {
        let summary = if let Some(e) = self.error {
            e
        } else if self.missing.is_some() {
            "请先填写这一步的样本值".into()
        } else if self.positive && self.blocked {
            "已命中禁止保存，不会产生历史或回写".into()
        } else if self.blocked {
            "禁止保存条件阻止了这次处理".into()
        } else if self.positive {
            "已按实际顺序运行，可确认发布".into()
        } else {
            "本次未完整执行所选规则，请检查条件和顺序".into()
        };
        let text = |v: Arc<Payload>| v.text.clone();
        Report {
            save: self.save,
            request,
            positive: self.positive,
            certified: None,
            steps: self.steps,
            first_output: self.first_output,
            stopped_by: self.stopped_by,
            summary,
            trace: self.trace,
            history: self.history.map(text),
            system: self.system.map(text),
            output: self.output.map(text),
            missing: self.missing,
            source_check: None,
            cases: Vec::new(),
        }
    }
}
struct Run<'a> {
    env: &'a Environment,
    input: &'a Input,
    slot: usize,
    result: Outcome,
}
impl Run<'_> {
    fn apply(
        &mut self,
        call: &Invocation,
        initial: &Arc<Payload>,
        trial: Option<&mut Trial>,
        capture_steps: bool,
    ) -> Result<(Arc<Payload>, bool), String> {
        let (action, template) = match call.step.op {
            Op::Transform(a) => (a, None),
            Op::Workflow(_) => return Err("流程未能展开".into()),
            Op::Template(pin) => {
                let def = plan::definition(pin, &self.env.templates).ok_or("引用的模板不可用")?;
                let definition = pattern::parse(&def.body)?;
                let synthetic = trial.is_some();
                let slot = trial.map_or(self.slot, |t| {
                    t.slot(call, self.slot, self.input.answers.len())
                });
                self.slot += 1;
                let values = self
                    .input
                    .answers
                    .get(slot)
                    .filter(|answer| answer.invocation.as_ref().map_or(synthetic, |p| p == call))
                    .map(|answer| answer.values.clone())
                    .unwrap_or_else(|| vec![None; definition.fields().len()]);
                if definition.fields().len() != values.len()
                    || definition.fields().iter().zip(&values).any(|(f, v)| {
                        f.required
                            && v.as_deref()
                                .or(f.default.as_deref())
                                .is_none_or(|s| s.trim().is_empty())
                    })
                {
                    self.result.missing = Some(Missing {
                        slot,
                        pin,
                        invocation: call.clone(),
                        name: def.name.clone(),
                        fields: definition.fields().to_vec(),
                    });
                    return Err(format!("请填写模板「{}」的必填项", def.name));
                }
                if values.iter().any(Option::is_some) {
                    self.result.transient = true;
                }
                (
                    Action::Template,
                    Some(Arc::new(Fill {
                        definition: def,
                        values,
                        date: self.env.date.clone(),
                    })),
                )
            }
        };
        let rendered = transform::render(
            &Instruction {
                action,
                keep: vec![],
                template,
            },
            initial,
        )?;
        if rendered.skipped {
            self.result
                .trace
                .push(rendered.notice.unwrap_or_else(|| "已跳过此动作".to_owned()));
            return Ok((initial.clone(), false));
        }
        if rendered.text.is_empty() {
            return Err("处理结果为空，已停止".into());
        }
        let check_masked = rendered.json_will_change(&self.env.policy);
        let out = self
            .env
            .policy
            .protect(Payload::plain(rendered.text))
            .map_err(|_| "结果不符合当前保护设置")?;
        if check_masked && !transform::valid_after_mask(&out.text) {
            return Err("遮盖改变了 JSON 结构，已停止".into());
        }
        if capture_steps {
            self.result.paste_actions.push(transform::PasteAction {
                rule: call.root,
                action,
                removed: (action == Action::CleanLink)
                    .then(|| rendered.params.iter().filter(|p| !p.keep).count()),
            });
            self.result.paste_steps = self.result.paste_actions.len();
        }
        Ok((Arc::new(out), true))
    }
}

impl Environment {
    pub fn enabled(&self, hook: Hook) -> bool {
        (hook == Hook::Block || !self.book.paused)
            && self
                .book
                .entries
                .iter()
                .any(|r| r.enabled && r.published().is_some_and(|s| s.hook == hook))
    }

    // A block condition must be disproved, even when ordinary rules are paused.
    // Unknown source evidence cannot turn an exclusion into a permission.
    fn exclusions(
        &self,
        input: &Input,
        candidate: &Arc<Payload>,
        proposal: Option<u64>,
        result: &mut Outcome,
        mut trial: Option<&mut Trial>,
        live: &impl Fn() -> bool,
    ) -> Option<()> {
        for record in self
            .book
            .entries
            .iter()
            .filter(|r| r.enabled || proposal == Some(r.id))
        {
            let Some(spec) = record.published().filter(|s| s.hook == Hook::Block) else {
                continue;
            };
            if !live() {
                return None;
            }
            let check = |data: &Payload| spec.conditions.evaluate(data, &input.source, None);
            let before = check(&input.data);
            let entering = if Arc::ptr_eq(candidate, &input.data) {
                before
            } else {
                check(candidate)
            };
            let final_value = result.history.as_ref()?;
            let after = if Arc::ptr_eq(final_value, candidate) {
                entering
            } else {
                check(final_value)
            };
            let states = [before, entering, after];
            if proposal.is_some() {
                if let Some(t) = &mut trial {
                    t.guard(spec, proposal == Some(record.id), states);
                }
                result.trace.push(format!(
                    "{} · 禁止保存 · 初始{} / 保存前{} / 最终{}",
                    spec.name,
                    before.label(),
                    entering.label(),
                    after.label()
                ));
            }
            if states != [Truth::No; 3] {
                result.blocked = true;
                if proposal == Some(record.id) && states.contains(&Truth::Yes) {
                    result.positive = true
                }
            }
        }
        if result.blocked {
            result.history = None;
            result.system = None;
            result.save = Default::default();
            result.applied.clear();
            if proposal
                .and_then(|id| self.book.record(id))
                .and_then(|r| r.published())
                .is_none_or(|s| s.hook != Hook::Block)
            {
                result.positive = false;
            }
        }
        live().then_some(())
    }

    pub fn run(
        &self,
        hook: Hook,
        input: &Input,
        proposal: Option<u64>,
        live: impl Fn() -> bool,
    ) -> Option<Outcome> {
        self.evaluate(hook, input, proposal, None, live)
    }

    fn evaluate(
        &self,
        hook: Hook,
        input: &Input,
        proposal: Option<u64>,
        mut trial: Option<&mut Trial>,
        live: impl Fn() -> bool,
    ) -> Option<Outcome> {
        let mut job = Run {
            env: self,
            input,
            slot: 0,
            result: Outcome::empty(),
        };
        if let Some(image) = &input.data.image {
            // Images are never sent to text transforms, forms or automatic
            // system output. A source-based exclusion must still run.
            if hook != Hook::Copy || !self.policy.images || self.policy.mask.is_some() {
                job.result.fail("当前不接受图片");
            } else {
                job.result.history = Some(input.data.clone());
                self.finish_save(input, proposal, &mut job.result, trial, &live)?;
                if !job.result.blocked && image.render(320).is_err() {
                    job.result.fail("未能解码图片")
                }
            }
            return live().then_some(job.result);
        }
        let mut system = input.data.clone();
        let mut history = input.data.clone();
        let mut wants_system = false;
        let mut stopped = None;
        let mut budget = 32 * 1024 * 1024usize;
        let simulation = proposal.is_some();
        let primary = trial.as_ref().is_some_and(|t| t.primary);
        let copy = matches!(hook, Hook::Copy | Hook::Block | Hook::Save);
        if simulation && self.book.paused {
            job.result
                .trace
                .push("普通规则已暂停，本次按恢复后的顺序试算".into());
        }
        // Only simulation replays the upstream Copy rules for a Save or
        // Block proposal. An explicit manual save starts at the save phase.
        if simulation || !self.book.paused && !matches!(hook, Hook::Block | Hook::Save) {
            for record in &self.book.entries {
                if !live() {
                    return None;
                }
                let Some(spec) = record.published() else {
                    continue;
                };
                if copy && spec.hook != Hook::Copy
                    || !copy && spec.hook != hook
                    || hook == Hook::Flow && proposal != Some(record.id)
                {
                    continue;
                }
                let heading = format!("{} · v{}", spec.name, record.active.unwrap_or(0));
                if !record.enabled && proposal != Some(record.id) {
                    if simulation {
                        job.result.trace.push(format!("{heading} · 已停用"))
                    }
                    continue;
                }
                if let Some((pin, complete)) = stopped {
                    if simulation {
                        job.result.trace.push(format!("{heading} · 未到达"));
                        // This is the proposed book. The session separately
                        // verifies that revision one really is a new draft.
                        if complete
                            && hook == Hook::Paste
                            && proposal == Some(record.id)
                            && record.enabled
                            && record.versions.len() == 1
                            && record.draft.is_none()
                            && !spec.conditions.tests.is_empty()
                            && self
                                .book
                                .pinned(pin)
                                .is_some_and(|a| a.conditions == spec.conditions)
                        {
                            job.result.stopped_by = Some(pin);
                        }
                    }
                    continue;
                }
                // Evaluate every predicate against the original approved input.
                let (match_state, target_only, index) = spec.conditions.decision_index(
                    &input.data,
                    &input.source,
                    input.target.as_deref(),
                );
                if simulation {
                    if let Some(t) = &mut trial {
                        t.condition(
                            spec,
                            proposal == Some(record.id),
                            match_state,
                            target_only,
                            index.map(|i| spec.conditions.tests[i].field),
                        );
                    }
                    job.result.trace.push(format!(
                        "{heading} · {}{}",
                        match_state.label(),
                        if target_only {
                            "（仅目标命中）"
                        } else {
                            ""
                        }
                    ));
                }
                if match_state != Truth::Yes {
                    continue;
                }
                let root = Pin {
                    id: record.id,
                    revision: record.active?,
                };
                job.result.matched.push(spec.name.clone());
                job.result.matched_pins.push(root);
                if hook == Hook::Paste && !simulation {
                    job.result.paste_conditions.push(index);
                }
                let steps = match plan::resolve(spec, &self.book, &self.templates) {
                    Ok(items) => items,
                    Err(e) => {
                        job.result.fail(e);
                        return Some(job.result);
                    }
                };
                let mut completed = !steps.is_empty();
                let mut edited_history = false;
                let show_first = primary
                    && hook == Hook::Paste
                    && proposal == Some(record.id)
                    && steps.len() > 1;
                for (index, planned) in steps.into_iter().enumerate() {
                    let step = planned.step;
                    if !live() {
                        return None;
                    }
                    let title = match step.op {
                        Op::Transform(a) => a.title().to_owned(),
                        Op::Template(pin) => format!("模板 v{}", pin.revision),
                        Op::Workflow(_) => "流程".into(),
                    };
                    for &track in step.lanes(spec.hook) {
                        let current = match track {
                            Lane::History => &mut history,
                            Lane::System => {
                                wants_system = true;
                                &mut system
                            }
                            Lane::Output => &mut system,
                        };
                        if !live() {
                            return None;
                        }
                        let Some(left) = budget.checked_sub(current.size()) else {
                            job.result.fail("累计处理内容超过 32 MiB，已停止");
                            return Some(job.result);
                        };
                        budget = left;
                        let route = track.label();
                        let invocation = planned.invocation(root, track);
                        let result = job.apply(
                            &invocation,
                            current,
                            trial.as_deref_mut(),
                            hook == Hook::Paste && !simulation,
                        );
                        if primary {
                            let status = match &result {
                                Ok((value, true)) => Execution::Done {
                                    output: Shape::of(value),
                                    changed: value != current,
                                },
                                Ok((_, false)) => Execution::Skipped,
                                Err(_) if job.result.missing.is_some() => Execution::Missing,
                                Err(_) => Execution::Failed,
                            };
                            job.result.steps.push(TrialStep {
                                trace_index: job.result.trace.len(),
                                invocation,
                                input: Shape::of(current),
                                status,
                            });
                        }
                        match result {
                            Ok((value, done)) => {
                                if show_first && index == 0 && done && !job.result.transient {
                                    let end =
                                        value.text.floor_char_boundary(240.min(value.text.len()));
                                    let mut excerpt = value.text[..end].to_owned();
                                    if end < value.text.len() {
                                        excerpt.push('…');
                                    }
                                    job.result.first_output = Some(excerpt);
                                }
                                if let Some(t) = &mut trial {
                                    if done {
                                        t.completed += 1;
                                    } else {
                                        t.skipped += 1;
                                        if proposal == Some(record.id) && t.first_skip.is_none() {
                                            t.first_skip = job.result.trace.last().cloned();
                                        }
                                    }
                                    if proposal == Some(record.id)
                                        && step.lanes(spec.hook).first() == Some(&track)
                                    {
                                        t.actions.push(title.clone());
                                    }
                                }
                                if simulation {
                                    job.result.trace.push(format!(
                                        "{route} · {title} · {}",
                                        if done { "已执行" } else { "已跳过" }
                                    ));
                                }
                                edited_history |= done && track == Lane::History;
                                *current = value;
                                completed &= done;
                            }
                            Err(e) => {
                                if primary {
                                    let status = if job.result.missing.is_some() {
                                        "待补填"
                                    } else {
                                        "失败"
                                    };
                                    job.result
                                        .trace
                                        .push(format!("{route} · {title} · {status}"));
                                }
                                job.result.fail(format!("{heading} · {title} · {e}"));
                                return Some(job.result);
                            }
                        }
                    }
                }
                if edited_history {
                    job.result.applied.push(Pin {
                        id: record.id,
                        revision: record.active.unwrap(),
                    });
                }
                if proposal == Some(record.id) {
                    job.result.positive = completed
                }
                if spec.stop {
                    // A skipped action still stops subsequent rules, but it
                    // cannot stand as evidence for an in-place merge.
                    stopped = Some((
                        Pin {
                            id: record.id,
                            revision: record.active.unwrap(),
                        },
                        completed && record.enabled && record.draft.is_none(),
                    ));
                }
            }
        }
        if copy {
            job.result.history = Some(history);
            if wants_system && system != input.data {
                job.result.system = Some(system);
            }
            self.finish_save(input, proposal, &mut job.result, trial, &live)?;
        } else {
            job.result.output = Some(system);
        }
        live().then_some(job.result)
    }

    pub fn simulate(
        &self,
        request: u64,
        selected: Pin,
        sample: &Sample,
        live: impl Fn() -> bool,
    ) -> Option<Report> {
        let wrong = |s: &'static str| {
            let mut result = Outcome::empty();
            result.fail(s);
            Some(result.report(request))
        };
        if self.book.record(selected.id).and_then(|r| r.active) != Some(selected.revision) {
            return wrong("模拟版本已变化");
        }
        let Some(spec) = self.book.pinned(selected) else {
            return wrong("模拟版本已变化");
        };
        let source = if sample.source.trim().is_empty() {
            Origin::Unknown
        } else {
            Origin::Verified(sample.source.trim().to_owned())
        };
        // A standalone Flow tests a local action list, with no clipboard
        // source. All event trials pass the real pre-read gate before even
        // copying their sample into an executable input. This metadata never
        // leaves the simulator or authorizes a read.
        let admits = |origin: &Origin| {
            spec.hook == Hook::Flow || cases::admits(&self.policy, origin, sample.html.is_some())
        };
        if !admits(&source) {
            return wrong(if source == Origin::Unknown {
                "严格模式要求确认来源。请填写模拟来源后重新联测。"
            } else {
                "该来源已排除，未执行规则。请更换模拟来源。"
            });
        }
        let protected = match self.policy.protect(Payload {
            image: None,
            text: sample.text.clone(),
            html: sample.html.clone(),
        }) {
            Ok(data) => Arc::new(data),
            Err(_) => return wrong("请提供可用的隔离样本"),
        };
        let target = (!sample.target.trim().is_empty()).then(|| sample.target.trim().to_owned());
        let input = Input {
            data: protected,
            source,
            target,
            answers: if matches!(spec.hook, Hook::Paste | Hook::Flow) {
                sample
                    .answers
                    .iter()
                    .enumerate()
                    .map(|(i, values)| Answer {
                        invocation: sample.answer_paths.get(i).cloned().flatten(),
                        values: values.clone(),
                    })
                    .collect()
            } else {
                vec![]
            },
        };
        let mut trial = Trial::primary();
        let run = |input: &Input, trial: &mut Trial| {
            self.evaluate(spec.hook, input, Some(selected.id), Some(trial), &live)
        };
        let mut result = run(&input, &mut trial)?;
        // Reconcile the selected immutable plan with the actual completed
        // calls before deriving any other sample. A skipped route cannot
        // stand in for its sibling or another invocation of a pinned flow.
        if result.positive && spec.hook == Hook::Save {
            if !result.matched_pins.contains(&selected)
                || !result.history.as_ref().is_some_and(|data| {
                    !data.text.is_empty()
                        && (!spec.save.plain_text || result.save.plain_text && data.html.is_none())
                        && (spec.save.group.is_empty() || !result.save.group.is_empty())
                })
            {
                result.fail("未能核对保存前整理结果，请重新联测");
            }
        } else if result.positive && spec.hook != Hook::Block {
            let verified = plan::resolve(spec, &self.book, &self.templates).is_ok_and(|steps| {
                let expected = steps.iter().flat_map(|p| {
                    p.step
                        .lanes(spec.hook)
                        .iter()
                        .map(move |&lane| p.invocation(selected, lane))
                });
                let observed = result
                    .steps
                    .iter()
                    .filter(|s| s.invocation.root == selected)
                    .filter(|s| matches!(s.status, Execution::Done { .. }))
                    .map(|s| s.invocation.clone());
                !steps.is_empty() && expected.eq(observed)
            });
            if !verified {
                result.fail("步骤执行记录不完整，请重新联测");
            }
        }
        let comparison = if !admits(&Origin::Unknown) {
            // A strict-mode counterfactual stops before the first condition.
            // Never run it with a body or grant it publication evidence.
            Some(trial.compare_denied(&result))
        } else if !trial.uses_source {
            None
        } else if matches!(input.source, Origin::Unknown) {
            Some(trial.compare(&result, &trial, &result))
        } else {
            if !live() {
                return None;
            }
            let mut unverified_input = input.clone();
            unverified_input.source = Origin::Unknown;
            let mut other = trial.replay();
            let unverified = run(&unverified_input, &mut other)?;
            Some(trial.compare(&result, &other, &unverified))
        };
        if !live() {
            return None;
        }
        // If either case excludes this sample, no candidate body may reach
        // the UI. Keep the reviewed result's qualification and fill state.
        let hidden = comparison.as_ref().is_some_and(|c| c.hide_outputs);
        let cases = self.compare_cases(
            spec.hook,
            selected.id,
            (&input, &trial, &result),
            hidden,
            &live,
        )?;
        if hidden {
            result.save = Default::default();
            result.history = None;
            result.system = None;
            result.output = None;
        }
        if !result.positive || result.output.is_none() {
            result.first_output = None;
        }
        let mut report = result.report(request);
        report.certified = report.positive.then_some(selected);
        report.source_check = comparison;
        report.cases = cases;
        Some(report)
    }
}

#[cfg(test)]
mod tests;
