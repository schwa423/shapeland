// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU's clock on real runs (step t7; OQ-48, D-129), only with
//! `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass). The first
//! two tests hold what the placing rests on, with Metal's call made here:
//! a pair's CPU half is host nanoseconds, a GPU tick is a nanosecond, and
//! the stage markers fall inside their command buffers. The others hold
//! the renderer's hook and the host's use of it. The arithmetic by hand is
//! `trace/clocks/tests.rs`'s; each test's comment ends with the fault it is
//! there to catch.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::time::Duration;

use objc2::Message;
use objc2::rc::Retained;
use objc2_metal::MTLDevice;
use spinext_core::{SurfaceSize, TileSize};
use spinext_metal::metal::Device;
use spinext_metal::renderer::testing::{Hooks, sample_clocks};
use spinext_trace::{Session, test_lock};

use super::Params;
use super::bench::{BENCH_SCENES_VAR, BenchKind, bench_file, scripted_views};
use super::bench_blocks::{load_unit, timed_frame};
use super::host::{FrameFn, FrameOut, Host, Pace};
use crate::demo::frame::{DemoRenderer, DemoScene, Stage, multiapp_scene};
use crate::demo::scenes::{self, MultiAppKind};
use crate::demo::view::{RendererKind, View};
use crate::profile::{Timebase, now_ticks, timebase};
use crate::trace::TraceMode;
use crate::trace::file::{Slice, TraceFile};
use crate::trace::gpu::{FRAME_TRACK, Marks, Render, STAGE_TRACK, STAGES, Work};
use crate::trace::tests::alone;

const SIZE: SurfaceSize = SurfaceSize::new(640, 400);

fn skip(test: &str) -> bool {
    if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
        println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
        return true;
    }
    !alone(&format!("workloads::trace_clock::{test}"))
}

/// Metal's call: the CPU half and the GPU half.
fn direct(d: &Device) -> (u64, u64) {
    let (mut cpu, mut gpu) = (0u64, 0u64);
    // SAFETY: two valid, writable words of an `MTLTimestamp` (64 bits),
    // which live past the call.
    unsafe { d.sampleTimestamps_gpuTimestamp(NonNull::from(&mut cpu), NonNull::from(&mut gpu)) };
    (cpu, gpu)
}

/// The tightest of eight direct readings between two reads of Mach time:
/// its halves, and its bracket's ends, host nanoseconds, the second a tick
/// after the read.
struct Read {
    cpu: i64,
    gpu: i64,
    from: i64,
    to: i64,
}

fn read(d: &Device, tb: Timebase) -> Read {
    let readings = [(); 8].map(|()| {
        let before = now_ticks().unwrap();
        let halves = direct(d);
        (before, halves, now_ticks().unwrap())
    });
    let (before, (cpu, gpu), after) = readings
        .into_iter()
        .min_by_key(|(before, _, after)| after - before)
        .unwrap();
    Read {
        cpu: cpu as i64,
        gpu: gpu as i64,
        from: tb.ticks_to_ns(before) as i64,
        to: tb.ticks_to_ns(after + 1) as i64 + 1,
    }
}

fn metal_stage() -> (Stage, Retained<Device>) {
    let mut stage = Stage::new(RendererKind::Metal).unwrap();
    let DemoRenderer::Metal(r) = stage.renderer() else {
        panic!("a metal stage");
    };
    r.set_probe(true).unwrap();
    let device = r.device().retain();
    (stage, device)
}

