// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The harness's three files (design/009, "Measurement method", Files):
//! `runs.tsv` (one row per run), `samples.tsv` (one row per sample) and
//! `summary.tsv` (one row per block row), each tab-separated with `#`
//! header lines carrying the parameters, as `spinext/reports/data/` holds.
//!
//! The format, shared by the three files:
//!
//! - zero or more header lines `# key: value` (the key is everything
//!   before the first `": "`, and may not contain `": "`; a line `# text`
//!   without `": "` has the empty key and `text` as its value);
//! - one line of column names, tab-separated;
//! - one line per record, tab-separated, as many fields as columns.
//!
//! A field holds a value escaped so that it contains no tab or line break:
//! backslash as `\\`, tab as `\t`, line feed as `\n`, carriage return as
//! `\r`. An absent value (`None`) is written `-`; a present string that is
//! exactly `-` is written `\-`. Header values are escaped the same way.
//! Numbers are written with Rust's `Display`, which for `f64` is the
//! shortest form that parses back to the same value, so a reader returns
//! exactly what a writer wrote.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, BufRead, Write};

use crate::profile::CoreType;
use crate::stats::{EstablishedRule, SlowThresholds};

/// A parse error, with the 1-based line it was found on.
#[derive(Debug)]
pub struct TsvError {
    /// The 1-based line number (0 for an error not tied to a line).
    pub line: usize,
    /// What was wrong.
    pub message: String,
}

impl fmt::Display for TsvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for TsvError {}

impl From<io::Error> for TsvError {
    fn from(e: io::Error) -> Self {
        TsvError {
            line: 0,
            message: e.to_string(),
        }
    }
}

fn err(line: usize, message: impl Into<String>) -> TsvError {
    TsvError {
        line,
        message: message.into(),
    }
}

/// Escapes `s` for a field: `\` `\t` `\n` `\r` as described in the module
/// documentation, and a lone `-` as `\-`.
///
/// ```
/// use spinext_timing::tsv::{escape, unescape};
/// assert_eq!(escape("a\tb"), "a\\tb");
/// assert_eq!(escape("-"), "\\-");
/// assert_eq!(unescape(&escape("x\\y\n")).unwrap(), "x\\y\n");
/// ```
pub fn escape(s: &str) -> String {
    if s == "-" {
        return "\\-".to_string();
    }
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

/// The inverse of [`escape`]; `None` on an unknown escape or a trailing
/// backslash.
pub fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(ch) = it.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match it.next()? {
            '\\' => out.push('\\'),
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            '-' => out.push('-'),
            _ => return None,
        }
    }
    Some(out)
}

/// A table as read: header pairs, column names, and the raw (escaped)
/// fields of each record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// The `# key: value` lines, in order, unescaped.
    pub header: Vec<(String, String)>,
    /// The column names.
    pub columns: Vec<String>,
    /// Each record's fields, still escaped (`-` for an absent value).
    pub rows: Vec<Vec<String>>,
}

/// Writes a table: the header lines, the column line, then `rows`, whose
/// fields must already be escaped (see [`field`] and [`opt_field`]).
/// A pair with the empty key is written `# value`, or `# : value` when the
/// value contains `": "`. Panics if a header key contains `": "` or a
/// row's length differs from `columns`'s.
pub fn write_table(
    mut w: impl Write,
    header: &[(String, String)],
    columns: &[&str],
    rows: &[Vec<String>],
) -> io::Result<()> {
    for (k, v) in header {
        assert!(!k.contains(": "), "a header key contains \": \"");
        if k.is_empty() && !v.contains(": ") {
            writeln!(w, "# {}", escape(v))?;
        } else {
            writeln!(w, "# {}: {}", escape(k), escape(v))?;
        }
    }
    writeln!(w, "{}", columns.join("\t"))?;
    for r in rows {
        assert_eq!(
            r.len(),
            columns.len(),
            "a row's length differs from the columns'"
        );
        writeln!(w, "{}", r.join("\t"))?;
    }
    Ok(())
}

