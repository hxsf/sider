//! Count columns actually materialized by the SQL owner, not time on a busy host.
use super::*;
use crate::storage::Reply;
use std::sync::mpsc::{Receiver, Sender};

fn store(s: &mut Session<Device>, suffix: &str, source: &str) {
    let generation = s.count() as u64 + 2;
    s.observed_copy(
        generation,
        Snapshot {
            data: Payload::plain(format!("{} {suffix}", "x".repeat(600))),
            origin: Origin::Inferred(source.into()),
            protected: false,
            complete: false,
        },
    );
    until(s, |s| !s.is_saving());
    assert_eq!(s.count() as u64, generation - 1);
}

struct Replies(Receiver<Reply>, Sender<Reply>);

impl Replies {
    fn watch(s: &mut Session<Device>) -> Self {
        s.open(Invocation::default());
        until(s, |s| s.selected_row().is_some());
        let (rx, tx) = s.local.worker.as_mut().unwrap().intercept_replies();
        Self(rx, tx)
    }

    fn next(&self) -> (Reply, usize) {
        let reply = self.0.recv_timeout(Duration::from_secs(5)).unwrap();
        let Ok(Response::Read(Ok(ReadResult::Found { reads, .. }))) = &reply.result else {
            panic!("expected a real search slice");
        };
        let [plain, html, image] = *reads;
        assert_eq!((html, image), (0, 0));
        (reply, plain)
    }

    fn complete(&self, s: &mut Session<Device>) -> usize {
        let mut reads = 0;
        s.pump();
        while s.searching() {
            let (reply, count) = self.next();
            reads += count;
            self.1.send(reply).unwrap();
            s.pump();
        }
        assert!(s.selected.entry().is_none());
        reads
    }

    fn search(&self, s: &mut Session<Device>, text: &str, expected: &[u64]) -> usize {
        change(s, text);
        let reads = self.complete(s);
        assert!(s.results_ready());
        assert_eq!(s.matching(), expected);
        reads
    }
}

fn change(s: &mut Session<Device>, text: &str) {
    s.query = text.into();
    s.apply_filter();
    assert!(s.searching() && s.matching().is_empty() && s.selected.entry().is_none());
}

#[test]
fn t10_t35_refine_by_event_preserves_source_and_full_text_hits() {
    let mut s = started(true);
    store(&mut s, "shared", "com.apple.Terminal");
    store(&mut s, "shared", "Mail");
    store(&mut s, "终端备忘", "Mail");
    store(&mut s, "other", "Mail");
    let page = Replies::watch(&mut s);
    assert_eq!(page.search(&mut s, "终", &[43, 41]), 3);
    assert_eq!(s.match_hint(41), Some("来源匹配"));
    assert_eq!(s.match_hint(42), None);
    assert_eq!(s.match_hint(43), Some("全文匹配"));
    assert!(s.row(43).unwrap().inline().is_none());
    assert!(page.0.try_recv().is_err());
    assert_eq!(page.search(&mut s, "终端", &[43, 41]), 1);
    // The application matched the shorter query. It still needs a body check now.
    assert_eq!(page.search(&mut s, "终端备", &[43]), 2);
    assert_eq!(page.search(&mut s, "终端备忘", &[43]), 1);
    assert_eq!(page.search(&mut s, "终端备忘录", &[]), 1);
    assert_eq!(page.search(&mut s, "终端备忘录二", &[]), 0);
    assert_eq!(page.search(&mut s, "shared", &[42, 41]), 3);
    assert_eq!(page.search(&mut s, "com.apple.Terminal", &[41]), 3);
    assert_eq!(s.match_hint(41), Some("来源匹配"));
    assert_eq!(s.stats(), (0, 0, 0));
}

