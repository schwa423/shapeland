// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu` against the conformance suite (R47).
//!
//! Each test calls the test kit's per-check functions and requires every
//! check it covers to have run cases, found no failures and not been
//! skipped. The one exception is check 12, which may skip when resvg's
//! corpus is absent unless `SPINEXT_REQUIRE_CORPUS` is set; its
//! `SKIPPED:` line is then printed by the test kit. Every failure message
//! prints the report, which names the rule and the case.
//!
//! Check 14 (clipped frames) is also run here against deliberately wrong
//! compositors ([`ClipCompositor`]), which use `cpu` for rasters only: the
//! check must fail each, under the rules named, and pass the correct one.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Error, FillRule, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize,
    in_written_set, validate_render,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::conformance::{self, Check, Report};

/// What to do when check 12 is skipped for want of the corpus.
const FETCH_CORPUS: &str = "check 12 is skipped when resvg's corpus is absent; \
                            run spinext/scripts/fetch-corpus.sh to fetch it";

/// Whether `check` may have been skipped: only check 12, and only when
/// the corpus is not required.
fn may_skip(check: Check) -> bool {
    check == Check::Corpus && !conformance::corpus_required()
}

/// Requires that every check in `checks` ran with cases, found no
/// failures and was not skipped, and that the report as a whole has no
/// failures and no skipped check. A check that [`may_skip`] may instead
/// have been skipped.
#[track_caller]
fn assert_clean(report: &Report, checks: &[Check]) {
    for &check in checks {
        let n = check.number();
        let title = check.title();
        let summary = report
            .summary(check)
            .unwrap_or_else(|| panic!("check {n} ({title}) did not report\n{report}"));
        if summary.skipped && may_skip(check) {
            continue;
        }
        if summary.skipped {
            let hint = if check == Check::Corpus {
                FETCH_CORPUS
            } else {
                "it must run"
            };
            panic!("check {n} ({title}) was skipped: {hint}\n{report}");
        }
        assert!(
            summary.cases > 0,
            "check {n} ({title}) ran no cases\n{report}"
        );
        assert_eq!(
            summary.failures, 0,
            "check {n} ({title}) found failures\n{report}"
        );
    }
    assert!(report.is_ok(), "conformance failures\n{report}");
    let skipped: Vec<Check> = report.skipped().filter(|&c| !may_skip(c)).collect();
    assert!(
        skipped.is_empty(),
        "checks {skipped:?} skipped: {FETCH_CORPUS}\n{report}"
    );
}

/// Checks 2 to 7: raster values, P1 segment order, P2 whole-pixel
/// translation, P3 and R35 coverage, P4 shared edges (section 4 and
/// R35), and the R36 accuracy bound against the exact-area oracle.
#[test]
fn checks_2_to_7_rasters_geometry_and_accuracy() {
    let mut r = CpuRenderer::new();
    let mut report = Report::default();
    report.merge(conformance::check_raster_values(&mut r));
    report.merge(conformance::check_p1_order(&mut r));
    report.merge(conformance::check_p2_translation(&mut r));
    report.merge(conformance::check_p3_r35_coverage(&mut r));
    report.merge(conformance::check_p4_shared_edges(&mut r));
    report.merge(conformance::check_r36_accuracy(
        spinext_core::prepare,
        &mut r,
    ));
    assert_clean(
        &report,
        &[
            Check::RasterValues,
            Check::P1Order,
            Check::P2Translation,
            Check::P3R35Coverage,
            Check::P4SharedEdges,
            Check::R36Accuracy,
        ],
    );
}

/// Checks 8 to 12: frames, damage and tile sizes (R43 to R45), reuse
/// (R46), seeded frame sequences, and resvg's corpus.
#[test]
fn checks_8_to_12_frames_damage_reuse_sequences_and_corpus() {
    let mut r = CpuRenderer::new();
    let mut report = Report::default();
    report.merge(conformance::check_frames(&mut r));
    report.merge(conformance::check_damage(&mut r));
    report.merge(conformance::check_reuse(&mut r));
    report.merge(conformance::check_sequences(spinext_core::prepare, &mut r));
    report.merge(conformance::check_corpus(spinext_core::prepare, &mut r));
    assert_clean(
        &report,
        &[
            Check::Frames,
            Check::Damage,
            Check::Reuse,
            Check::Sequences,
            Check::Corpus,
        ],
    );
}

