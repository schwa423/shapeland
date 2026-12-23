// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crate is pure logic: no graphics dependency (design/022, step e4).

/// The crate's dependencies are the ones named here, all pure logic.
///
/// Mutation: add `wgpu.workspace = true` to `[dependencies]`.
#[test]
fn depends_on_no_graphics_crate() {
    let allowed = ["shapeland-damage.workspace = true"];
    let manifest = include_str!("../Cargo.toml");
    let mut in_dependencies = false;
    let mut found = Vec::new();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_dependencies = line.contains("dependencies");
            assert!(
                !in_dependencies || line == "[dependencies]",
                "a dependency table this test does not read: {line}"
            );
        } else if in_dependencies && !line.is_empty() && !line.starts_with('#') {
            found.push(line);
        }
    }
    assert_eq!(found, allowed);
}

/// The one dependency has none of its own.
///
/// Mutation: give `shapeland-damage` a dependency.
#[test]
fn its_dependency_has_none() {
    let manifest = include_str!("../../damage/Cargo.toml");
    let table = manifest
        .split("[dependencies]")
        .nth(1)
        .expect("shapeland-damage has a dependency table");
    let own = table
        .lines()
        .map(str::trim)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .count();
    assert_eq!(own, 0);
}
