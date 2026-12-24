// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `shared_levels.rs` and `gpu_shared_levels.rs` share (design/027
//! step s2): each kind's definition written out, and the counts a block's
//! frames should have, computed from a loaded scene and nothing of the
//! code under test: which fills are in view by design/013's culling rule,
//! which have no curve, and what design/017 and design/027 say a layer at
//! levels kept 1 uploads, releases and holds.

#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::flat::validate_flat;
use spinext_core::flatten;
use spinext_testkit::scene::FillId;
use spinext_timing::demo::clip::{OVERSIZED_PX, transformed_box};
use spinext_timing::demo::frame::DemoScene;
use spinext_timing::demo::view::{Guard, View, place};
use spinext_timing::workloads::shared_levels::SharedKind;
use spinext_timing::workloads::shared_levels::blocks::SharedCounts;

use crate::shared_common::without_curves;

/// Step s3's cap.
pub const CAP: u64 = 16_000_000;

/// A level to flatten a path without a curve at, whose flat is the same at
/// every level.
const ANY_LEVEL: f64 = 1.0;

/// The kinds with a set-up, and by design/027 section 5 the views each
/// draws after a clear, as indices into [A, B], the timed one last.
pub const DRAWS: [(SharedKind, &[usize]); 3] = [
    (SharedKind::InCold, &[0, 1]),
    (SharedKind::OutCold, &[1, 0]),
    (SharedKind::OutSeen, &[0, 1, 0]),
];

/// What a frame should do and leave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub level: f64,
    pub placed: usize,
    pub uploaded: usize,
    pub released: usize,
    pub held: usize,
    pub bytes: u64,
    pub shared: usize,
    pub cap_retired: usize,
}

impl Want {
    pub fn of(got: &SharedCounts) -> Want {
        assert_eq!(got.second.refused, 0, "{got:?}");
        Want {
            level: got.second.level,
            placed: got.second.placed,
            uploaded: got.second.uploaded,
            released: got.second.flats_released,
            held: got.second.flats_held,
            bytes: got.second.flat_bytes_held,
            shared: got.shared,
            cap_retired: got.cap_retired,
        }
    }
}

/// The fills a first frame of `view` asks for as flats: those of the
/// instances whose control box meets the guard rectangle, and every group
/// clip's; none with a box past 2^14 px, which are clipped. Each is one
/// raster (no fill here is drawn at two phases). Views without rotation or
/// shear only.
pub fn in_view(scene: &DemoScene, view: &View, dims: (u32, u32)) -> BTreeSet<FillId> {
    assert_eq!((view.angle, view.shear), (0.0, 0.0));
    let g = Guard::around(view, dims).rect(view).unwrap();
    let g = g.map(|v| v as f64);
    let m = view.matrix();
    let frame = &scene.desc.frame;
    let instances = frame.instances.iter().map(|i| (i.fill, i.dx, i.dy, true));
    let clips = (frame.groups.iter())
        .filter_map(|g| g.clip)
        .map(|c| (FillId(c.raster.0), c.dx, c.dy, false));
    let mut out = BTreeSet::new();
    for (id, dx, dy, cull) in instances.chain(clips) {
        // A path with no point has no box: nothing to draw.
        let Some(b) = transformed_box(&scene.desc.fills[&id].path, m) else {
            continue;
        };
        let a = scene.anchors[&id];
        let p = place(view, [a[0] + f64::from(dx), a[1] + f64::from(dy)]).unwrap();
        let c = [0, 1].map(|i| p.offset[i] as f64 + p.phase[i]);
        let misses =
            c[0] + b[2] < g[0] || c[0] + b[0] > g[2] || c[1] + b[3] < g[1] || c[1] + b[1] > g[3];
        let oversized = b.iter().any(|v| v.abs() > OVERSIZED_PX);
        if !(oversized || cull && misses) {
            out.insert(id);
        }
    }
    out
}

/// The level of a layer that comes to `view` from one too far to keep: the
/// smallest power of two at least ‖L‖_F.
pub fn fresh_level(view: &View) -> f64 {
    let m = view.matrix();
    let norm =
        (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[1][0] * m[1][0] + m[1][1] * m[1][1]).sqrt();
    let mut level = 1.0;
    while level < norm {
        level *= 2.0;
    }
    while level / 2.0 >= norm {
        level /= 2.0;
    }
    level
}

