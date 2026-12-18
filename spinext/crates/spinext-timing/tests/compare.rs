// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `spinext_timing::compare`'s pure functions on hand-made data,
//! every host, from design/009 ("Measurement method": A/B, Established,
//! What is judged, the two guards) and the documented contracts of
//! `compare_rows`, `Verdict`, `compare_file`, `CompareFile` and
//! `report_lines`. Every expected value is computed by hand (the
//! comments give the arithmetic), never by the function under test.
//!
//! The crate's own unit tests already cover: slow detection taking A's
//! reference (one row, every B run slow); a probe row in a block that
//! then drifts; the interval width lines of the printed table; a paced
//! row (marked in B's runs only) whose interval excludes 1; the paced
//! counts and section of the table; the drift guard's block scope against
//! a probe that excludes 1 inside the band; the near-zero guard's rows
//! and the fraction exemption; the verdict order within one drifting
//! block; the checksums in `compare.tsv`'s header and the export. These
//! tests take the contracts from other sides: every verdict and each
//! adjacent pair of the order in one data set, a paced block marked in
//! A's runs only, both directions of Fisher's test against exact values,
//! missed frames and E-core shares, which rows are present at all, the
//! file's round trip and the table's counts.
//!
//! Mutations, each run and restored:
//! - the ratio inverted (`established` given B's run medians first, so
//!   the ratio is A over B): caught by `every_verdict_and_its_order`
//!   (`r_est`'s ratio 0.909) and `report_counts_add_up` (faster and
//!   slower swapped).
//! - the band's test dropped from `meets_rule`: caught by
//!   `every_verdict_and_its_order` (`r_inband`, a point interval at 1.01,
//!   became established).
//! - near zero testing build A's median only: caught by
//!   `every_verdict_and_its_order` (`r_tiny_b`, under the floor in B
//!   only, became established).
//! - drift applied to paced rows: caught by `every_verdict_and_its_order`
//!   (the paced block's rows became `drift`).
//! - Fisher's direction swapped (the two p columns exchanged): caught by
//!   `slow_shares_and_fisher_by_hand`.

use std::collections::BTreeMap;

use spinext_timing::compare::{
    BuildData, CompareFile, CompareRecord, NEAR_ZERO_FLOOR_US, NEAR_ZERO_KEY, Verdict,
    compare_file, compare_rows, report_lines,
};
use spinext_timing::profile::CoreType;
use spinext_timing::stats::{EstablishedRule, SlowThresholds};
use spinext_timing::tsv::{RunRecord, SampleRecord, parse_method_params};

/// One sample of `row` in `block`, run `run`, value `v`.
fn sample(run: u32, block: &str, row: &str, v: Option<f64>) -> SampleRecord {
    SampleRecord {
        run,
        block: block.into(),
        row: row.into(),
        value_us: v,
        ..SampleRecord::default()
    }
}

/// One sample per run, run `i + 1` given `values[i]`.
fn series(block: &str, row: &str, values: &[f64]) -> Vec<SampleRecord> {
    values
        .iter()
        .enumerate()
        .map(|(i, &v)| sample(i as u32 + 1, block, row, Some(v)))
        .collect()
}

/// 16 run values `scale * (100 + r % 4)` for runs `r` = 1 to 16: four
/// each of 100, 101, 102, 103 times `scale`. Their quartiles in the upper
/// convention (sorted ranks 4, 8, 12) are `scale` times 101, 102, 103.
fn spread(scale: f64) -> Vec<f64> {
    (1..=16).map(|r| scale * (100.0 + (r % 4) as f64)).collect()
}

/// `n` runs numbered from 1, each with the items `items(run)`.
fn runs_with(n: u32, items: impl Fn(u32) -> Vec<(String, String)>) -> Vec<RunRecord> {
    (1..=n)
        .map(|run| RunRecord {
            run,
            build: "made-up-build".into(),
            flags: String::new(),
            items: items(run).into_iter().collect::<BTreeMap<_, _>>(),
        })
        .collect()
}

fn rows_of(
    runs_a: &[RunRecord],
    a: &[SampleRecord],
    runs_b: &[RunRecord],
    b: &[SampleRecord],
) -> Vec<CompareRecord> {
    compare_rows(
        BuildData {
            runs: runs_a,
            samples: a,
        },
        BuildData {
            runs: runs_b,
            samples: b,
        },
        &SlowThresholds::default(),
        &EstablishedRule::default(),
    )
}

