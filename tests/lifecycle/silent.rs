//! A permanently silent synthetic provider, deliberately confined to the
//! child test process. No real clipboard, account, windows or OS input.
use super::*;
use std::process::{Command, Stdio};
const CASE: &str = "silent::t08_permanent_read_allows_search_pause_and_normal_exit";
const CHILD: &str = "CLIPLOOM_T08_SILENT_FIXTURE";
const COMPLETE: &str =
    "T08_SILENT single_reader=1 history=1 stale=0 writes=0 sends=0 normal_exit=1";

fn exercise() {
    let mut r = Rig::ready();
    let active = r.app.epoch().lease();
    r.host.0.silent.store(true, SeqCst);
    let _gate = r.block_capture(false);
    // The test can continue to change the external item throughout the
    // blocked read. No new observer may race or replace the first reader.
    for seq in 4..=60 {
        *r.host.0.contents.lock().unwrap() = (seq, false);
        (r.signal)(NativeEvent::Changed);
    }
    r.app.query = "synthetic".into();
    r.app.apply_filter();
    r.until(|s| !s.searching() && s.matching().len() == 1);
    r.app.select(1);
    assert_eq!(r.app.output_text(), Some("  synthetic only  "));
    r.until(|s| s.recording == Recording::Paused && s.capture_issue == Some(Fault::ReadStalled));
    assert!(!active.valid());
    assert!(r.app.target_name().is_none() && r.app.direct_key.is_none());
    assert!(r.app.request_once().is_err());
    r.app.dismiss();
    r.app.open(r.host.invocation());
    r.app.query = "SYNTHETIC".into();
    r.app.apply_filter();
    r.until(|s| !s.searching());
    assert_eq!(r.app.matching(), [1]);
    let count = r.app.count();
    assert_eq!(count, 1);
    assert_eq!(r.app.stats(), (2, 0, 0));
    assert_eq!(r.host.0.reads.load(SeqCst), 2);
    assert_eq!(r.host.0.writes.load(SeqCst), 0);
    assert_eq!(r.host.0.sends.load(SeqCst), 0);
    (r.signal)(NativeEvent::Quit);
    r.until(|s| s.quit);
    drop(r);
    println!("{COMPLETE}");
}

#[test]
fn t08_permanent_read_allows_search_pause_and_normal_exit() {
    if std::env::var(CHILD).as_deref() == Ok(CASE) {
        exercise();
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CASE, "--nocapture", "--test-threads=1"])
        .env(CHILD, CASE)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + WAIT;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("test process did not exit with a permanently stalled provider");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains(COMPLETE));
}
