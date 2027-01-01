//! Validate an immutable rule book and expand one invocation into leaf actions.
//! A workflow call binds a specific published version and its caller's route.
//! No runtime evidence, template answers or platform handles live here.
use super::{
    Call, Hook, Invocation, Lane, Op, Pin, Route, Spec, Step,
    book::Book,
    conditions::{Field, MatchMode},
};
use crate::{
    template::{
        self,
        catalog::{Catalog, Definition},
        pattern,
    },
    transform::{Action, MAX_STEPS},
};
use std::{collections::HashMap, sync::Arc};

const MAX_DEPTH: usize = 4;
const TOO_DEEP: &str = "工作流最多嵌套引用 4 层";
const MISSING_FLOW: &str = "找不到引用的工作流版本";
const WRONG_KIND: &str = "只能引用已发布的工作流版本";
const TOO_LONG: &str = "每条规则或工作流展开后最多执行 16 步";
pub(super) const GROUP_ERROR: &str = "组名须为 1 至 64 个字符，不能包含控制字符";

/// Built-in definitions share the reserved ID zero and have distinct revisions.
pub fn definition(pin: Pin, templates: &Catalog) -> Option<Arc<Definition>> {
    find_definition(pin, Some(templates))
}

fn find_definition(pin: Pin, templates: Option<&Catalog>) -> Option<Arc<Definition>> {
    if pin.id == 0 {
        template::builtins()
            .into_iter()
            .find(|d| d.revision == pin.revision)
    } else {
        templates?.get(pin.id, pin.revision)
    }
}

/// Check every restorable version, including inactive ones. A paused book
/// must be safe to resume, so pause never exempts a plan from validation.
pub fn validate(book: &Book, templates: &Catalog) -> Result<(), &'static str> {
    book.validate()?;
    let mut planner = Planner::new(book, Some(templates));
    let mut cost = Cost::default();
    for record in &book.entries {
        let flow = record.versions.first().map(|s| s.hook == Hook::Flow);
        if record.published().is_none() && (record.enabled || !record.versions.is_empty()) {
            return Err("找不到当前启用的规则版本");
        }
        for (index, spec) in record.versions.iter().chain(&record.draft).enumerate() {
            if flow.is_some_and(|was| was != (spec.hook == Hook::Flow)) {
                return Err("发布后不能在规则和工作流之间切换，请另建一条");
            }
            let draft = index == record.versions.len();
            let expanded = planner.expand(spec, draft)?;
            if !draft
                && record.enabled
                && record.active == Some(index as u64 + 1)
                && spec.hook != Hook::Flow
            {
                cost.add(spec, &expanded.steps)?;
            }
        }
    }
    Ok(())
}

pub fn expand(spec: &Spec, book: &Book, templates: &Catalog) -> Result<Vec<Step>, &'static str> {
    Ok(resolve(spec, book, templates)?
        .into_iter()
        .map(|p| p.step)
        .collect())
}

#[derive(Clone)]
pub struct Planned {
    pub step: Step,
    pub calls: Vec<Call>,
}

impl Planned {
    pub(super) fn invocation(&self, root: Pin, lane: Lane) -> Invocation {
        Invocation {
            root,
            calls: self.calls.clone(),
            step: self.step,
            lane,
        }
    }
}

pub fn resolve(
    spec: &Spec,
    book: &Book,
    templates: &Catalog,
) -> Result<Vec<Planned>, &'static str> {
    Ok(Planner::new(book, Some(templates))
        .expand(spec, false)?
        .steps)
}

/// Compare the effective paste operations, including pinned flows, without
/// flattening the stored definitions. Copy routes have no effect on paste.
pub(super) fn merge(book: &Book, original: &Spec, tail: &Spec) -> Result<Spec, &'static str> {
    let mut planner = Planner::new(book, None);
    let a = planner.expand(original, false)?.steps;
    let b = planner.expand(tail, false)?.steps;
    if a.len() >= b.len()
        && a[a.len() - b.len()..]
            .iter()
            .zip(&b)
            .all(|(x, y)| x.step.op == y.step.op && x.step.action_version == y.step.action_version)
    {
        return Err("前面的规则末尾已有这些步骤，无需重复合并");
    }
    let mut merged = original.clone();
    merged.steps.extend_from_slice(&tail.steps);
    planner.expand(&merged, false)?;
    Ok(merged)
}

