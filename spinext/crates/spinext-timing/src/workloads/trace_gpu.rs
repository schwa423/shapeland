// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the GPU tracks of a timed frame (design/021 sections 3 to 5;
//! row t3 of "Steps"): [`timed_frame_as`] on the Glyph scene with a probe
//! set, through [`Host::block`], two samples, on the GPU (only with
//! `SPINEXT_REQUIRE_METAL=1`, otherwise a skip line and a pass). What a
//! slice must hold is read from what the host kept of the frame
//! ([`FrameObs`]): the render's GPU start and end, and the rows, which are
//! the same `RenderTimes`' and `FlushTimes`'. The placement by hand is
//! `trace/gpu/tests.rs`'s.

use std::collections::BTreeSet;

use objc2::Message;
use serde_json::Value as Json;
use spinext_core::{SurfaceSize, TileSize};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;
use spinext_trace::test_lock;

use super::bench_blocks::timed_frame_as;
use super::host::{FrameFn, Host, Pace};
use super::{FrameObs, Params};
use crate::demo::frame::{DemoRenderer, Preparation, Stage, multiapp_scene};
use crate::demo::scenes::MultiAppKind;
use crate::demo::view::{RendererKind, View};
use crate::trace::TraceMode;
use crate::trace::file::{Arg, Block, FRAME, MEASURE, Meta, Slice, TraceFile};
use crate::trace::gpu::{
    FLUSH_CB, FLUSH_TRACK, FRAME_CB, FRAME_TRACK, STAGE_TRACK, STAGES, SUBMIT,
};
use crate::trace::mapping::Mapping;
use crate::trace::tests::alone;

const SIZE: SurfaceSize = SurfaceSize::new(640, 400);

fn skip(test: &str) -> bool {
    if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
        println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
        return true;
    }
    !alone(&format!("workloads::trace_gpu::{test}"))
}

/// How a block's frames are made: with stage markers or not, their flush
/// apart from the render or not, and the renderer as `set` leaves it.
struct Case {
    sampled: bool,
    apart: bool,
    set: fn(&mut MetalRenderer),
}

/// What a traced host kept of its blocks.
struct Ran {
    blocks: Vec<Block>,
    frames: Vec<Vec<FrameObs>>,
    mapping: Mapping,
}

/// A block a case, each on a renderer of its own, of two samples that zoom
/// between two levels, so that every frame rasterizes.
fn traced(cases: &[Case]) -> Ran {
    let scene = multiapp_scene("glyph", MultiAppKind::Glyph, SIZE).unwrap();
    let views = [1.0, 3.0].map(|factor| {
        let mut v = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        assert!(v.zoom_about(factor, [320.0, 200.0]));
        v
    });
    let params = Params {
        width: SIZE.width,
        height: SIZE.height,
        b2b_samples: 2,
        trace: TraceMode::Discard,
        trace_events: 1 << 10,
        ..Params::default()
    };
    let mut h = Host::for_tests(params).unwrap();
    for (i, c) in cases.iter().enumerate() {
        let mut stage = Stage::with_preparation(RendererKind::Metal, Preparation::Second).unwrap();
        let DemoRenderer::Metal(r) = stage.renderer() else {
            panic!("a metal stage");
        };
        r.set_probe(c.sampled).unwrap();
        (c.set)(r);
        let device = r.device().retain();
        let mut next = 0;
        let mut frames = FrameFn(|| {
            let view = views[next];
            next ^= 1;
            let how = (c.sampled, c.apart);
            timed_frame_as(&mut stage, &scene, &view, SIZE, TileSize::T16, how)
        });
        h.block(
            format!("glyph {i}"),
            Pace::B2b,
            2,
            &device,
            &mut frames,
            vec![],
        )
        .unwrap();
    }
    let t = h.tracer.take().expect("a traced host's tracer");
    assert_eq!(t.dropped, 0);
    assert_eq!((t.blocks.len(), h.blocks.len()), (cases.len(), cases.len()));
    Ran {
        blocks: t.blocks,
        frames: std::mem::take(&mut h.blocks)
            .into_iter()
            .map(|b| b.frames)
            .collect(),
        mapping: t.mapping,
    }
}

fn count(s: &Slice, arg: &str) -> u64 {
    match s.args.get(arg) {
        Some(Arg::U64(n)) => *n,
        a => panic!("{}: {arg} is {a:?}", s.name),
    }
}

fn row(o: &FrameObs, name: &str) -> f64 {
    let found = o.rows.iter().find(|(k, _)| k == name);
    found.unwrap_or_else(|| panic!("no row {name}")).1
}

