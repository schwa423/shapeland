// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU's clock on host time and the stages placed by it, by hand
//! (step t7; D-129). The same on the GPU: `workloads/trace_clock.rs`.
//! Each test's comment ends with the fault it is there to catch.

use spinext_trace::Value;

use super::*;
use crate::trace::file::{Meta, TraceFile};
use crate::trace::gpu::{
    FRAME_CB, Flush, GpuSlice, Marks, Render, STAGE_TRACK, STAGES, slices, slices_by,
};
use crate::trace::mapping::Mapping;

/// Apple silicon's timebase: a tick of Mach time is 41 2/3 ns.
const TB: Timebase = Timebase {
    numer: 125,
    denom: 3,
};

/// c 5,000,000 ns at H 2 s, where a double's step is no matter.
const M: Mapping = Mapping {
    c_ns: 5_000_000,
    h_ns: 2_000_000_000,
    slack_ns: 42,
};

fn pair(host_ns: u64, gpu: u64, error_ns: u64) -> Pair {
    Pair {
        host_ns,
        gpu,
        error_ns,
    }
}

// --------------------------------------------------------------- a reading

/// Of eight readings the tightest is kept, neither first nor last, the
/// first of two as tight, with both its own halves; its error is its
/// bracket and one tick more. Fault: the first or last reading kept, the
/// halves of two readings mixed, or the bracket's midpoint taken for the
/// CPU half.
#[test]
#[ignore = "t7"]
fn the_tightest_reading_is_kept() {
    let widths = [48, 30, 12, 36, 6, 24, 6, 60];
    let readings: Vec<Reading> = (0..)
        .zip(widths)
        .map(|(i, w)| Reading {
            before: 24_000_000 + 3_000 * i,
            // 100 ns after `before`; six ticks are 250.
            cpu_ns: 1_000_000_100 + 125_000 * i,
            gpu: 77_000 + i,
            after: 24_000_000 + 3_000 * i + w,
        })
        .collect();
    // Seven ticks are 291 2/3 ns.
    let want = pair(1_000_500_100, 77_004, 292);
    assert_eq!(Pair::of(&readings, TB), Some(want));
    assert_eq!(Pair::of(&[], TB), None);
}

/// Two reads of Mach time that give the same tick still leave the length
/// of a tick open. Fault: an error of 0 written for a clock that steps by
/// 42 ns.
#[test]
#[ignore = "t7"]
fn a_bracket_of_no_width_has_an_error_of_a_tick() {
    let r = Reading {
        before: 24_000_000,
        cpu_ns: 1_000_000_000,
        gpu: 5,
        after: 24_000_000,
    };
    assert_eq!(Pair::of(&[r], TB), Some(pair(1_000_000_000, 5, 42)));
    let one = Timebase { numer: 1, denom: 1 };
    let r = Reading {
        cpu_ns: 24_000_000,
        ..r
    };
    assert_eq!(Pair::of(&[r], one), Some(pair(24_000_000, 5, 1)));
}

/// A reading whose CPU half is not in its bracket is passed over, however
/// tight, and with no other there is no pair. Fault: a CPU half on another
/// scale (Mach ticks, or 0 from a device that does not answer) taken as
/// host nanoseconds.
#[test]
#[ignore = "t7"]
fn a_cpu_half_outside_its_bracket_is_of_no_use() {
    // 1,000,000,041 2/3 ns, and a tick more; the next is 1,000,000,125.
    let at = |cpu_ns| Reading {
        before: 24_000_001,
        cpu_ns,
        gpu: 9,
        after: 24_000_002,
    };
    for (cpu_ns, used) in [
        (1_000_000_040, false),
        (1_000_000_041, true),
        (1_000_000_084, true),
        (1_000_000_124, true),
        (1_000_000_125, false),
        (24_000_001, false),
        (0, false),
    ] {
        let want = used.then_some(pair(cpu_ns, 9, 84));
        assert_eq!(Pair::of(&[at(cpu_ns)], TB), want, "{cpu_ns}");
    }
    let wide = Reading {
        before: 24_000_000,
        cpu_ns: 1_000_000_500,
        gpu: 10,
        after: 24_000_029,
    };
    let want = Some(pair(1_000_000_500, 10, 1_250));
    assert_eq!(Pair::of(&[at(24_000_001), wide], TB), want);
}

