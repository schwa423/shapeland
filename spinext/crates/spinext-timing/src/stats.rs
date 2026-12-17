// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The harness's statistics (design/009, "Measurement method"): medians
//! and quartiles in the upper convention, the median of run medians, slow
//! detection, the bootstrap interval of a ratio of medians, the
//! "established" rule, and Fisher's exact test.
//!
//! Every function is pure: data, thresholds and seeds are arguments, and
//! nothing reads the clock or the machine. Values are compared with
//! [`f64::total_cmp`], so a NaN sorts above every number (and a negative
//! NaN below); callers pass finite values.

/// The value at rank `floor(p * n)` of the `n` values sorted ascending
/// (0-based rank, clamped to `n - 1`), for `0 <= p <= 1`; `None` when
/// `values` is empty.
///
/// This is the upper convention the S4 reports use: `p = 0.5` gives the
/// upper median (with an even count, the upper of the two middle values),
/// and `p = 1` the maximum.
///
/// ```
/// use spinext_timing::stats::upper_quantile;
/// assert_eq!(upper_quantile(&[4.0, 1.0, 3.0, 2.0], 0.5), Some(3.0));
/// assert_eq!(upper_quantile(&[4.0, 1.0, 3.0, 2.0], 0.25), Some(2.0));
/// assert_eq!(upper_quantile(&[], 0.5), None);
/// ```
pub fn upper_quantile(values: &[f64], p: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    Some(v[rank(v.len(), p)])
}

/// The 0-based rank `floor(p * n)`, clamped to `0..n`.
fn rank(n: usize, p: f64) -> usize {
    let r = (p * n as f64).floor();
    if r <= 0.0 { 0 } else { (r as usize).min(n - 1) }
}

/// The upper median: [`upper_quantile`] at `p = 0.5`, that is the value at
/// 0-based rank `n / 2` of the sorted values (with an even count, the upper
/// of the two middle values); `None` when `values` is empty. This is the
/// `median` of `spinext-metal`'s `stage_timing` example.
///
/// ```
/// use spinext_timing::stats::median;
/// assert_eq!(median(&[5.0, 1.0, 3.0]), Some(3.0));
/// assert_eq!(median(&[1.0, 2.0]), Some(2.0));
/// ```
pub fn median(values: &[f64]) -> Option<f64> {
    upper_quantile(values, 0.5)
}

/// First quartile, median and third quartile in the upper convention:
/// [`upper_quantile`] at `p` = 0.25, 0.5 and 0.75, that is the sorted
/// values at 0-based ranks `floor(n / 4)`, `floor(n / 2)` and
/// `floor(3n / 4)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quartiles {
    /// The value at rank `floor(n / 4)`.
    pub q1: f64,
    /// The value at rank `floor(n / 2)` (the upper median).
    pub median: f64,
    /// The value at rank `floor(3n / 4)`.
    pub q3: f64,
}

/// The [`Quartiles`] of `values`; `None` when `values` is empty.
///
/// ```
/// use spinext_timing::stats::{quartiles, Quartiles};
/// let q = quartiles(&[8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0]).unwrap();
/// assert_eq!(q, Quartiles { q1: 3.0, median: 5.0, q3: 7.0 });
/// ```
pub fn quartiles(values: &[f64]) -> Option<Quartiles> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some(Quartiles {
        q1: v[rank(n, 0.25)],
        median: v[rank(n, 0.5)],
        q3: v[rank(n, 0.75)],
    })
}

/// Each run's [`median`], in the order of `runs`; an empty run gives no
/// entry (it is skipped, not counted as a run).
pub fn run_medians(runs: &[Vec<f64>]) -> Vec<f64> {
    runs.iter().filter_map(|r| median(r)).collect()
}

