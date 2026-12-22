// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The renderer's CPU-side trace slices (design/021, section 5 and row t2
//! of "Steps"; D-110; the rulings of `spinext/steps/tr2-t.md`). The list
//! below ([`FLUSH`], [`BATCHES`], [`RENDER`], [`rows`]) is what the
//! renderer records and with which arguments; `spinext/TRACE.md`'s rows
//! of the crate `metal` are held to it.
//!
//! The slices, each made once a call, a flush, a chain or a pass:
//!
//! - `rasterize_all`, `rasterize_placed_all`, `rasterize_checked_all`:
//!   the call.
//! - `flush`: a flush of the queues that finds something to do, early or
//!   not. `fills`, `chains` and `items` are its own `FlushLog`'s
//!   (`items` 0 for flat chains, which that log does not count); `early`
//!   is 1 for an early flush, else 0. Over the flushes of a group the
//!   four sum to `FlushLog`'s.
//! - `flush/settle`: the pool settled before a due compaction.
//! - `flush/plan`: both queues cut into chains.
//! - `flush/write_tables`: the tables of the prepared and of the flat
//!   chains written; `bytes`, their sum.
//! - `flush/encode`, a `chain` a chain with its `fills`; `flush/submit`:
//!   the commit of the flush's own command buffer, `value` its value;
//!   none when the flush joins a render's, nor for a chunked fill's.
//! - `flush/clear`: the queues cleared.
//! - `validate`, `frame_tables`, `place_items` (the place items and their
//!   candidates, of every band), `encode` (`passes`) with a `pass` a
//!   pass, `submit` (`value`, the render's): a render's.
//!
//! The GPU cases run in children as `gpu.rs` describes, only with
//! `SPINEXT_REQUIRE_METAL=1`. A case records on its own thread, holds the
//! recorder's test lock while a session lives and reads that thread's
//! track alone. What needs the sites is ignored `t2` until they are built.

mod harness;

use std::collections::BTreeSet;
use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A few renders of a small surface under shader validation.
const TIMEOUT: Duration = Duration::from_secs(120);

