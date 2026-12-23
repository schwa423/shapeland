// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Unit tests of [`crate::trace`] (design/021), every host but where a
//! test says macOS, on hand-made traces and symbols.

use super::file::{Arg, Block, Counter, Meta, Slice, TraceFile, Track};

mod commands;
mod cost;
mod diff;
mod file;
mod mapping;
mod names;
mod session;
mod summary;
mod symbols;

/// A slice from `start` for `dur` nanoseconds.
fn slice(name: &str, start: u64, dur: u64, args: &[(&str, Arg)]) -> Slice {
    Slice {
        name: name.into(),
        cat: "timing".into(),
        start_ns: start,
        dur_ns: dur,
        args: args
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    }
}

fn items(n: u64) -> [(&'static str, Arg); 1] {
    [("items", Arg::U64(n))]
}

fn track(tid: u32, name: &str, slices: Vec<Slice>) -> Track {
    Track {
        tid,
        name: name.into(),
        slices,
    }
}

/// A trace of blocks with one track each, `measure`.
fn trace(blocks: Vec<(&str, Vec<Slice>)>) -> TraceFile {
    TraceFile {
        meta: Meta::default(),
        blocks: blocks
            .into_iter()
            .map(|(name, slices)| Block {
                name: name.into(),
                tracks: vec![track(1, "measure", slices)],
                counters: Vec::<Counter>::new(),
            })
            .collect(),
    }
}

fn near(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-9, "{got}, want {want}");
}

/// A new empty directory of the test's own.
fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "spinext-timing-trace-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

/// Whether this process runs `test` (its path from the crate's root)
/// alone. In any other it runs it in a child of this test binary and
/// holds it to pass within a minute: other tests of this process may
/// record on their threads while a session records (recording is
/// process-wide), and a test that counts counters, drops or tracks must
/// not see theirs.
#[cfg(target_os = "macos")]
pub(crate) fn alone(test: &str) -> bool {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    const ALONE: &str = "SPINEXT_TRACE_TEST_ALONE";
    if std::env::var(ALONE).is_ok_and(|v| v == test) {
        return true;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--include-ignored", "--nocapture"])
        .env(ALONE, test)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{test}: over a minute, killed");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let mut out = String::new();
    let _ = child.stdout.take().unwrap().read_to_string(&mut out);
    assert!(status.success(), "{test} failed alone");
    assert!(out.contains("1 passed"), "{test} did not run alone");
    false
}