#[derive(Default)]
struct Cost {
    tests: usize,
    regexes: usize,
    actions: usize,
}

impl Cost {
    fn add(&mut self, spec: &Spec, steps: &[Planned]) -> Result<(), &'static str> {
        self.tests += spec.conditions.tests.len();
        self.regexes += spec
            .conditions
            .tests
            .iter()
            .filter(|test| test.field == Field::Regex)
            .count();
        self.actions += steps
            .iter()
            .map(|p| p.step.lanes(spec.hook).len())
            .sum::<usize>();
        if self.tests > 128 || self.regexes > 8 {
            return Err("启用的规则合计最多 128 个条件，其中正则最多 8 个");
        }
        if self.actions > 128 {
            return Err("启用的规则合计最多 128 步，复制到两处按两步计");
        }
        Ok(())
    }
}

// Copy accumulates history and system outputs independently. A paste or
// standalone workflow always has a single upstream value.
fn lanes(hook: Hook, route: Route) -> u8 {
    match (hook, route) {
        (Hook::Copy, Route::System) => 2,
        (Hook::Copy, Route::Both) => 3,
        _ => 1,
    }
}

// Also checked when decoding the book, before any inactive version or
// draft can be selected. Only draft creation may normalize a group name.
pub(super) fn check_save(spec: &Spec, draft: bool) -> Result<(), &'static str> {
    if spec.hook != Hook::Save {
        return if spec.save.is_empty() {
            Ok(())
        } else {
            Err("只有保存前整理可以设置分组或仅保留纯文本")
        };
    }
    if !spec.steps.is_empty() {
        return Err("保存前整理不能添加动作、模板或工作流");
    }
    if spec.conditions.has_target() {
        return Err("保存前没有粘贴目标，请移除目标应用条件");
    }
    if !spec.save.group.is_empty()
        && crate::model::group_name(&spec.save.group).ok() != Some(spec.save.group.as_str())
    {
        return Err(GROUP_ERROR);
    }
    if !draft && spec.save.is_empty() {
        return Err("请选择分组或勾选仅保留纯文本");
    }
    Ok(())
}

fn check_spec(spec: &Spec, draft: bool) -> Result<(), &'static str> {
    if spec.name.trim().is_empty()
        || spec.name.chars().count() > 40
        || spec.name.chars().any(char::is_control)
    {
        return Err("名称须为 1 至 40 个字符，不能包含控制字符");
    }
    if spec.steps.len() > MAX_STEPS {
        return Err("每条规则或工作流最多配置 16 步");
    }
    if !draft && spec.conditions.mode == MatchMode::Any && spec.conditions.tests.is_empty() {
        return Err("“满足任一”至少需要一个条件");
    }
    check_save(spec, draft)?;
    match spec.hook {
        Hook::Flow if !spec.conditions.tests.is_empty() || spec.stop => {
            return Err("可复用流程只能包含动作，不能设置条件或停止后续规则");
        }
        Hook::Block if spec.stop || !spec.steps.is_empty() => {
            return Err("禁止保存只能设置条件，不能添加动作或停止后续规则");
        }
        Hook::Block if !draft && spec.conditions.tests.is_empty() => {
            return Err("禁止保存至少需要一个条件");
        }
        _ => (),
    }
    if draft {
        spec.conditions.validate_draft(spec.hook == Hook::Paste)
    } else {
        spec.conditions.validate(spec.hook == Hook::Paste)
    }
}

#[derive(Clone, Default)]
struct Expanded {
    steps: Vec<Planned>,
    // Relative depth must also be checked on a cache hit reached through a
    // deeper branch. A shared subgraph is not by itself a reference cycle.
    depth: usize,
}

struct Planner<'a> {
    book: &'a Book,
    templates: Option<&'a Catalog>,
    stack: Vec<Pin>,
    flows: HashMap<Pin, Expanded>,
    required: HashMap<Pin, bool>,
}

impl<'a> Planner<'a> {
    fn new(book: &'a Book, templates: Option<&'a Catalog>) -> Self {
        Self {
            book,
            templates,
            stack: Vec::new(),
            flows: HashMap::new(),
            required: HashMap::new(),
        }
    }

