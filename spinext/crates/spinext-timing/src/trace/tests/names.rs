// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sites and `spinext/TRACE.md` (design/021 section 5, "Names").

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::trace::names::{COUNTER_TRACK, Row, rows, site_names};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn trace_md() -> Vec<Row> {
    rows(&std::fs::read_to_string(root().join("spinext/TRACE.md")).unwrap()).unwrap()
}

/// The scan: bare and by path, any delimiter, over line ends; not in
/// comments (nested ones too), strings, raw strings, or behind another
/// name; a name that is not a literal is an error.
#[test]
#[ignore = "t1"]
fn the_scan_finds_the_macros_literals() {
    let text = r##"
        // scope!("in_a_comment")
        /* span!("in /* a nested */ one") */
        fn f<'a>(c: char, s: &'a str) {
            scope!("one", items = n);
            let q = '"'; let e = '\'';
            let mut s = spinext_trace::span!(
                "two",
                items = s.len(),
            );
            let t = "scope!(\"in_a_string\")";
            let r = r#"span!("in_a_raw_string")"#;
            { spinext_trace::scope!{"three"} }
            my_scope!("another_macro");
            wingspan!("another_too");
        }
    "##;
    let want = ["one", "three", "two"].map(String::from);
    assert_eq!(site_names(text).unwrap(), BTreeSet::from(want));
    assert_eq!(site_names("fn f() {}").unwrap(), BTreeSet::new());
    assert!(site_names("scope!(NAME)").is_err());
    assert!(site_names("span!(concat!(\"a\", \"b\"))").is_err());
}

/// The rows of `TRACE.md`'s tables, other tables and text apart.
#[test]
#[ignore = "t1"]
fn the_rows_of_the_file() {
    let md = "# Title\n\n| Other | Table |\n|---|---|\n| `a` | b |\n\n        | Crate | Track | Path | Arguments |\n|---|---|---|---|\n        | `timing` | `measure` | `frame/build` | - |\n        | `timing` | `measure` | `frame` | `sample`, `host_wall_us` |\n\nText.\n";
    let got = rows(md).unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(
        (got[0].path.as_str(), got[0].name()),
        ("frame/build", "build")
    );
    assert!(got[0].args.is_empty());
    assert_eq!(got[1].args, ["sample", "host_wall_us"]);
    let bad = md.replace("| - |", "|");
    assert!(rows(&bad).is_err(), "three cells");
    let bad = md.replace("`frame/build`", "frame/build");
    assert!(rows(&bad).is_err(), "no backquotes");
}

/// Section 5's rows that t1a builds, each once: its paths and arguments
/// (`wait` without `items`: it has no loop).
#[test]
#[ignore = "t1"]
fn trace_md_lists_t1as_rows() {
    let mut got: Vec<_> = trace_md()
        .into_iter()
        .map(|r| (r.cat, r.track, r.path, r.args.join(" ")))
        .filter(|r| r.0 == "timing")
        .collect();
    got.sort();
    let full = "frame/build/full";
    let mut want: Vec<_> = [
        ("frame".into(), "sample host_wall_us host_cpu_us"),
        ("frame/build".into(), ""),
        ("frame/build/shift".into(), "items"),
        (full.into(), "instances culled clipped"),
        (format!("{full}/resolve"), ""),
        (format!("{full}/place_instances"), "items"),
        (format!("{full}/place_groups"), "items"),
        (
            format!("{full}/commit"),
            "prepared segments placed uploaded",
        ),
        (format!("{full}/commit/layer_commit"), ""),
        (format!("{full}/commit/release_due"), ""),
        (format!("{full}/assemble"), "items"),
        ("frame/render_call".into(), ""),
        ("frame/wait".into(), ""),
        ("frame/release".into(), "items"),
    ]
    .map(|(p, a): (String, _)| {
        (
            "timing".to_string(),
            "measure".to_string(),
            p,
            a.to_string(),
        )
    })
    .into();
    for c in ["rasters_held", "flats_held", "flat_bytes_held"] {
        want.push(("timing".into(), COUNTER_TRACK.into(), c.into(), "".into()));
    }
    want.sort();
    assert_eq!(got, want);
}

/// Names are lower-case, unique along a path, each path's parent has a
/// row, and no row is there twice.
#[test]
#[ignore = "t1"]
fn trace_mds_names_are_lower_case_and_unique_along_a_path() {
    let rows = trace_md();
    let mut seen = BTreeSet::new();
    for r in &rows {
        assert!(seen.insert((&r.track, &r.path)), "twice: {}", r.path);
        let names: Vec<&str> = r.path.split('/').collect();
        let distinct: BTreeSet<_> = names.iter().collect();
        assert_eq!(distinct.len(), names.len(), "a name twice in {}", r.path);
        for n in names.into_iter().chain(r.args.iter().map(String::as_str)) {
            let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
            assert!(!n.is_empty() && n.bytes().all(plain), "{n:?}");
        }
        if let Some((parent, _)) = r.path.rsplit_once('/') {
            let there = rows.iter().any(|p| p.track == r.track && p.path == parent);
            assert!(there, "no row {parent}");
        }
    }
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The literals of every `scope!` and `span!` in the sources of each
/// crate that depends on `spinext-trace` are `TRACE.md`'s names for that
/// crate, both ways; and `TRACE.md` names no other crate. The sources are
/// `src/` less files under a `tests` directory or named `tests.rs`, and
/// less `src/trace/cost.rs` (whose sites are measured, not traced). A
/// crate with no site and no row passes.
#[test]
#[ignore = "t1"]
fn the_sites_are_trace_mds() {
    let mut rows: Vec<Row> = trace_md();
    rows.retain(|r| r.track != COUNTER_TRACK);
    let mut cats = BTreeSet::new();
    for e in std::fs::read_dir(root().join("spinext/crates")).unwrap() {
        let dir = e.unwrap().path();
        let Ok(manifest) = std::fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        let depends = manifest
            .lines()
            .any(|l| l.trim().starts_with("spinext-trace"));
        if !depends {
            continue;
        }
        let name = dir.file_name().unwrap().to_str().unwrap().to_string();
        let cat = name.strip_prefix("spinext-").unwrap_or(&name).to_string();
        let mut files = Vec::new();
        sources(&dir.join("src"), &mut files);
        let mut found = BTreeSet::new();
        for f in files {
            let of = f.strip_prefix(&dir).unwrap();
            let test = of.iter().any(|c| c == "tests" || c == "tests.rs");
            if test || of == Path::new("src/trace/cost.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&f).unwrap();
            let names = site_names(&text).unwrap_or_else(|e| panic!("{}: {e}", of.display()));
            found.extend(names);
        }
        let listed: BTreeSet<String> = rows
            .iter()
            .filter(|r| r.cat == cat)
            .map(|r| r.name().to_string())
            .collect();
        assert_eq!(found, listed, "the sites of {name}, and TRACE.md's");
        cats.insert(cat);
    }
    assert!(cats.contains("timing"));
    let stray: Vec<_> = rows.iter().filter(|r| !cats.contains(&r.cat)).collect();
    assert!(stray.is_empty(), "rows of no crate with sites: {stray:?}");
}
