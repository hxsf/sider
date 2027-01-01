//! Rule transactions and the lifetime of their dry runs. No trace, sample,
//! invocation answer or clipboard input can be serialized by Book.
use super::*;
use crate::{
    rules::{
        Hook, Op, Pin, Report, Sample, Simulation, Spec, Step as RuleStep,
        book::{Book, Change},
        conditions::{Conditions, Field, MatchMode, Test},
        execute::Environment,
        plan,
    },
    storage::{Command, Edit, RuleReview},
    transform::Action,
};

#[derive(Default)]
pub(super) struct Automation {
    pub(super) book: Arc<Book>,
    pub(super) last: Option<Spec>,
    pub(super) last_entry: Option<u64>,
    proof: Option<Proof>,
    pub(super) publication: Option<Publication>,
    merge: Option<Merge>,
    // A local form preference, not a live action or a stored rule. No
    // invocation fields, sample, app identity or target accompany this pin.
    manual_template: Option<(u64, Lease, Pin)>,
    pub(super) allow_writeback: bool,
}
pub(super) struct Publication {
    id: u64,
    merge_draft: Option<u64>,
    scope: u64,
    lease: Lease,
    next: Arc<Book>,
    review: RuleReview,
}
// Permission to *simulate* one exact pairing. It never grants publication.
struct Merge {
    parent: Pin,
    draft: u64,
    scope: u64,
    base: u64,
    lease: Lease,
}
struct Proof {
    request: u64,
    selected: Pin,
    base: u64,
    scope: u64,
    independent: Option<u64>,
    next: Arc<Book>,
    lease: Lease,
    report: Option<Box<Report>>,
}

impl<H: Host> Session<H> {
    pub fn rules(&self) -> &Book {
        &self.automation.book
    }