    fn requires_answer(&mut self, pin: Pin) -> Result<bool, &'static str> {
        if let Some(required) = self.required.get(&pin) {
            return Ok(*required);
        }
        let def = find_definition(pin, self.templates).ok_or("找不到引用的模板版本")?;
        let parsed = pattern::parse(&def.body)?;
        let required = parsed.fields().iter().any(|field| field.required);
        self.required.insert(pin, required);
        Ok(required)
    }

    fn flow(&mut self, pin: Pin) -> Result<Expanded, &'static str> {
        if self.stack.contains(&pin) {
            return Err("工作流存在循环引用，请移除成环的步骤");
        }
        if self.stack.len() >= MAX_DEPTH {
            return Err(TOO_DEEP);
        }
        if let Some(cached) = self.flows.get(&pin) {
            if self.stack.len() + 1 + cached.depth > MAX_DEPTH {
                return Err(TOO_DEEP);
            }
            return Ok(cached.clone());
        }
        let spec = self.book.pinned(pin).ok_or(MISSING_FLOW)?;
        if spec.hook != Hook::Flow {
            return Err(WRONG_KIND);
        }
        self.stack.push(pin);
        let expanded = self.expand(spec, false);
        self.stack.pop();
        let expanded = expanded?;
        self.flows.insert(pin, expanded.clone());
        Ok(expanded)
    }

    fn expand(&mut self, spec: &Spec, draft: bool) -> Result<Expanded, &'static str> {
        check_spec(spec, draft)?;
        let mut out = Expanded::default();
        for &step in &spec.steps {
            if step.action_version != Step::VERSION {
                return Err("当前版本不支持这一步的动作版本");
            }
            // Disabled steps retain their pins. Check that the dependencies
            // exist and are acyclic, but don't give them an execution lane.
            match step.op {
                Op::Transform(Action::Template) => return Err("套用模板必须指定模板版本"),
                Op::Transform(_) => (),
                // Book::merge_candidate only owns the rule book. Check the
                // shape of custom pins there, then require the exact catalog
                // entry in validate() and every executable expansion.
                Op::Template(pin) if self.templates.is_none() && pin.id != 0 => {
                    if pin.revision == 0 {
                        return Err("找不到引用的模板版本");
                    }
                }
                Op::Template(pin) => {
                    self.requires_answer(pin)?;
                }
                Op::Workflow(pin) => {
                    let nested = self.flow(pin)?;
                    out.depth = out.depth.max(1 + nested.depth);
                    if step.enabled {
                        if out.steps.len() + nested.steps.len() > MAX_STEPS {
                            return Err(TOO_LONG);
                        }
                        out.steps.extend(nested.steps.into_iter().map(|mut leaf| {
                            leaf.step.route = step.route;
                            leaf.calls.insert(
                                0,
                                Call {
                                    step: step.id,
                                    action_version: step.action_version,
                                    flow: pin,
                                },
                            );
                            leaf
                        }));
                    }
                    continue;
                }
            }
            if step.enabled {
                if out.steps.len() == MAX_STEPS {
                    return Err(TOO_LONG);
                }
                out.steps.push(Planned {
                    step,
                    calls: vec![],
                });
            }
        }
        if !draft && !matches!(spec.hook, Hook::Block | Hook::Save) {
            if out.steps.is_empty() {
                return Err("请至少启用一个动作");
            }
            let mut plain = 0;
            for Planned { step, .. } in &out.steps {
                let lanes = lanes(spec.hook, step.route);
                if step.op == Op::Transform(Action::Markdown) && plain & lanes != 0 {
                    return Err("HTML 转 Markdown 需要原始 HTML，请移到所在通道的第一步");
                }
                if spec.hook == Hook::Copy
                    && let Op::Template(pin) = step.op
                    && self.requires_answer(pin)?
                {
                    return Err("复制时不能填写模板必填项，请改用默认值或粘贴前处理");
                }
                plain |= lanes;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        rules::{
            book::Change,
            conditions::{Conditions, Test},
        },
        template::catalog::Change as TemplateChange,
    };

    fn spec(hook: Hook, steps: Vec<Step>) -> Spec {
        Spec {
            save: Default::default(),
            name: "示例".into(),
            hook,
            steps,
            conditions: Conditions::default(),
            stop: false,
        }
    }
    fn action(a: Action) -> Step {
        Step::new(Op::Transform(a))
    }
    fn call(pin: Pin) -> Step {
        Step::new(Op::Workflow(pin))
    }
    fn save(book: &mut Book, id: Option<u64>, spec: Spec) -> u64 {
        book.apply(book.revision, Change::Draft { id, spec })
            .unwrap();
        id.unwrap_or_else(|| book.entries.last().unwrap().id)
    }
    fn publish(book: &mut Book, id: Option<u64>, spec: Spec) -> Pin {
        let id = save(book, id, spec);
        book.apply(book.revision, Change::Publish(id)).unwrap();
        Pin {
            id,
            revision: book.record(id).unwrap().active.unwrap(),
        }
    }
    fn condition(field: Field, value: &str) -> Test {
        Test {
            field,
            value: value.to_owned(),
            not: false,
        }
    }

    #[test]
    fn before_save_uses_canonical_metadata_and_no_executable_steps_or_target() {
        let mut b = Book::default();
        let c = Catalog::default();
        let mut s = spec(Hook::Save, vec![]);
        let id = save(&mut b, None, s.clone());
        assert!(validate(&b, &c).is_ok() && expand(&s, &b, &c).is_err());
        s.save.plain_text = true;
        s.stop = true;
        assert!(expand(&s, &b, &c).unwrap().is_empty());
        for bad in [
            " ".to_owned(),
            "a\nb".to_owned(),
            "a\t".to_owned(),
            "组".repeat(65),
        ] {
            s.save.group = bad;
            assert!(
                b.apply(
                    b.revision,
                    Change::Draft {
                        id: Some(id),
                        spec: s.clone()
                    }
                )
                .is_err()
            );
        }
        s.save.plain_text = false;
        s.save.group = format!("  {}  ", "组".repeat(64));
        let pin = publish(&mut b, Some(id), s);
        assert!(validate(&b, &c).is_ok());
        let s = b.pinned(pin).unwrap().clone();
        assert_eq!(s.save.group, "组".repeat(64));
        for hook in [Hook::Copy, Hook::Paste, Hook::Block, Hook::Flow] {
            let mut other = spec(hook, vec![]);
            other.save = s.save.clone();
            assert!(check_spec(&other, true).is_err());
        }
        for step in [
            action(Action::Trim),
            call(pin),
            Step::new(Op::Template(pin)),
        ] {
            let mut bad = s.clone();
            bad.steps.push(Step {
                enabled: false,
                ..step
            });
            assert!(check_spec(&bad, true).is_err());
        }
        let mut bad = s;
        bad.conditions.tests.push(condition(Field::Target, "Notes"));
        assert!(check_spec(&bad, true).is_err() && check_spec(&bad, false).is_err());
    }

    #[test]
    fn incomplete_drafts_are_allowed_but_their_shape_and_dependencies_are_checked() {
        let mut book = Book::default();
        let templates = Catalog::default();
        let empty = spec(Hook::Copy, vec![]);
        let id = save(&mut book, None, empty.clone());
        assert!(validate(&book, &templates).is_ok());
        assert!(expand(&empty, &book, &templates).is_err());
        for bad in [
            Spec {
                name: "字".repeat(41),
                ..empty.clone()
            },
            Spec {
                name: " ".into(),
                ..empty.clone()
            },
            spec(Hook::Paste, vec![action(Action::Trim); MAX_STEPS + 1]),
            spec(Hook::Paste, vec![action(Action::Template)]),
            spec(Hook::Flow, vec![call(Pin { id, revision: 1 })]),
            spec(
                Hook::Paste,
                vec![Step {
                    enabled: false,
                    ..Step::new(Op::Template(Pin {
                        id: 0,
                        revision: 55,
                    }))
                }],
            ),
        ] {
            save(&mut book, Some(id), bad);
            assert!(validate(&book, &templates).is_err());
        }
        let mut target = empty;
        target
            .conditions
            .tests
            .push(condition(Field::Target, "Notes"));
        save(&mut book, Some(id), target.clone());
        assert!(validate(&book, &templates).is_err());
        target.hook = Hook::Paste;
        save(&mut book, Some(id), target);
        assert!(validate(&book, &templates).is_ok());
    }

    #[test]
    fn blocks_require_a_guard_and_cannot_stop_or_perform_actions() {
        let mut b = Book::default();
        let c = Catalog::default();
        let mut block = spec(Hook::Block, vec![]);
        assert!(expand(&block, &b, &c).is_err());
        block
            .conditions
            .tests
            .push(condition(Field::Contains, "test"));
        assert!(expand(&block, &b, &c).unwrap().is_empty());
        publish(&mut b, None, block.clone());
        b.apply(b.revision, Change::Pause(true)).unwrap();
        assert!(validate(&b, &c).is_ok());
        block.stop = true;
        assert!(expand(&block, &b, &c).is_err());
        block.stop = false;
        block.steps.push(action(Action::Lower));
        assert!(expand(&block, &b, &c).is_err());
        block.hook = Hook::Flow;
        assert!(expand(&block, &b, &c).is_err());
        block.conditions = Conditions::default();
        block.stop = true;
        assert!(expand(&block, &b, &c).is_err());
        block.stop = false;
        block.conditions.mode = MatchMode::Any;
        assert!(expand(&block, &b, &c).is_err());
    }

    #[test]
    fn t31_versions_are_pinned_and_each_invocation_inherits_its_own_route() {
        let mut b = Book::default();
        let c = Catalog::default();
        let old = publish(&mut b, None, spec(Hook::Flow, vec![action(Action::Lower)]));
        let newer = publish(
            &mut b,
            Some(old.id),
            spec(Hook::Flow, vec![action(Action::Upper)]),
        );
        let inner = publish(&mut b, None, spec(Hook::Flow, vec![call(old), call(newer)]));
        let system = Step {
            route: Route::System,
            ..call(inner)
        };
        let both = Step {
            route: Route::Both,
            ..call(inner)
        };
        let rule = spec(Hook::Copy, vec![system, both]);
        let expected = [Route::System, Route::Both]
            .into_iter()
            .flat_map(|route| {
                [(1, Action::Lower), (2, Action::Upper)].map(|(id, op)| Step {
                    id,
                    route,
                    ..action(op)
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(expand(&rule, &b, &c).unwrap(), expected);
        b.apply(b.revision, Change::Activate(old)).unwrap();
        b.apply(b.revision, Change::Enable(old.id, false)).unwrap();
        assert_eq!(expand(&rule, &b, &c).unwrap(), expected);
        let published = publish(&mut b, None, rule);
        assert!(validate(&b, &c).is_ok());
        assert!(expand(&spec(Hook::Paste, vec![call(published)]), &b, &c).is_err());
        save(
            &mut b,
            Some(old.id),
            spec(Hook::Copy, vec![action(Action::Trim)]),
        );
        assert!(validate(&b, &c).is_err());
        b.entries[0].draft = None;
        b.entries[0].versions[1].steps.clear();
        assert!(validate(&b, &c).is_err());
    }

    #[test]
    fn cycles_depth_and_expanded_length_are_bounded_even_in_shared_subgraphs() {
        let mut b = Book::default();
        let c = Catalog::default();
        let leaf = publish(&mut b, None, spec(Hook::Flow, vec![action(Action::Trim)]));
        let mut chain = vec![leaf];
        for _ in 0..4 {
            let f = spec(Hook::Flow, vec![call(*chain.last().unwrap())]);
            chain.push(publish(&mut b, None, f));
        }
        assert!(expand(&spec(Hook::Paste, vec![call(chain[3])]), &b, &c).is_ok());
        let deep = spec(Hook::Paste, vec![call(chain[1]), call(chain[4])]);
        assert_eq!(expand(&deep, &b, &c), Err(TOO_DEEP));
        let pair = publish(&mut b, None, spec(Hook::Flow, vec![call(leaf); 2]));
        let mut repeated = spec(Hook::Copy, vec![call(pair); 9]);
        assert_eq!(expand(&repeated, &b, &c), Err(TOO_LONG));
        repeated.steps[0].enabled = false;
        assert_eq!(expand(&repeated, &b, &c).unwrap().len(), MAX_STEPS);
        // A malformed version can hide a back-edge inside a disabled step.
        b.entries[0].versions[0].steps.push(Step {
            enabled: false,
            ..call(chain[1])
        });
        assert!(validate(&b, &c).is_err());
    }

    #[test]
    fn html_requires_an_untouched_lane_after_expansion_and_disabled_steps_are_skipped() {
        let mut b = Book::default();
        let c = Catalog::default();
        let convert = publish(
            &mut b,
            None,
            spec(Hook::Flow, vec![action(Action::Markdown)]),
        );
        let mut pipeline = spec(
            Hook::Copy,
            vec![
                action(Action::Trim),
                Step {
                    route: Route::System,
                    ..call(convert)
                },
            ],
        );
        assert_eq!(expand(&pipeline, &b, &c).unwrap().len(), 2);
        pipeline.hook = Hook::Paste;
        assert!(expand(&pipeline, &b, &c).is_err());
        pipeline.hook = Hook::Copy;
        pipeline.steps[1].route = Route::Both;
        assert!(expand(&pipeline, &b, &c).is_err());
        pipeline.steps[0].enabled = false;
        assert_eq!(expand(&pipeline, &b, &c).unwrap().len(), 1);
        pipeline.steps[1].enabled = false;
        assert!(expand(&pipeline, &b, &c).is_err());
    }

    #[test]
    fn t24_copy_rejects_nested_required_prompts_but_paste_can_ask_for_them() {
        let mut b = Book::default();
        let mut c = Catalog::default();
        c.apply(TemplateChange::Create {
            name: "摘录".into(),
            body: "{{姓名=朋友}} {{内容}}".into(),
        })
        .unwrap();
        let old = Pin {
            id: c.current()[0].id,
            revision: 1,
        };
        c.apply(TemplateChange::Update {
            id: old.id,
            expected: 1,
            name: "摘录".into(),
            body: "{{姓名}} {{内容}}".into(),
        })
        .unwrap();
        let latest = Pin { revision: 2, ..old };
        let sub = publish(
            &mut b,
            None,
            spec(Hook::Flow, vec![Step::new(Op::Template(latest))]),
        );
        let mut copy = spec(Hook::Copy, vec![call(sub)]);
        assert!(expand(&copy, &b, &c).is_err());
        copy.hook = Hook::Paste;
        assert_eq!(expand(&copy, &b, &c).unwrap()[0].op, Op::Template(latest));
        copy.hook = Hook::Copy;
        copy.steps = vec![
            Step::new(Op::Template(old)),
            Step::new(Op::Template(Pin { id: 0, revision: 2 })),
        ];
        assert_eq!(expand(&copy, &b, &c).unwrap().len(), 2);
        copy.steps
            .push(Step::new(Op::Template(Pin { id: 0, revision: 1 })));
        let id = save(&mut b, None, copy);
        assert!(validate(&b, &c).is_ok());
        b.apply(b.revision, Change::Publish(id)).unwrap();
        assert!(validate(&b, &c).is_err());
    }

    #[test]
    fn active_cost_counts_invocations_per_lane_even_while_paused() {
        let mut b = Book::default();
        let c = Catalog::default();
        let both = Step {
            route: Route::Both,
            ..action(Action::Trim)
        };
        for _ in 0..4 {
            publish(&mut b, None, spec(Hook::Copy, vec![both; MAX_STEPS]));
        }
        assert!(validate(&b, &c).is_ok());
        let last = publish(&mut b, None, spec(Hook::Paste, vec![action(Action::Lower)]));
        b.apply(b.revision, Change::Pause(true)).unwrap();
        assert!(validate(&b, &c).is_err());
        b.apply(b.revision, Change::Enable(last.id, false)).unwrap();
        assert!(validate(&b, &c).is_ok());
    }

    #[test]
    fn global_condition_limits_include_exclusions_but_charge_only_the_active_version() {
        let mut b = Book::default();
        let c = Catalog::default();
        let mut exclusion = spec(Hook::Block, vec![]);
        exclusion.conditions.tests = vec![condition(Field::Regex, "^x"); 4];
        let first = publish(&mut b, None, exclusion.clone());
        publish(&mut b, Some(first.id), exclusion.clone());
        publish(&mut b, None, exclusion.clone());
        assert!(validate(&b, &c).is_ok());
        exclusion.conditions.tests.truncate(1);
        let overflow = publish(&mut b, None, exclusion);
        assert!(validate(&b, &c).is_err());
        b.apply(b.revision, Change::Enable(overflow.id, false))
            .unwrap();
        let mut literal = spec(Hook::Paste, vec![action(Action::Trim)]);
        literal.conditions.tests = vec![condition(Field::Contains, "x"); 15];
        for _ in 0..8 {
            publish(&mut b, None, literal.clone());
        }
        assert!(validate(&b, &c).is_ok());
        literal.conditions.tests.truncate(1);
        publish(&mut b, None, literal);
        assert!(validate(&b, &c).is_err());
    }
}
