// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The measurement harness's core (`examples/measure/harness.rs`) on one
//! short recording of the multi-app desktop with the test kit's synthetic
//! glyphs, so that it needs no corpus.

#[path = "../examples/measure/harness.rs"]
mod harness;

use std::collections::BTreeMap;

use spinext_core::{
    Color, FillRule, Frame, Group, Instance, PreparedFill, RasterId, Rect, Renderer, Segment,
    SurfaceSize, Target, TileSize, prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_cpu::counters::FrameCounts;
use spinext_testkit::generate::{Sequence, Step, StepKind};
use spinext_testkit::multiapp::{
    Config, Granularity, Interaction, MultiApp, Phase, Recording, WindowKind,
};
use spinext_testkit::scene::{FillId, FrameDesc, InstanceDesc, SceneDesc};
use spinext_testkit::workload::{self, InstanceKey};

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
        false,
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
        false,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let diffs =
        harness::glyph_line_diffs("short", &m.renders, line).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(diffs.len(), 5);
    harness::set_glyph_line_diffs(&mut m.rows, &diffs);
    let mut frames = harness::frames_header(false) + "\n";
    for row in &m.rows {
        frames += &(harness::frame_line(row) + "\n");
    }
    let mut summary = harness::summary_header(false) + "\n";
    for row in harness::summarize(&m.rows, false) {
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
        assert_eq!(classes("source_entries_read"), v("d_source_entries_read"));
        assert_eq!(classes("carry_reads"), v("d_carry_reads"));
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
            "carry_reads",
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

    // Each d_ and w_ column of the frame columns is the `FrameCounts`
    // field of the same name, here for the last frame counted afresh with
    // the step's damage and with whole-surface damage. The names are
    // matched to fields here, not read from the harness's column tables.
    let field = |c: &FrameCounts, name: &str| -> Option<u64> {
        Some(match name {
            "keys_all" => c.keys_all,
            "keys_damage" => c.keys_damage,
            "instances_all" => c.instances_all,
            "instances_damage" => c.instances_damage,
            "sorted_all" => c.sorted_all,
            "sorted_damage" => c.sorted_damage,
            "tiles" => c.tiles,
            "tiles_touched" => c.tiles_touched,
            "edge_keys" => c.edge_keys,
            "span_keys" => c.span_keys,
            "entries_read" => c.entries_read,
            "max_keys_per_tile" => c.max_keys_per_tile,
            "blends" => c.blends,
            "max_depth" => c.max_depth,
            "source_reads" => c.source_reads,
            "source_entries_read" => c.source_entries_read,
            "carry_reads" => c.carry_reads,
            _ => return None,
        })
    };
    let rec = recording(Granularity::Glyph);
    let k = 4;
    let scene = rec.sequence.scenes().nth(k).expect("frame 4");
    let mut r = CpuRenderer::new();
    let rasters: BTreeMap<FillId, RasterId> = scene
        .frame
        .used_fills()
        .into_iter()
        .map(|id| {
            (
                id,
                r.rasterize(&prepare(&scene.fills[&id]).unwrap()).unwrap(),
            )
        })
        .collect();
    let frame = scene.to_frame(&rasters).unwrap();
    let d = r.frame_counts(&frame, &frame.damage, TileSize::T8).unwrap();
    let w = r
        .frame_counts(&frame, &[Rect::of_surface(frame.size)], TileSize::T8)
        .unwrap();
    let mut matched = 0;
    for (c, name) in fh.iter().enumerate().take(4 + columns.len()).skip(4) {
        for (prefix, counts) in [("d_", &d), ("w_", &w)] {
            if let Some(want) = name.strip_prefix(prefix).and_then(|n| field(counts, n)) {
                assert_eq!(number(frows[k][c]), want, "column {name}, frame {k}");
                matched += 1;
            }
        }
    }
    assert_eq!(matched, 2 * 17);

    // Measured at T = 4 and T = 8, the moved_tile column is the workload's
    // count of instances moved by a multiple of that T. The list scrolls
    // by 4 pixels, a multiple of 4 and not of 8, so the two counts differ.
    let stats = workload::analyze(&rec.sequence, &rec.keys, prepare).unwrap();
    let (t4, t8) = (0, 1);
    assert_eq!(TileSize::ALL[..2], [TileSize::T4, TileSize::T8]);
    assert!(
        stats
            .frames
            .iter()
            .any(|f| { f.moved_tiles[t4].instances != f.moved_tiles[t8].instances })
    );
    let both = harness::measure(
        "short",
        "glyph",
        &rec,
        &[TileSize::T4, TileSize::T8],
        false,
        false,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(both.rows.len(), 10);
    let moved_tile = columns
        .iter()
        .position(|(n, _)| n == "moved_tile")
        .expect("a moved_tile column");
    for row in &both.rows {
        let t = if row.tile == 4 { t4 } else { t8 };
        assert_eq!(
            row.values[moved_tile], stats.frames[row.frame].moved_tiles[t].instances,
            "T{} frame {}",
            row.tile, row.frame
        );
    }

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

/// An instance of fill `fill` at (dx, dy) in group `group`, for
/// [`motion_classes_on_a_hand_built_step`].
fn placed(fill: u32, dx: i32, dy: i32, color: Color, group: u32) -> InstanceDesc {
    InstanceDesc {
        fill: FillId(fill),
        dx,
        dy,
        color,
        opacity: 255,
        clip: Rect::new(0, 0, 100, 100),
        group,
    }
}

#[test]
fn motion_classes_on_a_hand_built_step() {
    // Four top-level windows (groups 1 to 4), a fifth (group 5) with a
    // child group 6, a sixth (group 7) with a child group 8, and instances
    // at the root, over one step:
    // - window 1 is dragged: both its instances move by (5, 3), so both
    //   are moved_window; an instance added to it during the drag is new
    //   and leaves the others moved_window, since only instances present
    //   in both frames decide a window;
    // - window 2 scrolls: one instance moves by (0, −4), the other stays,
    //   so the group is mixed: moved_inside and rest;
    // - window 3 moves one instance by (2, 2) and restyles the other in
    //   place (a new colour, the same fill), so the group is mixed:
    //   moved_inside and rest;
    // - window 4 moves both its instances by (1, 1) and gives one a new
    //   fill: that one is new, and it makes the group mixed, so the other
    //   is moved_inside;
    // - window 5's own instance stays (rest), so the window is mixed, but
    //   its child group 6 moves both its instances by (3, 1): group 6 is
    //   on their chain and moved as a whole, so both are moved_window;
    // - window 7's own instance moves by (2, 0) and its child group 8's
    //   one instance by (1, 0): window 7 counts the instances of group 8
    //   too and they moved by different amounts, so it is mixed and its
    //   instance is moved_inside, while group 8 moved as a whole, so its
    //   instance is moved_window;
    // - at the root, one instance is unchanged (rest), one gets a new
    //   fill at the same offset (new), and one is added (new).
    let (white, red) = (Color::WHITE, Color::new(200, 0, 0, 255));
    let groups: Vec<Group> = [0, 0, 0, 0, 0, 5, 0, 7]
        .map(|parent| Group {
            parent,
            opacity: 255,
            clip: None,
        })
        .to_vec();
    let before = [
        (1, placed(1, 0, 0, white, 1)),
        (2, placed(2, 10, 0, white, 1)),
        (3, placed(3, 20, 20, white, 2)),
        (4, placed(4, 20, 0, white, 2)),
        (5, placed(5, 40, 40, white, 3)),
        (6, placed(6, 40, 60, white, 3)),
        (12, placed(12, 0, 50, white, 4)),
        (13, placed(13, 10, 50, white, 4)),
        (14, placed(14, 0, 70, white, 5)),
        (15, placed(15, 10, 70, white, 6)),
        (16, placed(16, 20, 70, white, 6)),
        (17, placed(17, 0, 90, white, 7)),
        (18, placed(18, 10, 90, white, 8)),
        (7, placed(7, 60, 0, white, 0)),
        (8, placed(8, 70, 0, white, 0)),
    ];
    let after = [
        (1, placed(1, 5, 3, white, 1)),
        (2, placed(2, 15, 3, white, 1)),
        (10, placed(11, 25, 3, white, 1)),
        (3, placed(3, 20, 16, white, 2)),
        (4, placed(4, 20, 0, white, 2)),
        (5, placed(5, 42, 42, white, 3)),
        (6, placed(6, 40, 60, red, 3)),
        (12, placed(12, 1, 51, white, 4)),
        (13, placed(23, 11, 51, white, 4)),
        (14, placed(14, 0, 70, white, 5)),
        (15, placed(15, 13, 71, white, 6)),
        (16, placed(16, 23, 71, white, 6)),
        (17, placed(17, 2, 90, white, 7)),
        (18, placed(18, 11, 90, white, 8)),
        (7, placed(7, 60, 0, white, 0)),
        (8, placed(9, 70, 0, white, 0)),
        (9, placed(10, 80, 0, white, 0)),
    ];
    let scene = |instances: &[(u64, InstanceDesc)]| SceneDesc {
        fills: BTreeMap::new(),
        frame: FrameDesc {
            instances: instances.iter().map(|(_, i)| *i).collect(),
            groups: groups.clone(),
            ..FrameDesc::new(SurfaceSize::new(100, 100), Color::TRANSPARENT)
        },
    };
    let keys = |instances: &[(u64, InstanceDesc)]| {
        instances.iter().map(|(k, _)| InstanceKey(*k)).collect()
    };
    let rec = Recording {
        sequence: Sequence {
            initial: scene(&before),
            steps: vec![Step {
                kind: StepKind::MoveWhole,
                scene: scene(&after),
            }],
        },
        keys: vec![keys(&before), keys(&after)],
    };
    let named = |k: usize| -> Vec<&str> {
        harness::motion_classes(&rec, k)
            .into_iter()
            .map(|c| harness::MOTIONS[c])
            .collect()
    };
    assert_eq!(named(0), ["new"; 15]);
    assert_eq!(
        named(1),
        [
            "moved_window",
            "moved_window",
            "new",
            "moved_inside",
            "rest",
            "moved_inside",
            "rest",
            "moved_inside",
            "new",
            "rest",
            "moved_window",
            "moved_window",
            "moved_inside",
            "moved_window",
            "rest",
            "new",
            "new",
        ]
    );
}

#[test]
fn alignment_classes_of_the_square_p() {
    // The square P = [0, 8) × [0, 8) of `tests/counters.rs`'s translation
    // cases on a 16 × 16 surface at T = 4 with whole-surface damage, at
    // the offsets of those cases: (4, 4) is aligned in both axes, (6, 4)
    // in one, (6, 6) in neither. Their hand counts there give each
    // class's keys_damage and source_reads: (6, 6), (6, 10) and (9, 20).
    let mut r = CpuRenderer::new();
    let (x1, y1) = (8 * 32, 8 * 32);
    let p = r
        .rasterize(&PreparedFill {
            segments: vec![
                Segment::new(0, 0, x1, 0),
                Segment::new(x1, 0, x1, y1),
                Segment::new(x1, y1, 0, y1),
                Segment::new(0, y1, 0, 0),
            ],
            rule: FillRule::NonZero,
        })
        .unwrap();
    let size = SurfaceSize::new(16, 16);
    let mut frame = Frame::new(size, Color::TRANSPARENT);
    for (dx, dy) in [(4, 4), (6, 4), (6, 6)] {
        frame.instances.push(Instance {
            raster: p,
            dx,
            dy,
            color: Color::WHITE,
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 0,
        });
    }
    let tile = TileSize::T4;
    let classes: Vec<(&str, u64, u64)> = harness::CLASSES
        .iter()
        .enumerate()
        .map(|(class, (name, _))| {
            let mut sub = frame.clone();
            sub.instances
                .retain(|i| harness::alignment_class(i.dx, i.dy, tile) == class);
            let c = r.frame_counts(&sub, &frame.damage, tile).unwrap();
            (*name, c.keys_damage, c.source_reads)
        })
        .collect();
    assert_eq!(
        classes,
        [("aligned2", 6, 6), ("aligned1", 6, 10), ("aligned0", 9, 20)]
    );
}

/// The corner radius of the rounded-window tests.
const RADIUS: u32 = 12;

/// Six frames of the desktop at granularity `g` with windows rounded by
/// `radius`: the first state, two of dragging the form, two of fading
/// the document while typing into it, one of scrolling the list.
fn rounded_recording(g: Granularity, radius: Option<u32>) -> Recording {
    let mut app = MultiApp::new(Config {
        size: SurfaceSize::new(640, 400),
        granularity: g,
        ..Config::default()
    })
    .expect("synthetic glyphs need no font file");
    app.set_window_radius(radius);
    let doc = app.window_of(WindowKind::Document).expect("a document");
    let list = app.window_of(WindowKind::List).expect("a list");
    let form = app.window_of(WindowKind::Form).expect("a form");
    let rec = app.record(&[
        Phase::new(
            Interaction::Drag {
                window: form,
                dx: -3,
                dy: 2,
            },
            2,
        ),
        Phase {
            interactions: vec![
                Interaction::Fade {
                    window: doc,
                    to: 100,
                },
                Interaction::Type {
                    window: doc,
                    chars: 1,
                },
            ],
            frames: 2,
        },
        Phase::new(
            Interaction::Scroll {
                window: list,
                pixels: 4,
            },
            1,
        ),
    ]);
    assert_eq!(rec.keys.len(), 6);
    rec
}

/// Every fill of `scene` rasterized on `r`.
fn rasterize_all(r: &mut CpuRenderer, scene: &SceneDesc) -> BTreeMap<FillId, RasterId> {
    scene
        .frame
        .used_fills()
        .into_iter()
        .map(|id| {
            (
                id,
                r.rasterize(&prepare(&scene.fills[&id]).unwrap()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn rounded_window_frames_validate_and_render_the_same_at_every_tile_size() {
    for g in [Granularity::Glyph, Granularity::Line] {
        let rec = rounded_recording(g, Some(RADIUS));
        let plain = rounded_recording(g, None);
        for (k, (scene, plain_scene)) in rec
            .sequence
            .scenes()
            .zip(plain.sequence.scenes())
            .enumerate()
        {
            let mut r = CpuRenderer::new();
            let rasters = rasterize_all(&mut r, scene);
            let mut frame = scene.to_frame(&rasters).unwrap();
            frame.damage = vec![Rect::of_surface(frame.size)];
            assert_eq!(
                spinext_core::validate_frame(&frame, |id| rasters.values().any(|&h| h == id)),
                Ok(()),
                "{g:?} frame {k}"
            );
            let renders: Vec<Target> = TileSize::ALL
                .iter()
                .map(|&t| {
                    let mut target = Target::new(frame.size);
                    r.render(&frame, t, &mut target).unwrap();
                    target
                })
                .collect();
            assert!(
                renders.windows(2).all(|w| w[0] == w[1]),
                "{g:?} frame {k}: renders differ by tile size"
            );

            // Against the unclipped desktop, only pixels near a window's
            // corner differ: within the radius of two of its sides.
            let mut pr = CpuRenderer::new();
            let prasters = rasterize_all(&mut pr, plain_scene);
            let mut pframe = plain_scene.to_frame(&prasters).unwrap();
            pframe.damage = frame.damage.clone();
            let mut ptarget = Target::new(pframe.size);
            pr.render(&pframe, TileSize::T8, &mut ptarget).unwrap();
            let windows: Vec<Rect> = scene
                .frame
                .groups
                .iter()
                .filter_map(|grp| {
                    let c = grp.clip?;
                    let b = spinext_testkit::scene::fill_bounds(
                        &scene.fills[&spinext_testkit::scene::clip_fill(grp)?],
                    )?;
                    // fill_bounds pads by one pixel.
                    Some(Rect::new(c.dx, c.dy, c.dx + b.x1 - 1, c.dy + b.y1 - 1))
                })
                .collect();
            assert_eq!(windows.len(), 3);
            let r = RADIUS as i32;
            let near_corner = |x: i32, y: i32| {
                windows.iter().any(|w| {
                    let nx = x < w.x0 + r || x >= w.x1 - r;
                    let ny = y < w.y0 + r || y >= w.y1 - r;
                    nx && ny && w.contains(x, y)
                })
            };
            let (a, b) = (renders[1].as_bytes(), ptarget.as_bytes());
            let width = frame.size.width as usize;
            let mut differing = 0;
            for (p, (u, v)) in a.chunks(4).zip(b.chunks(4)).enumerate() {
                if u != v {
                    let (x, y) = ((p % width) as i32, (p / width) as i32);
                    assert!(
                        near_corner(x, y),
                        "{g:?} frame {k}: ({x}, {y}) differs away from a corner"
                    );
                    differing += 1;
                }
            }
            assert!(differing > 0, "{g:?} frame {k}: the corners change nothing");
        }
    }
}

#[test]
fn harness_clip_columns_equal_frame_counts() {
    let rec = rounded_recording(Granularity::Line, Some(RADIUS));
    let m = harness::measure("rounded", "line", &rec, &[TileSize::T8], false, true)
        .unwrap_or_else(|e| panic!("{e}"));
    let columns = harness::columns_for(true);
    assert_eq!(
        columns.len(),
        harness::columns().len() + harness::clip_columns().len()
    );
    assert_eq!(harness::clip_columns().len(), 2 * 11 + 4);
    let mut frames = harness::frames_header(true) + "\n";
    for row in &m.rows {
        assert_eq!(row.values.len(), columns.len());
        frames += &(harness::frame_line(row) + "\n");
    }
    let (fh, frows) = split(&frames);
    assert_eq!(fh.len(), 4 + columns.len() + 2);
    assert_eq!(frows.len(), 6);
    let col = |name: &str| {
        fh.iter()
            .position(|h| *h == name)
            .unwrap_or_else(|| panic!("no column {name}"))
    };

    // The eleven "Group clips" counters with the step's damage and the whole
    // surface, counted afresh for every frame. Names are matched to fields
    // here, not read from the harness's column tables.
    let field = |c: &FrameCounts, name: &str| -> Option<u64> {
        Some(match name {
            "clip_keys_all" => c.clip_keys_all,
            "clip_keys_damage" => c.clip_keys_damage,
            "clip_edge_keys" => c.clip_edge_keys,
            "clip_span_keys" => c.clip_span_keys,
            "clip_entries_read" => c.clip_entries_read,
            "group_tiles_skipped" => c.group_tiles_skipped,
            "group_tiles_passed" => c.group_tiles_passed,
            "group_tiles_isolated" => c.group_tiles_isolated,
            "group_tiles_partial" => c.group_tiles_partial,
            "keys_skipped" => c.keys_skipped,
            "max_levels" => c.max_levels,
            _ => return None,
        })
    };
    let (mut isolated, mut levels) = (0, 0);
    for (k, scene) in rec.sequence.scenes().enumerate() {
        let mut r = CpuRenderer::new();
        let rasters = rasterize_all(&mut r, scene);
        let frame = scene.to_frame(&rasters).unwrap();
        let damage = if k == 0 {
            vec![Rect::of_surface(frame.size)]
        } else {
            frame.damage.clone()
        };
        let d = r.frame_counts(&frame, &damage, TileSize::T8).unwrap();
        let w = r
            .frame_counts(&frame, &[Rect::of_surface(frame.size)], TileSize::T8)
            .unwrap();
        let mut matched = 0;
        for (c, name) in fh.iter().enumerate().take(4 + columns.len()).skip(4) {
            for (prefix, counts) in [("d_", &d), ("w_", &w)] {
                if let Some(want) = name.strip_prefix(prefix).and_then(|n| field(counts, n)) {
                    assert_eq!(number(frows[k][c]), want, "column {name}, frame {k}");
                    matched += 1;
                }
            }
        }
        assert_eq!(matched, 2 * 11, "frame {k}");
        isolated += w.group_tiles_isolated;
        levels = levels.max(w.max_levels);

        // The clip fills' rasterization: in frame 0 the one shared clip
        // fill, afterwards nothing, as windows only move.
        let clip_ids: std::collections::BTreeSet<FillId> = scene
            .frame
            .groups
            .iter()
            .filter_map(spinext_testkit::scene::clip_fill)
            .collect();
        assert_eq!(clip_ids.len(), 1);
        let v = |name: &str| number(frows[k][col(name)]);
        let got = [
            v("clip_raster_segments"),
            v("clip_raster_pieces"),
            v("clip_raster_entries"),
            v("clip_raster_keys"),
        ];
        if k == 0 {
            let id = rasters[clip_ids.first().unwrap()];
            let c = r.raster_counts(id).unwrap();
            let keys = r.raster_tiles(id, TileSize::T8, 0, 0).unwrap().keys();
            assert_eq!(got, [c.segments, c.pieces, c.entries, keys]);
            assert!(got[0] > 0 && got[0] <= v("raster_segments"));
        } else {
            assert_eq!(got, [0; 4], "frame {k}");
        }
    }
    // Clip edges isolate the windows in some tiles.
    assert!(isolated > 0 && levels == 1, "{isolated} {levels}");

    // The summary of the clipped layout sums and maximizes the extra
    // columns as their aggregation says.
    let mut summary = harness::summary_header(true) + "\n";
    for row in harness::summarize(&m.rows, true) {
        summary += &(harness::summary_line(&row) + "\n");
    }
    let (sh, srows) = split(&summary);
    assert_eq!(srows.len(), 1);
    assert_eq!(sh.len(), fh.len());
    for (name, agg) in harness::clip_columns() {
        let values = frows.iter().map(|r| number(r[col(&name)]));
        let expected = match agg {
            Agg::Sum => values.sum(),
            Agg::Max => values.max().unwrap(),
        };
        let at = sh.iter().position(|h| *h == name).unwrap();
        assert_eq!(number(srows[0][at]), expected, "summary column {name}");
    }
}
