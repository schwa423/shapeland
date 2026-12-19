// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One more chain's cost (design/017's experiment before the build, item
//! 3): the units `frame-chains-base:{scene}` and
//! `frame-chains-plus1:{scene}` for Tiger and Paris-30k at 1280 × 800
//! ([`super::super::FLAT_FRAME_CHAINS_UNITS`]), one block each
//! ([`super::super::frame_chains_block`]).
//!
//! Each is the `frame-flat-metal` block of its scene ([`super`]): the
//! same setup (the fills by `place` and `transform_flat`, `metal`'s
//! frames equal to `simd`'s for both views), the same frames and rows.
//! The base block leaves the renderer's piece capacity (2^21); the plus
//! block forces it lower through the renderer's `force_piece_capacity`
//! hook, to the largest capacity at which `plan_flush`'s rule
//! ([`plan_chains`] on the fills' actual counts, [`actual_of`]) cuts
//! each view's queue into exactly one more chain than at 2^21 with no
//! fill over the capacity (chunked).
//!
//! Before timing, both blocks draw each view once more and check the
//! renderer's flush log: its chains equal the rule's count at the
//! block's capacity, no fill chunked, and the pixels hash as the setup's
//! frame of that view at 2^21 (so the plus block's pixels equal the base
//! block's). Items: `frame-flat-metal`'s, then `piece_capacity` and
//! `chains_A`, `chains_B` (and in the plus block `chains_A_at_2^21`,
//! `chains_B_at_2^21`).

use spinext_core::layout::BATCH_PIECE_MAX_BITS;
use spinext_metal::renderer::testing::Hooks;

use super::{Items, MetalFrames, frame_metal_setup, frames_of, labels, sha256};
use crate::workloads::flat_bench::counts::{CHAIN_CAPACITY, Queued, actual_of, plan_chains};
use crate::workloads::frame_chains_block;
use crate::workloads::host::{Host, Pace};

/// Each view's queue as `plan_flush` sees it: per fill, its actual piece
/// bound and box.
fn queues(w: &mut MetalFrames) -> Result<[Vec<Queued>; 2], String> {
    let mut out = [Vec::new(), Vec::new()];
    for (i, q) in out.iter_mut().enumerate() {
        let (list, _) = w.source.outputs(i)?;
        *q = list
            .iter()
            .map(|pf| {
                let a = actual_of(pf);
                Queued {
                    pieces: a.pieces,
                    rows: a.bound.2,
                    columns: a.bound.3,
                }
            })
            .collect();
    }
    Ok(out)
}

/// The chains and chunked fills of `q` at `capacity`.
fn plan(q: &[Queued], capacity: u64) -> (u64, u64) {
    let p = plan_chains(q, capacity, Some(BATCH_PIECE_MAX_BITS));
    (p.chains, p.chunked)
}

