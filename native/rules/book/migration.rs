//! Exercise actual v1 wire objects, never a v2 writer in disguise.
use super::*;
use crate::template::catalog::Catalog;
use serde_json::{Value, json};

fn step(op: Value) -> Value {
    json!({"enabled":true, "op":op, "route":"History"})
}
fn old_book() -> Value {
    let spec = |name: &str, hook: &str, steps: Vec<Value>| {
        json!({
            "name": name, "hook": hook, "conditions":{"mode":"All", "tests":[]},
            "steps":steps, "stop":false
        })
    };
    let flow = spec("旧流程", "Flow", vec![step(json!({"Transform":"Trim"}))]);
    let rule = spec(
        "旧模板",
        "Paste",
        vec![
            step(json!({"Workflow":{"id":1,"revision":1}})),
            step(json!({"Template":{"id":0,"revision":1}})),
        ],
    );
    json!({"revision":9,"paused":false,"serial":2,"entries":[
        {"id":1, "draft":null,"versions":[flow,flow],"active":2,"enabled":true},
        {"id":2, "draft":rule,"versions":[rule],"active":1,"enabled":true},
    ]})
}
fn database(format: i64, body: &Value) -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE rule_book(
        singleton INTEGER PRIMARY KEY CHECK(singleton=1), format INTEGER NOT NULL,
        body BLOB NOT NULL CHECK(typeof(body)='blob' AND length(body) BETWEEN 1 AND 2097152));",
    )
    .unwrap();
    db.execute(
        "INSERT INTO rule_book VALUES(1,?1,?2)",
        (format, serde_json::to_vec(body).unwrap()),
    )
    .unwrap();
    db
}
fn same_row(db: &Connection, format: i64, body: &Value) {
    assert!(
        db.query_row(
            "SELECT format=?1 AND body=?2 FROM rule_book",
            (format, serde_json::to_vec(body).unwrap()),
            |r| r.get::<_, bool>(0)
        )
        .unwrap()
    );
}

#[test]
fn legacy_pins_upgrade_only_on_a_real_commit_and_failed_writes_restore_the_whole_row() {
    let old = old_book();
    let mut db = database(1, &old);
    let before = load(&db).unwrap();
    let catalog = Catalog::default();
    plan::validate(&before, &catalog).unwrap();
    let rule = before.record(2).unwrap();
    assert_eq!(rule.published().unwrap().steps[0].id, 1);
    assert_eq!(rule.draft.as_ref().unwrap().steps[0].id, 3);
    let expanded = plan::expand(rule.published().unwrap(), &before, &catalog).unwrap();
    assert_eq!(expanded[0].id, 1);
    assert_eq!(expanded[1].op, Op::Template(Pin { id: 0, revision: 1 }));
    let tx = db.transaction().unwrap();
    save(&tx, &before, &before).unwrap();
    tx.commit().unwrap();
    same_row(&db, 1, &old);
    let mut after = before.clone();
    let mut draft = rule.draft.clone().unwrap();
    draft.steps.swap(0, 1);
    after
        .apply(
            after.revision,
            Change::Draft {
                id: Some(2),
                spec: draft,
            },
        )
        .unwrap();
    for fail in [
        "SELECT RAISE(FAIL, 'rollback');",
        "UPDATE rule_book SET format=1;",
    ] {
        let tx = db.transaction().unwrap();
        tx.execute_batch(&format!(
            "CREATE TRIGGER fault AFTER UPDATE ON rule_book BEGIN {fail} END;"
        ))
        .unwrap();
        assert!(save(&tx, &before, &after).is_err());
        tx.execute_batch("DROP TRIGGER fault").unwrap();
        tx.commit().unwrap();
        same_row(&db, 1, &old);
    }
    let tx = db.transaction().unwrap();
    save(&tx, &before, &after).unwrap();
    assert!(load(&tx).unwrap() == after);
    tx.rollback().unwrap();
    same_row(&db, 1, &old);
    let tx = db.transaction().unwrap();
    save(&tx, &before, &after).unwrap();
    tx.commit().unwrap();
    let (format, restored) = read(&db).unwrap();
    assert_eq!(format, 2);
    assert!(restored == after);
    assert!(restored.record(2).unwrap().versions == rule.versions);
    assert_eq!(
        restored.record(2).unwrap().draft.as_ref().unwrap().steps[0].id,
        4
    );
    plan::validate(&restored, &catalog).unwrap();
}