/// Check 14: frames with group clips (R47 item 11).
#[test]
fn check_14_clipped_frames() {
    let mut r = CpuRenderer::new();
    let report = conformance::check_clipped_frames(spinext_core::prepare, &mut r);
    assert_clean(&report, &[Check::ClippedFrames]);
}

/// Check 15: frames with images (R47 item 12). Outside `run_all()`.
#[test]
#[ignore = "i3"]
fn check_15_images() {
    let mut r = CpuRenderer::new();
    let report = conformance::check_images(spinext_core::prepare, &mut r);
    assert_clean(&report, &[Check::Images]);
}

/// The whole suite through `run_all()`, as every implementation runs it:
/// all conformance checks (1 to 12 and 14) pass, and none is skipped
/// except check 12 when the corpus is absent and `SPINEXT_REQUIRE_CORPUS`
/// is not set.
#[test]
fn whole_suite() {
    let mut r = CpuRenderer::new();
    let report = conformance::run_all(spinext_core::prepare, &mut r);
    conformance::assert_conforms(&report);
    assert_clean(&report, &Check::ALL);
}

// ------------------------------------------- check 14 against wrong compositors

/// How a [`ClipCompositor`] composites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipFault {
    /// R40 and R48 as written.
    None,
    /// Ignores every group clip: c_g = 255.
    IgnoresClips,
    /// Isolates every group, even where its factor is 255, which example
    /// 9.7 shows changes a byte.
    IsolatesEveryGroup,
    /// Passes through every group of opacity 255, even where its clip
    /// coverage is below 255.
    PassesThroughOpaque,
    /// Reads the clip raster's coverage at the surface pixel, without the
    /// clip's offset.
    ClipWithoutOffset,
    /// Applies the clip to each instance's coverage instead of to the
    /// group's buffer: a group's factor is its opacity, and an instance's
    /// coverage is scaled by the clip coverage of every clipped group on
    /// its chain.
    ClipPerInstance,
    /// Adds 1 to every clip coverage below 255.
    ClipCoveragePlusOne,
    /// Rounds a clip coverage c with 0 < c ≤ [`ROUNDED_MARGIN`] down to 0
    /// and one with 255 − [`ROUNDED_MARGIN`] ≤ c < 255 up to 255, so it is
    /// wrong only at a clip's partly covered pixels.
    ClipCoverageRounded,
    /// Reads every clip raster under the fill rule it does not have.
    ClipOtherRule,
}

/// How far from 0 or 255 a clip coverage is rounded to it by
/// [`ClipFault::ClipCoverageRounded`]. R36's bound at a pixel one edge
/// crosses is about 4.5 levels and at three edges about 12.6, so the
/// fault exceeds it at many partly covered pixels. Its error, at most
/// this margin plus `cpu`'s own, stays under about 40.7, the bound at one
/// edge with the per-edge term ten times larger, so a bound loosened that
/// much lets it pass.
const ROUNDED_MARGIN: u32 = 24;

/// A raster's value and fill rule, as R31 to R33 read them.
struct Coverage {
    /// Row j's nonzero (i, cover, area), ascending i.
    rows: BTreeMap<i32, Vec<(i32, i64, i64)>>,
    rule: FillRule,
}

impl Coverage {
    fn new(value: &RasterValue, rule: FillRule) -> Self {
        let mut rows: BTreeMap<i32, Vec<(i32, i64, i64)>> = BTreeMap::new();
        for (i, j, cover, area) in value.iter() {
            rows.entry(j).or_default().push((i, cover, area));
        }
        Self { rows, rule }
    }

    /// R31 to R33: the coverage of raster pixel (i, j).
    fn at(&self, i: i64, j: i64) -> u32 {
        self.at_under(i, j, self.rule)
    }

    /// The coverage of raster pixel (i, j) as R31 to R33 give it under
    /// `rule`.
    fn at_under(&self, i: i64, j: i64, rule: FillRule) -> u32 {
        let Some(row) = i32::try_from(j).ok().and_then(|j| self.rows.get(&j)) else {
            return 0;
        };
        let mut v = 0i64;
        for &(i2, cover, area) in row {
            let i2 = i64::from(i2);
            if i2 <= i {
                v += 64 * cover;
            }
            if i2 == i {
                v -= area;
            }
        }
        let v = match rule {
            FillRule::NonZero => v.unsigned_abs().min(2048),
            FillRule::EvenOdd => {
                let m = v.unsigned_abs() % 4096;
                if m > 2048 { 4096 - m } else { m }
            }
        };
        ((255 * v + 1024) / 2048) as u32
    }
}

