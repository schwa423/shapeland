// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's scene table (design/013, "Scenes and files outside git"),
//! compiled on every host: each bench scene's file under
//! `target/bench-scenes/` (not in git) with D-57's size, SHA-256 and
//! URL, and its home rectangle; the check that refuses a missing or
//! different file; the stroke outlines' zoom levels.
//!
//! The scenes the keys `1` to `5` show ([`KEYED`]): the three multi-app
//! scenes, built as the stage blocks build them (synthetic glyphs, no
//! file), Tiger and Paris-30k. `--scene` also takes `meadow`, the side
//! scroller drawn by code, and `cards`, cards with soft shadows. The bench
//! scenes' files are untrusted data: each is read here, checked, and given
//! to the corpus loader, nothing else.

use std::path::{Path, PathBuf};

use crate::checksum::checksum_reader;

/// Where a scene's home view looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Home {
    /// The loaded scene's size: (0, 0) to (width, height) in its units,
    /// which for a root with a `viewBox` is the `viewBox`.
    SceneSize,
    /// A rectangle (x0, y0, x1, y1) in the loaded scene's units.
    Rect([f64; 4]),
}

/// A bench scene: a file outside git, checked by SHA-256.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BenchScene {
    /// The name `--scene` takes.
    pub name: &'static str,
    /// The file, relative to the workspace's root.
    pub path: &'static str,
    /// Its size in bytes (D-57).
    pub bytes: u64,
    /// Its SHA-256, lower-case hex (D-57).
    pub sha256: &'static str,
    /// Where it was fetched from (D-57).
    pub url: &'static str,
    /// Its home rectangle.
    pub home: Home,
    /// Whether it has strokes, whose outlines are made again when the
    /// zoom enters another level ([`stroke_level`]); a scene without them
    /// is loaded once.
    pub strokes: bool,
}

/// Tiger (D-57): Ghostscript's tiger as Vello's assets hold it.
pub const TIGER: BenchScene = BenchScene {
    name: "tiger",
    path: "target/bench-scenes/tiger/Ghostscript_Tiger.svg",
    bytes: 62_946,
    sha256: "ff81e7cb36b08a3b3103c0c268083cf816d2ff969486166337ce692025dd87ee",
    url: "https://raw.githubusercontent.com/linebender/vello/\
          237b71a3e096c648a704bae0c2608747e66e6f30/assets/Ghostscript_Tiger.svg",
    home: Home::SceneSize,
    strokes: true,
};

/// Paris-30k (D-57): Forma's map of Paris. Its root has no size, so its
/// home rectangle is design/013's, 0 to 1,100 by 0 to 1,062 units after
/// the file's y flip; it has no strokes.
pub const PARIS: BenchScene = BenchScene {
    name: "paris",
    path: "target/bench-scenes/paris/paris-30k.svg",
    bytes: 14_005_761,
    sha256: "26ee4c4deaab627448d453ce4dcc9bf15dc674d8330e7fc274ddb10cf8387948",
    url: "https://raw.githubusercontent.com/google/forma/\
          681e8bfd348caa61aab47437e7d857764c2ce522/assets/svgs/paris-30k.svg",
    home: Home::Rect([0.0, 0.0, 1100.0, 1062.0]),
    strokes: false,
};

/// The bench scenes, in the order of their keys.
pub const SCENES: &[BenchScene] = &[TIGER, PARIS];

/// The scene named `name`.
pub fn find(name: &str) -> Option<&'static BenchScene> {
    SCENES.iter().find(|s| s.name == name)
}

/// A multi-app scene's text granularity (`spinext-testkit`'s
/// `multiapp::Granularity`), as `workloads/stages.rs` `multiapp` names
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiAppKind {
    /// One fill per glyph.
    Glyph,
    /// One fill per line of text.
    Line,
    /// One fill per paragraph.
    Paragraph,
}

