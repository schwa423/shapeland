// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 11: seeded frame sequences, incremental equals fresh (R44, R46,
//! P2).

use spinext_core::{Renderer, SurfaceSize, TileSize};

use super::{Check, PrepareFn, Recorder, Report};
use crate::compare::compare_exact;
use crate::generate::{self, StepKind};
use crate::play::{DamageMode, Reuse, play};

/// The seeds of the sequences check 11 plays.
pub const SEQUENCE_SEEDS: [u64; 8] = [
    0x5E9_0001, 0x5E9_0002, 0x5E9_0003, 0x5E9_0004, 0x5E9_0005, 0x5E9_0006, 0x5E9_0007, 0x5E9_0008,
];

/// The number of steps in each sequence check 11 plays.
pub const SEQUENCE_STEPS: usize = 24;

/// The surface of the sequences check 11 plays: not a multiple of any
/// tile size, so grown damage is clipped at the right and bottom edges.
pub const SEQUENCE_SURFACE: SurfaceSize = SurfaceSize::new(37, 29);

/// Check 11 (R44, R46, P2). For each seed of [`SEQUENCE_SEEDS`] and each
/// tile size 4, 8 and 16, the sequence played with retained rasters and
/// each step's damage equals, frame by frame and byte for byte, the same
/// sequence played with every raster rebuilt and the whole surface
/// damaged. Both carry the target forward and a full render writes every
/// pixel, so equality on every frame shows that the minimal damage
/// covered every change and that retained rasters behave as rebuilt ones.
///
/// A difference is attributed by also playing rebuilt rasters with each
/// step's damage: if that differs from the retained play, retention is at
/// fault (P2 when the step moved an instance by whole pixels, else R46);
/// otherwise the damage render is (R44). A play that fails is an R46
/// failure. If the attributing play itself fails, nothing is learned
/// about damage, so the difference is reported under R46 with
/// "attribution play failed" in its expectation, not under R44.
pub fn check_sequences(prepare: PrepareFn, r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::Sequences);
    for seed in SEQUENCE_SEEDS {
        let sequence = generate::sequence(seed, SEQUENCE_SURFACE, SEQUENCE_STEPS);
        for tile in TileSize::ALL {
            let name = format!("sequence seed {seed:#x} T{}", tile.pixels());
            let mut run = |rec: &mut Recorder, reuse, damage| match play(
                &sequence, prepare, r, reuse, damage, tile,
            ) {
                Ok(targets) => Some(targets),
                Err(e) => {
                    rec.fail(
                        "R46",
                        format!("{name}, {reuse:?} {damage:?}"),
                        "the sequence plays",
                        e,
                    );
                    None
                }
            };
            let incremental = run(&mut rec, Reuse::Retain, DamageMode::Minimal);
            let fresh = run(&mut rec, Reuse::Rebuild, DamageMode::Full);
            let (Some(incremental), Some(fresh)) = (incremental, fresh) else {
                rec.case();
                continue;
            };
            let mut rebuilt_minimal = None;
            for (k, (a, b)) in incremental.iter().zip(&fresh).enumerate() {
                rec.case();
                let cmp = compare_exact(a, b);
                if cmp.equal() {
                    continue;
                }
                let kind = match k {
                    0 => "initial frame".to_owned(),
                    _ => format!("after step {}", sequence.steps[k - 1].kind),
                };
                let c = rebuilt_minimal
                    .get_or_insert_with(|| run(&mut rec, Reuse::Rebuild, DamageMode::Minimal));
                let expected = "the frame rebuilt with full damage";
                let (rule, expected) = match c {
                    Some(c) if !compare_exact(a, &c[k]).equal() => {
                        if k > 0 && sequence.steps[k - 1].kind == StepKind::MoveWhole {
                            ("P2", expected.to_owned())
                        } else {
                            ("R46", expected.to_owned())
                        }
                    }
                    Some(_) => ("R44", expected.to_owned()),
                    None => (
                        "R46",
                        format!("{expected} (attribution play failed, so not attributed)"),
                    ),
                };
                rec.fail(
                    rule,
                    format!("{name}, frame {k} ({kind}), retained with minimal damage"),
                    expected,
                    cmp,
                );
            }
        }
    }
    rec.finish()
}
