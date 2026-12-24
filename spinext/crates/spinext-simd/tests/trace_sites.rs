// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd`'s trace slices (design/021, section 5 and step t5; the brief
//! `spinext/steps/tr5.md`). The list below ([`BATCHES`], [`RENDER`],
//! [`RANGE`], [`rows`]) is what the renderer records and with which
//! arguments; `spinext/TRACE.md`'s rows of the crate `simd` are held to it.
//!
//! On the calling thread:
//!
//! - `simd_rasterize_all`, `simd_rasterize_placed_all`: the batch call.
//!   `items` is its fills; `shared`, those of `PARALLEL_SEGMENTS` segments
//!   or more that a renderer with a pool rasterizes on it, 0 without one.
//!   No slice follows a fill: not for a shared one either, nor for a call
//!   of `rasterize` or `rasterize_placed`.
//! - `simd_render`: the call. Under it `validate`; `tables`, the damaged
//!   tile rows and the frame's tables, `items` its instances; `bin`, the
//!   instances listed by tile row, `items` the same; `composite`, the
//!   parallel part, `items` the damaged tile rows. A frame without a
//!   damaged tile ends with `tables`.
//!
//! On the thread that ran it, inside the time of its `composite`: `range`,
//! a run of consecutive damaged tile rows, `first` the first one's place
//! among them and `items` their number. With a pool that thread is a
//! worker, whose track is [`WORKER`]; with one thread it is the caller, and
//! the path is `simd_render/composite/range`.
//!
//! The names differ from `metal`'s because `TRACE.md` has a path once a
//! track, and both renderers stand under the harness's `frame`.
//!
//! Every test that renders holds the recorder's test lock for all of it, so
//! that what the session holds is the test's own.

mod common;

use std::collections::BTreeSet;
use std::sync::MutexGuard;

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Color, Error, FillRule, FlatPath, Frame, Instance, Placed, PreparedFill, RasterId, Rect,
    Renderer, Segment, SurfaceSize, Target, TileSize, in_written_set,
};
use spinext_cpu::CpuRenderer;
use spinext_simd::{PARALLEL_SEGMENTS, SimdRenderer};
use spinext_testkit::play::{DamageMode, Reuse};
use spinext_trace::{Session, Slice, Value, test_lock};

use common::{assert_frames_equal, generated_cases, play_ok};

/// A path and its arguments' names in order.
type Listed = (&'static str, &'static [&'static str]);

/// The batch calls.
const BATCHES: [Listed; 2] = [
    ("simd_rasterize_all", &["items", "shared"]),
    ("simd_rasterize_placed_all", &["items"]),
];

/// A render's slices on the calling thread, in order.
const RENDER: [Listed; 5] = [
    ("simd_render", &[]),
    ("simd_render/validate", &[]),
    ("simd_render/tables", &["items"]),
    ("simd_render/bin", &["items"]),
    ("simd_render/composite", &["items"]),
];

/// A range, on a worker's track.
const RANGE: Listed = ("range", &["first", "items"]);

/// A range's path on the calling thread.
const CALLERS_RANGE: &str = "simd_render/composite/range";

/// The track of each of the renderer's worker threads.
const WORKER: &str = "simd worker";

/// The test's own thread.
const CALLER: &str = "the test's thread";

/// Design/021 section 6: the slices a frame at most.
const BUDGET: usize = 300;

/// The rows of `TRACE.md`: track, path and arguments. The harness's blocks
/// that time `simd` have no slice between `frame` and the renderer's.
fn rows() -> Vec<[String; 3]> {
    let row = |track: &str, path: String, args: &[&str]| [track.to_string(), path, args.join(" ")];
    let mut out: Vec<[String; 3]> = BATCHES
        .iter()
        .chain(&RENDER)
        .chain(&[(CALLERS_RANGE, RANGE.1)])
        .map(|(path, args)| row("measure", format!("frame/{path}"), args))
        .collect();
    out.push(row(WORKER, RANGE.0.into(), RANGE.1));
    out.sort();
    out
}

// ------------------------------------------------------------- scenes

/// Fills and instances of a small frame: enough of them that no slice of a
/// call is as short as the clock's tick (42 ns).
const N: usize = 48;

/// 50, 25 and 13 tile rows at tile sizes 4, 8 and 16.
const SIZE: SurfaceSize = SurfaceSize::new(120, 200);

/// The polygon through `p`, in subpixels, closed.
fn polygon(p: &[(i32, i32)]) -> PreparedFill {
    PreparedFill {
        segments: (0..p.len())
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                Segment::new(a.0, a.1, b.0, b.1)
            })
            .collect(),
        rule: FillRule::NonZero,
    }
}

