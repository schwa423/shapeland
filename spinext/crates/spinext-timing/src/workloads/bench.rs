// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `bench` units' pure parts (design/013, step dm4), every host:
//! the frame kinds a block times, the two views each alternates between,
//! where the bench scenes' files are found at run time, and the blocks'
//! names. The blocks themselves (macOS) are in `bench_blocks`.
//!
//! A `bench` unit is one bench scene at one surface size
//! ([`BENCH_UNITS`]: Tiger and Paris-30k at 1280 × 800 and at the
//! published 2048 × 2048). Its blocks render, through the demo's frame
//! builder ([`crate::demo::frame::Stage`], the guarded builder with
//! culling and clipping), frames whose view alternates between the two
//! views [`scripted_views`] gives for a [`BenchKind`]: so each timed frame
//! is one view change, of the kind named, as the demo would draw it.
//!
//! The scene files are not in git. A unit finds them at run time
//! ([`bench_file`]): under the directory [`BENCH_SCENES_VAR`] names when
//! it is set, else where the demo looks (the workspace's
//! `target/bench-scenes/`, a path compiled into the binary), so that a
//! binary built in a temporary worktree since removed
//! (`spinext/scripts/build-rev.sh`) still finds them.

use std::ffi::OsStr;
use std::path::PathBuf;

use crate::demo::scenes::{BenchScene, read_checked, workspace_root};
use crate::demo::view::View;

use super::{Params, Unit};

/// The environment variable naming the bench scenes' directory: the
/// directory holding `tiger/Ghostscript_Tiger.svg` and
/// `paris/paris-30k.svg` (`target/bench-scenes` in a checkout). Unset or
/// empty: the demo's lookup.
pub const BENCH_SCENES_VAR: &str = "SPINEXT_BENCH_SCENES";

/// The bench scenes' directory relative to the workspace's root, the
/// prefix of every [`BenchScene::path`].
pub const BENCH_SCENES_DIR: &str = "target/bench-scenes";

/// The `bench` units: Tiger and Paris-30k, each at 1280 × 800 and at
/// 2048 × 2048 (design/013, "Limits"). Not in the default set.
pub const BENCH_UNITS: [Unit; 4] = [
    Unit::Bench("tiger-1280x800"),
    Unit::Bench("tiger-2048x2048"),
    Unit::Bench("paris-1280x800"),
    Unit::Bench("paris-2048x2048"),
];

/// A `bench` block's frame kind: what changes between the two views it
/// alternates between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchKind {
    /// Whole-pixel pans of the home view, +[`MOVE_PX`] and −[`MOVE_PX`]
    /// in x: a move frame, no fill prepared.
    Move,
    /// Home and home times [`ZOOM_STEP`] about the centre: a transform
    /// change, every fill in view prepared again.
    Zoom,
    /// Home and home rotated by [`ROTATE_DEG`] about the centre.
    Rotate,
    /// Pans of +[`FRAC_PX`] and −[`FRAC_PX`] in x (fractional pans on):
    /// every phase changes.
    FracPan,
    /// [`BenchKind::Move`] at [`DEEP_ZOOM`] times home about the scene's
    /// centre, where fills are clipped.
    DeepMove,
    /// [`BenchKind::Zoom`] at [`DEEP_ZOOM`] times home.
    DeepZoom,
}

/// The whole-pixel pan of a move frame, px.
pub const MOVE_PX: i64 = 3;
/// The zoom factor of a zoom frame.
pub const ZOOM_STEP: f64 = 1.01;
/// The rotation of a rotate frame, degrees.
pub const ROTATE_DEG: f64 = 1.0;
/// The fractional pan, px.
pub const FRAC_PX: f64 = 0.5;
/// The deep kinds' zoom, times home.
pub const DEEP_ZOOM: f64 = 1000.0;

impl BenchKind {
    /// Every kind, in the order a unit runs them.
    pub const ALL: [BenchKind; 6] = [
        BenchKind::Move,
        BenchKind::Zoom,
        BenchKind::Rotate,
        BenchKind::FracPan,
        BenchKind::DeepMove,
        BenchKind::DeepZoom,
    ];