/// R4.
fn div255(v: u32) -> u32 {
    (v + 128 + ((v + 128) >> 8)) >> 8
}

/// R39.
fn over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    std::array::from_fn(|c| {
        (u32::from(src[c]) + div255(u32::from(dst[c]) * (255 - u32::from(src[3])))) as u8
    })
}

/// A renderer whose rasters are `cpu`'s and whose compositing is its own:
/// R40 and R48 pixel by pixel on the pixels of D_T, with the fault given.
/// Validation is `spinext-core`'s.
struct ClipCompositor {
    fault: ClipFault,
    cpu: CpuRenderer,
    rasters: BTreeMap<RasterId, Coverage>,
}

impl ClipCompositor {
    fn new(fault: ClipFault) -> Self {
        Self {
            fault,
            cpu: CpuRenderer::new(),
            rasters: BTreeMap::new(),
        }
    }

    /// The clip coverage of group `g` at surface pixel (x, y).
    fn clip_coverage(&self, f: &Frame, g: u32, x: i64, y: i64) -> u32 {
        let group = f.group(g).expect("validated");
        match group.clip {
            None => 255,
            Some(_) if self.fault == ClipFault::IgnoresClips => 255,
            Some(clip) if self.fault == ClipFault::ClipWithoutOffset => {
                self.rasters[&clip.raster].at(x, y)
            }
            Some(clip) => {
                let raster = &self.rasters[&clip.raster];
                let (i, j) = (x - i64::from(clip.dx), y - i64::from(clip.dy));
                let c = if self.fault == ClipFault::ClipOtherRule {
                    let other = match raster.rule {
                        FillRule::NonZero => FillRule::EvenOdd,
                        FillRule::EvenOdd => FillRule::NonZero,
                    };
                    raster.at_under(i, j, other)
                } else {
                    raster.at(i, j)
                };
                match self.fault {
                    ClipFault::ClipCoveragePlusOne if c < 255 => c + 1,
                    ClipFault::ClipCoverageRounded if (1..=ROUNDED_MARGIN).contains(&c) => 0,
                    ClipFault::ClipCoverageRounded if (255 - ROUNDED_MARGIN..255).contains(&c) => {
                        255
                    }
                    _ => c,
                }
            }
        }
    }

    /// Group g's factor at (x, y), and whether it is isolated there.
    fn factor(&self, f: &Frame, g: u32, x: i64, y: i64) -> (u32, bool) {
        let o = u32::from(f.group(g).expect("validated").opacity);
        let fg = match self.fault {
            ClipFault::ClipPerInstance => o,
            ClipFault::PassesThroughOpaque if o == 255 => 255,
            _ => div255(self.clip_coverage(f, g, x, y) * o),
        };
        let isolated = fg < 255 || self.fault == ClipFault::IsolatesEveryGroup;
        (fg, isolated)
    }

    /// F(x, y) by R40's stack procedure, with the fault.
    fn pixel(&self, f: &Frame, x: i64, y: i64) -> [u8; 4] {
        let mut stack = vec![f.background.to_bytes()];
        // The open groups: (group, factor, isolated).
        let mut open: Vec<(u32, u32, bool)> = Vec::new();
        let close = |stack: &mut Vec<[u8; 4]>, fg: u32, isolated: bool| {
            if isolated {
                let t = stack.pop().expect("an isolated group pushed a level");
                let t = t.map(|c| div255(u32::from(c) * fg) as u8);
                let top = stack.last_mut().expect("the root stays");
                *top = over(t, *top);
            }
        };
        for k in &f.instances {
            let chain = f.chain(k.group);
            while !chain.starts_with(&open.iter().map(|o| o.0).collect::<Vec<_>>()) {
                let (_, fg, iso) = open.pop().expect("an open group");
                close(&mut stack, fg, iso);
            }
            while open.len() < chain.len() {
                let g = chain[open.len()];
                let (fg, iso) = self.factor(f, g, x, y);
                if iso {
                    stack.push([0; 4]);
                }
                open.push((g, fg, iso));
            }
            let inside = i64::from(k.clip.x0) <= x
                && x < i64::from(k.clip.x1)
                && i64::from(k.clip.y0) <= y
                && y < i64::from(k.clip.y1);
            let mut cov = if inside {
                self.rasters[&k.raster].at(x - i64::from(k.dx), y - i64::from(k.dy))
            } else {
                0
            };
            if self.fault == ClipFault::ClipPerInstance {
                for &g in &chain {
                    cov = div255(cov * self.clip_coverage(f, g, x, y));
                }
            }
            let s = div255(cov * u32::from(k.opacity));
            let src = k.color.to_bytes().map(|c| div255(u32::from(c) * s) as u8);
            let top = stack.last_mut().expect("the root stays");
            *top = over(src, *top);
        }
        while let Some((_, fg, iso)) = open.pop() {
            close(&mut stack, fg, iso);
        }
        stack[0]
    }
}

