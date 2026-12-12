// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 12: resvg's corpus against resvg's own rendering.

use std::collections::BTreeMap;
use std::io::Write;

use spinext_core::{RasterId, Renderer, Target, TileSize};

use super::{Check, PrepareFn, Recorder, Report, release, render};
use crate::compare::{Exceptions, Outcome, compare_tolerant, dump_on_failure};
use crate::corpus;
use crate::scene::{self, FillId};

/// Check 12 (R36 against a reference renderer). For every entry of
/// `corpus-manifest.txt`: load the SVG, convert it
/// ([`scene::from_corpus`]), prepare and rasterize every fill, render the
/// whole frame onto a (0, 0, 0, 0) target, and compare with
/// [`corpus::render_reference`] using [`compare_tolerant`]. A failed
/// comparison of a path listed in `corpus-exceptions.txt` is excepted,
/// not failed. Preparation, rasterization and render errors are R7
/// failures (the input is valid); comparisons and corpus files that
/// cannot be read are R36 failures.
///
/// When the corpus has not been fetched the check prints a `SKIPPED:`
/// line and reports itself skipped, with no cases.
pub fn check_corpus(prepare: PrepareFn, r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::Corpus);
    let dir = corpus::corpus_tests_dir();
    if !dir.is_dir() {
        // Written to the stderr handle directly, not with eprintln!, so a
        // test harness does not capture it and the skip is always visible.
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED: conformance check 12 (corpus): resvg corpus absent; \
             run spinext/scripts/fetch-corpus.sh to fetch it"
        );
        rec.skip();
        return rec.finish();
    }
    let manifest = match std::fs::read_to_string(corpus::manifest_path()) {
        Ok(text) => text,
        Err(e) => {
            rec.fail("R36", "corpus-manifest.txt", "readable", e);
            return rec.finish();
        }
    };
    let exceptions = match Exceptions::load() {
        Ok(ex) => ex,
        Err(e) => {
            rec.fail("R36", "corpus-exceptions.txt", "readable", e);
            return rec.finish();
        }
    };
    for rel in corpus::manifest_entries(&manifest) {
        rec.case();
        let path = dir.join(rel);
        let loaded = corpus::load_svg(&path)
            .and_then(|scene| corpus::render_reference(&path).map(|reference| (scene, reference)));
        let (scene, reference) = match loaded {
            Ok(pair) => pair,
            Err(e) => {
                rec.fail("R36", rel, "the SVG loads and renders with resvg", e);
                continue;
            }
        };
        let desc = scene::from_corpus(&scene);

        let mut rasters: BTreeMap<FillId, RasterId> = BTreeMap::new();
        let mut made = true;
        for (&id, fill) in &desc.fills {
            let raster = match prepare(fill) {
                Ok(prepared) => r.rasterize(&prepared),
                Err(e) => Err(e),
            };
            match raster {
                Ok(raster) => {
                    rasters.insert(id, raster);
                }
                Err(e) => {
                    if exceptions.outcome(rel, false) == Outcome::Failed {
                        rec.fail("R7", format!("{rel}, {id}"), "a raster", e);
                    }
                    made = false;
                    break;
                }
            }
        }
        if made {
            let mut target = Target::new(desc.frame.size);
            match desc.to_frame(&rasters) {
                Ok(frame) => {
                    if render(&mut rec, r, "R7", rel, &frame, TileSize::T8, &mut target) {
                        let cmp = compare_tolerant(&target, &reference);
                        if exceptions.outcome(rel, cmp.passes()) == Outcome::Failed {
                            let _ = dump_on_failure(rel, &target, &reference);
                            rec.fail("R36", rel, "within tolerance of resvg", cmp);
                        }
                    }
                }
                // Unreachable: `from_corpus()` names only fills it holds and
                // `made` means every one was rasterized. Kept so that the
                // check records a failure rather than panicking if that
                // changes.
                Err(id) => rec.fail("R36", rel, "every fill converted", format!("{id} missing")),
            }
        }
        for (_, raster) in rasters {
            release(&mut rec, r, "R7", rel, raster);
        }
    }
    rec.finish()
}
