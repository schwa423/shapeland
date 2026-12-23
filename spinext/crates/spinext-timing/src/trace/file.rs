// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The trace file (design/021 section 4): Chrome JSON in its object form,
//! strict, one event a line, written by hand and read back with
//! `serde_json`.
//!
//! ```json
//! {"traceEvents":[
//! {"ph":"M","pid":1,"name":"process_name","args":{"name":"render/glyph"}},
//! {"ph":"M","pid":1,"tid":1,"name":"thread_name","args":{"name":"measure"}},
//! {"ph":"X","pid":1,"tid":1,"ts":1203.250,"dur":32351.792,"cat":"timing","name":"frame","args":{"sample":0}},
//! {"ph":"C","pid":1,"ts":33555.042,"cat":"timing","name":"rasters_held","args":{"value":12}}
//! {"ph":"s","pid":1,"tid":1,"ts":1500.000,"cat":"flow","name":"commit","id":4294967303}
//! {"ph":"f","pid":1,"tid":101,"ts":9000.000,"cat":"flow","name":"commit","id":4294967303,"bp":"e"}
//! ],"metadata":{"format":1,"build":"cd5aab8","level":"stage","clock_slack_ns":42,"gpu_clock_error_ns":84,"dropped":0,"params":"size 1280x800"}}
//! ```
//!
//! - The first line is `{"traceEvents":[`, the last `],"metadata":{...}}`
//!   and a line feed; every line between holds one event, all but the last
//!   of them ending in a comma. The keys are in the order shown;
//!   `gpu_clock_error_ns` is there only when every block had a GPU clock.
//! - Block `k` (from 0) is the process `pid` `k + 1`, its events after
//!   those of the block before: `process_name`, then for each track its
//!   `thread_name` and its slices (`X`) in the track's order, then the
//!   counters' values (`C`) in the order given, then its flows.
//! - A flow is a commit: from a [`SUBMIT`] slice (`s`) to the middle of
//!   the GPU slice with the same `value` in the same block (`f`), its `id`
//!   the block's `pid` in the upper 32 bits plus the value. The `s` is at
//!   the earlier of the `submit`'s middle and the GPU slice's start, since
//!   a reader drops a flow that ends before it starts, but never before the
//!   `submit`'s own start, so that it stays in that slice.
//!   A value with one of the two alone has none. The writer makes them
//!   from the slices, and the reader drops them.
//! - `ts` and `dur` are microseconds with three decimals: nanoseconds
//!   exactly.
//! - An argument that is a float is written with a point or an exponent;
//!   one that is not finite as the string `NaN`, `inf` or `-inf`.
//! - The file holds no string but the field names above and the ones in
//!   the [`TraceFile`] (D-41).

use std::collections::BTreeMap;

use serde_json::Value as Json;
use spinext_trace::Drained;

use super::gpu::{
    FLOW_CAT, FLOW_NAME, FLUSH_CB, FLUSH_TID, FLUSH_TRACK, FRAME_CB, FRAME_TID, FRAME_TRACK,
    STAGE_TID, STAGE_TRACK, SUBMIT,
};

/// The file format's version (`metadata`'s `format`).
pub const FORMAT: u64 = 1;
/// The level of the sites recorded (`metadata`'s `level`).
pub const LEVEL: &str = "stage";
/// The measuring thread's track name, `tid` 1.
pub const MEASURE: &str = "measure";
/// The root slice's name.
pub const FRAME: &str = "frame";
/// The category of what the recorder gives none: `register`, a counter,
/// a slice of `track_slice`. All are the harness's.
pub const CATEGORY: &str = "timing";

/// An argument as the file holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// An integer of 0 or more.
    U64(u64),
    /// A negative integer.
    I64(i64),
    /// A finite float.
    F64(f64),
    /// A string.
    Str(String),
}

impl Arg {
    /// Its value as a number; `None` for a string.
    pub fn number(&self) -> Option<f64> {
        match self {
            Arg::U64(v) => Some(*v as f64),
            Arg::I64(v) => Some(*v as f64),
            Arg::F64(v) => Some(*v),
            Arg::Str(_) => None,
        }
    }
}

impl From<spinext_trace::Value> for Arg {
    fn from(v: spinext_trace::Value) -> Arg {
        use spinext_trace::Value;
        match v {
            Value::U64(v) => Arg::U64(v),
            Value::I64(v) => u64::try_from(v).map_or(Arg::I64(v), Arg::U64),
            Value::F64(v) if v.is_finite() => Arg::F64(v),
            Value::F64(v) => Arg::Str(v.to_string()),
            Value::Str(v) => Arg::Str(v.into()),
        }
    }
}