impl Renderer for ClipCompositor {
    fn name(&self) -> &str {
        "clip-compositor"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let id = self.cpu.rasterize(fill)?;
        let value = self.cpu.raster_value(id)?;
        self.rasters.insert(id, Coverage::new(&value, fill.rule));
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.cpu.release(raster)?;
        self.rasters.remove(&raster);
        Ok(())
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.cpu.raster_value(raster)
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.rasters.contains_key(&id))?;
        let size = frame.size;
        for y in 0..size.height {
            for x in 0..size.width {
                if in_written_set(&frame.damage, tile, size, x as i32, y as i32) {
                    let p = self.pixel(frame, x.into(), y.into());
                    target.set_pixel(x, y, spinext_core::Color::from_bytes(p));
                }
            }
        }
        Ok(())
    }
}

/// Runs check 14 against a [`ClipCompositor`] with `fault` and returns the
/// rules its failures name.
fn clip_rules(fault: ClipFault) -> (Report, BTreeSet<&'static str>) {
    let mut r = ClipCompositor::new(fault);
    let report = conformance::check_clipped_frames(spinext_core::prepare, &mut r);
    assert!(r.rasters.is_empty(), "{fault:?}: rasters still held");
    let rules = report
        .failures_of(Check::ClippedFrames)
        .map(|f| f.rule)
        .collect();
    (report, rules)
}

/// Requires check 14 to fail against `fault` under every rule in `must`
/// and under no rule outside `may` (which includes `must`). Returns the
/// report.
#[track_caller]
fn assert_clip_check_fails(fault: ClipFault, must: &[&str], may: &[&str]) -> Report {
    let (report, rules) = clip_rules(fault);
    let summary = report.summary(Check::ClippedFrames).expect("check ran");
    assert!(summary.failures > 0, "{fault:?}: no failure\n{report}");
    for rule in must {
        assert!(
            rules.contains(rule),
            "{fault:?}: no {rule} in {rules:?}\n{report}"
        );
    }
    for rule in &rules {
        assert!(
            must.contains(rule) || may.contains(rule),
            "{fault:?}: unexpected rule {rule}\n{report}"
        );
    }
    report
}

#[test]
fn check_14_passes_a_correct_compositor() {
    let (report, rules) = clip_rules(ClipFault::None);
    assert!(rules.is_empty(), "{report}");
    assert_clean(&report, &[Check::ClippedFrames]);
}

#[test]
fn check_14_fails_a_compositor_that_ignores_clips() {
    assert_clip_check_fails(ClipFault::IgnoresClips, &["R48", "R44", "P5"], &[]);
}

#[test]
fn check_14_fails_a_compositor_that_isolates_every_group() {
    assert_clip_check_fails(ClipFault::IsolatesEveryGroup, &["R48", "R44", "P6"], &[]);
}

#[test]
fn check_14_fails_a_compositor_that_passes_through_every_opaque_group() {
    assert_clip_check_fails(ClipFault::PassesThroughOpaque, &["R48", "R44", "P5"], &[]);
}

#[test]
fn check_14_fails_a_compositor_that_drops_the_clip_offset() {
    assert_clip_check_fails(ClipFault::ClipWithoutOffset, &["R48", "P5"], &["R44"]);
}

#[test]
fn check_14_fails_a_compositor_that_clips_instances_one_by_one() {
    assert_clip_check_fails(ClipFault::ClipPerInstance, &["R48", "R44"], &[]);
}

/// Whether check 14's `report` has a failure in some case whose name
/// starts with `prefix`.
fn clip_check_fails_case(report: &Report, prefix: &str) -> bool {
    report
        .failures_of(Check::ClippedFrames)
        .any(|f| f.case.starts_with(prefix))
}