    /// `move`, `zoom`, `rotate`, `fracpan`, `deep-move`, `deep-zoom`.
    pub fn name(self) -> &'static str {
        match self {
            BenchKind::Move => "move",
            BenchKind::Zoom => "zoom",
            BenchKind::Rotate => "rotate",
            BenchKind::FracPan => "fracpan",
            BenchKind::DeepMove => "deep-move",
            BenchKind::DeepZoom => "deep-zoom",
        }
    }

    /// The kind [`BenchKind::name`] names.
    pub fn parse(s: &str) -> Option<BenchKind> {
        BenchKind::ALL.into_iter().find(|k| k.name() == s)
    }

    /// Whether the frames prepare nothing (whole-pixel pans).
    pub fn is_move(self) -> bool {
        matches!(self, BenchKind::Move | BenchKind::DeepMove)
    }
}

/// The kinds a scene's unit times: the four for every scene, and for
/// Paris also the two deep kinds.
///
/// ```
/// use spinext_timing::workloads::bench::kinds_of;
/// assert_eq!(kinds_of("tiger").len(), 4);
/// assert_eq!(kinds_of("paris").len(), 6);
/// ```
pub fn kinds_of(scene: &str) -> &'static [BenchKind] {
    if scene == "paris" {
        &BenchKind::ALL
    } else {
        &BenchKind::ALL[..4]
    }
}

/// A `bench` unit's scene and surface size from its name
/// (`{scene}-{W}x{H}`); `None` for another name.
///
/// ```
/// use spinext_timing::workloads::bench::unit_parts;
/// assert_eq!(unit_parts("paris-2048x2048"), Some(("paris", (2048, 2048))));
/// assert_eq!(unit_parts("paris"), None);
/// ```
pub fn unit_parts(name: &str) -> Option<(&str, (u32, u32))> {
    let (scene, size) = name.split_once('-')?;
    let (w, h) = size.split_once('x')?;
    Some((scene, (w.parse().ok()?, h.parse().ok()?)))
}

/// The two views a `kind` block alternates between, from the scene's
/// home view on a surface of `size`: the first is the view its frames
/// start from (home, or home at [`DEEP_ZOOM`] for a deep kind), the
/// second that view changed as the kind says, about the surface's centre
/// (where the home view puts the home rectangle's centre). `None` when a
/// change leaves the view unchanged (past a clamp).
pub fn scripted_views(kind: BenchKind, home: View, size: (u32, u32)) -> Option<[View; 2]> {
    let c = [f64::from(size.0) / 2.0, f64::from(size.1) / 2.0];
    let mut a = home;
    if matches!(kind, BenchKind::DeepMove | BenchKind::DeepZoom) && !a.zoom_about(DEEP_ZOOM, c) {
        return None;
    }
    let mut b = a;
    let changed = match kind {
        BenchKind::Move | BenchKind::DeepMove => b.pan_whole([MOVE_PX, 0]),
        BenchKind::Zoom | BenchKind::DeepZoom => b.zoom_about(ZOOM_STEP, c),
        BenchKind::Rotate => b.rotate_about(ROTATE_DEG.to_radians(), c),
        BenchKind::FracPan => b.pan_by([FRAC_PX, 0.0]),
    };
    (changed && a != b).then_some([a, b])
}

/// A `bench` block's name: `bench/{scene}-{W}x{H}/{kind}; metal in
/// place; b2b warm; sampled` (or `no markers`).
///
/// ```
/// use spinext_timing::workloads::bench::{bench_block, BenchKind};
/// assert_eq!(bench_block("paris", (1280, 800), BenchKind::DeepZoom, false),
///     "bench/paris-1280x800/deep-zoom; metal in place; b2b warm; no markers");
/// ```
pub fn bench_block(scene: &str, size: (u32, u32), kind: BenchKind, sampled: bool) -> String {
    let markers = if sampled { "sampled" } else { "no markers" };
    format!(
        "bench/{scene}-{}x{}/{}; metal in place; b2b warm; {markers}",
        size.0,
        size.1,
        kind.name()
    )
}

