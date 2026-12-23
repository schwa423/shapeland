// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU tracks, the stages' placement and the flows, by hand
//! (design/021 sections 3 to 5; row t3 of "Steps"). The same on the GPU:
//! `workloads/trace_gpu.rs`.

use serde_json::Value as Json;
use spinext_trace as rec;
use spinext_trace::{Track as GpuTrack, Value};

use super::*;
use crate::trace::file::{Arg, Block, CATEGORY, MEASURE, Meta, Slice, TraceFile, Track};

/// c 5,000,000 ns at H 9,600,000 s, an uptime of 111 days: a double of
/// host seconds steps by 1.9 ns there.
const M: Mapping = Mapping {
    c_ns: 5_000_000,
    h_ns: 9_600_000_000_000_000,
    slack_ns: 42,
};

/// c 5,000,000 ns at H 2 s, where a double's step is no matter.
const EARLY: Mapping = Mapping {
    c_ns: 5_000_000,
    h_ns: 2_000_000_000,
    slack_ns: 42,
};

fn near(got: u64, want: f64, what: &str) {
    assert!(
        (got as f64 - want).abs() <= 1.0,
        "{what}: {got}, not {want}"
    );
}

fn render(gpu_start: f64, gpu_end: f64) -> Render {
    Render {
        value: 7,
        keys: 4321,
        passes: 1,
        gpu_start,
        gpu_end,
        marks: None,
    }
}

/// The five markers, whose stages take 4,000, 6,000, 1,000 and 10,000
/// ticks, 21,400 from the first's start to the last's end.
fn marks() -> Marks {
    [
        [1_000, 1_100],
        [5_100, 5_200],
        [11_200, 11_250],
        [12_250, 12_300],
        [22_300, 22_400],
    ]
    .map(|m| m.map(Some))
}

fn on(slices: &[GpuSlice], track: GpuTrack) -> Vec<&GpuSlice> {
    slices.iter().filter(|s| s.track == track).collect()
}

fn arg(s: &GpuSlice, name: &str) -> Option<Value> {
    s.args.iter().find(|(k, _)| *k == name).map(|&(_, v)| v)
}

fn float(s: &GpuSlice, name: &str) -> f64 {
    match arg(s, name) {
        Some(Value::F64(v)) => v,
        v => panic!("{}: {name} is {v:?}", s.name),
    }
}

/// A render's `frame_cb`: its start and its duration the command buffer's
/// to 1 ns, also at host times whose nanoseconds a double does not hold;
/// its three arguments; without markers nothing else.
#[test]
fn a_frame_cb_is_the_renders_command_buffer() {
    // Held exactly: a quarter of a second past H, for 1/64 s.
    let exact = slices(Some(&render(9_600_000.25, 9_600_000.265_625)), &[], &M);
    assert_eq!(
        exact,
        [GpuSlice {
            track: FRAME_TRACK,
            name: FRAME_CB,
            start_ns: 255_000_000,
            dur_ns: 15_625_000,
            args: vec![
                ("value", Value::U64(7)),
                ("keys", Value::U64(4321)),
                ("passes", Value::U64(1)),
            ],
        }]
    );
    for i in 0..1000 {
        let start = 9_600_000.1 + f64::from(i) * 0.012_345_678_9;
        let end = start + 0.000_1 + f64::from(i) * 0.000_016_180_339;
        let got = slices(Some(&render(start, end)), &[], &M);
        assert_eq!(got.len(), 1);
        near(got[0].start_ns, M.at(start) as f64, "start");
        near(got[0].dur_ns, (end - start) * 1e9, "duration");
    }
}