#[test]
fn t10_match_hints_belong_to_the_current_result_and_event_on_both_search_paths() {
    for persistent in [false, true] {
        let mut s = started(persistent);
        store(&mut s, "终端", "com.apple.Terminal");
        store(&mut s, "终端", "Mail");
        store(&mut s, "终端", "Mail");
        s.open(Invocation::default());
        assert!(s.match_hint(41).is_none());
        change(&mut s, "终端");
        assert!(s.match_hint(43).is_none());
        until(&mut s, |s| s.results_ready());
        assert_eq!(s.match_hint(41), Some("来源匹配"));
        assert_eq!(s.match_hint(43), Some("全文匹配"));
        assert_eq!(s.match_hint(42), (!persistent).then_some("全文匹配"));
        // A field can have been edited before the UI submits the next query.
        // Never explain the stale match using the new text.
        s.query = "正文中不存在".into();
        assert_eq!(s.match_hint(43), None);
        s.query = "终端".into();
        s.open_archive();
        assert!(s.in_archive() && s.match_hint(41) == Some("来源匹配"));
        s.query = "Mail".into();
        assert_eq!(s.match_hint(43), None);
        s.query = "终端".into();
        s.close_archive();
        assert_eq!(s.match_hint(43), Some("全文匹配"));
        change(&mut s, "Ｍａｉｌ");
        assert_eq!(s.match_hint(43), None);
        until(&mut s, |s| s.results_ready());
        assert_eq!(s.match_hint(41), None);
        assert_eq!(s.match_hint(43), Some("来源匹配"));
        s.delete_entry(43);
        assert!(s.row(43).is_none() && s.match_hint(43).is_none());
        until(&mut s, |s| s.results_ready() && !s.is_saving());
        assert_eq!(s.match_hint(42), Some("来源匹配"));
        change(&mut s, "ＸＸ");
        until(&mut s, |s| s.results_ready());
        assert!(s.matching().contains(&42) && s.match_hint(42).is_none());
        change(&mut s, "终端");
        until(&mut s, |s| s.results_ready());
        assert_eq!(s.match_hint(42), Some("全文匹配"));
        s.epoch().revoke();
        assert_eq!(s.match_hint(42), None);
        s.dismiss();
        s.open(Invocation::default());
        assert!(s.query.is_empty() && s.match_hint(41).is_none());
        assert_eq!(s.stats(), (0, 0, 0));
    }
}

fn pages() -> (Session<Device>, Replies) {
    let mut s = started(true);
    for i in 0..68 {
        let suffix = match i {
            0 => "q8z",
            34 | 67 => "q8",
            _ => "其他",
        };
        store(&mut s, &format!("{i}:{suffix}"), "Mail");
    }
    let page = Replies::watch(&mut s);
    (s, page)
}

#[test]
fn t10_t35_refine_only_acknowledged_slices_even_with_a_late_reply() {
    let (mut s, page) = pages();
    change(&mut s, "q");
    s.pump();
    let (first, n) = page.next();
    assert_eq!(n, 32);
    page.1.send(first).unwrap();
    s.pump();
    assert!(s.searching() && s.matching().is_empty());
    assert_eq!(s.match_hint(108), None);
    let (late, n) = page.next();
    assert_eq!(n, 32);
    change(&mut s, "Ｑ8");
    page.1.send(late).unwrap();
    // The first slice excluded 31 events. The second was superseded.
    let reads = page.complete(&mut s);
    assert_eq!(s.matching(), [108, 75, 41]);
    assert_eq!(reads, 37);
    assert_eq!(page.search(&mut s, "q8z", &[41]), 3);
    assert_eq!(page.search(&mut s, "q8", &[108, 75, 41]), 68);
}

#[test]
fn t10_t35_refine_compares_normalized_needles_and_resets_on_failure() {
    let mut s = started(true);
    for suffix in ["écho", "ガラス", "Straße", "无关"] {
        store(&mut s, suffix, "Mail");
    }
    let page = Replies::watch(&mut s);
    assert_eq!(page.search(&mut s, "e", &[43]), 4);
    assert_eq!(page.search(&mut s, "e\u{301}", &[41]), 4);
    assert_eq!(page.search(&mut s, "Éc", &[41]), 1);
    assert_eq!(page.search(&mut s, "ｶ", &[]), 4);
    assert_eq!(page.search(&mut s, "ｶﾞ", &[42]), 4);
    assert_eq!(page.search(&mut s, "ＳＴＲＡＳＳ", &[43]), 4);
    change(&mut s, "strasse");
    let failed_request = s.filter.unwrap();
    s.pump();
    let (mut failed, reads) = page.next();
    assert_eq!(reads, 1);
    failed.result = Ok(Response::Read(Err(Fault::Unavailable)));
    page.1.send(failed).unwrap();
    s.pump();
    assert!(!s.searching() && s.matching().is_empty());
    assert_eq!(s.failed_search, Some(failed_request));
    assert!(!s.results_ready() && s.query == "strasse");
    assert_eq!(s.match_hint(43), None);
    assert_eq!(s.message, Some("在搜索框按回车可重试"));
    assert_eq!(page.search(&mut s, "strasse", &[43]), 4);
}

