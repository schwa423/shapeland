// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `spinext_timing::stats` from design/009 ("Measurement method",
//! "Testing plan") and the module's documented contracts. All data is
//! synthetic, made by the test's own seeded generator ([`TestRng`]), and
//! every expected value is computed by hand or by a few independent lines
//! here, never by the function under test.

use spinext_timing::stats::{
    EstablishedRule, Quartiles, SlowThresholds, SplitMix64, bootstrap_ratio, established,
    fisher_exact_greater, median, median_of_medians, pooled_median, quartiles, run_medians,
    slow_flags, slow_share, upper_quantile,
};

/// The test's own generator: xorshift64* (Vigna, 2016), independent of the
/// crate's SplitMix64. Normal deviates by the Box-Muller transform.
struct TestRng(u64);

impl TestRng {
    fn new(seed: u64) -> Self {
        // xorshift needs a nonzero state; mix the seed so that small seeds
        // do not start in a low-entropy state.
        TestRng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in (0, 1): 53 random bits, offset by half a step so 0 is
    /// never returned.
    fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    /// A standard normal deviate (Box-Muller, cosine branch).
    fn normal(&mut self) -> f64 {
        let u1 = self.uniform();
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    /// `n` run medians around `center` with relative standard deviation
    /// `rel_sd` (normal noise, multiplicative).
    fn runs(&mut self, n: usize, center: f64, rel_sd: f64) -> Vec<f64> {
        (0..n)
            .map(|_| center * (1.0 + rel_sd * self.normal()))
            .collect()
    }
}

/// The test's own upper median: sort, take the value at 0-based rank n / 2.
fn my_upper_median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s[s.len() / 2]
}

// ---------------------------------------------------------------------
// Medians and quartiles

/// Odd count: sorted 1 3 5, rank 3 / 2 = 1, value 3.
/// Even count: sorted 1 2 3 4, rank 4 / 2 = 2, value 3 (the upper of the
/// two middle values 2 and 3).
///
/// Mutation checked: `median` returning the lower median (rank (n - 1) / 2)
/// fails `assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(3.0))` (left
/// `Some(2.0)`).
#[test]
fn median_upper_convention() {
    assert_eq!(median(&[5.0, 1.0, 3.0]), Some(3.0));
    assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(3.0));
    // Two values: rank 1, the larger.
    assert_eq!(median(&[7.0, 2.0]), Some(7.0));
    // Six values 10..60: rank 3, value 40.
    assert_eq!(median(&[60.0, 10.0, 50.0, 20.0, 40.0, 30.0]), Some(40.0));
}

/// One element: every rank clamps to 0, so every statistic is that value.
#[test]
fn single_element() {
    assert_eq!(median(&[4.5]), Some(4.5));
    assert_eq!(
        quartiles(&[4.5]),
        Some(Quartiles {
            q1: 4.5,
            median: 4.5,
            q3: 4.5
        })
    );
    assert_eq!(upper_quantile(&[4.5], 1.0), Some(4.5));
    assert_eq!(upper_quantile(&[4.5], 0.0), Some(4.5));
}

/// Empty input gives `None` everywhere.
#[test]
fn empty_input() {
    assert_eq!(median(&[]), None);
    assert_eq!(quartiles(&[]), None);
    assert_eq!(upper_quantile(&[], 0.5), None);
    assert_eq!(median_of_medians(&[]), None);
    assert_eq!(median_of_medians(&[vec![], vec![]]), None);
    assert_eq!(pooled_median(&[vec![]]), None);
    assert_eq!(slow_flags(&[], 1.25), None);
    assert_eq!(slow_share(&[], 1.25), None);
}

