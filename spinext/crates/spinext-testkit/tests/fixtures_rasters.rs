// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Raster id substitution in fixture frames: `FrameCase::frame_with()`
//! and `fixtures::with_rasters()` replace the placeholder `RasterId(index)`
//! of every instance and every group clip by `ids[index]`.

use spinext_core::{Frame, RasterId};
use spinext_testkit::fixtures::{self, FrameCase};

/// Real ids that differ from every placeholder index, as on a renderer
/// that has made rasters before: `ids[i]` is `RasterId(1000 + 7·i)`.
fn offset_ids(case: &FrameCase) -> Vec<RasterId> {
    (0..case.rasters.len() as u32)
        .map(|i| RasterId(1000 + 7 * i))
        .collect()
}

/// Asserts that `got` is `placeholder` with each instance's and each
/// clip's raster replaced by `ids[index]`, and nothing else changed.
fn assert_substituted(name: &str, placeholder: &Frame, got: &Frame, ids: &[RasterId]) {
    assert_eq!(got.instances.len(), placeholder.instances.len(), "{name}");
    for (n, (a, b)) in placeholder.instances.iter().zip(&got.instances).enumerate() {
        assert_eq!(b.raster, ids[a.raster.0 as usize], "{name}: instance {n}");
    }
    assert_eq!(got.groups.len(), placeholder.groups.len(), "{name}");
    for (n, (a, b)) in placeholder.groups.iter().zip(&got.groups).enumerate() {
        match (a.clip, b.clip) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                assert_eq!(
                    b.raster,
                    ids[a.raster.0 as usize],
                    "{name}: clip of group {}",
                    n + 1
                );
                assert_eq!(
                    (b.dx, b.dy),
                    (a.dx, a.dy),
                    "{name}: clip of group {}",
                    n + 1
                );
            }
            _ => panic!("{name}: group {} gained or lost its clip", n + 1),
        }
    }
    // With the ids put back, the frames are equal: nothing else changed.
    let mut back = got.clone();
    for inst in &mut back.instances {
        inst.raster = RasterId(ids.iter().position(|&id| id == inst.raster).unwrap() as u32);
    }
    for g in &mut back.groups {
        if let Some(clip) = &mut g.clip {
            clip.raster = RasterId(ids.iter().position(|&id| id == clip.raster).unwrap() as u32);
        }
    }
    assert_eq!(&back, placeholder, "{name}");
}

/// The number of group clips in the clip fixtures, so that the tests
/// below are known to see some.
fn clips_in_fixtures() -> usize {
    fixtures::frame_clip_cases()
        .iter()
        .flat_map(|c| &c.frame.groups)
        .filter(|g| g.clip.is_some())
        .count()
}

#[test]
fn frame_with_substitutes_instance_and_clip_rasters() {
    assert!(clips_in_fixtures() > 0);
    for case in fixtures::frame_clip_cases() {
        let ids = offset_ids(case);
        let frame = case.frame_with(&ids);
        assert_substituted(&case.name, &case.frame, &frame, &ids);
    }
}

#[test]
fn with_rasters_substitutes_instance_and_clip_rasters() {
    assert!(clips_in_fixtures() > 0);
    for case in fixtures::frame_clip_cases() {
        let ids = offset_ids(case);
        let frame = fixtures::with_rasters(&case.frame, &ids);
        assert_substituted(&case.name, &case.frame, &frame, &ids);
    }
}

#[test]
fn frames_without_clips_are_substituted_as_before() {
    // The frame fixtures have no group clips: only instance ids change.
    for case in fixtures::frame_cases() {
        assert!(
            case.frame.groups.iter().all(|g| g.clip.is_none()),
            "{}",
            case.name
        );
        let ids = offset_ids(case);
        let frame = case.frame_with(&ids);
        assert_substituted(&case.name, &case.frame, &frame, &ids);
    }
}
