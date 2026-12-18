// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The established rule's behaviour through `compare_rows` on synthetic
//! runs (design/009, "Testing plan": A/A sets established in at most 5%,
//! a 5% shift in at least 90% at 16 runs a side; D-45's drift guard).
//! Every host.
//!
//! The data comes from the crate's own generator, `stats::SplitMix64`,
//! with the seed each test states. Each row has one sample per run, so a
//! run's median is that sample. "3% run-to-run spread" is taken as each
//! run's value drawn uniformly within ±3% of the row's center (a relative
//! standard deviation of 1.7%, about what D-44 reports for back-to-back
//! stage rows, whose intervals span about 1.03 at 16 runs a side). With a
//! normal spread of standard deviation 3% instead, an independent
//! simulation put the share of rows established with a ratio within 1.03
//! to 1.07 at about 85%, under the 90 the shift test asks; the uniform
//! reading puts it at about 96%.
//!
//! Mutation, run and restored: the band's test dropped from `meets_rule`:
//! caught by `drifting_block_withheld` (the still block's probes, whose
//! intervals may exclude 1 inside the band, then drift); also by
//! `compare.rs`.

use spinext_timing::compare::{BuildData, CompareRecord, Verdict, compare_rows};
use spinext_timing::stats::{EstablishedRule, SlowThresholds, SplitMix64};
use spinext_timing::tsv::SampleRecord;

/// A uniform value in [0, 1) from the generator's top 53 bits.
fn uniform(g: &mut SplitMix64) -> f64 {
    (g.next_u64() >> 11) as f64 / (1u64 << 53) as f64
}

/// `runs` samples of `row` in `block`, one per run, each `center` times
/// a factor uniform in [0.97, 1.03).
fn draw(g: &mut SplitMix64, block: &str, row: &str, center: f64, runs: u32) -> Vec<SampleRecord> {
    (1..=runs)
        .map(|run| SampleRecord {
            run,
            block: block.into(),
            row: row.into(),
            value_us: Some(center * (0.97 + 0.06 * uniform(g))),
            ..SampleRecord::default()
        })
        .collect()
}

fn compare(a: &[SampleRecord], b: &[SampleRecord]) -> Vec<CompareRecord> {
    compare_rows(
        BuildData {
            runs: &[],
            samples: a,
        },
        BuildData {
            runs: &[],
            samples: b,
        },
        &SlowThresholds::default(),
        &EstablishedRule::default(),
    )
}

/// 100 rows of one block, centers 100 to 199 µs, 16 runs a build, B's
/// center `shift` times A's.
fn hundred_rows(seed: u64, shift: f64) -> Vec<CompareRecord> {
    let mut g = SplitMix64::new(seed);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for i in 0..100 {
        let row = format!("row_{i:03}");
        let center = 100.0 + i as f64;
        a.extend(draw(&mut g, "b2b-syn", &row, center, 16));
        b.extend(draw(&mut g, "b2b-syn", &row, center * shift, 16));
    }
    let rows = compare(&a, &b);
    assert_eq!(rows.len(), 100);
    rows
}

/// A/A: both builds drawn from one distribution, 100 rows, seed 0x5EED_0A0A:
/// at most 5 established, and every row judged (established or not).
#[test]
fn a_a_rarely_established() {
    let rows = hundred_rows(0x5EED_0A0A, 1.0);
    let est = rows
        .iter()
        .filter(|r| r.verdict == Verdict::Established)
        .count();
    assert!(
        rows.iter()
            .all(|r| matches!(r.verdict, Verdict::Established | Verdict::NotEstablished)),
        "every row judged"
    );
    eprintln!("A/A: {est} of 100 established");
    assert!(est <= 5, "A/A: {est} of 100 established");
}

/// B shifted by 5%, 16 runs a build, seed 0x5EED_0505: at least 90 of 100
/// rows established with a ratio within 1.03 to 1.07, and none
/// established faster.
#[test]
fn five_percent_shift_established() {
    let rows = hundred_rows(0x5EED_0505, 1.05);
    let good = rows
        .iter()
        .filter(|r| r.verdict == Verdict::Established && (1.03..=1.07).contains(&r.ratio.unwrap()))
        .count();
    let faster = rows
        .iter()
        .filter(|r| r.verdict == Verdict::Established && r.ratio.unwrap() < 1.0)
        .count();
    eprintln!("5% shift: {good} of 100 established within 1.03 to 1.07");
    assert!(
        good >= 90,
        "5% shift: {good} of 100 established within 1.03 to 1.07"
    );
    assert_eq!(faster, 0);
}

/// The six probe rows of a block (design/009, "Terms": before and after,
/// each a loop, GPU and wall row).
const PROBES: [&str; 6] = [
    "probe_before_cpu_loop_us",
    "probe_before_gpu_us",
    "probe_before_wall_us",
    "probe_after_cpu_loop_us",
    "probe_after_gpu_us",
    "probe_after_wall_us",
];

/// Two blocks, 16 runs a build, seed 0x5EED_0D0D. Block `b2b-moved`: its
/// probe rows 30% slower in B, 20 rows 5% slower and 20 unchanged: none
/// established, every non-probe row `drift`, every probe row `probe`.
/// Block `b2b-still`, the same but with its probes unchanged: its shifted
/// rows are judged (at least 15 of 20 established), so the guard is the
/// block's alone.
#[test]
fn drifting_block_withheld() {
    let mut g = SplitMix64::new(0x5EED_0D0D);
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (block, probe_shift) in [("b2b-moved", 1.3), ("b2b-still", 1.0)] {
        for p in PROBES {
            a.extend(draw(&mut g, block, p, 50.0, 16));
            b.extend(draw(&mut g, block, p, 50.0 * probe_shift, 16));
        }
        for i in 0..40 {
            let shift = if i < 20 { 1.05 } else { 1.0 };
            let row = format!("row_{i:02}");
            a.extend(draw(&mut g, block, &row, 200.0, 16));
            b.extend(draw(&mut g, block, &row, 200.0 * shift, 16));
        }
    }
    let rows = compare(&a, &b);
    assert_eq!(rows.len(), 2 * 46);
    for r in rows.iter().filter(|r| r.block == "b2b-moved") {
        let want = if r.row.starts_with("probe_") {
            Verdict::Probe
        } else {
            Verdict::Drift
        };
        assert_eq!(r.verdict, want, "b2b-moved :: {}", r.row);
    }
    let still_est = rows
        .iter()
        .filter(|r| r.block == "b2b-still" && r.verdict == Verdict::Established)
        .count();
    assert!(
        rows.iter()
            .filter(|r| r.block == "b2b-still" && !r.row.starts_with("probe_"))
            .all(|r| matches!(r.verdict, Verdict::Established | Verdict::NotEstablished)),
        "b2b-still's rows judged"
    );
    eprintln!("b2b-still: {still_est} established");
    assert!(still_est >= 15, "b2b-still: {still_est} of 20 established");
}