/// Ties: sorted 1 2 2 2, rank 2, value 2; sorted 1 1 3 3, rank 2, value 3
/// (the upper of the tied middle pair 1 and 3).
#[test]
fn median_with_ties() {
    assert_eq!(median(&[2.0, 2.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&[3.0, 1.0, 3.0, 1.0]), Some(3.0));
    assert_eq!(median(&[5.0, 5.0, 5.0]), Some(5.0));
}

/// Quartiles at ranks floor(n/4), floor(n/2), floor(3n/4):
/// - n = 5, sorted 10 20 30 40 50: ranks 1, 2, 3, values 20, 30, 40;
/// - n = 6, sorted 1..6: ranks 1, 3, 4, values 2, 4, 5;
/// - n = 7, sorted 1..7: ranks 1, 3, 5, values 2, 4, 6;
/// - n = 8, sorted 1..8: ranks 2, 4, 6, values 3, 5, 7;
/// - n = 2, sorted 1 2: ranks 0, 1, 1, values 1, 2, 2.
///
/// Mutation checked: the first quartile's rank `floor(n / 4) + 1` fails the
/// n = 5 case (left `q1: 30.0`, right `q1: 20.0`).
#[test]
fn quartiles_by_hand() {
    let q = |q1, median, q3| Some(Quartiles { q1, median, q3 });
    assert_eq!(
        quartiles(&[40.0, 10.0, 50.0, 30.0, 20.0]),
        q(20.0, 30.0, 40.0)
    );
    assert_eq!(quartiles(&[6.0, 5.0, 4.0, 3.0, 2.0, 1.0]), q(2.0, 4.0, 5.0));
    assert_eq!(
        quartiles(&[7.0, 1.0, 6.0, 2.0, 5.0, 3.0, 4.0]),
        q(2.0, 4.0, 6.0)
    );
    assert_eq!(
        quartiles(&[3.0, 8.0, 1.0, 6.0, 2.0, 7.0, 5.0, 4.0]),
        q(3.0, 5.0, 7.0)
    );
    assert_eq!(quartiles(&[2.0, 1.0]), q(1.0, 2.0, 2.0));
    // With ties: sorted 1 1 1 2 9, ranks 1, 2, 3: values 1, 1, 2.
    assert_eq!(quartiles(&[9.0, 1.0, 2.0, 1.0, 1.0]), q(1.0, 1.0, 2.0));
}

/// `upper_quantile` at rank floor(p n), clamped to n - 1: over 1..10
/// sorted (n = 10), p = 0 gives rank 0 (1), p = 0.1 rank 1 (2), p = 0.95
/// rank 9 (10), p = 1 rank 10 clamped to 9 (10, the maximum).
#[test]
fn upper_quantile_ranks() {
    let v: Vec<f64> = (1..=10).rev().map(f64::from).collect();
    assert_eq!(upper_quantile(&v, 0.0), Some(1.0));
    assert_eq!(upper_quantile(&v, 0.1), Some(2.0));
    assert_eq!(upper_quantile(&v, 0.95), Some(10.0));
    assert_eq!(upper_quantile(&v, 1.0), Some(10.0));
}

/// Runs [1 1 1 1 1], [2], [3]: run medians 1, 2, 3, whose upper median is
/// 2. Pooled: 1 1 1 1 1 2 3 (n = 7), rank 3, value 1. The two differ,
/// as they should on a set where one run has most of the samples.
#[test]
fn median_of_medians_differs_from_pooled() {
    let runs = vec![vec![1.0; 5], vec![2.0], vec![3.0]];
    assert_eq!(run_medians(&runs), vec![1.0, 2.0, 3.0]);
    assert_eq!(median_of_medians(&runs), Some(2.0));
    assert_eq!(pooled_median(&runs), Some(1.0));
}

/// An empty run is skipped, not counted: runs [], [4 6], [] [8] give run
/// medians 6 (upper of 4 6) and 8, whose upper median is 8.
#[test]
fn empty_runs_skipped() {
    let runs = vec![vec![], vec![4.0, 6.0], vec![], vec![8.0]];
    assert_eq!(run_medians(&runs), vec![6.0, 8.0]);
    assert_eq!(median_of_medians(&runs), Some(8.0));
}

/// On random data of every length 1 to 40, `median` equals the test's own
/// sort-and-index upper median.
#[test]
fn median_matches_reference_on_random_lists() {
    let mut rng = TestRng::new(11);
    for n in 1..=40 {
        let v: Vec<f64> = (0..n).map(|_| (rng.next_u64() % 50) as f64).collect();
        assert_eq!(median(&v), Some(my_upper_median(&v)), "n = {n}");
    }
}

// ---------------------------------------------------------------------
// Slow detection

/// The design's thresholds, written as `SlowThresholds::default()`.
#[test]
fn slow_threshold_defaults() {
    let d = SlowThresholds::default();
    assert_eq!(d.row, 1.25);
    assert_eq!(d.chain, 1.4);
}

/// Values 100 100 100 100 x with x at or above 100: the upper median (rank
/// 2) is 100, so the threshold is 1.25 × 100 = 125 (exact in binary).
/// x = 124.99 and x = 125 are not slow (slow is strictly above); x = 125.01
/// is.
///
/// Mutation checked: `>=` in place of `>` fails the x = 125 case
/// (`assert!(!flag(125.0))`).
#[test]
fn row_slow_strictly_above_threshold() {
    let row = SlowThresholds::default().row;
    let flag = |x: f64| slow_flags(&[100.0, 100.0, x, 100.0, 100.0], row).unwrap()[2];
    assert!(!flag(124.99));
    assert!(!flag(125.0));
    assert!(flag(125.01));
    // The other runs, at the reference, are never slow.
    let flags = slow_flags(&[100.0, 100.0, 125.01, 100.0, 100.0], row).unwrap();
    assert_eq!(flags, vec![false, false, true, false, false]);
}

/// The scene rule on a chain's sum: sums 10 10 10 x (x at least 10), upper
/// median at rank 2 is 10, threshold 1.4 × 10 = 14 (the f64 product rounds
/// to exactly 14). x = 13 (1.3 times) is slow under the row threshold
/// 1.25 but not under the chain's 1.4; x = 14 is not slow; x = 14.01 is.
///
/// Mutation checked: `SlowThresholds::default().chain` set to the row's
/// 1.25 fails `assert!(!chain_flag(13.0))` here and `slow_threshold_defaults`.
#[test]
fn scene_rule_on_chain_sum() {
    let chain = SlowThresholds::default().chain;
    let chain_flag = |x: f64| slow_flags(&[10.0, 10.0, 10.0, x], chain).unwrap()[3];
    assert!(!chain_flag(13.0));
    assert!(!chain_flag(14.0));
    assert!(chain_flag(14.01));
    // The same 1.3 times sum is slow by the row threshold.
    assert!(slow_flags(&[10.0, 10.0, 10.0, 13.0], SlowThresholds::default().row).unwrap()[3]);
}

/// The reference is the median of the set passed, so one value's flag
/// depends on its set: 30 in {10, 20, 30} (reference 20, threshold 25) is
/// slow; 30 in {30, 30, 40} (reference 30, threshold 37.5) is not, and 40
/// there is (40 > 37.5). The reference is the median, not the mean: in
/// {10 10 10 10 100} the reference is 10 and only 100 is slow (the mean,
/// 28, would leave 100 slow but so would any reference under 80; 13 in
/// {10 10 10 13 100}, median 10, threshold 12.5, is slow, which a mean
/// reference of 28.6 would not flag).
#[test]
fn reference_from_the_set_summarized() {
    let r = 1.25;
    assert_eq!(
        slow_flags(&[10.0, 20.0, 30.0], r).unwrap(),
        vec![false, false, true]
    );
    assert_eq!(
        slow_flags(&[30.0, 30.0, 40.0], r).unwrap(),
        vec![false, false, true]
    );
    assert_eq!(
        slow_flags(&[30.0, 40.0, 30.0], r).unwrap(),
        vec![false, true, false]
    );
    assert_eq!(
        slow_flags(&[10.0, 10.0, 10.0, 13.0, 100.0], r).unwrap(),
        vec![false, false, false, true, true]
    );
    // slow_share counts the flags over the set's length: 2 of 5.
    assert_eq!(slow_share(&[10.0, 10.0, 10.0, 13.0, 100.0], r), Some(0.4));
}

/// A mixture: 1000 runs, each at 100 times (1 + 0.02 z) (z standard
/// normal), and with probability 0.2 multiplied by 2. The reference is
/// near 100 (fewer than half the runs are doubled), a doubled run sits
/// near 200, far above 125, and an undoubled one needs z above 12 to pass
/// 125, so the slow share should equal the realized share of doubled runs,
/// and the test requires it within 5 points of both the realized share
/// and the nominal 0.2 (the binomial spread of the realized share at
/// n = 1000 is 1.3 points, so 5 points is about 4 spreads; seeds: 20).
#[test]
fn slow_share_recovers_mixture() {
    for seed in 0..20 {
        let mut rng = TestRng::new(1000 + seed);
        let mut doubled = 0usize;
        let v: Vec<f64> = (0..1000)
            .map(|_| {
                let x = 100.0 * (1.0 + 0.02 * rng.normal());
                if rng.uniform() < 0.2 {
                    doubled += 1;
                    2.0 * x
                } else {
                    x
                }
            })
            .collect();
        let realized = doubled as f64 / 1000.0;
        let share = slow_share(&v, 1.25).unwrap();
        assert!(
            (share - realized).abs() <= 0.05,
            "seed {seed}: share {share} realized {realized}"
        );
        assert!((share - 0.2).abs() <= 0.05, "seed {seed}: share {share}");
    }
}

// ---------------------------------------------------------------------
// The bootstrap interval of the ratio of medians

/// The test's own SplitMix64, from the published algorithm: advance the
/// state by the golden gamma, then the finalizer (shifts 30, 27, 31 with
/// multipliers 0xBF58476D1CE4E5B9 and 0x94D049BB133111EB).
struct RefSplitMix(u64);

impl RefSplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// The documented multiply-shift: high 64 bits of next * n.
    fn below(&mut self, n: usize) -> usize {
        ((self.next() as u128 * n as u128) >> 64) as usize
    }
}