fn find<'a>(rows: &'a [CompareRecord], block: &str, row: &str) -> &'a CompareRecord {
    rows.iter()
        .find(|r| r.block == block && r.row == row)
        .unwrap_or_else(|| panic!("no row {block} :: {row}"))
}

/// The hand-made pair of builds of `every_verdict_and_its_order` and
/// `report_counts_add_up`: A's and B's runs and samples.
struct Pair {
    runs_a: Vec<RunRecord>,
    a: Vec<SampleRecord>,
    runs_b: Vec<RunRecord>,
    b: Vec<SampleRecord>,
}

const PLAIN: &str = "blk-plain";
const DRIFT: &str = "blk-drift";
const PACED: &str = "blk-paced";

/// Three blocks, 16 runs a build unless a row says otherwise:
///
/// - `blk-plain` (back-to-back): `r_est` 10% slower in B; `r_faster` 10%
///   faster; `r_same` equal; `r_inband` 100 in A and 101 in B in every run
///   (a point interval at 1.01: excludes 1, inside the band); `r_few` 10%
///   slower with B's run 16 left out; `r_tiny_a` about 0.5 µs in A and
///   100 in B; `r_tiny_b` 100 in A and about 0.5 in B; `r_share` a
///   fraction about 0.5, 10% higher in B; `r_zero_share` a fraction 0.5
///   in A and 0 in B; `probe_after_gpu_us` equal (a probe that does not
///   meet the rule).
/// - `blk-drift` (back-to-back): its probe `probe_before_wall_us` 30%
///   slower in B (meets the rule); `r_moved` 10% slower; `r_flat` equal;
///   `r_tiny` about 0.5 µs in both; `r_few` 10% slower, 15 runs in B.
/// - `blk-paced` (paced by the item `blk-paced::period_ns` in **A's**
///   runs only): `frame_wall` 10% slower; `probe_cadence_gpu_us` 30%
///   slower (a probe of a paced block, meeting the rule, so this block
///   drifts too); `frame_few` 10% slower, 15 runs in B; `frame_tiny`
///   about 0.5 µs.
///
/// Rows present in one build only: `only_a` (A), `only_b` (B), and
/// `no_value_b` (samples in both, but B's without a value).
fn pair() -> Pair {
    let mut a = Vec::new();
    let mut b = Vec::new();
    let mut both = |block: &str, row: &str, va: Vec<f64>, vb: Vec<f64>| {
        a.extend(series(block, row, &va));
        b.extend(series(block, row, &vb));
    };
    both(PLAIN, "r_est", spread(1.0), spread(1.1));
    both(PLAIN, "r_faster", spread(1.0), spread(0.9));
    both(PLAIN, "r_same", spread(1.0), spread(1.0));
    both(PLAIN, "r_inband", vec![100.0; 16], vec![101.0; 16]);
    both(PLAIN, "r_few", spread(1.0), spread(1.1)[..15].to_vec());
    both(PLAIN, "r_tiny_a", spread(0.005), spread(1.0));
    both(PLAIN, "r_tiny_b", spread(1.0), spread(0.005));
    both(PLAIN, "r_share", spread(0.005), spread(0.0055));
    both(PLAIN, "r_zero_share", vec![0.5; 16], vec![0.0; 16]);
    both(PLAIN, "probe_after_gpu_us", spread(1.0), spread(1.0));
    both(DRIFT, "probe_before_wall_us", spread(1.0), spread(1.3));
    both(DRIFT, "r_moved", spread(1.0), spread(1.1));
    both(DRIFT, "r_flat", spread(1.0), spread(1.0));
    both(DRIFT, "r_tiny", spread(0.005), spread(0.005));
    both(DRIFT, "r_few", spread(1.0), spread(1.1)[..15].to_vec());
    both(PACED, "frame_wall", spread(1.0), spread(1.1));
    both(PACED, "probe_cadence_gpu_us", spread(1.0), spread(1.3));
    both(PACED, "frame_few", spread(1.0), spread(1.1)[..15].to_vec());
    both(PACED, "frame_tiny", spread(0.005), spread(0.005));
    a.extend(series(PLAIN, "only_a", &spread(1.0)));
    b.extend(series(PLAIN, "only_b", &spread(1.0)));
    a.extend(series(PLAIN, "no_value_b", &spread(1.0)));
    b.extend((1..=16).map(|r| sample(r, PLAIN, "no_value_b", None)));
    let runs_a = runs_with(16, |_| {
        vec![(format!("{PACED}::period_ns"), "8333333".to_string())]
    });
    let runs_b = runs_with(16, |_| Vec::new());
    Pair {
        runs_a,
        a,
        runs_b,
        b,
    }
}

