// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `spinext-metal`'s kernels on this machine's GPU, and the harness that
//! runs them.
//!
//! Every case runs its GPU work in a child process: this test binary run
//! again with `--exact child` and the environment variable
//! `SPINEXT_METAL_GPU_CASE` naming the case. The parent sets
//! `MTL_DEBUG_LAYER=1`, `MTL_SHADER_VALIDATION=1` and the variables that
//! check every device memory access, send shader validation's messages to
//! standard error and stop the child at the first, in the child's
//! environment; kills the child when the case's timeout expires; and fails
//! the case on a timeout, a non-zero exit, a validation message in the
//! child's output, a command-buffer error the child reports, or a missing
//! pass marker. A counting gate runs up to four children at once within
//! a test binary (D-97); a case that must run alone (one that compares
//! GPU times, and the three self-tests below) waits until no other child
//! runs, and no other starts until it ends.
//!
//! A case runs only when `SPINEXT_REQUIRE_METAL=1` is set (decision
//! D-21). With it unset, each case prints one skip line naming the
//! variable and passes, without starting a child or touching Metal. With
//! it set, a case fails if there is no Metal device (no default device,
//! or not macOS).
//!
//! The harness is in `harness/mod.rs`, shared with `gpu_render.rs`.
//! It tests itself here: two cases run a deliberately faulty kernel and
//! a third feeds a failed command-buffer status to the check every
//! case uses (see `harness_reports_a_command_buffer_error`); each test
//! passes only if the harness reports that fault with the case named.
//! Each runs alone, so that what it provokes (a two-second timeout above
//! all) is not another child's doing, and its long kernel slows no
//! other case.

mod harness;

use std::env;

use harness::{CASE_VAR, SHORT, SMALL, Validation, expect_fault, run_in_child};

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    gpu::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// Mutation checked: swapping two fields of `RasterHeader` in its Rust
/// declaration only makes this case fail (the generated header's
/// `static_assert` of the field's offset stops the kernel compiling).
#[test]
fn layout_on_gpu() {
    run_in_child("layout", SMALL);
}

/// Harness self-test (a): a kernel whose bounded loop outlasts its
/// two-second timeout is killed.
///
/// Mutation checked: with the harness ignoring an expired timeout, the
/// child runs to completion and this test fails.
#[test]
fn harness_kills_a_kernel_past_its_timeout() {
    expect_fault("fault_timeout", SHORT, Validation::Full, "timeout");
}

/// Harness self-test (b): an out-of-bounds write is reported by shader
/// validation.
///
/// Mutation checked: with the harness ignoring validation messages, this
/// test fails.
#[test]
fn harness_reports_shader_validation() {
    expect_fault("fault_out_of_bounds", SMALL, Validation::Full, "validation");
}

/// Harness self-test (c): a command buffer that ends in an error fails
/// the case. The child feeds an error status, with no device and no GPU
/// work, to `completion`, the check `commit_and_wait` applies to every
/// case's command buffer, and reports the result as `run_kernel` does.
/// The case runs under API validation only, as design/006's repeated runs
/// do: there shader validation does not stop the child at a kernel's
/// fault, so the command buffer's status is the check that catches it.
///
/// Mutation checked: with `completion` ignoring the command buffer's
/// status, this test fails.
#[test]
fn harness_reports_a_command_buffer_error() {
    expect_fault(
        "fault_command_buffer",
        SMALL,
        Validation::ApiOnly,
        "command buffer",
    );
}

#[cfg(target_os = "macos")]
mod gpu {
    use super::harness::{COMMAND_BUFFER_ERROR, NO_DEVICE, PASSED};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_metal::{MTLCommandBufferStatus, MTLCommandQueue, MTLDevice};
    use spinext_core::layout::{PACKED, STRUCTS, Scalar};
    use spinext_metal::metal::{
        Buffer, CommandBuffer, Device, MTLCreateSystemDefaultDevice, commit_and_wait, compile,
        completion, dispatch, pipeline, read_shared, shared_buffer,
    };
    use spinext_metal::msl;

