// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A GPU test of `spinext-timing compare` (design/009, A/B; D-44; the
//! busy-loop aid of `workloads::busy`), macOS only and only with
//! `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass). The
//! comparison runs as a child of the harness's binary with a timeout
//! after which it is killed; its own children (the runs) each have
//! `--timeout-s`. Files go under the system's temporary directory.
//!
//! One comparison of the binary against itself, `--runs 2`, blocks
//! `b2b:glyph` and `paced:line` (few paced frames), B given the busy loop
//! at 0.25 by `--b-arg`. Expected: exit 0; the runs in the order A B B A;
//! rows of the paced block `paced`, probe rows `probe`, the back-to-back
//! block's other rows `not enough runs` (2 runs, under 16); B's runs
//! flagged `busy-loop` and A's not; the back-to-back `frame_wall` median
//! of B over A's between 1.1 and 1.5. The busy loop adds 0.25 times the
//! frame's elapsed wall time at the spin's start, so the ratio is about
//! 1.25; the bounds are wide because each median is over 2 runs only, the
//! spin itself loads the CPU (its clock may change), and the GPU part
//! of the frame, which the spin does not scale, varies from run to run.
//!
//! The run's files name processes on this machine (`names.local.tsv`);
//! no assertion message prints them, and the harness's output names no
//! process but its own (D-41).

#![cfg(target_os = "macos")]

use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use spinext_timing::compare::{CompareFile, Verdict, is_probe_row, paced_blocks};
use spinext_timing::tsv::RunsFile;

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");
/// The whole comparison: a pause of up to 90 s when the load is high,
/// four runs (state reads of a few seconds each and a few seconds of
/// frames), 2 s gaps, with a wide margin.
const TIMEOUT: Duration = Duration::from_secs(540);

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

fn run_child(mut command: Command, timeout: Duration) -> Out {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child starts");
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(50));
    };
    let (stdout, stderr) = (stdout.join().unwrap(), stderr.join().unwrap());
    let status = status.unwrap_or_else(|| panic!("compare timed out after {timeout:?}; killed"));
    Out {
        status,
        stdout,
        stderr,
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = env::temp_dir().join(format!(
            "spinext-timing-gpu-compare-test-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(p: &Path) -> std::io::BufReader<std::fs::File> {
    std::io::BufReader::new(std::fs::File::open(p).unwrap())
}

#[test]
fn compare_against_itself_with_busy_loop() {
    if env::var(REQUIRE_VAR).as_deref() != Ok("1") {
        eprintln!(
            "GPU case compare_against_itself_with_busy_loop skipped: set {REQUIRE_VAR}=1 to run it"
        );
        return;
    }
    let t = TempDir::new("busy");
    let out = t.0.join("cmp");
    let mut c = Command::new(BIN);
    c.args(["compare", BIN, BIN, "--out"]).arg(&out).args([
        "--runs",
        "2",
        "--timeout-s",
        "120",
        "--blocks",
        "b2b:glyph,paced:line",
        "--warmup",
        "30",
        "--paced-frames",
        "60",
        "--b-arg",
        "--busy-loop",
        "--b-arg",
        "0.25",
    ]);
    let o = run_child(c, TIMEOUT);
    assert!(
        o.status.success(),
        "compare exited {:?}:\n{}",
        o.status.code(),
        o.stderr
    );

    // The order, from the line printed before each child.
    let sides: Vec<&str> = o
        .stdout
        .lines()
        .filter(|l| l.starts_with("compare: run "))
        .map(|l| l.rsplit(' ').next().unwrap())
        .collect();
    assert_eq!(sides, ["A", "B", "B", "A"], "the runs' order");

    let runs_a = RunsFile::read(open(&out.join("a/runs.tsv"))).unwrap();
    let runs_b = RunsFile::read(open(&out.join("b/runs.tsv"))).unwrap();
    assert_eq!((runs_a.runs.len(), runs_b.runs.len()), (2, 2));
    assert!(runs_b.runs.iter().all(|r| r.flags.contains("busy-loop")));
    assert!(runs_a.runs.iter().all(|r| !r.flags.contains("busy-loop")));
    let paced: Vec<String> = paced_blocks(&runs_a.runs)
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(paced.len(), 1, "one paced block: {paced:?}");

    let f = CompareFile::read(open(&out.join("compare.tsv"))).unwrap();
    assert!(!f.rows.is_empty());
    let mut b2b_frame_wall = Vec::new();
    for r in &f.rows {
        let want = if is_probe_row(&r.row) {
            Verdict::Probe
        } else if paced.contains(&r.block) {
            Verdict::Paced
        } else {
            Verdict::NotEnoughRuns
        };
        assert_eq!(r.verdict, want, "{} :: {}", r.block, r.row);
        assert_eq!((r.runs_a, r.runs_b), (2, 2), "{} :: {}", r.block, r.row);
        if !paced.contains(&r.block) && r.row == "frame_wall" {
            b2b_frame_wall.push(r.clone());
        }
    }
    assert!(
        f.rows.iter().any(|r| r.verdict == Verdict::Paced),
        "paced rows present"
    );
    assert_eq!(b2b_frame_wall.len(), 1, "one back-to-back frame_wall row");
    let r = &b2b_frame_wall[0];
    let ratio = r.median_b / r.median_a;
    eprintln!(
        "b2b frame_wall: A {} us, B {} us, B/A {ratio}",
        r.median_a, r.median_b
    );
    assert!(r.median_b > r.median_a);
    assert!((1.1..=1.5).contains(&ratio), "frame_wall B/A {ratio}");
    assert!((r.ratio.unwrap() - ratio).abs() < 1e-9);
}
