// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-summary` (design/021 section 8): a row per block, track and
//! path of one or more traced runs.
//!
//! - **Nesting** is read from the times, in the file's order: a slice is
//!   the child of the last slice before it on its track that started no
//!   later than it and ends after its start. A slice's **path** is its
//!   ancestors' names and its own joined by `/`; its **self time** is its
//!   duration less its children's.
//! - **Frames** are a block's root slices `frame` on its track `measure`;
//!   a slice of any track belongs to the frame its start lies in, and one
//!   in no frame is in no row.
//! - Per frame, a path's inclusive time, self time and `items` are the
//!   sums over its slices in that frame, 0 where it has none. A run's
//!   figure is the median over its frames ([`crate::stats::median`]),
//!   several runs' the median of the runs' medians. A run without the
//!   block is not counted.
//! - Slices a frame are the path's slices over the block's frames, both
//!   summed over the runs: a mean, so that a block's rows add up to its
//!   slices a frame.
//! - Rows are in the order the traces first show their block, track and
//!   path.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::CmdResult;
use super::cost::Cost;
use super::file::{Arg, Block, FRAME, MEASURE, Slice, TraceFile};
use crate::checksum::Checksum;
use crate::stats::median;
use crate::tsv::{escape, field, opt_field};

/// One row of `trace-summary`.
#[derive(Clone, Debug, PartialEq)]
pub struct SummaryRow {
    /// The block.
    pub block: String,
    /// The track.
    pub track: String,
    /// The path.
    pub path: String,
    /// The block's frames, over the runs.
    pub frames: u64,
    /// The path's slices a frame.
    pub slices_a_frame: f64,
    /// Its inclusive time a frame, microseconds.
    pub inclusive_us: f64,
    /// Its self time a frame, microseconds.
    pub self_us: f64,
    /// Its `items` a frame; `None` when no slice of it carries them.
    pub items: Option<f64>,
    /// Its inclusive time an item, nanoseconds; `None` without items or
    /// with 0 of them.
    pub ns_an_item: Option<f64>,
}

/// The columns of `trace-summary`'s table, in order.
pub const SUMMARY_COLUMNS: [&str; 9] = [
    "block",
    "track",
    "path",
    "frames",
    "slices_a_frame",
    "inclusive_us",
    "self_us",
    "items",
    "ns_an_item",
];

/// The rows of `runs`, as the module says.
pub fn summarize(runs: &[TraceFile]) -> Vec<SummaryRow> {
    let mut blocks: Vec<BlockSums> = Vec::new();
    for run in runs {
        // The run's own blocks of one name are one block.
        let mut seen: Vec<usize> = Vec::new();
        for b in &run.blocks {
            let at = blocks
                .iter()
                .position(|s| s.name == b.name)
                .unwrap_or_else(|| {
                    blocks.push(BlockSums {
                        name: b.name.clone(),
                        ..BlockSums::default()
                    });
                    blocks.len() - 1
                });
            let sums = &mut blocks[at];
            if !seen.contains(&at) {
                seen.push(at);
                sums.runs.push(0);
            }
            sums.add(b);
        }
    }
    blocks.iter().flat_map(BlockSums::rows).collect()
}

/// A path's figures in one frame.
#[derive(Clone, Copy, Default)]
struct Sums {
    inclusive_ns: u64,
    self_ns: u64,
    items: f64,
}

/// A path's figures over a block's runs.
#[derive(Default)]
struct PathSums {
    path: String,
    slices: u64,
    has_items: bool,
    /// By run, then the frame's index in it; no entry where the path has
    /// no slice.
    frames: BTreeMap<(usize, usize), Sums>,
}

/// A block over the runs that have it.
#[derive(Default)]
struct BlockSums {
    name: String,
    /// The frames of each of those runs.
    runs: Vec<usize>,
    /// Its tracks and their paths, each in the order first shown.
    tracks: Vec<(String, Vec<PathSums>)>,
}

