// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second preparation's blocks (design/016, "What to measure"): the
//! units `flatten:{scene}`, `place:{scene}` and their baseline
//! `prepare-alt:{scene}`, for Glyph, Line and Paragraph. CPU only: the
//! blocks do no GPU work of their own (the host's calibration probes
//! before and after each block still run their kernel).
//!
//! A fill's level is the smallest power of two at least ‖M‖_F of its
//! transform at scale 1.1 ([`level_of`]), M the fill's transform with
//! every entry multiplied by 1.1. A fill at scale σ has the transform
//! M·σ ([`scaled`]). The scenes' fills carry no translation outside
//! their paths (a `Fill` has a 2×2 transform only; the multi-app scenes
//! place each window and glyph in the path's own coordinates), so the
//! translation t given to `place` is (0, 0).
//!
//! - `flatten:{scene}`: each timed frame flattens every fill of the
//!   scene at its level. Items: `fills`, `stored_segments` (the sum of
//!   `FlatPath::segment_count`), `flatten_errors` and `outputs_sha256`
//!   over the flattened paths' contents ([`flat_bytes`]).
//! - `place:{scene}`: every fill flattened at the block's setup at its
//!   level; each timed frame places every fill and writes its
//!   `PreparedFill` (`place`, then `transform_flat`), the whole frame at
//!   scale 1.0 or 1.1, alternating from frame to frame (warm-up frames
//!   included), so that every frame is a transform change. A fill that
//!   `place` refuses or rejects, or whose flattening failed, is prepared
//!   by `spinext_core::prepare` inside the timed region (D-57) and
//!   counted ([`Fallbacks`]).
//! - `prepare-alt:{scene}`: the baseline, the same alternating frames
//!   with every fill prepared by `spinext_core::prepare`.
//!
//! Rows `prepare_wall` and `prepare_cpu`, microseconds, as the `prepare`
//! blocks name theirs. The outputs of a frame are kept past the frame's
//! end and dropped in the next frame's setup, outside the timed region.
//! Each block computes its outputs once untimed, for its items; the last
//! timed frame's outputs are hashed too, and a hash that differs from
//! the untimed one of the same scale is an error.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use spinext_core::{
    Error, Fill, FillRule, FlatPath, PreparedFill, Refusal, Transform, flatten, place,
    transform_flat,
};
use spinext_metal::metal::MTLCreateSystemDefaultDevice;
use spinext_testkit::flat::level_for;
use spinext_testkit::flat_reference::frobenius;

use super::host::{FrameOut, Frames, Host, Pace};
use super::prepare::outputs_bytes;
use super::stages::multiapp;
use super::{FLAT_FRAMES, flatten_block, place_block, prepare_alt_block};

/// The two scales the `place` and `prepare-alt` frames alternate
/// between, the first frame at the first.
pub(super) const SCALES: [f64; 2] = [1.0, 1.1];

/// The scale whose transform sets a fill's level.
const LEVEL_SCALE: f64 = 1.1;

/// The labels of [`SCALES`] in item names.
pub(super) const SCALE_LABELS: [&str; 2] = ["1.0", "1.1"];

/// `m` times the scale `s`: every entry multiplied by `s`.
pub(super) fn scaled(m: Transform, s: f64) -> Transform {
    Transform::new(m.m00 * s, m.m01 * s, m.m10 * s, m.m11 * s)
}

/// The level of `fill`: the smallest power of two at least ‖M‖_F of its
/// transform at scale 1.1, the norm computed as `place`'s G2 computes it.
pub(super) fn level_of(fill: &Fill) -> f64 {
    let m = scaled(fill.transform, LEVEL_SCALE);
    level_for(frobenius([m.m00, m.m01, m.m10, m.m11]))
}

/// The fills of `scene` at `size`, in fill order.
fn scene_fills(scene: &str, size: spinext_core::SurfaceSize) -> Result<Vec<Arc<Fill>>, String> {
    Ok(multiapp(scene, size)?.fills.values().cloned().collect())
}

/// `fills` at each of [`SCALES`], in order.
pub(super) fn scaled_fills(fills: &[Arc<Fill>]) -> [Vec<Fill>; 2] {
    SCALES.map(|s| {
        fills
            .iter()
            .map(|f| Fill {
                path: f.path.clone(),
                rule: f.rule,
                transform: scaled(f.transform, s),
            })
            .collect()
    })
}