/// Σ `flat_bytes` of `fills` flattened at `level`: 8n + 4·subpaths each.
pub fn flat_bytes(scene: &DemoScene, fills: &BTreeSet<FillId>, level: f64) -> u64 {
    fills
        .iter()
        .map(|id| {
            let f = &scene.desc.fills[id];
            let flat = flatten(&f.path, f.rule, level).unwrap();
            let fig = validate_flat(&flat).unwrap();
            8 * u64::from(fig.segments) + 4 * u64::from(fig.subpaths)
        })
        .sum()
}

/// The frames of `draws` (indices into `views`) after a clear, each at
/// another level than the one before, with the setting at `cap`.
pub fn wanted(
    scene: &DemoScene,
    views: &[View; 2],
    draws: &[usize],
    dims: (u32, u32),
    cap: Option<u64>,
) -> Vec<Want> {
    let free = match cap {
        Some(_) => without_curves(scene),
        None => BTreeSet::new(),
    };
    let seen: BTreeMap<usize, BTreeSet<FillId>> = draws
        .iter()
        .map(|&i| (i, in_view(scene, &views[i], dims)))
        .collect();
    let mut shared: BTreeSet<FillId> = BTreeSet::new();
    let mut of_level = 0;
    let mut last = None;
    let mut out = Vec::new();
    for i in draws {
        let level = fresh_level(&views[*i]);
        assert_ne!(last.replace(level), Some(level), "two frames at one level");
        let now = &seen[i];
        let curved: BTreeSet<FillId> = now.difference(&free).copied().collect();
        let mut released = std::mem::replace(&mut of_level, curved.len());
        let mut uploaded = curved.len();
        for &id in now.intersection(&free) {
            uploaded += usize::from(shared.insert(id));
        }
        let before = shared.len();
        let mut bytes = flat_bytes(scene, &shared, ANY_LEVEL);
        if cap.is_some_and(|cap| bytes > cap) {
            shared.retain(|id| now.contains(id));
            bytes = flat_bytes(scene, &shared, ANY_LEVEL);
        }
        let cap_retired = before - shared.len();
        released += cap_retired;
        out.push(Want {
            level,
            placed: now.len(),
            uploaded,
            released,
            held: curved.len() + shared.len(),
            bytes: bytes + flat_bytes(scene, &curved, level),
            shared: shared.len(),
            cap_retired,
        });
    }
    out
}

/// The figures design/027 gives for Paris (step s3's row and
/// "Predictions"), against the counts above of its loaded scene: with the
/// setting on, `out-seen`'s timed frame uploads 14,744 paths, `in-cold`'s
/// about 5,840, `out-cold`'s about 35,860; with it off, each uploads every
/// path in its view. After `out-seen`'s B frame 8.98 MB of flats are held,
/// within 1%. All curve-free paths together are far below the cap.
pub fn paris_figures(scene: &DemoScene, views: &[View; 2], dims: (u32, u32)) {
    let timed = |kind: usize, cap| {
        let (_, draws) = DRAWS[kind];
        *wanted(scene, views, draws, dims, cap).last().unwrap()
    };
    let on = [0, 1, 2].map(|k| timed(k, Some(CAP)).uploaded);
    assert!((5_830..=5_850).contains(&on[0]), "in-cold: {}", on[0]);
    assert!((35_860..=35_870).contains(&on[1]), "out-cold: {}", on[1]);
    assert_eq!(on[2], 14_744, "out-seen");
    let off = [0, 1, 2].map(|k| timed(k, None).uploaded);
    assert!((20_580..=20_600).contains(&off[0]), "in-cold: {}", off[0]);
    assert_eq!([off[1], off[2]], [50_620; 2], "out-cold, out-seen");

    let seen = wanted(scene, views, DRAWS[2].1, dims, Some(CAP));
    let held = seen[1].bytes as f64;
    assert!((held / 8.98e6 - 1.0).abs() < 0.01, "after B: {held} bytes");
    assert!(seen.iter().all(|w| w.cap_retired == 0));
    let all = flat_bytes(scene, &without_curves(scene), ANY_LEVEL);
    assert!(all < CAP / 2, "all curve-free paths: {all} bytes");
}
