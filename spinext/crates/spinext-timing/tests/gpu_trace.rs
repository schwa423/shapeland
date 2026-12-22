// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A traced `run`'s files (design/021 sections 4, 7 and 8; row t1a of
//! "Steps"), macOS only and only with `SPINEXT_REQUIRE_METAL=1`
//! (otherwise a skip line and a pass): runs of the harness's binary as
//! children, each killed after a timeout, into a temporary directory. The
//! slices inside a frame are `src/workloads/trace_glyph.rs`'s; here a
//! frame of `render:glyph` has the root alone of the harness's slices
//! (category `timing`; the renderer's, under it, are let be: D-110).
//!
//! The runs' files name processes of this machine (`names.local.tsv`):
//! nothing here reads that file, and no message prints a file's text.

#![cfg(target_os = "macos")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

use spinext_timing::checksum::checksum_file;
use spinext_timing::trace::file::{FRAME, MEASURE, TraceFile};
use spinext_timing::tsv::{RunRecord, RunsFile, SamplesFile};

const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");
const TIMEOUT: Duration = Duration::from_secs(150);

/// Runs the harness with `args`: its status and what it printed on
/// standard output and standard error.
fn harness(args: &[&str]) -> (Option<i32>, String, String) {
    static CHILDREN: AtomicU32 = AtomicU32::new(0);
    let dir = scratch(&format!("out{}", CHILDREN.fetch_add(1, Relaxed)));
    let [out, err] = ["out", "err"].map(|n| dir.join(n));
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
    let got = (status.code(), read(&out), read(&err));
    let _ = std::fs::remove_dir_all(&dir);
    got
}

/// A new empty directory of the test's own.
fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("spinext-gpu-trace-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `run` of `render:glyph` into `dir`, two samples a block.
fn run(dir: &Path, more: &[&str]) -> (Option<i32>, String) {
    let mut args = vec!["run", "--out", dir.to_str().unwrap()];
    args.extend(["--blocks", "render:glyph", "--samples", "2"]);
    args.extend(more);
    let (status, _, err) = harness(&args);
    (status, err)
}

fn runs(dir: &Path) -> Vec<RunRecord> {
    let f = std::fs::File::open(dir.join("runs.tsv")).unwrap();
    RunsFile::read(std::io::BufReader::new(f)).unwrap().runs
}

fn flagged(r: &RunRecord) -> bool {
    r.flags.split(' ').any(|f| f == "traced")
}

/// The files of `dir` with `trace` in their names, sorted.
fn traces(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.contains("trace"))
        .collect();
    v.sort();
    v
}

/// The `trace` item's words in pairs.
fn item(r: &RunRecord) -> BTreeMap<String, String> {
    let words: Vec<&str> = r.items["trace"].split(' ').collect();
    assert_eq!(words.len() % 2, 0, "{words:?}");
    words
        .chunks(2)
        .map(|w| (w[0].to_string(), w[1].to_string()))
        .collect()
}