/// A `flush_cb` an entry, in order, with its times, its value and `early`
/// as the renderer's `flush` slices give it, 0 or 1; with a render or
/// without.
#[test]
fn a_flush_cb_is_an_entry_of_the_flush_times() {
    let flush = |value, early, gpu_start, gpu_end| Flush {
        value,
        early,
        gpu_start,
        gpu_end,
    };
    let flushes = [
        flush(4, true, 9_600_000.25, 9_600_000.312_5),
        flush(6, false, 9_600_000.5, 9_600_000.515_625),
    ];
    let want = [
        (4, 1, 255_000_000, 62_500_000),
        (6, 0, 505_000_000, 15_625_000),
    ]
    .map(|(value, early, start_ns, dur_ns)| GpuSlice {
        track: FLUSH_TRACK,
        name: FLUSH_CB,
        start_ns,
        dur_ns,
        args: vec![("value", Value::U64(value)), ("early", Value::U64(early))],
    });
    assert_eq!(slices(None, &flushes, &M), want);
    let all = slices(Some(&render(9_600_000.75, 9_600_000.875)), &flushes, &M);
    let got: Vec<_> = on(&all, FLUSH_TRACK).into_iter().cloned().collect();
    assert_eq!(got, want);
    assert_eq!(on(&all, FRAME_TRACK).len(), 1);
}

/// The stages end-aligned: each starts at the command buffer's end less
/// (the last marker's end less its own first marker's end) and lasts from
/// that marker's end to the next one's start; each carries the command
/// buffer's time outside the markers' span and, inside the buffer, no
/// `clamped`.
#[test]
fn the_stages_are_placed_from_the_command_buffers_end() {
    // 31,250 ns; H is its start.
    let r = Render {
        marks: Some(marks()),
        ..render(2.0, 2.000_031_25)
    };
    let all = slices(Some(&r), &[], &EARLY);
    assert_eq!(on(&all, FRAME_TRACK).len(), 1);
    let got = on(&all, STAGE_TRACK);
    let want = [
        (5_009_950.0, 4_000),
        (5_014_050.0, 6_000),
        (5_020_100.0, 1_000),
        (5_021_150.0, 10_000),
    ];
    assert_eq!(got.iter().map(|s| s.name).collect::<Vec<_>>(), STAGES);
    for (s, (start, dur)) in got.iter().zip(want) {
        near(s.start_ns, start, s.name);
        assert_eq!(s.dur_ns, dur, "{}", s.name);
        let outside = float(s, "cb_outside_span_us");
        assert!((outside - 9.85).abs() < 0.01, "{}: {outside}", s.name);
        assert_eq!(arg(s, "clamped"), None, "{}", s.name);
    }
}

/// A stage whose start would lie before its command buffer's is cut there:
/// its end stays, and `clamped` is the time cut off in microseconds, so
/// that the slice and it make the row's duration; the others stand.
#[test]
fn a_stage_before_its_command_buffer_is_cut() {
    // 20,000 ns, less than the markers' 21,400: the first stage would
    // start 21,300 before the end, 1,300 before the command buffer.
    let r = Render {
        marks: Some(marks()),
        ..render(2.0, 2.000_02)
    };
    let all = slices(Some(&r), &[], &EARLY);
    let got = on(&all, STAGE_TRACK);
    assert_eq!(got.len(), 4);
    let want = [
        (5_000_000.0, 2_700.0),
        (5_002_800.0, 6_000.0),
        (5_008_850.0, 1_000.0),
        (5_009_900.0, 10_000.0),
    ];
    for (i, (s, (start, dur))) in got.iter().zip(want).enumerate() {
        near(s.start_ns, start, s.name);
        near(s.dur_ns, dur, s.name);
        if i == 0 {
            let cut = float(s, "clamped");
            assert!((cut - 1.3).abs() < 0.002, "{cut} us cut off");
            near(s.dur_ns, 4_000.0 - cut * 1e3, "the row's duration");
        } else {
            assert_eq!(arg(s, "clamped"), None, "{}", s.name);
        }
        let outside = float(s, "cb_outside_span_us");
        assert!((outside + 1.4).abs() < 0.01, "{}: {outside}", s.name);
    }
}