#[test]
fn check_14_seam_cases_fail_a_compositor_that_clips_instances_one_by_one() {
    let fault = ClipFault::ClipPerInstance;
    let (report, _) = clip_rules(fault);
    assert!(
        clip_check_fails_case(&report, "seam,"),
        "{fault:?}: no seam case fails\n{report}"
    );
}

#[test]
fn check_14_fails_a_compositor_whose_clip_coverage_is_off_by_one() {
    let fault = ClipFault::ClipCoveragePlusOne;
    let report = assert_clip_check_fails(fault, &["R48"], &["R44", "P5"]);
    assert!(
        clip_check_fails_case(&report, "clip coverage,"),
        "{fault:?}: no clip coverage case fails\n{report}"
    );
}

/// The rounding fault is wrong only where 0 < c < 255, by at most
/// [`ROUNDED_MARGIN`] levels, so it can fail a clip coverage case only at
/// a pixel some clip edge meets (n_c ≥ 1), where R36's per-edge term is
/// part of the bound.
#[test]
fn check_14_clip_coverage_cases_fail_a_compositor_that_rounds_partial_clip_coverage() {
    let fault = ClipFault::ClipCoverageRounded;
    let report = assert_clip_check_fails(fault, &["R48"], &["R44"]);
    assert!(
        report
            .failures_of(Check::ClippedFrames)
            .any(|f| f.case.starts_with("clip coverage,") && !f.case.ends_with("n_c 0")),
        "{fault:?}: no clip coverage case fails at a pixel with n_c ≥ 1\n{report}"
    );
}

#[test]
fn check_14_clip_coverage_cases_fail_a_compositor_that_reads_clips_under_the_other_rule() {
    let fault = ClipFault::ClipOtherRule;
    let report = assert_clip_check_fails(fault, &["R48"], &[]);
    assert!(
        clip_check_fails_case(&report, "clip coverage, pentagram"),
        "{fault:?}: no pentagram case fails\n{report}"
    );
}

// ------------------------------- check 14 against renderers that keep stale clips

/// How a [`StaleClipRenderer`] goes wrong. Each fault keeps clip state
/// from one render to the next, so a single frame rendered once, as the
/// clip fixtures, P5, P6 and the validation cases render them, comes out
/// right; only the generated scenes and sequences of check 14 expose it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StaleClip {
    /// Computes a clip's coverage once per clip raster and offset, over
    /// the bounding box of D_T of the first render that uses it, and
    /// reads it as 0 outside that box in later renders.
    FirstRenderBox,
    /// Keeps each group's clip from the previous render while its raster
    /// and dx are unchanged, so a clip moved only in y stays where it was.
    IgnoresMoveInY,
    /// Hands out raster ids again after release, lowest first, and keeps
    /// the raster a clip named under an id after that id is released. A
    /// clip naming the id again gets the kept raster if the id's new
    /// raster has the same bounds, as a check that the raster is the same.
    StaleAfterRelease,
}

/// `cpu` with one [`StaleClip`] fault, made by rewriting each frame
/// before `cpu` renders it.
struct StaleClipRenderer {
    fault: StaleClip,
    cpu: CpuRenderer,
    /// [`StaleClip::FirstRenderBox`]: the box of each (clip raster, dx,
    /// dy), in surface pixels.
    boxes: BTreeMap<(RasterId, i32, i32), spinext_core::Rect>,
    /// [`StaleClip::IgnoresMoveInY`]: each group's clip as last rendered.
    previous: BTreeMap<u32, spinext_core::GroupClip>,
    /// [`StaleClip::StaleAfterRelease`]: the ids handed out, each to
    /// `cpu`'s raster.
    ids: BTreeMap<RasterId, RasterId>,
    /// [`StaleClip::StaleAfterRelease`]: the `cpu` raster a clip first
    /// named under each id, kept after the id is released.
    clip_rasters: BTreeMap<RasterId, RasterId>,
}

impl StaleClipRenderer {
    fn new(fault: StaleClip) -> Self {
        Self {
            fault,
            cpu: CpuRenderer::new(),
            boxes: BTreeMap::new(),
            previous: BTreeMap::new(),
            ids: BTreeMap::new(),
            clip_rasters: BTreeMap::new(),
        }
    }