/// A pair read now: [`READINGS`] calls, the halves of one of them, the CPU
/// half between two reads around them all. A sampler that returns Mach
/// ticks gives none. Fault: one reading only, or the bracket read on
/// another scale than the CPU half.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "t7"]
fn a_pair_read_now() {
    use crate::profile::{now_ticks, timebase};
    let tb = timebase().unwrap();
    let now = || tb.ticks_to_ns(now_ticks().unwrap());
    let mut given = Vec::new();
    let before = now();
    let p = Pair::read(|| {
        given.push((now(), 500 + given.len() as u64));
        given[given.len() - 1]
    })
    .expect("a pair");
    let after = now();
    assert_eq!(given.len(), READINGS);
    assert!(given.contains(&(p.host_ns, p.gpu)), "halves of one reading");
    assert!((before..=after).contains(&p.host_ns));
    assert!(p.error_ns > 0 && p.error_ns <= after - before + 42);
    if tb.numer != tb.denom {
        assert_eq!(Pair::read(|| (now_ticks().unwrap(), 1)), None);
    }
}

// --------------------------------------------------------------- the line

/// GPU ticks of a nanosecond, at an offset: a time goes over by the
/// offset, also before the first pair and after the last. Fault: the
/// offset's sign.
#[test]
#[ignore = "t7"]
fn a_clock_of_nanoseconds_is_an_offset() {
    // The same number in both halves, as Apple silicon gives it.
    let same = [4_300_904_104_366_666, 4_300_905_362_170_208].map(|t| pair(t, t, 42));
    let c = GpuClock::between(same[0], same[1]).unwrap();
    assert_eq!(c.tick_ns(), 1.0);
    for t in [4_300_904_104_366_665, 4_300_904_999_999_999] {
        assert_eq!(c.host_ns(t), t as i64);
    }
    let c = GpuClock::between(pair(9_000, 2_000, 42), pair(19_000, 12_000, 42)).unwrap();
    assert_eq!(c.tick_ns(), 1.0);
    for (gpu, host) in [
        (2_000, 9_000),
        (2_001, 9_001),
        (12_000, 19_000),
        (12_500, 19_500),
        (1_999, 8_999),
        (0, 7_000),
    ] {
        assert_eq!(c.host_ns(gpu), host, "{gpu}");
    }
}

/// GPU ticks of 41 2/3 ns, an uptime of 111 days: the length is the two
/// pairs' host time over their GPU time, and a time is rounded to the
/// nearest nanosecond on both sides of the first pair. Fault: the ratio
/// upside down, a tick read as a nanosecond, rounding toward zero, or a
/// product in doubles, which step by 2 ns there.
#[test]
#[ignore = "t7"]
fn a_tick_has_the_length_the_pairs_give() {
    const H: u64 = 9_600_000_000_000_001;
    const G: u64 = 230_400_000_000_000;
    // An hour apart.
    let last = pair(H + 3_600_000_000_000, G + 86_400_000_000, 42);
    let c = GpuClock::between(pair(H, G, 42), last).unwrap();
    assert!((c.tick_ns() - 125.0 / 3.0).abs() < 1e-9, "{}", c.tick_ns());
    for (ticks, ns) in [
        (0, 0),
        (1, 42),
        (2, 83),
        (3, 125),
        (43_200_000_001, 1_800_000_000_042),
        (86_400_000_000, 3_600_000_000_000),
        (-1, -42),
        (-2, -83),
        (-3, -125),
    ] {
        let got = c.host_ns(G.checked_add_signed(ticks).unwrap());
        assert_eq!(got - H as i64, ns, "{ticks} ticks");
    }
}