/// The crate's generator against the published reference output for seed
/// 0 (0xE220A8397B1DCDAF, then 0x6E789E6AA1B965F4) and against the test's
/// own implementation over several seeds.
#[test]
fn splitmix_reference_values() {
    let mut g = SplitMix64::new(0);
    assert_eq!(g.next_u64(), 0xE220_A839_7B1D_CDAF);
    assert_eq!(g.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    for seed in [1u64, 7, 0xDEAD_BEEF, u64::MAX] {
        let mut a = SplitMix64::new(seed);
        let mut b = RefSplitMix(seed);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next());
        }
        let mut a = SplitMix64::new(seed);
        let mut b = RefSplitMix(seed);
        for n in 1..200usize {
            let x = a.below(n);
            assert!(x < n);
            assert_eq!(x, b.below(n));
        }
    }
}

/// The documented procedure, written independently: per replicate draw
/// `a.len()` indices into `a`, then `b.len()` into `b`, with replacement;
/// ratio of upper medians, B over A; sort; lo at rank floor(R alpha / 2),
/// hi at rank ceil(R (1 - alpha / 2)) - 1.
fn reference_bootstrap(a: &[f64], b: &[f64], resamples: usize, conf: f64, seed: u64) -> (f64, f64) {
    let mut g = RefSplitMix(seed);
    let mut reps: Vec<f64> = (0..resamples)
        .map(|_| {
            let ra: Vec<f64> = (0..a.len()).map(|_| a[g.below(a.len())]).collect();
            let rb: Vec<f64> = (0..b.len()).map(|_| b[g.below(b.len())]).collect();
            my_upper_median(&rb) / my_upper_median(&ra)
        })
        .collect();
    reps.sort_by(f64::total_cmp);
    let alpha = 1.0 - conf;
    let lo = ((resamples as f64 * alpha / 2.0).floor() as usize).min(resamples - 1);
    let hi =
        (((resamples as f64 * (1.0 - alpha / 2.0)).ceil() as usize).max(1) - 1).min(resamples - 1);
    (reps[lo], reps[hi])
}

