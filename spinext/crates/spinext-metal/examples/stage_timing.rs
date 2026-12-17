// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Per-stage GPU time of `metal` (design/007's goals and composite's
//! profile; design/008's goal 3, the Glyph batch's emit), reported in
//! `spinext/reports/s4-metal-performance.md`, "Per-stage GPU time": a
//! diagnostic program, separate from the renderer's normal path.
//!
//! ```text
//! cargo run --release -p spinext-metal --example stage_timing -- OUT_DIR [--runs N]
//! ```
//!
//! Writes `OUT_DIR/stages.tsv`. Every block is warmed up back to back
//! (at least 30 runs and 0.5 s, until the median of the last 8 runs is
//! within 3% of the 8 before, at most 2 s), then timed `--runs` times
//! (31 by default) back to back; rows give the median (a true median at
//! the default odd count; with an even count, the upper of the two
//! middle values), minimum and maximum. The measuring thread runs at
//! `QOS_CLASS_USER_INTERACTIVE`.
//!
//! - `flush` rows: a batch's rasterize chain (Glyph's and Glyph
//!   rounded's fills, and a batch of three worst-case segments: a
//!   full-height vertical edge, a full-surface diagonal, a full-width
//!   near-horizontal line, each a fill closed by its reverse) by
//!   `MetalRenderer::time_batch_stages`: the flush's dispatches, each
//!   stage (init, count, scan, emit, sort, reduce) committed in a command
//!   buffer of its own and waited for; GPU time is each command buffer's
//!   `GPUEndTime - GPUStartTime`. Before and after timing, its emitted
//!   and sorted pieces and its pool equal `run_batch`'s for the same
//!   fills. `compaction`: `time_compaction` after every raster of the
//!   scene was rasterized and released, as in a full redraw.
//! - `render` rows: the render command buffer of a full redraw (rasters
//!   released, `rasterize_all`, a whole-surface render) and of a retained
//!   whole-surface render, with the renderer's stage-sampling probe:
//!   timestamp counters sampled at the boundaries of one-thread marker
//!   passes before place and after place, sort, segment and composite
//!   (stage-boundary sampling, 1 tick = 1 ns, checked by `tick_ratio`).
//!   `gpu_cb` is the sampled command buffer's GPU time; `gpu_cb_plain`
//!   the same frame's on a renderer without markers. For the full
//!   redraw, the command buffer holds the flush's chain before place.
//!   Pixels equal `cpu`'s.
//! - `composite` rows: the tiles of the retained whole-surface frame by
//!   class of their key range after the opaque skip (from the staged
//!   model: `place_solid`, `sort_packed`, `segment_solid`): no key, one
//!   solid key only, 1 to 4 keys, more; their counts and keys; and
//!   composite's sampled time in a retained render whose damage is that
//!   class's tiles alone (one rectangle per tile); also with one tile
//!   damaged, and with two tiles at opposite corners (a box of the whole
//!   surface). Pixels equal `cpu`'s for the same damage.

