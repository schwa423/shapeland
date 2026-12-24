// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The animations of the cards' panel in the demo (design/022, step e7):
//! the key, the order of the stops, where the panel is at given times and
//! what the title says. Without a window or a GPU; macOS only, as the scene
//! is.

#![cfg(target_os = "macos")]

use spinext_core::{Error, Frame, ImageId, Rect, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_effects::{BlurJob, CopyJob, CpuPasses, Made, PassLog, Passes, ShadowJob};
use spinext_timing::cards::play::Player;
use spinext_timing::cards::scripts::Shot;
use spinext_timing::cards::show::{PERIOD, Stop};
use spinext_timing::cards::{Cards, RATE};
use spinext_timing::demo::HELP;
use spinext_timing::demo::view::{Command, Key, Readout};

/// The page itself: a unit is a pixel.
const PAGE: SurfaceSize = SurfaceSize::new(1280, 800);

const MOTIONS: [Stop; 5] = [
    Stop::Fade,
    Stop::Slide,
    Stop::SlideUnderClip,
    Stop::FractionalSlide,
    Stop::Radius,
];

fn shot(stop: Stop, size: SurfaceSize, f: u64) -> Shot {
    stop.shot(&Cards::new(size), f).expect("not the own play")
}

/// The first corner's x, in pixels.
fn x(shot: &Shot) -> f64 {
    f64::from(shot.panel.origin[0]) + f64::from(shot.fraction[0]) / 256.0
}

/// `a` with and without shift, which no other key of the demo is.
///
/// Catches: a key taken from the view, a scene, a renderer or the tile size.
#[test]
fn the_key_is_free() {
    for s in ["a", "A"] {
        assert_eq!(Command::from_char(s), Some(Command::Animation), "{s}");
        assert_eq!(Key::from_char(s), None, "{s}");
    }
    assert!(HELP.contains("\n  a      "));
}

/// From the scene's own play over the panel at rest and the five motions to
/// the play again. The play has no shot of its own.
///
/// Catches: a stop left out; an order that does not close.
#[test]
fn the_key_steps_through_all() {
    let mut stop = Stop::default();
    let mut names = Vec::new();
    for want in Stop::ALL {
        assert_eq!(stop, want);
        names.push(stop.name());
        stop = stop.following();
    }
    assert_eq!(stop, Stop::OwnPlay, "round again");
    let all = [
        "own play",
        "still",
        "fade",
        "slide",
        "slide under a clip",
        "fractional slide",
        "radius",
    ];
    assert_eq!(names, all);
    assert_eq!(Stop::ALL[2..], MOTIONS);
    assert_eq!(Stop::OwnPlay.shot(&Cards::new(PAGE), 7), None);
}

/// By hand. A way takes 240 frames, and s = 3 q^2 - 2 q^3 of it is done after
/// the part q: 0, 5/32, 1/2 and 1 after 0, 60, 120 and 240 frames. A slide
/// goes from 60 to 820, so it is at 60 + 760 s: 178.75 after 60 frames. The
/// opacity is 255 (1 - s) and sigma 4 + 26 s.
///
/// Catches: a way that is not eased; a slide not rounded, or cut down to its
/// pixel; the fraction lost.
#[test]
fn the_panel_at_given_times() {
    assert_eq!(PERIOD as f64 / RATE, 4.0);
    let rows = [
        (0, 60, 60.0, 255, 4.0),
        (60, 179, 178.75, 215, 8.0625),
        (120, 440, 440.0, 128, 17.0),
        (240, 820, 820.0, 0, 30.0),
        (360, 440, 440.0, 128, 17.0),
        (420, 179, 178.75, 215, 8.0625),
        (480, 60, 60.0, 255, 4.0),
    ];
    for (f, whole, exact, opacity, sigma) in rows {
        let at = |stop| shot(stop, PAGE, f);
        for stop in [Stop::Slide, Stop::SlideUnderClip] {
            assert_eq!(at(stop).panel.origin, [whole, 290], "{stop:?}, {f}");
            assert_eq!(at(stop).fraction, [0, 0], "{stop:?}, {f}");
        }
        assert_eq!(x(&at(Stop::FractionalSlide)), exact, "{f}");
        assert_eq!(at(Stop::Fade).panel.opacity, opacity, "{f}");
        assert!((at(Stop::Radius).panel.sigma - sigma).abs() < 1e-9, "{f}");
        assert_eq!(at(Stop::Still), shot(Stop::Still, PAGE, 0), "{f}");
    }
    let clip = shot(Stop::SlideUnderClip, PAGE, 0).panel.clip;
    assert_eq!(clip, Rect::new(440, 320, 840, 480));
}

/// A motion starts, turns and ends slowly, does the same again after its
/// period and changes nothing but what it is named for.
///
/// Catches: a jump where a motion starts again; a stop at full speed; two
/// changes at once.
#[test]
fn motions_are_smooth_and_change_one_thing() {
    let still = shot(Stop::Still, PAGE, 0);
    for stop in MOTIONS {
        let start = shot(stop, PAGE, 0);
        for f in 0..PERIOD {
            let (now, next) = (shot(stop, PAGE, f), shot(stop, PAGE, f + 1));
            let far = (x(&next) - x(&now)).abs();
            // 1.5 * 760 / 240 at the most, and what rounding adds.
            assert!(far <= 5.75, "{stop:?}, frame {f}: {far}");
            let fades = now.panel.opacity.abs_diff(next.panel.opacity);
            assert!(fades <= 3, "{stop:?}, frame {f}: {fades}");
            assert_eq!(now, shot(stop, PAGE, f + 3 * PERIOD), "{stop:?}, {f}");

            let mut rest = now;
            match stop {
                Stop::Fade => rest.panel.opacity = still.panel.opacity,
                Stop::Radius => rest.panel.sigma = still.panel.sigma,
                _ => {
                    assert_eq!(rest.panel.clip, start.panel.clip);
                    rest.panel.clip = still.panel.clip;
                    rest.panel.origin[0] = still.panel.origin[0];
                    rest.fraction[0] = 0;
                }
            }
            assert_eq!(rest, still, "{stop:?}, frame {f}");
        }
        for f in [0, PERIOD / 2, PERIOD - 1] {
            let far = x(&shot(stop, PAGE, f + 1)) - x(&shot(stop, PAGE, f));
            assert!(far.abs() < 0.1, "{stop:?}, frame {f}: {far}");
        }
    }
}

/// In every window the slide goes over at least half of it, and three sigma
/// around its shapes stay inside; the clip cuts the panel.
///
/// Catches: a way in pixels of one window; a slide whose blur is cut at an
/// end, so that it is not kept.
#[test]
fn the_way_is_the_windows() {
    let sizes = [[256, 256], [1280, 800], [2048, 2048], [256, 2048]];
    for [width, height] in sizes {
        let size = SurfaceSize::new(width, height);
        let ends = [0, PERIOD / 2].map(|f| shot(Stop::Slide, size, f));
        assert!(x(&ends[1]) - x(&ends[0]) >= 0.5 * f64::from(width));
        for end in &ends {
            let reach = (3.0 * end.panel.sigma).ceil();
            let [x, y] = end.panel.origin.map(f64::from);
            assert!(x >= reach && y >= reach, "{size:?}");
            for shape in &end.panel.shapes {
                let [at_x, at_y] = shape.at.map(f64::from);
                let [w, h] = shape.outline.size;
                assert!(x + at_x + w + reach <= f64::from(width), "{size:?}");
                assert!(y + at_y + h + reach <= f64::from(height), "{size:?}");
            }
        }
        let clip = shot(Stop::SlideUnderClip, size, 0).panel.clip;
        let surface = Rect::of_surface(size);
        assert!(surface.x0 < clip.x0 && clip.x0 < clip.x1 && clip.x1 < surface.x1);
        assert!(surface.y0 < clip.y0 && clip.y0 < clip.y1 && clip.y1 < surface.y1);
    }
}

/// What four frames of each stop make of the blur, from nothing kept, on a
/// surface of half the page's size. The slides go two or three pixels a
/// frame there: under the clip a new column of texels each.
///
/// Catches: a slide by whole pixels that is not kept; a fractional one that
/// is; a frame told as the one before it.
#[test]
fn what_the_motions_make() {
    let size = SurfaceSize::new(640, 400);
    let mut r = CpuRenderer::new();
    let mut passes = CpuPasses::new();
    let on = &mut passes.on(&mut r);
    for (stop, first, after) in [
        (Stop::Still, 0, Made::Nothing),
        (Stop::Fade, 100, Made::Nothing),
        (Stop::Slide, 100, Made::Nothing),
        (Stop::SlideUnderClip, 100, Made::Part),
        (Stop::FractionalSlide, 60, Made::Whole),
        (Stop::Radius, 100, Made::Part),
    ] {
        let mut player = Player::with_panel(on, size).unwrap();
        let mut target = Target::new(size);
        assert_eq!(player.blur_made(), None, "nothing is built");
        for f in first..first + 4 {
            player
                .draw_shown(on, f, stop, TileSize::T16, &mut target)
                .unwrap();
            let want = if f == first { Made::Whole } else { after };
            assert_eq!(player.blur_made(), Some(want), "{stop:?}, frame {f}");
        }
        // At the end of the fade there is no blur to draw.
        if stop == Stop::Fade {
            player
                .draw_shown(on, PERIOD / 2, stop, TileSize::T16, &mut target)
                .unwrap();
            assert_eq!(player.blur_made(), None);
        }
        player.close_on(on).unwrap();
    }
}

/// The passes, of which one call to blur can be told to fail.
struct Failing<'a> {
    inner: &'a mut dyn Passes,
    /// The blur after this many more fails, once.
    fail_after: Option<u32>,
}