/// Reads a table written by [`write_table`]. Every record must have as
/// many fields as there are columns.
pub fn read_table(r: impl BufRead) -> Result<Table, TsvError> {
    let mut t = Table::default();
    let mut have_columns = false;
    for (i, line) in r.lines().enumerate() {
        let n = i + 1;
        let line = line?;
        let line = line.strip_suffix('\r').unwrap_or(&line);
        if !have_columns {
            if let Some(h) = line.strip_prefix('#') {
                let h = h.strip_prefix(' ').unwrap_or(h);
                let (k, v) = match h.split_once(": ") {
                    Some((k, v)) => (k, v),
                    None => ("", h),
                };
                let k = unescape(k).ok_or_else(|| err(n, "bad escape in a header key"))?;
                let v = unescape(v).ok_or_else(|| err(n, "bad escape in a header value"))?;
                t.header.push((k, v));
                continue;
            }
            t.columns = line.split('\t').map(str::to_string).collect();
            have_columns = true;
            continue;
        }
        let fields: Vec<String> = line.split('\t').map(str::to_string).collect();
        if fields.len() != t.columns.len() {
            return Err(err(
                n,
                format!("{} fields, {} columns", fields.len(), t.columns.len()),
            ));
        }
        t.rows.push(fields);
    }
    if !have_columns {
        return Err(err(0, "no column line"));
    }
    Ok(t)
}

/// A present value as a field: its `Display`, escaped.
pub fn field(v: impl fmt::Display) -> String {
    escape(&v.to_string())
}

/// An optional value as a field: [`field`] of the value, or `-`.
pub fn opt_field<T: fmt::Display>(v: &Option<T>) -> String {
    match v {
        Some(v) => field(v),
        None => "-".to_string(),
    }
}

/// Parses a field written by [`field`]; `line` is for the error.
pub fn parse_field<T: std::str::FromStr>(
    s: &str,
    line: usize,
    column: &str,
) -> Result<T, TsvError> {
    let u = unescape(s).ok_or_else(|| err(line, format!("{column}: bad escape")))?;
    u.parse()
        .map_err(|_| err(line, format!("{column}: cannot parse {u:?}")))
}

/// Parses a field written by [`opt_field`].
pub fn parse_opt<T: std::str::FromStr>(
    s: &str,
    line: usize,
    column: &str,
) -> Result<Option<T>, TsvError> {
    if s == "-" {
        Ok(None)
    } else {
        parse_field(s, line, column).map(Some)
    }
}

/// The header pairs that record slow thresholds and the established rule:
/// keys `slow_row_threshold`, `slow_chain_threshold`, `established_min_runs`,
/// `established_confidence`, `established_resamples`, `established_seed`,
/// `established_band_lo`, `established_band_hi`.
pub fn method_params(slow: &SlowThresholds, rule: &EstablishedRule) -> Vec<(String, String)> {
    vec![
        ("slow_row_threshold".into(), slow.row.to_string()),
        ("slow_chain_threshold".into(), slow.chain.to_string()),
        ("established_min_runs".into(), rule.min_runs.to_string()),
        ("established_confidence".into(), rule.confidence.to_string()),
        ("established_resamples".into(), rule.resamples.to_string()),
        ("established_seed".into(), rule.seed.to_string()),
        ("established_band_lo".into(), rule.band_lo.to_string()),
        ("established_band_hi".into(), rule.band_hi.to_string()),
    ]
}

/// Reads back what [`method_params`] wrote; `None` if a key is missing or
/// does not parse.
pub fn parse_method_params(
    header: &[(String, String)],
) -> Option<(SlowThresholds, EstablishedRule)> {
    fn get<T: std::str::FromStr>(h: &[(String, String)], k: &str) -> Option<T> {
        h.iter().find(|(key, _)| key == k)?.1.parse().ok()
    }
    Some((
        SlowThresholds {
            row: get(header, "slow_row_threshold")?,
            chain: get(header, "slow_chain_threshold")?,
        },
        EstablishedRule {
            min_runs: get(header, "established_min_runs")?,
            confidence: get(header, "established_confidence")?,
            resamples: get(header, "established_resamples")?,
            seed: get(header, "established_seed")?,
            band_lo: get(header, "established_band_lo")?,
            band_hi: get(header, "established_band_hi")?,
        },
    ))
}

