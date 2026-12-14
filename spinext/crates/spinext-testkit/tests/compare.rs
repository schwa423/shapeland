// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The comparison tools on hand-made targets.

use spinext_core::{Color, SurfaceSize, Target};
use spinext_testkit::compare::{
    EDGE_TOLERANCE, Exceptions, INTERIOR_TOLERANCE, Image, MAX_BAD_PER_MILLE, Outcome,
    compare_exact, compare_tolerant, dump_images,
};

const GREY: Color = Color::new(100, 100, 100, 200);

fn grey(w: u32, h: u32) -> Target {
    Target::filled(SurfaceSize::new(w, h), GREY)
}

/// `base` with the red channel of pixel (x, y) raised by `by`.
fn nudged(base: &Target, x: u32, y: u32, by: u8) -> Target {
    let mut t = base.clone();
    let mut c = t.pixel(x, y);
    c.r += by;
    t.set_pixel(x, y, c);
    t
}

#[test]
fn exact_identical() {
    let a = grey(5, 4);
    let c = compare_exact(&a, &a.clone());
    assert!(c.equal());
    assert_eq!(c.differing, 0);
    assert_eq!(c.first, None);
}

#[test]
fn exact_one_pixel_different() {
    let a = grey(5, 4);
    let b = nudged(&a, 3, 2, 1);
    let c = compare_exact(&b, &a);
    assert!(!c.equal());
    assert_eq!(c.differing, 1);
    let d = c.first.unwrap();
    assert_eq!((d.x, d.y), (3, 2));
    assert_eq!(d.actual, [101, 100, 100, 200]);
    assert_eq!(d.expected, [100, 100, 100, 200]);
    assert!(c.to_string().contains("pixel (3, 2)"), "{c}");
}

#[test]
fn exact_first_difference_is_row_major() {
    let a = grey(5, 4);
    let b = nudged(&nudged(&a, 4, 1, 9), 0, 3, 9);
    let b = nudged(&b, 1, 1, 2);
    let c = compare_exact(&b, &a);
    assert_eq!(c.differing, 3);
    assert_eq!(c.first.map(|d| (d.x, d.y)), Some((1, 1)));
}

#[test]
fn exact_size_mismatch() {
    let c = compare_exact(&grey(5, 4), &grey(4, 5));
    assert!(!c.equal());
    assert_eq!(c.size_mismatch, Some(((5, 4), (4, 5))));
}

#[test]
fn tolerant_interior_threshold() {
    // A 1000-pixel surface of one colour: every pixel is interior.
    let reference = grey(40, 25);
    let within = nudged(&reference, 20, 10, INTERIOR_TOLERANCE);
    let c = compare_tolerant(&within, &reference);
    assert_eq!(c.bad(), 0);
    assert_eq!(c.max_difference, INTERIOR_TOLERANCE);
    assert!(c.passes());

    let beyond = nudged(&reference, 20, 10, INTERIOR_TOLERANCE + 1);
    let c = compare_tolerant(&beyond, &reference);
    assert_eq!((c.bad_interior, c.bad_edge), (1, 0));
    assert_eq!(c.max_difference, INTERIOR_TOLERANCE + 1);
    assert_eq!(c.max_at.map(|d| (d.x, d.y)), Some((20, 10)));
}

#[test]
fn tolerant_edge_threshold() {
    // A reference with one different pixel makes its neighbourhood an
    // edge; pixels next to it get the edge tolerance.
    let mut reference = grey(40, 25);
    reference.set_pixel(10, 10, Color::new(0, 0, 0, 255));
    let within = nudged(&reference, 11, 10, EDGE_TOLERANCE);
    let c = compare_tolerant(&within, &reference);
    assert_eq!(c.bad(), 0, "{c}");
    let beyond = nudged(&reference, 11, 10, EDGE_TOLERANCE + 1);
    let c = compare_tolerant(&beyond, &reference);
    assert_eq!((c.bad_interior, c.bad_edge), (0, 1));
    // Two pixels away the neighbourhood is one colour again.
    let far = nudged(&reference, 12, 10, INTERIOR_TOLERANCE + 1);
    let c = compare_tolerant(&far, &reference);
    assert_eq!((c.bad_interior, c.bad_edge), (1, 0));
    // The neighbourhood is clipped at the surface's border: a corner of
    // a one-colour image is interior.
    let corner = nudged(&reference, 0, 0, INTERIOR_TOLERANCE + 1);
    assert_eq!(compare_tolerant(&corner, &reference).bad_interior, 1);
}