/// The interval equals the independently written procedure's on seeded
/// data (resamples 10,000 at 95%: ranks 250 and 9,749; 999 at 90%: ranks
/// floor(49.95) = 49 and ceil(949.05) - 1 = 949), and the ratio is B over
/// A: 105 / 100 on data whose upper medians are 100 and 105.
#[test]
fn bootstrap_follows_documented_procedure() {
    let mut rng = TestRng::new(5);
    let a = rng.runs(20, 100.0, 0.015);
    let b = rng.runs(17, 103.0, 0.015);
    for (resamples, conf, seed) in [(10_000, 0.95, 1u64), (999, 0.90, 42)] {
        let r = bootstrap_ratio(&a, &b, resamples, conf, seed).unwrap();
        let (lo, hi) = reference_bootstrap(&a, &b, resamples, conf, seed);
        assert_eq!((r.lo, r.hi), (lo, hi), "resamples {resamples}");
        assert_eq!(r.ratio, my_upper_median(&b) / my_upper_median(&a));
        assert!(r.lo <= r.ratio && r.ratio <= r.hi);
    }
    // B over A, not A over B: upper medians 100 (of 90 100 110) and 105.
    let r = bootstrap_ratio(&[110.0, 90.0, 100.0], &[105.0], 100, 0.95, 3).unwrap();
    assert_eq!(r.ratio, 105.0 / 100.0);
}

