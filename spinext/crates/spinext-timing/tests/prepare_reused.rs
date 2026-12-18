// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the `prepare-reused` blocks (design/011, step rs1-h): each
//! `prepare:{scene}` unit runs its `prepare` block, then its
//! `prepare-reused` block, the two named by `prepare_blocks`, while the
//! units themselves are unchanged (`--blocks prepare` selects the three
//! `prepare` units, which run all six blocks).
//!
//! - `units_unchanged_and_block_names`: every host, no GPU.
//! - `prepare_unit_runs_both_blocks`: macOS, only with
//!   `SPINEXT_REQUIRE_METAL=1` (otherwise it prints a skip line and
//!   passes); one `run` of `prepare:glyph` in a child process with a
//!   timeout, into a temporary directory under the system's: both
//!   blocks, in order, with their rows and frames, probes before and
//!   after each, and equal outputs. The run's `names.local.tsv` is never
//!   read or printed.
//!
//! That the reused `Preparer`'s outputs hash as the one-shot function's
//! for all three scenes is a unit test of `workloads::prepare` (macOS).
//!
//! Mutations, each run and restored:
//! - `prepare_blocks` naming the reused block with the `prepare/`
//!   prefix: caught by `units_unchanged_and_block_names`.
//! - `prepare_part` running only the one-shot block: caught by
//!   `prepare_unit_runs_both_blocks`.

use spinext_timing::run::parse_run_args;
use spinext_timing::workloads::{PREPARE_UNITS, Unit, prepare_blocks};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn units_unchanged_and_block_names() {
    let a = parse_run_args(&args(&["--out", "d", "--blocks", "prepare"])).unwrap();
    assert_eq!(a.units, PREPARE_UNITS);
    let names: Vec<String> = PREPARE_UNITS.iter().map(|u| u.name()).collect();
    assert_eq!(
        names,
        ["prepare:glyph", "prepare:line", "prepare:paragraph"]
    );
    let default = parse_run_args(&args(&["--out", "d"])).unwrap();
    let prepare: Vec<Unit> = default
        .units
        .iter()
        .copied()
        .filter(|u| u.name().starts_with("prepare"))
        .collect();
    assert_eq!(prepare, PREPARE_UNITS);
    for u in PREPARE_UNITS {
        let Unit::Prepare(scene) = u else {
            panic!("{u:?}")
        };
        let [one_shot, reused] = prepare_blocks(scene);
        assert!(
            one_shot.starts_with(&format!("prepare/{scene}/")),
            "{one_shot}"
        );
        assert!(
            reused.starts_with(&format!("prepare-reused/{scene}/")),
            "{reused}"
        );
        assert!(reused.contains("Preparer reused"), "{reused}");
    }
}

#[cfg(target_os = "macos")]
mod gpu {
    use std::collections::BTreeMap;
    use std::io::Read;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use spinext_timing::tsv::{RunsFile, SamplesFile};
    use spinext_timing::workloads::{PREPARE_FRAMES, prepare_blocks};

    const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");
    /// State reads and two blocks of Glyph's fills, with a wide margin.
    const TIMEOUT: Duration = Duration::from_secs(150);

    /// A temporary directory under the system's, removed when dropped.
    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn read(p: PathBuf) -> std::io::BufReader<std::fs::File> {
        std::io::BufReader::new(std::fs::File::open(p).unwrap())
    }

    #[test]
    fn prepare_unit_runs_both_blocks() {
        if !std::env::var("SPINEXT_REQUIRE_METAL").is_ok_and(|v| v == "1") {
            eprintln!("prepare_unit_runs_both_blocks skipped: set SPINEXT_REQUIRE_METAL=1");
            return;
        }
        let dir = TempDir(std::env::temp_dir().join(format!(
            "spinext-timing-prepare-reused-test-{}",
            std::process::id()
        )));
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(&dir.0).unwrap();
        let mut child = Command::new(BIN)
            .arg("run")
            .arg("--out")
            .arg(&dir.0)
            .args(["--blocks", "prepare:glyph"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let err = thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s);
            s
        });
        let start = Instant::now();
        let status = loop {
            if let Some(s) = child.try_wait().unwrap() {
                break s;
            }
            if start.elapsed() > TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the run timed out after {TIMEOUT:?} and was killed");
            }
            thread::sleep(Duration::from_millis(20));
        };
        let err = err.join().unwrap();
        assert!(
            status.success(),
            "the run exited {:?}:\n{err}",
            status.code()
        );

        let [one_shot, reused] = prepare_blocks("glyph");
        let s = SamplesFile::read(read(dir.0.join("samples.tsv"))).unwrap();
        let mut order: Vec<&str> = Vec::new();
        let mut rows: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for r in &s.samples {
            if !order.contains(&r.block.as_str()) {
                order.push(&r.block);
            }
            *rows.entry((&r.block, &r.row)).or_default() += 1;
        }
        assert_eq!(order, [one_shot.as_str(), reused.as_str()]);
        for b in [&one_shot, &reused] {
            for row in ["prepare_wall", "prepare_cpu"] {
                assert_eq!(
                    rows.get(&(b.as_str(), row)),
                    Some(&PREPARE_FRAMES),
                    "{b} {row}"
                );
            }
            let probes = rows
                .iter()
                .filter(|((block, row), _)| block == b && row.starts_with("probe_"))
                .count();
            assert!(probes > 0, "{b}: no probe rows");
        }

        let runs = RunsFile::read(read(dir.0.join("runs.tsv"))).unwrap();
        assert_eq!(runs.runs.len(), 1);
        let items = &runs.runs[0].items;
        for name in ["fills", "output_segments", "outputs_sha256"] {
            let a = items.get(&format!("{one_shot}::{name}"));
            let b = items.get(&format!("{reused}::{name}"));
            assert!(a.is_some(), "{one_shot}::{name} missing");
            assert_eq!(a, b, "{name}");
        }
        assert_eq!(items[&format!("{one_shot}::outputs_sha256")].len(), 64);
    }
}
