// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the slices of a timed frame (design/021 sections 3, 5 and 6;
//! row t1a of "Steps"): [`timed_frame`] on the Glyph scene through
//! [`Host::block`], two samples, on the GPU (only with
//! `SPINEXT_REQUIRE_METAL=1`, otherwise a skip line and a pass); and the
//! demo's frame builder alone, on `cpu`, with scenes of the test's own.
//! What each slice must carry is read from what the build returned
//! ([`Built`], [`SecondBuilt`]), and its names from `spinext/TRACE.md`.

use std::collections::BTreeMap;
use std::sync::MutexGuard;

use objc2::Message;
use spinext_core::{SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::Hooks;
use spinext_trace::{Session, test_lock};

use super::Params;
use super::bench_blocks::{draw, timed_frame};
use super::host::{FrameOut, Frames, Host, Pace};
use crate::demo::frame::{
    Built, DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage, load_scene, multiapp_scene,
};
use crate::demo::scenes::{Home, MultiAppKind};
use crate::demo::view::{RendererKind, View};
use crate::trace::TraceMode;
use crate::trace::file::{Arg, Block, FRAME, MEASURE, Slice, Track};
use crate::trace::names::{COUNTER_TRACK, Row, rows};
use crate::trace::tests::alone;

const SIZE: SurfaceSize = SurfaceSize::new(640, 400);
const TILE: TileSize = TileSize::T16;

fn no_metal(test: &str) -> bool {
    let skip = std::env::var_os("SPINEXT_REQUIRE_METAL").is_none();
    if skip {
        println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
    }
    skip
}

fn glyphs() -> DemoScene {
    multiapp_scene("glyph", MultiAppKind::Glyph, SIZE).unwrap()
}

fn home() -> View {
    View::new(1.0, 0.0, [0.0, 0.0]).unwrap()
}

fn zoomed(factor: f64) -> View {
    let mut v = home();
    assert!(v.zoom_about(factor, [320.0, 200.0]));
    v
}

fn moved(px: i64) -> View {
    let mut v = home();
    assert!(v.pan_whole([px, 0]));
    v
}

/// A slice of a track with its path and the index of the slice it lies
/// directly in, by its times alone.
struct Placed<'a> {
    slice: &'a Slice,
    path: String,
    parent: Option<usize>,
}

/// The slices of `t`, each held to lie wholly inside its parent and after
/// its elder sibling.
fn placed(t: &Track) -> Vec<Placed<'_>> {
    let mut out: Vec<Placed<'_>> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for s in &t.slices {
        while open
            .last()
            .is_some_and(|&p| out[p].slice.end_ns() <= s.start_ns)
        {
            open.pop();
        }
        let parent = open.last().copied();
        let path = match parent {
            Some(p) => {
                let p = &out[p];
                assert!(p.slice.start_ns <= s.start_ns);
                assert!(
                    s.end_ns() <= p.slice.end_ns(),
                    "{} ends after its parent {}",
                    s.name,
                    p.path
                );
                format!("{}/{}", p.path, s.name)
            }
            None => s.name.clone(),
        };
        open.push(out.len());
        out.push(Placed {
            slice: s,
            path,
            parent,
        });
    }
    out
}

/// The harness's own slices (category `timing`) of each frame by path; no
/// slice lies outside a frame, and no path of these is twice in one. The
/// renderer's are `spinext-metal`'s tests' (D-110).
fn frames(b: &Block) -> Vec<BTreeMap<String, Slice>> {
    assert_eq!(b.tracks.len(), 1, "only the measuring thread's track");
    let t = &b.tracks[0];
    assert_eq!((t.tid, t.name.as_str()), (1, MEASURE));
    let mut out: Vec<BTreeMap<String, Slice>> = Vec::new();
    for p in placed(t) {
        if p.parent.is_none() {
            assert_eq!(p.slice.name, FRAME, "a slice outside every frame");
            out.push(BTreeMap::new());
        }
        if p.slice.cat != "timing" {
            continue;
        }
        let twice = out.last_mut().unwrap().insert(p.path, p.slice.clone());
        assert!(twice.is_none(), "{} twice in a frame", p.slice.name);
    }
    out
}

