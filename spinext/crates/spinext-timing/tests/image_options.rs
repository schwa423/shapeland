// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The options that time images (design/024 predictions 4 and 9), every
//! host, no GPU: `run`'s `--image-form`, `--bench-markers` and `--cover`,
//! the group `image-cover`, what a run's `params` item says of them, and
//! `compare` passing them on. What the blocks draw is tested beside them, in
//! `workloads/bench_blocks.rs` and `workloads/image_cover.rs`.

use spinext_timing::compare::{CompareArgs, CompareCmd, parse_compare_args};
use spinext_timing::run::{RunArgs, params_item, parse_run_args};
use spinext_timing::workloads::bench::{BENCH_UNITS, BenchKind, Cover, image_cover_block};
use spinext_timing::workloads::{IMAGE_COVER_UNITS, Params, STAGE_UNITS, Unit};

/// The arguments `line` splits into at spaces.
fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(String::from).collect()
}

fn parse(line: &str) -> Result<RunArgs, String> {
    parse_run_args(&args(&format!("--out d {line}")))
}

fn parsed(line: &str) -> RunArgs {
    parse(line).unwrap_or_else(|e| panic!("{line}: {e}"))
}

fn compared(line: &str) -> Result<CompareArgs, String> {
    match parse_compare_args(&args(&format!("a b --out d {line}")))? {
        CompareCmd::Run(c) => Ok(c),
        other => panic!("{line}: {other:?}"),
    }
}

/// Without the new options a run's parameters are the defaults, and its
/// `params` item the string it was, so its tables' headers are too.
///
/// Catches: an option on by default, or written when not asked for.
#[test]
fn a_run_without_the_options_is_what_it_was() {
    let p = parsed("--blocks bench,stages,image-cover").params;
    assert_eq!(p, Params::default());
    assert_eq!(
        (p.image_form, p.bench_markers, p.cover),
        (false, false, None)
    );
    let today = "size 1280x800 tile 16 period_ns 8333333 samples 31 paced_frames 241 warmup 120 \
                 probe_every 30 probe_factor 1";
    assert_eq!(params_item(&p), today);
    let only = parsed("--blocks bench --bench-only zoom").params;
    assert!(!only.bench_markers);
    assert_eq!(params_item(&only), format!("{today} bench_only zoom"));
}

/// Each option is in the run's `params` item, after today's items.
///
/// Catches: an option left out, which would leave two unlike runs with one
/// `params`.
#[test]
fn the_params_item_names_the_options() {
    let item = |line: &str| params_item(&parsed(line).params);
    let today = params_item(&Params::default());
    assert_eq!(
        item("--blocks bench,render:glyph --image-form"),
        format!("{today} image_form on")
    );
    assert_eq!(
        item("--image-form --bench-markers --bench-only move --blocks bench"),
        format!("{today} bench_only move bench_markers on image_form on")
    );
    for c in Cover::ALL {
        assert_eq!(
            item(&format!("--blocks image-cover --cover {}", c.name())),
            format!("{today} cover {}", c.name())
        );
    }
}

/// `--image-form` goes with the units of `stages` and `bench`, in any order
/// of the arguments, and is refused, naming the unit, with any other: such a
/// run would say `image_form on` of frames drawn with the plain form.
///
/// Catches: the default blocks accepted; `image-cover` accepted; the check
/// made before `--blocks` is read.
#[test]
fn the_image_form_is_refused_where_nothing_takes_it() {
    for line in [
        "--image-form --blocks bench",
        "--blocks stages --image-form",
        "--blocks bench:paris-1280x800,render:glyph --image-form",
    ] {
        assert!(parsed(line).params.image_form, "{line}");
    }
    assert!(STAGE_UNITS.iter().all(|u| u.takes_image_form()));
    assert!(BENCH_UNITS.iter().all(|u| u.takes_image_form()));
    for (line, unit) in [
        ("--image-form", "paced:glyph"),
        ("--image-form --blocks bench,damage", "damage:glyph"),
        (
            "--image-form --blocks bench-tiles",
            "bench-tiles:tiger-1280x800",
        ),
        (
            "--image-form --blocks image-cover",
            "image-cover:paris-1280x800",
        ),
    ] {
        let e = parse(line).unwrap_err();
        assert!(e.contains(unit), "{line}: {e}");
    }
}