impl BlockSums {
    /// Adds `b`, of the last run of [`runs`](BlockSums::runs).
    fn add(&mut self, b: &Block) {
        let run = self.runs.len() - 1;
        let placed: Vec<Vec<Placed>> = b.tracks.iter().map(|t| place(&t.slices)).collect();
        let frames: Vec<(u64, u64)> = b
            .tracks
            .iter()
            .zip(&placed)
            .filter(|(t, _)| t.name == MEASURE)
            .flat_map(|(t, p)| t.slices.iter().zip(p))
            .filter(|(s, p)| p.path == FRAME && s.name == FRAME)
            .map(|(s, _)| (s.start_ns, s.end_ns()))
            .collect();
        let before = self.runs[run];
        self.runs[run] += frames.len();
        for (t, placed) in b.tracks.iter().zip(placed) {
            for (s, p) in t.slices.iter().zip(placed) {
                let Some(frame) = frames
                    .iter()
                    .position(|&(start, end)| (start..end).contains(&s.start_ns))
                else {
                    continue;
                };
                let row = self.path(&t.name, p.path);
                row.slices += 1;
                let sums = row.frames.entry((run, before + frame)).or_default();
                sums.inclusive_ns += s.dur_ns;
                sums.self_ns += s.dur_ns.saturating_sub(p.children_ns);
                if let Some(n) = s.args.get("items").and_then(Arg::number) {
                    row.has_items = true;
                    sums.items += n;
                }
            }
        }
    }

    fn path(&mut self, track: &str, path: String) -> &mut PathSums {
        let t = self
            .tracks
            .iter()
            .position(|(t, _)| t == track)
            .unwrap_or_else(|| {
                self.tracks.push((track.into(), Vec::new()));
                self.tracks.len() - 1
            });
        let paths = &mut self.tracks[t].1;
        let p = paths
            .iter()
            .position(|p| p.path == path)
            .unwrap_or_else(|| {
                paths.push(PathSums {
                    path,
                    ..PathSums::default()
                });
                paths.len() - 1
            });
        &mut paths[p]
    }

    fn rows(&self) -> impl Iterator<Item = SummaryRow> {
        let frames: usize = self.runs.iter().sum();
        let row = move |track: &str, p: &PathSums| {
            // The median over the runs of each run's median over its
            // frames, 0 for one without the path.
            let figure = |f: &dyn Fn(&Sums) -> f64| -> f64 {
                let medians: Vec<f64> = self
                    .runs
                    .iter()
                    .enumerate()
                    .filter_map(|(run, &n)| {
                        let of = |k| p.frames.get(&(run, k)).map_or(0.0, f);
                        median(&(0..n).map(of).collect::<Vec<_>>())
                    })
                    .collect();
                median(&medians).unwrap_or(0.0)
            };
            let inclusive_us = figure(&|s| s.inclusive_ns as f64 / 1e3);
            let items = p.has_items.then(|| figure(&|s| s.items));
            SummaryRow {
                block: self.name.clone(),
                track: track.into(),
                path: p.path.clone(),
                frames: frames as u64,
                slices_a_frame: p.slices as f64 / frames as f64,
                inclusive_us,
                self_us: figure(&|s| s.self_ns as f64 / 1e3),
                items,
                ns_an_item: an_item(inclusive_us, items),
            }
        };
        self.tracks
            .iter()
            .flat_map(move |(track, paths)| paths.iter().map(move |p| row(track, p)))
    }
}

/// `us` microseconds over `items`, in nanoseconds; `None` without items
/// or with 0 of them.
pub(super) fn an_item(us: f64, items: Option<f64>) -> Option<f64> {
    items.filter(|&n| n > 0.0).map(|n| us * 1e3 / n)
}

/// Where a slice of a track stands.
struct Placed {
    path: String,
    children_ns: u64,
}

/// The slices of a track placed by their times, as the module says.
fn place(slices: &[Slice]) -> Vec<Placed> {
    let mut out: Vec<Placed> = Vec::with_capacity(slices.len());
    let mut open: Vec<usize> = Vec::new();
    for s in slices {
        while open
            .last()
            .is_some_and(|&p| slices[p].end_ns() <= s.start_ns)
        {
            open.pop();
        }
        let path = match open.last() {
            Some(&p) => {
                out[p].children_ns += s.dur_ns;
                format!("{}/{}", out[p].path, s.name)
            }
            None => s.name.clone(),
        };
        open.push(out.len());
        out.push(Placed {
            path,
            children_ns: 0,
        });
    }
    out
}