/// A stage that lies wholly before its command buffer, or ends as it
/// starts, is written at the buffer's start with no duration, `clamped`
/// its whole duration; one that reaches into it is cut as before.
#[test]
fn a_stage_wholly_before_its_command_buffer_has_no_duration() {
    // By the command buffer's length, nanoseconds: each stage's start from
    // the buffer's, its duration and the time cut off.
    let cases = [
        // The first three end 7,300, 1,200 and 150 before it.
        (
            10_000,
            [(0, 0, 4_000), (0, 0, 6_000), (0, 0, 1_000), (0, 9_900, 100)],
        ),
        // The first ends as the command buffer starts.
        (
            17_300,
            [
                (0, 0, 4_000),
                (100, 6_000, 0),
                (6_150, 1_000, 0),
                (7_200, 10_000, 0),
            ],
        ),
        // The first ends 1 after it starts.
        (
            17_301,
            [
                (0, 1, 3_999),
                (101, 6_000, 0),
                (6_151, 1_000, 0),
                (7_201, 10_000, 0),
            ],
        ),
    ];
    for (length, want) in cases {
        let r = Render {
            marks: Some(marks()),
            ..render(2.0, 2.0 + f64::from(length) * 1e-9)
        };
        let all = slices(Some(&r), &[], &EARLY);
        let got: Vec<_> = on(&all, STAGE_TRACK)
            .into_iter()
            .map(|s| {
                let cut = arg(s, "clamped").map(|_| (float(s, "clamped") * 1e3).round() as u64);
                assert_ne!(cut, Some(0), "{length}: nothing cut");
                (s.name, s.start_ns - 5_000_000, s.dur_ns, cut.unwrap_or(0))
            })
            .collect();
        let want: Vec<_> = STAGES
            .into_iter()
            .zip(want)
            .map(|(name, (start, dur, cut))| (name, start, dur, cut))
            .collect();
        assert_eq!(got, want, "a command buffer of {length} ns");
    }
}

/// The markers are the first pass's: a render of two passes has its
/// `frame_cb`, with the count, and no stage.
#[test]
fn a_render_of_two_passes_has_no_stage() {
    let r = Render {
        passes: 2,
        marks: Some(marks()),
        ..render(2.0, 2.000_031_25)
    };
    let got = slices(Some(&r), &[], &EARLY);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].name, FRAME_CB);
    assert_eq!(arg(&got[0], "passes"), Some(Value::U64(2)));
}

/// A drained block's GPU tracks follow its threads under `tid`s of their
/// own; a flush that overlaps the one before it is on the next `tid`, so
/// that no two slices of a track overlap; the category is the harness's.
#[test]
fn a_blocks_gpu_tracks_have_their_tids() {
    let slice = |name, start_ns, dur_ns| rec::Slice {
        name,
        cat: "",
        start_ns,
        dur_ns,
        args: vec![],
    };
    let track = |name: &str, thread, slices| rec::TrackSlices {
        name: name.into(),
        thread,
        slices,
    };
    let drained = rec::Drained {
        tracks: vec![
            track(MEASURE, true, vec![slice("frame", 0, 1_000)]),
            track("lane", true, vec![slice("x", 0, 10)]),
            track(
                FLUSH_TRACK.0,
                false,
                vec![
                    slice(FLUSH_CB, 100, 100),
                    slice(FLUSH_CB, 150, 100),
                    slice(FLUSH_CB, 250, 50),
                ],
            ),
            track(STAGE_TRACK.0, false, vec![slice(STAGES[0], 410, 10)]),
            track(FRAME_TRACK.0, false, vec![slice(FRAME_CB, 400, 100)]),
        ],
        ..rec::Drained::default()
    };
    let mut b = Block::of("block", &drained);
    b.tracks.sort_by_key(|t| t.tid);
    let got: Vec<(u32, &str, Vec<u64>)> = b
        .tracks
        .iter()
        .map(|t| {
            let starts = t.slices.iter().map(|s| s.start_ns).collect();
            (t.tid, t.name.as_str(), starts)
        })
        .collect();
    assert_eq!(
        got,
        [
            (1, MEASURE, vec![0]),
            (2, "lane", vec![0]),
            (FRAME_TID, FRAME_TRACK.0, vec![400]),
            (FLUSH_TID, FLUSH_TRACK.0, vec![100, 250]),
            (FLUSH_TID + 1, FLUSH_TRACK.0, vec![150]),
            (STAGE_TID, STAGE_TRACK.0, vec![410]),
        ]
    );
    let mut slices = b.tracks[2..].iter().flat_map(|t| &t.slices);
    assert!(slices.all(|s| s.cat == CATEGORY));
}

