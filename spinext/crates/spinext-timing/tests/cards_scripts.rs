// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is kept of the panel's blur under scripted animation (design/022,
//! step e7 and section 4), on `cpu`, `simd` and, with
//! `SPINEXT_REQUIRE_METAL=1`, `metal`. macOS only, as the scene is. Run in
//! release.
//!
//! # How the expected numbers are found
//!
//! By hand, from section 1 ("Bounds") and section 4. Everything is counted
//! from the panel's origin. The panel's shapes span B = [0, 200] by
//! [0, 110] pixels. For a sigma, with m = max(0, ⌊log2(sigma / 2.5)⌋), a
//! texel of 2^m pixels and the reach ⌈3 sigma⌉:
//!
//! - visible output V = B grown by the reach, cut by the clip and by the
//!   surface;
//! - level one O = the texels V touches, grown by 1 texel;
//! - level two I = O grown by r = ⌈reach / 2^m⌉ texels, in pixels.
//!
//! Sigma 8 has m = 1, reach 24, r = 12. Uncut, V = [-24, 224] by
//! [-24, 134], which touches the texels [-12, 112] by [-12, 67], so
//! O = [-13, 113] by [-13, 68], 126 × 81 = 10,206 texels, and
//! I = [-25, 125] by [-25, 80] texels, 150 × 105 of four pixels each,
//! 63,000 pixels.
//!
//! A level is made where it is needed and either was not in the region the
//! last drawn frame needed or was damaged since. A frame that needs all
//! makes `whole`; what it makes is `made`.
//!
//! A level *hits* in a frame that draws the blur and makes nothing of it.

#![cfg(target_os = "macos")]