/// `--bench-markers` needs `--bench-only`, before or after it.
///
/// Catches: accepted alone, where it changes nothing.
#[test]
fn the_markers_need_one_kind() {
    for line in [
        "--blocks bench --bench-only move --bench-markers",
        "--bench-markers --blocks bench --bench-only move",
    ] {
        let p = parsed(line).params;
        assert_eq!(
            (p.bench_only, p.bench_markers),
            (Some(BenchKind::Move), true)
        );
    }
    let e = parse("--blocks bench --bench-markers").unwrap_err();
    assert!(e.contains("--bench-only"), "{e}");
}

/// The units and their names; the group and each name select them; no
/// default set and no other group has one; the three covers by name.
///
/// Catches: a unit in the default run; a group left out of `--blocks`.
#[test]
fn the_image_cover_group() {
    let names = ["image-cover:paris-1280x800", "image-cover:paris-2048x2048"];
    assert_eq!(IMAGE_COVER_UNITS.map(Unit::name), names);
    assert_eq!(parsed("--blocks image-cover").units, IMAGE_COVER_UNITS);
    for u in IMAGE_COVER_UNITS {
        assert_eq!(parsed(&format!("--blocks {}", u.name())).units, [u]);
        for line in ["", "--blocks stages,paced,b2b,prepare,bench,bench-paced"] {
            assert!(!parsed(line).units.contains(&u), "{line}");
        }
    }
    assert!(parse("--blocks image-cover:tiger-1280x800").is_err());

    let cover = |line: &str| parsed(&format!("--blocks image-cover {line}")).params.cover;
    assert_eq!(cover(""), None);
    assert_eq!(cover("--cover fill"), Some(Cover::Fill));
    assert_eq!(cover("--cover image"), Some(Cover::Image));
    assert_eq!(cover("--cover fill-image-form"), Some(Cover::FillImageForm));
    assert_eq!(cover("--cover fill --cover image"), Some(Cover::Image));
    assert!(parse("--blocks image-cover --cover photo").is_err());
    assert!(parse("--blocks image-cover --cover").is_err());
    let e = parse("--blocks bench --cover image").unwrap_err();
    assert!(e.contains("image-cover"), "{e}");

    // One name for every cover: `compare` pairs rows by it.
    assert_eq!(
        image_cover_block("paris", (2048, 2048)),
        "image-cover/paris-2048x2048/move; covered; metal in place; b2b warm; sampled"
    );
}

/// The comparisons of design/024's predictions 4 and 9 as `compare` takes
/// them: an option for B alone, and the switches given to both builds.
///
/// Catches: a shared switch taking the next argument as its value.
#[test]
fn compare_passes_the_options_on() {
    let c = compared(
        "--runs 16 --blocks bench,render:glyph --bench-only move --bench-markers \
         --b-arg --image-form",
    )
    .unwrap();
    assert_eq!(
        c.run_args,
        args("--blocks bench,render:glyph --bench-only move --bench-markers")
    );
    assert_eq!(c.b_args, args("--image-form"));

    let c = compared("--bench-markers --bench-only zoom --blocks bench --runs 16").unwrap();
    assert_eq!(
        c.run_args,
        args("--bench-markers --bench-only zoom --blocks bench")
    );
    assert_eq!(c.runs, 16);

    let c = compared("--image-form --blocks bench").unwrap();
    assert_eq!(c.run_args, args("--image-form --blocks bench"));

    let c = compared("--blocks image-cover --b-arg --cover --b-arg image").unwrap();
    assert_eq!(c.run_args, args("--blocks image-cover"));
    assert_eq!(c.b_args, args("--cover image"));

    // Refused before anything runs, for either build.
    assert!(compared("--blocks image-cover --b-arg --image-form").is_err());
    assert!(compared("--blocks bench --cover image").is_err());
}