/// `n` squares of 8 pixels at the origin.
fn squares(n: usize) -> Vec<PreparedFill> {
    let s = 8 * 32;
    vec![polygon(&[(0, 0), (s, 0), (s, s), (0, s)]); n]
}

/// A zigzag of [`PARALLEL_SEGMENTS`] segments: the smallest fill that a
/// renderer with a pool shares among its threads.
fn large() -> PreparedFill {
    let p: Vec<(i32, i32)> = (0..PARALLEL_SEGMENTS as i32)
        .map(|i| (i, 32 * 100 * (i % 2)))
        .collect();
    polygon(&p)
}

/// The square of 8 pixels as a flat path.
fn flat() -> FlatPath {
    let s = 32 * 8;
    FlatPath {
        rule: FillRule::NonZero,
        level: 1.0,
        bbox: [-1.0, 1.0, -1.0, 1.0],
        origin: [0.0, 0.0],
        half_extent: 1.0,
        exp: 0,
        q_max: [s as u32, s as u32],
        points: vec![[0, 0], [s, 0], [s, s], [0, s]],
        subpath_ends: vec![4],
    }
}

/// The identity: 2^39 in `a` is 1.
const IDENTITY: Placed = Placed {
    a: [1 << 39, 0, 0, 1 << 39],
    c: [0, 0],
};

/// `n` instances spread over the surface `size`, of `ids` in turn, all of
/// it damaged.
fn frame(ids: &[RasterId], n: usize, size: SurfaceSize) -> Frame {
    let mut f = Frame::new(size, Color::WHITE);
    let (w, h) = (size.width as usize - 8, size.height as usize - 8);
    f.instances = (0..n)
        .map(|k| Instance {
            raster: ids[k % ids.len()],
            dx: (37 * k % w) as i32,
            dy: (h * k / n) as i32,
            color: Color::new(200, (3 * k) as u8, 0, 255),
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 0,
        })
        .collect();
    f.damage = vec![Rect::of_surface(size)];
    f
}

/// The damaged tile rows of `f`, whose damage reaches the left edge.
fn damaged_rows(f: &Frame, tile: TileSize) -> usize {
    let t = tile.pixels();
    (0..f.size.height.div_ceil(t))
        .filter(|ty| in_written_set(&f.damage, tile, f.size, 0, (ty * t) as i32))
        .count()
}

/// `f` drawn by `r`.
fn draw(r: &mut SimdRenderer, f: &Frame, tile: TileSize) -> Target {
    let mut target = Target::new(f.size);
    r.render(f, tile, &mut target).expect("the frame renders");
    target
}

// ---------------------------------------------------------- recording

/// One slice with its path from the track's root.
#[derive(Debug)]
struct Site {
    path: String,
    slice: Slice,
}

impl Site {
    fn end_ns(&self) -> u64 {
        self.slice.start_ns + self.slice.dur_ns
    }

    fn value(&self, arg: &str) -> usize {
        match self.slice.args.iter().find(|(k, _)| *k == arg) {
            Some((_, Value::U64(v))) => *v as usize,
            v => panic!("{}: {arg} is {v:?}", self.path),
        }
    }
}

/// What a call recorded.
struct Recorded {
    /// The calling thread's slices, in order.
    caller: Vec<Site>,
    /// Each worker's.
    workers: Vec<Vec<Site>>,
}