use spinext_core::{Color, Error, Frame, ImageId, Rect, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_effects::{BlurJob, CopyJob, CpuPasses, MetalPasses, PassLog, Passes, ShadowJob};
use spinext_metal::renderer::MetalRenderer;
use spinext_simd::SimdRenderer;
use spinext_timing::cards::Cards;
use spinext_timing::cards::scripts::{SIZE, Script, Shot, Stage};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";

/// Pixels of level two and texels of level one.
type Work = [u64; 2];

const NOTHING: Work = [0, 0];

/// All of both levels at sigma 8, uncut.
const ALL: Work = [63_000, 10_206];

/// The clip of the slide under a clip, in pixels of the surface.
const WINDOW: Rect = Rect::new(200, 150, 320, 250);

/// The panel's last shape: 30 by 25 pixels at (155, 85).
const SLAB: usize = 4;

/// A frame and what it must cost.
#[derive(Clone, Copy, Debug)]
struct Row {
    at: [i32; 2],
    /// In 256ths of a pixel.
    fraction: [u8; 2],
    sigma: f64,
    opacity: u8,
    clip: Rect,
    /// Another colour of the [`SLAB`].
    ink: Option<Color>,
    /// What is made with what the frames before left. `None` where the
    /// design leaves the amount open: then some of both levels.
    made: Option<Work>,
    /// What is made with nothing kept.
    whole: Work,
}

/// A frame at (150, 210), all of it on the surface, that makes everything.
fn row() -> Row {
    Row {
        at: [150, 210],
        fraction: [0, 0],
        sigma: 8.0,
        opacity: 255,
        clip: Rect::of_surface(SIZE),
        ink: None,
        made: Some(ALL),
        whole: ALL,
    }
}

impl Row {
    fn shot(&self) -> Shot {
        let mut panel = Cards::new(SIZE).panel(0);
        panel.origin = self.at;
        panel.sigma = self.sigma;
        panel.opacity = self.opacity;
        panel.clip = self.clip;
        if let Some(ink) = self.ink {
            panel.shapes[SLAB].color = ink;
        }
        Shot {
            panel,
            fraction: self.fraction,
        }
    }
}

/// The opacity is no part of what either level reads, so only the first
/// frame makes anything. At opacity 0 the blur is not drawn: nothing is
/// needed, and nothing is lost, since no damage arrives and the bytes are
/// free.
fn fade() -> Vec<Row> {
    let opacities = [255, 191, 128, 64, 1, 0, 0, 1, 128, 255];
    let one = |(i, opacity): (usize, u8)| Row {
        opacity,
        made: Some(if i == 0 { ALL } else { NOTHING }),
        whole: if opacity == 0 { NOTHING } else { ALL },
        ..row()
    };
    opacities.into_iter().enumerate().map(one).collect()
}

/// The surface cuts V at 640 - x on the right and at -x on the left. With
/// w the last texel's end, ⌈min(224, 640 - x) / 2⌉, O is w + 14 texels
/// wide and 81 high, and I is w + 38 wide and 105 high, of 4 pixels a texel.
/// A column more is 81 texels of O and 105 · 4 = 420 pixels of I.
///
/// | x | cut at | w | columns that come in |
/// |---|---|---|---|
/// | 440 | 200 | 100 | all: 114 × 81, 138 × 420 |
/// | 439 | 201 | 101 | 1: one pixel out of the recorded region |
/// | 438 | 202 | 101 | 0: the other pixel of the same texel |
/// | 431 | 209 | 105 | 4 |
/// | 416 | 224 | 112 | 7: now all of it is seen |
///
/// 1 + 4 + 7 columns and the first 114 are the 126 of the uncut O. From
/// there on V is only cut more: at x = 23 on the left at -23, still in the
/// texel -12, and at x = 22 at -22, the texel -11, a column fewer.
fn slide() -> Vec<Row> {
    let one = |(at, made, whole): ([i32; 2], Work, Work)| Row {
        at,
        made: Some(made),
        whole,
        ..row()
    };
    [
        ([440, 200], [57_960, 9_234], [57_960, 9_234]),
        ([439, 200], [420, 81], [58_380, 9_315]),
        ([438, 200], NOTHING, [58_380, 9_315]),
        ([431, 200], [1_680, 324], [60_060, 9_639]),
        ([431, 207], NOTHING, [60_060, 9_639]),
        ([416, 200], [2_940, 567], ALL),
        ([415, 200], NOTHING, ALL),
        ([300, 190], NOTHING, ALL),
        ([24, 24], NOTHING, ALL),
        ([23, 24], NOTHING, ALL),
        ([22, 24], NOTHING, [62_580, 10_125]),
    ]
    .map(one)
    .to_vec()
}

/// V is the window less the origin, cut by the uncut V. A texel of I is 4
/// pixels.
///
/// | origin | V | O | I in texels |
/// |---|---|---|---|
/// | 180, 160 | [20, 140] × [-10, 90] | [9, 71] × [-6, 46] | [-3, 83] × [-18, 58] |
/// | 179, 160 | [21, 141] × the same | [9, 72] | [-3, 84] |
/// | 178, 160 | [22, 142] | [10, 72] | [-2, 84] |
/// | 170, 160 | [30, 150] | [14, 76] | [2, 88] |
/// | 164, 150 | [36, 156] × [0, 100] | [17, 79] × [-1, 51] | [5, 91] × [-13, 63] |
/// | 40, 100 | [160, 224] × [50, 134] | [79, 113] × [24, 68] | [67, 125] × [12, 80] |
///
/// - 179: one pixel out, a column of 52 texels, and 76 · 4 pixels.
/// - 170: 4 columns.
/// - 164, 150: 62 · 52 - 59 · 47 = 451 texels, and
///   86 · 76 - 83 · 71 = 643 texels of I, 2,572 pixels.
/// - 40, 100: O meets nothing recorded, so all 34 · 44; of I,
///   58 · 68 - 24 · 51 = 2,720 texels, 10,880 pixels. Level one misses
///   whole, level two in part.
/// - -100, 100: V would be right of the blur: nothing is drawn, and what is
///   kept waits for the frame after.
fn slide_under_clip() -> Vec<Row> {
    let one = |(at, made, whole): ([i32; 2], Work, Work)| Row {
        at,
        clip: WINDOW,
        made: Some(made),
        whole,
        ..row()
    };
    let view = [26_144, 3_224];
    let corner = [15_776, 1_496];
    [
        ([180, 160], view, view),
        ([179, 160], [304, 52], [26_448, 3_276]),
        ([178, 160], NOTHING, view),
        ([170, 160], [1_216, 208], view),
        ([164, 150], [2_572, 451], view),
        ([164, 150], NOTHING, view),
        ([40, 100], [10_880, 1_496], corner),
        ([-100, 100], NOTHING, NOTHING),
        ([40, 100], NOTHING, corner),
    ]
    .map(one)
    .to_vec()
}

/// The fraction is in the key of both levels: where it differs from the
/// frame before, all of both is made, also at a fraction met before, since
/// one record is kept. Where it does not, a move is by whole pixels: free.
///
/// At a fraction in x the shapes touch 201 pixels, so V ends at 225, in the
/// texel up to 113: O is a column wider, 127 × 81 = 10,287, and I is
/// 151 × 105 texels, 63,420 pixels. In y as well: 127 × 82 = 10,414 and
/// 151 × 106 texels, 64,024 pixels.
fn fractional_slide() -> Vec<Row> {
    let one = |(x, fraction, is_new, whole): (i32, [u8; 2], bool, Work)| Row {
        at: [x, 210],
        fraction,
        made: Some(if is_new { whole } else { NOTHING }),
        whole,
        ..row()
    };
    let across = [63_420, 10_287];
    let both = [64_024, 10_414];
    [
        (150, [0, 0], true, ALL),
        (150, [64, 0], true, across),
        (150, [128, 0], true, across),
        (150, [192, 0], true, across),
        // On whole pixels again, and on.
        (151, [0, 0], true, ALL),
        (152, [0, 0], false, ALL),
        // A quarter again, as in the second frame, and three pixels on.
        (152, [64, 0], true, across),
        (155, [64, 0], false, across),
        // Down alone, and back.
        (155, [64, 128], true, both),
        (155, [64, 0], true, across),
        (155, [64, 0], false, across),
    ]
    .map(one)
    .to_vec()
}

/// Sigma is in the key of level one alone, so each new sigma makes all of O
/// from the kept input. Under way (A) the input is at full size, whatever m
/// is: it lacks only what a longer reach adds around it.
///
/// | sigma | m | reach | r | O | I in pixels |
/// |---|---|---|---|---|---|
/// | 6 | 1 | 18 | 9 | [-10, 110] × [-10, 65]: 9,000 | 276 × 186 = 51,336 |
/// | 6.5, 6.6 | 1 | 20 | 10 | [-11, 111] × [-11, 66]: 9,394 | 284 × 194 = 55,096 |
/// | 9 | 1 | 27 | 14 | [-15, 115] × [-15, 70]: 11,050 | 316 × 226 = 71,416 |
/// | 9.5 | 1 | 29 | 15 | [-16, 116] × [-16, 71]: 11,484 | 324 × 234 = 75,816 |
/// | 11 | 2 | 33 | 9 | [-10, 60] × [-10, 37]: 3,290 | 352 × 260 = 91,520 |
/// | 10 | 2 | 30 | 8 | [-9, 59] × [-9, 36]: 3,060 | 336 × 244 = 81,984 |
///
/// Every I holds those of the lesser sigmas, so growing makes the
/// difference of two areas and shrinking makes nothing of level two. The
/// script grows only from the largest so far.
fn radius() -> Vec<Row> {
    let one = |(sigma, made, whole): (f64, Work, Work)| Row {
        sigma,
        made: Some(made),
        whole,
        ..row()
    };
    [
        (6.0, [51_336, 9_000], [51_336, 9_000]),
        (6.5, [3_760, 9_394], [55_096, 9_394]),
        // The same reach: level one alone.
        (6.6, [0, 9_394], [55_096, 9_394]),
        (6.6, NOTHING, [55_096, 9_394]),
        (9.0, [16_320, 11_050], [71_416, 11_050]),
        (9.5, [4_400, 11_484], [75_816, 11_484]),
        // Across a change of m, on within it, and back.
        (11.0, [15_704, 3_290], [91_520, 3_290]),
        (10.0, [0, 3_060], [81_984, 3_060]),
        (9.5, [0, 11_484], [75_816, 11_484]),
        (9.0, [0, 11_050], [71_416, 11_050]),
        (9.0, NOTHING, [71_416, 11_050]),
    ]
    .map(one)
    .to_vec()
}

fn rows(script: Script) -> Vec<Row> {
    match script {
        Script::Fade => fade(),
        Script::Slide => slide(),
        Script::SlideUnderClip => slide_under_clip(),
        Script::FractionalSlide => fractional_slide(),
        Script::Radius => radius(),
    }
}

/// Faded out, changed, and back; then out, changed and changed back, and
/// back, all at sigma 8.
///
/// The slab is d = [155, 185] × [85, 110], 30 · 25 = 750 pixels: those are
/// rendered again. It touches the texels [77, 93] × [42, 55], which grown
/// by r = 12 are [65, 105] × [30, 67], 40 · 37 = 1,480 texels, all inside O.
/// That is under half of either level, so neither is dropped. A colour that
/// is changed back is damage all the same: the rule is about damage and not
/// about what the pixels are.
fn edited_while_faded_out() -> Vec<Row> {
    let [red, green] = [Color::new(255, 0, 0, 255), Color::new(0, 255, 0, 255)];
    let out = |ink| Row {
        opacity: 0,
        ink,
        made: Some(NOTHING),
        whole: NOTHING,
        ..row()
    };
    let shown = |opacity, ink, made| Row {
        opacity,
        ink,
        made: Some(made),
        ..row()
    };
    let part = [750, 1_480];
    vec![
        row(),
        out(None),
        out(Some(red)),
        out(Some(red)),
        shown(90, Some(red), part),
        shown(255, Some(red), NOTHING),
        out(Some(red)),
        out(Some(green)),
        out(Some(red)),
        shown(255, Some(red), part),
        shown(255, Some(red), NOTHING),
    ]
}

/// A region that a frame did not need is made again when it is needed
/// again, though nothing changed in it: a level holds what the last drawn
/// frame needed (P4 bounds what is kept by the visible output of now).
///
/// - Out at the right edge by 24 pixels and back by one: O ends at 113,
///   then at 101, then at 102: one column, as in [`slide`].
/// - Sigma 7 has reach 21 and r = 11: V = [-21, 221] × [-21, 131],
///   O = [-12, 112] × [-12, 67], 124 · 79 = 9,796 texels, and
///   I = 146 · 101 texels, 58,984 pixels. Back at 8, all of O is made, and
///   63,000 - 58,984 = 4,016 pixels.
fn shrunk_and_back() -> [Vec<Row>; 2] {
    let at = |x, made, whole| Row {
        at: [x, 200],
        made: Some(made),
        whole,
        ..row()
    };
    let sigma = |sigma, made, whole| Row {
        sigma,
        made: Some(made),
        whole,
        ..row()
    };
    [
        vec![
            at(416, ALL, ALL),
            at(440, NOTHING, [57_960, 9_234]),
            at(439, [420, 81], [58_380, 9_315]),
        ],
        vec![
            row(),
            sigma(7.0, [0, 9_796], [58_984, 9_796]),
            sigma(8.0, [4_016, 10_206], ALL),
        ],
    ]
}

/// A quarter of a pixel, then half of one at opacity 0 with an edit, then
/// the quarter again. Whether levels outlive a frame that was not drawn and
/// had another fraction is left open by section 4, so only this is asked:
/// at least the edit is made, and the picture is right.
fn fraction_returns_after_an_unseen_edit() -> Vec<Row> {
    let across = [63_420, 10_287];
    let ink = Some(Color::new(255, 0, 0, 255));
    let quarter = Row {
        fraction: [64, 0],
        made: Some(across),
        whole: across,
        ..row()
    };
    let unseen = Row {
        fraction: [128, 0],
        opacity: 0,
        ink,
        made: Some(NOTHING),
        whole: NOTHING,
        ..row()
    };
    let back = Row {
        ink,
        made: None,
        ..quarter
    };
    vec![quarter, unseen, back]
}

/// What the passes were asked for the panel, counted from the calls and not
/// by the passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Asked {
    work: Work,
    renders: u64,
    blurs: u64,
    shadow_passes: u64,
}