impl Pair {
    fn rows(&self) -> Vec<CompareRecord> {
        rows_of(&self.runs_a, &self.a, &self.runs_b, &self.b)
    }
}

/// One case per verdict and the order the docs give (probe, paced, not
/// enough runs, near zero, drift, established or not), each adjacent pair
/// of the order decided by a row that would qualify for both: a probe row
/// of a paced block is `probe`; a paced row with too few runs, or under
/// the floor, or in a drifting block, is `paced`; a row with too few runs
/// in a drifting block is `not enough runs`; a near-zero row in a
/// drifting block is `near zero`; a row that would meet the rule in a
/// drifting block is `drift`. A fraction row under the floor that is
/// positive stays judged; one at 0 is `near zero`. Rows not judged keep
/// their figures.
#[test]
fn every_verdict_and_its_order() {
    let rows = pair().rows();
    let want = [
        (PLAIN, "r_est", Verdict::Established),
        (PLAIN, "r_faster", Verdict::Established),
        (PLAIN, "r_same", Verdict::NotEstablished),
        (PLAIN, "r_inband", Verdict::NotEstablished),
        (PLAIN, "r_few", Verdict::NotEnoughRuns),
        (PLAIN, "r_tiny_a", Verdict::NearZero),
        (PLAIN, "r_tiny_b", Verdict::NearZero),
        (PLAIN, "r_share", Verdict::Established),
        (PLAIN, "r_zero_share", Verdict::NearZero),
        (PLAIN, "probe_after_gpu_us", Verdict::Probe),
        (DRIFT, "probe_before_wall_us", Verdict::Probe),
        (DRIFT, "r_moved", Verdict::Drift),
        (DRIFT, "r_flat", Verdict::Drift),
        (DRIFT, "r_tiny", Verdict::NearZero),
        (DRIFT, "r_few", Verdict::NotEnoughRuns),
        (PACED, "frame_wall", Verdict::Paced),
        (PACED, "probe_cadence_gpu_us", Verdict::Probe),
        (PACED, "frame_few", Verdict::Paced),
        (PACED, "frame_tiny", Verdict::Paced),
    ];
    // Exactly these rows, in the order A's samples first show them: rows
    // present in one build only, or without a value in one, are absent.
    let got: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.block.as_str(), r.row.as_str()))
        .collect();
    let expected: Vec<(&str, &str)> = want.iter().map(|&(b, r, _)| (b, r)).collect();
    assert_eq!(got, expected, "the rows present, in order");
    for (block, row, v) in want {
        assert_eq!(find(&rows, block, row).verdict, v, "{block} :: {row}");
    }

    // r_est: A's run medians 100..103 (four each), quartiles at ranks 4,
    // 8, 12: 101, 102, 103; B's are 1.1 times those. Ratio 112.2 / 102.
    let r = find(&rows, PLAIN, "r_est");
    assert_eq!((r.runs_a, r.runs_b), (16, 16));
    assert_eq!((r.q1_a, r.median_a, r.q3_a), (101.0, 102.0, 103.0));
    assert!((r.median_b - 112.2).abs() < 1e-9, "{}", r.median_b);
    assert!((r.ratio.unwrap() - 1.1).abs() < 1e-9, "{:?}", r.ratio);
    assert!(r.ci_lo.unwrap() > 1.02, "{:?}", r.ci_lo);
    let hl = r.interval_hi_over_lo.unwrap();
    assert!((hl - r.ci_hi.unwrap() / r.ci_lo.unwrap()).abs() < 1e-12);
    // r_faster: ratio 0.9.
    let r = find(&rows, PLAIN, "r_faster");
    assert!((r.ratio.unwrap() - 0.9).abs() < 1e-9, "{:?}", r.ratio);
    assert!(r.ci_hi.unwrap() < 0.98);
    // r_inband: a point interval at 1.01, which excludes 1.
    let r = find(&rows, PLAIN, "r_inband");
    assert_eq!((r.ci_lo, r.ci_hi), (Some(1.01), Some(1.01)));
    // r_few: B has 15 run medians.
    assert_eq!(find(&rows, PLAIN, "r_few").runs_b, 15);
    // Rows not judged keep their figures: the drifting block's moved row,
    // the paced row, the drifting probe.
    for (block, row, ratio) in [
        (DRIFT, "r_moved", 1.1),
        (PACED, "frame_wall", 1.1),
        (DRIFT, "probe_before_wall_us", 1.3),
    ] {
        let r = find(&rows, block, row);
        assert!(
            (r.ratio.unwrap() - ratio).abs() < 1e-9,
            "{block} :: {row}: {:?}",
            r.ratio
        );
        assert!(r.ci_lo.unwrap() > 1.02, "{block} :: {row}: {:?}", r.ci_lo);
        assert_eq!(r.median_a, 102.0, "{block} :: {row}");
    }
    // The near-zero rows keep their medians: 0.5 times 1.02 in A.
    let r = find(&rows, PLAIN, "r_tiny_a");
    assert!((r.median_a - 0.51).abs() < 1e-12, "{}", r.median_a);
}

