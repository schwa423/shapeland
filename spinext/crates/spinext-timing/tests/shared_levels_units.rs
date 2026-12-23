// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `shared-levels` blocks' pure parts (design/027 section 5, step
//! s2), every host:
//!
//! - `units`: the two units, Tiger and Paris at 1280 × 800, their names,
//!   what `--blocks` selects.
//! - `opt_in`: neither unit in the default set, nor under any other
//!   group's name; `bench-second`'s units unchanged.
//! - `the_setting_is_off`: the group's constant, `None` in step s2. Step
//!   s3 changes the constant and this case, and nothing else here.
//! - `blocks`: the four kinds in order, the blocks' names.
//! - `plans`, `views`: each kind's definition.

use std::collections::BTreeSet;

use spinext_timing::demo::view::View;
use spinext_timing::run::parse_run_args;
use spinext_timing::workloads::bench::{
    BenchKind, bench_second_block, crossing_views, scripted_views, second_kinds_of,
};
use spinext_timing::workloads::shared_levels::{
    SHARED_LEVELS_CAP, SharedKind, shared_levels_block, shared_views,
};
use spinext_timing::workloads::{BENCH_SECOND_UNITS, SHARED_LEVELS_UNITS, Unit};

const DIMS: (u32, u32) = (1280, 800);

fn units_of(args: &[&str]) -> Vec<Unit> {
    parse_run_args(&args.iter().map(|v| v.to_string()).collect::<Vec<_>>())
        .unwrap_or_else(|e| panic!("{args:?}: {e}"))
        .units
}

/// Mutations caught: 2048 × 2048 units, a unit left out, a unit not found
/// by its name.
#[test]
fn units() {
    let [tiger, paris] = SHARED_LEVELS_UNITS;
    assert_eq!(tiger, Unit::SharedLevels("tiger-1280x800"));
    assert_eq!(paris, Unit::SharedLevels("paris-1280x800"));
    assert_eq!(tiger.name(), "shared-levels:tiger-1280x800");
    assert_eq!(paris.name(), "shared-levels:paris-1280x800");
    let group = ["--out", "d", "--blocks", "shared-levels"];
    assert_eq!(units_of(&group), [tiger, paris]);
    for u in SHARED_LEVELS_UNITS {
        assert_eq!(units_of(&["--out", "d", "--blocks", &u.name()]), [u]);
    }
    let both = ["--out", "d", "--blocks", "shared-levels,bench-second"];
    let mut want = SHARED_LEVELS_UNITS.to_vec();
    want.extend(BENCH_SECOND_UNITS);
    assert_eq!(units_of(&both), want);
    let args = ["--out", "d", "--blocks", "shared-levels:tiger-2048x2048"];
    assert!(parse_run_args(&args.map(String::from)).is_err());
}

/// Mutations caught: the units added to the default set or to a group.
#[test]
fn opt_in() {
    let ours = |units: Vec<Unit>| units.iter().any(|u| SHARED_LEVELS_UNITS.contains(u));
    assert!(!ours(units_of(&["--out", "d"])), "the default set");
    for group in [
        "stages",
        "paced",
        "b2b",
        "prepare",
        "damage",
        "typing",
        "bench",
        "churn",
        "xform",
        "flat",
        "flat-frame",
        "flat-bench",
        "bench-tiles",
        "flat-frame-metal",
        "flat-frame-chains",
        "flat-frame-gpu",
        "bench-second",
        "flush-apart",
        "bench-paced",
    ] {
        assert!(
            !ours(units_of(&["--out", "d", "--blocks", group])),
            "{group}"
        );
    }
    let second = ["--out", "d", "--blocks", "bench-second"];
    assert_eq!(units_of(&second), BENCH_SECOND_UNITS);
}

/// Mutations caught: the setting on in s2, so that `compare s2 s3` would
/// compare two equal builds.
#[test]
fn the_setting_is_off() {
    assert_eq!(SHARED_LEVELS_CAP, None);
}

/// Mutations caught: another order, a kind left out, a name that is
/// `bench-second`'s or lacks the size, two blocks of one name.
#[test]
#[ignore = "sl2"]
fn blocks() {
    let names = SharedKind::ALL.map(SharedKind::name);
    assert_eq!(names, ["in-cold", "out-cold", "out-seen", "zoom"]);
    let mut all = BTreeSet::new();
    for scene in ["tiger", "paris"] {
        for kind in SharedKind::ALL {
            let name = shared_levels_block(scene, DIMS, kind);
            assert_eq!(
                name,
                format!(
                    "shared-levels/{scene}-1280x800/{}; metal in place; b2b warm; no markers",
                    kind.name()
                )
            );
            for theirs in second_kinds_of(scene) {
                assert_ne!(name, bench_second_block(scene, DIMS, theirs));
            }
            all.insert(name);
        }
    }
    assert_eq!(all.len(), 8, "distinct names");
    assert_eq!(
        shared_levels_block("paris", (640, 480), SharedKind::Zoom),
        "shared-levels/paris-640x480/zoom; metal in place; b2b warm; no markers"
    );
}

/// The set-up's views and the timed one, as indices into [A, B].
///
/// Mutations caught: `out-seen` set up as `out-cold` (B alone) or as
/// `in-cold`; a kind timing its set-up's last view; a set-up on `zoom`.
#[test]
#[ignore = "sl2"]
fn plans() {
    assert_eq!(SharedKind::InCold.plan(), Some((&[0][..], 1)));
    assert_eq!(SharedKind::OutCold.plan(), Some((&[1][..], 0)));
    assert_eq!(SharedKind::OutSeen.plan(), Some((&[0, 1][..], 0)));
    assert_eq!(SharedKind::Zoom.plan(), None);
}

/// Mutations caught: `zoom` on the crossing's views, or a crossing kind on
/// `zoom`'s.
#[test]
#[ignore = "sl2"]
fn views() {
    for rect in [[0.0, 0.0, 200.0, 200.0], [0.0, 0.0, 1100.0, 1062.0]] {
        let home = View::home(rect, DIMS).unwrap();
        let crossing = crossing_views(home, DIMS).unwrap();
        let zoom = scripted_views(BenchKind::Zoom, home, DIMS).unwrap();
        assert_ne!(crossing, zoom);
        for kind in SharedKind::ALL {
            let want = match kind {
                SharedKind::Zoom => zoom,
                _ => crossing,
            };
            assert_eq!(shared_views(kind, home, DIMS), Some(want), "{kind:?}");
        }
    }
}