/// No line goes through equal pairs, nor one in which a clock stands or
/// goes back. Fault: a division by zero, or stages placed on a line that
/// runs backwards.
#[test]
#[ignore = "t7"]
fn pairs_out_of_order_give_no_clock() {
    let a = pair(10_000, 500, 42);
    for (host, gpu, what) in [
        (10_000, 500, "equal pairs"),
        (20_000, 500, "the GPU's clock stands"),
        (10_000, 600, "the CPU's clock stands"),
        (20_000, 400, "the GPU's clock goes back"),
        (9_000, 600, "the CPU's clock goes back"),
        (9_000, 400, "the pairs swapped"),
    ] {
        let got = GpuClock::between(a, pair(host, gpu, 42));
        assert_eq!(got, None, "{what}");
    }
    assert!(GpuClock::between(a, pair(10_001, 501, 42)).is_some());
}

/// The error is the larger of the two pairs'. Fault: the first's alone, or
/// the smaller.
#[test]
#[ignore = "t7"]
fn a_clocks_error_is_its_worse_pairs() {
    for (first, last) in [(42, 292), (292, 42)] {
        let c = GpuClock::between(pair(0, 0, first), pair(9, 9, last)).unwrap();
        assert_eq!(c.error_ns(), 292);
    }
}

// -------------------------------------------------------------- the stages

fn render(gpu_start: f64, gpu_end: f64, marks: Marks) -> Render {
    Render {
        value: 7,
        keys: 4321,
        passes: 1,
        gpu_start,
        gpu_end,
        marks: Some(marks),
    }
}

/// Five markers whose stages run from 100 to 4,100, 4,200 to 10,200,
/// 10,250 to 11,250 and 11,300 to 21,300 after the first's start, `at`;
/// 21,400 to the last's end.
fn marks(at: u64) -> Marks {
    [
        [0, 100],
        [4_100, 4_200],
        [10_200, 10_250],
        [11_250, 11_300],
        [21_300, 21_400],
    ]
    .map(|m| m.map(|t| Some(at + t)))
}

/// The clock of 1 ns a tick on which the GPU time 1,000,000 is `ns` after
/// H.
fn clock(ns: i64) -> GpuClock {
    let host = M.h_ns.checked_add_signed(ns - 1_000_000).unwrap();
    GpuClock::between(pair(host, 0, 42), pair(host + 2_000_000, 2_000_000, 42)).unwrap()
}

fn arg(s: &GpuSlice, name: &str) -> Option<f64> {
    let found = s.args.iter().find(|(k, _)| *k == name);
    found.map(|(_, v)| match v {
        Value::F64(v) => *v,
        v => panic!("{}: {name} is {v:?}", s.name),
    })
}

/// The time cut off a stage, nanoseconds; a `clamped` of 0 fails.
fn cut(s: &GpuSlice) -> u64 {
    let ns = arg(s, "clamped").map(|us| (us * 1e3).round() as u64);
    assert_ne!(ns, Some(0), "{}: clamped, and nothing cut", s.name);
    ns.unwrap_or(0)
}

/// The stages of a render on the clock `c`, in order.
fn stages(r: &Render, c: Option<&GpuClock>) -> Vec<GpuSlice> {
    let mut all = slices_by(Some(r), &[], &M, c);
    assert_eq!(all[0].name, FRAME_CB);
    all.remove(0);
    assert!(all.iter().all(|s| s.track == STAGE_TRACK));
    let names: Vec<_> = all.iter().map(|s| s.name).collect();
    assert_eq!(names, STAGES);
    all
}

/// The stages are where the clock puts their markers, not at the command
/// buffer's end: here the buffer runs on for 1 ms after the last marker.
/// Each carries the buffer's time outside the markers' span, and no
/// `clamped`. Fault: the stages still counted back from the end, or placed
/// on the host's clock instead of the recorder's.
#[test]
#[ignore = "t7"]
fn the_stages_are_where_the_clock_puts_them() {
    let r = render(2.0, 2.001_021_9, marks(1_000_000));
    let got = stages(&r, Some(&clock(500)));
    let want = [
        (5_000_600, 4_000),
        (5_004_700, 6_000),
        (5_010_750, 1_000),
        (5_011_800, 10_000),
    ];
    for (s, want) in got.iter().zip(want) {
        assert_eq!((s.start_ns, s.dur_ns), want, "{}", s.name);
        assert_eq!(arg(s, "clamped"), None, "{}", s.name);
        let outside = arg(s, "cb_outside_span_us").expect("an argument");
        assert!((outside - 1_000.5).abs() < 0.01, "{}: {outside}", s.name);
    }
}