/// A flush takes the lowest lane free at its start: one that starts as the
/// last of a lane ends goes in that lane, one that starts 1 ns earlier in
/// the next, and a later one goes back to the lowest.
#[test]
fn a_flush_takes_the_lowest_free_lane() {
    // Each case's flushes, start and end, with the lane each takes.
    let cases: [&[(u64, u64, u32)]; 4] = [
        &[(100, 200, 0), (200, 300, 0)],
        &[(100, 200, 0), (199, 300, 1)],
        // As the second lane's last ends, the first still taken.
        &[(100, 900, 0), (150, 250, 1), (250, 300, 1), (299, 400, 2)],
        // Back to the first as it ends, and again once all are free.
        &[
            (100, 300, 0),
            (110, 200, 1),
            (120, 210, 2),
            (300, 400, 0),
            (310, 350, 1),
            (500, 600, 0),
        ],
    ];
    for flushes in cases {
        let slices = flushes.iter().map(|&(start_ns, end_ns, _)| rec::Slice {
            name: FLUSH_CB,
            cat: "",
            start_ns,
            dur_ns: end_ns - start_ns,
            args: vec![],
        });
        let drained = rec::Drained {
            tracks: vec![rec::TrackSlices {
                name: FLUSH_TRACK.0.into(),
                thread: false,
                slices: slices.collect(),
            }],
            ..rec::Drained::default()
        };
        let b = Block::of("block", &drained);
        let mut got: Vec<(u64, u64, u32)> = b
            .tracks
            .iter()
            .filter(|t| t.name == FLUSH_TRACK.0)
            .flat_map(|t| t.slices.iter().map(|s| (s.start_ns, s.end_ns(), t.tid)))
            .collect();
        got.sort_unstable();
        let want: Vec<_> = flushes
            .iter()
            .map(|&(start, end, lane)| (start, end, FLUSH_TID + lane))
            .collect();
        assert_eq!(got, want);
    }
}