fn count(s: &Slice, arg: &str) -> u64 {
    match s.args.get(arg) {
        Some(Arg::U64(n)) => *n,
        a => panic!("{}: {arg} is {a:?}", s.name),
    }
}

fn number(s: &Slice, arg: &str) -> f64 {
    s.args
        .get(arg)
        .and_then(Arg::number)
        .unwrap_or_else(|| panic!("{}: no number {arg}", s.name))
}

fn listed() -> Vec<Row> {
    let md = concat!(env!("CARGO_MANIFEST_DIR"), "/../../TRACE.md");
    rows(&std::fs::read_to_string(md).unwrap()).unwrap()
}

/// Every path of `frame` has a row of `TRACE.md`, with exactly its
/// arguments and its crate, and the paths are `want`'s.
fn as_listed(frame: &BTreeMap<String, Slice>, want: &[&str]) {
    let listed = listed();
    for (path, s) in frame {
        let row = listed
            .iter()
            .find(|r| r.track == MEASURE && r.path == *path)
            .unwrap_or_else(|| panic!("no row of TRACE.md for {path}"));
        let mut args: Vec<&str> = row.args.iter().map(String::as_str).collect();
        args.sort_unstable();
        let got: Vec<&str> = s.args.keys().map(String::as_str).collect();
        assert_eq!(got, args, "the arguments of {path}");
        assert_eq!(s.cat, row.cat, "{path}");
    }
    let mut want = want.to_vec();
    want.sort_unstable();
    let got: Vec<&str> = frame.keys().map(String::as_str).collect();
    assert_eq!(got, want);
}

/// [`timed_frame`] on alternating views. What each frame builds is built
/// before it, in `setup`, which nothing records, by a twin on `cpu`,
/// where the counts are the same.
struct Alternating<'a> {
    stage: Stage,
    twin: Stage,
    scene: &'a DemoScene,
    views: [View; 2],
    next: usize,
    built: Vec<(Built, SecondBuilt, usize)>,
}

impl Frames for Alternating<'_> {
    fn setup(&mut self) -> Result<(), String> {
        let view = self.views[self.next];
        let b = self
            .twin
            .build(self.scene, &view, SIZE, self.scene.background)?;
        self.twin.release(&b.stale)?;
        let second = self.twin.second().unwrap_or_default();
        self.built.push((b, second, self.twin.cache().len()));
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let view = self.views[self.next];
        self.next ^= 1;
        let out = timed_frame(&mut self.stage, self.scene, &view, SIZE, TILE, false)?;
        let twins = self.built.last().map(|b| b.1);
        assert_eq!(self.stage.second(), twins, "the twin built another frame");
        Ok(out)
    }
}

/// Two samples of the Glyph scene on `views` under the second preparation:
/// the block's trace and what the two timed frames built; the last view's
/// pixels, drawn again by the traced stage, are `cpu`'s.
fn traced(views: [View; 2]) -> (Block, Vec<(Built, SecondBuilt, usize)>) {
    let scene = glyphs();
    let params = Params {
        width: SIZE.width,
        height: SIZE.height,
        b2b_samples: 2,
        trace: TraceMode::Discard,
        trace_events: 1 << 10,
        ..Params::default()
    };
    let mut h = Host::for_tests(params).unwrap();
    let second = |k| Stage::with_preparation(k, Preparation::Second).unwrap();
    let mut stage = second(RendererKind::Metal);
    let DemoRenderer::Metal(r) = stage.renderer() else {
        panic!("a metal stage");
    };
    let device = r.device().retain();
    let mut f = Alternating {
        stage,
        twin: second(RendererKind::Cpu),
        scene: &scene,
        views,
        next: 0,
        built: Vec::new(),
    };
    h.block("glyph".into(), Pace::B2b, 2, &device, &mut f, Vec::new())
        .unwrap();
    let last = views[f.next ^ 1];
    let (_, pixels, _) = draw(&mut f.stage, &scene, &last, SIZE, TILE, true).unwrap();
    let mut target = Target::new(SIZE);
    f.twin
        .draw_into(&scene, &last, scene.background, TILE, &mut target)
        .unwrap();
    assert!(
        pixels.unwrap() == target.into_bytes(),
        "pixels differ from cpu's"
    );
    let mut t = h.tracer.take().expect("a traced host's tracer");
    assert_eq!(t.dropped, 0);
    assert_eq!(t.blocks.len(), 1);
    let warm = f.built.len() - 2;
    (t.blocks.pop().unwrap(), f.built.split_off(warm))
}