/// Slow detection against build A's median of run medians, for both
/// builds, strictly above 1.25 times it, and Fisher's one-sided p in both
/// directions against exact values.
///
/// Row `b_slower`: A's run values 9 × 100, 3 × 110, 4 × 130 (upper median,
/// rank 8 of 16: 100; slow above 125: 4 runs); B's 4 × 110, 1 × 125, 11 ×
/// 130 (125 is not above 125: 11 slow). B's own median (130) or the
/// pooled one (rank 16 of 32: 110) as the reference would make no run
/// slow. Shares 4/16 and 11/16. With B's row first, the table (11, 5; 4,
/// 12), margins 16, 16 and 15 slow of 32: p(B slower) = Σ over x = 11 to
/// 15 of C(16, x) C(16, 15 - x) / C(32, 15) = (7949760 + 1019200 + 67200 +
/// 1920 + 16) / 565722720 = 9038096 / 565722720; p(A slower), the table
/// (4, 12; 11, 5), = 564634384 / 565722720.
///
/// Row `a_slower`: A's 9 × 100, 7 × 130 (reference 100, 7 slow); B's 14 ×
/// 100, 2 × 130 (2 slow). p(A slower), table (7, 9; 2, 14), 9 slow of 32:
/// 1590160 / 28048800; p(B slower), table (2, 14; 7, 9): 27831440 /
/// 28048800.
#[test]
fn slow_shares_and_fisher_by_hand() {
    let rep = |parts: &[(usize, f64)]| -> Vec<f64> {
        parts
            .iter()
            .flat_map(|&(n, v)| std::iter::repeat_n(v, n))
            .collect()
    };
    let mut a = series(
        PLAIN,
        "b_slower",
        &rep(&[(9, 100.0), (3, 110.0), (4, 130.0)]),
    );
    let mut b = series(
        PLAIN,
        "b_slower",
        &rep(&[(4, 110.0), (1, 125.0), (11, 130.0)]),
    );
    a.extend(series(PLAIN, "a_slower", &rep(&[(9, 100.0), (7, 130.0)])));
    b.extend(series(PLAIN, "a_slower", &rep(&[(14, 100.0), (2, 130.0)])));
    let rows = rows_of(&[], &a, &[], &b);
    let close = |got: f64, num: f64, den: f64, what: &str| {
        assert!((got - num / den).abs() < 1e-12, "{what}: {got}");
    };

    let r = find(&rows, PLAIN, "b_slower");
    assert_eq!(r.median_a, 100.0);
    assert_eq!(r.slow_share_a, 4.0 / 16.0);
    assert_eq!(r.slow_share_b, 11.0 / 16.0);
    close(
        r.fisher_p_b_slower,
        9038096.0,
        565722720.0,
        "p(B slower) on b_slower",
    );
    close(
        r.fisher_p_a_slower,
        564634384.0,
        565722720.0,
        "p(A slower) on b_slower",
    );

    let r = find(&rows, PLAIN, "a_slower");
    assert_eq!(r.slow_share_a, 7.0 / 16.0);
    assert_eq!(r.slow_share_b, 2.0 / 16.0);
    close(
        r.fisher_p_a_slower,
        1590160.0,
        28048800.0,
        "p(A slower) on a_slower",
    );
    close(
        r.fisher_p_b_slower,
        27831440.0,
        28048800.0,
        "p(B slower) on a_slower",
    );
}