/// The blocks a `bench` unit runs for each kind it times, in order: whether
/// each has stage markers. Both, but with [`Params::bench_only`] alone the
/// one without.
///
/// ```
/// use spinext_timing::workloads::Params;
/// use spinext_timing::workloads::bench::{BenchKind, bench_variants};
/// let mut p = Params::default();
/// assert_eq!(bench_variants(&p), [true, false]);
/// p.bench_only = Some(BenchKind::Move);
/// assert_eq!(bench_variants(&p), [false]);
/// p.bench_markers = true;
/// assert_eq!(bench_variants(&p), [true, false]);
/// ```
pub fn bench_variants(params: &Params) -> &'static [bool] {
    if params.bench_only.is_some() && !params.bench_markers {
        &[false]
    } else {
        &[true, false]
    }
}

/// What covers the surface in the `image-cover` blocks (design/024
/// prediction 9). All three hide everything beneath, in every tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    /// One opaque colour; the frame is drawn with the plain form of
    /// composite.
    Fill,
    /// An image of the surface's size under an opaque paint at m = 0; the
    /// frame is drawn with the image form.
    Image,
    /// [`Cover::Fill`]'s frame drawn with the image form: what the larger
    /// kernel costs, apart from reading an image.
    FillImageForm,
}

impl Cover {
    /// Every cover.
    pub const ALL: [Cover; 3] = [Cover::Fill, Cover::Image, Cover::FillImageForm];

    /// `fill`, `image` or `fill-image-form`.
    pub fn name(self) -> &'static str {
        match self {
            Cover::Fill => "fill",
            Cover::Image => "image",
            Cover::FillImageForm => "fill-image-form",
        }
    }

    /// The cover [`Cover::name`] names.
    pub fn parse(s: &str) -> Option<Cover> {
        Cover::ALL.into_iter().find(|c| c.name() == s)
    }
}

/// The name of the `image-cover` block of `scene` at `size`. It is the same
/// for every [`Cover`], so that `compare` sets one cover's rows beside
/// another's; the run's `params` and the block's item `cover` say which it
/// was.
///
/// ```
/// use spinext_timing::workloads::bench::image_cover_block;
/// assert_eq!(image_cover_block("paris", (1280, 800)),
///     "image-cover/paris-1280x800/move; covered; metal in place; b2b warm; sampled");
/// ```
pub fn image_cover_block(scene: &str, size: (u32, u32)) -> String {
    format!(
        "image-cover/{scene}-{}x{}/{}; covered; metal in place; b2b warm; sampled",
        size.0,
        size.1,
        BenchKind::Move.name()
    )
}

/// The crossing's zoom (design/017, "The `bench-second` blocks"): its
/// second view is home times this about the surface's centre, so that
/// each frame of the alternation changes the retention layer's level.
pub const CROSS_ZOOM: f64 = 4.0;

/// A `bench-second` block's kind: a `bench` kind, the level crossing,
/// or one of the four crossing kinds of design/018 (section 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondKind {
    /// The `bench` kind's views ([`scripted_views`]).
    Bench(BenchKind),
    /// Home and home times [`CROSS_ZOOM`] ([`crossing_views`]).
    Crossing,
    /// `crossing-in`: set-up `Stage::clear`, A; timed B, a cold crossing.
    CrossingIn,
    /// `crossing-out`: set-up `Stage::clear`, B; timed A, a cold crossing.
    CrossingOut,
    /// `crossing-back-in`: set-up B, A; timed B.
    CrossingBackIn,
    /// `crossing-back-out`: set-up A, B; timed A.
    CrossingBackOut,
}