impl Recorded {
    fn paths(&self) -> Vec<&str> {
        self.caller.iter().map(|s| s.path.as_str()).collect()
    }

    /// The calling thread's one slice at `path`.
    #[track_caller]
    fn one(&self, path: &str) -> &Site {
        let of: Vec<&Site> = self.caller.iter().filter(|s| s.path == path).collect();
        assert_eq!(of.len(), 1, "{path} in {:?}", self.paths());
        of[0]
    }
}

/// A track's slices with their paths, each held to lie inside its parent
/// and to have the list's arguments and the category `simd`.
fn placed(slices: Vec<Slice>, worker: bool) -> Vec<Site> {
    let mut out: Vec<Site> = Vec::new();
    let mut open: Vec<(String, u64)> = Vec::new();
    for slice in slices {
        let end = slice.start_ns + slice.dur_ns;
        while open.last().is_some_and(|&(_, e)| e <= slice.start_ns) {
            open.pop();
        }
        let path = match open.last() {
            Some((parent, e)) => {
                assert!(end <= *e, "{} ends after {parent}", slice.name);
                format!("{parent}/{}", slice.name)
            }
            None => slice.name.to_string(),
        };
        open.push((path.clone(), end));
        assert_eq!(slice.cat, "simd", "{path}");
        let names: Vec<&str> = slice.args.iter().map(|(k, _)| *k).collect();
        let args = if worker {
            (path == RANGE.0).then_some(RANGE.1)
        } else {
            BATCHES
                .iter()
                .chain(&RENDER)
                .chain(&[(CALLERS_RANGE, RANGE.1)])
                .find(|(p, _)| *p == path)
                .map(|(_, a)| *a)
        };
        assert_eq!(Some(&names[..]), args, "{path}, on a worker: {worker}");
        out.push(Site { path, slice });
    }
    out
}

/// A session, not recording yet, and the test lock, released after it.
struct Recorder {
    session: Session,
    _lock: MutexGuard<'static, ()>,
}

impl Recorder {
    /// Renderers made after this have their workers' tracks named.
    fn new() -> Recorder {
        let lock = test_lock();
        let session = Session::start(1 << 12).unwrap();
        Session::name_thread(CALLER);
        Recorder {
            session,
            _lock: lock,
        }
    }

    /// `f`'s result and what it recorded, on the calling thread and on
    /// threads named [`WORKER`]; on no other.
    fn of<T>(&self, f: impl FnOnce() -> T) -> (T, Recorded) {
        self.session.record(true);
        let out = f();
        self.session.record(false);
        let d = self.session.drain();
        assert_eq!(d.dropped, 0);
        let mut r = Recorded {
            caller: Vec::new(),
            workers: Vec::new(),
        };
        for t in d.tracks {
            match t.name.as_str() {
                CALLER => r.caller = placed(t.slices, false),
                WORKER => r.workers.push(placed(t.slices, true)),
                other => panic!("slices on the track {other}: {:?}", t.slices),
            }
        }
        (out, r)
    }
}

/// The paths of a render of a damaged frame on the calling thread of a
/// renderer with `n` threads.
fn render_paths(n: usize) -> Vec<&'static str> {
    let mut v: Vec<&str> = RENDER.iter().map(|(p, _)| *p).collect();
    v.extend((n == 1).then_some(CALLERS_RANGE));
    v
}

