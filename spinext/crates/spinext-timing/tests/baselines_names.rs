// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `baselines` group's selection and block names (design/009 goal 6
//! and step t7, D-90).
//!
//! - Without the feature `baselines`: `--blocks baselines` and
//!   `--blocks baselines:<unit>` are refused with an error that says to
//!   build with `--features baselines`, for `run` and `app` alike.
//! - With it: the group gives the four `bench` units in order, each also
//!   by name, none in the default set; a unit's blocks are
//!   `baselines/<unit>/<renderer>-<frame>`, each renderer's `full` block
//!   in the order `vello_cpu-t1`, `vello_cpu-t8`, `vello_hybrid`,
//!   `vello`, then `vello`'s `retransform`: `vello_cpu` and
//!   `vello_hybrid` have no `retransform` block.

use spinext_timing::run::{parse_app_args, parse_run_args};
use spinext_timing::workloads::bench::BENCH_UNITS;
use spinext_timing::workloads::{BASELINES_UNITS, Unit};

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

/// The `baselines` units are the `bench` units' names under
/// `baselines:`, and none is in the default set.
#[test]
fn baselines_units_are_the_bench_units() {
    let names: Vec<String> = BASELINES_UNITS.iter().map(|u| u.name()).collect();
    let want: Vec<String> = BENCH_UNITS
        .iter()
        .map(|u| {
            let Unit::Bench(n) = u else { panic!() };
            format!("baselines:{n}")
        })
        .collect();
    assert_eq!(names, want);
    let d = parse_run_args(&args(&["--out", "d"])).unwrap();
    assert!(!d.units.iter().any(|u| matches!(u, Unit::Baselines(_))));
}

#[cfg(not(feature = "baselines"))]
mod without_feature {
    use super::*;

    /// The group and each unit by name are refused, naming the feature;
    /// a mistyped unit is refused too.
    #[test]
    fn the_group_needs_the_feature() {
        let mut asks = vec!["baselines".to_string()];
        asks.extend(BASELINES_UNITS.iter().map(|u| u.name()));
        asks.push("bench,baselines".to_string());
        for ask in &asks {
            let e = parse_run_args(&args(&["--out", "d", "--blocks", ask])).unwrap_err();
            assert!(e.contains("--features baselines"), "{ask}: {e:?}");
            let e = parse_app_args(&args(&["--out", "d", "--blocks", ask])).unwrap_err();
            assert!(e.contains("--features baselines"), "app {ask}: {e:?}");
        }
        assert!(parse_run_args(&args(&["--out", "d", "--blocks", "baselines:nosuch"])).is_err());
    }
}

#[cfg(feature = "baselines")]
mod with_feature {
    use super::*;
    use spinext_timing::workloads::baselines::{RENDERERS, baselines_blocks};

    /// `--blocks baselines` gives the four units in order; each unit by
    /// name gives itself; a unit not of the group is refused.
    #[test]
    fn the_group_selects_its_units() {
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "baselines"])).unwrap();
        assert_eq!(a.units, BASELINES_UNITS.to_vec());
        for u in BASELINES_UNITS {
            let one = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(one.units, vec![u]);
            let app = parse_app_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(app.run.units, vec![u]);
        }
        assert!(parse_run_args(&args(&["--out", "d", "--blocks", "baselines:nosuch"])).is_err());
        assert_eq!(
            RENDERERS,
            ["vello_cpu-t1", "vello_cpu-t8", "vello_hybrid", "vello"]
        );
    }

    /// A unit's blocks, by name and in order: every renderer's `full`,
    /// then the compute `vello`'s `retransform`; no `retransform` for
    /// `vello_cpu` or `vello_hybrid`.
    #[test]
    #[ignore = "t7b"]
    fn block_names_and_order() {
        for u in BASELINES_UNITS {
            let Unit::Baselines(unit) = u else { panic!() };
            let want: Vec<String> = [
                "vello_cpu-t1-full",
                "vello_cpu-t8-full",
                "vello_hybrid-full",
                "vello-full",
                "vello-retransform",
            ]
            .iter()
            .map(|b| format!("baselines/{unit}/{b}"))
            .collect();
            assert_eq!(baselines_blocks(unit), want, "{unit}");
            for r in ["vello_cpu-t1", "vello_cpu-t8", "vello_hybrid"] {
                let rt = format!("baselines/{unit}/{r}-retransform");
                assert!(!baselines_blocks(unit).contains(&rt), "{rt}");
            }
        }
    }
}