/// Coverage: 100 trials, each with 20 runs per side at relative standard
/// deviation 1.5% around 100 (A) and 105 (B). The population medians are
/// 100 and 105 (the noise is symmetric), so the true ratio is 1.05; the
/// 95% interval must cover it in at least 93 of the 100 trials.
///
/// Mutation checked: resampling without replacement (each replicate a
/// permutation, so every replicate equals the ratio as given and the
/// interval collapses to a point) fails the coverage assertion (covered
/// 0 of 100).
#[test]
fn bootstrap_covers_known_ratio() {
    let mut covered = 0;
    for trial in 0..100u64 {
        let mut rng = TestRng::new(20_000 + trial);
        let a = rng.runs(20, 100.0, 0.015);
        let b = rng.runs(20, 105.0, 0.015);
        let r = bootstrap_ratio(&a, &b, 10_000, 0.95, trial).unwrap();
        if r.lo <= 1.05 && 1.05 <= r.hi {
            covered += 1;
        }
    }
    assert!(covered >= 93, "covered {covered} of 100");
}

/// The same seed gives the same interval; the data as given decides the
/// ratio whatever the seed.
#[test]
fn bootstrap_deterministic() {
    let mut rng = TestRng::new(9);
    let a = rng.runs(16, 100.0, 0.02);
    let b = rng.runs(16, 101.0, 0.02);
    let r1 = bootstrap_ratio(&a, &b, 10_000, 0.95, 77).unwrap();
    let r2 = bootstrap_ratio(&a, &b, 10_000, 0.95, 77).unwrap();
    assert_eq!(r1, r2);
    let r3 = bootstrap_ratio(&a, &b, 10_000, 0.95, 78).unwrap();
    assert_eq!(r1.ratio, r3.ratio);
}

/// A set against itself: the ratio is 1, and the interval contains 1 (on
/// noisy data it also has nonzero width).
#[test]
fn bootstrap_self_contains_one() {
    for seed in 0..10 {
        let mut rng = TestRng::new(300 + seed);
        let a = rng.runs(20, 100.0, 0.015);
        let r = bootstrap_ratio(&a, &a, 10_000, 0.95, seed).unwrap();
        assert_eq!(r.ratio, 1.0);
        assert!(r.lo <= 1.0 && 1.0 <= r.hi, "seed {seed}: {r:?}");
        assert!(!r.excludes_one());
        assert!(r.lo < r.hi, "seed {seed}: a degenerate interval {r:?}");
    }
}

