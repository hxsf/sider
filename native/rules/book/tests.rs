use super::*;
use crate::rules::{Hook, Route, Step};
use crate::transform::Action;

fn spec(name: &str, hook: Hook, op: Op) -> Spec {
    Spec {
        save: Default::default(),
        name: name.into(),
        hook,
        conditions: Default::default(),
        steps: vec![Step {
            route: Route::Both,
            ..Step::new(op)
        }],
        stop: false,
    }
}

fn sample(name: &str) -> Spec {
    spec(name, Hook::Flow, Op::Template(Pin { id: 0, revision: 1 }))
}

fn apply(book: &mut Book, change: Change) {
    let generation = book.revision;
    book.apply(generation, change).unwrap();
    assert_eq!(book.revision, generation + 1);
}

fn add(book: &mut Book, spec: Spec) -> u64 {
    apply(book, Change::Draft { id: None, spec });
    book.entries.last().unwrap().id
}

fn reject(book: &mut Book, change: Change) {
    let before = book.clone();
    assert!(book.apply(book.revision, change).is_err());
    assert!(*book == before);
}

fn commit(db: &mut Connection, before: &Book, after: &Book) {
    let tx = db.transaction().unwrap();
    save(&tx, before, after).unwrap();
    tx.commit().unwrap();
    assert!(load(db).unwrap() == *after);
}

fn merge_pair() -> (Book, Pin, u64) {
    let mut book = Book::default();
    let flow = add(
        &mut book,
        spec("共享", Hook::Flow, Op::Transform(Action::Trim)),
    );
    apply(&mut book, Change::Publish(flow));
    let mut a = spec(
        "原规则",
        Hook::Paste,
        Op::Workflow(Pin {
            id: flow,
            revision: 1,
        }),
    );
    a.stop = true;
    a.conditions = Spec::default().conditions;
    let id = add(&mut book, a);
    apply(&mut book, Change::Publish(id));
    let mut b = spec(
        "后续步骤",
        Hook::Paste,
        Op::Template(Pin { id: 0, revision: 1 }),
    );
    b.conditions = Spec::default().conditions;
    let draft = add(&mut book, b);
    (book, Pin { id, revision: 1 }, draft)
}

#[test]
fn usage_counts_each_rule_once_and_follows_its_pinned_flow_not_the_current_flow() {
    let old = Pin {
        id: 37,
        revision: 1,
    };
    let new = Pin { revision: 2, ..old };
    let mut book = Book::default();
    let flow = add(&mut book, spec("引用", Hook::Flow, Op::Template(old)));
    apply(&mut book, Change::Publish(flow));
    let mut rule = spec(
        "使用",
        Hook::Paste,
        Op::Workflow(Pin {
            id: flow,
            revision: 1,
        }),
    );
    rule.steps.push(rule.steps[0]);
    let id = add(&mut book, rule);
    apply(&mut book, Change::Publish(id));
    apply(
        &mut book,
        Change::Draft {
            id: Some(flow),
            spec: spec("引用", Hook::Flow, Op::Template(new)),
        },
    );
    apply(&mut book, Change::Publish(flow));
    assert_eq!(book.template_references(old), (1, 0));
    assert_eq!(book.template_references(new), (0, 1));
    apply(
        &mut book,
        Change::Draft {
            id: Some(id),
            spec: spec("使用", Hook::Paste, Op::Template(new)),
        },
    );
    assert_eq!(book.template_references(new), (0, 1));
    apply(&mut book, Change::Publish(id));
    assert_eq!(book.template_references(new), (1, 0));
    apply(&mut book, Change::Activate(Pin { id, revision: 1 }));
    assert_eq!(book.template_references(new), (0, 1));
}

