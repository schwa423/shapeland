// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `spinext-timing compare --summarize` and `compare --export`
//! through the binary, run as a child with a timeout, without the GPU,
//! every host (design/009, "What is committed"; D-46, D-47). The
//! comparison directory is made by hand under the system's temporary
//! directory: two builds of 16 tiny runs each, written through the
//! crate's `RunsFile` and `SamplesFile`, a `summary.tsv` and a
//! `names.local.tsv` (with made-up names) beside them.
//!
//! The crate's unit test `checksums_and_export` already covers the
//! checksums through `summarize_dir` and `check_samples` (a byte
//! appended to B's file) and `export`'s refusal through the library.
//! These go through the binary's subcommands and their output, change a
//! value in place (same length), and check the export's exact file set
//! and its refusal when one destination file exists.
//!
//! Mutations, each run and restored:
//! - `--export` copying `samples.tsv` too: caught by
//!   `summarize_checksums_and_export` (the exported set).
//! - the checksum taken of the path's text, not the file: caught by
//!   `summarize_checksums_and_export` (the recorded size not the file's).

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use spinext_timing::checksum::{Checksum, checksum_file};
use spinext_timing::compare::CompareFile;
use spinext_timing::tsv::{RunRecord, RunsFile, SampleRecord, SamplesFile};

const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");
/// A summarize or export of a few kilobytes: seconds at most.
const TIMEOUT: Duration = Duration::from_secs(60);