/// Over 40 readings 5 ms apart: the CPU half lies between the reads of
/// Mach time around it as host nanoseconds, and is no count of Mach ticks;
/// both halves rise; between any two readings the GPU half's distance is
/// the CPU half's to the readings' error, so a tick is a nanosecond.
/// Fault: a system whose pair is on other scales, on which the stages keep
/// their old place.
#[test]
fn a_pair_is_host_nanoseconds_and_a_tick_is_one() {
    if skip("a_pair_is_host_nanoseconds_and_a_tick_is_one") {
        return;
    }
    let tb = timebase().unwrap();
    let (_stage, device) = metal_stage();
    let reads: Vec<Read> = (0..40)
        .map(|_| {
            std::thread::sleep(Duration::from_millis(5));
            read(&device, tb)
        })
        .collect();
    for r in &reads {
        assert!((r.from..=r.to).contains(&r.cpu), "outside its bracket");
        let ticks = tb.ns_to_ticks(r.cpu as u64) as i64;
        assert!(
            tb.numer == tb.denom || (r.cpu - ticks).abs() > 1_000_000_000,
            "the CPU half is Mach ticks"
        );
    }
    let width = |r: &Read| r.to - r.from;
    let first = &reads[0];
    let mut worst = 0;
    for w in reads.windows(2) {
        let b = &w[1];
        assert!(b.cpu > w[0].cpu && b.gpu > w[0].gpu, "a clock went back");
        let off = ((b.gpu - first.gpu) - (b.cpu - first.cpu)).abs();
        assert!(off <= width(first) + width(b), "{off} ns off a tick a ns");
        worst = worst.max(off);
    }
    println!(
        "timebase {}/{}; GPU half less CPU half {} ns, over 200 ms at most {worst} ns off it; \
         the widest bracket kept {} ns",
        tb.numer,
        tb.denom,
        first.gpu - first.cpu,
        reads.iter().map(width).max().unwrap()
    );
}

/// The markers of 20 renders of Glyph, and of Tiger and Paris where their
/// scene files are, each mapped by a pair read before its frame: in order,
/// the first no earlier than its command buffer's `GPUStartTime` and the
/// last no later than its `GPUEndTime`, to the pair's error and 1 ns for
/// host seconds in a double. Fault: stage counters on another clock than
/// the pair's GPU half.
#[test]
fn the_markers_fall_in_their_command_buffers() {
    if skip("the_markers_fall_in_their_command_buffers") {
        return;
    }
    let _lock = test_lock();
    let tb = timebase().unwrap();
    let mut scenes: Vec<(String, DemoScene, SurfaceSize, [View; 2])> = Vec::new();
    let glyph = multiapp_scene("glyph", MultiAppKind::Glyph, SIZE).unwrap();
    let views = [1.0, 3.0].map(|factor| {
        let mut v = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
        assert!(v.zoom_about(factor, [320.0, 200.0]));
        v
    });
    scenes.push(("glyph".into(), glyph, SIZE, views));
    let var = std::env::var_os(BENCH_SCENES_VAR);
    for name in ["tiger", "paris"] {
        if !bench_file(scenes::find(name).unwrap(), var.as_deref())
            .0
            .is_file()
        {
            println!("SKIPPED: {name}: its scene file is not present");
            continue;
        }
        for kind in [BenchKind::Move, BenchKind::Zoom] {
            let u = load_unit(&format!("{name}-1280x800")).unwrap();
            let views = scripted_views(kind, u.home, u.dims).unwrap();
            scenes.push((format!("{name} {}", kind.name()), u.demo, u.size, views));
        }
    }
    let session = Session::start(1 << 10).unwrap();
    for (name, scene, size, views) in &scenes {
        let (mut stage, device) = metal_stage();
        // The most and the least, nanoseconds: from the command buffer's
        // start to the first marker's, from the last marker's end to the
        // command buffer's, which is what end-aligned stages are off by.
        let (mut head, mut tail) = ([i64::MAX, i64::MIN], [i64::MAX, i64::MIN]);
        let mut error = 0;
        for i in 0..20 {
            let p = read(&device, tb);
            session.record(true);
            let out = timed_frame(&mut stage, scene, &views[i % 2], *size, TileSize::T16, true);
            session.record(false);
            let render = out.unwrap().traced.unwrap().render.expect("one render");
            if render.passes != 1 {
                continue;
            }
            let marks = render.marks.expect("markers");
            let marks: Vec<i64> = marks
                .as_flattened()
                .iter()
                .map(|t| t.expect("a sample") as i64 - p.gpu + p.cpu)
                .collect();
            assert!(marks.is_sorted(), "{name} {i}: markers out of order");
            let [start, end] = [render.gpu_start, render.gpu_end].map(|s| (s * 1e9).round() as i64);
            let (h, t) = (marks[0] - start, end - marks[marks.len() - 1]);
            error = p.to - p.from + 1;
            assert!(
                h >= -error,
                "{name} {i}: starts {} ns before its buffer",
                -h
            );
            assert!(t >= -error, "{name} {i}: ends {} ns after its buffer", -t);
            head = [head[0].min(h), head[1].max(h)];
            tail = [tail[0].min(t), tail[1].max(t)];
        }
        assert!(head[0] <= head[1], "{name}: no render of one pass");
        println!("{name}: head {head:?} ns, tail {tail:?} ns, the last pair's error {error} ns");
    }
}

