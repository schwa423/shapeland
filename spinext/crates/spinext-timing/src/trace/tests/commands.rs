// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The arguments of `run`'s options and of the subcommands, and the
//! subcommands on files (design/021 section 8's block).

use std::path::PathBuf;

use super::*;
use crate::run::parse_run_args;
use crate::trace::{
    MAX_TRACE_EVENTS, TRACE_EVENTS, TraceMode, diff, summary, symbols, trace_paths,
};

/// `run`'s three options: neither by default; `--trace`, `--trace-discard`
/// not both; the events a thread, 2^18 by default.
#[test]
fn the_options_of_run() {
    let p = |more: &[&str]| {
        let mut a = strings(&["--out", "D", "--blocks", "render:glyph"]);
        a.extend(strings(more));
        parse_run_args(&a).map(|a| (a.params.trace, a.params.trace_events))
    };
    assert_eq!(p(&[]), Ok((TraceMode::Off, TRACE_EVENTS)));
    assert_eq!(TRACE_EVENTS, 262_144);
    assert_eq!(p(&["--trace"]), Ok((TraceMode::Write, TRACE_EVENTS)));
    assert_eq!(
        p(&["--trace-discard", "--trace-events", "8"]),
        Ok((TraceMode::Discard, 8))
    );
    assert!(p(&["--trace", "--trace-discard"]).is_err());
    let over = (MAX_TRACE_EVENTS + 1).to_string();
    for bad in ["0", "-1", "x", &over] {
        assert!(p(&["--trace", "--trace-events", bad]).is_err(), "{bad}");
    }
    assert!(p(&["--trace-events"]).is_err());
}

/// `trace-summary`'s arguments.
#[test]
#[ignore = "t1"]
fn the_arguments_of_trace_summary() {
    let p = |a: &[&str]| summary::parse_args(&strings(a));
    let a = p(&["dir", "--out", "t.tsv", "run-2.trace.json"]).unwrap();
    assert_eq!(a.inputs, [PathBuf::from("dir"), "run-2.trace.json".into()]);
    assert_eq!(a.out, Some("t.tsv".into()));
    assert_eq!(p(&["dir"]).unwrap().out, None);
    assert!(p(&[]).is_err());
    assert!(p(&["dir", "--out"]).is_err());
    assert!(p(&["dir", "--top", "3"]).is_err());
}

/// `trace-diff`'s arguments: several directories a side.
#[test]
#[ignore = "t1b"]
fn the_arguments_of_trace_diff() {
    let p = |a: &[&str]| diff::parse_args(&strings(a));
    let a = p(&[
        "--a", "a1", "a2", "--judged", "c.tsv", "--b", "b1", "--top", "5", "--out", "t.tsv",
    ])
    .unwrap();
    assert_eq!(a.a, [PathBuf::from("a1"), "a2".into()]);
    assert_eq!(a.b, [PathBuf::from("b1")]);
    assert_eq!(a.judged, Some("c.tsv".into()));
    assert_eq!((a.top, a.out), (5, Some("t.tsv".into())));
    let a = p(&["--b", "b", "--a", "a"]).unwrap();
    assert_eq!((a.top, a.judged, a.out), (diff::DEFAULT_TOP, None, None));
    assert!(p(&["--a", "a"]).is_err());
    assert!(p(&["--a", "--b", "b"]).is_err());
    assert!(p(&["stray", "--a", "a", "--b", "b"]).is_err());
    assert!(p(&["--a", "a", "--b", "b", "--top", "0"]).is_err());
}

/// The traces of a directory are its `run-N.trace.json` files by N (10
/// after 9), nothing else of it; a file is itself; a directory without
/// one is an error.
#[test]
#[ignore = "t1"]
fn a_directorys_traces() {
    let d = scratch("paths");
    assert!(trace_paths(&d).is_err());
    assert!(trace_paths(&d.join("missing")).is_err());
    for f in [
        "run-10.trace.json",
        "run-9.trace.json",
        "samples.tsv",
        "run-x.trace.json",
        "run-1.trace.json.bak",
    ] {
        std::fs::write(d.join(f), "").unwrap();
    }
    let want = ["run-9.trace.json", "run-10.trace.json"].map(|f| d.join(f));
    assert_eq!(trace_paths(&d).unwrap(), want);
    assert_eq!(trace_paths(&want[1]).unwrap(), want[1..]);
    let _ = std::fs::remove_dir_all(&d);
}