/// The documented `None` cases: an empty side, 0 resamples, confidence
/// outside (0, 1), median(a) zero.
#[test]
fn bootstrap_none_cases() {
    let a = [1.0, 2.0];
    assert!(bootstrap_ratio(&[], &a, 100, 0.95, 1).is_none());
    assert!(bootstrap_ratio(&a, &[], 100, 0.95, 1).is_none());
    assert!(bootstrap_ratio(&a, &a, 0, 0.95, 1).is_none());
    assert!(bootstrap_ratio(&a, &a, 100, 0.0, 1).is_none());
    assert!(bootstrap_ratio(&a, &a, 100, 1.0, 1).is_none());
    // Upper median of 0 0 5 is 0.
    assert!(bootstrap_ratio(&[0.0, 5.0, 0.0], &a, 100, 0.95, 1).is_none());
}

// ---------------------------------------------------------------------
// "Established"

/// The design's rule as the default.
#[test]
fn established_rule_defaults() {
    let r = EstablishedRule::default();
    assert_eq!(r.min_runs, 16);
    assert_eq!(r.confidence, 0.95);
    assert_eq!(r.resamples, 10_000);
    assert_eq!((r.band_lo, r.band_hi), (0.98, 1.02));
}

/// A/A: both builds' 16 run medians drawn from one distribution, center
/// 100, relative standard deviation 1.5% (the noise model of every test
/// below). Established in at most 5 of 100 seeded trials.
#[test]
fn established_a_a_rarely() {
    let rule = EstablishedRule::default();
    let mut count = 0;
    for trial in 0..100u64 {
        let mut rng = TestRng::new(40_000 + trial);
        let a = rng.runs(16, 100.0, 0.015);
        let b = rng.runs(16, 100.0, 0.015);
        let v = established(&a, &b, &rule);
        assert!(v.enough_runs);
        if v.established {
            count += 1;
        }
    }
    assert!(count <= 5, "A/A established in {count} of 100");
}

/// A 5% shift (B's center 105), 16 runs per side, relative standard
/// deviation 1.5% on each run median: established in at least 90 of 100
/// seeded trials.
#[test]
fn established_five_percent_shift() {
    let rule = EstablishedRule::default();
    let mut count = 0;
    for trial in 0..100u64 {
        let mut rng = TestRng::new(50_000 + trial);
        let a = rng.runs(16, 100.0, 0.015);
        let b = rng.runs(16, 105.0, 0.015);
        if established(&a, &b, &rule).established {
            count += 1;
        }
    }
    assert!(count >= 90, "5% shift established in {count} of 100");
}

/// Fewer than 16 runs for either build: never established, even with a
/// 10% shift on noise-free data (interval a point at 1.1, far from 1).
///
/// Mutation checked: dropping the minimum fails
/// `assert!(!v.established)` for 15 runs per side.
#[test]
fn established_needs_sixteen_runs() {
    let rule = EstablishedRule::default();
    for (na, nb) in [(15, 15), (15, 16), (16, 15), (1, 1)] {
        let a = vec![100.0; na];
        let b = vec![110.0; nb];
        let v = established(&a, &b, &rule);
        assert!(!v.enough_runs, "{na} {nb}");
        assert!(!v.established, "{na} {nb}");
    }
    // Sixteen each: established.
    let v = established(&[100.0; 16], &[110.0; 16], &rule);
    assert!(v.enough_runs && v.established);
}