/// GPU ticks of 41 2/3 ns: the stages' lengths and the markers' span are
/// host time too. Fault: a tick read as a nanosecond in a duration.
#[test]
#[ignore = "t7"]
fn the_stages_lengths_are_host_time() {
    let marks: Marks = [
        [3_000, 3_003],
        [3_099, 3_102],
        [3_201, 3_204],
        [3_303, 3_306],
        [3_900, 3_903],
    ]
    .map(|m| m.map(Some));
    // Tick 3,000 is 1,000 ns after H.
    let first = pair(M.h_ns + 1_000 - 125_000, 0, 42);
    let last = pair(M.h_ns + 1_000 + 125_000, 6_000, 42);
    let c = GpuClock::between(first, last).unwrap();
    let got = stages(&render(2.0, 2.000_05, marks), Some(&c));
    let want = [
        (5_001_125, 4_000),
        (5_005_250, 4_125),
        (5_009_500, 4_125),
        (5_013_750, 24_750),
    ];
    for (s, want) in got.iter().zip(want) {
        assert_eq!((s.start_ns, s.dur_ns), want, "{}", s.name);
        let outside = arg(s, "cb_outside_span_us").expect("an argument");
        assert!((outside - 12.375).abs() < 0.01, "{}: {outside}", s.name);
    }
}

/// What of a stage lies outside its command buffer is cut off, at either
/// end, and `clamped` is that time: the slice and it make the stage's
/// length. A stage wholly outside is at the nearer end with no duration.
/// Fault: a stage moved instead of cut, one that ends after its command
/// buffer, or `clamped` on a stage that was not cut.
#[test]
#[ignore = "t7"]
fn a_stage_is_cut_at_its_command_buffers_ends() {
    // By the first marker's start after the command buffer's, and the
    // buffer's length, nanoseconds: each stage's start from the buffer's,
    // its duration and the time cut off.
    let cases = [
        (
            0,
            21_400,
            [
                (100, 4_000, 0),
                (4_200, 6_000, 0),
                (10_250, 1_000, 0),
                (11_300, 10_000, 0),
            ],
        ),
        (
            -1_400,
            30_000,
            [
                (0, 2_700, 1_300),
                (2_800, 6_000, 0),
                (8_850, 1_000, 0),
                (9_900, 10_000, 0),
            ],
        ),
        // The first ends as the command buffer starts.
        (
            -4_100,
            30_000,
            [
                (0, 0, 4_000),
                (100, 6_000, 0),
                (6_150, 1_000, 0),
                (7_200, 10_000, 0),
            ],
        ),
        // The first two wholly before it.
        (
            -10_300,
            30_000,
            [
                (0, 0, 4_000),
                (0, 0, 6_000),
                (0, 950, 50),
                (1_000, 10_000, 0),
            ],
        ),
        // The last runs on after its end.
        (
            0,
            20_000,
            [
                (100, 4_000, 0),
                (4_200, 6_000, 0),
                (10_250, 1_000, 0),
                (11_300, 8_700, 1_300),
            ],
        ),
        // The last two wholly after it.
        (
            0,
            10_240,
            [
                (100, 4_000, 0),
                (4_200, 6_000, 0),
                (10_240, 0, 1_000),
                (10_240, 0, 10_000),
            ],
        ),
        // The second cut at both ends, 800 and 200.
        (
            -5_000,
            5_000,
            [
                (0, 0, 4_000),
                (0, 5_000, 1_000),
                (5_000, 0, 1_000),
                (5_000, 0, 10_000),
            ],
        ),
    ];
    for (at, length, want) in cases {
        let r = render(2.0, 2.0 + f64::from(length) * 1e-9, marks(1_000_000));
        let got: Vec<_> = stages(&r, Some(&clock(at)))
            .iter()
            .map(|s| (s.start_ns - M.c_ns, s.dur_ns, cut(s)))
            .collect();
        assert_eq!(got, want, "the first marker at {at}, {length} ns");
    }
}