/// The largest capacity at which every queue of `qs` cuts exactly one
/// more chain than at [`CHAIN_CAPACITY`], none chunked: the largest at
/// which each cuts at least one more, found by bisection between the
/// largest fill's bound and 2^21, then checked; an error when there is
/// none.
pub(super) fn capacity_for_one_more(qs: &[Vec<Queued>]) -> Result<u64, String> {
    let base: Vec<u64> = qs.iter().map(|q| plan(q, CHAIN_CAPACITY).0).collect();
    let more = |c: u64| qs.iter().zip(&base).all(|(q, &b)| plan(q, c).0 > b);
    let lo = qs
        .iter()
        .flatten()
        .map(|q| q.pieces)
        .max()
        .unwrap_or(0)
        .max(1);
    if !more(lo) {
        return Err(format!(
            "no capacity of at least the largest fill's bound {lo} cuts one more chain in every \
             view (chains at 2^21: {base:?})"
        ));
    }
    // more(lo) holds and more(CHAIN_CAPACITY) does not.
    let (mut lo, mut hi) = (lo, CHAIN_CAPACITY);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if more(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    for (q, &b) in qs.iter().zip(&base) {
        let (chains, chunked) = plan(q, lo);
        if chains != b + 1 || chunked != 0 {
            return Err(format!(
                "at capacity {lo} a view cuts {chains} chains ({chunked} chunked), not {}",
                b + 1
            ));
        }
    }
    Ok(lo)
}

/// Draws each view of `w` once at the renderer's current capacity and
/// checks the flush log against the rule's `chains` (none chunked) and
/// the pixels against the setup's `hashes`.
fn check_views(w: &mut MetalFrames, chains: &[u64; 2], hashes: &[String; 2]) -> Result<(), String> {
    for i in 0..2 {
        let (list, _) = w.source.outputs(i)?;
        let pixels = w.draw(i, &list)?;
        let log = w.r.flush_log();
        let label = ["A", "B"][i];
        if u64::from(log.chains) != chains[i] || log.chunked_fills != 0 {
            return Err(format!(
                "view {label}: the flush cut {} chains with {} chunked fills, the rule {}",
                log.chains, log.chunked_fills, chains[i]
            ));
        }
        if sha256(&pixels)? != hashes[i] {
            return Err(format!(
                "view {label}: the pixels differ from the frame at a capacity of 2^21"
            ));
        }
    }
    Ok(())
}

/// Sets up `w`'s capacity for its block (`plus`: one more chain per
/// view) and checks it; returns the items it adds and each view's
/// chains at the block's capacity.
pub(super) fn set_capacity(
    w: &mut MetalFrames,
    hashes: &[String; 2],
    plus: bool,
) -> Result<(Items, [u64; 2]), String> {
    let qs = queues(w)?;
    let base = [
        plan(&qs[0], CHAIN_CAPACITY).0,
        plan(&qs[1], CHAIN_CAPACITY).0,
    ];
    check_views(w, &base, hashes)?;
    let mut items = Vec::new();
    let chains = if plus {
        let c = capacity_for_one_more(&qs)?;
        w.r.force_piece_capacity(u32::try_from(c).map_err(|e| e.to_string())?);
        let chains = [base[0] + 1, base[1] + 1];
        check_views(w, &chains, hashes)?;
        items.push(("piece_capacity".to_string(), c.to_string()));
        chains
    } else {
        items.push(("piece_capacity".to_string(), CHAIN_CAPACITY.to_string()));
        base
    };
    for (i, label) in ["A", "B"].iter().enumerate() {
        items.push((format!("chains_{label}"), chains[i].to_string()));
    }
    if plus {
        for (i, label) in ["A", "B"].iter().enumerate() {
            items.push((format!("chains_{label}_at_2^21"), base[i].to_string()));
        }
    }
    Ok((items, chains))
}

/// The unit `frame-chains-plus1:{scene}` (`plus`) or
/// `frame-chains-base:{scene}`: its block, as the module says, back to
/// back, probes before and after the block only.
pub(in crate::workloads) fn chains_part(
    h: &mut Host<'_>,
    scene: &str,
    plus: bool,
) -> Result<(), String> {
    use objc2::Message;
    let block = frame_chains_block(scene, plus);
    let fail = |e: String| format!("{block}: {e}");
    let (mut w, mut items, hashes) = frame_metal_setup(scene, h.size(), true).map_err(fail)?;
    let (more, chains) = set_capacity(&mut w, &hashes, plus).map_err(fail)?;
    items.extend(more);
    let device = w.r.device().retain();
    let frames = frames_of(scene);
    h.block(block.clone(), Pace::B2b, frames, &device, &mut w, items)?;
    let (i, _, token) = w.last.take().ok_or_else(|| fail("no timed frame".into()))?;
    let again = sha256(&token.pixels()).map_err(fail)?;
    if again != hashes[i] {
        return Err(fail(format!(
            "the last timed frame's pixels at {} hash to {again}, the setup frame's to {}",
            labels(scene)[i],
            hashes[i]
        )));
    }
    drop(token);
    let log = w.r.flush_log();
    if u64::from(log.chains) != chains[i] {
        return Err(fail(format!(
            "the last timed frame's flush cut {} chains, not {}",
            log.chains, chains[i]
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Mutations, run and restored (D-19): listed on each test.

    use spinext_metal::renderer::MetalRenderer;

    use super::super::{bench_source, simd_bytes};
    use super::*;
    use crate::demo::scenes::{BenchScene, Home, TIGER};
    use crate::workloads::bench::BenchKind;
    use crate::workloads::bench_blocks::bench_scene;
    use crate::workloads::flat_bench::with_views;
    use crate::workloads::host::Frames;

    fn q(pieces: u64) -> Queued {
        Queued {
            pieces,
            rows: 1,
            columns: 1,
        }
    }

    /// The capacity found cuts exactly one more chain in each queue and
    /// is the largest that does: one more unit gives the base count in
    /// some queue. A queue that cannot take one more chain without
    /// chunking is an error.
    /// Mutation run: `capacity_for_one_more` returning `hi` in place of
    /// `lo`: at that capacity a queue cut its base count and the test
    /// failed; restored.
    #[test]
    fn one_more_chain_at_the_largest_capacity() {
        let big = CHAIN_CAPACITY / 2;
        let qs = vec![
            vec![q(big), q(big), q(100), q(7)],
            vec![q(big - 50), q(big), q(30)],
        ];
        let c = capacity_for_one_more(&qs).unwrap();
        for qq in &qs {
            let base = plan(qq, CHAIN_CAPACITY).0;
            assert_eq!(plan(qq, c), (base + 1, 0));
        }
        assert!(
            qs.iter()
                .any(|qq| plan(qq, c + 1).0 == plan(qq, CHAIN_CAPACITY).0)
        );
        // One fill alone: no capacity of at least its bound cuts two.
        assert!(capacity_for_one_more(&[vec![q(10)]]).is_err());
    }

    /// `--blocks flat-frame-chains` selects the four units, each also by
    /// name, none in the default set; their block names are distinct and
    /// end with the capacity.
    /// Mutation run: `parse_run_args` without the `flat-frame-chains`
    /// arm: the argument was rejected and the test failed; restored.
    #[test]
    fn flat_frame_chains_group_selects_the_units() {
        use crate::run::parse_run_args;
        use crate::workloads::{FLAT_FRAME_CHAINS_UNITS, Unit};
        let args = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "flat-frame-chains"])).unwrap();
        assert_eq!(a.units, FLAT_FRAME_CHAINS_UNITS);
        let mut names = std::collections::HashSet::new();
        for u in FLAT_FRAME_CHAINS_UNITS {
            let a = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(a.units, [u]);
            let name = match u {
                Unit::FrameChainsBase(s) => frame_chains_block(s, false),
                Unit::FrameChainsPlus(s) => frame_chains_block(s, true),
                _ => panic!("{u:?}"),
            };
            assert!(name.contains("piece capacity"), "{name}");
            assert!(names.insert(name));
        }
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        assert!(
            !d.units
                .iter()
                .any(|u| matches!(u, Unit::FrameChainsBase(_) | Unit::FrameChainsPlus(_)))
        );
    }

    /// On the GPU (only with `SPINEXT_REQUIRE_METAL=1`): a bench-shaped
    /// scene with several fills, zoom views A and B by `place`: at the
    /// forced capacity the renderer's flush cuts one more chain than at
    /// 2^21 in each view, as the rule says, none chunked, with the same
    /// pixels; the base setup keeps 2^21.
    /// Mutation run: `set_capacity` expecting the base counts after
    /// forcing (`let chains = base;`): the flush log's count was one more
    /// and the test failed; restored.
    #[test]
    fn forced_capacity_cuts_one_more_chain_with_equal_pixels() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6"><circle cx="30" cy="55" r="18" fill="#20a040"/></g>
  <circle cx="75" cy="60" r="15" fill="#a0a020"/>
</svg>"##;
        let dims = (320, 200);
        let scene = BenchScene {
            home: Home::SceneSize,
            ..TIGER
        };
        for plus in [false, true] {
            let (demo, home) = bench_scene(&scene, SCENE, dims).unwrap();
            let b = with_views(demo, home, dims, BenchKind::Zoom, "test").unwrap();
            let (source, templates, _, size) = bench_source(b, 9, true).unwrap();
            let mut r = MetalRenderer::new().unwrap();
            r.set_probe(false).unwrap();
            let mut w = MetalFrames {
                r,
                source,
                templates,
                frames: 0,
                last: None,
                released: Vec::new(),
            };
            let mut hashes = [String::new(), String::new()];
            for (i, hash) in hashes.iter_mut().enumerate() {
                let (list, _) = w.source.outputs(i).unwrap();
                let got = w.draw(i, &list).unwrap();
                assert_eq!(got, simd_bytes(&w.templates[i], &list, size).unwrap());
                *hash = sha256(&got).unwrap();
            }
            let (items, chains) = set_capacity(&mut w, &hashes, plus).unwrap();
            let capacity: u64 = items[0].1.parse().unwrap();
            if plus {
                assert!(capacity < CHAIN_CAPACITY);
                let base: u64 = items[3].1.parse().unwrap();
                assert_eq!(chains[0], base + 1);
            } else {
                assert_eq!(capacity, CHAIN_CAPACITY);
            }
            // A timed frame (view A) keeps the count.
            w.setup().unwrap();
            w.frame().unwrap();
            assert_eq!(u64::from(w.r.flush_log().chains), chains[0]);
        }
    }
}
