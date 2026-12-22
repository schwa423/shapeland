// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The writer and the reader (design/021 section 4; D-41, section 7).

use serde_json::Value as Json;
use spinext_trace as rec;

use super::*;
use crate::trace::file::{CATEGORY, FORMAT, LEVEL, MEASURE};

/// Two blocks: the first with two tracks, nested slices, one argument of
/// each kind, times that microseconds in three decimals must carry
/// exactly; the second with a name that needs escapes.
fn sample() -> TraceFile {
    let measure = vec![
        slice(
            "frame",
            1_203_250,
            32_351_792,
            &[
                ("sample", Arg::U64(0)),
                ("host_wall_us", Arg::F64(32351.5)),
                ("host_cpu_us", Arg::F64(12.0)),
            ],
        ),
        slice("build", 1_203_417, 16_322_875, &[]),
        slice("wait", 17_526_300, 1, &[("less", Arg::I64(-3))]),
        slice(
            "release",
            17_526_301,
            0,
            &[("mode", Arg::Str("a \"b\"".into()))],
        ),
    ];
    let mut worker = slice("chunk", 9_007_199_254_740_993, 999, &items(u64::MAX));
    worker.cat = "simd".into();
    TraceFile {
        meta: Meta {
            build: "abc1234".into(),
            clock_slack_ns: 42,
            dropped: 7,
            params: "size 1280x800 tile 16".into(),
        },
        blocks: vec![
            Block {
                name: "render/glyph".into(),
                tracks: vec![
                    track(1, "measure", measure),
                    track(2, "thread-1", vec![worker]),
                ],
                counters: vec![
                    Counter {
                        name: "rasters_held".into(),
                        at_ns: 33_555_042,
                        value: 12,
                    },
                    Counter {
                        name: "flat_bytes_held".into(),
                        at_ns: 33_555_043,
                        value: u64::MAX,
                    },
                ],
            },
            Block {
                name: "tab\there; \"q\" \\ é".into(),
                tracks: vec![track(
                    1,
                    "measure",
                    vec![slice("frame", 40_000_000, 5, &[])],
                )],
                counters: vec![],
            },
        ],
    }
}

fn events(text: &str) -> Vec<Json> {
    let j: Json = serde_json::from_str(text).expect("strict JSON");
    j["traceEvents"].as_array().expect("events").clone()
}