/// Every fill flattened at its level, in order; a failure is kept as
/// the fill's result.
pub(super) fn flatten_all(fills: &[Arc<Fill>], levels: &[f64]) -> Vec<Result<FlatPath, Error>> {
    fills
        .iter()
        .zip(levels)
        .map(|(f, &s)| flatten(&f.path, f.rule, s))
        .collect()
}

/// The name of an error's variant, from its `Debug` form.
fn error_name(e: &Error) -> String {
    let d = format!("{e:?}");
    let end = d.find([' ', '(', '{']).unwrap_or(d.len());
    d[..end].to_string()
}

/// The bytes the `flatten` blocks' `outputs_sha256` hashes: for each
/// fill in order, a tag byte; then for a flattened path (tag 0) its rule
/// as one byte (0 non-zero, 1 even-odd), the level, the box, the origin
/// and the half-extent as the little-endian bits of each `f64`, the
/// exponent as a little-endian `i32`, Q_x and Q_y as little-endian
/// `u32`, the number of points as a little-endian `u64` and each point's
/// x and y as little-endian `i32`, the number of subpaths as a
/// little-endian `u64` and each subpath end as a little-endian `u32`;
/// for a failure (tag 1) the length of the error's `Debug` text as a
/// little-endian `u64`, then the text.
pub(super) fn flat_bytes(out: &[Result<FlatPath, Error>]) -> Vec<u8> {
    let mut b = Vec::new();
    for r in out {
        match r {
            Ok(f) => {
                b.push(0);
                b.push(match f.rule {
                    FillRule::NonZero => 0,
                    FillRule::EvenOdd => 1,
                });
                let floats = [f.level]
                    .into_iter()
                    .chain(f.bbox)
                    .chain(f.origin)
                    .chain([f.half_extent]);
                for v in floats {
                    b.extend_from_slice(&v.to_bits().to_le_bytes());
                }
                b.extend_from_slice(&f.exp.to_le_bytes());
                for q in f.q_max {
                    b.extend_from_slice(&q.to_le_bytes());
                }
                b.extend_from_slice(&(f.points.len() as u64).to_le_bytes());
                for p in &f.points {
                    b.extend_from_slice(&p[0].to_le_bytes());
                    b.extend_from_slice(&p[1].to_le_bytes());
                }
                b.extend_from_slice(&(f.subpath_ends.len() as u64).to_le_bytes());
                for e in &f.subpath_ends {
                    b.extend_from_slice(&e.to_le_bytes());
                }
            }
            Err(e) => {
                b.push(1);
                let text = format!("{e:?}");
                b.extend_from_slice(&(text.len() as u64).to_le_bytes());
                b.extend_from_slice(text.as_bytes());
            }
        }
    }
    b
}

/// The SHA-256 of `bytes` in lower-case hex, by the crate's hash.
pub(super) fn sha256(bytes: &[u8]) -> Result<String, String> {
    crate::checksum::checksum_reader(bytes)
        .map_err(|e| format!("outputs hash: {e}"))?
        .sha256
        .ok_or_else(|| "outputs hash: no SHA-256 on this host".to_string())
}

/// The fills of one `place` frame that took the first preparation: by
/// [`Refusal`] kind, in the order `Level`, `Range`, `Origin`, `Matrix`,
/// `Rows`, `Budget`, and by the name of any other error, from `flatten`
/// at setup or from `place`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Fallbacks {
    /// Refusals by kind.
    pub refused: [usize; 6],
    /// Other errors by variant name.
    pub errors: BTreeMap<String, usize>,
}

/// The refusal kinds' names, in [`Fallbacks::refused`]'s order.
const REFUSAL_NAMES: [&str; 6] = ["level", "range", "origin", "matrix", "rows", "budget"];

impl Fallbacks {
    pub(super) fn count(&mut self, e: &Error) {
        match e {
            Error::Refused(r) => {
                let i = match r {
                    Refusal::Level => 0,
                    Refusal::Range => 1,
                    Refusal::Origin => 2,
                    Refusal::Matrix => 3,
                    Refusal::Rows => 4,
                    Refusal::Budget => 5,
                };
                self.refused[i] += 1;
            }
            e => *self.errors.entry(error_name(e)).or_default() += 1,
        }
    }

