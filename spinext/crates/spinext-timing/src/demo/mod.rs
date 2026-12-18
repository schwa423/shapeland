// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `demo` subcommand (design/013): an interactive viewer of Spinext's
//! renderers in the harness's window. It runs no workload, records no
//! machine state and writes no file; nothing else in the crate reaches
//! it.
//!
//! - [`view`]: the view, the input mapping, the zoom clamp, placement and
//!   frame kinds, the title's readout. Pure, every host.
//! - [`scenes`]: the scene table (Tiger), the file check, the stroke
//!   outlines' levels. Every host.
//! - `frame` (macOS): the scene loader's use (tolerance, anchoring) and
//!   the frame builder.
//! - `window` (macOS): the window, its input, the render thread on
//!   `metal`, the title.

pub mod scenes;
pub mod view;

#[cfg(target_os = "macos")]
pub mod frame;
#[cfg(target_os = "macos")]
pub mod window;

use scenes::BenchScene;

/// `demo --help`'s text.
pub const HELP: &str = "\
usage: spinext-timing demo [--scene tiger]

An interactive viewer (design/013): the scene in a 1280 x 800 window drawn by
metal, T16. The scene's file is not in git; it is checked by SHA-256 first.
The bundle spinext/scripts/make-app.sh makes starts it as a foreground app:

  open -n target/timing-app/SpinextTiming.app --args demo --scene tiger

  left drag, two-finger scroll   pan (whole pixels)
  mouse wheel, pinch             zoom about the cursor
  two-finger rotate              rotate about the cursor
  two-finger double tap, 0       home view
  arrows (shift: x50)            pan by 1 px
  = / -                          zoom about the window centre by 1.25
  [ / ] (shift: x10)             rotate by 0.5 deg about the window centre
  escape                         quit

The title shows the scene, renderer, tile size, the last frame's kind, fills
prepared, CPU time to wait() returning, GPU time, zoom, rotation, last error.
";

/// The `demo` subcommand's arguments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DemoArgs {
    /// The scene shown.
    pub scene: &'static BenchScene,
}

/// Parses `demo`'s arguments (after `demo`): `--scene NAME` (default
/// `tiger`), each at most once. `--help` is the caller's.
pub fn parse_demo_args(args: &[String]) -> Result<DemoArgs, String> {
    let mut scene = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--scene" => {
                if scene.is_some() {
                    return Err("--scene given twice".into());
                }
                let name = it.next().ok_or("--scene needs a value")?;
                scene = Some(scenes::find(name).ok_or_else(|| {
                    let names: Vec<&str> = scenes::SCENES.iter().map(|s| s.name).collect();
                    format!("no scene {name:?} (scenes: {})", names.join(", "))
                })?);
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(DemoArgs {
        scene: scene.unwrap_or(&scenes::TIGER),
    })
}

/// Runs the demo (macOS): checks the scene's file, then opens the window
/// on the calling thread, which must be the main thread, until escape.
/// A missing or different file is an error with
/// [`scenes::file_message`], before any window opens.
#[cfg(target_os = "macos")]
pub fn run(args: &DemoArgs) -> Result<(), String> {
    let path = scenes::workspace_root().join(args.scene.path);
    let bytes = scenes::read_checked(args.scene, &path)?;
    window::run(*args.scene, bytes)
}

#[cfg(test)]
mod tests {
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
            &["--scene", "paris"],
            &["--scene", "tiger", "--scene", "tiger"],
            &["--size", "1x1"],
        ] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }
}