/// The ranges of a render: at 1 thread on the caller's track, else on at
/// most `n` workers' and none on the caller's; each inside `composite`,
/// one at a time on a track. In the order of their rows they are disjoint
/// and hold all of the `rows` damaged tile rows. Returns their number.
#[track_caller]
fn assert_ranges(r: &Recorded, n: usize, rows: usize, what: &str) -> usize {
    let composite = r.one("simd_render/composite");
    assert_eq!(composite.value("items"), rows, "{what}: composite");
    let mine: Vec<&Site> = r
        .caller
        .iter()
        .filter(|s| s.slice.name == RANGE.0)
        .collect();
    let mut ranges: Vec<&Site> = if n == 1 {
        assert!(r.workers.is_empty(), "{what}: a worker of 1 thread");
        mine
    } else {
        assert!(mine.is_empty(), "{what}: on the caller's track: {mine:?}");
        assert!(r.workers.len() <= n, "{what}: {} workers", r.workers.len());
        r.workers.iter().flatten().collect()
    };
    ranges.sort_by_key(|s| s.value("first"));
    let mut next = 0;
    for s in &ranges {
        assert!(
            composite.slice.start_ns <= s.slice.start_ns && s.end_ns() <= composite.end_ns(),
            "{what}: a range outside composite: {s:?}, {composite:?}"
        );
        assert_eq!(
            s.value("first"),
            next,
            "{what}: missing or twice: {ranges:?}"
        );
        assert!(s.value("items") >= 1, "{what}: {s:?}");
        next += s.value("items");
    }
    assert_eq!(next, rows, "{what}: the rows the ranges hold");
    ranges.len()
}

// -------------------------------------------------------------- tests

/// `TRACE.md`'s rows of the crate `simd` are [`rows`], each once.
///
/// Fails for a slice built and not listed, or listed with other arguments
/// or on another track.
#[test]
fn trace_md_lists_simds_rows() {
    let md = concat!(env!("CARGO_MANIFEST_DIR"), "/../../TRACE.md");
    let text = std::fs::read_to_string(md).unwrap();
    let mut got = Vec::new();
    for line in text.lines().filter(|l| l.starts_with("| `simd` |")) {
        let cells: Vec<String> = line
            .trim_matches('|')
            .split('|')
            .map(|c| c.replace(['`', ','], "").trim().to_string())
            .collect();
        let [_, track, path, args] = &cells[..] else {
            panic!("not four cells: {line}");
        };
        let args = if args == "-" { "" } else { args };
        got.push([track.clone(), path.clone(), args.to_string()]);
    }
    got.sort();
    assert_eq!(got, rows());
}

/// The list itself: no path twice on a track, no name twice along a path,
/// at most the recorder's four arguments; and no path that another
/// crate's row of `TRACE.md` has on the same track.
///
/// Fails for a name of `metal`'s taken for `simd` too (`validate` directly
/// under `frame`, `rasterize_all`).
#[test]
fn the_list_is_well_formed() {
    let rows = rows();
    let paths: BTreeSet<(&str, &str)> = rows.iter().map(|[t, p, _]| (&t[..], &p[..])).collect();
    assert_eq!(paths.len(), rows.len(), "a path twice");
    let md = concat!(env!("CARGO_MANIFEST_DIR"), "/../../TRACE.md");
    let text = std::fs::read_to_string(md).unwrap();
    for [track, path, args] in &rows {
        let names: Vec<&str> = path.split('/').collect();
        let distinct: BTreeSet<&&str> = names.iter().collect();
        assert_eq!(distinct.len(), names.len(), "a name twice in {path}");
        assert!(args.split_whitespace().count() <= spinext_trace::MAX_ARGS);
        let row = format!("| `{track}` | `{path}` |");
        let of_others = text
            .lines()
            .filter(|l| l.contains(&row) && !l.starts_with("| `simd` |"));
        assert_eq!(of_others.count(), 0, "another crate has {path}");
    }
}