/// The passes with an [`Asked`] on them.
struct Watched<'a> {
    inner: &'a mut dyn Passes,
    asked: &'a mut Asked,
}

impl Passes for Watched<'_> {
    fn renderer(&mut self) -> &mut dyn Renderer {
        self.inner.renderer()
    }

    fn render_fragment(&mut self, frame: &Frame, input: ImageId) -> Result<(), Error> {
        let rects = frame.damage.iter().map(|r| [r.x0, r.y0, r.x1, r.y1]);
        let cells = cells(&rects.collect::<Vec<_>>());
        self.asked.work[0] += cells;
        self.asked.renders += u64::from(cells > 0);
        self.inner.render_fragment(frame, input)
    }

    fn blur(&mut self, job: &BlurJob) -> Result<(), Error> {
        let rects = job.texels.iter().map(|t| [t.0.x0, t.0.y0, t.0.x1, t.0.y1]);
        let cells = cells(&rects.collect::<Vec<_>>());
        self.asked.work[1] += cells;
        self.asked.blurs += u64::from(cells > 0);
        self.inner.blur(job)
    }

    fn copy(&mut self, jobs: &[CopyJob]) -> Result<(), Error> {
        self.inner.copy(jobs)
    }

    fn shadows(&mut self, jobs: &[ShadowJob]) -> Result<(), Error> {
        self.asked.shadow_passes += u64::from(!jobs.is_empty());
        self.inner.shadows(jobs)
    }

    fn release_scratch(&mut self) {
        self.inner.release_scratch();
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.inner.release_image(image)
    }

    fn log(&self) -> PassLog {
        self.inner.log()
    }
}

