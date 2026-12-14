// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The test suite every sorter must pass (design/004, "Testing plan").
//!
//! [`run`] takes a [`SorterUnderTest`] and returns a [`Report`] of
//! [`Failure`]s as data; it does not panic on a failure. Every case
//! compares the sorted keys with [`sort_reference`] key for key, and the
//! guard keys after the count in both buffers with their values before
//! the sort. Each [`Check`] has a name, and each failure names its check,
//! its [`Case`] (kind, size, `lo`, distribution, seed) and what differed,
//! with the first differing index and both values.
//!
//! The cases, in the order they run:
//!
//! 1. reuse, on the sorter's first use: three sorts of different counts
//!    and bit ranges, then the first again;
//! 2. direct sorts over every size of [`sizes`], every `lo` of [`LOS`]
//!    and every [`Distribution`];
//! 3. stability: keys that tie on the sorted bits carry their input index
//!    in the bits below `lo`;
//! 4. indirect sorts with a count of zero, ordinary counts, and counts
//!    above the caller's maximum;
//! 5. invalid arguments, each of which must be rejected with its
//!    [`SortError`] and leave both buffers unchanged.

use crate::{MAX_COUNT, ResultBuffer, SortError, SortedBits, sort_reference};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A sorter the suite can test: the Metal sorter, or a CPU sorter.
///
/// Buffers are CPU slices. A GPU implementation copies them to its own
/// buffers, sorts, and copies both back, so the suite sees everything the
/// sort wrote. Both buffers may be longer than the count; keys at and
/// after the count must not change.
pub trait SorterUnderTest {
    /// The keys one block holds; the suite chooses sizes around it.
    fn block_size(&self) -> usize;

    /// The most keys one sort may take, at most [`MAX_COUNT`]. Cases
    /// above it are skipped and counted in [`Report::skipped`].
    fn max_count(&self) -> usize;

    /// Sorts `a[..count]` on bits `lo` to 63, using `b` as scratch, and
    /// returns the buffer holding the result. The arguments are checked
    /// as [`crate::check_direct`] checks them, and an invalid one returns its
    /// error with both buffers unchanged.
    fn sort(
        &mut self,
        a: &mut [u64],
        b: &mut [u64],
        count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError>;

    /// As [`sort`](Self::sort), with the count read as the GPU reads it:
    /// a little-endian `u32` at byte `count_offset` of `count_source`
    /// (see [`crate::read_count`]), clamped to `max_count`. Both buffers
    /// hold at least `max_count` keys. The arguments are checked as
    /// [`crate::check_indirect`] checks them.
    fn sort_indirect(
        &mut self,
        a: &mut [u64],
        b: &mut [u64],
        count_source: &[u8],
        count_offset: usize,
        max_count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError>;

    /// Whether the sorter has an indirect form. A sorter without one has
    /// its indirect cases skipped and counted under
    /// [`SkipReason::NoIndirectForm`]; its
    /// [`sort_indirect`](Self::sort_indirect) is still called with invalid
    /// arguments, which it must reject.
    fn has_indirect(&self) -> bool {
        true
    }
}

/// The lowest sorted bits tested: every width class of the top digit,
/// and both result buffers.
pub const LOS: [u32; 8] = [0, 1, 7, 8, 28, 29, 56, 63];

/// The largest size the suite sorts.
pub const LARGE_SIZE: usize = 1 << 20;

/// "Several blocks" in [`sizes`].
pub const SEVERAL_BLOCKS: usize = 5;

/// Failures kept per check; further failures of that check are counted
/// in [`Report::dropped`].
pub const FAILURES_KEPT_PER_CHECK: usize = 8;

/// Guard keys after the count in each buffer, beyond one block.
const EXTRA_GUARDS: usize = 8;

const BASE_SEED: u64 = 0x5350_494e_4558_5431;

/// The sizes tested for a block size: 0, 1, 2; one below, at and one
/// above one block and [`SEVERAL_BLOCKS`] blocks; and [`LARGE_SIZE`].
/// Ascending, without repeats.
pub fn sizes(block_size: usize) -> Vec<usize> {
    let b = block_size.max(1);
    let k = SEVERAL_BLOCKS * b;
    let set: BTreeSet<usize> = [0, 1, 2, b - 1, b, b + 1, k - 1, k, k + 1, LARGE_SIZE]
        .into_iter()
        .collect();
    set.into_iter().collect()
}

/// A seeded generator (SplitMix64), so the suite needs no dependency.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// A generator started from `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value below `n`, which must not be zero.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

/// A key distribution. Every one is generated from a seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Distribution {
    /// Every bit random.
    Uniform,
    /// One random key repeated.
    AllEqual,
    /// Uniform keys in ascending order.
    Sorted,
    /// Uniform keys in descending order.
    Reversed,
    /// Five distinct values in bits `lo` to 63; the bits below `lo`
    /// random.
    FewDistinct,
    /// Keys laid out as Spinel's composition keys (Y 9, X 9, layer 18,
    /// prefix flag 1 and block id 27 bits, most significant first), with
    /// the tiles clustered around a few points and few layers.
    SpinelLike,
}

impl Distribution {
    /// Every distribution.
    pub const ALL: [Self; 6] = [
        Self::Uniform,
        Self::AllEqual,
        Self::Sorted,
        Self::Reversed,
        Self::FewDistinct,
        Self::SpinelLike,
    ];