/// The batch calls at 1, 2 and 3 threads: one slice each with its fills
/// counted, and the shared ones. Nothing for `rasterize` or
/// `rasterize_placed`, and nothing on a worker, a shared fill's work
/// included.
///
/// Fails for `shared` counted without a pool, or by another threshold; a
/// slice in `rasterize`, which the batch calls run once a fill.
#[test]
fn a_batch_call_is_one_slice() {
    let rec = Recorder::new();
    for n in [1, 2, 3] {
        let mut r = SimdRenderer::with_threads(n);
        for large_fills in [0, 1, 4] {
            let what = format!("{n} threads, {large_fills} large fills");
            let mut fills = squares(N);
            fills.extend(vec![large(); large_fills]);
            let (_, got) = rec.of(|| r.rasterize_all(&fills).unwrap());
            assert_eq!(got.paths(), ["simd_rasterize_all"], "{what}");
            assert!(got.workers.is_empty(), "{what}: on a worker");
            let s = &got.caller[0];
            assert_eq!(s.value("items"), N + large_fills, "{what}");
            let shared = if n == 1 { 0 } else { large_fills };
            assert_eq!(s.value("shared"), shared, "{what}");
        }
        let id = r.upload_flat(&flat()).unwrap();
        let (_, got) = rec.of(|| r.rasterize_placed_all(&[(id, IDENTITY); N]).unwrap());
        assert_eq!(got.paths(), ["simd_rasterize_placed_all"], "{n} threads");
        assert_eq!(got.caller[0].value("items"), N);

        let (_, got) = rec.of(|| {
            r.rasterize(&large()).unwrap();
            r.rasterize_placed(id, &IDENTITY).unwrap();
        });
        assert!(got.caller.is_empty() && got.workers.is_empty(), "one fill");
    }
}

/// A render at 1, 2 and 3 threads, every tile size, the whole surface and
/// two parts of it damaged, by both constructors that start a pool: the
/// caller's slices are the list's in order, and the ranges hold every
/// damaged tile row once, on the workers' tracks, within `composite`
/// ([`assert_ranges`]).
///
/// Fails for ranges recorded on the calling thread; a range missing or
/// recorded twice; `first` counted in the surface's tile rows and not in
/// the damaged ones; workers named by one constructor alone.
#[test]
fn a_renders_ranges_hold_every_damaged_row_once() {
    let rec = Recorder::new();
    let whole = vec![Rect::of_surface(SIZE)];
    let parts = vec![Rect::new(0, 3, 50, 20), Rect::new(0, 100, 120, 140)];
    for n in [1, 2, 3] {
        let makes = [
            SimdRenderer::with_threads(n),
            SimdRenderer::with_thread_start(n, |_| {}),
        ];
        for (made, mut r) in makes.into_iter().enumerate() {
            let ids = r.rasterize_all(&squares(N)).unwrap();
            let mut f = frame(&ids, N, SIZE);
            for tile in TileSize::ALL {
                for damage in [&whole, &parts] {
                    f.damage.clone_from(damage);
                    let what = format!(
                        "{n} threads, constructor {made}, T{}, {} rectangles",
                        tile.pixels(),
                        damage.len()
                    );
                    let (_, got) = rec.of(|| draw(&mut r, &f, tile));
                    assert_eq!(got.paths(), render_paths(n), "{what}");
                    assert_ranges(&got, n, damaged_rows(&f, tile), &what);
                    for path in ["simd_render/tables", "simd_render/bin"] {
                        assert_eq!(got.one(path).value("items"), N, "{what}: {path}");
                    }
                }
            }
        }
    }
}