    /// The `cpu` raster for an id handed out.
    fn cpu_id(&self, id: RasterId) -> RasterId {
        match self.fault {
            StaleClip::StaleAfterRelease => self.ids.get(&id).copied().unwrap_or(id),
            _ => id,
        }
    }

    /// The pixel bounds of a `cpu` raster's nonzero entries.
    fn bounds(&mut self, raster: RasterId) -> Option<(i32, i32, i32, i32)> {
        let value = self.cpu.raster_value(raster).ok()?;
        value.iter().fold(None, |b, (i, j, _, _)| {
            Some(match b {
                None => (i, j, i, j),
                Some((x0, y0, x1, y1)) => (x0.min(i), y0.min(j), x1.max(i), y1.max(j)),
            })
        })
    }

    /// The bounding box of D_T, or an empty rectangle.
    fn d_t_box(frame: &Frame, tile: TileSize) -> spinext_core::Rect {
        let grown = spinext_core::grow_damage(&frame.damage, tile, frame.size);
        grown
            .iter()
            .copied()
            .reduce(|a, b| {
                spinext_core::Rect::new(
                    a.x0.min(b.x0),
                    a.y0.min(b.y0),
                    a.x1.max(b.x1),
                    a.y1.max(b.y1),
                )
            })
            .unwrap_or_default()
    }

    /// The frame `cpu` renders: the fault applied, ids mapped to `cpu`'s.
    fn rewrite(&mut self, frame: &Frame, tile: TileSize) -> Frame {
        let mut out = frame.clone();
        for inst in &mut out.instances {
            inst.raster = self.cpu_id(inst.raster);
        }
        for g in 1..=frame.groups.len() as u32 {
            let i = g as usize - 1;
            let Some(clip) = frame.groups[i].clip else {
                continue;
            };
            match self.fault {
                StaleClip::FirstRenderBox => {
                    // P5: reading the clip as 0 outside a rectangle is
                    // intersecting it into the clip of every instance in
                    // the group.
                    let key = (clip.raster, clip.dx, clip.dy);
                    let b = *self
                        .boxes
                        .entry(key)
                        .or_insert_with(|| Self::d_t_box(frame, tile));
                    for (k, inst) in out.instances.iter_mut().enumerate() {
                        if frame.chain(frame.instances[k].group).contains(&g) {
                            let c = inst.clip;
                            inst.clip = spinext_core::Rect::new(
                                c.x0.max(b.x0),
                                c.y0.max(b.y0),
                                c.x1.min(b.x1),
                                c.y1.min(b.y1),
                            );
                        }
                    }
                }
                StaleClip::IgnoresMoveInY => {
                    let kept = match self.previous.get(&g) {
                        Some(p) if p.raster == clip.raster && p.dx == clip.dx => *p,
                        _ => clip,
                    };
                    out.groups[i].clip = Some(kept);
                }
                StaleClip::StaleAfterRelease => {
                    let current = self.cpu_id(clip.raster);
                    let raster = match self.clip_rasters.get(&clip.raster).copied() {
                        Some(kept) if self.bounds(kept) == self.bounds(current) => kept,
                        _ => current,
                    };
                    if let Some(old) = self.clip_rasters.insert(clip.raster, raster)
                        && old != raster
                        && !self.ids.values().any(|&r| r == old)
                    {
                        let _ = self.cpu.release(old);
                    }
                    out.groups[i].clip = Some(spinext_core::GroupClip { raster, ..clip });
                }
            }
        }
        out
    }
}