/// A ratio inside 0.98 to 1.02 is never established, whatever the
/// interval: noise-free sets give a point interval at the ratio, which
/// excludes 1, yet ratios 1.015, 0.985 and the band's edges 1.02 = 102 /
/// 100 and 0.98 = 98 / 100 (correctly rounded divisions, equal to the f64
/// literals) are not established; 1.021 and 0.979 are.
///
/// Mutation checked: dropping the band fails
/// `assert_eq!(v.established, expect, "b = {bv}")` at b = 101.5, ratio
/// 1.015 (left `true`; the interval [1.015, 1.015] excludes 1).
#[test]
fn established_band() {
    let rule = EstablishedRule::default();
    let a = vec![100.0; 20];
    for (bv, expect) in [
        (101.5, false),
        (98.5, false),
        (102.0, false),
        (98.0, false),
        (102.1, true),
        (97.9, true),
    ] {
        let b = vec![bv; 20];
        let v = established(&a, &b, &rule);
        let iv = v.interval.unwrap();
        assert!(iv.excludes_one(), "{bv}: {iv:?}");
        assert_eq!(v.established, expect, "b = {bv}");
    }
    // Inside the band on noisy data with a narrow interval excluding 1:
    // 40 runs each, B 1.5% above A at 0.1% noise.
    let mut rng = TestRng::new(77);
    let a = rng.runs(40, 100.0, 0.001);
    let b = rng.runs(40, 101.5, 0.001);
    let v = established(&a, &b, &rule);
    assert!(v.interval.unwrap().excludes_one());
    assert!(!v.established);
}

/// The rule needs both parts: a ratio outside 0.98 to 1.02 is not
/// established while the 95% interval contains 1. Data by construction:
/// A's 16 run medians are 60, 65, ..., 135 (step 5, a spread of about 23%
/// relative standard deviation: population sd of 16 evenly spaced values
/// is 5 × sqrt((16² - 1) / 12) = 23.0, over a median of 100), whose upper
/// median (rank 8) is 100; B's are A's times 1.05 (then 0.95), upper
/// median 105 (95), ratio 1.05 (0.95), outside the band. Resampled
/// medians of so wide a set range over tens of percent, so the interval
/// contains 1; the test asserts both facts before the verdict, so it
/// cannot pass vacuously. Also with 20 runs a side.
///
/// Mutation checked: `established()` without `i.excludes_one() &&`
/// (established whenever there are enough runs and the ratio is outside
/// the band) fails `assert!(!v.established, ...)` at factor 1.05, n = 16.
#[test]
fn established_needs_interval_excluding_one() {
    let rule = EstablishedRule::default();
    for n in [16usize, 20] {
        let a: Vec<f64> = (0..n).map(|i| 60.0 + 5.0 * i as f64).collect();
        for factor in [1.05, 0.95] {
            let b: Vec<f64> = a.iter().map(|x| x * factor).collect();
            let v = established(&a, &b, &rule);
            assert!(v.enough_runs);
            let iv = v.interval.unwrap();
            assert!(
                iv.ratio < rule.band_lo || iv.ratio > rule.band_hi,
                "n {n} factor {factor}: ratio {} inside the band",
                iv.ratio
            );
            assert!(
                iv.lo <= 1.0 && 1.0 <= iv.hi && !iv.excludes_one(),
                "n {n} factor {factor}: interval {iv:?} excludes 1"
            );
            assert!(!v.established, "n {n} factor {factor}: established");
        }
    }
}

// ---------------------------------------------------------------------
// Fisher's exact test, one-sided ("greater")

/// C(n, k) exactly, in u128.
fn comb(n: u64, k: u64) -> u128 {
    if k > n {
        return 0;
    }
    let k = k.min(n - k);
    let mut c: u128 = 1;
    for i in 0..k {
        c = c * (n - i) as u128 / (i + 1) as u128;
    }
    c
}

/// The test's own one-sided p: sum over x from a to min(a+b, a+c) of
/// C(a+b, x) C(c+d, a+c-x) / C(n, a+c), in exact integers then divided.
fn my_fisher(a: u64, b: u64, c: u64, d: u64) -> f64 {
    let (r1, r2, c1) = (a + b, c + d, a + c);
    let n = r1 + r2;
    let num: u128 = (a..=r1.min(c1))
        .map(|x| comb(r1, x) * if c1 - x <= r2 { comb(r2, c1 - x) } else { 0 })
        .sum();
    num as f64 / comb(n, c1) as f64
}

