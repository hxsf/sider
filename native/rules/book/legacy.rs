//! Read only. V1 had no identity linking a step in one version to another,
//! so do not infer continuity from equal names, positions or operations.
//! Allocate distinct numbers in stored order, immutable versions first.
use super::*;
use crate::rules::{Route, conditions::Conditions};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldBook {
    revision: u64,
    paused: bool,
    entries: Vec<OldRecord>,
    serial: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldRecord {
    id: u64,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    draft: Option<OldSpec>,
    versions: Vec<OldSpec>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    active: Option<u64>,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldSpec {
    name: String,
    hook: Hook,
    conditions: Conditions,
    steps: Vec<OldStep>,
    stop: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldStep {
    enabled: bool,
    op: Op,
    route: Route,
}

fn record(old: OldRecord) -> Record {
    let mut step_serial = 0;
    let mut convert = |spec: OldSpec| Spec {
        save: Default::default(),
        name: spec.name,
        hook: spec.hook,
        conditions: spec.conditions,
        stop: spec.stop,
        steps: spec
            .steps
            .into_iter()
            .map(|step| {
                step_serial += 1;
                Step {
                    id: step_serial,
                    action_version: 1,
                    enabled: step.enabled,
                    op: step.op,
                    route: step.route,
                }
            })
            .collect(),
    };
    let versions = old.versions.into_iter().map(&mut convert).collect();
    let draft = old.draft.map(convert);
    Record {
        id: old.id,
        active: old.active,
        enabled: old.enabled,
        versions,
        draft,
        step_serial,
    }
}

pub(super) fn decode(data: &[u8]) -> Result<Book, Error> {
    let old: OldBook = serde_json::from_slice(data).map_err(|_| Error::Invalid)?;
    if old
        .entries
        .iter()
        .flat_map(|r| r.versions.iter().chain(&r.draft))
        .any(|spec| spec.hook == Hook::Save)
    {
        return Err(Error::Invalid);
    }
    Ok(Book {
        revision: old.revision,
        paused: old.paused,
        entries: old.entries.into_iter().map(record).collect(),
        serial: old.serial,
    })
}