/// `got` nanoseconds are `us` microseconds, to `slack` ns.
fn near(got: u64, us: f64, slack: f64, what: &str) {
    let off = (got as f64 - us * 1e3).abs();
    assert!(off <= slack, "{what}: {got} ns, not {us} us");
}

/// The slices named `name` on every track named `track` that lie wholly
/// within `root`; those that only start in it fail.
fn within<'a>(b: &'a Block, track: &str, root: &Slice) -> Vec<&'a Slice> {
    let of = b.tracks.iter().filter(|t| t.name == track);
    let mut out: Vec<&Slice> = of
        .flat_map(|t| &t.slices)
        .filter(|s| (root.start_ns..root.end_ns()).contains(&s.start_ns))
        .collect();
    for s in &out {
        assert!(
            s.end_ns() <= root.end_ns(),
            "{} ends after its frame",
            s.name
        );
    }
    out.sort_by_key(|s| s.start_ns);
    out
}

/// The measuring thread's `submit`s in `root`: the flushes' and the
/// render's, which a slice `flush` holds or not.
fn submits<'a>(b: &'a Block, root: &Slice) -> (Vec<&'a Slice>, Vec<&'a Slice>) {
    let all = within(b, MEASURE, root);
    let flushes: Vec<&Slice> = all.iter().copied().filter(|s| s.name == "flush").collect();
    all.into_iter().filter(|s| s.name == SUBMIT).partition(|s| {
        let held = |f: &&Slice| (f.start_ns..f.end_ns()).contains(&s.start_ns);
        flushes.iter().any(held)
    })
}

/// What every frame with one render has, sampled or not: one `frame_cb`,
/// the render's to 1 ns and inside its frame, of the value its `submit`
/// has; and a `flush_cb` a flush submitted apart, of its value, started
/// after it was submitted, their times summing to the row `gpu_flush`.
/// Every GPU slice of the block is in a frame. Returns the passes and the
/// `early`s of each frame.
fn command_buffers(ran: &Ran, i: usize) -> Vec<(u64, Vec<u64>)> {
    let (b, obs) = (&ran.blocks[i], &ran.frames[i]);
    let measure = &b.tracks[0];
    assert_eq!((measure.tid, measure.name.as_str()), (1, MEASURE));
    let roots: Vec<&Slice> = measure.slices.iter().filter(|s| s.name == FRAME).collect();
    assert_eq!((roots.len(), obs.len()), (2, 2));
    let mut held = 0;
    let mut out = Vec::new();
    for (root, o) in roots.into_iter().zip(obs) {
        let (flushed, rendered) = submits(b, root);
        assert_eq!(rendered.len(), 1, "one render a frame");
        let cbs = within(b, FRAME_TRACK.0, root);
        assert_eq!(cbs.len(), 1, "a frame_cb a render");
        let cb = cbs[0];
        assert_eq!(cb.name, FRAME_CB);
        let (start, end) = o.gpu.expect("the render's GPU times");
        let at = ran.mapping.at(start);
        assert!((cb.start_ns as i64 - at).abs() <= 1, "{} {at}", cb.start_ns);
        near(cb.dur_ns, (end - start) * 1e6, 1.0, FRAME_CB);
        assert_eq!(count(cb, "value"), count(rendered[0], "value"));
        assert!(count(cb, "keys") > 0);

        let flushes = within(b, FLUSH_TRACK.0, root);
        assert!(flushes.iter().all(|f| f.name == FLUSH_CB));
        let values = |s: &[&Slice]| -> Vec<u64> { s.iter().map(|s| count(s, "value")).collect() };
        assert_eq!(values(&flushes), values(&flushed), "a flush_cb a flush");
        for (cb, submit) in flushes.iter().zip(&flushed) {
            assert!(
                submit.start_ns <= cb.start_ns,
                "run before it was submitted"
            );
        }
        let sum: u64 = flushes.iter().map(|f| f.dur_ns).sum();
        near(
            sum,
            row(o, "gpu_flush"),
            1.0 + flushes.len() as f64,
            "gpu_flush",
        );
        held += 1 + flushes.len() + within(b, STAGE_TRACK.0, root).len();
        let early = flushes.iter().map(|f| count(f, "early")).collect();
        out.push((count(cb, "passes"), early));
    }
    let gpu = b.tracks[1..].iter().map(|t| t.slices.len()).sum::<usize>();
    assert_eq!(gpu, held, "a GPU slice in no frame");
    out
}

