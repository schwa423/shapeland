// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The stored goldens: their form, their sources and their images. The
//! comparison itself runs against `cpu` in `spinext-cpu`'s tests.

use std::collections::BTreeMap;
use std::io::Write;

use spinext_core::SurfaceSize;
use spinext_testkit::conformance::corpus_required;
use spinext_testkit::corpus;
use spinext_testkit::goldens::{self, Golden, IMAGED, MAX_IMAGED, Source};
use spinext_testkit::multiapp::Granularity;

#[test]
fn fnv1a64_matches_the_reference_vectors() {
    assert_eq!(goldens::fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(goldens::fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(goldens::fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
}

#[test]
fn the_list_is_in_canonical_form() {
    let text = std::fs::read_to_string(goldens::list_path()).expect("goldens.txt");
    let list = goldens::parse_list(&text).expect("goldens.txt parses");
    assert_eq!(
        goldens::format_list(&list),
        text,
        "sorted, as regenerate writes it"
    );
}

#[test]
fn every_golden_has_a_known_source_and_the_expected_counts() {
    let list = goldens::load_list().expect("goldens.txt");
    let mut per_source: BTreeMap<Source, usize> = BTreeMap::new();
    for g in &list {
        let source = Source::of(&g.name).unwrap_or_else(|| panic!("{}: no source", g.name));
        *per_source.entry(source).or_default() += 1;
    }
    let fixtures = spinext_testkit::fixtures::frame_cases().len();
    assert_eq!(per_source.get(&Source::Fixture), Some(&fixtures));
    // One golden per worked example, or per fill rule of a raster example
    // that has several; builtin_scenes() names them.
    let examples = goldens::builtin_scenes()
        .iter()
        .filter(|s| Source::of(&s.name) == Some(Source::Example))
        .count();
    assert!(examples > 0);
    assert_eq!(per_source.get(&Source::Example), Some(&examples));
    assert_eq!(
        per_source.get(&Source::MultiApp),
        Some(&Granularity::ALL.len())
    );
    let manifest = std::fs::read_to_string(corpus::manifest_path()).expect("manifest");
    let entries = corpus::manifest_entries(&manifest);
    assert_eq!(per_source.get(&Source::Corpus), Some(&entries.len()));
    for rel in entries {
        let name = format!("corpus/{rel}");
        assert!(list.iter().any(|g| g.name == name), "{name} has no golden");
    }
}

#[test]
fn builtin_scenes_are_exactly_the_non_corpus_goldens() {
    let list = goldens::load_list().expect("goldens.txt");
    let mut stored: Vec<(String, u32, u32)> = list
        .iter()
        .filter(|g| Source::of(&g.name) != Some(Source::Corpus))
        .map(|g| (g.name.clone(), g.size.width, g.size.height))
        .collect();
    let mut scenes: Vec<(String, u32, u32)> = goldens::builtin_scenes()
        .iter()
        .map(|s| (s.name.clone(), s.size().width, s.size().height))
        .collect();
    stored.sort();
    scenes.sort();
    assert_eq!(scenes, stored);
}

#[test]
fn corpus_scenes_have_their_golden_sizes() {
    let dir = corpus::corpus_tests_dir();
    if !dir.is_dir() {
        assert!(
            !corpus_required(),
            "resvg corpus absent; {}",
            corpus::FETCH_HINT
        );
        // Written to the stderr handle directly, not with `eprintln!()`,
        // so the test harness does not capture it and the skip is always
        // visible.
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED: corpus_scenes_have_their_golden_sizes: resvg corpus absent; {}",
            corpus::FETCH_HINT
        );
        return;
    }
    let list = goldens::load_list().expect("goldens.txt");
    for g in list
        .iter()
        .filter(|g| Source::of(&g.name) == Some(Source::Corpus))
    {
        let rel = &g.name["corpus/".len()..];
        let scene = goldens::corpus_scene(&dir, rel).expect("manifest entry loads");
        assert_eq!(scene.size(), g.size, "{}", g.name);
    }
}

#[test]
fn imaged_scenes_have_goldens_and_images() {
    assert!(IMAGED.len() <= MAX_IMAGED);
    let list = goldens::load_list().expect("goldens.txt");
    let images = goldens::images_dir();
    let mut files: Vec<String> = std::fs::read_dir(&images)
        .expect("images directory")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let mut expected: Vec<String> = IMAGED.iter().map(|n| goldens::image_file_name(n)).collect();
    expected.sort();
    assert_eq!(files, expected, "the image directory holds exactly IMAGED");
    for name in IMAGED {
        let golden = list
            .iter()
            .find(|g| g.name == name)
            .unwrap_or_else(|| panic!("{name} has no golden"));
        let file = std::fs::File::open(images.join(goldens::image_file_name(name))).unwrap();
        let reader = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .expect("a PNG");
        let info = reader.info();
        assert_eq!(
            SurfaceSize::new(info.width, info.height),
            golden.size,
            "{name}"
        );
    }
}

#[test]
fn parse_rejects_malformed_lines() {
    let good = "a/b 2x3 00000000000000ff\n";
    assert_eq!(
        goldens::parse_list(good),
        Ok(vec![Golden {
            name: "a/b".into(),
            size: SurfaceSize::new(2, 3),
            hash: 0xff,
        }])
    );
    for bad in [
        "a/b 2x3\n",
        "a/b 2x3 00000000000000ff extra\n",
        "a/b 2by3 00000000000000ff\n",
        "a/b 2x3 ff\n",
        "a/b 2x3 000000000000000g\n",
        "a/b 2x3 +00000000000000f\n",
        "a/b  2x3 00000000000000ff\n",
        "a/b 2x3 00000000000000ff\na/b 2x3 00000000000000ff\n",
    ] {
        let err = goldens::parse_list(bad).expect_err(bad);
        assert!(err.line >= 1, "{bad}: {err}");
    }
    assert_eq!(goldens::parse_list("# comment\n\n"), Ok(Vec::new()));
}

#[test]
fn format_and_parse_round_trip() {
    let list = vec![
        Golden {
            name: "z".into(),
            size: SurfaceSize::new(1, 1),
            hash: u64::MAX,
        },
        Golden {
            name: "a".into(),
            size: SurfaceSize::new(8192, 7),
            hash: 0,
        },
    ];
    let parsed = goldens::parse_list(&goldens::format_list(&list)).unwrap();
    assert_eq!(parsed, [list[1].clone(), list[0].clone()]);
}