#[test]
fn merge_keeps_the_order_pins_old_version_and_unpublished_draft_across_storage() {
    let (mut book, parent, draft) = merge_pair();
    let before = book.clone();
    let mut db = Connection::open_in_memory().unwrap();
    commit(&mut db, &Book::default(), &before);
    let proposed = book.merge_candidate(parent, draft).unwrap();
    assert!(book == before);
    apply(&mut book, Change::Merge { parent, draft });
    let a = &book.entries[1];
    assert!(a.enabled && a.id == parent.id && a.active == Some(2));
    assert!(book.pinned(parent) == before.pinned(parent) && a.published() == Some(&proposed));
    assert!(proposed.stop && proposed.name == "原规则" && proposed.steps.len() == 2);
    assert_eq!(proposed.steps[0], before.pinned(parent).unwrap().steps[0]);
    assert_eq!(
        proposed.steps[1],
        Step {
            id: 2,
            ..before.entries[2].draft.as_ref().unwrap().steps[0]
        }
    );
    assert!(book.entries[0] == before.entries[0] && book.entries[2] == before.entries[2]);
    commit(&mut db, &before, &book);
    let mut restored = load(&db).unwrap();
    reject(&mut restored, Change::Merge { parent, draft });
    reject(
        &mut restored,
        Change::Merge {
            parent: Pin {
                revision: 2,
                ..parent
            },
            draft,
        },
    );
    apply(&mut restored, Change::Activate(parent));
    assert!(restored.entries[1].published() == before.pinned(parent));
}

#[test]
fn merge_refuses_unreviewable_parents_different_scopes_and_duplicate_effective_steps() {
    let (book, parent, draft) = merge_pair();
    let change = Change::Merge { parent, draft };
    for other in [
        Change::Enable(parent.id, false),
        Change::Move(draft, -1),
        Change::Publish(draft),
        Change::Draft {
            id: Some(parent.id),
            spec: book.pinned(parent).unwrap().clone(),
        },
    ] {
        let mut changed = book.clone();
        apply(&mut changed, other);
        reject(&mut changed, change.clone());
    }
    // A paste uses one lane. A disabled trailing step and a different
    // route cannot disguise a repetition of the pinned workflow's tail.
    let mut duplicate = spec("重复", Hook::Paste, Op::Transform(Action::Trim));
    duplicate.conditions = Spec::default().conditions;
    duplicate.steps[0].route = Route::History;
    duplicate.steps.push(Step {
        enabled: false,
        ..Step::new(Op::Transform(Action::Upper))
    });
    let mut different = book.record(draft).unwrap().draft.clone().unwrap();
    different.conditions.tests[0].not = true;
    let mut empty = book.record(draft).unwrap().draft.clone().unwrap();
    empty.steps[0].enabled = false;
    let paste = |op| Spec {
        conditions: Spec::default().conditions,
        ..spec("追加", Hook::Paste, op)
    };
    for invalid in [
        duplicate,
        different,
        empty,
        sample("非粘贴"),
        paste(Op::Workflow(parent)),
        paste(Op::Transform(Action::Markdown)),
    ] {
        let mut changed = book.clone();
        apply(
            &mut changed,
            Change::Draft {
                id: Some(draft),
                spec: invalid,
            },
        );
        reject(&mut changed, change.clone());
    }
    let mut unrestricted = book.clone();
    unrestricted.entries[1].versions[0].conditions = Default::default();
    unrestricted.entries[2].draft.as_mut().unwrap().conditions = Default::default();
    reject(&mut unrestricted, change);
}

#[test]
fn a_merge_proposal_is_not_proof_that_a_custom_template_version_exists() {
    use crate::template::catalog::{Catalog, Change as TemplateChange};
    let (mut book, parent, draft) = merge_pair();
    let mut templates = Catalog::default();
    templates
        .apply(TemplateChange::Create {
            name: "自建模板".into(),
            body: "{{标题}}：{{内容}}".into(),
        })
        .unwrap();
    let pin = Pin {
        id: templates.current()[0].id,
        revision: 1,
    };
    let mut b = book.record(draft).unwrap().draft.clone().unwrap();
    b.steps[0].op = Op::Template(pin);
    apply(
        &mut book,
        Change::Draft {
            id: Some(draft),
            spec: b,
        },
    );
    apply(&mut book, Change::Merge { parent, draft });
    let merged = book.record(parent.id).unwrap().published().unwrap();
    assert_eq!(merged.steps[1].op, Op::Template(pin));
    assert!(plan::validate(&book, &templates).is_ok());
    assert!(plan::validate(&book, &Catalog::default()).is_err());
    assert!(plan::expand(merged, &book, &Catalog::default()).is_err());
}