/// `trace-summary`'s table as a TSV ([`crate::tsv::write_table`]), an
/// absent figure `-`. Its header, after a line that says what the table
/// is: for trace `k` (from 1) of `sources`, `trace_{k}_sha256` and
/// `trace_{k}_bytes` ([`Checksum::header_pairs`]), and with `cost`,
/// `slice_ns` and `site_ns` ([`Cost`]). No path.
pub fn table(rows: &[SummaryRow], sources: &[Checksum], cost: Option<Cost>) -> String {
    let mut header = vec![(
        String::new(),
        "spinext-timing trace-summary: one row per block, track and path of the traced runs \
         (design/021); times a frame in microseconds, medians over frames, then over runs"
            .into(),
    )];
    for (k, c) in sources.iter().enumerate() {
        header.extend(c.header_pairs(&format!("trace_{}", k + 1)));
    }
    if let Some(c) = cost {
        header.push(("slice_ns".into(), c.slice_ns.to_string()));
        header.push(("site_ns".into(), c.site_ns.to_string()));
    }
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            vec![
                escape(&r.block),
                escape(&r.track),
                escape(&r.path),
                field(r.frames),
                field(r.slices_a_frame),
                field(r.inclusive_us),
                field(r.self_us),
                opt_field(&r.items),
                opt_field(&r.ns_an_item),
            ]
        })
        .collect();
    super::table_text(&header, &SUMMARY_COLUMNS, &rows)
}

/// What `trace-summary` prints: for each block, `BLOCK: F frames, S slices
/// a frame` (over all its tracks, two decimals), then a line per row.
pub fn lines(rows: &[SummaryRow]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut block: Option<&str> = None;
    for r in rows {
        if block != Some(&r.block) {
            block = Some(&r.block);
            let of = rows.iter().filter(|o| o.block == r.block);
            let slices: f64 = of.map(|o| o.slices_a_frame).sum();
            lines.push(format!(
                "{}: {} frames, {slices:.2} slices a frame",
                r.block, r.frames
            ));
        }
        let mut line = format!(
            "  {} {}: {:.2} a frame, {:.1} us, self {:.1} us",
            r.track, r.path, r.slices_a_frame, r.inclusive_us, r.self_us
        );
        if let Some(n) = r.items {
            line.push_str(&format!(", items {n}"));
        }
        if let Some(ns) = r.ns_an_item {
            line.push_str(&format!(", {ns:.1} ns an item"));
        }
        lines.push(line);
    }
    lines
}

/// `trace-summary`'s arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryArgs {
    /// Directories and trace files, one or more.
    pub inputs: Vec<PathBuf>,
    /// `--out TSV`.
    pub out: Option<PathBuf>,
}

/// Parses `trace-summary`'s arguments (those after it).
pub fn parse_args(args: &[String]) -> Result<SummaryArgs, String> {
    let mut a = SummaryArgs {
        inputs: Vec::new(),
        out: None,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--out" => a.out = Some(it.next().ok_or("--out needs a value")?.into()),
            f if f.starts_with("--") => return Err(format!("unknown argument {f:?}")),
            input => a.inputs.push(input.into()),
        }
    }
    if a.inputs.is_empty() {
        return Err("a traced run's directory or a trace file is needed".into());
    }
    Ok(a)
}

/// The subcommand: reads the inputs' trace files ([`super::trace_paths`]),
/// writes [`table`] to `--out` with the costs measured then
/// ([`super::cost::measure`]), gives [`lines`].
pub fn command(args: &[String]) -> CmdResult {
    let a = parse_args(args).map_err(super::bad_arguments)?;
    let (runs, sums) = super::read_traces(&a.inputs).map_err(super::failed)?;
    let rows = summarize(&runs);
    if let Some(out) = &a.out {
        let cost = super::cost::measure().map_err(|e| super::failed(e.to_string()))?;
        super::write_out(out, &table(&rows, &sums, Some(cost))).map_err(super::failed)?;
    }
    Ok(lines(&rows))
}