/// Two frames whose fills the render flushes, sampled: the four stages in
/// order inside the command buffer, each with the duration its row has,
/// less what `clamped` says was cut, and the row `cb_outside_span`; no `flush_cb`.
#[test]
#[ignore = "t3"]
fn a_sampled_blocks_gpu_tracks() {
    if skip("a_sampled_blocks_gpu_tracks") {
        return;
    }
    let _lock = test_lock();
    let ran = traced(&[Case {
        sampled: true,
        apart: false,
        set: |r| r.set_early(false),
    }]);
    let got = command_buffers(&ran, 0);
    assert_eq!(got, [(1, vec![]), (1, vec![])]);
    let b = &ran.blocks[0];
    let stages: Vec<&Slice> = b
        .tracks
        .iter()
        .filter(|t| t.name == STAGE_TRACK.0)
        .flat_map(|t| &t.slices)
        .collect();
    let cbs = b.tracks.iter().find(|t| t.name == FRAME_TRACK.0).unwrap();
    assert_eq!(stages.len(), 8, "four stages a frame");
    for ((s, cb), o) in stages.chunks(4).zip(&cbs.slices).zip(&ran.frames[0]) {
        assert_eq!(
            s.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            STAGES
        );
        for s in s {
            let cut = s
                .args
                .get("clamped")
                .map_or(0.0, |c| c.number().expect("a number"));
            near(s.dur_ns, row(o, &s.name) - cut, 1.0, &s.name);
            let outside = s.args["cb_outside_span_us"].number().expect("a number");
            let want = row(o, "cb_outside_span");
            assert!((outside - want).abs() < 1e-3, "{outside}, not {want}");
            assert!(cb.start_ns <= s.start_ns, "{} before its buffer", s.name);
        }
        for w in s.windows(2) {
            assert!(w[0].end_ns() <= w[1].start_ns, "{} overlaps", w[1].name);
        }
        assert!(s[3].end_ns() <= cb.end_ns(), "composite after its buffer");
    }
}

/// Two blocks without markers, one whose flushes are made apart from the
/// render and one whose batches' ends flush early: each such flush has its
/// `flush_cb`, `early` 0 and 1; no stage. Written, the two blocks have an
/// `s` and an `f` a GPU slice, their ids distinct though the values are
/// not.
#[test]
#[ignore = "t3"]
fn flushes_and_flows_of_two_blocks() {
    if skip("flushes_and_flows_of_two_blocks") {
        return;
    }
    let _lock = test_lock();
    let ran = traced(&[
        Case {
            sampled: false,
            apart: true,
            set: |r| r.set_early(false),
        },
        Case {
            sampled: false,
            apart: false,
            set: |r| r.set_tail_floor(1),
        },
    ]);
    for (passes, early) in command_buffers(&ran, 0) {
        assert_eq!((passes, early), (1, vec![0]), "one flush apart a frame");
    }
    for (_, early) in command_buffers(&ran, 1) {
        assert!(
            !early.is_empty() && early.iter().all(|&e| e == 1),
            "{early:?}"
        );
    }
    let gpu: Vec<&Slice> = ran
        .blocks
        .iter()
        .flat_map(|b| &b.tracks[1..])
        .inspect(|t| assert_ne!(t.name, STAGE_TRACK.0, "stages without markers"))
        .flat_map(|t| &t.slices)
        .collect();
    assert!(gpu.len() >= 8, "a flush and a render a frame");

    let file = TraceFile {
        meta: Meta::default(),
        blocks: ran.blocks.clone(),
    };
    let text = file.write();
    assert_eq!(TraceFile::read(&text).unwrap(), file);
    let j: Json = serde_json::from_str(&text).unwrap();
    let events = j["traceEvents"].as_array().unwrap();
    let ids = |ph: &str| -> Vec<u64> {
        let of = events.iter().filter(|e| e["ph"] == ph);
        of.map(|e| e["id"].as_u64().expect("an id")).collect()
    };
    let (s, f) = (ids("s"), ids("f"));
    assert_eq!(
        (s.len(), f.len()),
        (gpu.len(), gpu.len()),
        "a flow a commit"
    );
    let distinct = |ids: &[u64]| ids.iter().copied().collect::<BTreeSet<u64>>();
    assert_eq!(distinct(&s).len(), s.len(), "an id twice");
    assert_eq!(distinct(&s), distinct(&f));
}

/// A sampled block whose renders take several passes: `passes` on their
/// `frame_cb`s and no stage slice.
#[test]
#[ignore = "t3"]
fn renders_of_several_passes_have_no_stage() {
    if skip("renders_of_several_passes_have_no_stage") {
        return;
    }
    let _lock = test_lock();
    let ran = traced(&[Case {
        sampled: true,
        apart: false,
        set: |r| r.force_key_capacity(512),
    }]);
    for (passes, _) in command_buffers(&ran, 0) {
        assert!(passes > 1, "one pass: nothing is tested");
    }
    let tracks: Vec<&str> = ran.blocks[0]
        .tracks
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert!(!tracks.contains(&STAGE_TRACK.0), "{tracks:?}");
}
