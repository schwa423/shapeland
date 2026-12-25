// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `demo` subcommand (design/013): an interactive viewer of Spinext's
//! renderers in the harness's window. It runs no workload, records no
//! machine state and writes no file; nothing else in the crate reaches
//! it.
//!
//! - [`view`]: the view, the input mapping, the zoom clamp, placement and
//!   frame kinds, the guard rectangle, the title's readout. Pure, every
//!   host.
//! - [`scenes`]: the scene table (the multi-app scenes, Tiger, Paris, the
//!   meadow, the cards),
//!   the file check, the stroke outlines' levels. Every host.
//! - `clip` (macOS): the clipper of oversized fills, with its copy of R18
//!   to R20. Pure: no window, no GPU.
//! - `loops` (macOS): a box for each closed loop of an oversized fill, so
//!   that the clipper walks only the loops near the guard rectangle.
//! - `frame` (macOS): the scene loader's use (tolerance, anchoring), the
//!   multi-app scenes, the frame builder with culling and clipping against
//!   the guard rectangle, and the renderers with their rasters
//!   ([`frame::Stage`]), `cpu` and `simd` drawing into a target.
//! - `window` (macOS): the window, its input, the render thread on
//!   `metal`, `simd` or `cpu` (the last two copied into a buffer of the
//!   demo's before the present), the title.

pub mod scenes;
pub mod view;

#[cfg(target_os = "macos")]
pub mod clip;
#[cfg(target_os = "macos")]
pub mod frame;
#[cfg(all(test, target_os = "macos"))]
mod frame_oracle;
#[cfg(target_os = "macos")]
pub mod loops;
#[cfg(target_os = "macos")]
pub mod window;

use scenes::KeyedScene;

/// `demo --help`'s text.
pub const HELP: &str = "\
usage: spinext-timing demo [--scene glyph|line|paragraph|tiger|paris|meadow|cards]
                          [--size WxH] [--preparation first|second]
                          [--costs] [--limit-area PIXELS] [--limit-passes N]

An interactive viewer (design/013): the scene in a window of WxH physical
pixels (default 1280x800; each side 256 to 4096; not resizable) drawn by
metal, T16. --preparation picks how fills not clipped are prepared: first
(R19, every fill from its path) or second (R19b, flattened paths kept per
level and placed; design/017); default second. Tiger's and Paris's files
are not in git; each is checked by SHA-256 first, and when it is missing or
different the demo says so and starts on glyph. The bundle
spinext/scripts/make-app.sh makes starts it as a foreground app:

  open -n target/timing-app/SpinextTiming.app --args demo --scene tiger

  left drag, two-finger scroll   pan (whole pixels)
  mouse wheel, pinch             zoom about the cursor
  two-finger rotate              rotate about the cursor
  two-finger double tap, 0       home view
  arrows (shift: x50)            pan by 1 px
  = / -                          zoom about the window centre by 1.25
  [ / ] (shift: x10)             rotate by 0.5 deg about the window centre
  , / .                          shear by -0.05 / +0.05 (|s| <= 1)
  space                          spin: 1 deg per displayed frame, on or off
  f                              fractional pans on or off
  1 2 3 4 5                      scene: glyph, line, paragraph, tiger, paris
  c s m                          renderer: cpu, simd, metal
  t                              tile size 16, 8, 4
  a                              in the scene cards: the next animation
  escape                         quit

The scene meadow is a side scroller that plays by itself; it has no key, and
only --scene shows it. In it space stops and starts time, and the keys and
gestures that move the view do nothing. --size 1920x1080 shows it best.

The scene cards is cards with soft shadows (design/022), each moving or
changing in one way, and a blurred panel and one of frosted glass in front of
them. It plays by itself as the meadow does, with no key. In it the key a goes
on from this play to the blurred panel still, then to its fade, slide, slide
under a clip, fractional slide and radius, each there and back in four seconds,
and to the play again; the cards and the glass rest meanwhile. Space stops and
starts time. The title names what is shown and says whether the last frame's
blur of that panel, not of the glass, was kept, made in part, made whole or not
drawn.