/// Nine flushes at once take the `tid`s 102 to 110; a tenth has none (111
/// is the stages'), and the run's write ends with an error that says so,
/// no file written.
#[cfg(target_os = "macos")]
#[test]
fn a_tenth_flush_at_once_ends_the_write() {
    use crate::trace::session::Tracer;
    use crate::trace::{TraceMode, tests::alone, trace_file_name};
    use crate::workloads::Params;
    if !alone("trace::gpu::tests::a_tenth_flush_at_once_ends_the_write") {
        return;
    }
    let _lock = rec::test_lock();
    let dir = std::env::temp_dir().join(format!("spinext-trace-lanes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |run: u32, flushes: u64| {
        let params = Params {
            trace: TraceMode::Write,
            trace_events: 64,
            ..Params::default()
        };
        let mut t = Tracer::start(&params).unwrap().expect("a tracer");
        t.record(true);
        for i in 0..flushes {
            rec::track_slice(FLUSH_TRACK, FLUSH_CB, 1_000 + i, 500, &[]);
        }
        t.record(false);
        t.end_block("block");
        t.finish(&dir, run, "made-up", String::new(), TraceMode::Write)
    };
    let nine = write(1, 9);
    let text = std::fs::read_to_string(dir.join(trace_file_name(1)));
    let ten = write(2, 10);
    let written = dir.join(trace_file_name(2)).exists();
    std::fs::remove_dir_all(&dir).unwrap();

    nine.unwrap();
    let file = TraceFile::read(&text.unwrap()).unwrap();
    let lanes = file.blocks[0]
        .tracks
        .iter()
        .filter(|t| t.name == FLUSH_TRACK.0);
    let tids: Vec<u32> = lanes.map(|t| t.tid).collect();
    assert_eq!(tids, (FLUSH_TID..STAGE_TID).collect::<Vec<_>>());
    let e = ten.expect_err("ten flushes at once");
    assert!(e.contains("flush"), "{e}");
    assert!(!written, "a file of a write that failed");
}

// ----------------------------------------------------------------- flows

fn file_slice(name: &str, cat: &str, start_ns: u64, dur_ns: u64, value: Option<u64>) -> Slice {
    Slice {
        name: name.into(),
        cat: cat.into(),
        start_ns,
        dur_ns,
        args: value
            .map(|v| ("value".to_string(), Arg::U64(v)))
            .into_iter()
            .collect(),
    }
}

/// A block from `t`: a flush of value 1 and a render of value 2, each
/// submitted on the CPU and run on the GPU; a `submit` of value 3 with no
/// GPU slice; a `flush_cb` of value 9 with no `submit`.
fn block(name: &str, t: u64) -> Block {
    let metal = |name, at, dur, value| file_slice(name, "metal", t + at, dur, value);
    let timing = |name, at, dur, value| file_slice(name, CATEGORY, t + at, dur, value);
    let track = |tid, name: &str, slices| Track {
        tid,
        name: name.into(),
        slices,
    };
    Block {
        name: name.into(),
        tracks: vec![
            track(
                1,
                MEASURE,
                vec![
                    timing("frame", 0, 10_000, None),
                    metal("flush", 100, 900, None),
                    metal(SUBMIT, 400, 101, Some(1)),
                    timing("render_call", 2_000, 1_000, None),
                    metal(SUBMIT, 2_500, 200, Some(2)),
                    metal(SUBMIT, 8_000, 100, Some(3)),
                ],
            ),
            track(
                FRAME_TID,
                FRAME_TRACK.0,
                vec![timing(FRAME_CB, 3_000, 2_001, Some(2))],
            ),
            track(
                FLUSH_TID,
                FLUSH_TRACK.0,
                vec![
                    timing(FLUSH_CB, 600, 500, Some(1)),
                    timing(FLUSH_CB, 1_500, 200, Some(9)),
                ],
            ),
        ],
        counters: vec![],
    }
}

fn two_blocks() -> TraceFile {
    TraceFile {
        meta: Meta::default(),
        blocks: vec![block("one", 1_000_000), block("two", 2_000_000)],
    }
}

/// The events of `text` with phase `ph`.
fn events(text: &str, ph: &str) -> Vec<Json> {
    let j: Json = serde_json::from_str(text).expect("strict JSON");
    let all = j["traceEvents"].as_array().expect("events");
    all.iter().filter(|e| e["ph"] == ph).cloned().collect()
}

/// `(pid, tid, nanoseconds, id)` of each event, by id.
fn ends(events: &[Json]) -> Vec<(u64, u64, u64, u64)> {
    let mut out: Vec<_> = events
        .iter()
        .map(|e| {
            let n = |k: &str| e[k].as_u64().unwrap_or_else(|| panic!("{k} of {e}"));
            let ns = (e["ts"].as_f64().expect("ts") * 1e3).round() as u64;
            (n("pid"), n("tid"), ns, n("id"))
        })
        .collect();
    out.sort_by_key(|e| e.3);
    out
}

/// An `s` and an `f` a commit: a `submit` and a GPU slice of one block
/// with one value, from the middle of the one to the middle of the other
/// (which starts after it: [`a_flow_starts_no_later_than_its_gpu_slice`]),
/// the ids distinct across two blocks whose values are the same. A value
/// with one end alone has no flow.
#[test]
fn a_flow_a_commit_with_ids_of_the_block() {
    let text = two_blocks().write();
    let (s, f) = (events(&text, "s"), events(&text, "f"));
    for e in s.iter().chain(&f) {
        assert_eq!(
            (&e["cat"], &e["name"]),
            (&FLOW_CAT.into(), &FLOW_NAME.into())
        );
    }
    assert!(f.iter().all(|e| e["bp"] == "e"), "an f binds to its slice");
    let id = |pid: u64, value: u64| (pid << 32) + value;
    let want = |ends: [(u64, u64); 2]| -> Vec<(u64, u64, u64, u64)> {
        [1u64, 2]
            .into_iter()
            .flat_map(|pid| {
                ends.map(|(tid, at)| {
                    let value = if at == ends[0].1 { 1 } else { 2 };
                    (pid, tid, pid * 1_000_000 + at, id(pid, value))
                })
            })
            .collect()
    };
    let same = |got: Vec<(u64, u64, u64, u64)>, want: Vec<(u64, u64, u64, u64)>| {
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (g, w) in got.iter().zip(&want) {
            assert_eq!((g.0, g.1, g.3), (w.0, w.1, w.3));
            near(g.2, w.2 as f64, "a slice's middle");
        }
    };
    same(ends(&s), want([(1, 450), (1, 2_600)]));
    let (frame, flush) = (u64::from(FRAME_TID), u64::from(FLUSH_TID));
    same(ends(&f), want([(flush, 850), (frame, 4_000)]));
}

/// A flow starts at the earlier of the middle of its `submit` and the GPU
/// slice's start, but not before the `submit` starts; it ends at the GPU
/// slice's middle in every case.
#[test]
fn a_flow_starts_no_later_than_its_gpu_slice() {
    // The submit runs from 2,500 to 2,700, its middle 2,600. By the GPU
    // slice's start and duration, where the flow starts.
    let cases = [
        (3_000, 2_000, 2_600), // after the submit
        (2_650, 2_000, 2_600), // in it, after its middle
        (2_601, 2_000, 2_600),
        (2_600, 2_000, 2_600), // at its middle
        (2_599, 2_000, 2_599),
        (2_550, 2_000, 2_550), // between its start and its middle
        (2_501, 2_000, 2_501),
        (2_500, 2_000, 2_500), // at its start
        (2_499, 2_000, 2_500),
        (2_000, 2_000, 2_500), // before it: a fault of the clocks
        (2_000, 100, 2_500),   // over before it: the flow's end stays too
    ];
    for (start, dur, from) in cases {
        let track = |tid, name: &str, slice| Track {
            tid,
            name: name.into(),
            slices: vec![slice],
        };
        let submit = file_slice(SUBMIT, "metal", 2_500, 200, Some(7));
        let cb = file_slice(FRAME_CB, CATEGORY, start, dur, Some(7));
        let text = TraceFile {
            meta: Meta::default(),
            blocks: vec![Block {
                name: "one".into(),
                tracks: vec![
                    track(1, MEASURE, submit),
                    track(FRAME_TID, FRAME_TRACK.0, cb),
                ],
                counters: vec![],
            }],
        }
        .write();
        let id = (1 << 32) + 7;
        let what = format!("a GPU slice of {dur} from {start}");
        assert_eq!(ends(&events(&text, "s")), [(1, 1, from, id)], "{what}");
        let f = [(1, u64::from(FRAME_TID), start + dur / 2, id)];
        assert_eq!(ends(&events(&text, "f")), f, "{what}");
    }
}

/// The flows are the writer's: a file with them is one event a line still,
/// reads back as the blocks it was written from, and is written again the
/// same.
#[test]
fn a_trace_with_flows_reads_back_equal() {
    let file = two_blocks();
    let text = file.write();
    assert_eq!(events(&text, "s").len(), 4);
    let j: Json = serde_json::from_str(&text).unwrap();
    let n = j["traceEvents"].as_array().unwrap().len();
    assert_eq!(text.lines().count(), n + 2);
    let back = TraceFile::read(&text).unwrap();
    assert_eq!(back, file);
    assert_eq!(back.write(), text);
}

/// A file without GPU slices has no flow, whatever its `submit`s.
#[test]
fn no_flow_without_a_gpu_slice() {
    let mut file = two_blocks();
    for b in &mut file.blocks {
        b.tracks.truncate(1);
    }
    let text = file.write();
    assert_eq!(events(&text, "s").len() + events(&text, "f").len(), 0);
    assert_eq!(TraceFile::read(&text).unwrap(), file);
}

// -------------------------------------------------------------- TRACE.md

/// `TRACE.md`'s table of the GPU slices, under the header `| Track |
/// Slice | Arguments |`: the tracks, names and arguments of section 5.
#[test]
fn trace_md_lists_the_gpu_slices() {
    let md = concat!(env!("CARGO_MANIFEST_DIR"), "/../../TRACE.md");
    let text = std::fs::read_to_string(md).unwrap();
    let mut lines = text.lines();
    let header = "| Track | Slice | Arguments |";
    assert!(lines.any(|l| l.trim() == header), "no table {header}");
    let got: Vec<String> = lines
        .skip(1)
        .take_while(|l| l.starts_with('|'))
        .map(|l| l.trim_matches('|').replace('`', ""))
        .map(|l| l.split('|').map(str::trim).collect::<Vec<_>>().join("; "))
        .collect();
    let mut want = vec![
        format!("{}; {FRAME_CB}; value, keys, passes", FRAME_TRACK.0),
        format!("{}; {FLUSH_CB}; value, early", FLUSH_TRACK.0),
    ];
    want.extend(STAGES.map(|s| format!("{}; {s}; cb_outside_span_us, clamped", STAGE_TRACK.0)));
    assert_eq!(got, want);
}