    /// `level N, range N, origin N, matrix N, rows N, budget N`.
    pub(super) fn refused_item(&self) -> String {
        REFUSAL_NAMES
            .iter()
            .zip(self.refused)
            .map(|(k, n)| format!("{k} {n}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// `none`, or `{variant} N, ...` in name order.
    pub(super) fn errors_item(&self) -> String {
        errors_text(&self.errors)
    }
}

/// `none`, or `{name} N, ...` in name order.
fn errors_text(errors: &BTreeMap<String, usize>) -> String {
    if errors.is_empty() {
        return "none".to_string();
    }
    errors
        .iter()
        .map(|(k, n)| format!("{k} {n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One `place` frame's outputs at one scale: for each fill of `fills`
/// (the scene's fills at that scale) and its flattened path in `flats`,
/// `place` with t = (0, 0) then `transform_flat`; a refusal or error, or
/// a failed flattening, prepares the fill by `spinext_core::prepare` and
/// is counted in the returned [`Fallbacks`].
pub(super) fn place_all(
    fills: &[Fill],
    flats: &[Result<FlatPath, Error>],
) -> Result<(Vec<PreparedFill>, Fallbacks), String> {
    let mut fb = Fallbacks::default();
    let mut out = Vec::with_capacity(fills.len());
    for (fill, flat) in fills.iter().zip(flats) {
        let second = match flat {
            Ok(flat) => place(flat, fill.transform, [0.0, 0.0]).map(|p| transform_flat(flat, &p)),
            Err(e) => Err(*e),
        };
        let pf = match second {
            Ok(pf) => pf,
            Err(e) => {
                fb.count(&e);
                spinext_core::prepare(fill).map_err(|e| format!("prepare: {e:?}"))?
            }
        };
        out.push(pf);
    }
    Ok((out, fb))
}

/// One `prepare-alt` frame's outputs at one scale: every fill of `fills`
/// prepared by `spinext_core::prepare`.
pub(super) fn prepare_all(fills: &[Fill]) -> Result<Vec<PreparedFill>, String> {
    fills
        .iter()
        .map(|f| spinext_core::prepare(f).map_err(|e| format!("prepare: {e:?}")))
        .collect()
}

/// The `flatten` block's state between frames.
struct FlattenAll {
    fills: Vec<Arc<Fill>>,
    levels: Vec<f64>,
    /// The last frame's outputs, dropped in the next frame's setup.
    last: Option<Vec<Result<FlatPath, Error>>>,
}

impl Frames for FlattenAll {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let out = flatten_all(&self.fills, &self.levels);
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("flatten", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some(out);
        Ok(rows(wall, c0, c1))
    }
}

/// The rows of a frame: `prepare_wall` (`wall`, microseconds) and
/// `prepare_cpu` (thread CPU time `c0` to `c1`, nanoseconds, as
/// microseconds).
fn rows(wall: f64, c0: u64, c1: u64) -> FrameOut {
    FrameOut {
        rows: vec![
            ("prepare_wall".to_string(), wall),
            (
                "prepare_cpu".to_string(),
                c1.saturating_sub(c0) as f64 / 1e3,
            ),
        ],
        gpu: None,
        traced: None,
    }
}

/// The `place` and `prepare-alt` blocks' state between frames.
struct Alternating {
    /// The scene's fills at each of [`SCALES`].
    fills: [Vec<Fill>; 2],
    /// The flattened paths (`place`), or none (`prepare-alt`).
    flats: Option<Vec<Result<FlatPath, Error>>>,
    /// Frames run so far, warm-up included; frame n is at scale
    /// `SCALES[n % 2]`.
    frames: usize,
    /// The last frame's scale index and outputs, dropped in the next
    /// frame's setup.
    last: Option<(usize, Vec<PreparedFill>)>,
}

impl Alternating {
    /// The outputs at scale index `i`: by `place` when the block holds
    /// flattened paths, else by `prepare`.
    fn outputs(&self, i: usize) -> Result<(Vec<PreparedFill>, Fallbacks), String> {
        match &self.flats {
            Some(flats) => place_all(&self.fills[i], flats),
            None => Ok((prepare_all(&self.fills[i])?, Fallbacks::default())),
        }
    }
}

impl Frames for Alternating {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let i = self.frames % 2;
        self.frames += 1;
        let span = if self.flats.is_some() {
            "place"
        } else {
            "prepare-alt"
        };
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let (out, _) = self.outputs(i)?;
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin(span, t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some((i, out));
        Ok(rows(wall, c0, c1))
    }
}

/// A block's items, as `Host::block` takes them.
type Items = Vec<(String, String)>;

/// The untimed results of a `flatten` block: its state, its items and
/// the outputs' hash.
fn flatten_setup(
    scene: &str,
    size: spinext_core::SurfaceSize,
) -> Result<(FlattenAll, Items, String), String> {
    let fills = scene_fills(scene, size)?;
    let levels: Vec<f64> = fills.iter().map(|f| level_of(f)).collect();
    let first = flatten_all(&fills, &levels);
    let stored: usize = first
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .map(FlatPath::segment_count)
        .sum();
    let mut errors = BTreeMap::new();
    for e in first.iter().filter_map(|r| r.as_ref().err()) {
        *errors.entry(error_name(e)).or_insert(0usize) += 1;
    }
    let hash = sha256(&flat_bytes(&first))?;
    let items = vec![
        ("fills".to_string(), fills.len().to_string()),
        ("stored_segments".to_string(), stored.to_string()),
        ("flatten_errors".to_string(), errors_text(&errors)),
        ("outputs_sha256".to_string(), hash.clone()),
    ];
    let w = FlattenAll {
        fills,
        levels,
        last: None,
    };
    Ok((w, items, hash))
}

/// The untimed results of a `place` block (`flattened`) or a
/// `prepare-alt` block: its state, its items and the outputs' hash at
/// each scale.
fn alternating_setup(
    scene: &str,
    size: spinext_core::SurfaceSize,
    flattened: bool,
) -> Result<(Alternating, Items, [String; 2]), String> {
    let fills = scene_fills(scene, size)?;
    let mut items = vec![("fills".to_string(), fills.len().to_string())];
    let flats = if flattened {
        let levels: Vec<f64> = fills.iter().map(|f| level_of(f)).collect();
        let flats = flatten_all(&fills, &levels);
        let stored: usize = flats
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .map(FlatPath::segment_count)
            .sum();
        items.push(("stored_segments".to_string(), stored.to_string()));
        Some(flats)
    } else {
        None
    };
    let w = Alternating {
        fills: scaled_fills(&fills),
        flats,
        frames: 0,
        last: None,
    };
    let mut both = Vec::new();
    let mut hashes = [String::new(), String::new()];
    let mut fallbacks = Vec::new();
    for (i, label) in SCALE_LABELS.iter().enumerate() {
        let (out, fb) = w.outputs(i)?;
        let segments: usize = out.iter().map(|f| f.segments.len()).sum();
        let bytes = outputs_bytes(&out);
        hashes[i] = sha256(&bytes)?;
        both.extend_from_slice(&bytes);
        items.push((format!("output_segments_{label}"), segments.to_string()));
        items.push((format!("outputs_sha256_{label}"), hashes[i].clone()));
        fallbacks.push((label, fb));
    }
    items.push(("outputs_sha256".to_string(), sha256(&both)?));
    if flattened {
        for (label, fb) in &fallbacks {
            items.push((format!("refused_{label}"), fb.refused_item()));
            items.push((format!("errors_{label}"), fb.errors_item()));
        }
    }
    Ok((w, items, hashes))
}

/// The unit `flatten:{scene}`: its one block, [`flatten_block`], as the
/// module says, back to back, [`FLAT_FRAMES`] timed frames, probes before
/// and after the block only.
pub(super) fn flatten_part(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    let block = flatten_block(scene);
    let (mut w, items, hash) =
        flatten_setup(scene, h.size()).map_err(|e| format!("{block}: {e}"))?;
    let device =
        MTLCreateSystemDefaultDevice().ok_or_else(|| format!("{block}: no Metal device"))?;
    h.block(
        block.clone(),
        Pace::B2b,
        FLAT_FRAMES,
        &device,
        &mut w,
        items,
    )?;
    let last = w
        .last
        .take()
        .ok_or_else(|| format!("{block}: no timed frame"))?;
    let again = sha256(&flat_bytes(&last)).map_err(|e| format!("{block}: {e}"))?;
    if again != hash {
        return Err(format!(
            "{block}: the last timed frame's outputs hash to {again}, the untimed call's to {hash}"
        ));
    }
    Ok(())
}

/// The unit `place:{scene}`: its one block, [`place_block`], as the
/// module says.
pub(super) fn place_part(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    alternating_part(h, place_block(scene), scene, true)
}

/// The unit `prepare-alt:{scene}`: its one block, [`prepare_alt_block`],
/// as the module says.
pub(super) fn prepare_alt_part(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    alternating_part(h, prepare_alt_block(scene), scene, false)
}

/// A `place` block (`flattened`) or a `prepare-alt` block named `block`,
/// back to back, [`FLAT_FRAMES`] timed frames, probes before and after
/// the block only.
fn alternating_part(
    h: &mut Host<'_>,
    block: String,
    scene: &str,
    flattened: bool,
) -> Result<(), String> {
    let (mut w, items, hashes) =
        alternating_setup(scene, h.size(), flattened).map_err(|e| format!("{block}: {e}"))?;
    let device =
        MTLCreateSystemDefaultDevice().ok_or_else(|| format!("{block}: no Metal device"))?;
    h.block(
        block.clone(),
        Pace::B2b,
        FLAT_FRAMES,
        &device,
        &mut w,
        items,
    )?;
    let (i, last) = w
        .last
        .take()
        .ok_or_else(|| format!("{block}: no timed frame"))?;
    let again = sha256(&outputs_bytes(&last)).map_err(|e| format!("{block}: {e}"))?;
    if again != hashes[i] {
        return Err(format!(
            "{block}: the last timed frame's outputs at scale {} hash to {again}, the untimed \
             call's to {}",
            SCALE_LABELS[i], hashes[i]
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::{Path, PathCommand, Point, SurfaceSize};

    const SIZE: SurfaceSize = SurfaceSize::new(1280, 800);
    const SCENES: [&str; 3] = ["glyph", "line", "paragraph"];

    fn item<'a>(items: &'a [(String, String)], k: &str) -> &'a str {
        &items.iter().find(|(n, _)| n == k).unwrap().1
    }

    /// Two setups of each block of each scene give the same items, hashes
    /// included, and a timed frame's outputs hash as the untimed call's.
    /// Mutation run: `flatten_all` given a level that grows by one ulp
    /// per call (a counter in a `static`), so that a second run flattens
    /// differently: the `flatten` hashes differed and the test failed;
    /// restored.
    #[test]
    fn hashes_stable_across_two_runs() {
        for scene in SCENES {
            let (mut a, ia, ha) = flatten_setup(scene, SIZE).unwrap();
            let (_, ib, hb) = flatten_setup(scene, SIZE).unwrap();
            assert_eq!((&ia, &ha), (&ib, &hb), "flatten:{scene}");
            assert_eq!(item(&ia, "flatten_errors"), "none", "{scene}");
            a.setup().unwrap();
            a.frame().unwrap();
            assert_eq!(sha256(&flat_bytes(a.last.as_ref().unwrap())).unwrap(), ha);
            for flattened in [true, false] {
                let (mut a, ia, ha) = alternating_setup(scene, SIZE, flattened).unwrap();
                let (_, ib, hb) = alternating_setup(scene, SIZE, flattened).unwrap();
                assert_eq!((&ia, &ha), (&ib, &hb), "{scene} {flattened}");
                assert_ne!(ha[0], ha[1], "{scene} {flattened}");
                for _ in 0..2 {
                    a.setup().unwrap();
                    a.frame().unwrap();
                    let (i, out) = a.last.as_ref().unwrap();
                    assert_eq!(sha256(&outputs_bytes(out)).unwrap(), ha[*i]);
                }
            }
        }
    }

    /// For every fill of every scene at both scales, `place_all`'s output
    /// equals `transform_flat` of `place` called directly on the fill's
    /// flattened path at its level with the scaled transform and t = (0,
    /// 0), and no fill of the scenes is refused or fails.
    /// Mutation run: `place_all` with t = (0.5, 0) in place of (0, 0):
    /// the outputs differed and the test failed; restored.
    #[test]
    fn place_output_is_transform_flat_of_place() {
        for scene in SCENES {
            let fills = scene_fills(scene, SIZE).unwrap();
            let (w, items, _) = alternating_setup(scene, SIZE, true).unwrap();
            let flats = w.flats.as_ref().unwrap();
            for (i, &s) in SCALES.iter().enumerate() {
                let (out, fb) = w.outputs(i).unwrap();
                assert_eq!(fb, Fallbacks::default(), "{scene} {s}");
                assert_eq!(out.len(), fills.len());
                for (j, f) in fills.iter().enumerate() {
                    let flat = flatten(&f.path, f.rule, level_of(f)).unwrap();
                    assert_eq!(flats[j].as_ref().unwrap(), &flat);
                    let p = place(&flat, scaled(f.transform, s), [0.0, 0.0]).unwrap();
                    assert_eq!(out[j], transform_flat(&flat, &p), "{scene} {s} fill {j}");
                }
                let label = SCALE_LABELS[i];
                assert_eq!(
                    item(&items, &format!("refused_{label}")),
                    "level 0, range 0, origin 0, matrix 0, rows 0, budget 0"
                );
                assert_eq!(item(&items, &format!("errors_{label}")), "none");
            }
        }
    }

    /// The frames alternate scales from the first frame, at 1.0 first,
    /// whatever the setup between them; each frame's outputs are those of
    /// its scale, for `place` and `prepare-alt`.
    /// Mutation run: `Alternating::frame` taking `i` as `self.frames / 2
    /// % 2`: the third frame's scale was 1.1 and the test failed;
    /// restored.
    #[test]
    fn frames_alternate_scales() {
        for flattened in [true, false] {
            let (mut w, _, hashes) = alternating_setup("glyph", SIZE, flattened).unwrap();
            let mut seen = Vec::new();
            for _ in 0..5 {
                w.setup().unwrap();
                assert!(w.last.is_none());
                w.frame().unwrap();
                let (i, out) = w.last.as_ref().unwrap();
                assert_eq!(sha256(&outputs_bytes(out)).unwrap(), hashes[*i]);
                seen.push(*i);
            }
            assert_eq!(seen, [0, 1, 0, 1, 0], "{flattened}");
        }
    }

    /// `--blocks flat` selects the nine units, which are not in the
    /// default set, and each unit's name parses back to it.
    /// Mutation run: `parse_run_args` without the `flat` arm: the
    /// argument was rejected and the test failed; restored.
    #[test]
    fn flat_group_selects_the_units() {
        use crate::run::parse_run_args;
        use crate::workloads::{FLAT_UNITS, Unit};
        let args = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "flat"])).unwrap();
        assert_eq!(a.units, FLAT_UNITS);
        for u in FLAT_UNITS {
            let a = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(a.units, [u]);
        }
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        assert!(
            !d.units
                .iter()
                .any(|u| matches!(u, Unit::Flatten(_) | Unit::Place(_) | Unit::PrepareAlt(_)))
        );
    }

    /// Refusals and errors are counted by kind, and the fill is prepared
    /// by `spinext_core::prepare`: a fill flattened at a level below its
    /// norm (G2, `Level`), a tall thin rectangle under a strongly
    /// anisotropic transform (G7, `Budget`), and one whose flattening
    /// failed (`InvalidLevel`).
    /// Mutation run: `Fallbacks::count` adding every refusal to index 0:
    /// the counts differed and the test failed; restored.
    #[test]
    fn refusals_are_counted() {
        let rect = |x: f64, w: f64, h: f64| {
            let mut p = Path::new();
            p.commands.push(PathCommand::MoveTo(Point::new(x, 0.0)));
            p.commands.push(PathCommand::LineTo(Point::new(x + w, 0.0)));
            p.commands.push(PathCommand::LineTo(Point::new(x + w, h)));
            p.commands.push(PathCommand::Close);
            p
        };
        let fill = |path: Path, transform: Transform| Fill {
            path,
            rule: FillRule::NonZero,
            transform,
        };
        // ‖M‖_F about 1000 and h about 8000: ε far above 2^−8.
        let thin = Transform::new(1000.0, 0.0, 0.0, 0.001);
        let fills = vec![
            fill(rect(1.0, 4.0, 4.0), Transform::IDENTITY),
            fill(rect(0.0, 4.0, 16_000.0), thin),
            fill(rect(2.0, 4.0, 4.0), Transform::IDENTITY),
        ];
        let flats = vec![
            flatten(&fills[0].path, FillRule::NonZero, 0.5),
            flatten(&fills[1].path, FillRule::NonZero, 1024.0),
            flatten(&fills[2].path, FillRule::NonZero, 0.0),
        ];
        assert!(matches!(flats[2], Err(Error::InvalidLevel)));
        let (out, fb) = place_all(&fills, &flats).unwrap();
        assert_eq!(fb.refused, [1, 0, 0, 0, 0, 1]);
        assert_eq!(
            fb.refused_item(),
            "level 1, range 0, origin 0, matrix 0, rows 0, budget 1"
        );
        assert_eq!(fb.errors_item(), "InvalidLevel 1");
        for (o, f) in out.iter().zip(&fills) {
            assert_eq!(o, &spinext_core::prepare(f).unwrap());
        }
    }
}