#[test]
fn restoring_an_old_version_keeps_the_draft_and_retires_old_confirmations() {
    let numbered = |name: &str, id| {
        let mut s = sample(name);
        s.steps[0].id = id;
        s
    };
    let mut book = Book::default();
    let id = add(&mut book, sample("初版"));
    let first = Pin { id, revision: 1 };
    assert!(book.record(id).unwrap().published().is_none());
    reject(&mut book, Change::Enable(id, true));
    reject(&mut book, Change::Activate(first));
    apply(&mut book, Change::Publish(id));
    let old = book.revision;
    reject(&mut book, Change::Publish(id));
    assert!(book.record(id).unwrap().enabled);
    apply(
        &mut book,
        Change::Draft {
            id: Some(id),
            spec: sample("改版"),
        },
    );
    assert!(book.record(id).unwrap().published() == Some(&numbered("初版", 1)));
    apply(&mut book, Change::Publish(id));
    assert!(book.record(id).unwrap().draft.is_none());
    assert!(book.pinned(first) == Some(&numbered("初版", 1)));
    apply(
        &mut book,
        Change::Draft {
            id: Some(id),
            spec: sample("未发布"),
        },
    );
    apply(&mut book, Change::Enable(id, false));
    apply(&mut book, Change::Pause(true));
    apply(&mut book, Change::Activate(first));
    let r = book.record(id).unwrap();
    assert!(book.paused && !r.enabled);
    assert!(r.published() == Some(&numbered("初版", 1)));
    assert!(r.draft == Some(numbered("未发布", 3)));
    assert!(book.pinned(Pin { id, revision: 2 }) == Some(&numbered("改版", 2)));
    for revision in [0, 3, u64::MAX] {
        let pin = Pin { id, revision };
        assert!(book.pinned(pin).is_none());
        reject(&mut book, Change::Activate(pin));
    }
    let saved = book.clone();
    assert!(book.apply(old, Change::Delete(id)).is_err());
    assert!(book == saved);
}

#[test]
fn drafts_disabled_steps_and_inactive_versions_still_pin_dependencies() {
    let mut book = Book::default();
    let flow = add(&mut book, sample("共享"));
    apply(&mut book, Change::Publish(flow));
    let mut reference = spec(
        "调用",
        Hook::Paste,
        Op::Workflow(Pin {
            id: flow,
            revision: 1,
        }),
    );
    reference.steps[0].enabled = false;
    reference.steps.push(Step {
        enabled: false,
        route: Route::Both,
        ..Step::new(Op::Template(Pin {
            id: 24,
            revision: 3,
        }))
    });
    let caller = add(&mut book, reference);
    assert!(book.uses_template(0) && book.uses_template(24));
    reject(&mut book, Change::Delete(flow));
    apply(&mut book, Change::Publish(caller));
    let mut remove = sample("没有引用");
    remove.hook = Hook::Paste;
    apply(
        &mut book,
        Change::Draft {
            id: Some(caller),
            spec: remove,
        },
    );
    apply(&mut book, Change::Publish(caller));
    apply(&mut book, Change::Enable(caller, false));
    assert!(book.uses_template(24));
    reject(&mut book, Change::Delete(flow));
    apply(&mut book, Change::Delete(caller));
    assert!(!book.uses_template(24));
    apply(&mut book, Change::Delete(flow));
    assert!(!book.uses_template(0));
}

#[test]
fn moving_preserves_order_and_rejects_out_of_range_destinations_atomically() {
    let mut book = Book::default();
    let first = add(&mut book, sample("一"));
    let second = add(&mut book, sample("二"));
    let third = add(&mut book, sample("三"));
    apply(&mut book, Change::Move(first, 2));
    assert_eq!(
        book.entries.iter().map(|r| r.id).collect::<Vec<_>>(),
        [second, third, first]
    );
    apply(&mut book, Change::Move(third, -1));
    assert_eq!(
        book.entries.iter().map(|r| r.id).collect::<Vec<_>>(),
        [third, second, first]
    );
    for offset in [isize::MIN, -1, 0, 3, isize::MAX] {
        reject(&mut book, Change::Move(third, offset));
    }
    reject(&mut book, Change::Move(0, 1));
    reject(
        &mut book,
        Change::Draft {
            id: Some(99),
            spec: sample("未知"),
        },
    );
}