/// Three directories, a run each, made at the same time (nothing here
/// reads a figure): with `--trace`, `run-1.trace.json` is written, reads
/// back and is what `runs.tsv` says of it; with `--trace-discard`, the
/// flag, the item without bytes and SHA-256, and no file; with neither,
/// neither flag nor item nor file. Then a run that differs from its
/// directory's in the flag is refused before it measures.
#[test]
fn a_traced_runs_files() {
    if std::env::var("SPINEXT_REQUIRE_METAL").as_deref() != Ok("1") {
        eprintln!("a_traced_runs_files skipped: set SPINEXT_REQUIRE_METAL=1 to run it");
        return;
    }
    let [traced, discarded, plain] = ["traced", "discarded", "plain"].map(scratch);
    std::thread::scope(|s| {
        for (dir, more) in [
            (&traced, &["--trace"][..]),
            (&discarded, &["--trace-discard"]),
            (&plain, &[]),
        ] {
            s.spawn(move || {
                let (status, err) = run(dir, more);
                assert_eq!(status, Some(0), "{more:?}: {err}");
            });
        }
    });
    assert_eq!(traces(&traced), ["run-1.trace.json"]);
    let path = traced.join("run-1.trace.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let file = TraceFile::read(&text).unwrap();
    assert!(file.write() == text, "written again, the same bytes");

    // The run's record.
    let all = runs(&traced);
    assert_eq!(all.len(), 1);
    let r = &all[0];
    assert!(flagged(r));
    let sum = checksum_file(&path).unwrap();
    let events: usize = file
        .blocks
        .iter()
        .map(|b| b.counters.len() + b.tracks.iter().map(|t| t.slices.len()).sum::<usize>())
        .sum();
    let want = [
        ("events", events.to_string()),
        ("dropped", "0".into()),
        ("bytes", sum.bytes.to_string()),
        ("sha256", sum.sha256.unwrap()),
    ];
    assert_eq!(item(r), want.map(|(k, v)| (k.to_string(), v)).into());
    assert_eq!(file.meta.build, r.build);
    assert_eq!(file.meta.params, r.items["params"]);
    assert_eq!(file.meta.dropped, 0);

    // Its blocks are the samples', in their order; two frames each, and
    // nothing of the warm-up or the probes.
    let f = std::fs::File::open(traced.join("samples.tsv")).unwrap();
    let samples = SamplesFile::read(std::io::BufReader::new(f)).unwrap();
    let mut blocks: Vec<&str> = samples.samples.iter().map(|s| s.block.as_str()).collect();
    blocks.dedup();
    let got: Vec<&str> = file.blocks.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(got, blocks);
    assert!(!blocks.is_empty());
    for b in &file.blocks {
        assert_eq!((b.tracks.len(), b.tracks[0].tid), (1, 1));
        assert_eq!(b.tracks[0].name, MEASURE);
        let s: Vec<_> = b.tracks[0]
            .slices
            .iter()
            .filter(|s| s.cat == "timing")
            .collect();
        assert_eq!(s.len(), 2, "{}", b.name);
        assert!(s.iter().all(|s| s.name == FRAME && s.cat == "timing"));
        assert!(s[0].end_ns() <= s[1].start_ns);
    }

    // D-41: no path, host or user name in the file.
    for v in ["HOME", "USER"].map(std::env::var).into_iter().flatten() {
        assert!(!text.contains(&v), "a name of this machine in the trace");
    }
    assert!(!text.contains(traced.to_str().unwrap()), "a path");

    // Recorded and drained the same, nothing written.
    let all = runs(&discarded);
    assert_eq!(all.len(), 1);
    assert!(flagged(&all[0]));
    let want = [("events", events.to_string()), ("dropped", "0".into())];
    assert_eq!(item(&all[0]), want.map(|(k, v)| (k.to_string(), v)).into());
    assert_eq!(traces(&discarded), Vec::<String>::new());

    let all = runs(&plain);
    assert_eq!(all.len(), 1);
    assert!(!flagged(&all[0]) && !all[0].items.contains_key("trace"));
    assert_eq!(traces(&plain), Vec::<String>::new());

    // `trace-summary` on the directory: a line for each block's frames.
    let (status, out, err) = harness(&["trace-summary", traced.to_str().unwrap()]);
    assert_eq!(status, Some(0), "{err}");
    for b in &file.blocks {
        let slices = b.tracks[0].slices.len() as f64 / 2.0;
        let line = format!("{}: 2 frames, {slices:.2} slices a frame", b.name);
        assert!(out.lines().any(|l| l == line), "{line}");
    }

    // A directory does not mix them.
    for (dir, more) in [
        (&traced, &[][..]),
        (&discarded, &[]),
        (&plain, &["--trace"]),
        (&plain, &["--trace-discard"]),
    ] {
        let (status, err) = run(dir, more);
        assert_eq!(status, Some(1), "{more:?} is refused");
        assert!(err.contains("traced"), "{err}");
        assert_eq!(runs(dir).len(), 1);
    }
    for dir in [traced, discarded, plain] {
        let _ = std::fs::remove_dir_all(dir);
    }
}