/// The object form, strict: exactly `traceEvents` and `metadata`; one
/// event a line, between the first line and the last; the metadata's six
/// keys with the values given.
#[test]
#[ignore = "t1"]
fn the_file_is_strict_json_one_event_a_line() {
    let text = sample().write();
    let j: Json = serde_json::from_str(&text).expect("strict JSON");
    let keys: Vec<_> = j.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["metadata", "traceEvents"]);
    let events = events(&text);
    assert!(text.ends_with('\n'));
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], r#"{"traceEvents":["#);
    assert_eq!(lines.len(), events.len() + 2);
    for (line, event) in lines[1..].iter().zip(&events) {
        let one: Json = serde_json::from_str(line.trim_end_matches(',')).expect("a line's event");
        assert_eq!(one, *event);
    }
    assert!(lines.last().unwrap().starts_with(r#"],"metadata":{"#));
    assert_eq!(
        j["metadata"],
        serde_json::json!({"format": FORMAT, "build": "abc1234", "level": LEVEL,
            "clock_slack_ns": 42, "dropped": 7, "params": "size 1280x800 tile 16"})
    );
    let empty = TraceFile::default();
    let none: Json = serde_json::from_str(&empty.write()).expect("strict JSON, no event");
    assert_eq!(none["traceEvents"], serde_json::json!([]));
}

/// A block is a process: `pid` its ordinal from 1, its name an `M` event
/// before its others; each track an `M` event `thread_name`, the
/// measuring thread `tid` 1; every slice an `X` event, a
/// counter's value a `C` event, with their fields.
#[test]
#[ignore = "t1"]
fn the_events_are_the_blocks() {
    let events = events(&sample().write());
    let count = |ph: &str| events.iter().filter(|e| e["ph"] == ph).count();
    assert_eq!((count("M"), count("X"), count("C")), (5, 6, 2));
    assert_eq!(events.len(), 13);
    let pids: Vec<_> = events.iter().map(|e| e["pid"].as_u64().unwrap()).collect();
    assert_eq!(pids, [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2]);
    let names: Vec<_> = events.iter().filter(|e| e["ph"] == "M").collect();
    let name = |i: usize, name: &str, tid: Option<u64>, value: &str| {
        assert_eq!(names[i]["name"], name);
        assert_eq!(names[i]["args"]["name"], value);
        assert_eq!(names[i]["tid"].as_u64(), tid);
    };
    name(0, "process_name", None, "render/glyph");
    name(1, "thread_name", Some(1), MEASURE);
    name(2, "thread_name", Some(2), "thread-1");
    name(3, "process_name", None, "tab\there; \"q\" \\ é");
    name(4, "thread_name", Some(1), MEASURE);
    let named = |n: &str| events.iter().find(|e| e["name"] == n).unwrap();
    assert_eq!(
        *named("frame"),
        serde_json::json!({"ph": "X", "pid": 1, "tid": 1, "ts": 1203.250, "dur": 32351.792,
            "cat": "timing", "name": "frame",
            "args": {"sample": 0, "host_wall_us": 32351.5, "host_cpu_us": 12.0}})
    );
    assert_eq!(named("build")["args"], serde_json::json!({}));
    assert_eq!(named("chunk")["cat"], "simd");
    assert_eq!(
        *named("rasters_held"),
        serde_json::json!({"ph": "C", "pid": 1, "ts": 33555.042, "cat": CATEGORY,
            "name": "rasters_held", "args": {"value": 12}})
    );
}

/// `ts` and `dur` are written in microseconds with three decimals, zeros
/// kept.
#[test]
#[ignore = "t1"]
fn times_are_microseconds_with_three_decimals() {
    let text = sample().write();
    assert!(text.contains(r#""ts":1203.250,"dur":32351.792,"#), "{text}");
    assert!(text.contains(r#""ts":17526.300,"dur":0.001,"#), "{text}");
    assert!(text.contains(r#""ts":40000.000,"dur":0.005,"#), "{text}");
    assert!(text.contains(r#""dur":0.000,"#), "{text}");
}

/// A written trace reads back equal, to the nanosecond, escapes, extreme
/// counts and each argument's kind included; so does an empty one; text
/// that is not strict JSON and another format's version are errors.
#[test]
#[ignore = "t1"]
fn a_written_trace_reads_back_equal() {
    let mut f = sample();
    // A time of over 100 days in nanoseconds: past what 1,000 x a double's
    // microseconds gives exactly, so not among the times promised.
    f.blocks[0].tracks[1].slices[0].start_ns = 86_400_000_000_001;
    let text = f.write();
    assert_eq!(TraceFile::read(&text).unwrap(), f);
    let empty = TraceFile::default();
    assert_eq!(TraceFile::read(&empty.write()).unwrap(), empty);
    assert!(TraceFile::read(&text.replacen("},\n", "},,\n", 1)).is_err());
    assert!(TraceFile::read(&text[..text.len() / 2]).is_err());
    let other = text.replacen(r#""format":1"#, r#""format":2"#, 1);
    assert_ne!(other, text);
    assert!(TraceFile::read(&other).is_err());
}

/// D-41: every string of the file, keys apart, is one the test gave the
/// writer or one the format fixes; the keys are the format's and the
/// arguments'.
#[test]
#[ignore = "t1"]
fn every_string_is_one_given() {
    fn walk(j: &Json, keys: &mut Vec<String>, values: &mut Vec<String>) {
        match j {
            Json::String(s) => values.push(s.clone()),
            Json::Array(a) => a.iter().for_each(|j| walk(j, keys, values)),
            Json::Object(o) => o.iter().for_each(|(k, j)| {
                keys.push(k.clone());
                walk(j, keys, values);
            }),
            _ => {}
        }
    }
    let f = sample();
    let (mut keys, mut values) = (vec![], vec![]);
    walk(
        &serde_json::from_str(&f.write()).expect("strict JSON"),
        &mut keys,
        &mut values,
    );
    let mut given = vec![
        "M",
        "X",
        "C",
        "process_name",
        "thread_name",
        LEVEL,
        CATEGORY,
        "simd",
        "abc1234",
        "size 1280x800 tile 16",
        "a \"b\"",
    ];
    let mut known = vec![
        "traceEvents",
        "metadata",
        "ph",
        "pid",
        "tid",
        "ts",
        "dur",
        "cat",
        "name",
        "args",
        "value",
        "format",
        "build",
        "level",
        "clock_slack_ns",
        "dropped",
        "params",
    ];
    for b in &f.blocks {
        given.push(&b.name);
        given.extend(b.counters.iter().map(|c| c.name.as_str()));
        for t in &b.tracks {
            given.push(&t.name);
            for s in &t.slices {
                given.push(&s.name);
                known.extend(s.args.keys().map(String::as_str));
            }
        }
    }
    for v in &values {
        assert!(given.contains(&v.as_str()), "a string of its own: {v:?}");
    }
    for k in &keys {
        assert!(known.contains(&k.as_str()), "a key of its own: {k:?}");
    }
}

/// A block of what the recorder drained: `measure` is `tid` 1 wherever
/// it was registered, the other threads follow in order, a `Track` is
/// left out; a category the recorder left empty is `timing`; a signed
/// argument that is not negative is an unsigned one, a float that is not
/// finite its text.
#[test]
#[ignore = "t1"]
fn a_block_of_a_drained_session() {
    let slice = |name, cat, args: &[(&'static str, rec::Value)]| rec::Slice {
        name,
        cat,
        start_ns: 10,
        dur_ns: 5,
        args: args.to_vec(),
    };
    let thread = |name: &str, thread, slices| rec::TrackSlices {
        name: name.into(),
        thread,
        slices,
    };
    let args = [
        ("a", rec::Value::I64(4)),
        ("b", rec::Value::I64(-4)),
        ("c", rec::Value::F64(f64::NAN)),
        ("d", rec::Value::Str("s")),
    ];
    let drained = rec::Drained {
        tracks: vec![
            thread("thread-0", true, vec![slice("register", "", &[])]),
            thread(MEASURE, true, vec![slice("frame", "metal", &args)]),
            thread("lane", true, vec![slice("x", "simd", &[])]),
            thread("gpu", false, vec![slice("y", "", &[])]),
        ],
        counters: vec![rec::Counter {
            name: "held",
            at_ns: 11,
            value: 3,
        }],
        dropped: 1,
    };
    let b = Block::of("block", &drained);
    assert_eq!(b.name, "block");
    let tracks: Vec<_> = b.tracks.iter().map(|t| (t.tid, t.name.as_str())).collect();
    assert_eq!(tracks, [(1, MEASURE), (2, "thread-0"), (3, "lane")]);
    let frame = &b.tracks[0].slices[0];
    assert_eq!(
        (frame.name.as_str(), frame.cat.as_str()),
        ("frame", "metal")
    );
    assert_eq!((frame.start_ns, frame.dur_ns), (10, 5));
    let want = [
        ("a", Arg::U64(4)),
        ("b", Arg::I64(-4)),
        ("c", Arg::Str("NaN".into())),
        ("d", Arg::Str("s".into())),
    ];
    assert_eq!(frame.args, want.map(|(k, v)| (k.to_string(), v)).into());
    assert_eq!(b.tracks[1].slices[0].cat, CATEGORY);
    assert_eq!(b.tracks[2].slices[0].cat, "simd");
    assert_eq!(
        (b.counters[0].name.as_str(), b.counters[0].value),
        ("held", 3)
    );
    let none = Block::of("none", &rec::Drained::default());
    assert_eq!(none.tracks, [track(1, MEASURE, vec![])]);
}
