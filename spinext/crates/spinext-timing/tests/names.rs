// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of D-41 ("Committed timing data names no process but the
//! harness") against `RunState::items`, `RunState::names`,
//! `run::name_rows` and `run::write_run`: the `runs.tsv` items hold the
//! number of GPU clients and whether the frontmost application is the
//! harness, never a name; the names go only to `names.local.tsv`.
//!
//! The hand-made states use made-up names. The real state read on macOS
//! names processes on this machine: no assertion message or output here
//! prints them; failures report counts only.
//!
//! Mutations, each run and restored:
//! - `items()` writing the frontmost application's name in place of
//!   `frontmost_is_harness`'s value: caught by
//!   `items_hold_count_and_frontmost_flag_only`,
//!   `run_files_name_no_process` and `real_state_items_name_no_process`.
//! - `items()` giving the client count off by one: caught by
//!   `items_hold_count_and_frontmost_flag_only` and
//!   `real_state_items_name_no_process`.

use std::path::{Path, PathBuf};

use spinext_timing::Unavailable;
use spinext_timing::run::{NAME_COLUMNS, name_rows, write_run};
use spinext_timing::state::{Frontmost, RunState};
use spinext_timing::tsv::{RunRecord, SampleRecord};

const MADE_UP: [&str; 3] = ["alpha-app", "beta-helper", "gamma-front-app"];

fn un<T>() -> Result<T, Unavailable> {
    Err(Unavailable::new("not read in this test"))
}

/// A state with two made-up GPU clients and a made-up frontmost
/// application of process id `front_pid`; every other item unavailable.
fn hand_state(front_pid: u32, clients: Vec<String>) -> RunState {
    RunState {
        load_average: un(),
        thermal_state: un(),
        thermal_warnings: un(),
        low_power_mode: un(),
        power_mode: un(),
        power_source: un(),
        battery: un(),
        frontmost: Ok(Frontmost {
            name: "gamma-front-app".into(),
            pid: front_pid,
        }),
        display_refresh_hz: un(),
        gpu_clients: Ok(clients),
        gpu_utilization: un(),
        gpu_clock: un(),
        game_mode: un(),
        thread_qos: un(),
        thread_time_constraint: un(),
        thread_timeshare: un(),
        activity_assertions: un(),
        build: un(),
        binary_sha256: un(),
        build_profile: "release".into(),
        mtl_variables: vec![],
        model: un(),
        macos_version: un(),
        core_map: un(),
        uptime_s: un(),
    }
}

fn two_clients() -> Vec<String> {
    vec!["pid 11, alpha-app".into(), "pid 12, beta-helper".into()]
}

fn value<'a>(items: &'a [(String, String)], name: &str) -> &'a str {
    items
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
        .unwrap_or_else(|| panic!("no item {name}"))
}

/// The count of (name, value) pairs in which any of `names` appears.
fn mentions(items: &[(String, String)], names: &[&str]) -> usize {
    items
        .iter()
        .filter(|(k, v)| names.iter().any(|n| k.contains(n) || v.contains(n)))
        .count()
}

/// With made-up clients and frontmost application: `items()` holds
/// `gpu_client_count` 2 and `frontmost_is_harness` (`true` exactly when
/// the frontmost pid is this process's), and none of the made-up names in
/// any item's name or value; `names()` holds them, as `Frontmost` prints
/// and as the clients joined with `"; "`.
#[test]
fn items_hold_count_and_frontmost_flag_only() {
    let me = std::process::id();
    for (pid, harness) in [(me, "true"), (me.wrapping_add(1), "false")] {
        let s = hand_state(pid, two_clients());
        let items = s.items();
        assert_eq!(value(&items, "gpu_client_count"), "2");
        assert_eq!(value(&items, "frontmost_is_harness"), harness);
        assert_eq!(
            mentions(&items, &MADE_UP),
            0,
            "items naming a made-up process"
        );
        assert!(
            !items
                .iter()
                .any(|(k, v)| k.contains("pid 1") || v.contains("pid 1")),
            "an item holds a client's `pid N` entry"
        );

        let names = s.names();
        assert_eq!(
            value(&names, "frontmost"),
            format!("gamma-front-app (pid {pid})")
        );
        assert_eq!(
            value(&names, "gpu_clients"),
            "pid 11, alpha-app; pid 12, beta-helper"
        );
    }

    let s = hand_state(me, vec![]);
    assert_eq!(value(&s.items(), "gpu_client_count"), "0");
    assert_eq!(value(&s.names(), "gpu_clients"), "none");

    let one = hand_state(me, vec!["pid 11, alpha-app".into()]);
    assert_eq!(value(&one.items(), "gpu_client_count"), "1");
}