/// A slice in a block's trace.
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    /// Its name.
    pub name: String,
    /// Its category: its crate.
    pub cat: String,
    /// Its start, nanoseconds on the recorder's clock.
    pub start_ns: u64,
    /// Its duration, nanoseconds.
    pub dur_ns: u64,
    /// Its arguments.
    pub args: BTreeMap<String, Arg>,
}

impl Slice {
    /// Its end, nanoseconds.
    pub fn end_ns(&self) -> u64 {
        self.start_ns + self.dur_ns
    }
}

impl From<&spinext_trace::Slice> for Slice {
    fn from(s: &spinext_trace::Slice) -> Slice {
        Slice {
            name: s.name.into(),
            cat: if s.cat.is_empty() { CATEGORY } else { s.cat }.into(),
            start_ns: s.start_ns,
            dur_ns: s.dur_ns,
            args: s
                .args
                .iter()
                .map(|&(k, v)| (k.to_string(), v.into()))
                .collect(),
        }
    }
}

/// A track of a block's trace.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Its thread's id in the file; a GPU track's is one of
    /// [`super::gpu`]'s.
    pub tid: u32,
    /// Its name.
    pub name: String,
    /// Its slices, each before the ones it holds.
    pub slices: Vec<Slice>,
}

/// A counter's value at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counter {
    /// The counter's name.
    pub name: String,
    /// When, nanoseconds on the recorder's clock.
    pub at_ns: u64,
    /// Its value.
    pub value: u64,
}

/// One block's trace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    /// The block's name.
    pub name: String,
    /// Its tracks, the measuring thread's ([`MEASURE`], `tid` 1) first.
    pub tracks: Vec<Track>,
    /// Its counters' values.
    pub counters: Vec<Counter>,
}

impl Block {
    /// The block `name` as `drained` after it: the threads `tid` 1 upward
    /// in the recorder's order but the one named [`MEASURE`], which is
    /// `tid` 1 and first, also when it recorded nothing; then the GPU
    /// tracks of [`super::gpu`] that have slices, by `tid`: the renders'
    /// command buffers, the flushes' in as many lanes as overlap, and the
    /// stages. A track that is neither a thread nor one of these is left
    /// out.
    pub fn of(name: &str, drained: &Drained) -> Block {
        let mut tracks = vec![Track {
            tid: 1,
            name: MEASURE.into(),
            slices: Vec::new(),
        }];
        for t in drained.tracks.iter().filter(|t| t.thread) {
            let slices = t.slices.iter().map(Slice::from);
            if t.name == MEASURE {
                tracks[0].slices.extend(slices);
            } else {
                let tid = tracks.len() as u32 + 1;
                tracks.push(Track {
                    tid,
                    name: t.name.clone(),
                    slices: slices.collect(),
                });
            }
        }
        let gpu = |track: spinext_trace::Track| -> Vec<Slice> {
            let of = drained.tracks.iter();
            of.filter(|t| !t.thread && t.name == track.0)
                .flat_map(|t| t.slices.iter().map(Slice::from))
                .collect()
        };
        let mut add = |tid, track: spinext_trace::Track, slices: Vec<Slice>| {
            if !slices.is_empty() {
                tracks.push(Track {
                    tid,
                    name: track.0.into(),
                    slices,
                });
            }
        };
        add(FRAME_TID, FRAME_TRACK, gpu(FRAME_TRACK));
        for (tid, lane) in (FLUSH_TID..).zip(lanes(gpu(FLUSH_TRACK))) {
            add(tid, FLUSH_TRACK, lane);
        }
        add(STAGE_TID, STAGE_TRACK, gpu(STAGE_TRACK));
        let counters = drained.counters.iter().map(|c| Counter {
            name: c.name.into(),
            at_ns: c.at_ns,
            value: c.value,
        });
        Block {
            name: name.into(),
            tracks,
            counters: counters.collect(),
        }
    }

    /// The commits of the block whose process is `pid`, each as its flow's
    /// `id` and the ends `(tid, nanoseconds)` it joins, in the order of the
    /// GPU slices.
    fn flows(&self, pid: usize) -> Vec<(u64, [(u32, u64); 2])> {
        let of = |names: &[&str]| -> Vec<(u64, (u32, &Slice))> {
            let mut out = Vec::new();
            for t in &self.tracks {
                for s in t.slices.iter().filter(|s| names.contains(&s.name.as_str())) {
                    if let Some(Arg::U64(value)) = s.args.get("value") {
                        out.push((*value, (t.tid, s)));
                    }
                }
            }
            out
        };
        let middle = |s: &Slice| s.start_ns + s.dur_ns / 2;
        let submits: BTreeMap<u64, (u32, &Slice)> = of(&[SUBMIT]).into_iter().collect();
        of(&[FRAME_CB, FLUSH_CB])
            .into_iter()
            .filter_map(|(value, (gpu_tid, gpu))| {
                let &(tid, submit) = submits.get(&value)?;
                let from = middle(submit).min(gpu.start_ns).max(submit.start_ns);
                let ends = [(tid, from), (gpu_tid, middle(gpu))];
                Some((((pid as u64) << 32) + value, ends))
            })
            .collect()
    }
}

