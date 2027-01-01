//! A real library owner under a synthetic application. Use long matching
//! prefixes so truncation, incorrect sharing and stale reads become observable.
use super::*;
use std::sync::LazyLock;

static NOTES: LazyLock<Vec<String>> = LazyLock::new(|| {
    (0..68)
        .map(|i| {
            format!(
                "{}\n{i:02} · {}",
                "资料🟢".repeat(140),
                if i == 0 || i == 34 || i == 67 {
                    "ＡＢＣ末尾"
                } else {
                    "普通"
                }
            )
        })
        .collect()
});

#[test]
fn t35_full_text_search_preserves_frozen_order_and_returns_only_selected_body() {
    let mut r = Rig::new();
    r.enable();
    for note in &*NOTES {
        r.publish(note);
    }
    r.app.open(Invocation::default());
    assert_eq!(r.app.count(), 68);
    assert!(
        r.app
            .matching()
            .iter()
            .all(|&id| r.app.row(id).unwrap().inline().is_none())
    );
    assert!(r.app.detail_loading() && !r.app.is_saving());
    let first = r.app.selected.ready().unwrap();
    assert!(r.app.submit(Intent::Copy, first).is_err());
    r.app.query = "普通".into();
    r.app.apply_filter();
    r.app.pump();
    r.app.query = "abc末尾".into();
    r.app.apply_filter();
    assert!(r.app.searching() && r.app.matching().is_empty());
    r.publish("abc末尾 later");
    r.until(|s| !s.searching() && s.new_items() == 1);
    assert_eq!(r.app.matching(), &[68, 35, 1]);
    assert!(r.app.selected.entry().is_none());
    r.app.select(1);
    r.app.select(35);
    let old = r.app.selected.ready().unwrap();
    assert!(r.app.selected_row().is_none() && r.app.detail_loading());
    r.until(|s| !s.detail_loading());
    assert_eq!(r.app.output_text(), Some(NOTES[34].as_str()));
    assert_eq!(r.app.submit(Intent::Copy, old), Err(Fault::Expired));
    let selected = Arc::downgrade(r.app.selected_row().unwrap().inline().unwrap());
    assert!(r.app.row(35).unwrap().inline().is_none());
    r.app.select(68);
    assert!(selected.upgrade().is_none());
    r.app.delete_entry(68);
    r.until(|s| !s.is_saving());
    assert!(r.app.row(68).is_none() && r.app.selected_row().is_none());
    assert_eq!(r.app.stats(), (69, 0, 0));
}

#[test]
fn t35_search_field_checks_the_original_generation_and_reads_up_to_256_characters() {
    let mut r = Rig::new();
    r.enable();
    r.publish(&NOTES[0]);
    r.app.open(Invocation::default());
    r.app.query = "missing".into();
    r.app.apply_filter();
    r.until(|s| !s.searching());
    let t = r.app.request_field_paste().unwrap();
    let start = Instant::now();
    let text = loop {
        r.app.pump();
        if let Some(text) = r.app.take_field_paste(t) {
            break text;
        }
        assert!(r.app.field_pending(t) && start.elapsed() < Duration::from_secs(4));
        thread::park_timeout(Duration::from_millis(5));
    };
    assert_eq!(text, NOTES[0].chars().take(256).collect::<String>());
    assert!(text.len() > 512);
    assert!(r.app.row(1).unwrap().inline().is_none());
    let t = r.app.request_field_paste().unwrap();
    r.change("different clipboard");
    r.until(|s| s.count() == 2);
    assert!(r.app.take_field_paste(t).is_none());
    assert_eq!(r.app.stats(), (2, 0, 0));
}

#[test]
fn t35_mask_change_does_not_miss_a_match_beyond_the_visible_excerpt() {
    let mut r = Rig::new();
    let masked = |word: &str| Policy {
        mask: Some(word.to_owned()),
        ..Policy::default()
    };
    r.app.set_policy(masked("kept"));
    r.enable();
    r.publish(&NOTES[34]);
    r.app.set_recording(Recording::Paused);
    r.settle();
    r.app.show_settings();
    assert!(r.app.row(1).unwrap().inline().is_none());
    r.app.set_policy(masked("末尾"));
    r.until(|s| !s.checking_mask());
    assert!(r.app.policy == masked("kept"));
    r.app.set_policy(masked("different"));
    r.until(|s| !s.checking_mask() && !s.is_saving());
    assert!(r.app.policy == masked("different"));
    assert_eq!(r.app.recording, Recording::Paused);
    assert_eq!(r.app.count(), 1);
    assert_eq!(r.app.stats(), (1, 0, 0));
}