/// Missed frames and E-core shares on paced rows, `None` on others.
///
/// Block `paced-x` (paced by `paced-x::period_ns` in both builds' runs):
/// A's runs 1 to 16 carry `paced-x::missed_frames` = run - 1 (0 to 15:
/// upper median, rank 8, is 8); B's runs 1 to 4 carry 3, 1, 4, 1 and the
/// others none (over the runs that have it, sorted 1 1 3 4, rank 2: 3).
/// Each run has four samples of `frame_wall` with `core_start` E, P, P and
/// none in A (share 1/3 among those with a core type) and E, E, P, none in
/// B (2/3). Block `paced-y` is paced in A's runs and has no missed-frame
/// item: `None`. Block `b2b-x`, not paced, with the same core types:
/// all four `None`.
#[test]
fn missed_frames_and_e_core_shares() {
    let cores_a = [
        Some(CoreType::E),
        Some(CoreType::P),
        Some(CoreType::P),
        None,
    ];
    let cores_b = [
        Some(CoreType::E),
        Some(CoreType::E),
        Some(CoreType::P),
        None,
    ];
    let samples = |block: &str, cores: &[Option<CoreType>; 4], base: f64| {
        let mut v = Vec::new();
        for run in 1..=16u32 {
            for (i, c) in cores.iter().enumerate() {
                v.push(SampleRecord {
                    sample: i as u32,
                    core_start: *c,
                    ..sample(run, block, "frame_wall", Some(base + i as f64))
                });
            }
        }
        v
    };
    let mut a = samples("paced-x", &cores_a, 1000.0);
    let mut b = samples("paced-x", &cores_b, 1000.0);
    a.extend(samples("paced-y", &cores_a, 1000.0));
    b.extend(samples("paced-y", &cores_b, 1000.0));
    a.extend(samples("b2b-x", &cores_a, 300.0));
    b.extend(samples("b2b-x", &cores_b, 300.0));
    let runs_a = runs_with(16, |run| {
        vec![
            ("paced-x::period_ns".into(), "8333333".into()),
            ("paced-x::missed_frames".into(), (run - 1).to_string()),
            ("paced-y::period_ns".into(), "8333333".into()),
        ]
    });
    let missed_b = [3, 1, 4, 1];
    let runs_b = runs_with(16, |run| {
        let mut v = vec![("paced-x::period_ns".to_string(), "8333333".to_string())];
        if run <= 4 {
            v.push((
                "paced-x::missed_frames".into(),
                missed_b[run as usize - 1].to_string(),
            ));
        }
        v
    });
    let rows = rows_of(&runs_a, &a, &runs_b, &b);

    let r = find(&rows, "paced-x", "frame_wall");
    assert_eq!(r.verdict, Verdict::Paced);
    assert_eq!(
        (r.missed_frames_a, r.missed_frames_b),
        (Some(8.0), Some(3.0))
    );
    let (ea, eb) = (r.e_start_share_a.unwrap(), r.e_start_share_b.unwrap());
    assert!((ea - 1.0 / 3.0).abs() < 1e-12, "{ea}");
    assert!((eb - 2.0 / 3.0).abs() < 1e-12, "{eb}");

    let r = find(&rows, "paced-y", "frame_wall");
    assert_eq!(r.verdict, Verdict::Paced, "paced by A's runs only");
    assert_eq!((r.missed_frames_a, r.missed_frames_b), (None, None));
    assert!(r.e_start_share_a.is_some() && r.e_start_share_b.is_some());

    let r = find(&rows, "b2b-x", "frame_wall");
    assert_ne!(r.verdict, Verdict::Paced);
    assert_eq!(
        (
            r.missed_frames_a,
            r.missed_frames_b,
            r.e_start_share_a,
            r.e_start_share_b
        ),
        (None, None, None, None)
    );
}