/// Unavailable names: `names()` gives `unavailable: reason`, `items()`
/// gives the flag and count unavailable too, and no name either way.
#[test]
fn unavailable_names() {
    let mut s = hand_state(1, two_clients());
    s.frontmost = un();
    s.gpu_clients = un();
    for list in [s.items(), s.names()] {
        assert_eq!(mentions(&list, &MADE_UP), 0);
    }
    assert!(value(&s.names(), "frontmost").starts_with("unavailable: "));
    assert!(value(&s.names(), "gpu_clients").starts_with("unavailable: "));
    assert!(value(&s.items(), "gpu_client_count").starts_with("unavailable: "));
    assert!(value(&s.items(), "frontmost_is_harness").starts_with("unavailable: "));
}

/// `name_rows`: one row of `NAME_COLUMNS` per `names()` pair, holding the
/// run, `when`, the item and its value.
#[test]
fn name_rows_hold_names() {
    let s = hand_state(77, two_clients());
    let rows = name_rows(3, "end", &s);
    assert_eq!(rows.len(), s.names().len());
    for (row, (item, value)) in rows.iter().zip(s.names()) {
        assert_eq!(row.len(), NAME_COLUMNS.len());
        assert_eq!(&row[..3], ["3", "end", item.as_str()]);
        assert_eq!(
            spinext_timing::tsv::unescape(&row[3]).as_deref(),
            Some(value.as_str())
        );
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p =
            std::env::temp_dir().join(format!("spinext-timing-test-{}-{tag}", std::process::id()));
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

fn text(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

/// A run written from the hand-made state (its items as the run's
/// record, its names as `names.local.tsv`'s rows): `runs.tsv`,
/// `samples.tsv` and `summary.tsv` name none of the made-up processes;
/// `names.local.tsv` names each.
#[test]
fn run_files_name_no_process() {
    let dir = TempDir::new("names");
    let s = hand_state(std::process::id().wrapping_add(1), two_clients());
    let record = RunRecord {
        run: 1,
        build: "b".into(),
        flags: String::new(),
        items: s.items().into_iter().collect(),
    };
    let samples = vec![SampleRecord {
        run: 1,
        block: "paced:line".into(),
        row: "frame_wall".into(),
        value_us: Some(1.0),
        ..SampleRecord::default()
    }];
    let mut names = name_rows(1, "start", &s);
    names.extend(name_rows(1, "end", &s));
    write_run(&dir.0, record, samples, names, "125/3".into()).unwrap();
    for f in ["runs.tsv", "samples.tsv", "summary.tsv"] {
        let t = text(&dir.0.join(f));
        let n = MADE_UP.iter().filter(|m| t.contains(*m)).count();
        assert_eq!(n, 0, "{f} holds {n} made-up names");
    }
    let local = text(&dir.0.join("names.local.tsv"));
    for m in MADE_UP {
        assert!(local.contains(m), "names.local.tsv lacks {m}");
    }
}

/// The bare names in a state's `names()` (the frontmost application's
/// name, each client's name after `pid N, `), longer than two characters
/// (a shorter one would match by chance) and other than this process's
/// own executable name (the harness may name itself).
#[cfg(target_os = "macos")]
fn bare_names(s: &RunState) -> Vec<String> {
    let own = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let mut out = Vec::new();
    if let Ok(f) = &s.frontmost {
        out.push(f.name.clone());
    }
    if let Ok(list) = &s.gpu_clients {
        for c in list {
            if let Some((_, name)) = c.split_once(", ") {
                out.push(name.to_string());
            }
        }
    }
    out.retain(|n| n.chars().count() > 2 && *n != own);
    out
}

/// A real state: every name `names()` returns is absent from `items()`.
/// Nothing printed names a process; a failure reports counts.
#[cfg(target_os = "macos")]
#[test]
fn real_state_items_name_no_process() {
    let opts = spinext_timing::state::ReadOptions {
        gpu_samples: 1,
        gpu_interval: std::time::Duration::ZERO,
    };
    let s = std::thread::spawn(move || RunState::read(&opts))
        .join()
        .unwrap();
    let names = bare_names(&s);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let items = s.items();
    let n = mentions(&items, &refs);
    assert_eq!(
        n,
        0,
        "{n} of {} items hold one of {} process names",
        items.len(),
        names.len()
    );
    // The count item agrees with the list `names()` is made from.
    if let Ok(list) = &s.gpu_clients {
        assert_eq!(value(&items, "gpu_client_count"), list.len().to_string());
    }
}