#[cfg(target_os = "macos")]
fn main() {
    imp::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("stage_timing: needs macOS and a Metal device");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod imp {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{Duration, Instant};
    use std::{env, fs};

    use spinext_core::{
        FillRule, PreparedFill, RasterId, Rect, Renderer, Segment, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::model::batch::FillSegments;
    use spinext_metal::model::packed::{frame_key, sort_packed};
    use spinext_metal::model::place::{Damage, frame_tables, place_items};
    use spinext_metal::model::pool::{PoolBuffers, RasterPool};
    use spinext_metal::model::rasterize::{rasterize, rule_word, segments_of};
    use spinext_metal::model::solid::{is_marked, place_solid, segment_solid};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, MARKS};
    use spinext_testkit::multiapp::{Config, Granularity, MultiApp, WINDOW_RADIUS};
    use spinext_testkit::scene::{FillId, SceneDesc};

    const TILE: TileSize = TileSize::T16;
    const WARM_MIN: usize = 30;
    const WARM_MIN_TIME: Duration = Duration::from_millis(500);
    const WARM_MAX: Duration = Duration::from_secs(2);
    const WARM_WINDOW: usize = 8;
    const WARM_TOLERANCE: f64 = 0.03;
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;

    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
        fn getrusage(who: i32, usage: *mut [i64; 18]) -> i32;
        fn clock_gettime(clock: u32, tp: *mut [i64; 2]) -> i32;
    }

    /// The process's (minor page faults, voluntary context switches,
    /// involuntary context switches) so far (`getrusage(RUSAGE_SELF)`).
    fn usage() -> [f64; 3] {
        let mut u = [0i64; 18];
        // SAFETY: `u` is as large as macOS's `struct rusage` (two
        // timevals and fourteen longs) and writable.
        let rc = unsafe { getrusage(0, &mut u) };
        assert_eq!(rc, 0, "getrusage");
        [u[8] as f64, u[16] as f64, u[17] as f64]
    }

    /// The calling thread's CPU time in microseconds.
    fn thread_cpu_us() -> f64 {
        let mut t = [0i64; 2];
        // SAFETY: a writable timespec; 16 is CLOCK_THREAD_CPUTIME_ID.
        let rc = unsafe { clock_gettime(16, &mut t) };
        assert_eq!(rc, 0, "clock_gettime");
        t[0] as f64 * 1e6 + t[1] as f64 / 1e3
    }

    /// Runs `f` once and returns its wall and thread CPU time and its
    /// page faults and context switches, prefixed by `name`.
    fn span(name: &'static str, f: impl FnOnce()) -> Measures {
        let (u0, c0, t0) = (usage(), thread_cpu_us(), Instant::now());
        f();
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let (c1, u1) = (thread_cpu_us(), usage());
        let label = |m: &str| -> &'static str { format!("{name}_{m}").leak() };
        vec![
            (label("wall"), wall),
            (label("cpu"), c1 - c0),
            (label("minflt"), u1[0] - u0[0]),
            (label("vcsw"), u1[1] - u0[1]),
            (label("ivcsw"), u1[2] - u0[2]),
        ]
    }

    type Measures = Vec<(&'static str, f64)>;

    /// The median of `v`; with an even count, the upper of the two
    /// middle values (the upper median).
    fn median(v: &[f64]) -> f64 {
        let mut v = v.to_vec();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    }

    /// Warms `f` up back to back, then runs it `runs` times; per measure
    /// (in the order `f` gives them), the median, minimum and maximum.
    fn timed(runs: usize, mut f: impl FnMut() -> Measures) -> Vec<(&'static str, [f64; 3])> {
        let start = Instant::now();
        let mut first: Vec<f64> = Vec::new();
        loop {
            let m = f();
            first.push(m.iter().map(|(_, v)| v).sum());
            let n = first.len();
            if n >= WARM_MIN && start.elapsed() >= WARM_MIN_TIME {
                let last = median(&first[n - WARM_WINDOW..]);
                let before = median(&first[n - 2 * WARM_WINDOW..n - WARM_WINDOW]);
                if (last - before).abs() <= WARM_TOLERANCE * before {
                    break;
                }
            }
            if start.elapsed() >= WARM_MAX {
                break;
            }
        }
        let mut samples: Vec<(&'static str, Vec<f64>)> = Vec::new();
        for _ in 0..runs {
            for (name, v) in f() {
                match samples.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, list)) => list.push(v),
                    None => samples.push((name, vec![v])),
                }
            }
        }
        samples
            .into_iter()
            .map(|(name, mut v)| {
                v.sort_by(f64::total_cmp);
                (name, [v[v.len() / 2], v[0], v[v.len() - 1]])
            })
            .collect()
    }

    fn multiapp(name: &str) -> SceneDesc {
        let (g, rounded) = match name.strip_suffix("-rounded") {
            Some(g) => (g, true),
            None => (name, false),
        };
        let granularity = match g {
            "glyph" => Granularity::Glyph,
            "line" => Granularity::Line,
            "paragraph" => Granularity::Paragraph,
            other => panic!("no scene {other}"),
        };
        let mut app = MultiApp::new(Config {
            granularity,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font file");
        app.set_window_radius(rounded.then_some(WINDOW_RADIUS));
        app.scene().0
    }

    fn with_damage(desc: &SceneDesc, damage: Vec<Rect>) -> SceneDesc {
        let mut d = desc.clone();
        d.frame.damage = damage;
        d
    }

    /// The scene's fills, in its fill order, prepared.
    fn prepared(desc: &SceneDesc) -> (Vec<FillId>, Vec<PreparedFill>) {
        desc.fills
            .iter()
            .map(|(&id, fill)| (id, spinext_core::prepare(fill).expect("prepares")))
            .unzip()
    }

    /// The three worst-case segments, each a fill closed by its reverse.
    fn worst() -> Vec<PreparedFill> {
        let (w, h) = (1280 * 32, 800 * 32);
        let both = |s: Segment| PreparedFill {
            segments: vec![s, Segment::new(s.x1, s.y1, s.x0, s.y0)],
            rule: FillRule::NonZero,
        };
        vec![
            both(Segment::new(20_000, 0, 20_000, h)),
            both(Segment::new(0, 0, w, h)),
            both(Segment::new(0, h / 2 + 5, w, h / 2 + 40)),
        ]
    }

    /// `cpu`'s bytes for `desc`'s frame on a (0, 0, 0, 0) target.
    fn cpu_bytes(desc: &SceneDesc) -> Vec<u8> {
        let (ids, list) = prepared(desc);
        let mut cpu = CpuRenderer::new();
        let rasters: BTreeMap<FillId, RasterId> = ids
            .into_iter()
            .zip(cpu.rasterize_all(&list).expect("rasterizes"))
            .collect();
        let frame = desc.to_frame(&rasters).expect("a frame");
        let mut target = Target::new(frame.size);
        cpu.render(&frame, TILE, &mut target).expect("renders");
        target.into_bytes()
    }

    fn check_equal(what: &str, got: &[u8], cpu: &[u8]) {
        if got != cpu {
            let i = got.iter().zip(cpu).position(|(a, b)| a != b).unwrap_or(0);
            panic!(
                "CHECK FAILED: {what}: metal differs from cpu at pixel {}",
                i / 4
            );
        }
    }

    /// Stage times in microseconds from a sampled pass's markers, at 1
    /// tick per nanosecond, and the span from the first marker's start to
    /// the last one's end.
    fn stage_times(marks: &[[Option<u64>; 2]; MARKS]) -> ([f64; 4], f64) {
        let get = |i: usize, j: usize| marks[i][j].expect("every stage marker sampled");
        let mut st = [0.0; 4];
        for (i, s) in st.iter_mut().enumerate() {
            *s = get(i + 1, 0).saturating_sub(get(i, 1)) as f64 / 1e3;
        }
        (st, get(MARKS - 1, 1).saturating_sub(get(0, 0)) as f64 / 1e3)
    }

    /// The sampled render's measures: its command buffer, each stage, the
    /// markers' span and the tick ratio.
    fn render_measures(r: &mut MetalRenderer) -> Measures {
        let passes = r.take_render_times();
        assert_eq!(passes.len(), 1, "one render pass");
        let p = &passes[0];
        let (st, span) = stage_times(p.marks.as_ref().expect("a stage-sampling probe"));
        let cb = p.gpu_seconds * 1e6;
        vec![
            ("gpu_cb", cb),
            ("place", st[0]),
            ("sort", st[1]),
            ("segment", st[2]),
            ("composite", st[3]),
            ("span", span),
            ("cb_outside_span", cb - span),
            ("tick_ratio", span / cb),
        ]
    }

    /// The scene's rasters on `r` (all fills with one `rasterize_all`).
    fn rasterize_scene(
        r: &mut MetalRenderer,
        ids: &[FillId],
        list: &[PreparedFill],
    ) -> BTreeMap<FillId, RasterId> {
        let rasters = r.rasterize_all(list).expect("rasterizes");
        ids.iter().copied().zip(rasters).collect()
    }

    fn release(r: &mut MetalRenderer, rasters: &mut BTreeMap<FillId, RasterId>) {
        for (_, id) in std::mem::take(rasters) {
            r.release(id).expect("releases");
        }
    }

    struct Out {
        rows: Vec<String>,
        notes: Vec<String>,
    }

    impl Out {
        fn rows(&mut self, part: &str, subject: &str, conditions: &str, m: &[(&str, [f64; 3])]) {
            for (name, [med, min, max]) in m {
                let line = format!(
                    "{part}\t{subject}\t{name}\t{conditions}\t{med:.3}\t{min:.3}\t{max:.3}"
                );
                eprintln!("{line}");
                self.rows.push(line);
            }
        }

        fn note(&mut self, text: String) {
            eprintln!("# {text}");
            self.notes.push(text);
        }
    }

    // ------------------------------------------------------------ flush

    fn flush_part(out: &mut Out, runs: usize) {
        let mut batches: Vec<(&str, Vec<PreparedFill>)> = ["glyph", "glyph-rounded"]
            .into_iter()
            .map(|s| (s, prepared(&multiapp(s)).1))
            .collect();
        batches.push(("worst3", worst()));
        for (name, list) in &batches {
            let queued: Vec<_> = list
                .iter()
                .map(|f| (segments_of(f), rule_word(f.rule)))
                .collect();
            let fills: Vec<FillSegments<'_>> = queued
                .iter()
                .enumerate()
                .map(|(n, (segments, rule))| FillSegments {
                    segments,
                    rule: *rule,
                    header: n as u32,
                })
                .collect();
            let mut r = MetalRenderer::new().expect("a Metal device");
            let mut pool = PoolBuffers::default();
            let (run, items, _) = r.run_batch_items(&fills, &mut pool);
            let mut s = r.batch_stages(&fills);
            let check = |r: &MetalRenderer, s: &_, when: &str| {
                let (pieces, sorted, got) = r.batch_stages_output(s);
                assert!(
                    pieces == run.pieces && sorted == run.sorted && got == pool,
                    "CHECK FAILED: {name}: the staged chain's output differs from run_batch's ({when})"
                );
            };
            s.keep_pieces();
            r.time_batch_stages(&mut s);
            check(&r, &s, "before timing");
            let segments: usize = queued.iter().map(|(s, _)| s.len()).sum();
            out.note(format!(
                "flush {name}: {} fills, {segments} segments, {} items, {} pieces, {} entries; \
                 staged output equals run_batch's",
                fills.len(),
                items.len(),
                run.pieces.len(),
                pool.state.entry_end
            ));
            let m = timed(runs, || {
                let t = r.time_batch_stages(&mut s);
                let v = [t.init, t.count, t.scan, t.emit, t.sort, t.reduce].map(|x| x * 1e6);
                vec![
                    ("init", v[0]),
                    ("count", v[1]),
                    ("scan", v[2]),
                    ("emit", v[3]),
                    ("sort", v[4]),
                    ("reduce", v[5]),
                    ("sum", v.iter().sum()),
                ]
            });
            s.keep_pieces();
            r.time_batch_stages(&mut s);
            check(&r, &s, "after timing");
            out.rows(
                "flush",
                name,
                "b2b warm; each stage its own command buffer",
                &m,
            );
        }

        // Compaction after the scene's rasters were all released.
        let (_, list) = prepared(&multiapp("glyph"));
        let mut r = MetalRenderer::new().expect("a Metal device");
        let m = timed(runs, || {
            let ids = r.rasterize_all(&list).expect("rasterizes");
            r.flush();
            for id in ids {
                r.release(id).expect("releases");
            }
            vec![("compaction", r.time_compaction() * 1e6)]
        });
        out.rows(
            "flush",
            "glyph",
            "b2b warm; after all rasters released; its own command buffer",
            &m,
        );
    }

    // ----------------------------------------------------------- render

    fn render_part(out: &mut Out, runs: usize) {
        for scene in ["glyph", "glyph-rounded"] {
            let desc = multiapp(scene);
            let size = desc.frame.size;
            let whole = with_damage(&desc, vec![Rect::of_surface(size)]);
            let cpu = cpu_bytes(&whole);
            let (ids, list) = prepared(&desc);
            let mut sampled = MetalRenderer::new().expect("a Metal device");
            sampled.set_probe(true).expect("a stage-sampling probe");
            let mut plain = MetalRenderer::new().expect("a Metal device");
            plain.set_probe(false).expect("a probe");
            let mut rs: [BTreeMap<FillId, RasterId>; 2] = [BTreeMap::new(), BTreeMap::new()];
            let mut target = Target::new(size);

            // Full redraw.
            let full = |r: &mut MetalRenderer,
                        rasters: &mut BTreeMap<FillId, RasterId>,
                        target: &mut Target| {
                release(r, rasters);
                r.take_render_times();
                *rasters = rasterize_scene(r, &ids, &list);
                let frame = whole.to_frame(rasters).expect("a frame");
                r.render(&frame, TILE, target).expect("renders");
            };
            {
                let [a, b] = &mut rs;
                full(&mut sampled, a, &mut target);
                check_equal(&format!("{scene} full, sampled"), target.as_bytes(), &cpu);
                full(&mut plain, b, &mut target);
                check_equal(&format!("{scene} full"), target.as_bytes(), &cpu);
            }
            let m = timed(runs, || {
                full(&mut sampled, &mut rs[0], &mut target);
                render_measures(&mut sampled)
            });
            out.rows("render", scene, "full redraw; b2b warm; sampled", &m);
            let m = timed(runs, || {
                full(&mut plain, &mut rs[1], &mut target);
                let p = plain.take_render_times();
                vec![(
                    "gpu_cb_plain",
                    p.iter().map(|p| p.gpu_seconds).sum::<f64>() * 1e6,
                )]
            });
            out.rows("render", scene, "full redraw; b2b warm; no markers", &m);

            // Retained, whole surface.
            let frames = [0, 1].map(|i| whole.to_frame(&rs[i]).expect("a frame"));
            sampled
                .render(&frames[0], TILE, &mut target)
                .expect("renders");
            check_equal(
                &format!("{scene} retained, sampled"),
                target.as_bytes(),
                &cpu,
            );
            plain
                .render(&frames[1], TILE, &mut target)
                .expect("renders");
            check_equal(&format!("{scene} retained"), target.as_bytes(), &cpu);
            sampled.take_render_times();
            plain.take_render_times();
            let m = timed(runs, || {
                sampled
                    .render(&frames[0], TILE, &mut target)
                    .expect("renders");
                render_measures(&mut sampled)
            });
            out.rows(
                "render",
                scene,
                "retained whole surface; b2b warm; sampled",
                &m,
            );
            let m = timed(runs, || {
                plain
                    .render(&frames[1], TILE, &mut target)
                    .expect("renders");
                let p = plain.take_render_times();
                vec![(
                    "gpu_cb_plain",
                    p.iter().map(|p| p.gpu_seconds).sum::<f64>() * 1e6,
                )]
            });
            out.rows(
                "render",
                scene,
                "retained whole surface; b2b warm; no markers",
                &m,
            );
            let keys = sampled.key_log();
            out.note(format!(
                "render {scene}: retained whole-surface frame: {} candidates, passes {:?}; keys marked \
                 solid {}, keys skipped {}",
                keys.candidates,
                keys.passes.iter().map(|p| p.sort_passes).collect::<Vec<_>>(),
                sampled.solid_keys(),
                sampled.keys_skipped()
            ));

            composite_part(out, runs, scene, &desc, &mut sampled, &rs[0], &mut target);
        }
    }

    // -------------------------------------------------------- composite

    /// The tile classes, by the key range a tile has after the opaque skip.
    const CLASSES: [&str; 4] = [
        "no key",
        "solid key only",
        "1 to 4 keys",
        "more than 4 keys",
    ];

    #[allow(clippy::too_many_arguments)]
    fn composite_part(
        out: &mut Out,
        runs: usize,
        scene: &str,
        desc: &SceneDesc,
        r: &mut MetalRenderer,
        rasters: &BTreeMap<FillId, RasterId>,
        target: &mut Target,
    ) {
        let size: SurfaceSize = desc.frame.size;
        let whole = with_damage(desc, vec![Rect::of_surface(size)]);
        // The staged model's pool, a raster per fill, and its key ranges.
        let mut pool = RasterPool::default();
        let mut header_of: BTreeMap<RasterId, u32> = BTreeMap::new();
        for (id, fill) in &desc.fills {
            let f = spinext_core::prepare(fill).expect("prepares");
            let (raster, _) = rasterize(&segments_of(&f), rule_word(f.rule));
            header_of.insert(rasters[id], pool.add(raster));
        }
        let frame = whole.to_frame(rasters).expect("a frame");
        let tables = frame_tables(&frame, |id| header_of[&id]);
        let view = pool.view();
        let damage = Damage::of(&frame.damage, TILE, size);
        let items = place_items(&tables, view.headers, &damage, TILE, size);
        let key = frame_key(&tables, &items, &damage);
        let placed = place_solid(&items, &tables, &view, &damage, TILE, size, key);
        let sorted = sort_packed(&placed.keys, key);
        let ranges = segment_solid(&sorted, &placed.records, &damage, key, TILE);
        let t = TILE.pixels();
        let mut tiles: [Vec<Rect>; 4] = Default::default();
        let mut keys = [0u64; 4];
        for ty in damage.ty0..damage.ty0 + damage.height() {
            for tx in damage.tx0..damage.tx0 + damage.width() {
                let range = ranges[damage.index(tx, ty)];
                let n = range.end - range.start;
                let solid_only = n == 1
                    && is_marked(
                        &placed.records,
                        key.unpack(sorted[range.start as usize]).record,
                        TILE,
                    );
                let class = match n {
                    0 => 0,
                    _ if solid_only => 1,
                    1..=4 => 2,
                    _ => 3,
                };
                let (x, y) = ((tx * t) as i32, (ty * t) as i32);
                tiles[class].push(Rect::new(x, y, x + t as i32, y + t as i32));
                keys[class] += u64::from(n);
            }
        }
        let total_keys: u64 = keys.iter().sum();
        out.note(format!(
            "composite {scene}: the staged model's retained whole-surface frame: {} tiles, {} keys \
             after the opaque skip ({} placed); by class: {}",
            damage.width() * damage.height(),
            total_keys,
            sorted.len(),
            CLASSES
                .iter()
                .zip(&tiles)
                .zip(&keys)
                .map(|((c, t), k)| format!("{c}: {} tiles, {k} keys", t.len()))
                .collect::<Vec<_>>()
                .join("; ")
        ));
        // Two baselines: one tile, and two tiles at opposite corners,
        // whose box is the whole surface.
        let tile_rect = |tx: u32, ty: u32| {
            let (x, y) = ((tx * t) as i32, (ty * t) as i32);
            Rect::new(x, y, x + t as i32, y + t as i32)
        };
        let (w, h) = (
            damage.tx0 + damage.width() - 1,
            damage.ty0 + damage.height() - 1,
        );
        let mut damages: Vec<(String, Vec<Rect>)> = vec![
            ("one tile".to_owned(), vec![tile_rect(w / 2, h / 2)]),
            (
                "two corner tiles, box the whole surface".to_owned(),
                vec![tile_rect(0, 0), tile_rect(w, h)],
            ),
        ];
        damages.extend(
            CLASSES
                .iter()
                .zip(tiles)
                .filter(|(_, r)| !r.is_empty())
                .map(|(c, r)| (format!("{c} ({} tiles)", r.len()), r)),
        );
        for (class, rects) in damages {
            let d = with_damage(desc, rects.clone());
            let frame = d.to_frame(rasters).expect("a frame");
            let cpu = cpu_bytes(&d);
            *target = Target::new(size);
            r.render(&frame, TILE, target).expect("renders");
            check_equal(
                &format!("{scene} damage of class {class}"),
                target.as_bytes(),
                &cpu,
            );
            r.take_render_times();
            let m = timed(runs, || {
                r.render(&frame, TILE, target).expect("renders");
                render_measures(r)
            });
            let m: Vec<_> = m
                .into_iter()
                .filter(|(n, _)| {
                    matches!(*n, "composite" | "gpu_cb" | "place" | "sort" | "segment")
                })
                .collect();
            out.rows(
                "composite",
                &format!("{scene}: {class}"),
                "retained; damage the class's tiles alone; b2b warm; sampled",
                &m,
            );
        }
    }

    // ------------------------------------------------------------ paced

    /// The parts of `render()` with copy back of the Glyph scene's
    /// retained whole-surface frame at one frame per 16.7 ms: `render`,
    /// then (another block) `render_in_place` and its wait followed by the
    /// whole target's copy (`InPlace::pixels`), then (a block with no GPU
    /// work) a copy of a 4 MB buffer into a `Target` in 64-byte rows per
    /// tile, as `render()` copies the damaged tiles. 30 paced frames
    /// first, then `runs` paced frames; every run's values are written.
    fn paced_part(out: &mut Out, runs: usize) {
        let desc = multiapp("glyph");
        let size = desc.frame.size;
        let whole = with_damage(&desc, vec![Rect::of_surface(size)]);
        let cpu = cpu_bytes(&whole);
        let (ids, list) = prepared(&desc);
        let mut r = MetalRenderer::new().expect("a Metal device");
        let rasters = rasterize_scene(&mut r, &ids, &list);
        let frame = whole.to_frame(&rasters).expect("a frame");
        let mut target = Target::new(size);
        r.render(&frame, TILE, &mut target).expect("renders");
        check_equal("glyph retained (paced part)", target.as_bytes(), &cpu);
        let source = cpu.clone();
        let period = Duration::from_micros(16_667);
        let (w, h, t) = (
            size.width as usize,
            size.height as usize,
            TILE.pixels() as usize,
        );
        type PacedBody<'a> = Box<dyn FnMut(&mut MetalRenderer) -> Measures + 'a>;
        let mut blocks: Vec<(&str, PacedBody<'_>)> = Vec::new();
        {
            let (f, target) = (&frame, &mut target);
            blocks.push((
                "render",
                Box::new(move |r: &mut MetalRenderer| {
                    span("render", || r.render(f, TILE, target).expect("renders"))
                }),
            ));
        }
        {
            let f = &frame;
            blocks.push((
                "in_place",
                Box::new(move |r: &mut MetalRenderer| {
                    let mut token = None;
                    let mut m = span("in_place_wait", || {
                        let t = r.render_in_place(f, TILE, &f.damage).expect("renders");
                        t.wait();
                        token = Some(t);
                    });
                    let token = token.expect("a token");
                    let mut px = Vec::new();
                    m.extend(span("pixels", || px = token.pixels()));
                    std::hint::black_box(&px);
                    m
                }),
            ));
        }
        {
            let mut dst = Target::new(size);
            let src = &source;
            blocks.push((
                "copy",
                Box::new(move |_: &mut MetalRenderer| {
                    span("tile_copy", || {
                        let bytes = dst.as_bytes_mut();
                        for ty in 0..h.div_ceil(t) {
                            for tx in 0..w.div_ceil(t) {
                                for y in ty * t..((ty + 1) * t).min(h) {
                                    let a = 4 * (y * w + tx * t);
                                    let b = 4 * (y * w + ((tx + 1) * t).min(w));
                                    bytes[a..b].copy_from_slice(&src[a..b]);
                                }
                            }
                        }
                        std::hint::black_box(&dst);
                    })
                }),
            ));
        }
        for (name, f) in &mut blocks {
            let mut deadline = Instant::now();
            let mut samples: Vec<(&'static str, Vec<f64>)> = Vec::new();
            for i in 0..30 + runs {
                let now = Instant::now();
                if deadline > now {
                    std::thread::sleep(deadline - now);
                }
                deadline = Instant::now() + period;
                let m = objc2::rc::autoreleasepool(|_| f(&mut r));
                if i >= 30 {
                    for (n, v) in m {
                        match samples.iter_mut().find(|(x, _)| *x == n) {
                            Some((_, l)) => l.push(v),
                            None => samples.push((n, vec![v])),
                        }
                    }
                }
            }
            for (n, v) in samples {
                let mut sorted = v.clone();
                sorted.sort_by(f64::total_cmp);
                let stats = [
                    sorted[sorted.len() / 2],
                    sorted[0],
                    sorted[sorted.len() - 1],
                ];
                out.rows(
                    "paced",
                    "glyph retained whole surface",
                    "16.7ms; 30 paced frames first",
                    &[(n, stats)],
                );
                let values: Vec<String> = v.iter().map(|x| format!("{x:.0}")).collect();
                out.note(format!(
                    "paced {name} {n}, every run in order: {}",
                    values.join(",")
                ));
            }
        }
    }

    // ------------------------------------------------------------- main

    fn command(args: &[&str]) -> String {
        Command::new(args[0])
            .args(&args[1..])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_else(|| "unknown".to_owned())
    }

    pub fn main() {
        let raw: Vec<String> = env::args().skip(1).collect();
        let usage = "usage: stage_timing OUT_DIR [--runs N] [--only flush|render|paced]";
        let mut dir = None;
        let mut runs = 31;
        let mut only: Option<String> = None;
        let mut it = raw.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--runs" => runs = it.next().expect(usage).parse().expect(usage),
                "--only" => only = Some(it.next().expect(usage).clone()),
                _ if dir.is_none() && !a.starts_with('-') => dir = Some(PathBuf::from(a)),
                _ => panic!("{usage}"),
            }
        }
        let dir = dir.expect(usage);
        // SAFETY: a valid class and relative priority 0.
        let rc = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
        assert_eq!(rc, 0, "pthread_set_qos_class_self_np");
        let mut out = Out {
            rows: Vec::new(),
            notes: Vec::new(),
        };
        let load_start = command(&["sysctl", "-n", "vm.loadavg"]);
        let part = |p: &str| only.as_deref().is_none_or(|o| o == p);
        if part("flush") {
            flush_part(&mut out, runs);
        }
        if part("render") {
            render_part(&mut out, runs);
        }
        if part("paced") {
            paced_part(&mut out, runs);
        }
        let mut s = String::new();
        let dirty = !command(&["git", "status", "--porcelain", "--untracked-files=no"]).is_empty();
        let header = [
            "per-stage GPU time of metal (spinext/crates/spinext-metal/examples/stage_timing.rs), \
             for spinext/reports/s4-metal-performance.md, \"Per-stage GPU time\""
                .to_owned(),
            format!(
                "commit: {}{}",
                command(&["git", "rev-parse", "HEAD"]),
                if dirty {
                    " with uncommitted changes to tracked files"
                } else {
                    ""
                }
            ),
            format!("date: {}", command(&["date", "-u", "+%Y-%m-%dT%H:%M:%SZ"])),
            format!(
                "machine: {}, macOS {}",
                command(&["sysctl", "-n", "machdep.cpu.brand_string"]),
                command(&["sw_vers", "-productVersion"])
            ),
            format!("command: stage_timing {}", raw.join(" ")),
            format!(
                "runs: {runs} timed back to back after a warm-up (at least {WARM_MIN} runs and {} s, until \
                 the median of the last {WARM_WINDOW} is within {}% of the {WARM_WINDOW} before, at most {} \
                 s); median, minimum, maximum in microseconds; 1280 x 800, tile size T16; measuring thread \
                 QOS_CLASS_USER_INTERACTIVE",
                WARM_MIN_TIME.as_secs_f64(),
                WARM_TOLERANCE * 100.0,
                WARM_MAX.as_secs()
            ),
            format!("load average at start (1, 5, 15 min): {load_start}"),
            format!(
                "load average at end (1, 5, 15 min): {}",
                command(&["sysctl", "-n", "vm.loadavg"])
            ),
        ];
        for h in header.iter().chain(&out.notes) {
            writeln!(s, "# {h}").unwrap();
        }
        writeln!(
            s,
            "part\tsubject\tmeasure\tconditions\tmedian_us\tmin_us\tmax_us"
        )
        .unwrap();
        for r in &out.rows {
            writeln!(s, "{r}").unwrap();
        }
        fs::create_dir_all(&dir).expect("the output directory");
        fs::write(dir.join("stages.tsv"), s).expect("the file is written");
        eprintln!("written to {}", dir.join("stages.tsv").display());
    }
}
