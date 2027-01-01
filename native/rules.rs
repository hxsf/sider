//! Declarative local rules. Persistent definitions contain no sample values,
//! clipboard events, live targets, or per-invocation template answers.
pub mod book;
pub mod conditions;
mod evidence;
pub(crate) mod execute;
pub(crate) mod live;
pub mod plan;
use crate::transform::Action;
use conditions::{Conditions, Field, MatchMode, Test};
pub use evidence::{Call, Execution, Invocation, Lane, Shape, TrialStep};
pub use live::Processed;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum Hook {
    Copy,
    Paste,
    Flow,
    Block,
    Save,
}
impl Hook {
    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "复制时整理",
            Self::Paste => "粘贴前处理",
            Self::Flow => "可复用流程",
            Self::Block => "禁止保存",
            Self::Save => "保存前整理",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum Route {
    History,
    System,
    Both,
}
impl Route {
    pub fn label(self) -> &'static str {
        match self {
            Self::History => "仅历史",
            Self::System => "仅剪贴板",
            Self::Both => "两处",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub id: u64,
    pub revision: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum Op {
    Transform(Action),
    Template(Pin),
    Workflow(Pin),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(from = "StoredStep", into = "StoredStep")]
pub struct Step {
    /// Scoped to its owning rule or flow. Zero is a new, unnumbered edit
    /// and may never appear in a stored or executable definition.
    pub id: u64,
    /// Implementation semantics, independent of the template/flow pin.
    pub action_version: u16,
    pub enabled: bool,
    pub op: Op,
    pub route: Route,
}
impl Step {
    pub const VERSION: u16 = 1;
    pub const fn new(op: Op) -> Self {
        Self {
            id: 0,
            action_version: Self::VERSION,
            enabled: true,
            op,
            route: Route::History,
        }
    }
}
// Format 2 is deliberately shorter than an old object including its keys.
// The fixed tuple rejects missing and extra fields.
#[derive(Serialize, Deserialize)]
struct StoredStep(u64, u16, bool, Op, Route);

impl From<Step> for StoredStep {
    fn from(s: Step) -> Self {
        Self(s.id, s.action_version, s.enabled, s.op, s.route)
    }
}

impl From<StoredStep> for Step {
    fn from(StoredStep(id, action_version, enabled, op, route): StoredStep) -> Self {
        Self {
            id,
            action_version,
            enabled,
            op,
            route,
        }
    }
}
/// A beforeSave decision is metadata, never a clipboard action. Empty
/// options are omitted so existing definitions keep their original encoding.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveOptions {
    pub group: String,
    pub plain_text: bool,
}
impl SaveOptions {
    pub fn is_empty(&self) -> bool {
        self.group.is_empty() && !self.plain_text
    }
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub name: String,
    pub hook: Hook,
    pub conditions: Conditions,
    pub steps: Vec<Step>,
    pub stop: bool,
    #[serde(default, skip_serializing_if = "SaveOptions::is_empty")]
    pub save: SaveOptions,
}
impl Default for Spec {
    fn default() -> Self {
        Self {
            name: "整理网页链接".into(),
            hook: Hook::Copy,
            conditions: Conditions {
                mode: MatchMode::All,
                tests: vec![Test {
                    field: Field::Kind,
                    value: "link".into(),
                    not: false,
                }],
            },
            steps: vec![Step::new(Op::Transform(Action::CleanLink))],
            stop: false,
            save: SaveOptions::default(),
        }
    }
}

/// Editable inputs for a single isolated simulation. No serde implementation.
#[derive(Clone, Default)]
pub struct Sample {
    pub text: String,
    pub html: Option<String>,
    pub source: String,
    pub target: String,
    pub answers: Vec<Vec<Option<String>>>,
    /// Interactive answers carry their originating paths. A caller supplying
    /// a complete synthetic sample may specify its own values in call order.
    pub answer_paths: Vec<Option<Invocation>>,
}

#[derive(Clone)]
pub struct Missing {
    pub slot: usize,
    pub name: String,
    pub fields: Vec<crate::template::pattern::Field>,
    pub pin: Pin,
    pub invocation: Invocation,
}

/// An advisory comparison only. Neither samples nor transformed values belong
/// here, and only the original simulation may qualify a rule for publication.
pub struct SourceCheck {
    pub sample: &'static str,
    pub unverified: &'static str,
    pub reason: &'static str,
    pub caution: bool,
    pub hide_outputs: bool,
}

/// A bounded display sample of one permitted candidate, never a payload
/// that can be passed to the clipboard, stored in history or published.
pub struct TrialValue {
    pub excerpt: String,
    pub lines: usize,
    pub changed: bool,
}

/// One dry-run row. Only Report carries the primary sample's proof.
pub struct TrialRow {
    pub save: SaveOptions,
    pub label: &'static str,
    pub condition: &'static str,
    pub reason: String,
    pub caution: bool,
    pub history: Option<TrialValue>,
    pub system: Option<TrialValue>,
    pub output: Option<TrialValue>,
    pub completed: usize,
    pub skipped: usize,
    /// Candidate saves, writes and paste requests if the user confirms.
    /// A system rewrite still requires a separate opt-in.
    pub planned: [u8; 3],
}

pub struct Report {
    pub save: SaveOptions,
    pub request: u64,
    pub positive: bool,
    pub(crate) certified: Option<Pin>,
    /// Actual attempts in the primary run only. No body or field value.
    pub steps: Vec<TrialStep>,
    /// Short, policy-approved first result from the selected paste rule,
    /// only for a complete multi-step preview. Never an executable value.
    pub first_output: Option<String>,
    /// Observed on the reviewed paste path only. A stop is not a positive
    /// example for the skipped draft or permission to change either rule.
    pub stopped_by: Option<Pin>,
    pub summary: String,
    pub trace: Vec<String>,
    pub history: Option<String>,
    pub system: Option<String>,
    pub output: Option<String>,
    pub missing: Option<Missing>,
    pub source_check: Option<SourceCheck>,
    pub cases: Vec<TrialRow>,
}

pub(crate) struct Simulation {
    pub env: execute::Environment,
    pub selected: Pin,
    pub request: u64,
    pub sample: Sample,
}