/// The hook's pair is one of Metal's own: each half between those of a
/// direct call before it and one after. Fault: a half left at 0, or taken
/// from another clock. (Where both halves are the same number, halves
/// swapped are not told apart.)
#[test]
#[ignore = "t7"]
fn the_hook_reads_both_clocks() {
    if skip("the_hook_reads_both_clocks") {
        return;
    }
    let (_stage, device) = metal_stage();
    for _ in 0..100 {
        let a = direct(&device);
        let p = sample_clocks(&device);
        let b = direct(&device);
        assert!((a.0..=b.0).contains(&p.cpu), "the CPU half");
        assert!((a.1..=b.1).contains(&p.gpu), "the GPU half");
    }
}

/// A block through the host whose frames hand it a made-up render: 3 ms of
/// GPU time that ended 2 ms ago, its markers over in the first, told in
/// the GPU's own time by a direct reading. Its stages are where the
/// markers were, to the readings' errors, and not 2 ms later at the
/// command buffer's end; its file states the error, no more than 20 us.
/// Fault: a host that reads no pair, or reads it and does not hand it to
/// the placing.
#[test]
#[ignore = "t7"]
fn the_host_places_the_stages_by_its_pairs() {
    if skip("the_host_places_the_stages_by_its_pairs") {
        return;
    }
    let _lock = test_lock();
    let tb = timebase().unwrap();
    let (_stage, device) = metal_stage();
    let params = Params {
        b2b_samples: 2,
        trace: TraceMode::Write,
        trace_events: 1 << 10,
        ..Params::default()
    };
    let mut h = Host::for_tests(params).unwrap();
    // Each traced frame's stages' starts, host nanoseconds, and the error
    // of the reading they were made up with.
    let made = RefCell::new(Vec::new());
    let mut frames = FrameFn(|| {
        let p = read(&device, tb);
        let start = p.cpu - 5_000_000;
        let marks: Marks = std::array::from_fn(|i| {
            let t = p.gpu - 5_000_000 + 10_000 + 200_000 * i as i64;
            [Some(t as u64), Some(t as u64 + 8_000)]
        });
        let traced = spinext_trace::recording().then(|| {
            let starts: [i64; 4] = std::array::from_fn(|i| start + 18_000 + 200_000 * i as i64);
            made.borrow_mut().push((starts, p.to - p.from));
            Work {
                render: Some(Render {
                    value: 7,
                    keys: 1,
                    passes: 1,
                    gpu_start: start as f64 / 1e9,
                    gpu_end: (start + 3_000_000) as f64 / 1e9,
                    marks: Some(marks),
                }),
                flushes: vec![],
            }
        });
        Ok(FrameOut {
            rows: vec![("made_up".into(), 1.0)],
            gpu: None,
            traced,
        })
    });
    h.block("made-up".into(), Pace::B2b, 2, &device, &mut frames, vec![])
        .unwrap();
    let made = made.take();
    let t = h.tracer.take().expect("a traced host's tracer");
    let mapping = t.mapping;
    let c = t.clock().expect("a clock");
    let stages: Vec<&Slice> = t.blocks[0]
        .tracks
        .iter()
        .filter(|t| t.name == STAGE_TRACK.0)
        .flat_map(|t| &t.slices)
        .collect();
    assert_eq!((made.len(), stages.len()), (2, 8), "four stages a frame");
    for (s, (starts, error)) in stages.chunks(4).zip(&made) {
        for ((s, want), name) in s.iter().zip(starts).zip(STAGES) {
            assert_eq!(s.name, name);
            let off = mapping.host_ns(s.start_ns) - want;
            let allowed = error + c.error_ns() as i64 + 2;
            assert!(off.abs() <= allowed, "{name}: {off} ns off, not {allowed}");
            assert!(!s.args.contains_key("clamped"), "{name}: cut");
        }
    }

    let dir = std::env::temp_dir().join(format!("spinext-host-clock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let done = t.finish(&dir, 1, "made-up", String::new(), TraceMode::Write);
    let text = std::fs::read_to_string(dir.join(crate::trace::trace_file_name(1)));
    std::fs::remove_dir_all(&dir).unwrap();
    done.unwrap();
    let j: serde_json::Value = serde_json::from_str(&text.unwrap()).unwrap();
    let error = j["metadata"]["gpu_clock_error_ns"].as_u64();
    assert_eq!(error, Some(c.error_ns()));
    assert!((1..=20_000).contains(&c.error_ns()), "{} ns", c.error_ns());
}

/// A sampled Glyph block of real renders: four stages a frame, in order,
/// none over the next, all inside their command buffer, each starting
/// where its marker ended on a clock the test reads itself; what was cut
/// is no more than the error the block states. Fault: `clamped` hiding
/// stages that are far off.
#[test]
#[ignore = "t7"]
fn a_real_blocks_stages_are_cut_by_the_error_at_most() {
    if skip("a_real_blocks_stages_are_cut_by_the_error_at_most") {
        return;
    }
    let _lock = test_lock();
    let tb = timebase().unwrap();
    let scene = multiapp_scene("glyph", MultiAppKind::Glyph, SIZE).unwrap();
    let view = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let (mut stage, device) = metal_stage();
    let params = Params {
        width: SIZE.width,
        height: SIZE.height,
        b2b_samples: 20,
        trace: TraceMode::Discard,
        trace_events: 1 << 12,
        ..Params::default()
    };
    let mut h = Host::for_tests(params).unwrap();
    let works = RefCell::new(Vec::new());
    let mut frames = FrameFn(|| {
        let out = timed_frame(&mut stage, &scene, &view, SIZE, TileSize::T16, true)?;
        works.borrow_mut().extend(out.traced.clone());
        Ok(out)
    });
    let p = read(&device, tb);
    h.block("glyph".into(), Pace::B2b, 20, &device, &mut frames, vec![])
        .unwrap();
    let t = h.tracer.take().expect("a traced host's tracer");
    let error = t.clock().expect("a clock").error_ns();
    let file = TraceFile {
        blocks: t.blocks,
        ..TraceFile::default()
    };
    let on = |name: &str| -> Vec<&Slice> {
        let of = file.blocks[0].tracks.iter().filter(|t| t.name == name);
        of.flat_map(|t| &t.slices).collect()
    };
    let (cbs, stages) = (on(FRAME_TRACK.0), on(STAGE_TRACK.0));
    let works = works.take();
    assert_eq!((works.len(), cbs.len(), stages.len()), (20, 20, 80));
    for ((w, cb), stages) in works.iter().zip(cbs).zip(stages.chunks(4)) {
        let marks = w.render.as_ref().unwrap().marks.unwrap();
        let mut from = cb.start_ns;
        for (i, s) in stages.iter().enumerate() {
            assert_eq!(s.name, STAGES[i]);
            assert!(s.start_ns >= from, "{}: over the one before", s.name);
            from = s.end_ns();
            let cut = s.args.get("clamped").map_or(0.0, |c| c.number().unwrap());
            assert!(cut * 1e3 <= error as f64 + 2.0, "{}: {cut} us cut", s.name);
            let want = marks[i][1].unwrap() as i64 - p.gpu + p.cpu;
            let off = t.mapping.host_ns(s.start_ns) - want;
            let allowed = p.to - p.from + error as i64 + 2;
            assert!(off.abs() <= allowed, "{}: {off} ns off", s.name);
        }
        assert!(from <= cb.end_ns(), "past its command buffer's end");
    }
}