impl SecondKind {
    /// The kind's name: the `bench` kind's, `crossing`, `crossing-in`,
    /// `crossing-out`, `crossing-back-in` or `crossing-back-out`.
    pub fn name(self) -> &'static str {
        match self {
            SecondKind::Bench(k) => k.name(),
            SecondKind::Crossing => "crossing",
            SecondKind::CrossingIn => "crossing-in",
            SecondKind::CrossingOut => "crossing-out",
            SecondKind::CrossingBackIn => "crossing-back-in",
            SecondKind::CrossingBackOut => "crossing-back-out",
        }
    }
}

/// The group's kinds for a scene in block order (the scene's bench
/// kinds, `Crossing`, then the four).
pub fn second_kinds_of(scene: &str) -> Vec<SecondKind> {
    kinds_of(scene)
        .iter()
        .map(|&k| SecondKind::Bench(k))
        .chain([
            SecondKind::Crossing,
            SecondKind::CrossingIn,
            SecondKind::CrossingOut,
            SecondKind::CrossingBackIn,
            SecondKind::CrossingBackOut,
        ])
        .collect()
}

/// The crossing's two views: home, and home times [`CROSS_ZOOM`] about
/// the surface's centre; `None` when the zoom leaves the view unchanged
/// (past a clamp).
pub fn crossing_views(home: View, size: (u32, u32)) -> Option<[View; 2]> {
    let c = [f64::from(size.0) / 2.0, f64::from(size.1) / 2.0];
    let mut b = home;
    (b.zoom_about(CROSS_ZOOM, c) && home != b).then_some([home, b])
}

/// A `bench-second` block's name: `bench-second/{scene}-{W}x{H}/{kind};
/// metal in place; b2b warm; no markers`.
///
/// ```
/// use spinext_timing::workloads::bench::{bench_second_block, SecondKind};
/// assert_eq!(bench_second_block("tiger", (1280, 800), SecondKind::Crossing),
///     "bench-second/tiger-1280x800/crossing; metal in place; b2b warm; no markers");
/// ```
pub fn bench_second_block(scene: &str, size: (u32, u32), kind: SecondKind) -> String {
    format!(
        "bench-second/{scene}-{}x{}/{}; metal in place; b2b warm; no markers",
        size.0,
        size.1,
        kind.name()
    )
}

/// design/019 section 8: the period of the `bench-paced` blocks, 100 ms.
pub const BENCH_PACED_PERIOD_NS: u64 = 100_000_000;

/// The name of a `flush-apart` block (design/019 section 8) of `scene`
/// at `size`: `bench-second`'s zoom frame with the flush joined to the
/// render, or `apart` from it.
///
/// ```
/// use spinext_timing::workloads::bench::flush_apart_block;
/// assert_eq!(
///     flush_apart_block("tiger", (2048, 2048), true),
///     "flush-apart/tiger-2048x2048/zoom; apart; metal in place; b2b warm; no markers"
/// );
/// ```
pub fn flush_apart_block(scene: &str, size: (u32, u32), apart: bool) -> String {
    format!(
        "flush-apart/{scene}-{}x{}/{}; {}; metal in place; b2b warm; no markers",
        size.0,
        size.1,
        BenchKind::Zoom.name(),
        if apart { "apart" } else { "joined" }
    )
}

/// The name of a `bench-paced` block (design/019 section 8) of `scene`
/// at `size`: the zoom frame of `bench`'s builder, or with `second` of
/// `bench-second`'s, paced at [`BENCH_PACED_PERIOD_NS`].
///
/// ```
/// use spinext_timing::workloads::bench::bench_paced_block;
/// assert_eq!(
///     bench_paced_block("paris", (1280, 800), true),
///     "bench-paced/paris-1280x800/zoom; second; metal in place; paced 100 ms; no markers"
/// );
/// ```
pub fn bench_paced_block(scene: &str, size: (u32, u32), second: bool) -> String {
    format!(
        "bench-paced/{scene}-{}x{}/{}; {}metal in place; paced {} ms; no markers",
        size.0,
        size.1,
        BenchKind::Zoom.name(),
        if second { "second; " } else { "" },
        BENCH_PACED_PERIOD_NS / 1_000_000
    )
}