#[test]
fn before_save_preserves_unextended_v2_bytes_and_rollback_keeps_the_old_plan() {
    // The input is the old encoder's actual compact wire shape. No "save"
    // key is present, including on the previously published version.
    let wire = br#"{"revision":2,"paused":false,"entries":[{"i":1,"d":null,"v":[{"name":"case","hook":"Copy","conditions":{"mode":"All","tests":[]},"steps":[[1,1,true,{"Transform":"Upper"},"History"]],"stop":false}],"a":1,"e":true,"s":1}],"s":1}"#;
    let value: Value = serde_json::from_slice(wire).unwrap();
    let mut db = database(2, &value);
    let before = load(&db).unwrap();
    assert_eq!(before.encode().unwrap(), wire);
    assert!(before.entries[0].published().unwrap().save.is_empty());
    let mut spec = Spec {
        hook: Hook::Save,
        steps: vec![],
        ..Spec::default()
    };
    spec.save.group = "   项目  ".into();
    spec.save.plain_text = true;
    let mut next = before.clone();
    next.apply(2, Change::Draft { id: Some(1), spec }).unwrap();
    next.apply(3, Change::Publish(1)).unwrap();
    plan::validate(&next, &Catalog::default()).unwrap();
    let tx = db.transaction().unwrap();
    save(&tx, &before, &next).unwrap();
    tx.rollback().unwrap();
    same_row(&db, 2, &value);
    let tx = db.transaction().unwrap();
    save(&tx, &before, &next).unwrap();
    tx.commit().unwrap();
    let (format, restored) = read(&db).unwrap();
    assert_eq!(format, 2);
    let options = &restored.entries[0].published().unwrap().save;
    assert!(options.group == "项目" && options.plain_text);
    let mut old = restored.clone();
    old.apply(4, Change::Activate(Pin { id: 1, revision: 1 }))
        .unwrap();
    let tx = db.transaction().unwrap();
    save(&tx, &restored, &old).unwrap();
    tx.commit().unwrap();
    let active = load(&db).unwrap();
    assert!(active.entries[0].published() == before.entries[0].published());
    assert!(active.entries[0].versions[1].save == *options);
    let current = serde_json::to_value(&active).unwrap();
    assert!(current["entries"][0]["v"][0].get("save").is_none());
    for fault in 0..6 {
        let mut invalid = current.clone();
        let versions = &mut invalid["entries"][0]["v"];
        match fault {
            0 => versions[0]["save"] = json!({"group":"X", "plain_text":false}),
            1 => versions[1]["save"]["unknown"] = json!(0),
            2 => versions[1]["save"]["group"] = json!(" \tinvalid"),
            3 => versions[1]["save"]["group"] = json!("  padded  "),
            4 => versions[1]["save"] = json!({"group":"", "plain_text":false}),
            _ => versions[1]["steps"] = versions[0]["steps"].clone(),
        }
        let rejected = database(2, &invalid);
        assert!(matches!(load(&rejected), Err(Error::Invalid)));
        same_row(&rejected, 2, &invalid);
    }
}

#[test]
fn format_mixing_unknown_fields_and_malformed_step_metadata_are_never_repaired_on_read() {
    let old = old_book();
    let current = serde_json::to_value(load(&database(1, &old)).unwrap()).unwrap();
    let bad = |fmt, body: &Value| {
        let db = database(fmt, body);
        assert!(matches!(load(&db), Err(Error::Invalid)));
        same_row(&db, fmt, body);
    };
    bad(1, &current);
    bad(2, &old);
    let mut future = old.clone();
    future["entries"][1]["draft"]["hook"] = json!("Save");
    future["entries"][1]["draft"]["steps"] = json!([]);
    bad(1, &future);
    for ptr in [
        "",
        "/entries/1",
        "/entries/1/draft",
        "/entries/1/versions/0/steps/0",
        "/entries/1/versions/0/steps/0/op/Workflow",
        "/entries/1/draft/conditions",
    ] {
        let mut value = old.clone();
        value.pointer_mut(ptr).unwrap()["new_field"] = json!(1);
        bad(1, &value);
    }
    for key in ["d", "a", "s"] {
        let mut value = current.clone();
        value["entries"][1].as_object_mut().unwrap().remove(key);
        bad(2, &value);
    }
    for ptr in ["/entries/1/v/0/steps", "/entries/1/d/steps"] {
        for fault in 0..7 {
            let mut value = current.clone();
            let steps = value.pointer_mut(ptr).unwrap();
            match fault {
                0 => steps[0][0] = json!(0),
                1 => steps[1][0] = steps[0][0].clone(),
                2 => steps[0][1] = json!(2),
                3 => {
                    steps[0].as_array_mut().unwrap().pop();
                }
                4 => steps[0].as_array_mut().unwrap().push(json!(1)),
                5 => steps[0][0] = json!(100),
                _ => steps[0] = step(json!({"Transform":"Trim"})),
            }
            bad(2, &value);
        }
    }
}

#[test]
fn a_valid_two_mib_legacy_book_has_room_for_metadata_but_the_cap_still_applies() {
    let mut old = old_book();
    let mut spec = old["entries"][1]["versions"][0].clone();
    spec["conditions"]["tests"] = json!(vec![
        json!({"field":"Contains","not":false,"value":"x"});
        16
    ]);
    old["entries"][1]["versions"] = json!(vec![spec; 32]);
    old["revision"] = json!(100);
    let mut left = MAX_BYTES - serde_json::to_vec(&old).unwrap().len();
    for spec in old["entries"][1]["versions"].as_array_mut().unwrap() {
        for test in spec["conditions"]["tests"].as_array_mut().unwrap() {
            let n = left.min(4095);
            test["value"] = json!("x".repeat(n + 1));
            left -= n;
        }
    }
    assert_eq!(serde_json::to_vec(&old).unwrap().len(), MAX_BYTES);
    let mut db = database(1, &old);
    let before = load(&db).unwrap();
    plan::validate(&before, &Catalog::default()).unwrap();
    let mut after = before.clone();
    after.apply(before.revision, Change::Pause(true)).unwrap();
    assert!(after.encode().unwrap().len() < MAX_BYTES);
    let tx = db.transaction().unwrap();
    save(&tx, &before, &after).unwrap();
    tx.commit().unwrap();
    let mut restored = load(&db).unwrap();
    let large = restored.entries[1].versions[0].clone();
    assert_eq!(
        restored.apply(
            after.revision,
            Change::Draft {
                id: Some(2),
                spec: large
            }
        ),
        Err(LARGE)
    );
    assert!(restored == after);
}
