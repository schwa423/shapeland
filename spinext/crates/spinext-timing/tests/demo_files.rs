// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's bench-scene files (design/013, "Scenes and files outside
//! git", Testing plan's files bullet): an absent file and an altered one
//! give one message naming the path, the expected SHA-256 and URL, and
//! that fetching needs the owner's approval, and no panic; a file whose
//! SHA-256 is the table's is read. The files are temporary copies of a
//! snippet written here, under the system's temporary directory, checked
//! against a SHA-256 computed for the snippet when this test was written
//! (`shasum -a 256`), not by the function under test.

use std::path::PathBuf;

use spinext_timing::demo::scenes::{BenchScene, TIGER, read_checked};

/// The snippet, 123 bytes.
const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 30"><rect x="4" y="6" width="20" height="10" fill="#c03020"/></svg>"##;
/// Its SHA-256, by `shasum -a 256`.
const SNIPPET_SHA256: &str = "1f2db7024ff1a88a932e6f3a7a69478770df64572b091bb40e6b5ece8617eec1";

const SCENE: BenchScene = BenchScene {
    name: "snippet",
    path: "unused",
    bytes: 123,
    sha256: SNIPPET_SHA256,
    url: "https://example.invalid/snippet.svg",
    ..TIGER
};

/// A fresh temporary directory of this test's own, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let d =
            std::env::temp_dir().join(format!("spinext-demo-files-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn assert_message(e: &str, path: &std::path::Path, scene: &BenchScene) {
    for part in [
        path.display().to_string().as_str(),
        scene.sha256,
        scene.url,
        "owner's approval",
    ] {
        assert!(e.contains(part), "{e:?} lacks {part:?}");
    }
}

/// An absent file gives the message and no panic.
#[test]
fn an_absent_file_gives_the_message() {
    let dir = TempDir::new("absent");
    let path = dir.0.join("absent.svg");
    for scene in [&SCENE, &TIGER] {
        let e = read_checked(scene, &path).unwrap_err();
        assert_message(&e, &path, scene);
    }
}

/// An altered copy (one byte changed, and one byte added) gives the
/// message, saying it differs; the unaltered copy is read as written.
#[test]
fn an_altered_file_gives_the_message() {
    assert_eq!(SNIPPET.len(), 123);
    let dir = TempDir::new("altered");
    let good = dir.0.join("snippet.svg");
    std::fs::write(&good, SNIPPET).unwrap();
    if cfg!(target_os = "macos") {
        assert_eq!(read_checked(&SCENE, &good).unwrap(), SNIPPET.as_bytes());
    }
    let changed = SNIPPET.replace("#c03020", "#c03021");
    let longer = format!("{SNIPPET}\n");
    for (name, text) in [("changed.svg", changed), ("longer.svg", longer)] {
        let path = dir.0.join(name);
        std::fs::write(&path, &text).unwrap();
        let e = read_checked(&SCENE, &path).unwrap_err();
        assert_message(&e, &path, &SCENE);
        if cfg!(target_os = "macos") {
            assert!(e.contains("differs"), "{e}");
        }
    }
    // Tiger's entry refuses the snippet too.
    let e = read_checked(&TIGER, &good).unwrap_err();
    assert_message(&e, &good, &TIGER);
}

/// The checked snippet loads as a scene through the demo's loader, its
/// one fill anchored at the rectangle's centre (14, 11).
#[cfg(target_os = "macos")]
#[test]
fn the_checked_snippet_loads() {
    use spinext_timing::demo::frame::load_scene;
    use spinext_timing::demo::scenes::Home;
    let dir = TempDir::new("loads");
    let good = dir.0.join("snippet.svg");
    std::fs::write(&good, SNIPPET).unwrap();
    let bytes = read_checked(&SCENE, &good).unwrap();
    let scene = load_scene(
        "snippet",
        &String::from_utf8(bytes).unwrap(),
        Home::SceneSize,
        0,
    )
    .unwrap();
    assert_eq!(scene.home, [0.0, 0.0, 40.0, 30.0]);
    assert_eq!(
        scene.anchors.values().copied().collect::<Vec<_>>(),
        vec![[14.0, 11.0]]
    );
}