/// The `bench-tiles` units (OQ-41, D-83 item 2): the `bench` units'
/// scenes and sizes, each of [`tile_kinds_of`]'s kinds at every tile
/// size of [`TILE_SIZES`]. The block group `bench-tiles`; not in the
/// default set.
pub const BENCH_TILES_UNITS: [Unit; 4] = [
    Unit::BenchTiles("tiger-1280x800"),
    Unit::BenchTiles("tiger-2048x2048"),
    Unit::BenchTiles("paris-1280x800"),
    Unit::BenchTiles("paris-2048x2048"),
];

/// The tile sizes a `bench-tiles` unit runs, in pixels, in order: T16,
/// T8, T4.
pub const TILE_SIZES: [u32; 3] = [16, 8, 4];

/// The kinds a scene's `bench-tiles` unit times: move and zoom, and for
/// Paris also deep zoom.
///
/// ```
/// use spinext_timing::workloads::bench::{tile_kinds_of, BenchKind};
/// assert_eq!(tile_kinds_of("tiger"), [BenchKind::Move, BenchKind::Zoom]);
/// assert_eq!(tile_kinds_of("paris").len(), 3);
/// ```
pub fn tile_kinds_of(scene: &str) -> &'static [BenchKind] {
    if scene == "paris" {
        &[BenchKind::Move, BenchKind::Zoom, BenchKind::DeepZoom]
    } else {
        &[BenchKind::Move, BenchKind::Zoom]
    }
}

/// A `bench-tiles` block's name, its tile size `tile` in pixels:
/// `bench-tiles/{scene}-{W}x{H}/{kind}/T{tile}; metal in place; b2b warm;
/// no markers`, the tile size a segment of the name as the stage set's
/// `render/.../T16` blocks carry it.
///
/// ```
/// use spinext_timing::workloads::bench::{bench_tiles_block, BenchKind};
/// assert_eq!(bench_tiles_block("paris", (2048, 2048), BenchKind::Zoom, 8),
///     "bench-tiles/paris-2048x2048/zoom/T8; metal in place; b2b warm; no markers");
/// ```
pub fn bench_tiles_block(scene: &str, size: (u32, u32), kind: BenchKind, tile: u32) -> String {
    format!(
        "bench-tiles/{scene}-{}x{}/{}/T{tile}; metal in place; b2b warm; no markers",
        size.0,
        size.1,
        kind.name(),
    )
}

/// Where `scene`'s file is, given [`BENCH_SCENES_VAR`]'s value `var`:
/// under that directory when set and not empty (`environment`), else the
/// demo's lookup, the workspace's root joined with the scene's path
/// (`compiled`). A pure function of its arguments.
pub fn bench_file(scene: &BenchScene, var: Option<&OsStr>) -> (PathBuf, &'static str) {
    let rel = scene
        .path
        .strip_prefix(BENCH_SCENES_DIR)
        .map(|r| r.trim_start_matches('/'))
        .unwrap_or(scene.path);
    match var {
        Some(v) if !v.is_empty() => (PathBuf::from(v).join(rel), "environment"),
        _ => (workspace_root().join(scene.path), "compiled"),
    }
}

/// `scene`'s file found by [`bench_file`] with `var`, read and checked
/// by SHA-256 ([`read_checked`]): its bytes and where it was found
/// (`environment` or `compiled`), or the demo's message naming the path,
/// the expected SHA-256 and URL, and that fetching needs the owner's
/// approval (D-57).
pub fn read_bench(
    scene: &BenchScene,
    var: Option<&OsStr>,
) -> Result<(Vec<u8>, &'static str), String> {
    let (path, source) = bench_file(scene, var);
    Ok((read_checked(scene, &path)?, source))
}