/// What a frame of either kind has: the root with its three arguments,
/// the four stages once each and in order, `wait` without items, the
/// stale count on `release`; and within the frame's time one value of
/// each counter, the twin's.
fn stages_and_counters(b: &Block, built: &[(Built, SecondBuilt, usize)]) {
    let frames = frames(b);
    assert_eq!(frames.len(), 2, "two samples, two frames");
    let names: Vec<String> = listed()
        .into_iter()
        .filter(|r| r.track == COUNTER_TRACK)
        .map(|r| r.path)
        .collect();
    assert_eq!(names.len(), 3);
    assert_eq!(b.counters.len(), 6, "three counters a frame");
    for (i, (f, (built, second, rasters))) in frames.iter().zip(built).enumerate() {
        let root = &f["frame"];
        assert_eq!(count(root, "sample"), i as u64);
        let wall = number(root, "host_wall_us");
        assert!(wall > 0.0 && wall <= root.dur_ns as f64 / 1e3 + 1.0);
        let cpu = number(root, "host_cpu_us");
        assert!(cpu > 0.0 && cpu <= 1.1 * wall + 50.0, "{cpu} of {wall}");
        let stages = ["build", "render_call", "wait", "release"].map(|s| &f[&format!("frame/{s}")]);
        for w in stages.windows(2) {
            assert!(w[0].end_ns() <= w[1].start_ns, "{} late", w[0].name);
        }
        assert_eq!(count(stages[3], "items"), built.stale.len() as u64);
        for name in &names {
            let of: Vec<_> = b
                .counters
                .iter()
                .filter(|c| c.name == *name)
                .filter(|c| (root.start_ns..=root.end_ns()).contains(&c.at_ns))
                .collect();
            assert_eq!(of.len(), 1, "{name}, once a frame");
            let want = match name.as_str() {
                "rasters_held" => *rasters as u64,
                "flats_held" => second.flats_held as u64,
                _ => second.flat_bytes_held,
            };
            assert_eq!(of[0].value, want, "{name}");
        }
    }
}

const STAGES: [&str; 5] = [
    "frame",
    "frame/build",
    "frame/render_call",
    "frame/wait",
    "frame/release",
];

