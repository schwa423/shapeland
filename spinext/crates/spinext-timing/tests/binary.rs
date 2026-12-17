// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the `spinext-timing` binary, run as a child process, from its
//! documented subcommands: `state` prints one line per per-run item and
//! the kernel's P and E counts beside the core map; `profile` applies the
//! profile on a thread of its own for a bounded time, prints each part
//! read back, and exits 0 when every part reads back as set; anything
//! else exits non-zero with a usage line.
//!
//! The `state` output names applications running on the machine (the
//! frontmost one, the GPU's clients), so no assertion message here prints
//! that output; failures name the missing item only.

use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_spinext-timing");

fn run(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().unwrap()
}

/// `spinext-timing state` exits 0 and prints, for every item
/// `RunState::items` names, exactly one line `name: value`; then the
/// kernel's P and E counts (`perflevel_counts`) and the core map's
/// counts compared with them.
#[test]
fn state_prints_every_item() {
    let out = run(&["state"]);
    assert!(out.status.success(), "state exited {:?}", out.status.code());
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    // The names, read on this process with no GPU sampling time worth
    // speaking of; the names do not depend on the values.
    let names: Vec<String> =
        spinext_timing::state::RunState::read(&spinext_timing::state::ReadOptions {
            gpu_samples: 1,
            gpu_interval: std::time::Duration::ZERO,
        })
        .items()
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert!(!names.is_empty());
    for name in &names {
        let prefix = format!("{name}: ");
        let n = lines.iter().filter(|l| l.starts_with(&prefix)).count();
        assert_eq!(n, 1, "item {name}: {n} lines");
    }
    for name in ["perflevel_counts", "core_map_counts"] {
        let n = lines.iter().filter(|l| l.starts_with(name)).count();
        assert_eq!(n, 1, "{name}: {n} lines");
    }
}

/// `spinext-timing profile` exits 0 (every part read back as set) and
/// prints a line for each part the docs name: the process activity, QoS,
/// the time-constraint policy, the workgroup interval, and leaving each
/// part (the standard policy, the activity ended). It runs as a child
/// process, so its time-constraint thread is not the test harness's.
#[cfg(target_os = "macos")]
#[test]
fn profile_reads_each_part_back() {
    let out = run(&["profile"]);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success(),
        "profile exited {:?}:\n{text}",
        out.status.code()
    );
    let heads: Vec<&str> = text
        .lines()
        .filter(|l| !l.starts_with(char::is_whitespace))
        .collect();
    for part in [
        "process activity",
        "QoS",
        "time-constraint policy",
        "workgroup",
        "standard policy",
        "process activity ended",
    ] {
        assert!(
            heads.iter().any(|h| h.contains(part)),
            "no line for {part}:\n{text}"
        );
    }
}

/// An unknown subcommand, and none, exit non-zero with a usage line on
/// standard error.
#[test]
fn unknown_subcommand_usage() {
    for args in [&["no-such-command"][..], &[][..]] {
        let out = run(args);
        assert!(!out.status.success(), "{args:?} exited 0");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(
            err.lines().any(|l| l.starts_with("usage:")),
            "{args:?}: {err}"
        );
    }
}