#[test]
fn count_encoded_size_and_counter_limits_never_consume_a_draft_or_an_id() {
    let mut book = Book::default();
    for _ in 0..MAX_ENTRIES {
        add(&mut book, sample("草稿"));
    }
    reject(
        &mut book,
        Change::Draft {
            id: None,
            spec: sample("过量"),
        },
    );
    let id = book.entries[0].id;
    let large = sample(&"\"".repeat(MAX_BYTES / 2));
    reject(
        &mut book,
        Change::Draft {
            id: Some(id),
            spec: large,
        },
    );
    let mut book = Book::default();
    let id = add(&mut book, sample("首版"));
    for version in 1..=MAX_VERSIONS {
        apply(&mut book, Change::Publish(id));
        apply(
            &mut book,
            Change::Draft {
                id: Some(id),
                spec: sample(&format!("第 {version} 次修改")),
            },
        );
    }
    reject(&mut book, Change::Publish(id));
    book.revision = u64::MAX;
    reject(&mut book, Change::Pause(true));
}

#[test]
fn legacy_store_stays_unchanged_until_commit_and_deleted_ids_never_reappear() {
    let mut db = Connection::open_in_memory().unwrap();
    db.execute_batch("PRAGMA user_version=1; CREATE TABLE profile(serial INTEGER); INSERT INTO profile VALUES(52);").unwrap();
    let empty = load(&db).unwrap();
    assert!(empty == Book::default());
    commit(&mut db, &empty, &empty);
    let mut saved = empty.clone();
    let id = add(&mut saved, sample("持久版本"));
    apply(&mut saved, Change::Publish(id));
    apply(&mut saved, Change::Pause(true));
    let tx = db.transaction().unwrap();
    save(&tx, &empty, &saved).unwrap();
    assert!(load(&tx).unwrap() == saved);
    tx.rollback().unwrap();
    assert!(load(&db).unwrap() == empty);
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type='table'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    commit(&mut db, &empty, &saved);
    let mut removed = saved.clone();
    apply(&mut removed, Change::Delete(id));
    commit(&mut db, &saved, &removed);
    let mut restored = load(&db).unwrap();
    let fresh = add(&mut restored, sample("另一份草稿"));
    assert!(fresh > id && restored.paused);
    commit(&mut db, &removed, &restored);
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row("SELECT serial FROM profile", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        52
    );
}

#[test]
fn stale_writes_mutated_history_and_sql_failure_cannot_replace_a_published_book() {
    let mut db = Connection::open_in_memory().unwrap();
    let empty = Book::default();
    let mut before = empty.clone();
    let id = add(&mut before, sample("稳定"));
    apply(&mut before, Change::Publish(id));
    commit(&mut db, &empty, &before);
    let mut next = before.clone();
    apply(&mut next, Change::Pause(true));
    let tx = db.transaction().unwrap();
    assert!(save(&tx, &empty, &next).is_err());
    let mut mutated = next.clone();
    mutated.entries[0].versions[0].name = "改写旧版".into();
    assert!(save(&tx, &before, &mutated).is_err());
    tx.execute_batch("CREATE TRIGGER stop_write AFTER UPDATE ON rule_book BEGIN SELECT RAISE(FAIL, 'injected'); END;").unwrap();
    assert!(save(&tx, &before, &next).is_err());
    tx.commit().unwrap();
    assert!(load(&db).unwrap() == before);
}

#[test]
fn incompatible_or_damaged_books_are_never_interpreted_as_an_empty_library() {
    let mut db = Connection::open_in_memory().unwrap();
    let mut before = Book::default();
    let id = add(&mut before, sample("定义"));
    apply(&mut before, Change::Publish(id));
    commit(&mut db, &Book::default(), &before);
    db.execute("UPDATE rule_book SET format=3", []).unwrap();
    assert!(matches!(load(&db), Err(Error::Version)));
    db.execute("UPDATE rule_book SET format=1, body=x'FF'", [])
        .unwrap();
    assert!(matches!(load(&db), Err(Error::Invalid)));
    let mut corrupt = before.clone();
    corrupt.entries[0].active = Some(9);
    db.execute(
        "UPDATE rule_book SET format=2, body=?1",
        [serde_json::to_vec(&corrupt).unwrap()],
    )
    .unwrap();
    assert!(matches!(load(&db), Err(Error::Invalid)));
    db.execute("DELETE FROM rule_book", []).unwrap();
    assert!(matches!(load(&db), Err(Error::Invalid)));
}