/// The median of run medians: the [`median`] of [`run_medians`]`(runs)`;
/// `None` when no run has a sample. This is the figure a row reports.
///
/// ```
/// use spinext_timing::stats::median_of_medians;
/// let runs = vec![vec![1.0, 2.0, 3.0], vec![10.0], vec![4.0, 5.0]];
/// // Run medians 2, 10, 5; their upper median is 5.
/// assert_eq!(median_of_medians(&runs), Some(5.0));
/// ```
pub fn median_of_medians(runs: &[Vec<f64>]) -> Option<f64> {
    median(&run_medians(runs))
}

/// The pooled median: the [`median`] of every sample of every run taken
/// together; `None` when there is no sample.
///
/// ```
/// use spinext_timing::stats::pooled_median;
/// let runs = vec![vec![1.0, 2.0, 3.0], vec![10.0], vec![4.0, 5.0]];
/// assert_eq!(pooled_median(&runs), Some(4.0));
/// ```
pub fn pooled_median(runs: &[Vec<f64>]) -> Option<f64> {
    let all: Vec<f64> = runs.iter().flatten().copied().collect();
    median(&all)
}

/// The slow-detection thresholds (design/009, "Measurement method"),
/// written into each file's header.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlowThresholds {
    /// A run's row is slow when its run median is above `row` times the
    /// row's reference. Default 1.25 (s4f2's threshold).
    pub row: f64,
    /// A scene is slow in a run when its rasterize chain's sum is above
    /// `chain` times that sum's reference. Default 1.4 (s4f2's rule).
    pub chain: f64,
}

impl Default for SlowThresholds {
    fn default() -> Self {
        SlowThresholds {
            row: 1.25,
            chain: 1.4,
        }
    }
}

/// Slow flags for one row (or one scene's chain sum) over a set of runs.
///
/// `values[i]` is run `i`'s value for the row (its run median, or the
/// scene's chain sum). The reference is the [`median`] of `values` (the
/// median of the row's run medians over the whole set summarized), and run
/// `i` is slow when `values[i] > threshold * reference`, strictly. Pass
/// [`SlowThresholds::row`] for a row and [`SlowThresholds::chain`] for a
/// chain sum. `None` when `values` is empty.
///
/// ```
/// use spinext_timing::stats::slow_flags;
/// // Reference: the upper median 10; slow above 12.5.
/// let flags = slow_flags(&[10.0, 9.0, 12.5, 30.0], 1.25).unwrap();
/// assert_eq!(flags, vec![false, false, false, true]);
/// ```
pub fn slow_flags(values: &[f64], threshold: f64) -> Option<Vec<bool>> {
    let reference = median(values)?;
    Some(values.iter().map(|&v| v > threshold * reference).collect())
}

/// The share of runs that are slow: the number of `true` entries of
/// [`slow_flags`]`(values, threshold)` divided by `values.len()`; `None`
/// when `values` is empty.
pub fn slow_share(values: &[f64], threshold: f64) -> Option<f64> {
    let flags = slow_flags(values, threshold)?;
    Some(flags.iter().filter(|&&s| s).count() as f64 / flags.len() as f64)
}

/// A small deterministic generator, SplitMix64 (Steele, Lea and Flood,
/// 2014): the state advances by `0x9E3779B97F4A7C15` per draw and each
/// output is the state passed through SplitMix64's finalizer. It is used
/// for resampling only; it is not a cryptographic generator.
#[derive(Clone, Debug)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// A generator whose first state is `seed`.
    pub fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }

    /// The next 64-bit output.
    ///
    /// ```
    /// use spinext_timing::stats::SplitMix64;
    /// // SplitMix64's reference output for seed 0.
    /// assert_eq!(SplitMix64::new(0).next_u64(), 0xE220A8397B1DCDAF);
    /// ```
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `0..n` for `n > 0`: the high 64 bits of the 128-bit
    /// product of [`next_u64`](Self::next_u64) and `n` (multiply-shift;
    /// its bias is below `n / 2^64`). Panics when `n` is 0.
    pub fn below(&mut self, n: usize) -> usize {
        assert!(n > 0, "SplitMix64::below(0)");
        ((self.next_u64() as u128 * n as u128) >> 64) as usize
    }
}

