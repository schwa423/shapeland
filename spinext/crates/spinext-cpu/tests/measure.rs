// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The measurement harness's core (`examples/measure/harness.rs`) on one
//! short recording of the multi-app desktop with the test kit's synthetic
//! glyphs, so that it needs no corpus.

#[path = "../examples/measure/harness.rs"]
mod harness;

use spinext_core::{SurfaceSize, Target, TileSize};
use spinext_testkit::multiapp::{
    Config, Granularity, Interaction, MultiApp, Phase, Recording, WindowKind,
};

use harness::{Agg, Measured};

/// Five frames at granularity `g`: the first state, then four of typing
/// in the document while the list scrolls.
fn recording(g: Granularity) -> Recording {
    let mut app = MultiApp::new(Config {
        size: SurfaceSize::new(640, 400),
        granularity: g,
        ..Config::default()
    })
    .expect("synthetic glyphs need no font file");
    let doc = app.window_of(WindowKind::Document).expect("a document");
    let list = app.window_of(WindowKind::List).expect("a list");
    let rec = app.record(&[Phase {
        interactions: vec![
            Interaction::Type {
                window: doc,
                chars: 1,
            },
            Interaction::Scroll {
                window: list,
                pixels: 4,
            },
        ],
        frames: 4,
    }]);
    assert_eq!(rec.keys.len(), 5);
    rec
}

/// The whole-surface renders of the line granularity, for the glyph
/// rows' comparison columns.
fn line_renders() -> Vec<Target> {
    harness::measure(
        "short",
        "line",
        &recording(Granularity::Line),
        &[TileSize::T8],
        true,
    )
    .unwrap_or_else(|e| panic!("{e}"))
    .renders
}