/// Calls that return early, one after another in one recording: a batch
/// with an invalid last fill, one with an unknown path, a render of an
/// unknown raster and one without a damaged tile. Each leaves its closed
/// slices, as far as it came, and the render after them has its own, none
/// of them under an earlier call's.
///
/// Fails for a slice that an early return leaves open or unwritten; a
/// `composite` for a frame that composites nothing.
#[test]
fn early_returns_end_their_slices() {
    let rec = Recorder::new();
    for n in [1, 3] {
        let mut r = SimdRenderer::with_threads(n);
        let ids = r.rasterize_all(&squares(N)).unwrap();
        let good = frame(&ids, N, SIZE);
        let mut unknown = good.clone();
        unknown.instances[N - 1].raster = RasterId(1 << 30);
        let mut still = good.clone();
        still.damage.clear();
        let mut fills = squares(N);
        fills.push(polygon(&[(0, 0), (1 << 21, 0), (0, 32)]));
        let id = r.upload_flat(&flat()).unwrap();
        let mut pairs = vec![(id, IDENTITY); N];
        pairs.push((FlatId(1 << 30), IDENTITY));

        let ((), got) = rec.of(|| {
            assert!(r.rasterize_all(&fills).is_err());
            assert!(r.rasterize_placed_all(&pairs).is_err());
            let mut target = Target::new(SIZE);
            let e = r.render(&unknown, TileSize::T16, &mut target);
            assert!(matches!(e, Err(Error::UnknownRaster { .. })), "{e:?}");
            draw(&mut r, &still, TileSize::T16);
            draw(&mut r, &good, TileSize::T16);
        });
        let mut want = vec![
            "simd_rasterize_all",
            "simd_rasterize_placed_all",
            "simd_render",
            "simd_render/validate",
            "simd_render",
            "simd_render/validate",
            "simd_render/tables",
        ];
        want.extend(render_paths(n));
        assert_eq!(got.paths(), want, "{n} threads");
        assert_ranges(&got, n, 13, &format!("{n} threads"));
    }
}

/// Four times the fills and the instances give the same slices on the
/// calling thread, and never more ranges than tile rows. Four times the
/// tile rows give the same slices at 1 thread, and with a pool at most half
/// as many ranges as rows (the least of ten frames, since each theft makes
/// some). That limit is for the 128 rows only: thefts alone can pass it at
/// 32, where the ranges are held to be no more than the rows.
///
/// Fails for a slice a fill or an instance; a slice a tile row or a tile.
#[test]
fn slices_do_not_follow_fills_instances_or_tiles() {
    const TALL: SurfaceSize = SurfaceSize::new(64, 512);
    let rec = Recorder::new();
    for n in [1, 3] {
        let mut r = SimdRenderer::with_threads(n);
        let mut callers = Vec::new();
        for k in [N, 4 * N] {
            let (f, batch) = rec.of(|| {
                let ids = r.rasterize_all(&squares(k)).unwrap();
                frame(&ids, k, TALL)
            });
            for (tile, rows) in [(TileSize::T16, 32), (TileSize::T4, 128)] {
                let what = format!("{n} threads, {k} fills, {rows} rows");
                let mut least = usize::MAX;
                for _ in 0..10 {
                    let (_, got) = rec.of(|| draw(&mut r, &f, tile));
                    least = least.min(assert_ranges(&got, n, rows, &what));
                    let all = [batch.paths(), got.paths()].concat();
                    callers.push(all.into_iter().map(String::from).collect::<Vec<_>>());
                }
                let most = match (n, rows) {
                    (1, _) => 1,
                    (_, 128) => rows / 2,
                    _ => rows,
                };
                assert!(least <= most, "{what}: {least} ranges at least");
            }
        }
        callers.dedup();
        assert_eq!(callers.len(), 1, "{n} threads: {callers:?}");
    }
}

/// A frame as large as the bench scene Paris's (50,620 instances at 1280
/// by 800) rasterized and rendered on 8 threads at every tile size: 6
/// slices on the calling thread and at most a range a tile row, within
/// design/021's budget together with the harness's own slices of a frame,
/// of which `TRACE.md` has 14 paths.
///
/// Fails for any slice an instance, a tile or a group of either.
#[test]
fn a_frame_of_the_size_of_paris_is_within_the_budget() {
    const PARIS: SurfaceSize = SurfaceSize::new(1280, 800);
    const INSTANCES: usize = 50_620;
    const HARNESS: usize = 14;
    let rec = Recorder::new();
    let mut r = SimdRenderer::with_threads(8);
    for (tile, rows) in [
        (TileSize::T16, 50),
        (TileSize::T8, 100),
        (TileSize::T4, 200),
    ] {
        let (_, got) = rec.of(|| {
            let ids = r.rasterize_all(&squares(1000)).unwrap();
            draw(&mut r, &frame(&ids, INSTANCES, PARIS), tile)
        });
        assert_eq!(got.caller.len(), 6, "{:?}", got.paths());
        let ranges = assert_ranges(&got, 8, rows, "Paris's size");
        let slices = got.caller.len() + ranges;
        assert!(slices <= 6 + rows, "{slices} slices, {rows} rows");
        assert!(slices + HARNESS <= BUDGET, "{slices} slices");
    }
}