/// The s4f2 comparison: runs with a slow scene, 3 of 36 for the old
/// binary (A) and 9 of 36 for the new (B). "B is slow more often", B's
/// row first: table (9, 27; 3, 33), n = 72, column sum 12. Terms x = 9 to
/// 12 of C(36, x) C(36, 12 - x): 672183019200 + 160137719280 +
/// 21628990656 + 1251677700 = 855201406836, over C(72, 12) =
/// 15363284301456, p = 0.0556653 (about 0.056).
///
/// Mutation checked: a two-sided p (summing both tails' tables no more
/// probable than the observed) fails the 0.0556653 assertion (two-sided
/// p is about 0.11).
#[test]
fn fisher_s4f2_reference() {
    let expect: f64 = 855_201_406_836.0 / 15_363_284_301_456.0;
    assert!((expect - 0.055_665_272_480_504).abs() < 1e-12);
    assert!((my_fisher(9, 27, 3, 33) - expect).abs() < 1e-15);
    let p = fisher_exact_greater(9, 27, 3, 33);
    assert!((p - expect).abs() < 1e-9, "p = {p}");
    // The other order asks whether A is slow more often: p is large,
    // 1 - P(x <= 2) where x counts A's slow runs out of the 12.
    let q = fisher_exact_greater(3, 33, 9, 27);
    assert!((q - my_fisher(3, 33, 9, 27)).abs() < 1e-9);
    assert!(q > 0.9, "q = {q}");
}

/// Small hand-computed table (2, 1; 0, 2): rows 3 and 2, first column 2,
/// n = 5. Tables with top-left at least 2: only x = 2, probability
/// C(3, 2) C(2, 0) / C(5, 2) = 3 × 1 / 10 = 0.3.
/// Fisher's tea table (3, 1; 1, 3): x = 3: C(4,3) C(4,1) / C(8,4) = 16/70;
/// x = 4: C(4,4) C(4,0) / 70 = 1/70; p = 17/70.
#[test]
fn fisher_small_tables() {
    assert!((fisher_exact_greater(2, 1, 0, 2) - 0.3).abs() < 1e-12);
    assert!((fisher_exact_greater(3, 1, 1, 3) - 17.0 / 70.0).abs() < 1e-12);
}

/// A zero cell. (5, 0; 0, 5): rows 5 and 5, first column 5, x = 5 only:
/// C(5,5) C(5,0) / C(10,5) = 1 / 252. (0, 10; 5, 5): x from 0, every
/// table counted, p = 1. (0, 0; 0, 0): the empty table gives 1.
#[test]
fn fisher_zero_cells() {
    assert!((fisher_exact_greater(5, 0, 0, 5) - 1.0 / 252.0).abs() < 1e-12);
    let p = fisher_exact_greater(0, 10, 5, 5);
    assert!((p - 1.0).abs() < 1e-12 && p <= 1.0, "p = {p}");
    assert_eq!(fisher_exact_greater(0, 0, 0, 0), 1.0);
}

/// A balanced table (5, 5; 5, 5): the observed x = 5 is the distribution's
/// center and it is symmetric (rows and column all 10 of 20), so
/// P(x >= 5) = 1/2 + P(x = 5)/2 >= 0.5. Also (18, 18; 18, 18).
#[test]
fn fisher_balanced() {
    for (a, b, c, d) in [(5, 5, 5, 5), (18, 18, 18, 18)] {
        let p = fisher_exact_greater(a, b, c, d);
        assert!(p >= 0.5, "p = {p}");
        assert!(p <= 1.0);
        assert!((p - my_fisher(a, b, c, d)).abs() < 1e-9);
    }
}