/// `compare_file` is `compare_rows` with the default thresholds and rule,
/// its header carries the method's parameters and the near-zero floor,
/// it is a pure function, and `write` then `read` gives back the same
/// file, missing figures (`None`) included.
#[test]
fn compare_file_round_trip() {
    let p = pair();
    let file = compare_file(
        BuildData {
            runs: &p.runs_a,
            samples: &p.a,
        },
        BuildData {
            runs: &p.runs_b,
            samples: &p.b,
        },
    );
    assert_eq!(file.rows, p.rows());
    let again = compare_file(
        BuildData {
            runs: &p.runs_a,
            samples: &p.a,
        },
        BuildData {
            runs: &p.runs_b,
            samples: &p.b,
        },
    );
    assert_eq!(file, again, "a pure function");
    let (slow, rule) = parse_method_params(&file.header).expect("the method's parameters");
    assert_eq!(slow, SlowThresholds::default());
    assert_eq!(rule, EstablishedRule::default());
    let floor = file
        .header
        .iter()
        .find(|(k, _)| k == NEAR_ZERO_KEY)
        .map(|(_, v)| v.parse::<f64>().unwrap());
    assert_eq!(floor, Some(NEAR_ZERO_FLOOR_US));
    assert!(
        file.rows.iter().any(|r| r.missed_frames_a.is_none()),
        "the data has missing figures"
    );

    let mut bytes = Vec::new();
    file.write(&mut bytes).unwrap();
    let back = CompareFile::read(&bytes[..]).unwrap();
    assert_eq!(back, file);
    let mut bytes2 = Vec::new();
    back.write(&mut bytes2).unwrap();
    assert_eq!(bytes2, bytes, "written again, the same bytes");
}

/// The value after `label ` in the counts line's part.
fn count_of(line: &str, label: &str) -> usize {
    let part = line
        .trim_start_matches("counts: ")
        .split(", ")
        .find(|p| p.starts_with(label) && p[label.len()..].trim().parse::<usize>().is_ok())
        .unwrap_or_else(|| panic!("no {label} in {line}"));
    part[label.len()..].trim().parse().unwrap()
}

/// The printed table's counts add up to the rows: rows compared is every
/// row, and is the sum of the eight verdict counts (established split by
/// the ratio's side of 1), each the number of rows with that verdict; the
/// first line counts the established rows, one line each.
#[test]
fn report_counts_add_up() {
    let p = pair();
    let file = compare_file(
        BuildData {
            runs: &p.runs_a,
            samples: &p.a,
        },
        BuildData {
            runs: &p.runs_b,
            samples: &p.b,
        },
    );
    let lines = report_lines(&file);
    let counts = lines
        .iter()
        .find(|l| l.starts_with("counts: "))
        .expect("a counts line");
    let n = |v: Verdict| file.rows.iter().filter(|r| r.verdict == v).count();
    let est = |faster: bool| {
        file.rows
            .iter()
            .filter(|r| r.verdict == Verdict::Established && (r.ratio.unwrap() < 1.0) == faster)
            .count()
    };
    let want = [
        ("established faster", est(true)),
        ("established slower", est(false)),
        ("not established", n(Verdict::NotEstablished)),
        ("not enough runs", n(Verdict::NotEnoughRuns)),
        ("near zero", n(Verdict::NearZero)),
        ("drift", n(Verdict::Drift)),
        ("probe", n(Verdict::Probe)),
        ("paced", n(Verdict::Paced)),
    ];
    // By hand from `every_verdict_and_its_order`.
    assert_eq!(
        want.map(|(_, c)| c),
        [1, 2, 2, 2, 4, 2, 3, 3],
        "the data's verdicts"
    );
    let mut sum = 0;
    for (label, c) in want {
        assert_eq!(count_of(counts, label), c, "{label}: {counts}");
        sum += c;
    }
    let compared = count_of(counts, "rows compared");
    assert_eq!(compared, file.rows.len());
    assert_eq!(compared, sum, "{counts}");

    assert_eq!(lines[0], "established: 3 rows");
    for l in &lines[1..4] {
        assert!(l.starts_with("  ") || l.starts_with("ratio"), "{l}");
        assert!(l.contains("blk-plain :: r_"), "{l}");
    }
}