/// A renderer whose workers started before the session, as one made before
/// a traced run would have: its ranges are still on threads that are not
/// the caller, each after its thread's `register`, and hold every row.
///
/// Fails for a track chosen by the thread's name at its start alone, or
/// ranges recorded only for named workers.
#[test]
fn workers_older_than_the_session_record_too() {
    let _lock = test_lock();
    let mut r = SimdRenderer::with_threads(3);
    let ids = r.rasterize_all(&squares(N)).unwrap();
    let f = frame(&ids, N, SIZE);
    draw(&mut r, &f, TileSize::T4);
    let session = Session::start(1 << 10).unwrap();
    Session::name_thread(CALLER);
    session.record(true);
    draw(&mut r, &f, TileSize::T4);
    session.record(false);
    let mut held = Vec::new();
    for t in session.drain().tracks {
        if t.name == CALLER {
            assert!(t.slices.iter().all(|s| s.name != RANGE.0));
            continue;
        }
        // A worker that started late has its name.
        let mut slices = t.slices;
        if t.name != WORKER {
            assert_eq!(slices.remove(0).name, "register", "{}", t.name);
        }
        for s in placed(slices, true) {
            held.extend(s.value("first")..s.value("first") + s.value("items"));
        }
    }
    held.sort_unstable();
    assert_eq!(held, (0..50).collect::<Vec<_>>());
}

/// Without a session, and in one that does not record, every kind of call
/// records nothing on any track. Passes before the sites exist.
///
/// Fails for a slice made without asking whether to record.
#[test]
fn nothing_is_recorded_unless_recording() {
    let rec = Recorder::new();
    for n in [1, 2, 3] {
        let mut r = SimdRenderer::with_threads(n);
        let mut fills = squares(N);
        fills.push(large());
        let ids = r.rasterize_all(&fills).unwrap();
        let id = r.upload_flat(&flat()).unwrap();
        r.rasterize_placed_all(&[(id, IDENTITY)]).unwrap();
        draw(&mut r, &frame(&ids, N, SIZE), TileSize::T4);
        let d = rec.session.drain();
        assert!(d.tracks.is_empty(), "{n} threads: {:?}", d.tracks);
        assert_eq!(d.dropped, 0);
    }
}

/// Two generated sequences, one with group clips, at every tile size: the
/// frames at 1, 2 and 3 threads equal `cpu`'s, without a session, in one
/// that does not record and in one that does. Passes before the sites
/// exist.
///
/// Fails for a tile row skipped or drawn twice by the ranges' handling, at
/// some thread count or only while recording.
#[test]
fn recording_changes_no_pixel_at_any_thread_count() {
    let lock = test_lock();
    for case in generated_cases().iter().take(2) {
        for tile in TileSize::ALL {
            let play = |what: &str, r: &mut dyn Renderer| {
                let sequence = &case.sequence;
                play_ok(what, sequence, r, Reuse::Retain, DamageMode::Minimal, tile)
            };
            let want = play(&case.name, &mut CpuRenderer::new());
            for n in [1, 2, 3] {
                for on in [None, Some(false), Some(true)] {
                    let session = on.map(|on| {
                        let session = Session::start(1 << 12).unwrap();
                        session.record(on);
                        session
                    });
                    let what = format!(
                        "{}, T{}, {n} threads, recording {on:?}",
                        case.name,
                        tile.pixels()
                    );
                    let got = play(&what, &mut SimdRenderer::with_threads(n));
                    drop(session);
                    assert_frames_equal(&what, &got, &want);
                }
            }
        }
    }
    drop(lock);
}