/// Measures the glyph granularity, fills its comparison columns against
/// `line`, and lays the rows out as the two files.
fn run(line: &[Target]) -> (Measured, String, String) {
    let mut m = harness::measure(
        "short",
        "glyph",
        &recording(Granularity::Glyph),
        &[TileSize::T8],
        true,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let diffs =
        harness::glyph_line_diffs("short", &m.renders, line).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(diffs.len(), 5);
    harness::set_glyph_line_diffs(&mut m.rows, &diffs);
    let mut frames = harness::frames_header() + "\n";
    for row in &m.rows {
        frames += &(harness::frame_line(row) + "\n");
    }
    let mut summary = harness::summary_header() + "\n";
    for row in harness::summarize(&m.rows) {
        summary += &(harness::summary_line(&row) + "\n");
    }
    (m, frames, summary)
}

fn split(text: &str) -> (Vec<&str>, Vec<Vec<&str>>) {
    let mut lines = text.lines();
    let header = lines.next().expect("a header").split('\t').collect();
    (header, lines.map(|l| l.split('\t').collect()).collect())
}

fn number(s: &str) -> u64 {
    s.parse()
        .unwrap_or_else(|_| panic!("{s:?} is not an integer"))
}

/// The histogram of a summary cell, as `n:count` pairs.
fn parse_histogram(s: &str) -> Vec<u64> {
    let mut h = Vec::new();
    if s == "-" {
        return h;
    }
    for part in s.split(',') {
        let (n, c) = part.split_once(':').expect("n:count");
        let n: usize = n.parse().unwrap();
        if h.len() <= n {
            h.resize(n + 1, 0);
        }
        h[n] = number(c);
    }
    h
}

#[test]
fn harness_on_a_short_recording() {
    let line = line_renders();
    let (m, frames, summary) = run(&line);
    let columns = harness::columns();

    // Frames: one row per frame, every row as wide as the header, all
    // numbers integers, then the frame's two histograms.
    let (fh, frows) = split(&frames);
    assert_eq!(fh.len(), 4 + columns.len() + 2);
    assert_eq!(
        &fh[4 + columns.len()..],
        &["d_keys_per_tile", "w_keys_per_tile"]
    );
    assert_eq!(frows.len(), 5);
    for (k, row) in frows.iter().enumerate() {
        assert_eq!(row.len(), fh.len(), "frame row {k}");
        assert_eq!(&row[..4], &["short", "glyph", "8", &k.to_string()]);
        for cell in &row[4..4 + columns.len()] {
            number(cell);
        }
        let r = &m.rows[k];
        assert_eq!(
            parse_histogram(row[4 + columns.len()]),
            r.hist_damage[..parse_histogram(row[4 + columns.len()]).len()]
        );
        assert_eq!(
            parse_histogram(row[5 + columns.len()]),
            r.hist_whole[..parse_histogram(row[5 + columns.len()]).len()]
        );
    }

    // Invariants, read back from the rows.
    let col = |name: &str| {
        fh.iter()
            .position(|h| *h == name)
            .unwrap_or_else(|| panic!("no column {name}"))
    };
    for row in &frows {
        let v = |name: &str| number(row[col(name)]);
        for p in ["d", "w"] {
            let f = |n: &str| v(&format!("{p}_{n}"));
            assert_eq!(f("edge_keys") + f("span_keys"), f("keys_damage"));
            assert_eq!(f("sorted_all"), f("keys_all"));
            assert_eq!(f("sorted_damage"), f("keys_damage"));
            assert!(f("keys_damage") <= f("keys_all"));
            assert!(f("tiles_touched") <= f("tiles"));
        }
        assert_eq!(v("d_keys_all"), v("w_keys_all"));
        assert_eq!(v("w_keys_damage"), v("w_keys_all"));
        let classes = |n: &str| {
            ["aligned2", "aligned1", "aligned0"]
                .iter()
                .map(|c| v(&format!("d_{n}_{c}")))
                .sum::<u64>()
        };
        assert_eq!(classes("keys_damage"), v("d_keys_damage"));
        assert_eq!(classes("source_reads"), v("d_source_reads"));
        assert_eq!(
            v("d_keys_damage_aligned2"),
            v("d_source_reads_aligned2"),
            "aligned instances read one source tile per key"
        );
    }
    // The motion classes partition the instances and sum to the frame's
    // counts with the step's damage; frame 0 is all new.
    for (k, row) in frows.iter().enumerate() {
        let v = |name: &str| number(row[col(name)]);
        let sizes: Vec<u64> = harness::MOTIONS
            .iter()
            .map(|c| v(&format!("instances_{c}")))
            .collect();
        assert_eq!(sizes.iter().sum::<u64>(), v("instances"), "frame {k}");
        if k == 0 {
            assert_eq!(sizes[3], v("instances"));
        } else {
            assert_eq!(sizes[0], v("unchanged") + v("restyled"), "frame {k}");
            assert_eq!(sizes[1] + sizes[2], v("moved_whole"), "frame {k}");
        }
        for field in [
            "instances_damage",
            "keys_damage",
            "entries_read",
            "blends",
            "source_reads",
            "source_entries_read",
        ] {
            let parts: u64 = harness::MOTIONS
                .iter()
                .map(|c| v(&format!("d_{field}_{c}")))
                .sum();
            assert_eq!(parts, v(&format!("d_{field}")), "frame {k} {field}");
        }
    }
    // The list scrolls inside its window and the document's text is
    // retyped, so some steps have instances moved inside and new.
    let step_total = |name: &str| frows[1..].iter().map(|r| number(r[col(name)])).sum::<u64>();
    assert!(step_total("instances_moved_inside") > 0);
    assert!(step_total("instances_rest") > 0);

    // The synthetic glyphs share no pixel with their neighbours, so the
    // glyph and line renders are identical.
    for row in &frows {
        assert_eq!(number(row[col(harness::DIFF_PIXELS)]), 0);
        assert_eq!(number(row[col(harness::DIFF_MAX)]), 0);
    }
    assert_eq!(m.rows.len(), 5);
    // Frame 0 is all additions with whole-surface damage.
    assert_eq!(
        number(frows[0][col("added")]),
        number(frows[0][col("instances")])
    );
    assert_eq!(
        number(frows[0][col("d_keys_damage")]),
        number(frows[0][col("w_keys_all")])
    );

    // Summary: one row, its sums (or maxima) those of the frame rows, its
    // histograms the frames' merged. The histograms follow the base
    // columns.
    let base = harness::base_columns().len();
    let (sh, srows) = split(&summary);
    assert_eq!(sh.len(), 4 + columns.len() + 2);
    assert_eq!(
        &sh[4 + base..6 + base],
        &["d_keys_per_tile", "w_keys_per_tile"]
    );
    assert_eq!(srows.len(), 1);
    let s = &srows[0];
    assert_eq!(s.len(), sh.len());
    assert_eq!(&s[..4], &["short", "glyph", "8", "5"]);
    for (c, (name, agg)) in columns.iter().enumerate() {
        let values = frows.iter().map(|r| number(r[4 + c]));
        let expected = match agg {
            Agg::Sum => values.sum(),
            Agg::Max => values.max().unwrap(),
        };
        let at = if c < base { 4 + c } else { 6 + c };
        assert_eq!(sh[at], name.as_str());
        assert_eq!(number(s[at]), expected, "summary column {name}");
    }
    for (cell, pick) in [
        (
            s[4 + base],
            (|r: &harness::FrameRow| r.hist_damage.clone()) as fn(&harness::FrameRow) -> Vec<u64>,
        ),
        (s[5 + base], |r| r.hist_whole.clone()),
    ] {
        let mut merged: Vec<u64> = Vec::new();
        for r in &m.rows {
            let h = pick(r);
            if merged.len() < h.len() {
                merged.resize(h.len(), 0);
            }
            for (a, b) in merged.iter_mut().zip(h) {
                *a += b;
            }
        }
        let parsed = parse_histogram(cell);
        assert_eq!(parsed, merged[..parsed.len()]);
        assert!(merged[parsed.len()..].iter().all(|&n| n == 0));
    }

    // Two runs give equal output.
    let (m2, frames2, summary2) = run(&line);
    assert_eq!(m, m2);
    assert_eq!(frames, frames2);
    assert_eq!(summary, summary2);
    harness::check_same_renders(
        "short",
        &[("first", &m.render_hashes), ("second", &m2.render_hashes)],
    )
    .unwrap();
}