/// On 2,000 made-up renders with ticks of many lengths: the stages lie in
/// their command buffer, in order, none over the next, and slice and
/// `clamped` make the mapped length; one not cut starts where its marker
/// ended. Fault: two roundings that make neighbours overlap by 1 ns.
#[test]
#[ignore = "t7"]
fn the_stages_never_overlap() {
    let mut state = 0x7_u64;
    // Below `n`.
    let mut random = |n: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % n
    };
    let (mut whole, mut short) = (0, 0);
    for case in 0..2_000 {
        let first = pair(M.h_ns, 1 + random(1 << 30), 42);
        let ticks = 1 + random(1 << 20);
        let last = pair(first.host_ns + 1 + random(1 << 26), first.gpu + ticks, 42);
        let c = GpuClock::between(first, last).unwrap();
        // Ten times that rise by up to a tenth of the pairs' distance.
        let mut t = first.gpu;
        let marks: Marks = std::array::from_fn(|_| {
            std::array::from_fn(|_| {
                t += random(ticks / 10 + 1);
                Some(t)
            })
        });
        let start = random(1 << 20);
        let end = start + random(1 << 26);
        let [start, end] = [start, end].map(|ns| 2.0 + ns as f64 * 1e-9);
        let r = render(start, end, marks);
        let cb = &slices_by(Some(&r), &[], &M, Some(&c))[0];
        let mut from = cb.start_ns;
        for (i, s) in stages(&r, Some(&c)).iter().enumerate() {
            let what = format!("case {case}: {}", s.name);
            assert!(s.start_ns >= from, "{what}: over the one before");
            from = s.start_ns + s.dur_ns;
            let [a, b] = [marks[i][1], marks[i + 1][0]].map(|t| c.host_ns(t.unwrap()));
            assert_eq!((s.dur_ns + cut(s)) as i64, b - a, "{what}");
            if a == b {
                continue;
            } else if cut(s) == 0 {
                assert_eq!(M.host_ns(s.start_ns), a, "{what}");
                whole += 1;
            } else {
                short += 1;
            }
        }
        assert!(from <= cb.start_ns + cb.dur_ns, "case {case}: past the end");
    }
    assert!(whole > 500 && short > 500, "{whole} whole, {short} cut");
}

/// Without a clock every slice is the one of [`slices`], the stages
/// counted back from the end. Fault: no stages, or stages at a clock of
/// zeros, on a device that gives no pair.
#[test]
#[ignore = "t7"]
fn without_a_clock_the_placing_stays() {
    let flushes = [Flush {
        value: 4,
        early: true,
        gpu_start: 1.5,
        gpu_end: 1.75,
    }];
    // The second is one whose first stage is cut.
    for end in [2.000_031_25, 2.000_02] {
        let r = render(2.0, end, marks(1_000));
        let want = slices(Some(&r), &flushes, &M);
        assert_eq!(want.len(), 6);
        assert_eq!(slices_by(Some(&r), &flushes, &M, None), want);
    }
    assert_eq!(slices_by(None, &[], &M, None), []);
}

/// A clock changes the stages alone: the command buffers' slices are as
/// without it, and a render of two passes, one with a failed sample and
/// one without markers have no stage. Fault: a command buffer moved to the
/// GPU's clock, or the first pass's markers shown for two.
#[test]
#[ignore = "t7"]
fn a_clock_places_the_stages_alone() {
    let flushes = [Flush {
        value: 6,
        early: false,
        gpu_start: 1.5,
        gpu_end: 1.75,
    }];
    let c = clock(0);
    let whole = render(2.0, 2.000_1, marks(1_000_000));
    let mut failed = whole.clone();
    failed.marks.as_mut().unwrap()[2][0] = None;
    let two = Render {
        passes: 2,
        ..whole.clone()
    };
    let plain = Render {
        marks: None,
        ..whole.clone()
    };
    for (r, n) in [(&whole, 4), (&failed, 0), (&two, 0), (&plain, 0)] {
        let split = |all: Vec<GpuSlice>| -> (Vec<_>, Vec<_>) {
            all.into_iter().partition(|s| s.track == STAGE_TRACK)
        };
        let (stages, got) = split(slices_by(Some(r), &flushes, &M, Some(&c)));
        let (_, want) = split(slices(Some(r), &flushes, &M));
        assert_eq!((stages.len(), got), (n, want));
    }
}

