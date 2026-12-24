// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An opaque paint belongs to the use of an image (R50, D-130), on
//! `metal`: the cases are `opaque_paint`'s, which `model_opaque_paint.rs`
//! runs on the other renderers. The keys left out are the GPU's own count
//! (`Hooks::keys_skipped`).
//!
//! Each case runs in a child of the GPU harness (`harness`, described in
//! `gpu.rs`) twice: under API and shader validation, and under API
//! validation alone, where the kernels are compiled as in use. It runs
//! only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise prints
//! a skip line and passes.

mod harness;
mod image_cases;
mod opaque_paint;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, Validation, run_case};

const TIMEOUT: Duration = Duration::from_secs(2 * 60);

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

macro_rules! cases {
    ($($(#[$doc:meta])* $name:ident;)*) => {
        $($(#[$doc])*
        #[test]
        fn $name() {
            for validation in [Validation::Full, Validation::ApiOnly] {
                let case = concat!("opaque_paint/", stringify!($name));
                if let Err(failure) = run_case(case, TIMEOUT, validation) {
                    panic!("{validation:?}: {failure}");
                }
            }
        })*
    };
}

cases! {
    /// Mutations checked: the flag of an image's first paint taken for all
    /// its paints; the opaque bit left out of the paint row.
    both_ways_in_one_frame;
    /// Mutation checked: alpha 255 in the colour word of a coverage image's
    /// paint.
    no_effect_on_coverage;
    /// Mutations checked: the colour word that the skip reads taken from the
    /// first paint of an image, never opaque, or opaque for every colour
    /// image.
    the_skip_follows_the_paint;
    /// Mutation checked: the opaque bit left out of the paint row.
    alike_when_every_alpha_is_255;
    /// Mutation checked: an image's flag kept from the first frame that
    /// paints it.
    the_flag_changed_between_frames;
    /// Six renders into images, none waited for, the flag changed from each
    /// to the next.
    ///
    /// Mutation checked: an image's flag kept from the first frame that
    /// paints it.
    renders_in_flight_keep_their_flags;
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::{SurfaceSize, TileSize};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::Hooks;

    use super::harness::{NO_DEVICE, PASSED};
    use super::opaque_paint::{self, Counted};

    impl Counted for MetalRenderer {
        fn skipped(&mut self, _: SurfaceSize, _: TileSize) -> Option<u64> {
            Some(self.keys_skipped())
        }
    }

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| {
            let r = &mut MetalRenderer::new().expect("a Metal device");
            match case.strip_prefix("opaque_paint/").unwrap_or("") {
                "both_ways_in_one_frame" => opaque_paint::both_ways_in_one_frame(r),
                "no_effect_on_coverage" => opaque_paint::no_effect_on_coverage(r),
                "the_skip_follows_the_paint" => opaque_paint::the_skip_follows_the_paint(r),
                "alike_when_every_alpha_is_255" => opaque_paint::alike_when_every_alpha_is_255(r),
                "the_flag_changed_between_frames" => {
                    opaque_paint::the_flag_changed_between_frames(r);
                }
                "renders_in_flight_keep_their_flags" => {
                    opaque_paint::frames_in_flight_keep_their_flags(r);
                }
                _ => panic!("unknown GPU case {case}"),
            }
        });
        println!("{PASSED}: {case}");
    }
}
