// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the renderer's slices lie in a traced `run` (design/021 section
//! 5; row t2 of "Steps"; D-110), macOS only and only with
//! `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass): a run of
//! the harness's binary as a child, killed after a timeout, into a
//! temporary directory. The names and arguments are `spinext/TRACE.md`'s,
//! which `spinext-metal`'s `gpu_trace_sites.rs` holds to the renderer.
//!
//! And `trace-diff --judged` on hand-made files: a judged table that is
//! itself a traced comparison's is refused (the rulings at the end of
//! `spinext/steps/tr1.md`).
//!
//! The runs' files name processes of this machine (`names.local.tsv`):
//! nothing here reads that file, and no message prints a file's text.

#![cfg(target_os = "macos")]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use spinext_timing::compare::{BuildData, CompareFile, compare_file};
use spinext_timing::demo::scenes::TIGER;
use spinext_timing::trace::file::{Arg, Block, FRAME, MEASURE, Meta, Slice, TraceFile, Track};
use spinext_timing::trace::names::{Row, rows};
use spinext_timing::tsv::{RunRecord, SampleRecord, SummaryFile};
use spinext_timing::workloads::bench::{BENCH_SCENES_VAR, bench_file};

const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");
const TIMEOUT: Duration = Duration::from_secs(300);
/// Design/021 section 6: the slices a frame at most.
const BUDGET: usize = 300;
const LAYER: &str = "frame/build/full/commit/layer_commit";
const BATCHES: [&str; 3] = [
    "rasterize_all",
    "rasterize_placed_all",
    "rasterize_checked_all",
];

/// A new empty directory of the test's own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!(
            "spinext-gpu-trace-renderer-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }

    fn path(&self, f: &str) -> String {
        self.0.join(f).to_str().unwrap().to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs the harness with `args`: its status and what it printed on
/// standard output and standard error.
fn harness(args: &[&str]) -> (Option<i32>, String, String) {
    static CHILDREN: AtomicU32 = AtomicU32::new(0);
    let dir = Scratch::new(&format!("out{}", CHILDREN.fetch_add(1, Relaxed)));
    let [out, err] = ["out", "err"].map(|n| dir.0.join(n));
    let file = |p: &Path| Stdio::from(std::fs::File::create(p).unwrap());
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .stdout(file(&out))
        .stderr(file(&err))
        .spawn()
        .expect("the harness starts");
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if start.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{}: over {TIMEOUT:?}, killed", args[0]);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let read = |p: &Path| std::fs::read_to_string(p).unwrap();
    (status.code(), read(&out), read(&err))
}

/// One frame's slices, each with its path, in order.
type FrameSlices<'a> = Vec<(String, &'a Slice)>;

/// The frames of the measuring thread's track, every slice inside its parent and
/// none outside a frame.
fn frames(b: &Block) -> Vec<FrameSlices<'_>> {
    assert_eq!(
        b.tracks[0].name, MEASURE,
        "{}: the measuring thread",
        b.name
    );
    let mut out: Vec<FrameSlices<'_>> = Vec::new();
    let mut open: Vec<(String, u64)> = Vec::new();
    for s in &b.tracks[0].slices {
        while open.last().is_some_and(|&(_, e)| e <= s.start_ns) {
            open.pop();
        }
        let path = match open.last() {
            Some((parent, e)) => {
                assert!(s.end_ns() <= *e, "{} ends after {parent}", s.name);
                format!("{parent}/{}", s.name)
            }
            None => {
                assert_eq!(s.name, FRAME, "{}: a slice outside a frame", b.name);
                out.push(Vec::new());
                s.name.clone()
            }
        };
        open.push((path.clone(), s.end_ns()));
        out.last_mut().unwrap().push((path, s));
    }
    out
}

/// Every slice of `frame` has a row of `TRACE.md` with its crate and its
/// arguments.
fn as_listed(block: &str, frame: &FrameSlices<'_>, listed: &[Row]) {
    for (path, s) in frame {
        let row = listed
            .iter()
            .find(|r| r.track == MEASURE && r.path == *path)
            .unwrap_or_else(|| panic!("{block}: no row of TRACE.md for {path}"));
        assert_eq!(s.cat, row.cat, "{block}: {path}");
        let want: BTreeSet<&str> = row.args.iter().map(String::as_str).collect();
        let got: BTreeSet<&str> = s.args.keys().map(String::as_str).collect();
        assert_eq!(got, want, "{block}: the arguments of {path}");
    }
}