// -------------------------------------------------------------- the file

/// The metadata's `gpu_clock_error_ns` is a number, is read back and is
/// written again the same; without a clock there is no such key, and a file
/// without it is read. Fault: an error of 0 or `null` written where there
/// is none, or a reader that drops it.
#[test]
#[ignore = "t7"]
fn the_error_is_in_the_metadata() {
    for error in [Some(42), Some(1_250), None] {
        let file = TraceFile {
            meta: Meta {
                gpu_clock_error_ns: error,
                ..Meta::default()
            },
            blocks: vec![],
        };
        let text = file.write();
        let j: serde_json::Value = serde_json::from_str(&text).unwrap();
        let got = j["metadata"].get("gpu_clock_error_ns").cloned();
        assert_eq!(got, error.map(|e| e.into()));
        assert_eq!(TraceFile::read(&text).unwrap(), file);
    }
}

// ----------------------------------------------------- a session's readings

#[cfg(target_os = "macos")]
mod session {
    use serde_json::Value as Json;

    use super::*;
    use crate::trace::file::{Block, Slice};
    use crate::trace::gpu::Work;
    use crate::trace::session::Tracer;
    use crate::trace::tests::alone;
    use crate::trace::{TraceMode, trace_file_name};
    use crate::workloads::Params;

    /// The GPU's time at a session's first pair.
    const G: u64 = 1_000_000;

    fn tracer() -> Tracer {
        let params = Params {
            trace: TraceMode::Write,
            trace_events: 64,
            ..Params::default()
        };
        Tracer::start(&params).unwrap().expect("a tracer")
    }

    /// A render whose first marker starts at the GPU's time `at` and whose
    /// command buffer runs from 500 ns before `host` ns to 1 ms after the
    /// last marker, were a tick 1 ns.
    fn work(host: u64, at: u64) -> Work {
        let s = |ns: u64| ns as f64 / 1e9;
        Work {
            render: Some(render(s(host - 500), s(host + 1_021_400), marks(at))),
            flushes: vec![],
        }
    }

    /// Ends a block of one frame with `work`, the reading `last` after it.
    fn block(t: &mut Tracer, name: &str, work: &Work, last: Option<Pair>) {
        t.record(true);
        t.gpu_work(work.clone());
        t.record(false);
        t.clocks(last);
        t.end_block(name);
    }

    fn stages_of(b: &Block) -> Vec<(String, u64, u64)> {
        let of = b.tracks.iter().filter(|t| t.name == STAGE_TRACK.0);
        let slices: Vec<&Slice> = of.flat_map(|t| &t.slices).collect();
        slices
            .iter()
            .map(|s| (s.name.clone(), s.start_ns, s.dur_ns))
            .collect()
    }

    /// The stages `slices_by` gives of `work`.
    fn placed(t: &Tracer, work: &Work, c: Option<&GpuClock>) -> Vec<(String, u64, u64)> {
        slices_by(work.render.as_ref(), &[], &t.mapping, c)
            .iter()
            .filter(|s| s.track == STAGE_TRACK)
            .map(|s| (s.name.to_string(), s.start_ns, s.dur_ns))
            .collect()
    }