    /// Exact identifiers only, on explicit request from a settings picker.
    /// A recorded source hint is never converted to verified evidence, and
    /// a stored target condition is not a live window or a focus token.
    pub fn rule_app_choices(&self, field: Field) -> Vec<(String, &'static str)> {
        if !matches!(field, Field::Source | Field::Target)
            || self.screen != Screen::Settings
            || !self.visible
            || self.locked
            || self.quit
            || self.demo
            || self.storage_busy()
        {
            return vec![];
        }
        const LIMIT: usize = 8;
        let mut choices = Vec::new();
        let mut add = |name: &str, label: &'static str| {
            let name = name.trim();
            if !name.is_empty()
                && name.len() <= 256
                && !name.chars().any(char::is_control)
                && !choices
                    .iter()
                    .any(|(id, _): &(String, _)| id.eq_ignore_ascii_case(name))
            {
                choices.push((name.to_owned(), label));
            }
            choices.len() == LIMIT
        };
        for spec in self.automation.last.iter().chain(
            self.rules()
                .entries
                .iter()
                .flat_map(|r| r.draft.iter().chain(r.published())),
        ) {
            for test in &spec.conditions.tests {
                if test.field == field && add(&test.value, "曾用标识") {
                    return choices;
                }
            }
        }
        if field == Field::Source || cfg!(windows) {
            for entry in self.history.snapshot() {
                let full = match (&entry.origin, field) {
                    (Origin::Verified(id) | Origin::Inferred(id), Field::Source) => {
                        add(id, "来自历史")
                    }
                    // On Windows the same raw executable name identifies an
                    // app in both roles. A macOS bundle ID is not generally
                    // the localized name used by the target adapter.
                    (Origin::Verified(id) | Origin::Inferred(id), Field::Target)
                        if id
                            .rsplit_once('.')
                            .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("exe")) =>
                    {
                        add(id, "来自历史")
                    }
                    _ => false,
                };
                if full {
                    break;
                }
            }
        }
        choices
    }
    pub fn updating_rules(&self) -> bool {
        self.local.rule_change.is_some()
    }
    pub fn can_writeback(&self) -> bool {
        cfg!(windows)
            && self.workers.replace
            && self.recording != Recording::Stopped
            && self.is_saved()
            && !self.locked
            && !self.quit
            && !self.library_blocked()
    }
    pub fn writeback_enabled(&self) -> bool {
        self.can_writeback() && self.automation.allow_writeback
    }
    pub fn set_writeback(&mut self, active: bool) -> Result<(), &'static str> {
        self.check_rule_context()?;
        if active && !self.can_writeback() {
            return Err("仅 Windows 开启本机历史后可启用回写");
        }
        self.invalidate();
        self.automation.allow_writeback = active;
        self.resume_monitor();
        self.wake();
        Ok(())
    }
    fn check_rule_context(&self) -> Result<(), &'static str> {
        self.check_rule_edit(false)
    }
    fn check_rule_edit(&self, following_draft: bool) -> Result<(), &'static str> {
        if self.screen != Screen::Settings
            || !self.visible
            || self.quit
            || self.locked
            || self.demo
            || self.storage_busy()
            || self.busy()
            || self.updating_templates()
            || !following_draft && (self.updating_rules() || self.is_saving())
        {
            return Err("请在设置中等待当前操作完成");
        }
        if self.mask_reset_required {
            return Err("请先确认当前遮盖设置");
        }
        Ok(())
    }
    pub(super) fn environment(&self) -> Environment {
        Environment {
            book: self.automation.book.clone(),
            templates: self.templates.clone(),
            policy: self.policy.clone(),
            date: self.date.clone(),
        }
    }
    fn candidate_rules(&self, change: Change) -> Result<Arc<Book>, &'static str> {
        if let Change::Publish(id) = change
            && let Some(draft) = self.rules().record(id).and_then(|r| r.draft.as_ref())
            && draft
                .conditions
                .tests
                .iter()
                .any(|test| test.field == Field::Source && test.value.trim().is_empty())
        {
            return Err("请先编辑草稿，填写来源或明确移除来源条件");
        }
        self.candidate_from(self.rules(), change)
    }
    fn candidate_from(&self, base: &Book, change: Change) -> Result<Arc<Book>, &'static str> {
        let mut next = base.clone();
        next.apply(base.revision, change)?;
        if !self.is_saved()
            && next.entries.iter().any(|r| {
                r.draft
                    .iter()
                    .chain(&r.versions)
                    .any(|spec| spec.hook == Hook::Save)
            })
        {
            return Err("保存前整理仅可用于本机历史");
        }
        plan::validate(&next, &self.templates)?;
        Ok(Arc::new(next))
    }
    /// Existing memberships are separate from a versioned rule's destination.
    /// Even when rules are paused, a later resumption can recreate that name.
    pub fn group_has_rule(&self, group: &str) -> bool {
        !group.is_empty()
            && self.is_saved()
            && self.rules().entries.iter().any(|r| {
                r.enabled
                    && r.published()
                        .is_some_and(|spec| spec.hook == Hook::Save && spec.save.group == group)
            })
    }
    fn commit_rule_book(
        &mut self,
        next: Arc<Book>,
        activate: bool,
        reviewed: Option<u64>,
    ) -> Result<(), &'static str> {
        self.check_rule_context()?;
        let base = self.rules().revision;
        if base.checked_add(1) != Some(next.revision) {
            return Err("目录已变化，请重新试算");
        }
        let merge_draft = self
            .automation
            .merge
            .as_ref()
            .filter(|m| Some(m.parent.id) == reviewed)
            .map(|m| m.draft);
        if activate {
            self.retire_feedback();
            self.invalidate();
        } else {
            // Draft metadata has no effect on the active program. Preserve
            // both the observation baseline and all already admitted copies.
            self.discard_simulation();
        }
        self.message = None;
        if self.is_saved() {
            let lease = self.epoch().lease();
            let publication = reviewed.map(|id| Publication {
                id,
                merge_draft,
                scope: self.scope,
                lease: lease.clone(),
                next: next.clone(),
                review: RuleReview::default(),
            });
            self.enqueue(
                Command::Edit(Edit::Rules {
                    base,
                    next,
                    lease,
                    review: publication.as_ref().map(|p| p.review.clone()),
                }),
                false,
            );
            if self.library_blocked() {
                return Err("保存失败，已暂停记录");
            }
            self.automation.publication = publication;
            self.local.activating = activate;
        } else {
            self.automation.book = next;
        }
        if activate {
            self.resume_monitor();
        }
        self.wake();
        Ok(())
    }
    pub fn change_rule(&mut self, change: Change) -> Result<(), &'static str> {
        // A single explicit save of the very same draft may follow a
        // publication while its receipt is pending. Keep the activation
        // barrier through both replies. Never rebase an unrelated change.
        if let Change::Draft { id: Some(id), .. } = &change
            && let Some(p) = self.automation.publication.as_ref()
            && (p.id == *id || p.merge_draft == Some(*id))
            && self.updating_rules()
            && p.scope == self.scope
            && p.lease.valid()
        {
            self.check_rule_edit(true)?;
            let base = if p.review.withdraw() {
                self.rules()
            } else {
                &p.next
            };
            let next = self.candidate_from(base, change)?;
            self.enqueue(
                Command::Edit(Edit::Rules {
                    base: base.revision,
                    next,
                    lease: p.lease.clone(),
                    review: None,
                }),
                false,
            );
            self.automation.publication = None;
            if self.library_blocked() {
                return Err("保存失败，已暂停记录");
            }
            self.wake();
            return Ok(());
        }
        self.check_rule_context()?;
        if matches!(
            change,
            Change::Publish(_)
                | Change::Activate(_)
                | Change::Enable(_, true)
                | Change::Merge { .. }
        ) {
            return Err("请先按当前顺序联测，再确认发布或启用");
        }
        let activate = !matches!(change, Change::Draft { .. });
        let next = self.candidate_rules(change)?;
        self.commit_rule_book(next, activate, None)
    }
    pub fn discard_simulation(&mut self) {
        self.automation.merge = None;
        self.reset_rule_sample();
    }
    /// Editing the sample or a required field retires the proof. The chosen
    /// pair remains in scope only while the same merge page is open.
    pub fn reset_rule_sample(&mut self) {
        if let Some(p) = &self.automation.publication {
            p.review.withdraw();
        }
        if self
            .automation
            .proof
            .take()
            .is_some_and(|p| p.report.is_none())
        {
            self.workers.cancel_search()
        }
    }
    pub fn merge_candidate(&self, request: u64) -> Option<Change> {
        let report = self
            .simulation()
            .filter(|r| r.request == request && !r.positive)?;
        let draft = self.automation.proof.as_ref()?.independent?;
        Some(Change::Merge {
            parent: report.stopped_by?,
            draft,
        })
    }
    /// Only a single executable template can be offered as a manual form.
    /// Use the original draft and its exact pins, even for a pinned flow.
    pub fn manual_template_candidate(&self, request: u64) -> Option<Pin> {
        let Change::Merge { draft, .. } = self.merge_candidate(request)? else {
            return None;
        };
        let spec = self.rules().record(draft)?.draft.as_ref()?;
        let steps = plan::expand(spec, self.rules(), &self.templates).ok()?;
        match steps.as_slice() {
            [
                RuleStep {
                    op: Op::Template(pin),
                    ..
                },
            ] => Some(*pin),
            _ => None,
        }
    }
    pub fn keep_manual_template(&mut self, request: u64) -> Result<(), &'static str> {
        self.check_rule_context()?;
        let pin = self
            .manual_template_candidate(request)
            .ok_or("请重新联测单个模板草稿")?;
        let proof = self.automation.proof.take().ok_or("联测已过期")?;
        if !proof.lease.valid() {
            return Err("联测已过期");
        }
        self.automation.manual_template = Some((proof.base, proof.lease, pin));
        self.discard_simulation();
        self.wake();
        Ok(())
    }
    pub fn manual_template_pin(&self) -> Option<Pin> {
        let (base, lease, pin) = self.automation.manual_template.as_ref()?;
        (*base == self.rules().revision
            && lease.valid()
            && self.visible
            && !self.locked
            && !self.quit
            && !self.demo
            && !self.updating_templates())
        .then_some(*pin)
    }
    pub fn prepare_merge(&mut self, request: u64) -> Result<Change, &'static str> {
        self.check_rule_context()?;
        let Some(Change::Merge { parent, draft }) = self.merge_candidate(request) else {
            return Err("请先联测未启用的独立草稿，核对停止位置和适用范围");
        };
        let change = Change::Merge { parent, draft };
        self.candidate_rules(change.clone())?;
        let proof = self.automation.proof.take().ok_or("联测已过期")?;
        if !proof.lease.valid() {
            return Err("联测已过期");
        }
        self.automation.merge = Some(Merge {
            parent,
            draft,
            scope: proof.scope,
            base: proof.base,
            lease: proof.lease,
        });
        Ok(change)
    }
    fn check_merge(&self, parent: Pin, draft: u64) -> Result<(), &'static str> {
        if self.automation.merge.as_ref().is_some_and(|m| {
            m.parent == parent
                && m.draft == draft
                && m.base == self.rules().revision
                && m.scope == self.scope
                && m.lease.valid()
        }) {
            Ok(())
        } else {
            Err("请从最新联测报告重新选择原位合并")
        }
    }
    /// Save at the original slot through the normal draft transaction.
    /// No invocation data or trial result is copied into the definition.
    pub fn merge_draft(&self, parent: Pin, draft: u64) -> Result<Change, &'static str> {
        self.check_rule_context()?;
        self.check_merge(parent, draft)?;
        Ok(Change::Draft {
            id: Some(parent.id),
            spec: self.rules().merge_candidate(parent, draft)?,
        })
    }
    pub fn simulate_rule(&mut self, change: Change, sample: &Sample) -> Result<u64, &'static str> {
        self.reset_rule_sample();
        if !matches!(change, Change::Merge { .. }) {
            self.automation.merge = None;
        }
        self.check_rule_context()?;
        let lease = self.epoch().lease();
        let id = match change {
            Change::Publish(id) | Change::Enable(id, true) => id,
            Change::Activate(pin) => pin.id,
            Change::Merge { parent, draft } => {
                self.check_merge(parent, draft)?;
                parent.id
            }
            _ => return Err("请先选择草稿或要启用的版本"),
        };
        if sample.text.is_empty()
            || sample.text.len() > 64 * 1024
            || sample.html.as_ref().is_some_and(|s| s.len() > 64 * 1024)
            || sample.source.len() > 256
            || sample.target.len() > 256
            || sample.answers.len() > 128
            || !sample.answer_paths.is_empty() && sample.answer_paths.len() != sample.answers.len()
            || sample
                .answer_paths
                .iter()
                .flatten()
                .any(|p| p.calls.len() > 4)
            || sample
                .answers
                .iter()
                .any(|fields| fields.len() > 12 || fields.iter().flatten().any(|v| v.len() > 4096))
        {
            return Err("请提供有效样本，正文和 HTML 分别不超过 64 KiB");
        }
        let independent = matches!(change, Change::Publish(_)).then_some(id);
        let next = self.candidate_rules(change)?;
        if !lease.valid() || self.workers.events.pending_panel_close() {
            return Err("联测已过期");
        }
        let revision = next
            .record(id)
            .and_then(|r| r.active)
            .ok_or("请先保存草稿")?;
        let request = self.serial();
        let mut env = self.environment();
        env.book = next.clone();
        self.automation.proof = Some(Proof {
            request,
            selected: Pin { id, revision },
            base: self.rules().revision,
            scope: self.scope,
            independent,
            next,
            lease,
            report: None,
        });
        self.workers.simulate(Simulation {
            request,
            selected: Pin { id, revision },
            env,
            sample: sample.clone(),
        });
        self.wake();
        Ok(request)
    }
    pub fn simulation(&self) -> Option<&Report> {
        let proof = self.automation.proof.as_ref()?;
        if !proof.lease.valid()
            || proof.scope != self.scope
            || proof.base != self.rules().revision
            || self.screen != Screen::Settings
            || !self.visible
        {
            return None;
        }
        proof.report.as_deref()
    }
    pub(super) fn receive_simulation(&mut self, mut report: Box<Report>) {
        let base = self.rules().revision;
        if let Some(p) = self.automation.proof.as_ref()
            && p.request == report.request
            && p.scope == self.scope
            && p.base == base
            && p.lease.valid()
            && self.visible
            && self.screen == Screen::Settings
        {
            // An activation of an old version can look identical to a first
            // publication in the candidate book. Consult the live book too.
            if let Some(parent) = report.stopped_by {
                let valid = p.independent.is_some_and(|draft| {
                    self.candidate_rules(Change::Merge { parent, draft })
                        .is_ok()
                });
                if !valid || report.positive || report.missing.is_some() {
                    report.stopped_by = None;
                }
            }
            if !self.writeback_enabled() {
                for case in &mut report.cases {
                    if case.planned[2] == 0 {
                        case.planned[1] = 0;
                    }
                }
            }
            if let Some(p) = self.automation.proof.as_mut() {
                p.report = Some(report);
            }
            self.wake();
        }
    }
    pub fn publish_rule(&mut self, request: u64) -> Result<(), &'static str> {
        self.check_rule_context()?;
        if self.simulation().is_none_or(|r| {
            r.request != request
                || !r.positive
                || self
                    .automation
                    .proof
                    .as_ref()
                    .is_none_or(|p| r.certified != Some(p.selected))
        }) {
            return Err("请先为拟发布的版本完成一次有效联测");
        }
        let proof = self.automation.proof.take().ok_or("请重新联测")?;
        if self.workers.events.pending_panel_close() || !proof.lease.valid() {
            return Err("联测已过期");
        }
        self.commit_rule_book(proof.next, true, Some(proof.selected.id))
    }

    /// A manual step is reusable as configuration only. Neither occurrences
    /// in a particular URL, filled answers, nor an inferred source is copied.
    pub fn last_manual_rule(&self) -> Option<Spec> {
        if !self.visible
            || self.locked
            || self.quit
            || self.demo
            || self.storage_busy()
            || !(self.screen == Screen::Settings
                || self.in_archive()
                    && self.screen == Screen::Cards
                    && self.automation.last_entry.is_some()
                    && self.automation.last_entry == self.selected.entry()
                    && self.selected_row().is_some())
        {
            return None;
        }
        self.automation.last.clone()
    }
    pub fn forget_last_manual_rule(&mut self) {
        self.automation.last = None;
        self.automation.last_entry = None;
        self.wake();
    }

    pub fn manual_rule(&self) -> Result<Spec, &'static str> {
        if self.demo
            || !self.can_transform()
            || self.trying_template()
            || self
                .preview()
                .is_none_or(|p| !p.ready() || p.bypass || p.steps.is_empty())
        {
            return Err("请先手动添加动作并核对结果");
        }
        let mut steps = Vec::new();
        for step in &self.actions.plan {
            if !step.keep.is_empty() {
                return Err("保留项按这条链接的位置选择，请先恢复默认清单再创建规则");
            }
            let op = match &step.template {
                Some(fill) => Op::Template(Pin {
                    id: fill.definition.id,
                    revision: fill.definition.revision,
                }),
                None => Op::Transform(step.action),
            };
            steps.push(RuleStep {
                id: steps.len() as u64 + 1,
                ..RuleStep::new(op)
            });
        }
        let mut tests = Vec::new();
        if matches!(
            steps.first().map(|s| s.op),
            Some(Op::Transform(Action::CleanLink))
        ) {
            tests.push(Test {
                field: Field::Kind,
                value: "link".into(),
                not: false,
            });
        }
        // The sample used later in the lab cannot choose a scope for the
        // user. Carry only verified evidence; an empty predicate is a draft
        // requiring a deliberate edit, never an implicit wildcard.
        let source = match &self.selected_row().ok_or("请重新选择记录")?.origin {
            Origin::Verified(name) => name.clone(),
            Origin::Unknown | Origin::Inferred(_) | Origin::Manual => String::new(),
        };
        tests.push(Test {
            field: Field::Source,
            value: source,
            not: false,
        });
        tests.push(Test {
            field: Field::Target,
            value: self
                .target_name()
                .filter(|_| self.target_available())
                .unwrap_or_default()
                .into(),
            not: false,
        });
        Ok(Spec {
            save: Default::default(),
            name: "我的处理步骤".into(),
            hook: Hook::Paste,
            steps,
            conditions: Conditions {
                mode: MatchMode::All,
                tests,
            },
            stop: false,
        })
    }
}