/// Where a keyed scene comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// A multi-app scene at the window's size, pan and zoom only.
    MultiApp(MultiAppKind),
    /// A bench scene's file.
    Bench(&'static BenchScene),
    /// The side scroller drawn by code (`crate::meadow`), which plays by
    /// itself and has no view to move.
    Meadow,
    /// Cards with soft shadows (`crate::cards`), which play by themselves
    /// and have no view to move.
    Cards,
}

/// A scene the demo shows (design/013's table: the keys `1` to `5`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyedScene {
    /// Its key, `1` to `5`; 0 for a scene that only `--scene` shows.
    pub key: u8,
    /// The name `--scene` takes and the title shows.
    pub name: &'static str,
    /// Where it comes from.
    pub source: Source,
}

/// The scenes of keys `1` to `5`: Glyph, Line, Paragraph, Tiger, Paris;
/// then the meadow and the cards, which have no key.
pub const KEYED: &[KeyedScene] = &[
    KeyedScene {
        key: 1,
        name: "glyph",
        source: Source::MultiApp(MultiAppKind::Glyph),
    },
    KeyedScene {
        key: 2,
        name: "line",
        source: Source::MultiApp(MultiAppKind::Line),
    },
    KeyedScene {
        key: 3,
        name: "paragraph",
        source: Source::MultiApp(MultiAppKind::Paragraph),
    },
    KeyedScene {
        key: 4,
        name: "tiger",
        source: Source::Bench(&TIGER),
    },
    KeyedScene {
        key: 5,
        name: "paris",
        source: Source::Bench(&PARIS),
    },
    KeyedScene {
        key: 0,
        name: "meadow",
        source: Source::Meadow,
    },
    KeyedScene {
        key: 0,
        name: "cards",
        source: Source::Cards,
    },
];

/// The scene of key `key`; `None` for a key with none.
pub fn by_key(key: u8) -> Option<&'static KeyedScene> {
    KEYED.iter().find(|s| s.key == key)
}

/// The keyed scene named `name`.
pub fn find_keyed(name: &str) -> Option<&'static KeyedScene> {
    KEYED.iter().find(|s| s.name == name)
}

/// The workspace's root, where `target/` is: three levels above this
/// crate's manifest.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The message for a bench scene's file at `path` that is missing or
/// different (`what` says which): the path, the expected SHA-256 and URL,
/// and that fetching needs the owner's approval.
pub fn file_message(scene: &BenchScene, path: &Path, what: &str) -> String {
    format!(
        "scene {}: {}: {what}; the demo needs the file of {} bytes with SHA-256 {} from {} \
         (D-57); fetching it needs the owner's approval",
        scene.name,
        path.display(),
        scene.bytes,
        scene.sha256,
        scene.url
    )
}

/// The bytes of `scene`'s file at `path`, read once and checked: the
/// SHA-256 of what was read must be the table's. Otherwise the error is
/// [`file_message`]: the file is missing or unreadable, or it differs (or
/// there is no SHA-256 on this host).
pub fn read_checked(scene: &BenchScene, path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| file_message(scene, path, &e.to_string()))?;
    let sum =
        checksum_reader(bytes.as_slice()).map_err(|e| file_message(scene, path, &e.to_string()))?;
    match sum.sha256 {
        Some(s) if s == scene.sha256 => Ok(bytes),
        Some(s) => Err(file_message(
            scene,
            path,
            &format!("it differs ({} bytes, SHA-256 {s})", sum.bytes),
        )),
        None => Err(file_message(scene, path, "no SHA-256 on this host")),
    }
}

/// The stroke outlines' level at a zoom of `scale` px per scene unit
/// (design/013, "What then limits zoom"): levels are a factor of 16
/// apart, level k covering zooms up to 16^k, level 0 every zoom up to 1.
pub fn stroke_level(scale: f64) -> i32 {
    if scale.is_nan() || scale <= 1.0 {
        return 0;
    }
    // The smallest k with 16^k ≥ scale, from the logarithm, then adjusted
    // so that rounding in it cannot move a boundary.
    let mut k = (scale.log2() / 4.0).ceil() as i32;
    while k > 0 && 16f64.powi(k - 1) >= scale {
        k -= 1;
    }
    while 16f64.powi(k) < scale {
        k += 1;
    }
    k
}