--costs, in the scene cards only, puts in the title what its effects cost, and
leaves out the frame's kind, zoom and rotation for it. First come the effects
that do not fit and are shown without their blur, or not at all; then the GPU's
time for each panel, for all shadows together and for copies of images. These
times are parts of the title's gpu time and are not to be added to it; what
remains is the render of the frame itself. On cpu and simd there are none. Then
comes what this frame made anew, and last what the effects are charged, drawn or
not, as if nothing were kept from the frame before: pixels drawn a second time,
passes over images, and megabytes of memory.
Without --costs nothing of this is computed or kept. --limit-area and
--limit-passes, in that scene too, are the most pixels drawn a second time and
the most passes that a frame may be charged: a panel that does not fit is shown
without its blur.

The multi-app scenes (1 to 3) take pans and zoom only: rotation, shear and
spin are refused there.

The title shows the scene, renderer, tile size, the last frame's kind, fills
prepared (with fills clipped to the guard rectangle and the kept segments
shortened to the vertex range, when there are any), CPU time to wait()
returning, GPU time, zoom, rotation, last error. In the first frame after one
that failed it shows no GPU time.
";

/// The window's surface when `--size` is not given, physical pixels.
pub const DEFAULT_SIZE: (u32, u32) = (1280, 800);
/// The smallest width or height `--size` takes.
pub const MIN_SIDE: u32 = 256;
/// The largest width or height `--size` takes: design/013's Limits table
/// covers every scene up to 2048 × 2048; above that is not checked.
pub const MAX_SIDE: u32 = 4096;

/// How the demo's frames prepare a fill not clipped (design/017, "The
/// demo under the second preparation"): `First` by R19 from the path,
/// `Second` from a flattened path kept by the retention layer and placed
/// (R19b).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Preparation {
    /// R19: every fill prepared from its path.
    #[default]
    First,
    /// R19b: flattened paths kept per level and placed.
    Second,
}

/// What is asked of the effects of the scene `cards` (design/035, step c3).
/// The default asks for nothing: no cost is computed, and nothing but the
/// display's bytes limits them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effects {
    /// Whether the title tells what they cost (`--costs`).
    pub costs: bool,
    /// The most pixels drawn again in a frame (`--limit-area`).
    pub area: Option<u64>,
    /// The most passes in a frame (`--limit-passes`).
    pub passes: Option<u64>,
}

/// The `demo` subcommand's arguments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DemoArgs {
    /// The scene shown first.
    pub scene: &'static KeyedScene,
    /// The window's surface, physical pixels, fixed when it opens.
    pub size: (u32, u32),
    /// The preparation the window's stage draws with (`--preparation`).
    pub preparation: Preparation,
    /// What is asked of the effects of the scene, which is `cards` if this is
    /// not the default.
    pub effects: Effects,
}

/// Parses `--size`'s value `WxH`: two decimal integers joined by `x`,
/// each from [`MIN_SIDE`] to [`MAX_SIDE`]; otherwise a one-line error.
pub fn parse_size(value: &str) -> Result<(u32, u32), String> {
    let bad = || format!("--size {value:?}: want WxH, each side {MIN_SIDE} to {MAX_SIDE}");
    let (w, h) = value.split_once('x').ok_or_else(bad)?;
    let side = |s: &str| -> Result<u32, String> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let v: u32 = s.parse().map_err(|_| bad())?;
        if (MIN_SIDE..=MAX_SIDE).contains(&v) {
            Ok(v)
        } else {
            Err(bad())
        }
    };
    Ok((side(w)?, side(h)?))
}

/// Parses the value of `option`, a limit: a decimal integer; otherwise a
/// one-line error.
fn parse_limit(option: &str, value: &str) -> Result<u64, String> {
    // A number's own parser would take a sign.
    let is_decimal = value.bytes().all(|b| b.is_ascii_digit());
    let limit = value.parse::<u64>().ok().filter(|_| is_decimal);
    limit.ok_or_else(|| format!("{option} {value:?}: want a whole number from 0"))
}

