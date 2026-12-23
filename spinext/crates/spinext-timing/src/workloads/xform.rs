// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `xform` units (experiment x12b; design/012, "The experiment
//! before the build", part (b); D-56, D-57): the second preparation's
//! per-point transform in exact integers on the GPU against a float
//! kernel doing the same job, through `spinext_metal::xform_hooks`.
//!
//! A unit is a point count: Line's, 73,709, or ten times it. Its data
//! are `xform_hooks::seeded`'s, over as many fills as the multi-app Line
//! scene at the run's size has: seeded points over the full stored range,
//! similarities and strongly anisotropic transforms whose shifts cover 35
//! to 39 (the module `xform_hooks` says how).
//!
//! The check before timing: each kernel once on the block's own buffers,
//! then `xform_hooks::check_outputs`: the integer kernel's output equal
//! to the CPU rule byte for byte on every point, the float kernel's
//! within each fill's stated tolerance.
//!
//! A timed sample is one command buffer of the integer kernel, waited
//! for, then one of the float kernel, waited for: the two alternate
//! command buffer by command buffer, back to back, so that both meet the
//! same GPU state. Rows: `int_gpu` and `float_gpu` (each command buffer's
//! `GPUEndTime − GPUStartTime`, as `gpu_cb` reads a render's),
//! `int_wall` and `float_wall` (commit to the wait's return), and
//! `int_minus_float_gpu`, the sample's difference.

use std::time::Instant;

use objc2::Message;
use spinext_metal::xform_hooks::{
    CLASS_K, Kernel, SEED, XformKernels, check_outputs, cpu_transform, pair_bytes, seeded,
};

use super::host::{FrameFn, FrameOut, Host, Pace};
use super::stages::multiapp;
use super::{XFORM_FRAMES, xform_block};

/// The `xform` unit of `points` points: its block, as the module says.
pub(super) fn xform_part(h: &mut Host<'_>, points: u32) -> Result<(), String> {
    let block = xform_block(points);
    let fills = multiapp("line", h.size())?.fills.len();
    let data = seeded(points as usize, fills, SEED).map_err(|e| format!("{block}: {e}"))?;
    let cpu = pair_bytes(&cpu_transform(&data));
    let kernels = XformKernels::new(&data).map_err(|e| format!("{block}: {e}"))?;
    let device = kernels.device().retain();
    kernels.run(Kernel::Int)?;
    kernels.run(Kernel::Float)?;
    let report = check_outputs(
        &data,
        &cpu,
        &kernels.output(Kernel::Int),
        &kernels.output(Kernel::Float),
    )
    .map_err(|e| format!("{block}: {e}"))?;
    let per_k: Vec<String> = (35..=39u32)
        .map(|k| {
            let n = data.fills.iter().filter(|f| f.int.k == k).count();
            format!("k{k}:{n}")
        })
        .collect();
    let items = vec![
        (
            "check".to_string(),
            format!(
                "integer kernel equal to the cpu rule byte for byte on all {} points; float \
                 kernel within each fill's tolerance (largest difference {} subpixels, largest \
                 tolerance {})",
                report.points, report.float_max_diff, report.float_max_tol
            ),
        ),
        (
            "note".to_string(),
            format!(
                "seeded points (seed {SEED:#x}) over {fills} fills (Line's count), |q| up to \
                 2^29; fill classes by index mod 6 with k {CLASS_K:?}; fills per k {}; a sample \
                 is one integer command buffer then one float command buffer, each waited for",
                per_k.join(",")
            ),
        ),
    ];
    let mut out = FrameFn(|| {
        let t0 = Instant::now();
        let int = kernels.run(Kernel::Int)?;
        let t1 = Instant::now();
        let float = kernels.run(Kernel::Float)?;
        let t2 = Instant::now();
        let int_gpu = (int.end - int.start) * 1e6;
        let float_gpu = (float.end - float.start) * 1e6;
        Ok(FrameOut {
            rows: vec![
                ("int_gpu".to_string(), int_gpu),
                ("float_gpu".to_string(), float_gpu),
                ("int_wall".to_string(), (t1 - t0).as_secs_f64() * 1e6),
                ("float_wall".to_string(), (t2 - t1).as_secs_f64() * 1e6),
                ("int_minus_float_gpu".to_string(), int_gpu - float_gpu),
            ],
            gpu: Some((int.start, float.end)),
            traced: None,
        })
    });
    h.block(block, Pace::B2b, XFORM_FRAMES, &device, &mut out, items)
}