/// How many cells the rects (x0, y0, x1, y1) cover, each counted once.
fn cells(rects: &[[i32; 4]]) -> u64 {
    let cuts = |axis: usize| {
        let ends = rects.iter().flat_map(|r| [r[axis], r[axis + 2]]);
        let mut cuts: Vec<i32> = ends.collect();
        cuts.sort_unstable();
        cuts.dedup();
        cuts
    };
    let (xs, ys) = (cuts(0), cuts(1));
    let mut sum = 0;
    for y in ys.windows(2) {
        for x in xs.windows(2) {
            let covers =
                |r: &[i32; 4]| r[0] <= x[0] && x[1] <= r[2] && r[1] <= y[0] && y[1] <= r[3];
            if rects.iter().any(covers) {
                sum += u64::from(x[1].abs_diff(x[0])) * u64::from(y[1].abs_diff(y[0]));
            }
        }
    }
    sum
}

/// A frame as it was played.
struct Played {
    /// With what the frames before left.
    kept: Asked,
    /// With nothing kept.
    anew: Asked,
    /// Whether the frame gave any damage.
    is_damaged: bool,
    /// The surface after the frame's damage was drawn.
    picture: Vec<u8>,
    /// Whether that is the frame made with nothing kept.
    is_right: bool,
}