/// Parses `demo`'s arguments (after `demo`): `--scene NAME` (default
/// `tiger`), `--size WxH` ([`parse_size`], default [`DEFAULT_SIZE`]),
/// `--preparation first|second` (default [`Preparation::Second`]), `--costs`,
/// `--limit-area PIXELS` and `--limit-passes N`, each at most once. The last
/// three ([`Effects`]) are refused for any scene but `cards`: no other has
/// effects, and none leads to it by a key, so they could never do anything.
/// `--help` is the caller's.
pub fn parse_demo_args(args: &[String]) -> Result<DemoArgs, String> {
    let mut scene = None;
    let mut size = None;
    let mut preparation = None;
    let mut effects = Effects::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--size" => {
                if size.is_some() {
                    return Err("--size given twice".into());
                }
                let v = it.next().ok_or("--size needs a value")?;
                size = Some(parse_size(v)?);
            }
            "--scene" => {
                if scene.is_some() {
                    return Err("--scene given twice".into());
                }
                let name = it.next().ok_or("--scene needs a value")?;
                scene = Some(scenes::find_keyed(name).ok_or_else(|| {
                    let names: Vec<&str> = scenes::KEYED.iter().map(|s| s.name).collect();
                    format!("no scene {name:?} (scenes: {})", names.join(", "))
                })?);
            }
            "--preparation" => {
                if preparation.is_some() {
                    return Err("--preparation given twice".into());
                }
                let v = it.next().ok_or("--preparation needs a value")?;
                preparation = Some(match v.as_str() {
                    "first" => Preparation::First,
                    "second" => Preparation::Second,
                    _ => return Err(format!("--preparation {v:?}: want first or second")),
                });
            }
            "--costs" => {
                if effects.costs {
                    return Err("--costs given twice".into());
                }
                effects.costs = true;
            }
            option @ ("--limit-area" | "--limit-passes") => {
                let limit = match option {
                    "--limit-area" => &mut effects.area,
                    _ => &mut effects.passes,
                };
                if limit.is_some() {
                    return Err(format!("{option} given twice"));
                }
                let v = it.next();
                let v = v.ok_or_else(|| format!("{option} needs a value"))?;
                *limit = Some(parse_limit(option, v)?);
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    let scene = scene.unwrap_or(scenes::by_key(4).expect("Tiger's key"));
    if effects != Effects::default() && scene.source != scenes::Source::Cards {
        return Err("--costs, --limit-area, --limit-passes: only with --scene cards".into());
    }
    Ok(DemoArgs {
        scene,
        size: size.unwrap_or(DEFAULT_SIZE),
        preparation: preparation.unwrap_or(Preparation::Second),
        effects,
    })
}

/// The scene the demo starts on when the first scene's file is missing
/// or different: Glyph, a multi-app scene, which needs no file.
pub fn fallback_scene() -> &'static KeyedScene {
    scenes::by_key(1).expect("Glyph's key")
}

/// Runs the demo (macOS): checks the first scene's file, if it has one,
/// then opens the window on the calling thread, which must be the main
/// thread, until escape. A missing or different file gives
/// [`scenes::file_message`] on standard error and in the title, and the
/// demo starts on [`fallback_scene`] (design/013, "Scenes and files
/// outside git").
#[cfg(target_os = "macos")]
pub fn run(args: &DemoArgs) -> Result<(), String> {
    let (scene, bytes, error) = match args.scene.source {
        scenes::Source::Bench(b) => {
            match scenes::read_checked(b, &scenes::workspace_root().join(b.path)) {
                Ok(bytes) => (args.scene, Some(bytes), None),
                Err(e) => {
                    eprintln!("spinext-timing demo: {e}");
                    (fallback_scene(), None, Some(e))
                }
            }
        }
        scenes::Source::MultiApp(_) | scenes::Source::Meadow | scenes::Source::Cards => {
            (args.scene, None, None)
        }
    };
    let DemoArgs {
        size,
        preparation,
        effects,
        ..
    } = *args;
    window::run(scene, bytes, error, size, preparation, effects)
}

#[cfg(test)]
mod tests {
    //! Mutation, run and restored (D-19): `parse_size` accepting any side
    //! from 1: caught by `demo_sizes`.

    use super::*;

