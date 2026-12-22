// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The run's tracer, item, flag and refusal (design/021 sections 3 and
//! 7).

use crate::checksum::Checksum;
use crate::trace::session::{Tracer, check_directory, is_traced, trace_item};
use crate::tsv::RunRecord;
use crate::workloads::Params;

fn run(run: u32, flags: &str) -> RunRecord {
    RunRecord {
        run,
        build: "made-up".into(),
        flags: flags.into(),
        items: Default::default(),
    }
}

/// `traced` is a word of the flags, not a part of one.
#[test]
#[ignore = "t1"]
fn traced_is_a_word_of_the_flags() {
    assert!(is_traced(&run(1, "command-line busy-loop traced")));
    assert!(is_traced(&run(1, "traced")));
    assert!(!is_traced(&run(1, "command-line untraced")));
    assert!(!is_traced(&run(1, "")));
}

/// A run and the directory's earlier runs agree in the flag, or the run
/// is refused, both ways; an empty directory takes either.
#[test]
#[ignore = "t1"]
fn a_directory_does_not_mix_traced_runs() {
    let plain = [run(1, "command-line"), run(2, "command-line busy-loop")];
    let traced = [run(1, "command-line traced")];
    assert_eq!(check_directory(&[], true), Ok(()));
    assert_eq!(check_directory(&[], false), Ok(()));
    assert_eq!(check_directory(&plain, false), Ok(()));
    assert_eq!(check_directory(&traced, true), Ok(()));
    for (earlier, flag) in [(&plain[..], true), (&traced[..], false)] {
        let e = check_directory(earlier, flag).expect_err("refused");
        assert!(e.contains("traced"), "{e}");
    }
    let mixed = [run(1, "traced"), run(2, "")];
    assert!(check_directory(&mixed, true).is_err());
    assert!(check_directory(&mixed, false).is_err());
}

/// The item with a file and, for `--trace-discard`, without.
#[test]
#[ignore = "t1"]
fn the_trace_item() {
    let mut c = Checksum {
        sha256: Some("ab12".into()),
        bytes: 4567,
    };
    assert_eq!(
        trace_item(62, 3, Some(&c)),
        "events 62 dropped 3 bytes 4567 sha256 ab12"
    );
    c.sha256 = None;
    assert_eq!(
        trace_item(62, 0, Some(&c)),
        "events 62 dropped 0 bytes 4567 sha256 -"
    );
    assert_eq!(trace_item(62, 0, None), "events 62 dropped 0");
}

/// Without either option there is no session: another can start.
#[test]
fn no_session_without_an_option() {
    let t = Tracer::start(&Params::default()).unwrap();
    assert!(t.is_none());
}

/// A tracer records only between `record(true)` and `record(false)`,
/// each block's events are its own, and what a full buffer dropped is
/// counted over the run.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "t1"]
fn a_tracer_drains_each_block() {
    if !super::alone("trace::tests::session::a_tracer_drains_each_block") {
        return;
    }
    let _lock = spinext_trace::test_lock();
    let params = Params {
        trace: crate::trace::TraceMode::Discard,
        trace_events: 4,
        ..Params::default()
    };
    let mut t = Tracer::start(&params).unwrap().expect("a tracer");
    for (name, sites) in [("one", 2), ("two", 7)] {
        {
            spinext_trace::scope!("warm_up");
        }
        t.record(true);
        for _ in 0..sites {
            spinext_trace::scope!("site");
        }
        t.record(false);
        {
            spinext_trace::scope!("probe");
        }
        t.end_block(name);
    }
    let blocks: Vec<_> = t
        .blocks
        .iter()
        .map(|b| (b.name.as_str(), b.tracks[0].slices.len()))
        .collect();
    assert_eq!(blocks, [("one", 2), ("two", 4)]);
    assert!(t.blocks.iter().all(|b| b.tracks.len() == 1
        && b.tracks[0].name == "measure"
        && b.tracks[0].slices.iter().all(|s| s.name == "site")));
    assert_eq!((t.events, t.dropped), (6, 3));
}