/// `slices` in lanes without overlap: each, in the order of their starts,
/// in the first lane whose last slice has ended by then.
fn lanes(mut slices: Vec<Slice>) -> Vec<Vec<Slice>> {
    slices.sort_by_key(|s| s.start_ns);
    let mut lanes: Vec<Vec<Slice>> = Vec::new();
    for s in slices {
        let free = |lane: &&mut Vec<Slice>| lane.last().is_none_or(|l| l.end_ns() <= s.start_ns);
        match lanes.iter_mut().find(free) {
            Some(lane) => lane.push(s),
            None => lanes.push(vec![s]),
        }
    }
    lanes
}

/// A trace file's `metadata`, but for [`FORMAT`] and [`LEVEL`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// The build, as `runs.tsv`'s.
    pub build: String,
    /// [`crate::trace::mapping::Mapping::slack_ns`].
    pub clock_slack_ns: u64,
    /// The largest [`crate::trace::clocks::GpuClock::error_ns`] a block's
    /// stages were placed with; `None`, and no key in the file, when a
    /// block's were placed without a clock.
    pub gpu_clock_error_ns: Option<u64>,
    /// Events dropped over the run.
    pub dropped: u64,
    /// The run's `params` item.
    pub params: String,
}

/// A run's trace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TraceFile {
    /// Its metadata.
    pub meta: Meta,
    /// Its blocks, in the order run.
    pub blocks: Vec<Block>,
}