/// One row of `runs.tsv`: a run, the build that made it, its flags, and
/// its machine state and profile readback as named items.
#[derive(Clone, Debug, PartialEq)]
pub struct RunRecord {
    /// The run's number within the invocation.
    pub run: u32,
    /// The build (a commit, or a binary's name).
    pub build: String,
    /// Flags, as one string (for example `not-frontmost`); empty for none.
    pub flags: String,
    /// The per-run items, by name (as [`crate::state::RunState::items`]
    /// gives them). A run without an item another run has writes `-`.
    pub items: BTreeMap<String, String>,
}

/// `runs.tsv`: header pairs and one [`RunRecord`] per run. Columns: `run`,
/// `build`, `flags`, then every item name any run has, sorted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunsFile {
    /// The header pairs.
    pub header: Vec<(String, String)>,
    /// The runs.
    pub runs: Vec<RunRecord>,
}

const RUN_FIXED: [&str; 3] = ["run", "build", "flags"];

impl RunsFile {
    /// Writes the file.
    pub fn write(&self, w: impl Write) -> io::Result<()> {
        let keys: BTreeSet<&str> = self
            .runs
            .iter()
            .flat_map(|r| r.items.keys().map(String::as_str))
            .collect();
        let mut columns: Vec<&str> = RUN_FIXED.to_vec();
        columns.extend(keys.iter().copied());
        let rows: Vec<Vec<String>> = self
            .runs
            .iter()
            .map(|r| {
                let mut row = vec![field(r.run), escape(&r.build), escape(&r.flags)];
                row.extend(keys.iter().map(|k| opt_field(&r.items.get(*k))));
                row
            })
            .collect();
        write_table(w, &self.header, &columns, &rows)
    }

    /// Reads a file [`write`](Self::write) wrote.
    pub fn read(r: impl BufRead) -> Result<Self, TsvError> {
        let t = read_table(r)?;
        if t.columns.len() < 3 || t.columns[..3] != RUN_FIXED {
            return Err(err(0, "runs.tsv must start with columns run, build, flags"));
        }
        let first = t.header.len() + 2;
        let mut runs = Vec::with_capacity(t.rows.len());
        for (i, row) in t.rows.iter().enumerate() {
            let n = first + i;
            let mut items = BTreeMap::new();
            for (c, f) in t.columns[3..].iter().zip(&row[3..]) {
                if let Some(v) = parse_opt::<String>(f, n, c)? {
                    items.insert(c.clone(), v);
                }
            }
            runs.push(RunRecord {
                run: parse_field(&row[0], n, "run")?,
                build: parse_field(&row[1], n, "build")?,
                flags: parse_field(&row[2], n, "flags")?,
                items,
            });
        }
        Ok(RunsFile {
            header: t.header,
            runs,
        })
    }
}

/// One row of `samples.tsv`: one timed sample (a frame or a stage) and
/// every per-sample item of design/009's "Machine state" table. An item
/// not measured for the sample is `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleRecord {
    /// The run.
    pub run: u32,
    /// The block (one workload: scene, frame kind, renderer, cadence).
    pub block: String,
    /// The row within the block (a stage, or the frame itself).
    pub row: String,
    /// The sample's index within the block.
    pub sample: u32,
    /// The timed value, in microseconds.
    pub value_us: Option<f64>,
    /// Wall start, `mach_absolute_time` ticks.
    pub wall_start: Option<u64>,
    /// Wall end, `mach_absolute_time` ticks.
    pub wall_end: Option<u64>,
    /// The measuring thread's CPU time over the sample, nanoseconds.
    pub thread_cpu_ns: Option<u64>,
    /// The CPU the thread was on at the start.
    pub cpu_start: Option<u32>,
    /// The CPU the thread was on at the end.
    pub cpu_end: Option<u32>,
    /// The core type of `cpu_start`.
    pub core_start: Option<CoreType>,
    /// The core type of `cpu_end`.
    pub core_end: Option<CoreType>,
    /// The process's CPU time over the sample, nanoseconds.
    pub process_cpu_ns: Option<u64>,
    /// The part of `process_cpu_ns` on P cores, nanoseconds.
    pub process_p_cpu_ns: Option<u64>,
    /// The GPU's start time, host seconds.
    pub gpu_start_s: Option<f64>,
    /// The GPU's end time, host seconds.
    pub gpu_end_s: Option<f64>,
    /// The CPU clock proxy (the fixed loop at the frame's start),
    /// nanoseconds of thread CPU time.
    pub clock_proxy_ns: Option<u64>,
    /// The display update's `targetTimestamp`, host seconds.
    pub target_s: Option<f64>,
    /// The display update's `targetPresentationTimestamp`, host seconds.
    pub target_present_s: Option<f64>,
}