    pub fn run(case: &str) {
        if case == "fault_command_buffer" {
            fault_command_buffer(case);
            println!("{PASSED}: {case}");
            return;
        }
        let Some(device) = MTLCreateSystemDefaultDevice() else {
            println!("{NO_DEVICE}");
            return;
        };
        autoreleasepool(|_| match case {
            "layout" => layout(&device, case),
            "fault_timeout" => fault_timeout(&device, case),
            "fault_out_of_bounds" => fault_out_of_bounds(&device, case),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// Compiles `body` after the generated header and dispatches its
    /// function `name` with `buffers`, then waits; a command buffer that
    /// does not complete is reported to the parent and ends the child.
    fn run_kernel(
        device: &Device,
        case: &str,
        body: &str,
        name: &str,
        buffers: &[&Buffer],
        groups: usize,
        threads: usize,
    ) {
        let library = compile(device, body).unwrap_or_else(|e| panic!("compiling {name}: {e}"));
        let pipeline =
            pipeline(device, &library, name).unwrap_or_else(|e| panic!("pipeline {name}: {e}"));
        let queue = device.newCommandQueue().expect("a command queue");
        let command_buffer: Retained<CommandBuffer> =
            queue.commandBuffer().expect("a command buffer");
        dispatch(&command_buffer, &pipeline, buffers, groups, threads);
        report(case, commit_and_wait(&command_buffer));
    }

    /// Reports a command buffer that did not complete to the parent, and
    /// ends the child.
    fn report(case: &str, result: Result<(), String>) {
        if let Err(e) = result {
            for line in e.lines() {
                println!("{COMMAND_BUFFER_ERROR}: {case}: {line}");
            }
            panic!("GPU case {case}: command buffer error: {e}");
        }
    }

    /// Where an element starts in the layout kernel's input: 8-aligned.
    fn align8(n: usize) -> usize {
        n.div_ceil(8) * 8
    }

    /// The value Rust writes into field `f` of layout struct `s`: distinct
    /// across every field of every struct, negative for signed fields.
    fn struct_value(s: usize, f: usize, scalar: Scalar) -> u32 {
        let v = (s as u32 + 1) * 1000 + f as u32 + 1;
        match scalar {
            Scalar::U32 => v,
            Scalar::I32 => (-(v as i32)) as u32,
        }
    }

    /// The value Rust writes into field `f` of packed integer `p`, within
    /// its width.
    fn packed_value(p: usize, f: usize, mask: u64) -> u64 {
        0xa5c3_96e1_5b2d_7f48u64.rotate_left((p * 11 + f * 5) as u32) & mask
    }

    /// For every layout struct and packed integer, Rust writes one element
    /// with a distinct value in every field (structs through the offsets
    /// the Rust compiler gives them), and a kernel reads it through the
    /// generated header and writes its size and fields back as words.
    fn layout(device: &Device, case: &str) {
        let mut input = Vec::new();
        let mut expected: Vec<u32> = Vec::new();
        let mut body = String::from(
            "kernel void layout_check(device const uchar* in [[buffer(0)]],\n\
             \x20                        device uint* out [[buffer(1)]],\n\
             \x20                        uint tid [[thread_position_in_grid]]) {\n\
             \x20   if (tid != 0) { return; }\n",
        );
        let mut word = 0;
        for (si, s) in STRUCTS.iter().enumerate() {
            let base = align8(input.len());
            input.resize(base + s.size, 0);
            body.push_str(&format!(
                "    {{ device const {0}* p = (device const {0}*)(in + {base});\n\
                 \x20     out[{word}] = uint(sizeof({0}));\n",
                s.name
            ));
            expected.push(s.size as u32);
            word += 1;
            for (fi, f) in s.fields.iter().enumerate() {
                let v = struct_value(si, fi, f.scalar);
                input[base + f.offset..base + f.offset + 4].copy_from_slice(&v.to_le_bytes());
                body.push_str(&format!("      out[{word}] = uint(p->{});\n", f.name));
                expected.push(v);
                word += 1;
            }
            body.push_str("    }\n");
        }
        for (pi, p) in PACKED.iter().enumerate() {
            let base = align8(input.len());
            let ty = if p.bits == 64 { "ulong" } else { "uint" };
            let mut value = 0u64;
            body.push_str(&format!(
                "    {{ {ty} w = *(device const {ty}*)(in + {base});\n\
                 \x20     out[{word}] = uint(sizeof(w));\n"
            ));
            expected.push(p.bits / 8);
            word += 1;
            for (fi, f) in p.fields.iter().enumerate() {
                let v = packed_value(pi, fi, f.mask());
                value |= f.put(v);
                let field = format!("{}_{}", p.name, f.name.to_ascii_uppercase());
                body.push_str(&format!(
                    "      out[{word}] = uint((w >> {field}_SHIFT) & {field}_MASK);\n"
                ));
                expected.push(u32::try_from(v).expect("a field of at most 32 bits"));
                word += 1;
            }
            let bytes = value.to_le_bytes();
            input.resize(base, 0);
            input.extend_from_slice(&bytes[..p.bits as usize / 8]);
            body.push_str("    }\n");
        }
        body.push_str("}\n");

        let input = shared_buffer(device, &input);
        let out = shared_buffer(device, &vec![0xffu8; expected.len() * 4]);
        run_kernel(device, case, &body, "layout_check", &[&input, &out], 1, 1);
        // SAFETY: shared storage, and the command buffer has completed.
        let bytes = unsafe { read_shared(&out) };
        let got: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect();
        let mut names = Vec::new();
        for s in STRUCTS {
            names.push(format!("sizeof({})", s.name));
            names.extend(s.fields.iter().map(|f| format!("{}.{}", s.name, f.name)));
        }
        for p in PACKED {
            names.push(format!("sizeof({})", p.name));
            names.extend(p.fields.iter().map(|f| format!("{}.{}", p.name, f.name)));
        }
        for ((name, want), got) in names.iter().zip(&expected).zip(&got) {
            assert_eq!(
                got, want,
                "{name}: the kernel read {got:#x}, Rust wrote {want:#x}"
            );
        }
        assert_eq!(got.len(), expected.len());
        println!(
            "{} words checked over {} structs and {} packed integers; header {} bytes",
            expected.len(),
            STRUCTS.len(),
            PACKED.len(),
            msl::header().len()
        );
    }

    /// One thread runs a loop whose bound is fixed before it starts (the
    /// buffer's first word, written here) and lasts several seconds under
    /// shader validation, past the case's two-second timeout.
    fn fault_timeout(device: &Device, case: &str) {
        const BODY: &str = "kernel void spin(device uint* io [[buffer(0)]],\n\
             \x20                uint tid [[thread_position_in_grid]]) {\n\
             \x20   if (tid != 0) { return; }\n\
             \x20   const uint n = io[0];\n\
             \x20   uint x = io[1];\n\
             \x20   for (uint i = 0; i < n; ++i) { x = x * 1664525u + 1013904223u; }\n\
             \x20   io[1] = x;\n\
             }\n";
        let mut words = [0u8; 8];
        words[..4].copy_from_slice(&SPIN_ITERATIONS.to_le_bytes());
        words[4..].copy_from_slice(&1u32.to_le_bytes());
        let io = shared_buffer(device, &words);
        run_kernel(device, case, BODY, "spin", &[&io], 1, 1);
    }

    /// Iterations of the timeout case's loop.
    const SPIN_ITERATIONS: u32 = 1 << 27;

    /// Every thread of 64 writes its own word of a buffer of 16 words.
    fn fault_out_of_bounds(device: &Device, case: &str) {
        const BODY: &str = "kernel void overrun(device uint* out [[buffer(0)]],\n\
             \x20                   uint tid [[thread_position_in_grid]]) {\n\
             \x20   out[tid] = tid;\n\
             }\n";
        let out = shared_buffer(device, &[0u8; 16 * 4]);
        run_kernel(device, case, BODY, "overrun", &[&out], 1, 64);
    }

    /// A command buffer that ended in an error, fed to the check every
    /// case's command buffer goes through, without a device.
    fn fault_command_buffer(case: &str) {
        report(
            case,
            completion(
                MTLCommandBufferStatus::Error,
                Some("Discarded (victim of GPU error/recovery)"),
            ),
        );
    }
}