impl TraceFile {
    /// The file's text, as the module says.
    pub fn write(&self) -> String {
        let mut events: Vec<String> = Vec::new();
        for (k, b) in self.blocks.iter().enumerate() {
            let pid = k + 1;
            events.push(format!(
                r#"{{"ph":"M","pid":{pid},"name":"process_name","args":{{"name":{}}}}}"#,
                quoted(&b.name)
            ));
            for t in &b.tracks {
                let tid = t.tid;
                events.push(format!(
                    r#"{{"ph":"M","pid":{pid},"tid":{tid},"name":"thread_name","args":{{"name":{}}}}}"#,
                    quoted(&t.name)
                ));
                for s in &t.slices {
                    let args: Vec<String> = s
                        .args
                        .iter()
                        .map(|(k, v)| format!("{}:{}", quoted(k), json(v)))
                        .collect();
                    events.push(format!(
                        r#"{{"ph":"X","pid":{pid},"tid":{tid},"ts":{},"dur":{},"cat":{},"name":{},"args":{{{}}}}}"#,
                        us(s.start_ns),
                        us(s.dur_ns),
                        quoted(&s.cat),
                        quoted(&s.name),
                        args.join(",")
                    ));
                }
            }
            for c in &b.counters {
                events.push(format!(
                    r#"{{"ph":"C","pid":{pid},"ts":{},"cat":"{CATEGORY}","name":{},"args":{{"value":{}}}}}"#,
                    us(c.at_ns),
                    quoted(&c.name),
                    c.value
                ));
            }
            for (id, [(tid, at), (gpu_tid, gpu_at)]) in b.flows(pid) {
                events.push(format!(
                    r#"{{"ph":"s","pid":{pid},"tid":{tid},"ts":{},"cat":"{FLOW_CAT}","name":"{FLOW_NAME}","id":{id}}}"#,
                    us(at)
                ));
                events.push(format!(
                    r#"{{"ph":"f","pid":{pid},"tid":{gpu_tid},"ts":{},"cat":"{FLOW_CAT}","name":"{FLOW_NAME}","id":{id},"bp":"e"}}"#,
                    us(gpu_at)
                ));
            }
        }
        let mut text = String::from("{\"traceEvents\":[\n");
        if !events.is_empty() {
            text.push_str(&events.join(",\n"));
            text.push('\n');
        }
        let m = &self.meta;
        let gpu_clock_error = m
            .gpu_clock_error_ns
            .map_or_else(String::new, |ns| format!(r#""gpu_clock_error_ns":{ns},"#));
        text.push_str(&format!(
            r#"],"metadata":{{"format":{FORMAT},"build":{},"level":"{LEVEL}","clock_slack_ns":{},{gpu_clock_error}"dropped":{},"params":{}}}}}"#,
            quoted(&m.build),
            m.clock_slack_ns,
            m.dropped,
            quoted(&m.params)
        ));
        text.push('\n');
        text
    }

    /// Reads what [`write`](TraceFile::write) wrote, to the nanosecond.
    /// An error for text that is not strict JSON, another format's
    /// version, or an event the module does not name.
    pub fn read(text: &str) -> Result<TraceFile, String> {
        let j: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let m = &j["metadata"];
        let format = count(m, "format")?;
        if format != FORMAT {
            return Err(format!(
                "format {format}: this harness reads format {FORMAT}"
            ));
        }
        let mut file = TraceFile {
            meta: Meta {
                build: string(m, "build")?,
                clock_slack_ns: count(m, "clock_slack_ns")?,
                gpu_clock_error_ns: m
                    .get("gpu_clock_error_ns")
                    .map(|_| count(m, "gpu_clock_error_ns"))
                    .transpose()?,
                dropped: count(m, "dropped")?,
                params: string(m, "params")?,
            },
            blocks: Vec::new(),
        };
        let events = j["traceEvents"].as_array().ok_or("no traceEvents")?;
        for (i, e) in events.iter().enumerate() {
            file.take(e).map_err(|m| format!("event {i}: {m}"))?;
        }
        Ok(file)
    }

    /// Adds the event `e`: a new block, or to the last one.
    fn take(&mut self, e: &Json) -> Result<(), String> {
        let (ph, name) = (string(e, "ph")?, string(e, "name")?);
        let (pid, last) = (count(e, "pid")?, self.blocks.len() as u64);
        if (ph.as_str(), name.as_str()) == ("M", "process_name") {
            if pid != last + 1 {
                return Err(format!("process {pid} after {last}"));
            }
            self.blocks.push(Block {
                name: string(&e["args"], "name")?,
                ..Block::default()
            });
            return Ok(());
        }
        let block = self
            .blocks
            .last_mut()
            .filter(|_| pid == last)
            .ok_or_else(|| format!("an event of process {pid} after process {last}'s name"))?;
        let tid = || u32::try_from(count(e, "tid")?).map_err(|_| "a tid past 32 bits".to_string());
        match (ph.as_str(), name.as_str()) {
            ("M", "thread_name") => block.tracks.push(Track {
                tid: tid()?,
                name: string(&e["args"], "name")?,
                slices: Vec::new(),
            }),
            ("X", _) => {
                let tid = tid()?;
                let args = e["args"].as_object().ok_or("no args")?;
                let slice = Slice {
                    name,
                    cat: string(e, "cat")?,
                    start_ns: ns(e, "ts")?,
                    dur_ns: ns(e, "dur")?,
                    args: args
                        .iter()
                        .map(|(k, v)| Ok((k.clone(), arg(v).ok_or(format!("the argument {k}"))?)))
                        .collect::<Result<_, String>>()?,
                };
                block
                    .tracks
                    .iter_mut()
                    .find(|t| t.tid == tid)
                    .ok_or_else(|| format!("no thread {tid}"))?
                    .slices
                    .push(slice);
            }
            ("C", _) => block.counters.push(Counter {
                name,
                at_ns: ns(e, "ts")?,
                value: count(&e["args"], "value")?,
            }),
            // Made again from the slices when written.
            ("s" | "f", FLOW_NAME) => {}
            _ => return Err(format!("{ph:?} {name:?} is not an event of this format")),
        }
        Ok(())
    }
}

/// `s` as a JSON string.
fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Nanoseconds as microseconds with three decimals.
fn us(ns: u64) -> String {
    format!("{}.{:03}", ns / 1000, ns % 1000)
}

/// An argument as JSON.
fn json(a: &Arg) -> String {
    match a {
        Arg::U64(v) => v.to_string(),
        Arg::I64(v) => v.to_string(),
        // `Debug` keeps the point or the exponent; `Display` may not.
        Arg::F64(v) if v.is_finite() => format!("{v:?}"),
        Arg::F64(v) => quoted(&v.to_string()),
        Arg::Str(s) => quoted(s),
    }
}

/// An argument read back.
fn arg(j: &Json) -> Option<Arg> {
    match j {
        Json::String(s) => Some(Arg::Str(s.clone())),
        Json::Number(n) => n
            .as_u64()
            .map(Arg::U64)
            .or_else(|| n.as_i64().map(Arg::I64))
            .or_else(|| n.as_f64().map(Arg::F64)),
        _ => None,
    }
}

fn string(j: &Json, key: &str) -> Result<String, String> {
    j[key]
        .as_str()
        .map(Into::into)
        .ok_or_else(|| format!("no string {key}"))
}

fn count(j: &Json, key: &str) -> Result<u64, String> {
    j[key].as_u64().ok_or_else(|| format!("no count {key}"))
}

/// The microseconds `key` in nanoseconds: exact for a time of up to 100
/// days, whose three decimals a double holds.
fn ns(j: &Json, key: &str) -> Result<u64, String> {
    j[key]
        .as_f64()
        .filter(|us| *us >= 0.0)
        .map(|us| (us * 1e3).round() as u64)
        .ok_or_else(|| format!("no time {key}"))
}
