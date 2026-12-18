// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the `damage` and `typing` units (design/010, "Measurement
//! plan", sp1): their names on the command line, the default set without
//! them, the 640 × 400 rectangle and the blocks' names (every host, no
//! GPU); and on macOS, that the typing steps are S2's as
//! `spinext/reports/s4-data/item1-render.tsv` (item 1) recorded them:
//! the same damage rectangles and instance count for every step timed.
//! The last needs the corpus's Noto Sans; without it the test prints a
//! `SKIPPED:` line and passes, unless `SPINEXT_REQUIRE_CORPUS` is set.
//!
//! Mutations, each run and restored:
//! - `--blocks typing` extending the damage units: caught by
//!   `unit_names_and_groups`.
//! - `window_damage` without the `+ 1` on x: caught by
//!   `window_damage_is_item_1s`.
//! - `typing_steps` taking step `step` in place of `step - 1` of the
//!   recording: caught by `typing_steps_are_item_1s`.

use spinext_timing::run::parse_run_args;
use spinext_timing::workloads::{
    DAMAGE_640X400, DAMAGE_STEP, DAMAGE_UNITS, TYPING_STEPS, TYPING_UNITS, Unit, retained_block,
    typing_subject, window_damage,
};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// `damage` and `typing` select their units in order; each unit name
/// selects itself; neither is in the default set.
#[test]
fn unit_names_and_groups() {
    let a = parse_run_args(&args(&["--out", "d", "--blocks", "damage,typing"])).unwrap();
    let want: Vec<Unit> = DAMAGE_UNITS.iter().chain(&TYPING_UNITS).copied().collect();
    assert_eq!(a.units, want);
    let a = parse_run_args(&args(&["--out", "d", "--blocks", "typing"])).unwrap();
    assert_eq!(a.units, TYPING_UNITS);
    let names: Vec<String> = want.iter().map(|u| u.name()).collect();
    assert_eq!(
        names,
        [
            "damage:glyph",
            "damage:glyph-rounded",
            "damage:line",
            "damage:line-rounded",
            "damage:paragraph",
            "damage:paragraph-rounded",
            "typing:glyph",
            "typing:line",
            "typing:paragraph",
        ]
    );
    for u in &want {
        let a = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
        assert_eq!(a.units, [*u]);
    }
    let default = parse_run_args(&args(&["--out", "d"])).unwrap();
    assert!(
        default
            .units
            .iter()
            .all(|u| !matches!(u, Unit::Damage(_) | Unit::Typing(_))),
        "the default set holds a damage or typing unit"
    );
}

/// The 640 × 400 rectangle is the timing programs' on the 1280 × 800
/// surface (`s4-timing.md`, "Terms": at (427, 267)), and the steps timed
/// are item 1's.
#[test]
fn window_damage_is_item_1s() {
    let [x0, y0, x1, y1] = window_damage(1280, 800);
    assert_eq!((x0, y0), (427, 267));
    assert_eq!((x1 - x0, y1 - y0), (640, 400));
    assert_eq!(TYPING_STEPS, [1, 15, 29]);
}

/// The blocks' names: the stage set's pattern, sampled and without
/// markers distinct, every subject distinct.
#[test]
fn block_names() {
    let mut names = Vec::new();
    for u in DAMAGE_UNITS {
        let Unit::Damage(s) = u else { unreachable!() };
        for sampled in [true, false] {
            names.push(retained_block(s, DAMAGE_640X400, sampled));
        }
    }
    for u in TYPING_UNITS {
        let Unit::Typing(g) = u else { unreachable!() };
        for step in TYPING_STEPS {
            for sampled in [true, false] {
                names.push(retained_block(
                    &typing_subject(g, step),
                    DAMAGE_STEP,
                    sampled,
                ));
            }
        }
    }
    assert_eq!(names.len(), 12 + 18);
    let mut unique = names.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), names.len());
    assert_eq!(names[0], "render/glyph/retained 640x400; b2b warm; sampled");
    assert_eq!(
        names[13],
        "render/typing-glyph-step1/retained step damage; b2b warm; no markers"
    );
    assert!(names.iter().all(|n| !n.contains('\t')));
}

/// Every typing step the units time has item 1's damage rectangles and
/// instance count, read from item 1's committed file (its T16 `metal`
/// rows).
#[cfg(target_os = "macos")]
#[test]
fn typing_steps_are_item_1s() {
    use spinext_timing::workloads::{damage_rects_text, typing_steps};

    if spinext_testkit::multiapp::noto_sans().is_none() {
        assert!(
            std::env::var_os("SPINEXT_REQUIRE_CORPUS").is_none(),
            "SPINEXT_REQUIRE_CORPUS is set and the corpus has no Noto Sans"
        );
        println!("SKIPPED: typing_steps_are_item_1s: the corpus has no Noto Sans");
        return;
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reports/s4-data/item1-render.tsv");
    let text = std::fs::read_to_string(&path).expect("item 1's file");
    // (scene, damage rects, instances) of the T16 rows.
    let mut item1 = std::collections::BTreeMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() > 5 && f[2] == "16" && f[1].starts_with("typing-") {
            item1.insert(f[1].to_string(), (f[4].to_string(), f[5].to_string()));
        }
    }
    let mut checked = 0;
    for u in TYPING_UNITS {
        let Unit::Typing(g) = u else { unreachable!() };
        let steps = typing_steps(g).expect("the typing steps");
        assert_eq!(steps.len(), TYPING_STEPS.len());
        for (&step, desc) in TYPING_STEPS.iter().zip(&steps) {
            let subject = typing_subject(g, step);
            let (rects, instances) = item1
                .get(&subject)
                .unwrap_or_else(|| panic!("{subject}: not in item 1's file"));
            assert_eq!(
                &damage_rects_text(&desc.frame.damage),
                rects,
                "{subject}: damage"
            );
            assert_eq!(
                &desc.frame.instances.len().to_string(),
                instances,
                "{subject}: instances"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 9);
}