/// Plays `shots` twice, once from what is kept, each frame drawn by its
/// damage onto what the last one left, and once letting go of everything
/// before each frame and drawing all of it.
fn play(on: &mut dyn Passes, shots: &[Shot]) -> Vec<Played> {
    let mut kept = Stage::new(on).unwrap();
    let mut anew = Stage::new(on).unwrap();
    let mut target = Target::new(SIZE);
    let mut all = Vec::new();
    for shot in shots {
        let (frame, by_kept) = build(&mut kept, on, shot);
        render(on, &frame, &mut target);
        kept.release(on.renderer()).unwrap();

        anew.drop_kept(on).unwrap();
        anew.redraw();
        let (whole_frame, by_anew) = build(&mut anew, on, shot);
        let mut whole = Target::new(SIZE);
        render(on, &whole_frame, &mut whole);
        anew.release(on.renderer()).unwrap();

        all.push(Played {
            kept: by_kept,
            anew: by_anew,
            is_damaged: frame.damage.iter().any(|r| !r.is_empty()),
            picture: target.as_bytes().to_vec(),
            is_right: target.as_bytes() == whole.as_bytes(),
        });
    }
    kept.close(on).unwrap();
    anew.close(on).unwrap();
    all
}

fn build(stage: &mut Stage, on: &mut dyn Passes, shot: &Shot) -> (Frame, Asked) {
    let mut asked = Asked::default();
    let mut watched = Watched {
        inner: on,
        asked: &mut asked,
    };
    let frame = stage.build(&mut watched, shot).unwrap().clone();
    (frame, asked)
}