    /// The distribution's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Uniform => "uniform",
            Self::AllEqual => "all_equal",
            Self::Sorted => "sorted",
            Self::Reversed => "reversed",
            Self::FewDistinct => "few_distinct",
            Self::SpinelLike => "spinel_like",
        }
    }
}

fn low_mask(lo: u32) -> u64 {
    if lo == 0 { 0 } else { u64::MAX >> (64 - lo) }
}

/// `count` keys of `distribution` for sorts from bit `lo`, from `seed`.
pub fn generate(distribution: Distribution, count: usize, lo: u32, seed: u64) -> Vec<u64> {
    let mut rng = Rng::new(seed);
    match distribution {
        Distribution::Uniform => (0..count).map(|_| rng.next_u64()).collect(),
        Distribution::AllEqual => vec![rng.next_u64(); count],
        Distribution::Sorted => {
            let mut keys: Vec<u64> = (0..count).map(|_| rng.next_u64()).collect();
            keys.sort_unstable();
            keys
        }
        Distribution::Reversed => {
            let mut keys: Vec<u64> = (0..count).map(|_| rng.next_u64()).collect();
            keys.sort_unstable_by(|x, y| y.cmp(x));
            keys
        }
        Distribution::FewDistinct => {
            let low = low_mask(lo);
            let highs: Vec<u64> = (0..5).map(|_| rng.next_u64() & !low).collect();
            (0..count)
                .map(|_| highs[rng.below(5) as usize] | (rng.next_u64() & low))
                .collect()
        }
        Distribution::SpinelLike => {
            let centres: Vec<(u64, u64)> =
                (0..4).map(|_| (rng.below(512), rng.below(512))).collect();
            (0..count)
                .map(|_| {
                    let (cx, cy) = centres[rng.below(4) as usize];
                    let x = (cx + rng.below(17)).saturating_sub(8).min(511);
                    let y = (cy + rng.below(17)).saturating_sub(8).min(511);
                    let layer = rng.below(16);
                    let prefix = rng.below(2);
                    let block_id = rng.next_u64() & ((1 << 27) - 1);
                    (y << 55) | (x << 46) | (layer << 28) | (prefix << 27) | block_id
                })
                .collect()
        }
    }
}

/// An odd multiplier that scatters input indices over the bits below
/// `lo` in stability keys, so that a sort comparing those bits disturbs
/// the order of ties.
const INDEX_MULTIPLIER: u64 = 0x9e37_79b9_7f4a_7c15;

fn index_multiplier_inverse() -> u64 {
    // Newton's iteration for an inverse modulo 2^64: each step doubles
    // the number of correct low bits, from 3 bits for any odd number.
    let mut inv = INDEX_MULTIPLIER;
    for _ in 0..6 {
        inv = inv.wrapping_mul(2u64.wrapping_sub(INDEX_MULTIPLIER.wrapping_mul(inv)));
    }
    inv
}

/// Whether stability keys of `count` keys fit below `lo`: every input
/// index must have its own value in `lo` bits.
pub fn stability_fits(count: usize, lo: u32) -> bool {
    count >= 2 && (count as u128) <= (1u128 << lo)
}

/// `count` keys whose bits from `lo` up take one of three values, so
/// that many tie, and whose bits below `lo` encode the key's input index
/// (multiplied by an odd constant modulo 2^lo). Needs
/// [`stability_fits`].
pub fn stability_keys(count: usize, lo: u32, seed: u64) -> Vec<u64> {
    let mut rng = Rng::new(seed);
    let low = low_mask(lo);
    let highs: Vec<u64> = (0..3).map(|_| rng.next_u64() & !low).collect();
    (0..count as u64)
        .map(|i| highs[rng.below(3) as usize] | (i.wrapping_mul(INDEX_MULTIPLIER) & low))
        .collect()
}

/// The input index a stability key carries.
pub fn stability_index(key: u64, lo: u32) -> u64 {
    key.wrapping_mul(index_multiplier_inverse()) & low_mask(lo)
}

