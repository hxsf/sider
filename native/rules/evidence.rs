//! Non-serializable identity and observations from one evaluation. Positions
//! in a flattened plan are never used as persistent identifiers.
use super::{Hook, Pin, Route, Step};
use crate::platform::Payload;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    pub step: u64,
    pub action_version: u16,
    pub flow: Pin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    History,
    System,
    Output,
}

impl Lane {
    pub fn label(self) -> &'static str {
        match self {
            Self::History => Route::History.label(),
            Self::System => Route::System.label(),
            Self::Output => "处理结果",
        }
    }
}

impl Step {
    pub fn lanes(&self, hook: Hook) -> &'static [Lane] {
        match (hook, self.route) {
            (Hook::Copy, Route::History) => &[Lane::History],
            (Hook::Copy, Route::System) => &[Lane::System],
            (Hook::Copy, Route::Both) => &[Lane::History, Lane::System],
            (Hook::Flow | Hook::Paste, _) => &[Lane::Output],
            (Hook::Block | Hook::Save, _) => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub root: Pin,
    pub calls: Vec<Call>,
    pub step: Step,
    pub lane: Lane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Text,
    Html,
}

impl Shape {
    pub(super) fn of(payload: &Payload) -> Self {
        if payload.html.is_some() {
            Self::Html
        } else {
            Self::Text
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Html => "文本与 HTML",
            Self::Text => "纯文本",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Execution {
    Done { output: Shape, changed: bool },
    Skipped,
    Missing,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrialStep {
    pub trace_index: usize,
    pub invocation: Invocation,
    pub input: Shape,
    pub status: Execution,
}