/// `Renderer::render` at the smallest tile, so that damage too small shows.
fn render(on: &mut dyn Passes, frame: &Frame, target: &mut Target) {
    on.renderer().render(frame, TileSize::T4, target).unwrap();
}

/// Plays `rows` and holds each frame to its row: what both levels made, with
/// what is kept and with nothing kept; one render and one blur at most (P1);
/// no damage where nothing changed; no shadow made after the first frame;
/// and the bytes.
fn check(on: &mut dyn Passes, what: &str, rows: &[Row]) {
    let shots: Vec<Shot> = rows.iter().map(Row::shot).collect();
    let played = play(on, &shots);
    assert_eq!(played.len(), rows.len());
    for (i, (row, frame)) in rows.iter().zip(&played).enumerate() {
        let what = format!("{what}, frame {i}, {row:?}");
        assert_eq!(frame.anew.work, row.whole, "{what}: with nothing kept");
        match row.made {
            Some(made) => assert_eq!(frame.kept.work, made, "{what}: made"),
            None => assert!(
                (0..2).all(|l| (1..=row.whole[l]).contains(&frame.kept.work[l])),
                "{what}: {:?}",
                frame.kept.work
            ),
        }
        for asked in [frame.kept, frame.anew] {
            let calls = asked.work.map(|cells| u64::from(cells > 0));
            assert_eq!([asked.renders, asked.blurs], calls, "{what}: calls");
        }
        if i > 0 {
            assert_eq!(frame.kept.shadow_passes, 0, "{what}: the cards rest");
            if shots[i] == shots[i - 1] {
                assert!(!frame.is_damaged, "{what}: damage at rest");
            }
        }
        assert!(frame.is_right, "{what}: other bytes than made anew");
    }
}

/// Calls `f` with the passes on `cpu` and on `simd`.
fn on_each_cpu(mut f: impl FnMut(&mut dyn Passes)) {
    let renderers: [Box<dyn Renderer>; 2] =
        [Box::new(CpuRenderer::new()), Box::new(SimdRenderer::new())];
    for mut r in renderers {
        f(&mut CpuPasses::new().on(&mut *r));
    }
}