/// The columns of `samples.tsv`, in order.
pub const SAMPLE_COLUMNS: [&str; 19] = [
    "run",
    "block",
    "row",
    "sample",
    "value_us",
    "wall_start",
    "wall_end",
    "thread_cpu_ns",
    "cpu_start",
    "cpu_end",
    "core_start",
    "core_end",
    "process_cpu_ns",
    "process_p_cpu_ns",
    "gpu_start_s",
    "gpu_end_s",
    "clock_proxy_ns",
    "target_s",
    "target_present_s",
];

/// `samples.tsv`: header pairs and one [`SampleRecord`] per sample,
/// columns [`SAMPLE_COLUMNS`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SamplesFile {
    /// The header pairs.
    pub header: Vec<(String, String)>,
    /// The samples.
    pub samples: Vec<SampleRecord>,
}

impl SamplesFile {
    /// Writes the file.
    pub fn write(&self, w: impl Write) -> io::Result<()> {
        let rows: Vec<Vec<String>> = self
            .samples
            .iter()
            .map(|s| {
                vec![
                    field(s.run),
                    escape(&s.block),
                    escape(&s.row),
                    field(s.sample),
                    opt_field(&s.value_us),
                    opt_field(&s.wall_start),
                    opt_field(&s.wall_end),
                    opt_field(&s.thread_cpu_ns),
                    opt_field(&s.cpu_start),
                    opt_field(&s.cpu_end),
                    opt_field(&s.core_start),
                    opt_field(&s.core_end),
                    opt_field(&s.process_cpu_ns),
                    opt_field(&s.process_p_cpu_ns),
                    opt_field(&s.gpu_start_s),
                    opt_field(&s.gpu_end_s),
                    opt_field(&s.clock_proxy_ns),
                    opt_field(&s.target_s),
                    opt_field(&s.target_present_s),
                ]
            })
            .collect();
        write_table(w, &self.header, &SAMPLE_COLUMNS, &rows)
    }

    /// Reads a file [`write`](Self::write) wrote.
    pub fn read(r: impl BufRead) -> Result<Self, TsvError> {
        let t = read_table(r)?;
        if t.columns != SAMPLE_COLUMNS {
            return Err(err(0, "samples.tsv's columns differ from SAMPLE_COLUMNS"));
        }
        let first = t.header.len() + 2;
        let mut samples = Vec::with_capacity(t.rows.len());
        for (i, f) in t.rows.iter().enumerate() {
            let n = first + i;
            let c = &SAMPLE_COLUMNS;
            samples.push(SampleRecord {
                run: parse_field(&f[0], n, c[0])?,
                block: parse_field(&f[1], n, c[1])?,
                row: parse_field(&f[2], n, c[2])?,
                sample: parse_field(&f[3], n, c[3])?,
                value_us: parse_opt(&f[4], n, c[4])?,
                wall_start: parse_opt(&f[5], n, c[5])?,
                wall_end: parse_opt(&f[6], n, c[6])?,
                thread_cpu_ns: parse_opt(&f[7], n, c[7])?,
                cpu_start: parse_opt(&f[8], n, c[8])?,
                cpu_end: parse_opt(&f[9], n, c[9])?,
                core_start: parse_opt(&f[10], n, c[10])?,
                core_end: parse_opt(&f[11], n, c[11])?,
                process_cpu_ns: parse_opt(&f[12], n, c[12])?,
                process_p_cpu_ns: parse_opt(&f[13], n, c[13])?,
                gpu_start_s: parse_opt(&f[14], n, c[14])?,
                gpu_end_s: parse_opt(&f[15], n, c[15])?,
                clock_proxy_ns: parse_opt(&f[16], n, c[16])?,
                target_s: parse_opt(&f[17], n, c[17])?,
                target_present_s: parse_opt(&f[18], n, c[18])?,
            });
        }
        Ok(SamplesFile {
            header: t.header,
            samples,
        })
    }
}

