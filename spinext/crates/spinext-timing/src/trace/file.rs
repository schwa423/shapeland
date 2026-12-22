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
//! ],"metadata":{"format":1,"build":"cd5aab8","level":"stage","clock_slack_ns":42,"dropped":0,"params":"size 1280x800"}}
//! ```
//!
//! - The first line is `{"traceEvents":[`, the last `],"metadata":{...}}`
//!   and a line feed; every line between holds one event, all but the last
//!   of them ending in a comma. The keys are in the order shown.
//! - Block `k` (from 0) is the process `pid` `k + 1`, its events after
//!   those of the block before: `process_name`, then for each track its
//!   `thread_name` and its slices (`X`) in the track's order, then the
//!   counters' values (`C`) in the order given.
//! - `ts` and `dur` are microseconds with three decimals: nanoseconds
//!   exactly.
//! - An argument that is a float is written with a point or an exponent;
//!   one that is not finite as the string `NaN`, `inf` or `-inf`.
//! - The file holds no string but the field names above and the ones in
//!   the [`TraceFile`] (D-41).

use std::collections::BTreeMap;

use spinext_trace::Drained;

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

/// A track of a block's trace.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Its thread's id in the file.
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
    /// `tid` 1 and first, also when it recorded nothing. The tracks that
    /// are not threads are left out (their step is t3).
    pub fn of(name: &str, drained: &Drained) -> Block {
        let _ = (name, drained);
        todo!()
    }
}

/// A trace file's `metadata`, but for [`FORMAT`] and [`LEVEL`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// The build, as `runs.tsv`'s.
    pub build: String,
    /// [`crate::trace::mapping::Mapping::slack_ns`].
    pub clock_slack_ns: u64,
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
        todo!()
    }

    /// Reads what [`write`](TraceFile::write) wrote, to the nanosecond.
    /// An error for text that is not strict JSON, another format's
    /// version, or an event the module does not name.
    pub fn read(text: &str) -> Result<TraceFile, String> {
        let _ = text;
        todo!()
    }
}