/// The names directly under `parent`, in order.
fn under<'a>(frame: &'a FrameSlices<'_>, parent: &str) -> Vec<&'a str> {
    frame
        .iter()
        .filter_map(|(p, _)| p.strip_prefix(parent)?.strip_prefix('/'))
        .filter(|rest| !rest.contains('/'))
        .collect()
}

/// A render's slices under `parent`: the list's, in its order, `flush`
/// or not.
fn a_render(block: &str, frame: &FrameSlices<'_>, parent: &str) {
    let mut got = under(frame, parent);
    got.retain(|n| RENDER.contains(n));
    let mut want = RENDER.to_vec();
    if !got.contains(&"flush") {
        want.retain(|n| *n != "flush");
    }
    assert_eq!(got, want, "{block}: under {parent}");
}

const RENDER: [&str; 6] = [
    "validate",
    "flush",
    "frame_tables",
    "place_items",
    "encode",
    "submit",
];

/// A traced run of `render:glyph` and `churn:glyph`, whose frames have no
/// `render_call`, and of `bench-second:tiger-1280x800` (when its scene is
/// there): each slice as `TRACE.md` lists it, at most [`BUDGET`] a frame,
/// the `submit`s' values rising through a block. In a `bench-second`
/// frame the batch calls are `layer_commit`'s children, every flush is a
/// batch call's or `render_call`'s, and `render_call` has a render's
/// slices and no other; in the others a render's lie under `frame`.
#[test]
fn the_renderers_slices_in_a_run() {
    if std::env::var("SPINEXT_REQUIRE_METAL").as_deref() != Ok("1") {
        eprintln!("the_renderers_slices_in_a_run skipped: set SPINEXT_REQUIRE_METAL=1 to run it");
        return;
    }
    let mut units = vec!["render:glyph", "churn:glyph"];
    let var = std::env::var_os(BENCH_SCENES_VAR);
    if bench_file(&TIGER, var.as_deref()).0.is_file() {
        units.push("bench-second:tiger-1280x800");
    } else {
        eprintln!("SKIPPED: bench-second:tiger-1280x800: its scene file is not present");
    }
    let dir = Scratch::new("run");
    let out = dir.path("runs");
    let units = units.join(",");
    let (status, _, err) = harness(&[
        "run",
        "--out",
        &out,
        "--blocks",
        &units,
        "--samples",
        "2",
        "--trace",
    ]);
    assert_eq!(status, Some(0), "{err}");
    let text = std::fs::read_to_string(Path::new(&out).join("run-1.trace.json")).unwrap();
    let file = TraceFile::read(&text).unwrap();
    assert_eq!(file.meta.dropped, 0);
    let md = concat!(env!("CARGO_MANIFEST_DIR"), "/../../TRACE.md");
    let listed = rows(&std::fs::read_to_string(md).unwrap()).unwrap();

    // The paths some frame has, of the bench blocks and of the others.
    let mut seen: [BTreeSet<String>; 2] = Default::default();
    for b in &file.blocks {
        let name = b.name.as_str();
        let bench = name.starts_with("bench-second/");
        assert!(bench || !name.contains("bench"), "{name}");
        let mut last = 0;
        for f in &frames(b) {
            assert!(f.len() <= BUDGET, "{name}: {} slices", f.len());
            as_listed(name, f, &listed);
            for (path, s) in f {
                seen[usize::from(bench)].insert(path.clone());
                let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
                let of = parent.rsplit('/').next().unwrap();
                if leaf == "submit" {
                    let Some(Arg::U64(v)) = s.args.get("value") else {
                        panic!("{name}: no value on {path}");
                    };
                    assert!(*v > last, "{name}: {path} of {v} after {last}");
                    last = *v;
                }
                if bench && BATCHES.contains(&leaf) {
                    assert_eq!(parent, LAYER, "{name}");
                }
                if bench && leaf == "flush" {
                    assert!(
                        BATCHES.contains(&of) || of == "render_call",
                        "{name}: {path}"
                    );
                }
            }
            if bench {
                a_render(name, f, "frame/render_call");
                let all = under(f, "frame/render_call");
                assert!(all.iter().all(|n| RENDER.contains(n)), "{name}: {all:?}");
            } else if name.starts_with("render/") || name.starts_with("churn/") {
                a_render(name, f, "frame");
            }
        }
    }
    let [others, bench] = &seen;
    for path in ["frame/rasterize_all", "frame/flush/encode/chain"] {
        assert!(others.contains(path), "no {path}");
    }
    assert!(!others.contains("frame/render_call"));
    if units.contains("bench-second") {
        for batch in ["rasterize_all", "rasterize_checked_all"] {
            assert!(bench.contains(&format!("{LAYER}/{batch}")), "no {batch}");
        }
        let chains = bench.iter().filter(|p| p.ends_with("flush/encode/chain"));
        assert!(chains.count() > 0, "no chain in a bench block");
    }
}