    /// Writes the file: its `gpu_clock_error_ns`. The reader takes it.
    fn error_in_file(t: Tracer) -> Option<Json> {
        let dir = std::env::temp_dir().join(format!("spinext-trace-clock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let done = t.finish(&dir, 1, "made-up", String::new(), TraceMode::Write);
        let text = std::fs::read_to_string(dir.join(trace_file_name(1)));
        std::fs::remove_dir_all(&dir).unwrap();
        done.unwrap();
        let text = text.unwrap();
        TraceFile::read(&text).expect("the harness reads its file");
        let j: Json = serde_json::from_str(&text).unwrap();
        j["metadata"].get("gpu_clock_error_ns").cloned()
    }

    /// Each block's stages are placed by the session's first pair and the
    /// block's own last, whose line has moved by 1,000 ns in the second;
    /// the file's `gpu_clock_error_ns` is the largest error a block was
    /// placed with. Fault: the second block placed by the first's pairs,
    /// stages counted back from the end after all, or an error that is
    /// not the file's worst.
    #[test]
    #[ignore = "t7"]
    fn a_blocks_stages_are_placed_by_its_pairs() {
        if !alone("trace::clocks::tests::session::a_blocks_stages_are_placed_by_its_pairs") {
            return;
        }
        let _lock = spinext_trace::test_lock();
        let mut t = tracer();
        let h = t.mapping.h_ns;
        let first = pair(h, G, 84);
        let lasts = [
            pair(h + 10_000_000, G + 10_000_000, 126),
            pair(h + 20_001_000, G + 20_000_000, 100),
        ];
        let works = [
            work(h + 5_000_000, G + 5_000_000),
            work(h + 15_000_750, G + 15_000_000),
        ];
        t.clocks(Some(first));
        for (i, (w, last)) in works.iter().zip(lasts).enumerate() {
            block(&mut t, &i.to_string(), w, Some(last));
            let c = GpuClock::between(first, last);
            assert_eq!(t.clock(), c, "block {i}");
            let got = stages_of(&t.blocks[i]);
            assert_eq!(got, placed(&t, w, c.as_ref()), "block {i}");
            // By hand: `place` starts 100 ns after its first marker does.
            let after = t.mapping.host_ns(got[0].1) - h as i64;
            let want = [5_000_100, 15_000_850][i];
            assert!((after - want).abs() <= 1, "block {i}: {after} ns after H");
        }
        assert_eq!(error_in_file(t), Some(126.into()));
    }

    /// A reading of no use, two equal ones or two out of order leave the
    /// block's stages counted back from the end, and the file without
    /// `gpu_clock_error_ns`, also when another block had a clock. Fault: a
    /// panic or no stages on such a device, or an error stated for stages
    /// it does not hold for.
    #[test]
    #[ignore = "t7"]
    fn without_a_usable_pair_the_placing_stays() {
        if !alone("trace::clocks::tests::session::without_a_usable_pair_the_placing_stays") {
            return;
        }
        let _lock = spinext_trace::test_lock();
        let good = |t: &Tracer| pair(t.mapping.h_ns, G, 42);
        let later = |p: Pair| pair(p.host_ns + 9_000_000, p.gpu + 9_000_000, 42);
        type Two = fn(Pair, Pair) -> [Option<Pair>; 2];
        let cases: [(&str, Two); 5] = [
            ("no first", |_, b| [None, Some(b)]),
            ("no last", |a, _| [Some(a), None]),
            ("neither", |_, _| [None, None]),
            ("equal", |a, _| [Some(a), Some(a)]),
            ("out of order", |a, b| [Some(b), Some(a)]),
        ];
        for (what, of) in cases {
            let mut t = tracer();
            let a = good(&t);
            let [first, last] = of(a, later(a));
            let w = work(a.host_ns + 5_000_000, G + 5_000_000);
            t.clocks(first);
            block(&mut t, what, &w, last);
            assert_eq!(t.clock(), None, "{what}");
            let got = stages_of(&t.blocks[0]);
            assert_eq!(got.len(), 4, "{what}");
            assert_eq!(got, placed(&t, &w, None), "{what}");
            assert_eq!(error_in_file(t), None, "{what}");
        }

        let mut t = tracer();
        let a = good(&t);
        let w = work(a.host_ns + 5_000_000, G + 5_000_000);
        t.clocks(Some(a));
        block(&mut t, "with", &w, Some(later(a)));
        block(&mut t, "without", &w, None);
        let c = GpuClock::between(a, later(a));
        assert_eq!(stages_of(&t.blocks[0]), placed(&t, &w, c.as_ref()));
        assert_eq!(stages_of(&t.blocks[1]), placed(&t, &w, None));
        assert_eq!(error_in_file(t), None, "one block without a clock");
    }
}

// -------------------------------------------------------------- TRACE.md

/// `TRACE.md` names the metadata's key. Fault: the placing changed and its
/// description not.
#[test]
#[ignore = "t7"]
fn trace_md_names_the_error() {
    let md = concat!(env!("CARGO_MANIFEST_DIR"), "/../../TRACE.md");
    let text = std::fs::read_to_string(md).unwrap();
    assert!(text.contains("`gpu_clock_error_ns`"));
}