/// A named check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    /// A sort with valid arguments returned an error.
    SortSucceeds,
    /// The reported result buffer is the one the pass count names.
    ResultBuffer,
    /// A direct or stability case's sorted keys equal the oracle's.
    MatchesReference,
    /// Keys that tie on the sorted bits keep their input order.
    Stable,
    /// Buffer `A` is unchanged from the count on.
    GuardA,
    /// Buffer `B` is unchanged from the count on.
    GuardB,
    /// Each sort of a sequence of different counts and bit ranges on one
    /// sorter equals the oracle's.
    ReuseSequence,
    /// The same sort run again on the same sorter leaves both buffers as
    /// the first run did.
    ReuseRepeat,
    /// An indirect sort whose count reads zero changes neither buffer.
    IndirectZero,
    /// An indirect sort whose count reads 1 to the maximum sorts that
    /// many keys, as the oracle does.
    IndirectOrdinary,
    /// An indirect sort whose count reads above the maximum sorts
    /// exactly the maximum, as the oracle does.
    IndirectClamp,
    /// An invalid argument is rejected with its error, and both buffers
    /// are unchanged.
    RejectsBadArguments,
}

impl Check {
    /// The check's name in reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::SortSucceeds => "sort_succeeds",
            Self::ResultBuffer => "result_buffer",
            Self::MatchesReference => "matches_reference",
            Self::Stable => "stable",
            Self::GuardA => "guard_a",
            Self::GuardB => "guard_b",
            Self::ReuseSequence => "reuse_sequence",
            Self::ReuseRepeat => "reuse_repeat",
            Self::IndirectZero => "indirect_zero",
            Self::IndirectOrdinary => "indirect_ordinary",
            Self::IndirectClamp => "indirect_clamp",
            Self::RejectsBadArguments => "rejects_bad_arguments",
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What a case runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseKind {
    /// A direct sort.
    Direct,
    /// A direct sort of [`stability_keys`].
    Stability,
    /// Step `step` (from 0) of the reuse sequence.
    Reuse {
        /// The step.
        step: usize,
    },
    /// An indirect sort.
    Indirect {
        /// The maximum count given by the caller.
        max_count: usize,
        /// The count the sorter reads.
        count_read: u32,
    },
    /// A call with an invalid argument.
    BadArguments {
        /// Which argument is invalid.
        what: &'static str,
    },
}

/// One case: what was sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Case {
    /// What the case runs.
    pub kind: CaseKind,
    /// The count (for an indirect sort, the count sorted after clamping).
    pub size: usize,
    /// The lowest sorted bit.
    pub lo: u32,
    /// The key distribution; `None` for stability keys.
    pub distribution: Option<Distribution>,
    /// The seed of the keys, the guards and the scratch contents.
    pub seed: u64,
}

impl fmt::Display for Case {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            CaseKind::Direct => f.write_str("direct")?,
            CaseKind::Stability => f.write_str("stability")?,
            CaseKind::Reuse { step } => write!(f, "reuse step {step}")?,
            CaseKind::Indirect {
                max_count,
                count_read,
            } => write!(f, "indirect (max {max_count}, read {count_read})")?,
            CaseKind::BadArguments { what } => write!(f, "bad arguments ({what})")?,
        }
        let dist = self
            .distribution
            .map_or("stability_keys", Distribution::name);
        write!(
            f,
            ", size {}, lo {}, {}, seed {:#018x}",
            self.size, self.lo, dist, self.seed
        )
    }
}

/// What differed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// The sort returned an error.
    SortFailed(SortError),
    /// The sorter reported the other buffer.
    WrongResultBuffer {
        /// The buffer the pass count names.
        expected: ResultBuffer,
        /// The buffer the sorter reported.
        reported: ResultBuffer,
    },
    /// The first index at which a buffer differs from what was expected.
    Differs {
        /// The buffer compared.
        buffer: ResultBuffer,
        /// The first differing index.
        index: usize,
        /// The key expected there.
        expected: u64,
        /// The key found there.
        actual: u64,
    },
    /// Output keys `index - 1` and `index` tie on the sorted bits, but
    /// their input indices are not ascending.
    TieOutOfOrder {
        /// The output index of the second key.
        index: usize,
        /// The input index of output key `index - 1`.
        earlier: u64,
        /// The input index of output key `index`.
        later: u64,
    },
    /// An invalid argument was not rejected as expected.
    NotRejected {
        /// The error expected.
        expected: SortError,
        /// What the sorter returned.
        got: Result<ResultBuffer, SortError>,
    },
}