#[test]
fn tolerant_bad_pixel_limit_on_both_sides() {
    // 1000 pixels: at most 2 may be bad.
    assert_eq!(MAX_BAD_PER_MILLE, 2);
    let reference = grey(40, 25);
    let mut actual = reference.clone();
    for k in 0..MAX_BAD_PER_MILLE as u32 {
        actual = nudged(&actual, 5 * k, 3, 50);
    }
    let c = compare_tolerant(&actual, &reference);
    assert_eq!(c.bad(), 2);
    assert!(c.passes(), "{c}");
    let actual = nudged(&actual, 30, 20, 50);
    let c = compare_tolerant(&actual, &reference);
    assert_eq!(c.bad(), 3);
    assert!(!c.passes(), "{c}");
    assert_eq!(c.pixels, 1000);
}

#[test]
fn tolerant_size_mismatch_fails() {
    let c = compare_tolerant(&grey(3, 3), &grey(3, 4));
    assert!(!c.passes());
}

#[test]
fn exceptions_parser() {
    let text = "\
# header comment
   # indented comment

structure/style/a.svg  resvg dithers this gradient differently
shapes/b.svg\tstroke join differs at one pixel
";
    let e = Exceptions::parse(text).unwrap();
    assert_eq!(e.len(), 2);
    assert_eq!(
        e.reason("structure/style/a.svg"),
        Some("resvg dithers this gradient differently")
    );
    assert_eq!(
        e.reason("shapes/b.svg"),
        Some("stroke join differs at one pixel")
    );
    assert_eq!(e.reason("shapes/c.svg"), None);
    assert_eq!(e.outcome("shapes/c.svg", true), Outcome::Passed);
    assert_eq!(e.outcome("shapes/b.svg", true), Outcome::UnexpectedPass);
    assert_eq!(
        e.outcome("shapes/b.svg", false),
        Outcome::Excepted("stroke join differs at one pixel".to_owned())
    );
    assert_eq!(e.outcome("shapes/c.svg", false), Outcome::Failed);

    let missing = Exceptions::parse("# c\nshapes/a.svg\n").unwrap_err();
    assert_eq!(missing.line, 2);
    let blank_reason = Exceptions::parse("shapes/a.svg    \n").unwrap_err();
    assert_eq!(blank_reason.line, 1);
    let twice = Exceptions::parse("a.svg one\nb.svg two\na.svg three\n").unwrap_err();
    assert_eq!(twice.line, 3);
    assert!(Exceptions::parse("").unwrap().is_empty());
}

#[test]
fn exceptions_list_their_paths_in_order() {
    let e = Exceptions::parse("# c\nshapes/b.svg two\n\nshapes/a.svg one\n").unwrap();
    assert_eq!(
        e.paths().collect::<Vec<_>>(),
        vec!["shapes/a.svg", "shapes/b.svg"]
    );
    assert_eq!(Exceptions::parse("").unwrap().paths().count(), 0);
}