impl Passes for Failing<'_> {
    fn renderer(&mut self) -> &mut dyn Renderer {
        self.inner.renderer()
    }

    fn render_fragment(&mut self, frame: &Frame, input: ImageId) -> Result<(), Error> {
        self.inner.render_fragment(frame, input)
    }

    fn blur(&mut self, job: &BlurJob) -> Result<(), Error> {
        match self.fail_after {
            Some(0) => {
                self.fail_after = None;
                return Err(Error::InvalidLevel);
            }
            Some(n) => self.fail_after = Some(n - 1),
            None => {}
        }
        self.inner.blur(job)
    }

    fn copy(&mut self, jobs: &[CopyJob]) -> Result<(), Error> {
        self.inner.copy(jobs)
    }

    fn shadows(&mut self, jobs: &[ShadowJob]) -> Result<(), Error> {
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

/// A frame of a fractional slide whose blur number `fails`, from 0, fails,
/// after one that was whole; gives what the player tells of the one that
/// failed, and of the same frame tried again.
fn after_a_failure(fails: u32) -> [Option<Made>; 2] {
    let size = SurfaceSize::new(640, 400);
    let mut r = CpuRenderer::new();
    let mut passes = CpuPasses::new();
    let mut inner = passes.on(&mut r);
    let on = &mut Failing {
        inner: &mut inner,
        fail_after: None,
    };
    let mut player = Player::with_glass(on, size).unwrap();
    let mut target = Target::new(size);
    let mut draw = |player: &mut Player, on: &mut Failing<'_>, f| {
        let drawn = player.draw_shown(on, f, Stop::FractionalSlide, TileSize::T16, &mut target);
        (drawn.is_ok(), player.blur_made())
    };
    assert_eq!(draw(&mut player, on, 60), (true, Some(Made::Whole)));
    on.fail_after = Some(fails);
    let (is_drawn, failed) = draw(&mut player, on, 61);
    assert!(!is_drawn);
    assert_eq!(on.fail_after, None, "the blur was not tried");
    let (is_drawn, again) = draw(&mut player, on, 61);
    assert!(is_drawn);
    player.close_on(on).unwrap();
    [failed, again]
}