struct Out {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// The binary with `args`, to its end, or killed at the timeout (a
/// failure).
fn bin(args: &[&str]) -> Out {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if start.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let (stdout, stderr) = (stdout.join().unwrap(), stderr.join().unwrap());
    let status = status.unwrap_or_else(|| panic!("{args:?}: timed out and was killed"));
    Out {
        status,
        stdout,
        stderr,
    }
}

/// A directory under the system's, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!(
            "spinext-timing-compare-test-{}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One build's directory: 16 runs, rows `frame_wall` and `frame_cpu` of
/// block `b2b-made-up`, one sample each per run, value `base + run / 4`
/// (with a decimal part, so that each value is written as a distinct
/// token), and the companion files.
fn write_build(dir: &Path, base: f64) {
    fs::create_dir_all(dir).unwrap();
    let runs = RunsFile {
        header: vec![("made_up".into(), "yes".into())],
        runs: (1..=16)
            .map(|run| RunRecord {
                run,
                build: "made-up-build".into(),
                flags: "command-line".into(),
                items: [("profile".to_string(), "v1".to_string())]
                    .into_iter()
                    .collect(),
            })
            .collect(),
    };
    let mut samples = Vec::new();
    for run in 1..=16u32 {
        for (row, off) in [("frame_wall", 0.0), ("frame_cpu", 0.5)] {
            samples.push(SampleRecord {
                run,
                block: "b2b-made-up".into(),
                row: row.into(),
                value_us: Some(base + off + run as f64 / 4.0),
                ..SampleRecord::default()
            });
        }
    }
    let samples = SamplesFile {
        header: Vec::new(),
        samples,
    };
    runs.write(fs::File::create(dir.join("runs.tsv")).unwrap())
        .unwrap();
    samples
        .write(fs::File::create(dir.join("samples.tsv")).unwrap())
        .unwrap();
    fs::write(dir.join("summary.tsv"), "# made-up summary\nblock\trow\n").unwrap();
    fs::write(dir.join("names.local.tsv"), "run\tname\n1\tmade-up-app\n").unwrap();
}

fn compare_tsv(dir: &Path) -> CompareFile {
    CompareFile::read(std::io::BufReader::new(
        fs::File::open(dir.join("compare.tsv")).unwrap(),
    ))
    .unwrap()
}

/// Every file under `root`, relative, `/`-separated.
fn files_under(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(root).unwrap();
                out.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out
}

/// The summarize, twice, then after a change in place; the export, then
/// its refusal.
///
/// - the first `--summarize` exits 0, writes `compare.tsv` (both rows, 16
///   runs a build) whose header records each build's `samples.tsv`
///   SHA-256 and size as `checksum_file` gives them, and says there is
///   nothing to check against (no line `samples match` or `differ`);
/// - the second prints `compare: samples match` and rewrites the same
///   bytes;
/// - one value of B's `samples.tsv` changed in place, same length: the
///   third names `b/samples.tsv` as differing and not `a/samples.tsv`;
/// - `--export DIR --to DEST` writes exactly `compare.tsv` and each
///   build's `runs.tsv` and `summary.tsv`, the bytes of the sources,
///   never `samples.tsv` or `names.local.tsv`; a second export exits 1,
///   leaving the files as they were.
#[test]
fn summarize_checksums_and_export() {
    let t = TempDir::new("summarize");
    let dir = t.0.join("cmp-made-up");
    write_build(&dir.join("a"), 100.0);
    write_build(&dir.join("b"), 110.0);
    let d = dir.to_str().unwrap();

    let o = bin(&["compare", "--summarize", d]);
    assert!(
        o.status.success(),
        "summarize exited {:?}: {}",
        o.status,
        o.stderr
    );
    let first_line = o.stdout.lines().next().unwrap_or("");
    assert!(first_line.starts_with("compare: "), "{first_line}");
    assert!(
        !first_line.contains("samples match") && !first_line.contains("samples differ"),
        "nothing to check against yet: {first_line}"
    );
    let f = compare_tsv(&dir);
    assert_eq!(f.rows.len(), 2);
    assert!(f.rows.iter().all(|r| (r.runs_a, r.runs_b) == (16, 16)));
    for side in ["a", "b"] {
        let on_disk = checksum_file(&dir.join(side).join("samples.tsv")).unwrap();
        let rec = Checksum::from_header(&f.header, &format!("{side}_samples"))
            .unwrap_or_else(|| panic!("no {side}_samples checksum in the header"));
        assert_eq!(rec, on_disk, "{side}");
        let len = fs::metadata(dir.join(side).join("samples.tsv"))
            .unwrap()
            .len();
        assert_eq!(rec.bytes, len, "{side}");
        #[cfg(target_os = "macos")]
        assert!(rec.sha256.is_some(), "{side}: a hash on macOS");
    }
    let bytes1 = fs::read(dir.join("compare.tsv")).unwrap();

    let o = bin(&["compare", "--summarize", d]);
    assert!(o.status.success(), "{}", o.stderr);
    assert!(
        o.stdout.lines().any(|l| l == "compare: samples match"),
        "second summarize:\n{}",
        o.stdout
    );
    assert_eq!(fs::read(dir.join("compare.tsv")).unwrap(), bytes1);

    // One value of B changed in place: run 1's frame_wall, 110.25 (the
    // only such token: frame_cpu's run 1 is 110.75), to 110.35.
    let bs = dir.join("b").join("samples.tsv");
    let text = fs::read_to_string(&bs).unwrap();
    assert_eq!(text.matches("\t110.25\t").count(), 1);
    let changed = text.replacen("\t110.25\t", "\t110.35\t", 1);
    assert_eq!(changed.len(), text.len());
    fs::write(&bs, changed).unwrap();
    let o = bin(&["compare", "--summarize", d]);
    assert!(o.status.success(), "{}", o.stderr);
    let line = o
        .stdout
        .lines()
        .find(|l| l.starts_with("compare: samples"))
        .unwrap_or_else(|| panic!("no samples line:\n{}", o.stdout));
    if cfg!(target_os = "macos") {
        assert!(line.starts_with("compare: samples differ: "), "{line}");
        assert!(line.contains("b/samples.tsv"), "{line}");
        assert!(!line.contains("a/samples.tsv"), "{line}");
    } else {
        // Without a hash (design/009) only a changed size shows.
        assert_eq!(line, "compare: samples match");
    }

    // The export.
    let dest = t.0.join("exported");
    let o = bin(&["compare", "--export", d, "--to", dest.to_str().unwrap()]);
    assert!(
        o.status.success(),
        "export exited {:?}: {}",
        o.status,
        o.stderr
    );
    let want: BTreeSet<String> = [
        "compare.tsv",
        "a/runs.tsv",
        "a/summary.tsv",
        "b/runs.tsv",
        "b/summary.tsv",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(files_under(&dest), want);
    for f in &want {
        assert_eq!(
            fs::read(dest.join(f)).unwrap(),
            fs::read(dir.join(f)).unwrap(),
            "{f}"
        );
    }
    let before: Vec<Vec<u8>> = want
        .iter()
        .map(|f| fs::read(dest.join(f)).unwrap())
        .collect();
    // A changed source, so that a second export that overwrote would show.
    fs::write(dir.join("a").join("summary.tsv"), "# changed\n").unwrap();
    let o = bin(&["compare", "--export", d, "--to", dest.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "second export: {}", o.stdout);
    assert!(o.stderr.contains("export refused"), "{}", o.stderr);
    let after: Vec<Vec<u8>> = want
        .iter()
        .map(|f| fs::read(dest.join(f)).unwrap())
        .collect();
    assert_eq!(after, before);
    assert_eq!(files_under(&dest), want);
}

/// The export refuses, copying nothing, when one destination file of the
/// five exists already, and when a source is missing.
#[test]
fn export_refuses_partly_there() {
    let t = TempDir::new("export");
    let dir = t.0.join("cmp-made-up");
    write_build(&dir.join("a"), 100.0);
    write_build(&dir.join("b"), 110.0);
    let d = dir.to_str().unwrap();
    // A source missing: no compare.tsv yet.
    let dest0 = t.0.join("dest0");
    let o = bin(&["compare", "--export", d, "--to", dest0.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!dest0.exists() || files_under(&dest0).is_empty());

    let o = bin(&["compare", "--summarize", d]);
    assert!(o.status.success(), "{}", o.stderr);
    let dest = t.0.join("dest");
    fs::create_dir_all(dest.join("b")).unwrap();
    fs::write(dest.join("b").join("summary.tsv"), "already here\n").unwrap();
    let o = bin(&["compare", "--export", d, "--to", dest.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    let only: BTreeSet<String> = ["b/summary.tsv".to_string()].into_iter().collect();
    assert_eq!(files_under(&dest), only, "nothing copied");
    assert_eq!(
        fs::read_to_string(dest.join("b").join("summary.tsv")).unwrap(),
        "already here\n"
    );
}

/// Bad `compare` arguments exit 2.
#[test]
fn bad_arguments_exit_2() {
    for args in [
        &["compare"][..],
        &["compare", "--summarize"][..],
        &["compare", "a", "b", "--out", "d", "--runs", "3"][..],
    ] {
        assert_eq!(bin(args).status.code(), Some(2), "{args:?}");
    }
}