/// A ratio of medians with its bootstrap interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RatioInterval {
    /// `median(b) / median(a)` on the data as given.
    pub ratio: f64,
    /// The interval's lower end.
    pub lo: f64,
    /// The interval's upper end.
    pub hi: f64,
}

impl RatioInterval {
    /// Whether the closed interval `[lo, hi]` excludes 1: `lo > 1` or
    /// `hi < 1`.
    pub fn excludes_one(&self) -> bool {
        self.lo > 1.0 || self.hi < 1.0
    }
}

/// The percentile bootstrap interval of the ratio of medians
/// `median(b) / median(a)` (B over A), resampling runs.
///
/// `a` and `b` hold one value per run (each run's median of the row).
/// With a [`SplitMix64`] seeded with `seed`, each of `resamples`
/// replicates draws `a.len()` values from `a` with replacement, then
/// `b.len()` values from `b` with replacement (each draw an index from
/// [`SplitMix64::below`]), and computes the ratio of their [`median`]s.
/// With the replicates sorted ascending and `alpha = 1 - confidence`,
/// `lo` is the replicate at 0-based rank `floor(resamples * alpha / 2)`
/// and `hi` the one at rank `ceil(resamples * (1 - alpha / 2)) - 1`
/// (both clamped to the replicates); for 10,000 resamples at 95%, ranks
/// 250 and 9,749.
///
/// `None` when `a` or `b` is empty, `resamples` is 0, `confidence` is not
/// inside `(0, 1)`, or `median(a)` is 0.
///
/// ```
/// use spinext_timing::stats::bootstrap_ratio;
/// let a = [10.0, 10.0, 10.0, 10.0];
/// let b = [11.0, 11.0, 11.0, 11.0];
/// let r = bootstrap_ratio(&a, &b, 1000, 0.95, 7).unwrap();
/// assert!((r.ratio - 1.1).abs() < 1e-12 && r.lo == r.ratio && r.hi == r.ratio);
/// ```
pub fn bootstrap_ratio(
    a: &[f64],
    b: &[f64],
    resamples: usize,
    confidence: f64,
    seed: u64,
) -> Option<RatioInterval> {
    if a.is_empty() || b.is_empty() || resamples == 0 || !(confidence > 0.0 && confidence < 1.0) {
        return None;
    }
    let ma = median(a)?;
    let mb = median(b)?;
    if ma == 0.0 {
        return None;
    }
    let mut rng = SplitMix64::new(seed);
    let mut ra = vec![0.0; a.len()];
    let mut rb = vec![0.0; b.len()];
    let mut reps = Vec::with_capacity(resamples);
    for _ in 0..resamples {
        for x in ra.iter_mut() {
            *x = a[rng.below(a.len())];
        }
        for x in rb.iter_mut() {
            *x = b[rng.below(b.len())];
        }
        let (ma, mb) = (median(&ra)?, median(&rb)?);
        reps.push(mb / ma);
    }
    reps.sort_by(f64::total_cmp);
    let alpha = 1.0 - confidence;
    let n = resamples as f64;
    let lo_rank = ((n * alpha / 2.0).floor() as usize).min(resamples - 1);
    let hi_rank = ((n * (1.0 - alpha / 2.0)).ceil() as usize)
        .saturating_sub(1)
        .min(resamples - 1);
    Some(RatioInterval {
        ratio: mb / ma,
        lo: reps[lo_rank],
        hi: reps[hi_rank],
    })
}

/// The rule by which a difference in a row is established (design/009,
/// "Measurement method"), written into each file's header.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EstablishedRule {
    /// The fewest runs each build must have. Default 16.
    pub min_runs: usize,
    /// The bootstrap interval's confidence. Default 0.95.
    pub confidence: f64,
    /// Bootstrap replicates. Default 10,000.
    pub resamples: usize,
    /// The bootstrap's seed. Default 1.
    pub seed: u64,
    /// The ratio must be below this. Default 0.98.
    pub band_lo: f64,
    /// Or above this. Default 1.02.
    pub band_hi: f64,
}