/// `trace-summary` on a directory of one trace: status 0's lines, the
/// table with the file's own size in its header and no path in it; bad
/// arguments are status 2, a directory without a trace status 1.
#[test]
#[ignore = "t1b"]
fn trace_summary_on_files() {
    // The header's costs are measured in a session.
    let _lock = spinext_trace::test_lock();
    let d = scratch("summary");
    let one = trace(vec![("b", vec![slice("frame", 0, 100, &[])])]);
    std::fs::write(d.join("run-1.trace.json"), one.write()).unwrap();
    let out = d.join("t.tsv");
    let args = strings(&[d.to_str().unwrap(), "--out", out.to_str().unwrap()]);
    let lines = summary::command(&args).unwrap();
    assert!(lines[0].starts_with("b: 1 frames, 1.00 slices a frame"));
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains(&format!("# trace_1_bytes: {}\n", one.write().len())));
    assert!(text.contains("# slice_ns: ") && text.contains("# site_ns: "));
    assert!(!text.contains(d.to_str().unwrap()) && !text.contains("run-1"));
    assert_eq!(summary::command(&[]).unwrap_err().0, 2);
    std::fs::remove_file(d.join("run-1.trace.json")).unwrap();
    assert_eq!(summary::command(&args).unwrap_err().0, 1);
    let _ = std::fs::remove_dir_all(&d);
}

/// `trace-diff` on files: the rows printed are the first `--top`, the
/// table's all; without `--judged` no reproduction line.
#[test]
#[ignore = "t1b"]
fn trace_diff_on_files() {
    let d = scratch("diff");
    for (side, wait) in [("a", 10_000), ("b", 40_000)] {
        std::fs::create_dir_all(d.join(side)).unwrap();
        let t = trace(vec![(
            "b",
            vec![
                slice("frame", 0, 100_000, &[]),
                slice("wait", 0, wait, &[]),
                slice("same", 50_000, 5_000, &[]),
            ],
        )]);
        std::fs::write(d.join(side).join("run-1.trace.json"), t.write()).unwrap();
    }
    let path = |f: &str| d.join(f).to_str().unwrap().to_string();
    let out = path("t.tsv");
    let args = strings(&[
        "--a",
        &path("a"),
        "--b",
        &path("b"),
        "--top",
        "2",
        "--out",
        &out,
    ]);
    let lines = diff::command(&args).unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].contains("+30.0") || lines[0].contains("-30.0"),
        "{lines:?}"
    );
    assert!(lines.iter().any(|l| l.contains("frame/wait")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("reproduced")), "{lines:?}");
    let text = std::fs::read_to_string(&out).unwrap();
    let t = crate::tsv::read_table(text.as_bytes()).unwrap();
    assert_eq!(t.rows.len(), 3);
    assert!(!text.contains(d.to_str().unwrap()), "a path in the table");
    assert_eq!(diff::command(&[]).unwrap_err().0, 2);
    let _ = std::fs::remove_dir_all(&d);
}

/// `symbol-diff` takes two binaries; one that cannot be read is status 1.
#[test]
#[ignore = "t1"]
fn symbol_diff_needs_two_binaries() {
    assert_eq!(symbols::command(&strings(&["a"])).unwrap_err().0, 2);
    assert_eq!(
        symbols::command(&strings(&["a", "b", "c"])).unwrap_err().0,
        2
    );
    let d = scratch("symbols");
    let missing = d.join("none").to_str().unwrap().to_string();
    assert_eq!(
        symbols::command(&[missing.clone(), missing]).unwrap_err().0,
        1
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A binary against itself (this test's own): nothing printed.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "t1"]
fn a_binary_equals_itself() {
    let me = std::env::current_exe()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(symbols::command(&[me.clone(), me]), Ok(vec![]));
}