/// A traced block of two zooms, each to the other's level (so that flats are
/// uploaded and released): each frame has every stage and the whole
/// of the builder's full pass once, as `TRACE.md` lists them, nothing
/// outside a frame (the warm-up's frames, the probes), each argument the
/// build's own count.
#[test]
fn a_traced_block_of_zooms() {
    if no_metal("a_traced_block_of_zooms")
        || !alone("workloads::trace_glyph::a_traced_block_of_zooms")
    {
        return;
    }
    let _lock = test_lock();
    let (b, built) = traced([zoomed(1.0), zoomed(3.0)]);
    stages_and_counters(&b, &built);
    let scene = glyphs();
    let full = [
        "",
        "/resolve",
        "/place_instances",
        "/place_groups",
        "/commit",
        "/commit/layer_commit",
        "/commit/release_due",
        "/assemble",
    ]
    .map(|p| format!("frame/build/full{p}"));
    let mut want = STAGES.to_vec();
    want.extend(full.iter().map(String::as_str));
    for (f, (built, second, _)) in frames(&b).iter().zip(&built) {
        as_listed(f, &want);
        let drawn = built.frame.instances.len() as u64;
        let at = |p: &str| &f[&format!("frame/build/full{p}")];
        assert_eq!(count(at(""), "instances"), drawn);
        assert_eq!(count(at(""), "culled"), built.culled as u64);
        assert_eq!(count(at(""), "clipped"), built.clipped as u64);
        let whole = scene.desc.frame.instances.len() as u64;
        assert_eq!(count(at("/place_instances"), "items"), whole);
        assert_eq!(whole, drawn + built.culled as u64);
        let groups = scene.desc.frame.groups.len() as u64;
        assert_eq!(count(at("/place_groups"), "items"), groups);
        assert_eq!(count(at("/assemble"), "items"), drawn);
        let commit = at("/commit");
        assert_eq!(count(commit, "prepared"), built.prepared as u64);
        assert_eq!(count(commit, "segments"), built.segments as u64);
        assert_eq!(count(commit, "placed"), second.placed as u64);
        assert_eq!(count(commit, "uploaded"), second.uploaded as u64);
        assert!(second.placed > 0 && second.uploaded > 0 && !built.stale.is_empty());
    }
    // Distinct counts, so that no argument could stand for another.
    let (b, s, _) = &built[0];
    assert_ne!(b.stale.len(), 0);
    assert_ne!(s.placed, b.frame.instances.len());
}

/// A traced block of two moves: the build is a `shift` with the count of
/// the instances moved, and no `full`; the counters are the held ones.
#[test]
fn a_traced_block_of_moves() {
    if no_metal("a_traced_block_of_moves")
        || !alone("workloads::trace_glyph::a_traced_block_of_moves")
    {
        return;
    }
    let _lock = test_lock();
    let (b, built) = traced([moved(0), moved(3)]);
    stages_and_counters(&b, &built);
    let mut want = STAGES.to_vec();
    want.push("frame/build/shift");
    for (f, (built, second, rasters)) in frames(&b).iter().zip(&built) {
        as_listed(f, &want);
        let n = built.frame.instances.len();
        assert_eq!(count(&f["frame/build/shift"], "items"), n as u64);
        assert!(second.flats_held > 0 && *rasters > 0);
    }
}