impl Renderer for StaleClipRenderer {
    fn name(&self) -> &str {
        "stale-clip"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let raster = self.cpu.rasterize(fill)?;
        if self.fault != StaleClip::StaleAfterRelease {
            return Ok(raster);
        }
        let id = (0..)
            .map(RasterId)
            .find(|id| !self.ids.contains_key(id))
            .expect("a free id");
        self.ids.insert(id, raster);
        Ok(id)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        match self.fault {
            StaleClip::StaleAfterRelease => {
                let cpu = self.ids.remove(&raster).ok_or(Error::UnknownRaster {
                    raster,
                    instance: None,
                })?;
                // A raster a clip named is kept for it.
                if !self.clip_rasters.values().any(|&r| r == cpu) {
                    self.cpu.release(cpu)?;
                }
                Ok(())
            }
            _ => {
                self.cpu.release(raster)?;
                self.boxes.retain(|k, _| k.0 != raster);
                self.previous.retain(|_, c| c.raster != raster);
                Ok(())
            }
        }
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        let id = match self.fault {
            StaleClip::StaleAfterRelease => *self.ids.get(&raster).ok_or(Error::UnknownRaster {
                raster,
                instance: None,
            })?,
            _ => raster,
        };
        self.cpu.raster_value(id)
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        let held = |id: RasterId| match self.fault {
            StaleClip::StaleAfterRelease => self.ids.contains_key(&id),
            _ => true,
        };
        if self.fault == StaleClip::StaleAfterRelease {
            validate_render(frame, target, held)?;
        }
        let rewritten = self.rewrite(frame, tile);
        self.cpu.render(&rewritten, tile, target)?;
        if self.fault == StaleClip::IgnoresMoveInY {
            for (i, g) in rewritten.groups.iter().enumerate() {
                if let Some(clip) = g.clip {
                    self.previous.insert(i as u32 + 1, clip);
                }
            }
        }
        Ok(())
    }
}

/// The case names of check 14's generated scenes and sequences.
const GENERATED_CASES: [&str; 2] = ["generated clipped scene", "clipped sequence"];

/// Requires check 14 to fail against `fault`, under every rule in `must`
/// and no rule outside `may` (which includes `must`), and only in its
/// generated scenes and sequences: every case before them passes.
#[track_caller]
fn assert_only_generated_cases_fail(fault: StaleClip, must: &[&str], may: &[&str]) {
    let mut r = StaleClipRenderer::new(fault);
    let report = conformance::check_clipped_frames(spinext_core::prepare, &mut r);
    let summary = report.summary(Check::ClippedFrames).expect("check ran");
    assert!(summary.failures > 0, "{fault:?}: no failure\n{report}");
    let rules: BTreeSet<&str> = report
        .failures_of(Check::ClippedFrames)
        .map(|f| f.rule)
        .collect();
    for rule in must {
        assert!(
            rules.contains(rule),
            "{fault:?}: no {rule} in {rules:?}\n{report}"
        );
    }
    for rule in &rules {
        assert!(
            must.contains(rule) || may.contains(rule),
            "{fault:?}: unexpected rule {rule}\n{report}"
        );
    }
    for f in report.failures_of(Check::ClippedFrames) {
        assert!(
            GENERATED_CASES.iter().any(|p| f.case.starts_with(p)),
            "{fault:?}: a case before the generated ones fails: {f}\n{report}"
        );
    }
}

#[test]
fn check_14_fails_a_renderer_that_keeps_a_clip_from_its_first_render() {
    assert_only_generated_cases_fail(StaleClip::FirstRenderBox, &["R44", "R46"], &[]);
}

#[test]
fn check_14_fails_a_renderer_that_ignores_a_clip_moved_in_y() {
    assert_only_generated_cases_fail(StaleClip::IgnoresMoveInY, &["R46"], &["R44"]);
}

#[test]
fn check_14_fails_a_renderer_that_reuses_a_released_clip_raster() {
    assert_only_generated_cases_fail(StaleClip::StaleAfterRelease, &["R46"], &["R44"]);
}

/// A preparation function that refuses every fill.
fn prepare_refuses(_fill: &spinext_core::Fill) -> Result<PreparedFill, Error> {
    Err(Error::TooManySegments { count: 0 })
}

/// Check 14 prepares the fills of its generated scenes and sequences with
/// the function it is given: with one that refuses every fill, `cpu`
/// fails exactly those cases, each scene where it prepares (R44) and
/// each sequence play (R46), and passes every case that uses prepared
/// fills.
#[test]
fn check_14_prepares_generated_fills_with_the_given_function() {
    let mut r = CpuRenderer::new();
    let report = conformance::check_clipped_frames(prepare_refuses, &mut r);
    let failures: Vec<_> = report.failures_of(Check::ClippedFrames).collect();
    for prefix in GENERATED_CASES {
        assert!(
            failures.iter().any(|f| f.case.starts_with(prefix)),
            "no failure in a {prefix} case\n{report}"
        );
    }
    for f in &failures {
        assert!(
            GENERATED_CASES.iter().any(|p| f.case.starts_with(p)),
            "a case with prepared fills fails: {f}\n{report}"
        );
        assert!(
            matches!(f.rule, "R44" | "R46"),
            "unexpected rule in {f}\n{report}"
        );
    }
}