    fn args(a: &[&str]) -> Result<DemoArgs, String> {
        parse_demo_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn demo_arguments() {
        assert_eq!(args(&[]).unwrap().scene.name, "tiger");
        assert_eq!(args(&["--scene", "tiger"]).unwrap().scene.name, "tiger");
        for bad in [
            &["--scene"][..],
            &["--scene", "nosuch"],
            &["--scene", "tiger", "--scene", "tiger"],
            &["--size", "1x1"],
        ] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }

    /// `--size`: accepted from 256 to 4096 a side, the default
    /// 1280 × 800; anything else, a malformed value or the argument twice
    /// refused with one line.
    #[test]
    fn demo_sizes() {
        assert_eq!(args(&[]).unwrap().size, (1280, 800));
        for (v, want) in [
            ("2048x1280", (2048, 1280)),
            ("256x256", (256, 256)),
            ("2048x2048", (2048, 2048)),
            ("3456x1944", (3456, 1944)),
            ("4096x4096", (4096, 4096)),
            ("1280x800", (1280, 800)),
        ] {
            assert_eq!(args(&["--size", v]).unwrap().size, want, "{v}");
            assert_eq!(parse_size(v), Ok(want));
        }
        let both = args(&["--scene", "glyph", "--size", "640x480"]).unwrap();
        assert_eq!((both.scene.name, both.size), ("glyph", (640, 480)));
        for bad in [
            "1x1",
            "255x800",
            "1280x255",
            "4097x800",
            "1280x4097",
            "1280",
            "1280x",
            "x800",
            "1280X800",
            "1280x800x2",
            "+1280x800",
            "-1280x800",
            " 1280x800",
            "1280 x 800",
            "",
            "99999999999x800",
        ] {
            let e = args(&["--size", bad]).unwrap_err();
            assert!(!e.contains('\n') && e.contains("--size"), "{bad:?}: {e}");
        }
        assert!(args(&["--size", "640x480", "--size", "640x480"]).is_err());
        assert!(args(&["--size"]).is_err());
    }

    /// The options of the effects' costs, each alone and all together, with
    /// the scene before or after them; a limit of 0 is a limit.
    ///
    /// Catches: costs shown unasked; one limit taken for the other; a limit
    /// of 0 taken for none; an option that silently does nothing.
    #[test]
    fn the_costs_are_asked_for() {
        assert_eq!(
            args(&["--scene", "cards"]).unwrap().effects,
            Effects::default()
        );
        assert_eq!(args(&[]).unwrap().effects, Effects::default());
        let effects = |costs, area, passes| Effects {
            costs,
            area,
            passes,
        };
        for (given, want) in [
            (&["--costs"][..], effects(true, None, None)),
            (
                &["--limit-area", "7290"][..],
                effects(false, Some(7290), None),
            ),
            (&["--limit-passes", "0"][..], effects(false, None, Some(0))),
            (
                &["--limit-passes", "5", "--costs", "--limit-area", "9"][..],
                effects(true, Some(9), Some(5)),
            ),
        ] {
            let before = [&["--scene", "cards"][..], given].concat();
            let after = [given, &["--scene", "cards"]].concat();
            for all in [before, after] {
                assert_eq!(args(&all).unwrap().effects, want, "{all:?}");
            }
            for all in [given.to_vec(), [given, &["--scene", "meadow"]].concat()] {
                let e = args(&all).unwrap_err();
                assert!(e.contains("--scene cards"), "{all:?}: {e}");
            }
        }
        for bad in [
            &["--costs", "--costs"][..],
            &["--limit-area"],
            &["--limit-area", "1", "--limit-area", "1"],
            &["--limit-passes", "1", "--limit-passes", "2"],
            &["--limit-passes", "+5"],
            &["--limit-passes", "-5"],
            &["--limit-area", ""],
            &["--limit-area", "1.5"],
            &["--limit-area", "99999999999999999999"],
        ] {
            let e = args(&[&["--scene", "cards"][..], bad].concat()).unwrap_err();
            assert!(!e.contains('\n') && e.contains(bad[0]), "{bad:?}: {e}");
        }
        for option in ["--costs", "--limit-area", "--limit-passes"] {
            assert!(HELP.contains(option), "{option}");
        }
    }

    /// `--scene meadow` is accepted; it needs no file and has no key.
    #[test]
    fn the_meadow_is_a_scene() {
        let scene = args(&["--scene", "meadow", "--size", "1920x1080"]).unwrap();
        assert_eq!(scene.scene.source, scenes::Source::Meadow);
        assert!((1..=9).all(|k| scenes::by_key(k) != Some(scene.scene)));
        assert!(HELP.contains("meadow"));
    }

    /// dm3: `--scene paris` is accepted; the scene a missing file falls
    /// back to is a multi-app one, Glyph.
    #[test]
    fn paris_and_the_fallback() {
        assert_eq!(args(&["--scene", "paris"]).unwrap().scene.key, 5);
        assert_eq!(fallback_scene().name, "glyph");
        assert!(matches!(
            fallback_scene().source,
            scenes::Source::MultiApp(_)
        ));
    }
}
