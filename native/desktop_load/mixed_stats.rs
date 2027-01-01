//! Offsets are microseconds since the synthetic read began. Image and SQL
//! times are first observed receipts, not internal decoder/CPU spans.
pub(crate) const SAMPLES: usize = 20;
pub(crate) const SLOW_MS: u64 = 900;

#[derive(Default)]
pub(crate) struct Row {
    pub mark: u128,
    pub marked: u128,
    pub image: u128,
    pub star: u128,
    pub commit: u128,
    pub found: u128,
    pub cancel: u128,
    pub cleared: u128,
    pub read: u128,
    pub disk: Vec<(u128, u128)>,
}

impl Row {
    fn window(&self, stage: usize) -> (u128, u128) {
        [
            (self.mark, self.marked),
            (self.commit, self.found),
            (self.cancel, self.cleared),
        ][stage]
    }

    // A preceding sync can cover Escape even if the new pulse starts later.
    fn writing(&self, stage: usize) -> bool {
        let (a, b) = self.window(stage);
        self.disk
            .iter()
            .any(|&(start, stop)| start.max(a) < stop.min(b))
    }

    // Require real completions inside the marked phase and a reader still
    // busy through the empty result frame. Do not assert CPU simultaneity.
    fn covered(&self) -> bool {
        self.read >= u128::from(SLOW_MS) * 1000
            && self.read >= self.cleared
            && self.disk[0].0 >= self.mark
            && self.disk[0].0 < self.disk[0].1
            && self.disk[0].1 <= self.commit
            && self.mark < self.image
            && self.image <= self.commit
            && self.mark < self.star
            && self.star <= self.commit
    }

    pub(crate) fn log(&self, i: usize) {
        assert!(
            self.mark < self.marked
                && self.marked <= self.commit
                && self.commit < self.found
                && self.found <= self.cancel
                && self.cancel < self.cleared
        );
        println!(
            "T24_ROW index={i} mark={} marked={} image_ready={} star_ready={} commit={} found={} cancel={} cleared={} read_end={} disk0={}-{} disk1={}-{} disk2={}-{} overlap={}",
            self.mark,
            self.marked,
            self.image,
            self.star,
            self.commit,
            self.found,
            self.cancel,
            self.cleared,
            self.read,
            self.disk[0].0,
            self.disk[0].1,
            self.disk[1].0,
            self.disk[1].1,
            self.disk[2].0,
            self.disk[2].1,
            u8::from(self.covered())
        );
    }
}

fn p95(sorted: &[u128]) -> u128 {
    sorted[(sorted.len() * 95).div_ceil(100) - 1]
}

pub(crate) fn report(rows: &[Row], frames: usize, missed: usize) -> bool {
    let n = rows.len();
    assert_eq!(n, SAMPLES);
    let mut goal = true;
    let mut measured = true;
    for (stage, name) in ["preedit", "search", "cancel"].into_iter().enumerate() {
        let mut times: Vec<_> = rows
            .iter()
            .map(|r| {
                let (a, b) = r.window(stage);
                b - a
            })
            .collect();
        times.sort_unstable();
        let p95 = p95(&times);
        let writes = rows.iter().filter(|r| r.writing(stage)).count();
        println!(
            "T24_TIME phase={name} n={n} median_us={} p95_us={p95} max_us={} target_us=100000 disk_overlap={writes}",
            (times[(n - 1) / 2] + times[n / 2]) / 2,
            times[n - 1]
        );
        goal &= p95 <= 100000;
        measured &= writes > 0;
    }
    let overlap = rows.iter().filter(|r| r.covered()).count();
    let pending = rows
        .iter()
        .filter(|r| r.disk[0].0 < r.image.min(r.star))
        .count();
    println!(
        "T24_DONE attempts={SAMPLES} completed={n} overlap={overlap} sync_before_both_receipts={pending} disk_syncs={} frames={frames} missed={missed} within_target={} board_writes=0 sends=0",
        n * 3,
        u8::from(goal)
    );
    overlap == n && pending > 0 && measured
}

#[test]
fn late_io_and_slow_feedback_are_not_removed_from_the_sample() {
    let mut row = Row {
        mark: 5,
        marked: 10,
        image: 15,
        star: 35,
        commit: 40,
        found: 45,
        cancel: 50,
        cleared: 55,
        read: 901000,
        disk: vec![(10, 20), (41, 56), (60, 80)],
    };
    assert!(row.covered() && !row.writing(0) && row.writing(1) && row.writing(2));
    row.cleared = row.read + 1;
    assert!(!row.covered());
    row.cleared = 55;
    row.disk[0].1 = row.commit + 1;
    assert!(!row.covered());
    let mut input = [1; SAMPLES];
    input[18] = 100_001;
    input[19] = 200_000;
    assert_eq!(p95(&input), 100_001);
}

#[test]
fn writes_between_presentations_do_not_prove_feedback_under_load() {
    let mut rows: Vec<_> = (0..SAMPLES)
        .map(|_| Row {
            mark: 5,
            marked: 10,
            image: 15,
            star: 35,
            commit: 40,
            found: 45,
            cancel: 50,
            cleared: 55,
            read: 901000,
            disk: vec![(11, 14), (46, 49), (60, 80)],
        })
        .collect();
    assert!(rows.iter().all(Row::covered));
    assert!(!report(&rows, 80, 0));
    rows[0].disk[0] = (7, 14);
    rows[1].disk[1] = (43, 50);
    assert!(!report(&rows, 80, 0));
    rows[1].disk[1] = (43, 51);
    assert!(report(&rows, 80, 0));
}