/// A path and its arguments' names in order.
type Site = (&'static str, &'static [&'static str]);

/// A flush's slices, under its caller.
const FLUSH: [Site; 8] = [
    ("flush", &["fills", "chains", "early", "items"]),
    ("flush/settle", &[]),
    ("flush/plan", &[]),
    ("flush/write_tables", &["bytes"]),
    ("flush/encode", &[]),
    ("flush/encode/chain", &["fills"]),
    ("flush/submit", &["value"]),
    ("flush/clear", &[]),
];

/// The batch calls, each with [`FLUSH`] under it.
const BATCHES: [&str; 3] = [
    "rasterize_all",
    "rasterize_placed_all",
    "rasterize_checked_all",
];

/// A render's slices beside its [`FLUSH`], under its caller.
const RENDER: [Site; 6] = [
    ("validate", &[]),
    ("frame_tables", &[]),
    ("place_items", &[]),
    ("encode", &["passes"]),
    ("encode/pass", &[]),
    ("submit", &["value"]),
];

/// The renderer's rows of `TRACE.md`: the batch calls under the layer's
/// commit, a render under the harness's `render_call`, and both directly
/// under `frame`, where the blocks without those slices have them
/// (`render:glyph`, `churn:glyph`, a flush apart; `rasterize_checked_all`
/// is the layer's alone).
fn rows() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut add = |parent: &str, sites: &[Site]| {
        for (path, args) in sites {
            out.push((format!("{parent}/{path}"), args.join(" ")));
        }
    };
    let layer = "frame/build/full/commit/layer_commit";
    for (parent, batches) in [(layer, &BATCHES[..]), ("frame", &BATCHES[..2])] {
        for batch in batches {
            add(parent, &[(batch, &[])]);
            add(&format!("{parent}/{batch}"), &FLUSH);
        }
    }
    for parent in ["frame/render_call", "frame"] {
        add(parent, &FLUSH);
        add(parent, &RENDER);
    }
    out.sort();
    out
}

/// `TRACE.md`'s rows of the crate `metal`: all on the track `measure`,
/// each once, paths and arguments those of [`rows`].
#[test]
#[ignore = "t2"]
fn trace_md_lists_the_renderers_rows() {
    let md = concat!(env!("CARGO_MANIFEST_DIR"), "/../../TRACE.md");
    let text = std::fs::read_to_string(md).unwrap();
    let mut got = Vec::new();
    for line in text.lines().filter(|l| l.starts_with("| `metal` |")) {
        let cells: Vec<String> = line
            .trim_matches('|')
            .split('|')
            .map(|c| c.replace(['`', ','], "").trim().to_string())
            .collect();
        let [_, track, path, args] = &cells[..] else {
            panic!("not four cells: {line}");
        };
        assert_eq!(track, "measure", "{path}");
        let args = if args == "-" { "" } else { args };
        got.push((path.clone(), args.to_string()));
    }
    got.sort();
    assert_eq!(got, rows());
}

/// The list itself: no path twice, no name twice along a path, at most
/// the recorder's four arguments, `submit` and `chain` leaves.
#[test]
fn the_list_is_well_formed() {
    let rows = rows();
    let paths: BTreeSet<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(paths.len(), rows.len(), "a path twice");
    for (path, args) in &rows {
        let names: Vec<&str> = path.split('/').collect();
        let distinct: BTreeSet<&&str> = names.iter().collect();
        assert_eq!(distinct.len(), names.len(), "a name twice in {path}");
        assert!(args.split_whitespace().count() <= spinext_trace::MAX_ARGS);
        let (parent, _) = path.rsplit_once('/').unwrap();
        assert!(!parent.ends_with("submit") && !parent.ends_with("chain"));
    }
}

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// Recording changes nothing: the same calls without a session, with one
/// that does not record and with one that does give equal pixels, values,
/// `FlushLog`s, `FrameLog`s and `KeyLog`s.
#[test]
fn recording_changes_nothing() {
    run_in_child("trace_sites/unchanged", TIMEOUT);
}

/// Without a session, and with one that does not record, nothing is
/// recorded, on any track.
#[test]
fn nothing_is_recorded_unless_recording() {
    run_in_child("trace_sites/off", TIMEOUT);
}

/// The slices of each kind of call, in order, with their arguments'
/// names, are the list's, each inside its parent.
#[test]
#[ignore = "t2"]
fn the_slices_of_each_call() {
    run_in_child("trace_sites/paths", TIMEOUT);
}

/// The arguments' values are the logs', the probe's and the token's.
#[test]
#[ignore = "t2"]
fn the_arguments_are_the_logs() {
    run_in_child("trace_sites/arguments", TIMEOUT);
}

/// N and 4N fills in one chain, drawn by N and 4N instances: the same
/// slices.
#[test]
#[ignore = "t2"]
fn slices_do_not_follow_fills_or_instances() {
    run_in_child("trace_sites/counts", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::flat::{CheckedFlat, CheckedPlaced};
    use spinext_core::flat_renderer::{FlatId, FlatRenderer};
    use spinext_core::{
        Color, FillRule, FlatPath, Frame, Instance, Placed, PreparedFill, RasterId, Rect, Renderer,
        Segment, SurfaceSize, Target, TileSize, TimelineValue,
    };
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{FlushLog, FrameLog, Hooks, KeyLog};
    use spinext_trace::{Drained, Session, Slice, Value, test_lock};

    use super::harness::{NO_DEVICE, PASSED};
    use super::{BATCHES, FLUSH, RENDER};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        match case {
            "trace_sites/unchanged" => unchanged(),
            "trace_sites/off" => off(),
            "trace_sites/paths" => paths(),
            "trace_sites/arguments" => arguments(),
            "trace_sites/counts" => counts(),
            _ => panic!("unknown GPU case {case}"),
        }
        println!("{PASSED}: {case}");
    }

    const SIZE: SurfaceSize = SurfaceSize::new(64, 64);
    const TILE: TileSize = TileSize::T16;
    /// A square's side in pixels; its piece bound is twice that, its two
    /// upright edges' rows.
    const SIDE: i32 = 8;
    /// The forced piece capacity: four squares a chain.
    const CAPACITY: u32 = 4 * 2 * SIDE as u32;
    const TRACK: &str = "the case's thread";

    // --------------------------------------------------------- scenes

    /// The square of `side` pixels whose corner is at the `k`-th of the
    /// surface's 64 places, eight a row.
    fn square(k: usize, side: i32) -> PreparedFill {
        let (x, y) = (32 * 8 * (k as i32 % 8), 32 * 8 * (k as i32 / 8 % 8));
        let s = 32 * side;
        let p = [(x, y), (x + s, y), (x + s, y + s), (x, y + s)];
        PreparedFill {
            segments: (0..4)
                .map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % 4]);
                    Segment::new(a.0, a.1, b.0, b.1)
                })
                .collect(),
            rule: FillRule::NonZero,
        }
    }

    fn squares(n: usize) -> Vec<PreparedFill> {
        (0..n).map(|k| square(k, SIDE)).collect()
    }

    /// The square of [`SIDE`] pixels at the origin as a flat path, and its
    /// placement on place `k`.
    fn flat() -> FlatPath {
        let s = 32 * SIDE;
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

    /// The identity, moved to place `k`: 2^39 in `a` is 1.
    fn at(k: usize) -> Placed {
        const ONE: i64 = 1 << 39;
        let (x, y) = (32 * 8 * (k as i64 % 8), 32 * 8 * (k as i64 / 8 % 8));
        Placed {
            a: [ONE, 0, 0, ONE],
            c: [x * ONE, y * ONE],
        }
    }

    fn placed(id: FlatId, n: usize) -> Vec<(FlatId, Placed)> {
        (0..n).map(|k| (id, at(k))).collect()
    }

    fn checked(id: FlatId, n: usize) -> Vec<(FlatId, CheckedPlaced)> {
        let flat = CheckedFlat::new(flat()).unwrap();
        (0..n)
            .map(|k| (id, CheckedPlaced::new(flat.figures(), at(k)).unwrap()))
            .collect()
    }

    /// The whole surface, one opaque instance a raster.
    fn frame(ids: &[RasterId]) -> Frame {
        let mut f = Frame::new(SIZE, Color::WHITE);
        f.instances = ids
            .iter()
            .enumerate()
            .map(|(k, &raster)| Instance {
                raster,
                dx: 0,
                dy: 0,
                color: Color::new(200, (3 * k) as u8, 0, 255),
                opacity: 255,
                clip: Rect::of_surface(SIZE),
                group: 0,
            })
            .collect();
        f.damage = vec![Rect::of_surface(SIZE)];
        f
    }

    /// A renderer at [`CAPACITY`], early flushes as `early`: by capacity
    /// alone, the tail floor off.
    fn renderer(early: bool) -> MetalRenderer {
        let mut r = MetalRenderer::new().expect("a Metal device");
        r.force_piece_capacity(CAPACITY);
        r.set_early(early);
        r.set_tail_floor(u32::MAX);
        r
    }

    fn render(r: &mut MetalRenderer, f: &Frame) -> TimelineValue {
        let token = r.render_in_place(f, TILE, &f.damage).expect("a render");
        token.wait();
        token.value()
    }

    // ------------------------------------------------------ recording

    /// One slice with its path from the track's root.
    #[derive(Debug)]
    struct Site {
        path: String,
        slice: Slice,
    }

    impl Site {
        fn value(&self, arg: &str) -> u64 {
            match self.slice.args.iter().find(|(k, _)| *k == arg) {
                Some((_, Value::U64(v))) => *v,
                v => panic!("{}: {arg} is {v:?}", self.path),
            }
        }
    }

    /// `f`'s result and the slices it records on this thread, in order,
    /// each held to lie wholly inside its parent, with a path and the
    /// arguments' names of the list and the category `metal`.
    fn recorded<T>(f: impl FnOnce() -> T) -> (T, Vec<Site>) {
        let _lock = test_lock();
        let session = Session::start(1 << 10).unwrap();
        Session::name_thread(TRACK);
        session.record(true);
        let out = f();
        session.record(false);
        let d = session.drain();
        assert_eq!(d.dropped, 0);
        let slices = d
            .tracks
            .into_iter()
            .find(|t| t.name == TRACK)
            .map_or(Vec::new(), |t| t.slices);
        let mut sites: Vec<Site> = Vec::new();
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
            assert_eq!(slice.cat, "metal", "{path}");
            let names: Vec<&str> = slice.args.iter().map(|(k, _)| *k).collect();
            assert_eq!(names, listed(&path), "the arguments of {path}");
            sites.push(Site { path, slice });
        }
        (out, sites)
    }

    /// The list's arguments for `path`, whose root is a call's.
    fn listed(path: &str) -> &'static [&'static str] {
        let (call, rest) = path.split_once('/').unwrap_or((path, ""));
        let path = match (BATCHES.contains(&call), rest) {
            (true, "") => return &[],
            (true, rest) => rest,
            (false, _) => path,
        };
        let mut of = FLUSH.iter().chain(&RENDER).filter(|(p, _)| *p == path);
        of.next()
            .unwrap_or_else(|| panic!("{path} is not listed"))
            .1
    }

    fn named(sites: &[Site]) -> Vec<&str> {
        sites.iter().map(|s| s.path.as_str()).collect()
    }

    /// The sites whose last name is `name`.
    fn of<'a>(sites: &'a [Site], name: &str) -> Vec<&'a Site> {
        sites.iter().filter(|s| s.slice.name == name).collect()
    }

    fn sum(sites: &[&Site], arg: &str) -> u64 {
        sites.iter().map(|s| s.value(arg)).sum()
    }

    // ---------------------------------------------------------- cases

    /// What a render leaves to compare.
    #[derive(Debug, PartialEq)]
    struct Seen {
        pixels: Vec<u8>,
        value: TimelineValue,
        flush: FlushLog,
        frame: FrameLog,
        keys: KeyLog,
    }

    /// Every kind of call on one renderer, each frame waited for: an early
    /// and a joined flush of prepared fills; flat fills by both calls; a
    /// render with nothing queued; a compaction; bands; an empty damage; a
    /// flush apart. The flat fills are flushed by their render alone:
    /// `bytes_read_back` counts the overflow words of the staging sets a
    /// call finds complete, which after an early flush is a race.
    fn scenario() -> Vec<Seen> {
        let mut r = renderer(true);
        let mut seen = Vec::new();
        let mut draw = |r: &mut MetalRenderer, f: &Frame| {
            let token = r.render_in_place(f, TILE, &f.damage).expect("a render");
            seen.push(Seen {
                pixels: token.pixels(),
                value: token.value(),
                flush: r.flush_log(),
                frame: r.frame_log(),
                keys: r.key_log(),
            });
        };
        let ids = r.rasterize_all(&squares(6)).unwrap();
        draw(&mut r, &frame(&ids));
        assert_eq!(r.flush_log().early, 1, "{:?}", r.flush_log());
        r.set_early(false);
        let flat_id = r.upload_flat(&flat()).unwrap();
        let mut more = r.rasterize_placed_all(&placed(flat_id, 3)).unwrap();
        more.extend(r.rasterize_checked_all(&checked(flat_id, 3)).unwrap());
        draw(&mut r, &frame(&more));
        assert!(r.flush_log().flat_chains >= 2, "{:?}", r.flush_log());
        r.set_early(true);
        draw(&mut r, &frame(&ids));
        for id in ids {
            r.release(id).unwrap();
        }
        for id in more.drain(1..) {
            r.release(id).unwrap();
        }
        let before = r.pool_log().compactions;
        draw(&mut r, &frame(&more));
        assert_eq!(r.pool_log().compactions, before + 1);
        r.force_key_capacity(4);
        let ids = r.rasterize_all(&squares(8)).unwrap();
        draw(&mut r, &frame(&ids));
        assert!(r.key_log().passes.len() > 1, "{:?}", r.key_log());
        r.rasterize_all(&squares(2)).unwrap();
        let mut still = frame(&ids);
        still.damage.clear();
        draw(&mut r, &still);
        let ids = r.rasterize_all(&squares(3)).unwrap();
        r.flush_no_wait();
        draw(&mut r, &frame(&ids));
        assert!(seen[0].pixels.chunks(4).any(|p| p == [200, 0, 0, 255]));
        seen
    }

    fn unchanged() {
        let lock = test_lock();
        let plain = scenario();
        for on in [false, true] {
            let session = Session::start(1 << 12).unwrap();
            session.record(on);
            let got = scenario();
            session.record(false);
            assert_eq!(got.len(), plain.len());
            for (k, (got, want)) in got.iter().zip(&plain).enumerate() {
                assert!(
                    got.pixels == want.pixels,
                    "frame {k}, recording {on}: pixels"
                );
                assert_eq!(got.value, want.value, "frame {k}, recording {on}");
                assert_eq!(got.flush, want.flush, "frame {k}, recording {on}");
                assert_eq!(got.frame, want.frame, "frame {k}, recording {on}");
                assert_eq!(got.keys, want.keys, "frame {k}, recording {on}");
            }
        }
        drop(lock);
    }

    fn off() {
        let _lock = test_lock();
        scenario();
        let session = Session::start(1 << 12).unwrap();
        assert_eq!(session.drain(), Drained::default(), "before the session");
        scenario();
        assert_eq!(session.drain(), Drained::default(), "not recording");
    }

    /// `paths`, each under `under`.
    fn under(under: &str, paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| format!("{under}/{p}")).collect()
    }

    /// The paths of a flush of `chains` chains: settling before a due
    /// compaction, in a command buffer of its own or not.
    fn flush_paths(settle: bool, chains: usize, own: bool) -> Vec<String> {
        let mut v = vec!["flush"];
        v.extend(settle.then_some("flush/settle"));
        v.extend(["flush/plan", "flush/write_tables", "flush/encode"]);
        v.extend(vec!["flush/encode/chain"; chains]);
        v.extend(own.then_some("flush/submit"));
        v.push("flush/clear");
        v.into_iter().map(String::from).collect()
    }

    /// The paths of a render with the flush `flush` (none: empty) and
    /// `passes` passes.
    fn render_paths(flush: Vec<String>, passes: usize) -> Vec<String> {
        let mut v = vec!["validate".to_string()];
        v.extend(flush);
        v.extend(["frame_tables", "place_items", "encode"].map(String::from));
        v.extend(vec!["encode/pass".to_string(); passes]);
        v.push("submit".into());
        v
    }

    /// A batch call that made one early flush of one chain.
    fn batch_paths(call: &str, settle: bool) -> Vec<String> {
        let flush = flush_paths(settle, 1, true);
        let flush: Vec<&str> = flush.iter().map(String::as_str).collect();
        let mut v = vec![call.to_string()];
        v.extend(under(call, &flush));
        v
    }

    fn paths() {
        // Prepared fills: six, four a chain, the fifth making the early
        // flush of the first four.
        let mut r = renderer(true);
        let (ids, got) = recorded(|| r.rasterize_all(&squares(6)).unwrap());
        assert_eq!(named(&got), batch_paths("rasterize_all", false));
        let (_, got) = recorded(|| render(&mut r, &frame(&ids)));
        assert_eq!(named(&got), render_paths(flush_paths(false, 1, false), 1));

        // Nothing queued: no flush; an empty batch: the call alone.
        let (_, got) = recorded(|| render(&mut r, &frame(&ids)));
        assert_eq!(named(&got), render_paths(Vec::new(), 1), "nothing queued");
        let (_, got) = recorded(|| r.rasterize_all(&[]).unwrap());
        assert_eq!(named(&got), ["rasterize_all"]);

        // `render()`, which copies the pixels, records the same.
        let mut target = Target::new(SIZE);
        let (_, got) = recorded(|| r.render(&frame(&ids), TILE, &mut target).unwrap());
        assert_eq!(named(&got), render_paths(Vec::new(), 1), "render()");

        // A compaction due: settled by the next flush, a render's with
        // nothing queued, and then an early one.
        for id in &ids[1..] {
            r.release(*id).unwrap();
        }
        let before = r.pool_log().compactions;
        let (_, got) = recorded(|| render(&mut r, &frame(&ids[..1])));
        assert_eq!(named(&got), render_paths(flush_paths(true, 0, false), 1));
        let new = r.rasterize_all(&squares(4)).unwrap();
        render(&mut r, &frame(&new));
        for id in new.iter().chain(&ids[..1]) {
            r.release(*id).unwrap();
        }
        let (new, got) = recorded(|| r.rasterize_all(&squares(5)).unwrap());
        assert_eq!(named(&got), batch_paths("rasterize_all", true));
        assert_eq!(r.pool_log().compactions, before + 2);
        render(&mut r, &frame(&new));

        // A flat fill by each call, flushed at the call's end.
        let flat_id = r.upload_flat(&flat()).unwrap();
        r.set_tail_floor(1);
        let (_, got) = recorded(|| r.rasterize_placed_all(&placed(flat_id, 1)).unwrap());
        assert_eq!(named(&got), batch_paths("rasterize_placed_all", false));
        let (_, got) = recorded(|| r.rasterize_checked_all(&checked(flat_id, 1)).unwrap());
        assert_eq!(named(&got), batch_paths("rasterize_checked_all", false));

        // Two prepared chains and two flat ones in one flush.
        let mut r = renderer(false);
        let mut ids = r.rasterize_all(&squares(6)).unwrap();
        let flat_id = r.upload_flat(&flat()).unwrap();
        ids.extend(r.rasterize_placed_all(&placed(flat_id, 6)).unwrap());
        let (_, got) = recorded(|| render(&mut r, &frame(&ids)));
        let chains = r.flush_log().chains as usize;
        assert!(chains >= 4 && r.flush_log().flat_chains >= 2);
        assert_eq!(
            named(&got),
            render_paths(flush_paths(false, chains, false), 1)
        );

        // Flushes of their own, waited for or not; an empty one is none.
        for wait in [true, false] {
            r.rasterize_all(&squares(1)).unwrap();
            let (_, got) = recorded(|| if wait { r.flush() } else { r.flush_no_wait() });
            assert_eq!(named(&got), flush_paths(false, 1, true), "waited {wait}");
        }
        let (_, got) = recorded(|| r.flush());
        assert_eq!(named(&got), Vec::<&str>::new(), "an empty flush");

        // A fill over the capacity: neither a chain nor a `submit`.
        r.rasterize_all(&[square(0, 5 * SIDE)]).unwrap();
        let (_, got) = recorded(|| r.flush());
        assert_eq!(r.flush_log().chunked_fills, 1);
        assert_eq!(named(&got), flush_paths(false, 0, false), "a chunked fill");

        // No damaged tile: the joined flush committed alone.
        r.rasterize_all(&squares(1)).unwrap();
        let mut still = frame(&ids);
        still.damage.clear();
        let (_, got) = recorded(|| render(&mut r, &still));
        let mut want = vec!["validate".to_string()];
        want.extend(flush_paths(false, 1, false));
        want.push("submit".into());
        assert_eq!(named(&got), want, "no damaged tile");

        // Bands: a `pass` each, `place_items` once.
        r.force_key_capacity(4);
        let ids = r.rasterize_all(&squares(8)).unwrap();
        r.flush();
        let (_, got) = recorded(|| render(&mut r, &frame(&ids)));
        let passes = r.key_log().passes.len();
        assert!(passes > 1);
        assert_eq!(named(&got), render_paths(Vec::new(), passes), "bands");
        assert_eq!(of(&got, "encode")[0].value("passes"), passes as u64);
    }

    /// The flushes of `sites` against `log`, the log of their group.
    fn as_logged(sites: &[Site], log: &FlushLog) {
        let flushes = of(sites, "flush");
        for (arg, want) in [
            ("fills", log.fills),
            ("chains", log.chains),
            ("early", log.early),
            ("items", log.items),
        ] {
            assert_eq!(sum(&flushes, arg), u64::from(want), "{arg}: {log:?}");
        }
        let chains = of(sites, "chain");
        assert_eq!(chains.len(), log.chains as usize);
        assert_eq!(sum(&chains, "fills"), u64::from(log.fills));
        // Each flush's own.
        for f in flushes {
            let end = f.slice.start_ns + f.slice.dur_ns;
            let own: Vec<&Site> = chains
                .iter()
                .copied()
                .filter(|c| (f.slice.start_ns..end).contains(&c.slice.start_ns))
                .collect();
            assert_eq!(own.len() as u64, f.value("chains"));
            assert_eq!(sum(&own, "fills"), f.value("fills"));
            assert!(f.value("early") <= 1);
        }
    }

    fn arguments() {
        // A group of two early flushes and a render's, under a probe.
        let mut r = renderer(true);
        r.set_probe(false).expect("a probe");
        let ((ids, value), got) = recorded(|| {
            let ids = r.rasterize_all(&squares(10)).unwrap();
            let value = render(&mut r, &frame(&ids));
            (ids, value)
        });
        let log = r.flush_log();
        assert_eq!((log.fills, log.chains, log.early), (10, 3, 2));
        assert!(log.items > 0);
        as_logged(&got, &log);
        let early: Vec<u64> = of(&got, "flush").iter().map(|f| f.value("early")).collect();
        assert_eq!(early, [1, 1, 0]);
        let mut want: Vec<u64> = r
            .take_flush_times()
            .iter()
            .map(|t| {
                assert!(t.early);
                t.value.get()
            })
            .collect();
        assert_eq!(want.len(), 2);
        want.push(value.get());
        let submits: Vec<u64> = of(&got, "submit")
            .iter()
            .map(|s| s.value("value"))
            .collect();
        assert_eq!(submits, want, "the values of the command buffers");
        assert_eq!(of(&got, "encode").last().unwrap().value("passes"), 1);

        // A flush apart, after them.
        r.rasterize_all(&squares(3)).unwrap();
        let (_, got) = recorded(|| r.flush());
        as_logged(&got, &r.flush_log());
        let times = r.take_flush_times();
        assert_eq!((times.len(), times[0].early), (1, false));
        assert_eq!(of(&got, "submit")[0].value("value"), times[0].value.get());

        // A render without a damaged tile commits the flush it holds.
        r.rasterize_all(&squares(3)).unwrap();
        let mut still = frame(&ids);
        still.damage.clear();
        let (value, got) = recorded(|| render(&mut r, &still));
        assert_eq!(of(&got, "submit")[0].value("value"), value.get());

        // The tables' bytes: what a render that flushes uploads more than
        // the same render without a flush; prepared fills, flat ones, both.
        let mut r = renderer(false);
        let flat_id = r.upload_flat(&flat()).unwrap();
        for (prepared, flats) in [(6, 0), (0, 6), (3, 3)] {
            let queue = |r: &mut MetalRenderer| {
                let mut ids = r.rasterize_all(&squares(prepared)).unwrap();
                ids.extend(r.rasterize_placed_all(&placed(flat_id, flats)).unwrap());
                ids
            };
            // Both frame slots' and the target's buffers made.
            let ids = queue(&mut r);
            for _ in 0..3 {
                render(&mut r, &frame(&ids));
            }
            let alone = r.frame_log().bytes_uploaded;
            let ids = queue(&mut r);
            let (_, got) = recorded(|| render(&mut r, &frame(&ids)));
            as_logged(&got, &r.flush_log());
            let bytes = of(&got, "write_tables")[0].value("bytes");
            assert!(bytes > 0, "{prepared} prepared, {flats} flat");
            assert_eq!(
                bytes,
                r.frame_log().bytes_uploaded - alone,
                "{prepared} prepared, {flats} flat"
            );
            if prepared == 0 {
                assert_eq!(r.flush_log().items, 0, "flat chains' items");
            }
        }
    }

    fn counts() {
        const N: usize = 8;
        let slices = |n: usize, flats: bool| {
            let mut r = MetalRenderer::new().expect("a Metal device");
            let flat_id = r.upload_flat(&flat()).unwrap();
            let (_, got) = recorded(|| {
                let ids = if flats {
                    r.rasterize_checked_all(&checked(flat_id, n)).unwrap()
                } else {
                    r.rasterize_all(&squares(n)).unwrap()
                };
                render(&mut r, &frame(&ids))
            });
            let log = r.flush_log();
            assert_eq!((log.fills as usize, log.chains), (n, 1));
            assert_eq!(sum(&of(&got, "chain"), "fills"), n as u64);
            got.into_iter().map(|s| s.path).collect::<Vec<_>>()
        };
        for flats in [false, true] {
            let few = slices(N, flats);
            assert_eq!(few, slices(4 * N, flats), "flat {flats}");
            assert_eq!(of_name(&few, "chain"), 1);
        }
    }

    fn of_name(paths: &[String], name: &str) -> usize {
        paths
            .iter()
            .filter(|p| p.rsplit('/').next() == Some(name))
            .count()
    }
}