impl Default for EstablishedRule {
    fn default() -> Self {
        EstablishedRule {
            min_runs: 16,
            confidence: 0.95,
            resamples: 10_000,
            seed: 1,
            band_lo: 0.98,
            band_hi: 1.02,
        }
    }
}

/// The verdict of [`established`] on one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    /// The ratio and its interval; `None` when [`bootstrap_ratio`] gave
    /// none.
    pub interval: Option<RatioInterval>,
    /// Whether both builds have at least `min_runs` runs.
    pub enough_runs: bool,
    /// Whether the difference is established.
    pub established: bool,
}

/// Whether the difference of a row between builds A and B is established:
/// `a` and `b` hold one run median per run; it is when `a.len()` and
/// `b.len()` are both at least `rule.min_runs`, the [`bootstrap_ratio`]
/// interval (with `rule`'s resamples, confidence and seed) excludes 1,
/// and the ratio is below `rule.band_lo` or above `rule.band_hi`.
///
/// ```
/// use spinext_timing::stats::{established, EstablishedRule};
/// let a: Vec<f64> = (0..16).map(|i| 100.0 + (i % 4) as f64).collect();
/// let b: Vec<f64> = a.iter().map(|x| x * 1.10).collect();
/// assert!(established(&a, &b, &EstablishedRule::default()).established);
/// assert!(!established(&a, &a, &EstablishedRule::default()).established);
/// ```
pub fn established(a: &[f64], b: &[f64], rule: &EstablishedRule) -> Verdict {
    let enough_runs = a.len() >= rule.min_runs && b.len() >= rule.min_runs;
    let interval = bootstrap_ratio(a, b, rule.resamples, rule.confidence, rule.seed);
    let established = enough_runs
        && interval.is_some_and(|i| {
            i.excludes_one() && (i.ratio < rule.band_lo || i.ratio > rule.band_hi)
        });
    Verdict {
        interval,
        enough_runs,
        established,
    }
}

/// `ln(n!)` for `0..=n`, by summing logarithms.
fn ln_factorials(n: u64) -> Vec<f64> {
    let mut t = Vec::with_capacity(n as usize + 1);
    let mut acc = 0.0f64;
    t.push(0.0);
    for i in 1..=n {
        acc += (i as f64).ln();
        t.push(acc);
    }
    t
}

/// Fisher's exact test, one-sided, on the 2 × 2 table
///
/// ```text
///            slow   not slow
/// build A     a        b
/// build B     c        d
/// ```
///
/// The p-value of the alternative that `a` is large given the margins:
/// the sum, over every table with the same row and column sums whose
/// top-left cell is at least `a`, of the hypergeometric probability
/// `C(a+b, x) C(c+d, a+c-x) / C(n, a+c)`, `n = a+b+c+d` (scipy's
/// `fisher_exact` with `alternative="greater"`). For "B is slow more often
/// than A", pass B's row first. The result is clamped to at most 1; an
/// empty table gives 1.
///
/// ```
/// use spinext_timing::stats::fisher_exact_greater;
/// // Fisher's tea-tasting table: p = 17/70.
/// let p = fisher_exact_greater(3, 1, 1, 3);
/// assert!((p - 17.0 / 70.0).abs() < 1e-12);
/// ```
pub fn fisher_exact_greater(a: u64, b: u64, c: u64, d: u64) -> f64 {
    let n = a + b + c + d;
    if n == 0 {
        return 1.0;
    }
    let lf = ln_factorials(n);
    let r1 = a + b;
    let r2 = c + d;
    let c1 = a + c;
    let ln_c = |n: u64, k: u64| lf[n as usize] - lf[k as usize] - lf[(n - k) as usize];
    let denom = ln_c(n, c1);
    let hi = r1.min(c1);
    let mut p = 0.0;
    for x in a..=hi {
        // The other cells must be nonnegative: c1 - x <= r2.
        if c1 - x > r2 {
            continue;
        }
        p += (ln_c(r1, x) + ln_c(r2, c1 - x) - denom).exp();
    }
    p.min(1.0)
}