/// Five runs of one side of block `b`, `frame_cpu` at `us`, with the flag
/// `traced` or not.
fn side(us: f64, traced: bool) -> (Vec<RunRecord>, Vec<SampleRecord>) {
    let flags = if traced { "traced" } else { "" };
    let runs = (1..=5).map(|run| RunRecord {
        run,
        build: "made-up".into(),
        flags: flags.into(),
        items: [].into(),
    });
    let samples = (1..=5).map(|run| SampleRecord {
        run,
        block: "b".into(),
        row: "frame_cpu".into(),
        value_us: Some(us),
        ..SampleRecord::default()
    });
    (runs.collect(), samples.collect())
}

fn judged(traced: bool) -> CompareFile {
    let ((ra, sa), (rb, sb)) = (side(100.0, false), side(200.0, traced));
    let data = |r, s| BuildData {
        runs: r,
        samples: s,
    };
    compare_file(data(&ra, &sa), data(&rb, &sb))
}

fn save(path: &str, write: impl FnOnce(&mut Vec<u8>)) {
    let mut bytes = Vec::new();
    write(&mut bytes);
    std::fs::write(path, bytes).unwrap();
}

/// `trace-diff --judged` with a table whose verdict is `traced`: status
/// 1, a message with that word, no row and no reproduction line printed
/// and no table written. The same command with the same figures judged
/// from runs without a trace prints its rows.
#[test]
fn trace_diff_refuses_a_traced_judged_table() {
    let dir = Scratch::new("judged");
    for (side, us) in [("a", 100), ("b", 200)] {
        let d = dir.path(side);
        std::fs::create_dir_all(&d).unwrap();
        let trace = TraceFile {
            meta: Meta::default(),
            blocks: vec![Block {
                name: "b".into(),
                tracks: vec![Track {
                    tid: 1,
                    name: MEASURE.into(),
                    slices: vec![Slice {
                        name: FRAME.into(),
                        cat: "timing".into(),
                        start_ns: 0,
                        dur_ns: us * 1000,
                        args: [].into(),
                    }],
                }],
                counters: Vec::new(),
            }],
        };
        std::fs::write(format!("{d}/run-1.trace.json"), trace.write()).unwrap();
        save(&format!("{d}/summary.tsv"), |w| {
            SummaryFile::default().write(w).unwrap()
        });
    }
    let (table, out) = (dir.path("compare.tsv"), dir.path("diff.tsv"));
    let (a, b) = (dir.path("a"), dir.path("b"));
    let args = [
        "trace-diff",
        "--a",
        &a,
        "--b",
        &b,
        "--judged",
        &table,
        "--out",
        &out,
    ];

    save(&table, |w| judged(false).write(w).unwrap());
    let (status, text, err) = harness(&args);
    assert_eq!(status, Some(0), "{err}");
    assert!(text.contains("+100.0 us"), "{text}");
    std::fs::remove_file(&out).unwrap();

    save(&table, |w| judged(true).write(w).unwrap());
    let (status, text, err) = harness(&args);
    assert_eq!(status, Some(1), "a traced comparison is refused: {text}");
    assert!(err.contains("traced"), "{err}");
    assert!(text.is_empty(), "{text}");
    assert!(!Path::new(&out).exists(), "a table written");
}