#[test]
fn committed_exceptions_file_lists_the_approved_entries() {
    let e = Exceptions::load().expect("corpus-exceptions.txt parses");
    // Pinned so that adding or removing an exception fails this test and
    // is noticed: each change is Josh's decision (design/003-spinext.md,
    // "When the run stops and asks"). The evidence for each group of
    // entries is in research/spinext-corpus-failures.md. The list is in
    // byte order, the order `paths()` yields.
    const APPROVED: [&str; 52] = [
        "painting/context/in-marker.svg",
        "painting/context/in-nested-marker.svg",
        "painting/context/in-nested-use-and-marker.svg",
        "painting/context/in-nested-use.svg",
        "painting/context/in-use.svg",
        "painting/marker/marker-on-circle.svg",
        "painting/marker/marker-on-line.svg",
        "painting/marker/marker-on-polygon.svg",
        "painting/marker/orient=auto-on-M-C-C-2.svg",
        "painting/marker/orient=auto-on-M-C-C-4.svg",
        "painting/marker/orient=auto-on-M-C-C-5.svg",
        "painting/marker/orient=auto-on-M-C-C-with-coincident-control-points.svg",
        "painting/marker/orient=auto-on-M-C-L.svg",
        "painting/marker/orient=auto-on-M-L-C.svg",
        "painting/marker/orient=auto-on-M-L-Z.svg",
        "painting/stroke-dasharray/comma-ws-separator.svg",
        "painting/stroke-dasharray/em-units.svg",
        "painting/stroke-dasharray/even-count.svg",
        "painting/stroke-dasharray/mm-units.svg",
        "painting/stroke-dasharray/odd-count.svg",
        "painting/stroke-dasharray/on-a-circle.svg",
        "painting/stroke-dasharray/percent-units.svg",
        "painting/stroke-dasharray/ws-separator.svg",
        "painting/stroke-dashoffset/default.svg",
        "painting/stroke-dashoffset/em-units.svg",
        "painting/stroke-dashoffset/mm-units.svg",
        "painting/stroke-dashoffset/negative-value.svg",
        "painting/stroke-dashoffset/percent-units.svg",
        "painting/stroke-dashoffset/px-units.svg",
        "painting/stroke/line-as-curve-1.svg",
        "painting/stroke/line-as-curve-2.svg",
        "shapes/line/no-x1-and-y1-coordinates.svg",
        "shapes/line/no-x1-coordinate.svg",
        "shapes/line/no-x2-and-y2-coordinates.svg",
        "shapes/line/no-y1-coordinate.svg",
        "shapes/line/simple-case.svg",
        "shapes/path/M-A-s.svg",
        "shapes/path/M-C-S.svg",
        "shapes/path/M-C.svg",
        "shapes/path/invalid-transform.svg",
        "shapes/polygon/ignore-odd-points.svg",
        "shapes/polygon/simple-case.svg",
        "shapes/polygon/stop-processing-on-invalid-data.svg",
        "shapes/polyline/ignore-odd-points.svg",
        "shapes/polyline/simple-case.svg",
        "shapes/polyline/stop-processing-on-invalid-data.svg",
        "structure/svg/preserveAspectRatio=none.svg",
        "structure/transform/direct-transform.svg",
        "structure/transform/nested-transforms-1.svg",
        "structure/transform/skewX.svg",
        "structure/transform/skewY.svg",
        "structure/transform/transform-list.svg",
    ];
    assert_eq!(e.paths().collect::<Vec<_>>(), APPROVED);
    let text = std::fs::read_to_string(spinext_testkit::compare::exceptions_path()).unwrap();
    assert!(
        text.starts_with('#'),
        "the file starts with a header comment"
    );
}

#[test]
fn dump_writes_three_pngs() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("compare-dump");
    let reference = grey(6, 4);
    let actual = nudged(&reference, 2, 1, 40);
    let paths = dump_images(&dir, "case/with spaces", &actual, &reference).unwrap();
    assert_eq!(paths.len(), 3);
    for p in &paths {
        let name = p.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("case_with_spaces."), "{name}");
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(p).unwrap()));
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (6, 4));
    }
    // The difference image is red exactly at the differing pixel.
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(&paths[2]).unwrap(),
    ));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut buf).unwrap();
    for y in 0..4 {
        for x in 0..6 {
            let o = 4 * (y * 6 + x);
            let red = buf[o];
            assert_eq!(red != 0, (x, y) == (2, 1), "({x}, {y})");
            assert_eq!(buf[o + 3], 255);
        }
    }
}

#[test]
fn dump_returns_only_the_paths_written() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("compare-dump-empty");
    let _ = std::fs::remove_dir_all(&dir);
    let empty = Image::new(0, 4, &[]);
    let reference = grey(6, 4);
    // The actual image and the overlap (0×4) are empty: only the expected
    // image is written.
    let paths = dump_images(&dir, "empty", empty, &reference).unwrap();
    assert_eq!(paths, vec![dir.join("empty.expected.png")]);
    assert!(paths[0].is_file());
    assert!(!dir.join("empty.actual.png").exists());
    assert!(!dir.join("empty.diff.png").exists());
}
