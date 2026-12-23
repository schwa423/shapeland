// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Writes frames of the meadow as PNG files, drawn by `simd`, and prints
//! each one's counts:
//!
//!     cargo run --release -p spinext-timing --example meadow_stills -- DIR WxH FRAME...

#[cfg(target_os = "macos")]
fn main() -> Result<(), String> {
    use spinext_core::{SurfaceSize, Target, TileSize};
    use spinext_timing::meadow::play::Player;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: meadow_stills DIR WxH FRAME...";
    let [dir, size, frames @ ..] = &args[..] else {
        return Err(usage.into());
    };
    let (w, h) = size
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .ok_or(usage)?;
    let size = SurfaceSize::new(w, h);
    let mut r = spinext_simd::SimdRenderer::new();
    let mut player = Player::new(&mut r, size)?;
    for frame in frames {
        let f: u64 = frame.parse().map_err(|_| usage)?;
        let mut target = Target::new(size);
        let frame = player.build(&mut r, f)?.clone();
        spinext_core::Renderer::render(&mut r, &frame, TileSize::T16, &mut target)
            .map_err(|e| format!("frame {f}: {e:?}"))?;
        println!("frame {f}: {:?}", player.counts());
        player.release(&mut r)?;
        let path = std::path::Path::new(dir).join(format!("meadow-{w}x{h}-{f:05}.png"));
        spinext_testkit::compare::write_image_png(&path, &target)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {}