/// `n` instances of one path, a triangle, in a group of opacity 0.5.
fn scene_of(n: usize) -> DemoScene {
    let mut svg = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 400"><g opacity="0.5">"#,
    );
    for i in 0..n {
        let (x, y) = (10 * (i % 60), 12 * (i / 60));
        svg.push_str(&format!(r#"<path d="M {x} {y} l 9 0 l -4 9 Z"/>"#));
    }
    svg.push_str("</g></svg>");
    load_scene("triangles", &svg, Home::SceneSize, 0).unwrap()
}

/// The slices a session records of builds of `scene` under `views` by a
/// `cpu` stage under `p`, by build; and what each built. The caller holds
/// the lock.
fn builds(
    _lock: &MutexGuard<'_, ()>,
    scene: &DemoScene,
    views: &[View],
    p: Preparation,
) -> Vec<(BTreeMap<String, Slice>, Built, SecondBuilt)> {
    let session = Session::start(1 << 10).unwrap();
    Session::name_thread(MEASURE);
    let mut stage = Stage::with_preparation(RendererKind::Cpu, p).unwrap();
    let mut out = Vec::new();
    for v in views {
        session.record(true);
        let built = stage.build(scene, v, SIZE, scene.background).unwrap();
        session.record(false);
        stage.release(&built.stale).unwrap();
        let b = Block::of("builds", &session.drain());
        let mut paths = BTreeMap::new();
        for p in placed(&b.tracks[0]) {
            assert!(paths.insert(p.path, p.slice.clone()).is_none(), "twice");
        }
        out.push((paths, built, stage.second().unwrap_or_default()));
    }
    out
}

/// The slices of a build do not grow with the instances: N and 4N of one
/// path give the same paths, each once, under both preparations, on the
/// first frame, a zoom and a move; the loops' `items` do grow.
#[test]
fn slices_do_not_grow_with_instances() {
    let lock = test_lock();
    let (small, large) = (scene_of(50), scene_of(200));
    let drawn = |s: &DemoScene| s.desc.frame.instances.len();
    assert_eq!((drawn(&small), drawn(&large)), (50, 200));
    let mut pan = zoomed(1.2);
    assert!(pan.pan_whole([2, 1]));
    let views = [home(), zoomed(1.2), pan];
    for p in [Preparation::First, Preparation::Second] {
        let a = builds(&lock, &small, &views, p);
        let b = builds(&lock, &large, &views, p);
        for (i, ((a, ..), (b, ..))) in a.iter().zip(&b).enumerate() {
            let paths = |f: &BTreeMap<String, Slice>| f.keys().cloned().collect::<Vec<_>>();
            assert_eq!(paths(a), paths(b), "{p:?}, frame {i}");
            let looped = if i == 2 {
                "shift"
            } else {
                "full/place_instances"
            };
            assert_eq!(count(&a[looped], "items"), 50);
            assert_eq!(count(&b[looped], "items"), 200);
        }
        assert_eq!(a[2].0.len(), 1, "a move is a shift alone");
    }
}

/// The builder's slices under the first preparation: no `release_due`,
/// `placed` and `uploaded` 0, what was prepared as the build says; the
/// loops' items under both, groups included.
#[test]
fn the_first_preparations_build() {
    let lock = test_lock();
    let scene = scene_of(30);
    let groups = scene.desc.frame.groups.len() as u64;
    assert!(groups > 0);
    let [first, second] = [Preparation::First, Preparation::Second]
        .map(|p| builds(&lock, &scene, &[home()], p).remove(0));
    let (f, built, _) = &first;
    let commit = &f["full/commit"];
    assert!(built.prepared > 0 && built.segments > built.prepared);
    assert_eq!(count(commit, "prepared"), built.prepared as u64);
    assert_eq!(count(commit, "segments"), built.segments as u64);
    assert_eq!((count(commit, "placed"), count(commit, "uploaded")), (0, 0));
    assert!(f.contains_key("full/commit/layer_commit"));
    assert!(!f.contains_key("full/commit/release_due"));
    let (s, _, counts) = &second;
    assert!(s.contains_key("full/commit/release_due"));
    assert_eq!(count(&s["full/commit"], "placed"), counts.placed as u64);
    for f in [f, s] {
        assert_eq!(count(&f["full/place_groups"], "items"), groups);
        assert_eq!(count(&f["full/assemble"], "items"), 30);
    }
}

/// `culled` and `clipped`: a view zoomed far in leaves most instances out
/// and clips a fill too large to draw whole; both counts are the build's,
/// the loop's `items` still the whole scene's, and `assemble`'s those
/// drawn.
#[test]
fn culled_and_clipped_are_the_builds() {
    let lock = test_lock();
    let scene = scene_of(200);
    let mut near = home();
    assert!(near.zoom_about(4_000.0, [3.0, 2.0]));
    for p in [Preparation::First, Preparation::Second] {
        let (f, built, _) = builds(&lock, &scene, &[near], p).remove(0);
        assert!(built.culled > 100 && built.clipped == 1, "the scene's view");
        let drawn = built.frame.instances.len() as u64;
        let full = &f["full"];
        assert_eq!(count(full, "culled"), built.culled as u64);
        assert_eq!(count(full, "clipped"), 1);
        assert_eq!(count(full, "instances"), drawn);
        assert_eq!(count(&f["full/place_instances"], "items"), 200);
        assert_eq!(count(&f["full/assemble"], "items"), drawn);
    }
}