/// The stroke tolerance of level `level`, in scene units: 0.01 px at the
/// level's top zoom, 16^level px per unit.
pub fn stroke_tolerance(level: i32) -> f64 {
    0.01 / 16f64.powi(level)
}

#[cfg(test)]
mod tests {
    //! Mutation, run and restored (D-19): `read_checked` accepting any
    //! SHA-256 (`Some(_) => Ok(bytes)` first): caught by
    //! `missing_and_altered_files_give_the_message`.

    use super::*;

    /// A missing file and an altered one each give the message naming the
    /// path, the SHA-256, the URL and the approval; a file whose SHA-256
    /// is the table's is read.
    #[test]
    fn missing_and_altered_files_give_the_message() {
        let dir = std::env::temp_dir().join(format!("spinext-demo-scenes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("absent.svg");
        let altered = dir.join("altered.svg");
        std::fs::write(&altered, b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        // Off macOS there is no hash (design/009) and the message says so.
        let altered_says = if cfg!(target_os = "macos") {
            "it differs"
        } else {
            "no SHA-256 on this host"
        };
        for (path, what) in [(&missing, "No such file"), (&altered, altered_says)] {
            let e = read_checked(&TIGER, path).unwrap_err();
            for part in [
                &path.display().to_string(),
                TIGER.sha256,
                TIGER.url,
                "the owner's approval",
                what,
            ] {
                assert!(e.contains(part), "{e:?} lacks {part:?}");
            }
        }
        // A scene whose table entry is the altered file's own SHA-256.
        let own = checksum_reader(std::fs::read(&altered).unwrap().as_slice()).unwrap();
        if let Some(sha) = own.sha256 {
            let sha: &'static str = Box::leak(sha.into_boxed_str());
            let scene = BenchScene {
                sha256: sha,
                ..TIGER
            };
            assert_eq!(
                read_checked(&scene, &altered).unwrap(),
                std::fs::read(&altered).unwrap()
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(find("tiger"), Some(&TIGER));
        assert_eq!(find("paris"), Some(&PARIS));
        assert_eq!(find("nosuch"), None);
    }

    /// Levels are a factor of 16 apart, each up to and including 16^k.
    #[test]
    fn stroke_levels() {
        assert_eq!(stroke_level(0.5), 0);
        assert_eq!(stroke_level(1.0), 0);
        assert_eq!(stroke_level(1.0000001), 1);
        assert_eq!(stroke_level(4.0), 1);
        assert_eq!(stroke_level(16.0), 1);
        assert_eq!(stroke_level(16.000001), 2);
        assert_eq!(stroke_level(4096.0), 3);
        assert_eq!(stroke_level(4_294_967_296.0), 8);
        assert_eq!(stroke_level(f64::NAN), 0);
        assert_eq!(stroke_tolerance(0), 0.01);
        assert_eq!(stroke_tolerance(2), 0.01 / 256.0);
    }

    /// Paris's entry: key 5, D-57's size, SHA-256 and URL, its home
    /// rectangle and no strokes; a missing file and an altered one give
    /// the message naming its path, SHA-256 and URL.
    #[test]
    fn paris_is_in_the_table() {
        assert_eq!(by_key(5).map(|k| k.name), Some("paris"));
        assert_eq!(find_keyed("paris").map(|k| k.key), Some(5));
        assert_eq!(PARIS.bytes, 14_005_761);
        assert_eq!(PARIS.home, Home::Rect([0.0, 0.0, 1100.0, 1062.0]));
        assert_eq!((PARIS.strokes, TIGER.strokes), (false, true));
        let dir = std::env::temp_dir().join(format!("spinext-demo-paris-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("paris-30k.svg");
        let altered = dir.join("altered.svg");
        std::fs::write(&altered, b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        for path in [&missing, &altered] {
            let e = read_checked(&PARIS, path).unwrap_err();
            for part in [
                &path.display().to_string(),
                PARIS.sha256,
                PARIS.url,
                "the owner's approval",
            ] {
                assert!(e.contains(part), "{e:?} lacks {part:?}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