impl fmt::Display for Detail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::SortFailed(e) => write!(f, "sort returned an error: {e}"),
            Self::WrongResultBuffer { expected, reported } => {
                write!(f, "reported buffer {reported}, expected {expected}")
            }
            Self::Differs {
                buffer,
                index,
                expected,
                actual,
            } => write!(
                f,
                "{buffer}[{index}] is {actual:#018x}, expected {expected:#018x}"
            ),
            Self::TieOutOfOrder {
                index,
                earlier,
                later,
            } => write!(
                f,
                "tied keys at output {} and {index} have input indices {earlier} then {later}",
                index - 1
            ),
            Self::NotRejected { expected, got } => {
                write!(f, "expected error \"{expected}\", got {got:?}")
            }
        }
    }
}

/// One failed check on one case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The check.
    pub check: Check,
    /// The case.
    pub case: Case,
    /// What differed.
    pub detail: Detail,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.check, self.case, self.detail)
    }
}

/// Why cases were skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkipReason {
    /// The size is above the sorter's maximum count.
    AboveMaximum {
        /// The sorter's maximum count.
        maximum: usize,
    },
    /// An indirect case, and the sorter has no indirect form.
    NoIndirectForm,
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AboveMaximum { maximum } => {
                write!(f, "size above the sorter's maximum count {maximum}")
            }
            Self::NoIndirectForm => {
                f.write_str("indirect case, and the sorter has no indirect form")
            }
        }
    }
}

/// The suite's result.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Failures, at most [`FAILURES_KEPT_PER_CHECK`] per check, in the
    /// order found.
    pub failures: Vec<Failure>,
    /// Failures not kept, per check.
    pub dropped: BTreeMap<Check, usize>,
    /// Cases run.
    pub cases_run: usize,
    /// Cases skipped, per reason.
    pub skipped: BTreeMap<SkipReason, usize>,
}

impl Report {
    /// Whether no check failed.
    pub fn passed(&self) -> bool {
        self.failures.is_empty() && self.dropped.is_empty()
    }

    /// The checks that failed at least once.
    pub fn failed_checks(&self) -> BTreeSet<Check> {
        self.failures
            .iter()
            .map(|f| f.check)
            .chain(self.dropped.keys().copied())
            .collect()
    }

    /// Records a failure, or counts it as dropped if its check already
    /// has [`FAILURES_KEPT_PER_CHECK`] failures kept. The cap is per
    /// check, so one check's failures never displace another's.
    pub fn record(&mut self, failure: Failure) {
        let kept = self
            .failures
            .iter()
            .filter(|f| f.check == failure.check)
            .count();
        if kept < FAILURES_KEPT_PER_CHECK {
            self.failures.push(failure);
        } else {
            *self.dropped.entry(failure.check).or_default() += 1;
        }
    }

    fn fail(&mut self, check: Check, case: Case, detail: Detail) {
        self.record(Failure {
            check,
            case,
            detail,
        });
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let total: usize = self.failures.len() + self.dropped.values().sum::<usize>();
        writeln!(
            f,
            "{} cases run, {} failures ({} kept)",
            self.cases_run,
            total,
            self.failures.len()
        )?;
        for (reason, n) in &self.skipped {
            writeln!(f, "skipped {n} cases: {reason}")?;
        }
        for failure in &self.failures {
            writeln!(f, "FAIL {failure}")?;
        }
        for (check, n) in &self.dropped {
            writeln!(f, "dropped {n} further failures of {check}")?;
        }
        Ok(())
    }
}

/// Runs the whole suite on `sorter`, which should be newly created: the
/// reuse cases run first, on its first use.
pub fn run(sorter: &mut dyn SorterUnderTest) -> Report {
    let mut suite = Suite {
        block: sorter.block_size().max(1),
        maximum: sorter.max_count().min(MAX_COUNT),
        report: Report::default(),
    };
    suite.reuse(sorter);
    suite.direct(sorter);
    suite.stability(sorter);
    suite.indirect(sorter);
    suite.bad_arguments(sorter);
    suite.report
}

struct Suite {
    block: usize,
    maximum: usize,
    report: Report,
}

/// The buffers of one sort, before and after.
struct Buffers {
    a: Vec<u64>,
    b: Vec<u64>,
    a_before: Vec<u64>,
    b_before: Vec<u64>,
}

impl Buffers {
    /// `A` holds `keys` then `guards` keys; `B` holds random scratch
    /// contents then `guards` keys. All from `seed`.
    fn new(keys: Vec<u64>, guards: usize, seed: u64) -> Self {
        let mut rng = Rng::new(seed ^ 0x6775_6172_6473);
        let mut a = keys;
        let n = a.len();
        a.extend((0..guards).map(|_| rng.next_u64()));
        let b: Vec<u64> = (0..n + guards).map(|_| rng.next_u64()).collect();
        Self {
            a_before: a.clone(),
            b_before: b.clone(),
            a,
            b,
        }
    }