/// The scripts are the lists they are said to be: what a timing block plays
/// is what is counted here.
///
/// Catches: a list changed without its expected counts; a script that
/// changes a second thing; two scripts of one name.
#[test]
fn the_scripts_are_these_lists() {
    assert_eq!(SIZE, SurfaceSize::new(640, 400));
    let mut names = std::collections::BTreeSet::new();
    for script in Script::ALL {
        let want: Vec<Shot> = rows(script).iter().map(Row::shot).collect();
        let got = script.shots();
        assert_eq!(got.len(), want.len(), "{script:?}");
        for (i, (got, want)) in got.iter().zip(&want).enumerate() {
            assert_eq!(got, want, "{script:?}, frame {i}");
        }
        assert!(names.insert(script.name()), "{script:?}");
    }
    // What every expected number starts from.
    let panel = Cards::new(SIZE).panel(0);
    let ends = panel.shapes.iter().map(|s| {
        let [x, y] = s.at.map(f64::from);
        assert!(x >= 0.0 && y >= 0.0);
        [x + s.outline.size[0], y + s.outline.size[1]]
    });
    let ends = ends.fold([0.0f64; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
    assert_eq!(ends, [200.0, 110.0], "the shapes' bounds");
    let slab = &panel.shapes[SLAB];
    assert_eq!((slab.at, slab.outline.size), ([155, 85], [30.0, 25.0]));
}

/// A fade makes nothing, through 0 and back.
///
/// Catches: the opacity in a key; levels dropped when the blur is not drawn.
#[test]
fn a_fade_makes_nothing() {
    on_each_cpu(|on| check(on, "fade", &fade()));
}

/// A slide by whole pixels makes the texels that come into view and no
/// others.
///
/// Catches: the origin in a key; a grid that starts at the surface and not
/// at the panel; a strip one texel short or without its reach; all made
/// because a pixel left the recorded region.
#[test]
fn a_slide_makes_the_strip_that_comes_in() {
    on_each_cpu(|on| check(on, "slide", &slide()));
}

/// The same under a clip that stays: a strip, a corner, a jump whose input
/// is still kept in part, and out of the clip and back.
///
/// Catches: a region recorded without the clip; two overlapping strips made
/// twice; one level's miss taken for the other's.
#[test]
fn a_slide_under_a_clip_makes_the_strip_that_comes_in() {
    on_each_cpu(|on| check(on, "slide under a clip", &slide_under_clip()));
}

/// A new fraction makes all of both levels, one met before as well; a whole
/// step at the same fraction makes nothing.
///
/// Catches: the fraction in one key only, or on one axis only; the panel's
/// rasters made at the last fraction; a raster's last pixel left out of the
/// bounds.
#[test]
fn a_new_fraction_misses_both_levels() {
    on_each_cpu(|on| check(on, "fractional slide", &fractional_slide()));
}

/// A new sigma makes level one, and of level two what the longer reach adds,
/// also where m changes and comes back.
///
/// Catches: sigma or m in level two's key; an output found good by its sigma
/// after another m; m by a rounded logarithm at sigma 10.
#[test]
fn a_new_sigma_makes_level_one() {
    on_each_cpu(|on| check(on, "radius", &radius()));
}

/// Keeping is on: the frames of each script in which each level hits, by
/// count, and that the same frames with nothing kept have no hit.
///
/// Drawn frames: 8 of the fade's 10 and 8 of the 9 under the clip, all 11 of
/// the others.
///
/// Catches: keeping switched off, which leaves every picture right.
#[test]
fn kept_levels_are_used() {
    let mut passes = CpuPasses::new();
    let mut r = CpuRenderer::new();
    let on = &mut passes.on(&mut r);
    // (drawn, hits of level two, hits of level one)
    for (script, want) in [
        (Script::Fade, (8, 7, 7)),
        (Script::Slide, (11, 7, 7)),
        (Script::SlideUnderClip, (8, 3, 3)),
        (Script::FractionalSlide, (11, 3, 3)),
        (Script::Radius, (11, 6, 2)),
    ] {
        let played = play(on, &script.shots());
        let drawn = || played.iter().filter(|f| f.anew.work != NOTHING);
        let hits = |level: usize| drawn().filter(|f| f.kept.work[level] == 0).count();
        assert_eq!((drawn().count(), hits(0), hits(1)), want, "{script:?}");
        let anew = drawn().filter(|f| f.anew.work.contains(&0)).count();
        assert_eq!(anew, 0, "{script:?}: a hit with nothing kept");
    }
}

/// Keeping is not blind: the frames of each script in which each level is
/// made whole, by count; and the pictures of different fractions and sigmas
/// do differ, so that a level kept wrongly would show.
///
/// Catches: everything always kept; a comparison of pictures that are all
/// the same.
#[test]
fn what_no_longer_holds_is_made_again() {
    let mut passes = CpuPasses::new();
    let mut r = CpuRenderer::new();
    let on = &mut passes.on(&mut r);
    // Level two and level one.
    for (script, want) in [
        (Script::Fade, [1, 1]),
        (Script::Slide, [1, 1]),
        (Script::SlideUnderClip, [1, 2]),
        (Script::FractionalSlide, [8, 8]),
        (Script::Radius, [1, 9]),
    ] {
        let played = play(on, &script.shots());
        let whole = |level: usize| {
            let is_whole =
                |f: &&Played| f.anew.work[level] > 0 && f.kept.work[level] == f.anew.work[level];
            played.iter().filter(is_whole).count()
        };
        assert_eq!([whole(0), whole(1)], want, "{script:?}");

        // Frames alike in all but the fraction, or but sigma.
        let apart: &[[usize; 2]] = match script {
            Script::FractionalSlide => &[[0, 1], [1, 2], [2, 3], [7, 8]],
            Script::Radius => &[[1, 2], [4, 5], [5, 6], [6, 7], [7, 8]],
            _ => &[],
        };
        for [i, j] in apart {
            let same = played[*i].picture == played[*j].picture;
            assert!(!same, "{script:?}: frames {i} and {j} look the same");
        }
    }
}

/// An edit made at opacity 0 is owed to both levels, and no more than it.
///
/// Catches: damage under an unseen blur forgotten; both levels dropped for
/// it; the damage not grown by the reach, or grown for level two as well.
#[test]
fn an_edit_while_faded_out_is_made_on_return() {
    on_each_cpu(|on| check(on, "edited while faded out", &edited_while_faded_out()));
}

/// What went out of the needed region is made when it is needed again.
///
/// Catches: a record that grows to the union of all that was ever needed,
/// which P4 forbids, or that says it holds what the image no longer does.
#[test]
fn a_region_that_shrank_is_made_on_return() {
    on_each_cpu(|on| {
        for (i, rows) in shrunk_and_back().iter().enumerate() {
            check(on, &format!("shrunk and back, {i}"), rows);
        }
    });
}

/// A fraction that returns after a frame that was not drawn, with an edit
/// made in that frame.
///
/// Catches: levels of the first fraction used again without the edit, whose
/// damage came laid out at another one.
#[test]
fn a_fraction_that_returns_shows_the_edit() {
    let rows = fraction_returns_after_an_unseen_edit();
    on_each_cpu(|on| check(on, "a fraction returns", &rows));
}

/// All of the above on `metal`, with the same counts, each frame against the
/// same frame made anew by the GPU.
///
/// Catches: texels of a strip computed otherwise than with all; an image
/// written before a frame that shows it as it was has read it.
#[test]
fn gpu_the_scripts_and_the_traps() {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: gpu_the_scripts_and_the_traps: set {REQUIRE_VAR}=1 to run it");
        return;
    }
    let mut r = MetalRenderer::new().expect("a Metal device");
    let mut passes = MetalPasses::new(&mut r).expect("the kernels compile");
    let on = &mut passes.on(&mut r);
    for script in Script::ALL {
        check(on, script.name(), &rows(script));
    }
    check(on, "edited while faded out", &edited_while_faded_out());
    for rows in shrunk_and_back() {
        check(on, "shrunk and back", &rows);
    }
    let rows = fraction_returns_after_an_unseen_edit();
    check(on, "a fraction returns", &rows);
}