/// One row of `summary.tsv`: a block row's figures over the runs
/// summarized (design/009, "Reported per row").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SummaryRecord {
    /// The block.
    pub block: String,
    /// The row within the block.
    pub row: String,
    /// The number of runs with a sample of the row.
    pub runs: u32,
    /// The median of run medians, microseconds.
    pub median_us: f64,
    /// The first quartile of run medians, microseconds.
    pub q1_us: f64,
    /// The third quartile of run medians, microseconds.
    pub q3_us: f64,
    /// The median of all samples pooled, microseconds.
    pub pooled_median_us: f64,
    /// The share of runs in which the row is slow.
    pub slow_share: Option<f64>,
    /// Paced rows: the share of samples that started on an E core.
    pub e_start_share: Option<f64>,
    /// Paced rows: the P-core share of the process's CPU time.
    pub p_cpu_share: Option<f64>,
}

/// The columns of `summary.tsv`, in order.
pub const SUMMARY_COLUMNS: [&str; 10] = [
    "block",
    "row",
    "runs",
    "median_us",
    "q1_us",
    "q3_us",
    "pooled_median_us",
    "slow_share",
    "e_start_share",
    "p_cpu_share",
];

/// `summary.tsv`: header pairs and one [`SummaryRecord`] per block row,
/// columns [`SUMMARY_COLUMNS`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SummaryFile {
    /// The header pairs (among them [`method_params`]).
    pub header: Vec<(String, String)>,
    /// The rows.
    pub rows: Vec<SummaryRecord>,
}

impl SummaryFile {
    /// Writes the file.
    pub fn write(&self, w: impl Write) -> io::Result<()> {
        let rows: Vec<Vec<String>> = self
            .rows
            .iter()
            .map(|s| {
                vec![
                    escape(&s.block),
                    escape(&s.row),
                    field(s.runs),
                    field(s.median_us),
                    field(s.q1_us),
                    field(s.q3_us),
                    field(s.pooled_median_us),
                    opt_field(&s.slow_share),
                    opt_field(&s.e_start_share),
                    opt_field(&s.p_cpu_share),
                ]
            })
            .collect();
        write_table(w, &self.header, &SUMMARY_COLUMNS, &rows)
    }

    /// Reads a file [`write`](Self::write) wrote.
    pub fn read(r: impl BufRead) -> Result<Self, TsvError> {
        let t = read_table(r)?;
        if t.columns != SUMMARY_COLUMNS {
            return Err(err(0, "summary.tsv's columns differ from SUMMARY_COLUMNS"));
        }
        let first = t.header.len() + 2;
        let mut rows = Vec::with_capacity(t.rows.len());
        for (i, f) in t.rows.iter().enumerate() {
            let n = first + i;
            let c = &SUMMARY_COLUMNS;
            rows.push(SummaryRecord {
                block: parse_field(&f[0], n, c[0])?,
                row: parse_field(&f[1], n, c[1])?,
                runs: parse_field(&f[2], n, c[2])?,
                median_us: parse_field(&f[3], n, c[3])?,
                q1_us: parse_field(&f[4], n, c[4])?,
                q3_us: parse_field(&f[5], n, c[5])?,
                pooled_median_us: parse_field(&f[6], n, c[6])?,
                slow_share: parse_opt(&f[7], n, c[7])?,
                e_start_share: parse_opt(&f[8], n, c[8])?,
                p_cpu_share: parse_opt(&f[9], n, c[9])?,
            });
        }
        Ok(SummaryFile {
            header: t.header,
            rows,
        })
    }
}