    fn get(&self, which: ResultBuffer) -> &[u64] {
        match which {
            ResultBuffer::A => &self.a,
            ResultBuffer::B => &self.b,
        }
    }
}

fn first_difference(actual: &[u64], expected: &[u64]) -> Option<(usize, u64, u64)> {
    if let Some(i) = actual.iter().zip(expected).position(|(x, y)| x != y) {
        return Some((i, expected[i], actual[i]));
    }
    // Equal over the shorter length: a length difference is reported at
    // the first index one of them lacks, with 0 for the missing key.
    if actual.len() != expected.len() {
        let i = actual.len().min(expected.len());
        return Some((
            i,
            expected.get(i).copied().unwrap_or(0),
            actual.get(i).copied().unwrap_or(0),
        ));
    }
    None
}

fn case_seed(tag: u64, size: usize, lo: u32, extra: u64) -> u64 {
    let mut rng = Rng::new(BASE_SEED ^ (tag << 56) ^ ((size as u64) << 16) ^ ((lo as u64) << 8));
    rng.next_u64() ^ extra.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

impl Suite {
    fn guards(&self) -> usize {
        self.block + EXTRA_GUARDS
    }

    fn fail(&mut self, check: Check, case: Case, detail: Detail) {
        self.report.fail(check, case, detail);
    }

    /// Compares `buffers` after a sort of `count` keys with `expected`:
    /// the result buffer (check `compare`), the reported buffer, and the
    /// keys from `count` on in both buffers. Returns whether the sort
    /// succeeded.
    fn check_sorted(
        &mut self,
        case: Case,
        compare: Check,
        result: Result<ResultBuffer, SortError>,
        buffers: &Buffers,
        count: usize,
        expected: &[u64],
    ) -> bool {
        let reported = match result {
            Ok(r) => r,
            Err(e) => {
                self.fail(Check::SortSucceeds, case, Detail::SortFailed(e));
                return false;
            }
        };
        if let Ok(bits) = SortedBits::new(case.lo)
            && reported != bits.result_buffer()
        {
            self.fail(
                Check::ResultBuffer,
                case,
                Detail::WrongResultBuffer {
                    expected: bits.result_buffer(),
                    reported,
                },
            );
        }
        if let Some((index, e, actual)) =
            first_difference(&buffers.get(reported)[..count], expected)
        {
            self.fail(
                compare,
                case,
                Detail::Differs {
                    buffer: reported,
                    index,
                    expected: e,
                    actual,
                },
            );
        }
        for (check, which, after, before) in [
            (
                Check::GuardA,
                ResultBuffer::A,
                &buffers.a,
                &buffers.a_before,
            ),
            (
                Check::GuardB,
                ResultBuffer::B,
                &buffers.b,
                &buffers.b_before,
            ),
        ] {
            if let Some((i, e, actual)) = first_difference(&after[count..], &before[count..]) {
                self.fail(
                    check,
                    case,
                    Detail::Differs {
                        buffer: which,
                        index: count + i,
                        expected: e,
                        actual,
                    },
                );
            }
        }
        true
    }

    /// Runs one direct sort of `keys` and checks it. Returns the buffers
    /// after the sort.
    fn direct_case(
        &mut self,
        sorter: &mut dyn SorterUnderTest,
        case: Case,
        compare: Check,
        keys: Vec<u64>,
    ) -> Buffers {
        self.report.cases_run += 1;
        let count = keys.len();
        let mut expected = keys.clone();
        sort_reference(&mut expected, case.lo);
        let mut buffers = Buffers::new(keys, self.guards(), case.seed);
        let result = sorter.sort(&mut buffers.a, &mut buffers.b, count, case.lo);
        self.check_sorted(case, compare, result, &buffers, count, &expected);
        buffers
    }

    fn reuse(&mut self, sorter: &mut dyn SorterUnderTest) {
        let b = self.block;
        let steps = [
            (SEVERAL_BLOCKS * b + 1, 28, Distribution::Uniform),
            (b.saturating_sub(1).max(2), 1, Distribution::SpinelLike),
            (2 * b + 3, 63, Distribution::FewDistinct),
            (SEVERAL_BLOCKS * b + 1, 28, Distribution::Uniform),
        ];
        let mut first: Option<Buffers> = None;
        for (step, (size, lo, distribution)) in steps.into_iter().enumerate() {
            let size = size.min(self.maximum);
            let seed = case_seed(1, size, lo, step as u64 % 3);
            let case = Case {
                kind: CaseKind::Reuse { step },
                size,
                lo,
                distribution: Some(distribution),
                seed,
            };
            let keys = generate(distribution, size, lo, seed);
            let after = self.direct_case(sorter, case, Check::ReuseSequence, keys);
            if step == 0 {
                first = Some(after);
            } else if step == 3
                && let Some(first) = &first
            {
                for (which, x, y) in [
                    (ResultBuffer::A, &after.a, &first.a),
                    (ResultBuffer::B, &after.b, &first.b),
                ] {
                    if let Some((index, expected, actual)) = first_difference(x, y) {
                        self.fail(
                            Check::ReuseRepeat,
                            case,
                            Detail::Differs {
                                buffer: which,
                                index,
                                expected,
                                actual,
                            },
                        );
                    }
                }
            }
        }
    }

    fn direct(&mut self, sorter: &mut dyn SorterUnderTest) {
        for size in sizes(self.block) {
            if size > self.maximum {
                *self
                    .report
                    .skipped
                    .entry(SkipReason::AboveMaximum {
                        maximum: self.maximum,
                    })
                    .or_default() += LOS.len() * Distribution::ALL.len();
                continue;
            }
            for lo in LOS {
                for (d, distribution) in Distribution::ALL.into_iter().enumerate() {
                    let seed = case_seed(2, size, lo, d as u64);
                    let case = Case {
                        kind: CaseKind::Direct,
                        size,
                        lo,
                        distribution: Some(distribution),
                        seed,
                    };
                    let keys = generate(distribution, size, lo, seed);
                    self.direct_case(sorter, case, Check::MatchesReference, keys);
                }
            }
        }
    }

    fn stability(&mut self, sorter: &mut dyn SorterUnderTest) {
        for size in sizes(self.block) {
            for lo in LOS {
                if !stability_fits(size, lo) {
                    continue;
                }
                if size > self.maximum {
                    *self
                        .report
                        .skipped
                        .entry(SkipReason::AboveMaximum {
                            maximum: self.maximum,
                        })
                        .or_default() += 1;
                    continue;
                }
                let seed = case_seed(3, size, lo, 0);
                let case = Case {
                    kind: CaseKind::Stability,
                    size,
                    lo,
                    distribution: None,
                    seed,
                };
                let keys = stability_keys(size, lo, seed);
                let after = self.direct_case(sorter, case, Check::MatchesReference, keys);
                let Ok(reported) = SortedBits::new(lo).map(|bits| bits.result_buffer()) else {
                    continue;
                };
                // The tie order is checked in the buffer the pass count
                // names, so that a wrong report does not hide it.
                let out = &after.get(reported)[..size];
                for index in 1..size {
                    let (x, y) = (out[index - 1], out[index]);
                    let (earlier, later) = (stability_index(x, lo), stability_index(y, lo));
                    if x >> lo == y >> lo && earlier >= later {
                        self.fail(
                            Check::Stable,
                            case,
                            Detail::TieOutOfOrder {
                                index,
                                earlier,
                                later,
                            },
                        );
                        break;
                    }
                }
            }
        }
    }

    fn indirect(&mut self, sorter: &mut dyn SorterUnderTest) {
        let max_count = (3 * self.block + 1).min(self.maximum);
        let mut reads: Vec<u32> = vec![0, 1, (max_count / 2 + 1) as u32, max_count as u32];
        reads.extend([max_count as u32 + 1, u32::MAX]);
        let reads: BTreeSet<u32> = reads.into_iter().collect();
        const INDIRECT_LOS: [u32; 3] = [0, 28, 63];
        const INDIRECT_DISTRIBUTIONS: [Distribution; 2] =
            [Distribution::Uniform, Distribution::SpinelLike];
        if !sorter.has_indirect() {
            *self
                .report
                .skipped
                .entry(SkipReason::NoIndirectForm)
                .or_default() += reads.len() * INDIRECT_LOS.len() * INDIRECT_DISTRIBUTIONS.len();
            return;
        }
        for read in reads {
            for lo in INDIRECT_LOS {
                for (d, distribution) in INDIRECT_DISTRIBUTIONS.into_iter().enumerate() {
                    self.indirect_case(sorter, max_count, read, lo, d, distribution);
                }
            }
        }
    }

    fn indirect_case(
        &mut self,
        sorter: &mut dyn SorterUnderTest,
        max_count: usize,
        read: u32,
        lo: u32,
        d: usize,
        distribution: Distribution,
    ) {
        self.report.cases_run += 1;
        let count = crate::clamp_count(read, max_count);
        let compare = if read == 0 {
            Check::IndirectZero
        } else if read as usize <= max_count {
            Check::IndirectOrdinary
        } else {
            Check::IndirectClamp
        };
        let seed = case_seed(4, max_count, lo, ((read as u64) << 8) | d as u64);
        let case = Case {
            kind: CaseKind::Indirect {
                max_count,
                count_read: read,
            },
            size: count,
            lo,
            distribution: Some(distribution),
            seed,
        };
        // Keys up to the maximum, then guards; the keys from `count` on
        // must not move.
        let keys = generate(distribution, max_count, lo, seed);
        let mut expected = keys[..count].to_vec();
        sort_reference(&mut expected, lo);
        let mut buffers = Buffers::new(keys, self.guards(), seed);
        // The count is the fourth word, as in Spinel's headers; the other
        // words hold other counts, so reading the wrong word shows.
        let count_offset = 12;
        let mut source = Vec::new();
        for word in 0..8u32 {
            let value = if word == 3 {
                read
            } else {
                read.wrapping_add(3 * word + 1)
            };
            source.extend(value.to_le_bytes());
        }
        let result = sorter.sort_indirect(
            &mut buffers.a,
            &mut buffers.b,
            &source,
            count_offset,
            max_count,
            lo,
        );
        let ok = self.check_sorted(case, compare, result, &buffers, count, &expected);
        if ok && read == 0 {
            for (which, after, before) in [
                (ResultBuffer::A, &buffers.a, &buffers.a_before),
                (ResultBuffer::B, &buffers.b, &buffers.b_before),
            ] {
                if let Some((index, expected, actual)) = first_difference(after, before) {
                    self.fail(
                        Check::IndirectZero,
                        case,
                        Detail::Differs {
                            buffer: which,
                            index,
                            expected,
                            actual,
                        },
                    );
                    break;
                }
            }
        }
    }

    fn bad_arguments(&mut self, sorter: &mut dyn SorterUnderTest) {
        let maximum = self.maximum;
        let n = (self.block + 1).min(maximum);
        // A count above the maximum, with buffers that hold it when that
        // is small enough to allocate; otherwise the count check, which
        // comes before the buffer checks, must still reject it.
        let over = maximum + 1;
        let over_len = if over <= LARGE_SIZE { over } else { n };
        let m = (3 * self.block + 1).min(maximum);
        let source: Vec<u8> = (0..8u32).flat_map(|w| (w + 1).to_le_bytes()).collect();

        struct Bad {
            what: &'static str,
            a_len: usize,
            b_len: usize,
            indirect: Option<(usize, usize)>,
            count: usize,
            lo: u32,
            expected: SortError,
        }
        let mut cases = vec![
            Bad {
                what: "lo 64",
                a_len: n,
                b_len: n,
                indirect: None,
                count: n,
                lo: 64,
                expected: SortError::LoOutOfRange { lo: 64 },
            },
            Bad {
                what: "lo u32::MAX",
                a_len: n,
                b_len: n,
                indirect: None,
                count: n,
                lo: u32::MAX,
                expected: SortError::LoOutOfRange { lo: u32::MAX },
            },
            Bad {
                what: "count above maximum",
                a_len: over_len,
                b_len: over_len,
                indirect: None,
                count: over,
                lo: 28,
                expected: SortError::CountAboveMaximum {
                    count: over,
                    maximum,
                },
            },
            Bad {
                what: "indirect lo 64",
                a_len: m,
                b_len: m,
                indirect: Some((12, m)),
                count: m,
                lo: 64,
                expected: SortError::LoOutOfRange { lo: 64 },
            },
            Bad {
                what: "indirect max count above maximum",
                a_len: over_len,
                b_len: over_len,
                indirect: Some((12, over)),
                count: over,
                lo: 28,
                expected: SortError::CountAboveMaximum {
                    count: over,
                    maximum,
                },
            },
            Bad {
                what: "indirect count offset unaligned",
                a_len: m,
                b_len: m,
                indirect: Some((13, m)),
                count: m,
                lo: 28,
                expected: SortError::CountOffsetInvalid {
                    offset: 13,
                    len: source.len(),
                },
            },
            Bad {
                what: "indirect count offset at the end",
                a_len: m,
                b_len: m,
                indirect: Some((source.len(), m)),
                count: m,
                lo: 28,
                expected: SortError::CountOffsetInvalid {
                    offset: source.len(),
                    len: source.len(),
                },
            },
            Bad {
                what: "indirect count offset overflowing",
                a_len: m,
                b_len: m,
                indirect: Some((usize::MAX - 3, m)),
                count: m,
                lo: 28,
                expected: SortError::CountOffsetInvalid {
                    offset: usize::MAX - 3,
                    len: source.len(),
                },
            },
        ];
        if n > 0 {
            for (what, buffer, a_len, b_len) in [
                ("buffer A short", ResultBuffer::A, n - 1, n),
                ("buffer B short", ResultBuffer::B, n, n - 1),
            ] {
                cases.push(Bad {
                    what,
                    a_len,
                    b_len,
                    indirect: None,
                    count: n,
                    lo: 28,
                    expected: SortError::BufferTooShort {
                        buffer,
                        len: n - 1,
                        needed: n,
                    },
                });
            }
        }
        if m > 0 {
            for (what, buffer, a_len, b_len) in [
                ("indirect buffer A short", ResultBuffer::A, m - 1, m),
                ("indirect buffer B short", ResultBuffer::B, m, m - 1),
            ] {
                cases.push(Bad {
                    what,
                    a_len,
                    b_len,
                    indirect: Some((12, m)),
                    count: m,
                    lo: 28,
                    expected: SortError::BufferTooShort {
                        buffer,
                        len: m - 1,
                        needed: m,
                    },
                });
            }
        }

        for (i, bad) in cases.into_iter().enumerate() {
            self.report.cases_run += 1;
            let seed = case_seed(5, bad.count, bad.lo, i as u64);
            let case = Case {
                kind: CaseKind::BadArguments { what: bad.what },
                size: bad.count,
                lo: bad.lo,
                distribution: Some(Distribution::Uniform),
                seed,
            };
            let mut rng = Rng::new(seed);
            let mut a: Vec<u64> = (0..bad.a_len).map(|_| rng.next_u64()).collect();
            let mut b: Vec<u64> = (0..bad.b_len).map(|_| rng.next_u64()).collect();
            let (a_before, b_before) = (a.clone(), b.clone());
            let got = match bad.indirect {
                None => sorter.sort(&mut a, &mut b, bad.count, bad.lo),
                Some((offset, max_count)) => {
                    sorter.sort_indirect(&mut a, &mut b, &source, offset, max_count, bad.lo)
                }
            };
            if got != Err(bad.expected) {
                self.fail(
                    Check::RejectsBadArguments,
                    case,
                    Detail::NotRejected {
                        expected: bad.expected,
                        got,
                    },
                );
                continue;
            }
            for (which, after, before) in [
                (ResultBuffer::A, &a, &a_before),
                (ResultBuffer::B, &b, &b_before),
            ] {
                if let Some((index, expected, actual)) = first_difference(after, before) {
                    self.fail(
                        Check::RejectsBadArguments,
                        case,
                        Detail::Differs {
                            buffer: which,
                            index,
                            expected,
                            actual,
                        },
                    );
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(check: Check) -> Failure {
        Failure {
            check,
            case: Case {
                kind: CaseKind::Direct,
                size: 1,
                lo: 0,
                distribution: None,
                seed: 0,
            },
            detail: Detail::SortFailed(SortError::BlockSizeZero),
        }
    }

    #[test]
    fn cap_is_per_check_and_counts_dropped() {
        let mut report = Report::default();
        for _ in 0..FAILURES_KEPT_PER_CHECK + 5 {
            report.record(failure(Check::Stable));
        }
        report.record(failure(Check::GuardA));
        assert_eq!(report.failures.len(), FAILURES_KEPT_PER_CHECK + 1);
        assert_eq!(report.dropped.get(&Check::Stable), Some(&5));
        assert!(report.failures.iter().any(|f| f.check == Check::GuardA));
        assert_eq!(
            report.failed_checks(),
            [Check::Stable, Check::GuardA].into_iter().collect()
        );
        assert!(!report.passed());
    }

    #[test]
    fn stability_index_round_trips() {
        for lo in [1, 7, 28, 63] {
            let n = 1usize << lo.min(12);
            let keys = stability_keys(n, lo, 7);
            for (i, &k) in keys.iter().enumerate() {
                assert_eq!(stability_index(k, lo), i as u64, "lo {lo}");
            }
        }
    }

    #[test]
    fn first_difference_reports_index_and_values() {
        assert_eq!(first_difference(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(first_difference(&[1, 5, 3], &[1, 2, 4]), Some((1, 2, 5)));
        assert_eq!(first_difference(&[1], &[1, 2]), Some((1, 2, 0)));
    }

    #[test]
    fn sizes_cover_block_boundaries() {
        assert_eq!(sizes(1), vec![0, 1, 2, 4, 5, 6, LARGE_SIZE]);
        assert_eq!(
            sizes(256),
            vec![0, 1, 2, 255, 256, 257, 1279, 1280, 1281, LARGE_SIZE]
        );
    }
}