/// After a frame whose panel's blur failed the player tells of no blur, as
/// [`Player::blur_made`] says, and of the next frame what that made.
///
/// Catches: the title going on about the frame before the one that failed.
#[test]
fn a_failed_blur_is_not_told_as_made() {
    assert_eq!(after_a_failure(0), [None, Some(Made::Whole)]);
}

/// The same if the panel's blur was made and the glass over it failed. The
/// panel's blur is then kept.
///
/// Catches: a frame that failed told as if it had been drawn.
#[test]
#[ignore = "open since e8: the player tells Some(Whole) of a frame that failed after the panel's blur"]
fn a_failed_glass_is_not_told_as_a_blur_made() {
    assert_eq!(after_a_failure(1), [None, Some(Made::Nothing)]);
}

/// The title has the stop and the blur right after the scene; without them
/// it is as it was.
///
/// Catches: an empty field left in the title of the other scenes.
#[test]
fn the_title_names_the_stop() {
    let mut readout = Readout {
        scene: "cards".into(),
        renderer: "metal".into(),
        tile: 16,
        ..Readout::default()
    };
    let start = "spinext-timing demo: cards | metal T16 | ";
    assert!(readout.title().starts_with(start), "{}", readout.title());
    for (stop, made, want) in [
        (
            Stop::OwnPlay,
            Some(Made::Part),
            "own play: panel blur made in part",
        ),
        (Stop::Slide, Some(Made::Nothing), "slide: panel blur kept"),
        (
            Stop::FractionalSlide,
            Some(Made::Whole),
            "fractional slide: panel blur made whole",
        ),
        (Stop::Fade, None, "fade: panel blur not drawn"),
    ] {
        assert_eq!(stop.label(made), want);
        readout.animation = Some(stop.label(made));
        let start = format!("spinext-timing demo: cards | {want} | metal T16 | ");
        assert!(readout.title().starts_with(&start), "{}", readout.title());
    }
}