#[cfg(test)]
mod tests {
    //! Mutations, run and restored (D-19): `bench_file`'s first arm made
    //! `Some(v) if v.is_empty()` (the variable ignored): caught by
    //! `the_variable_is_read_before_the_compiled_path`; `read_bench`
    //! returning the bytes unchecked (`std::fs::read(&path)`, errors
    //! mapped to strings): caught by `a_missing_or_altered_file_stops_with_the_message`.

    use super::*;
    use crate::demo::scenes::{PARIS, TIGER};
    use crate::demo::view::{FrameKind, frame_kind};

    #[test]
    fn the_variable_is_read_before_the_compiled_path() {
        let dir = OsStr::new("/somewhere/scenes");
        assert_eq!(
            bench_file(&TIGER, Some(dir)),
            (
                PathBuf::from("/somewhere/scenes/tiger/Ghostscript_Tiger.svg"),
                "environment"
            )
        );
        assert_eq!(
            bench_file(&PARIS, Some(dir)).0,
            PathBuf::from("/somewhere/scenes/paris/paris-30k.svg")
        );
        for var in [None, Some(OsStr::new(""))] {
            assert_eq!(
                bench_file(&PARIS, var),
                (workspace_root().join(PARIS.path), "compiled")
            );
        }
    }

    /// A missing file and an altered one under the variable's directory
    /// stop with the demo's message (path, SHA-256, URL, approval).
    #[test]
    fn a_missing_or_altered_file_stops_with_the_message() {
        let dir = std::env::temp_dir().join(format!("spinext-bench-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("tiger")).unwrap();
        let altered = dir.join("tiger/Ghostscript_Tiger.svg");
        std::fs::write(&altered, b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        // Off macOS there is no hash (design/009) and the message says so.
        let altered_says = if cfg!(target_os = "macos") {
            "it differs"
        } else {
            "no SHA-256 on this host"
        };
        for (scene, what) in [(&PARIS, "No such file"), (&TIGER, altered_says)] {
            let e = read_bench(scene, Some(dir.as_os_str())).unwrap_err();
            for part in [
                &bench_file(scene, Some(dir.as_os_str()))
                    .0
                    .display()
                    .to_string(),
                scene.sha256,
                scene.url,
                "the owner's approval",
                what,
            ] {
                assert!(e.contains(part), "{e:?} lacks {part:?}");
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The default set is unchanged (no `bench` unit; the units it had
    /// before dm4, in order); `--blocks bench` gives the four units, each
    /// also by name; `--bench-only` takes a kind's name only.
    #[test]
    fn bench_is_not_in_the_default_set() {
        use crate::run::parse_run_args;
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let default = parse_run_args(&args(&["--out", "d"])).unwrap();
        let names: Vec<String> = default.units.iter().map(|u| u.name()).collect();
        assert_eq!(
            names.join(" "),
            "flush render:glyph render:glyph-rounded stage-paced paced:glyph paced:line \
             paced:paragraph b2b:glyph b2b:line b2b:paragraph prepare:glyph prepare:line \
             prepare:paragraph"
        );
        assert_eq!(default.params.bench_only, None);
        let b = parse_run_args(&args(&["--out", "d", "--blocks", "bench"])).unwrap();
        assert_eq!(b.units, BENCH_UNITS.to_vec());
        for u in BENCH_UNITS {
            let one = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(one.units, vec![u]);
        }
        let o = parse_run_args(&args(&["--out", "d", "--bench-only", "deep-move"])).unwrap();
        assert_eq!(o.params.bench_only, Some(BenchKind::DeepMove));
        assert!(parse_run_args(&args(&["--out", "d", "--bench-only", "pan"])).is_err());
    }

    /// Each kind's two views are of the kind named: a move's differ by
    /// whole pixels only, every other kind's are a transform change; the
    /// deep kinds start at 1,000 times home about the centre, the others
    /// at home.
    #[test]
    fn the_scripted_views_are_of_their_kinds() {
        let size = (1280, 800);
        let home = View::home([0.0, 0.0, 1100.0, 1062.0], size).unwrap();
        for kind in BenchKind::ALL {
            let [a, b] = scripted_views(kind, home, size).unwrap();
            let want = if kind.is_move() {
                FrameKind::Move
            } else {
                FrameKind::TransformChange
            };
            assert_eq!(frame_kind(Some(&a), &b), want, "{kind:?}");
            assert_eq!(frame_kind(Some(&b), &a), want, "{kind:?}");
            let deep = matches!(kind, BenchKind::DeepMove | BenchKind::DeepZoom);
            let scale = if deep {
                home.scale * DEEP_ZOOM
            } else {
                home.scale
            };
            assert!((a.scale - scale).abs() <= 1e-9 * scale, "{kind:?}");
            // The surface's centre shows the same scene point in both
            // starting views.
            let c = [640.0, 400.0];
            let (p, q) = (home.unapply(c), a.unapply(c));
            assert!((p[0] - q[0]).abs() < 1e-9 && (p[1] - q[1]).abs() < 1e-9);
            assert_eq!(BenchKind::parse(kind.name()), Some(kind));
        }
        let [a, b] = scripted_views(BenchKind::Move, home, size).unwrap();
        assert_eq!(b.whole[0] - a.whole[0], MOVE_PX);
        let [a, b] = scripted_views(BenchKind::FracPan, home, size).unwrap();
        let (ta, tb) = (a.translation(), b.translation());
        assert!((tb[0] - ta[0] - FRAC_PX).abs() < 1e-12 && ta[1] == tb[1]);
        let [a, b] = scripted_views(BenchKind::Rotate, home, size).unwrap();
        assert!((b.angle - a.angle - ROTATE_DEG.to_radians()).abs() < 1e-12);
        let [a, b] = scripted_views(BenchKind::Zoom, home, size).unwrap();
        assert!((b.scale / a.scale - ZOOM_STEP).abs() < 1e-12);
        assert_eq!(BenchKind::parse("nosuch"), None);
        for u in BENCH_UNITS {
            let Unit::Bench(name) = u else { panic!() };
            let (scene, sz) = unit_parts(name).unwrap();
            assert!(crate::demo::scenes::find(scene).is_some());
            assert!(sz == (1280, 800) || sz == (2048, 2048));
        }
    }
}

#[cfg(test)]
mod tile_tests {
    use super::*;

    /// `--blocks bench-tiles` gives the four units, each also by name,
    /// none in the default set; their scenes and sizes are the `bench`
    /// units'; the block names of a unit's kinds and tile sizes are
    /// distinct and carry `/T{n}`, and none is a `bench` block's name.
    /// Mutation run: `parse_run_args` without the `bench-tiles` arm: the
    /// argument was rejected and the test failed; restored.
    #[test]
    fn bench_tiles_group_selects_the_units() {
        use crate::run::parse_run_args;
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "bench-tiles"])).unwrap();
        assert_eq!(a.units, BENCH_TILES_UNITS.to_vec());
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        assert!(!d.units.iter().any(|u| matches!(u, Unit::BenchTiles(_))));
        let mut names = std::collections::HashSet::new();
        for (u, b) in BENCH_TILES_UNITS.into_iter().zip(BENCH_UNITS) {
            let one = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(one.units, vec![u]);
            let (Unit::BenchTiles(t), Unit::Bench(n)) = (u, b) else {
                panic!()
            };
            assert_eq!(t, n);
            let (scene, size) = unit_parts(t).unwrap();
            for &kind in tile_kinds_of(scene) {
                assert!(kinds_of(scene).contains(&kind));
                for px in TILE_SIZES {
                    let name = bench_tiles_block(scene, size, kind, px);
                    assert!(name.contains(&format!("/{}/T{px};", kind.name())));
                    assert_ne!(name, bench_block(scene, size, kind, false));
                    assert!(names.insert(name));
                }
            }
        }
        // Tiger two kinds, Paris three, each at two sizes and three tiles.
        assert_eq!(names.len(), (2 * 2 + 3 * 2) * 3);
    }
}