#[test]
fn t10_t35_refine_respects_refresh_scope_and_cancelled_or_revoked_work() {
    let mut s = started(true);
    for suffix in ["q8z", "two", "three"] {
        store(&mut s, suffix, "Mail");
    }
    let page = Replies::watch(&mut s);
    assert_eq!(page.search(&mut s, "q", &[41]), 3);
    change(&mut s, "q8");
    s.pump();
    let (late, reads) = page.next();
    assert_eq!(reads, 1);
    s.open_archive();
    assert!(s.in_archive());
    page.1.send(late).unwrap();
    assert_eq!(page.complete(&mut s), 3);
    assert_eq!(s.matching(), [41]);
    assert_eq!(page.search(&mut s, "q8z", &[41]), 1);
    s.close_archive();
    assert_eq!(page.search(&mut s, "q8z", &[41]), 3);
    s.refresh();
    assert_eq!(page.complete(&mut s), 3);
    // Explicit clearing while waiting must retire both old rows and old misses.
    change(&mut s, "q8zz");
    s.pump();
    let (late, reads) = page.next();
    assert_eq!(reads, 1);
    s.query.clear();
    s.apply_filter();
    page.1.send(late).unwrap();
    s.pump();
    assert_eq!(s.matching(), [43, 42, 41]);
    assert_eq!(page.search(&mut s, "q8zz", &[]), 3);
    // Even an all-miss shortcut must run under the live lease.
    change(&mut s, "q8zzz");
    s.epoch().revoke();
    s.pump();
    assert!(!s.searching());
    assert_eq!(page.search(&mut s, "q8zzz", &[]), 3);
    s.epoch().revoke();
    assert_eq!(page.search(&mut s, "q8zzzz", &[]), 3);
    // A caller outside the normal 256-character editor cannot use empty
    // candidates to bypass the ordinary read request limit.
    change(&mut s, &format!("q8zzzz{}", "x".repeat(FORMAT_LIMIT)));
    s.pump();
    assert!(!s.searching() && s.failed_search.is_some());
    assert_eq!(s.message, Some("在搜索框按回车可重试"));
    assert_eq!(s.workers.budget.levels(), (0, 0, 0));
}

#[test]
fn t10_t35_refine_never_excludes_new_or_newly_visible_events() {
    let mut s = started(true);
    for suffix in ["q8a", "q8b", "unrelated", "other"] {
        store(&mut s, suffix, "Mail");
    }
    s.open(Invocation::default());
    until(&mut s, |s| s.selected_row().is_some());
    s.set_entry_group(41, Some("项目".into()));
    until(&mut s, |s| !s.is_saving());
    s.dismiss();
    let page = Replies::watch(&mut s);
    assert_eq!(page.search(&mut s, "q", &[42, 41]), 4);
    s.filter_group(Some("项目".into()));
    assert_eq!(page.complete(&mut s), 1);
    assert_eq!(s.matching(), [41]);
    s.filter_group(None);
    assert_eq!(page.complete(&mut s), 4);
    assert_eq!(s.matching(), [42, 41]);
    s.observed_copy(
        6,
        Snapshot {
            data: Payload::plain(format!("{}q8c", "y".repeat(600))),
            origin: Origin::Inferred("Mail".into()),
            protected: false,
            complete: false,
        },
    );
    let added = page.0.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(added.result, Ok(Response::Committed(..))));
    page.1.send(added).unwrap();
    until(&mut s, |s| s.new_items() == 1 && !s.is_saving());
    assert_eq!(page.search(&mut s, "q8", &[42, 41]), 2);
    s.refresh();
    assert_eq!(page.complete(&mut s), 5);
    assert_eq!(s.matching(), [45, 42, 41]);
    s.dismiss();
    s.open(Invocation::default());
    let detail = page.0.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(
        detail.result,
        Ok(Response::Read(Ok(ReadResult::Detail(_))))
    ));
    page.1.send(detail).unwrap();
    until(&mut s, |s| s.selected_row().is_some());
    assert_eq!(page.search(&mut s, "q8c", &[45]), 5);
}
