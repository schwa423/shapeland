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
//! pass marker. A lock runs the cases one at a time.
//!
//! A case runs only when `SPINEXT_REQUIRE_METAL=1` is set (decision
//! D-21). With it unset, each case prints one skip line naming the
//! variable and passes, without starting a child or touching Metal. With
//! it set, a case fails if there is no Metal device (no default device,
//! or not macOS).
//!
//! The harness tests itself: three cases run a deliberately faulty kernel,
//! and their tests pass only if the harness reports that fault with the
//! case named. One of them runs under API validation only (see
//! `harness_reports_a_command_buffer_error`).

use std::env;
use std::fmt;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const CASE_VAR: &str = "SPINEXT_METAL_GPU_CASE";
const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const PASSED: &str = "SPINEXT-METAL GPU CASE PASSED";
const NO_DEVICE: &str = "SPINEXT-METAL GPU CASE FOUND NO METAL DEVICE";
/// The child prints this, the case and the error's text when a command
/// buffer does not complete.
const COMMAND_BUFFER_ERROR: &str = "SPINEXT-METAL GPU CASE COMMAND BUFFER ERROR";

/// Held while a child runs, so that GPU cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

const SMALL: Duration = Duration::from_secs(60);
/// The timeout of the case whose kernel outlasts it.
const SHORT: Duration = Duration::from_secs(2);

fn require_metal() -> bool {
    env::var(REQUIRE_VAR).is_ok_and(|v| v == "1")
}

fn no_metal(case: &str, why: &str) {
    assert!(
        !require_metal(),
        "GPU case {case}: {why}, and {REQUIRE_VAR}=1"
    );
    eprintln!("GPU case {case} skipped: {why}");
}

/// A line of output from Metal's API or shader validation, such as
/// "failed assertion" from the API layer or "Invalid device store ...,
/// executing kernel function" from shader validation. The layers' own
/// notices that they are on are not.
fn is_validation_message(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    (lower.contains("validation") && !lower.contains("validation enabled"))
        || lower.contains("failed assertion")
        || lower.contains("invalid device")
        || lower.contains("executing kernel function")
        || lower.contains("trap hit in kernel function")
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut pipe) = pipe {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            text = String::from_utf8_lossy(&bytes).into_owned();
        }
        text
    })
}

/// One thing wrong with a case's run.
#[derive(Debug)]
enum Fault {
    /// The child outlasted the timeout and was killed.
    Timeout(Duration),
    /// The child exited unsuccessfully.
    Exit(ExitStatus),
    /// Validation's messages in the child's output.
    Validation(Vec<String>),
    /// A command buffer the child committed did not complete.
    CommandBuffer(Vec<String>),
    /// The child did not print the case's pass marker.
    NoPassMarker,
}

impl Fault {
    fn kind(&self) -> &'static str {
        match self {
            Fault::Timeout(_) => "timeout",
            Fault::Exit(_) => "exit",
            Fault::Validation(_) => "validation",
            Fault::CommandBuffer(_) => "command buffer",
            Fault::NoPassMarker => "no pass marker",
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Timeout(t) => write!(f, "timed out after {t:?} and was killed"),
            Fault::Exit(status) => write!(f, "failed ({status})"),
            Fault::Validation(lines) => write!(f, "validation messages:\n{}", lines.join("\n")),
            Fault::CommandBuffer(lines) => {
                write!(f, "command buffer error:\n{}", lines.join("\n"))
            }
            Fault::NoPassMarker => write!(f, "did not report passing"),
        }
    }
}

/// A case that did not pass: every fault found, and the child's output.
#[derive(Debug)]
struct Failure {
    case: String,
    faults: Vec<Fault>,
    output: String,
}

impl Failure {
    fn has(&self, kind: &str) -> bool {
        self.faults.iter().any(|f| f.kind() == kind)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for fault in &self.faults {
            writeln!(f, "GPU case {}: {fault}", self.case)?;
        }
        write!(f, "{}", self.output)
    }
}

/// Which of Metal's validation layers a case's child runs under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Validation {
    /// API and shader validation, stopping at the first shader fault: every
    /// correctness case.
    Full,
    /// API validation only, as design/006 runs its repeated runs (Q9). A
    /// fault inside a kernel then reaches the command buffer's status
    /// rather than stopping the child.
    ApiOnly,
}

/// How a case that did not fail ended.
#[derive(Debug, PartialEq, Eq)]
enum Ran {
    Passed,
    Skipped,
}

/// Runs `case` in a child under validation and returns every fault found.
fn run_case(case: &str, timeout: Duration, validation: Validation) -> Result<Ran, Failure> {
    if !require_metal() {
        eprintln!("GPU case {case} skipped: set {REQUIRE_VAR}=1 to run it");
        return Ok(Ran::Skipped);
    }
    let _one_at_a_time = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    if !cfg!(target_os = "macos") {
        no_metal(case, "not macOS");
        return Ok(Ran::Skipped);
    }
    let start = Instant::now();
    let mut command = Command::new(env::current_exe().expect("the test binary's path"));
    command
        .args(["--exact", "child", "--nocapture", "--test-threads=1"])
        .env(CASE_VAR, case)
        .env("MTL_DEBUG_LAYER", "1");
    // Shader validation checks every device memory access, logs to the OS
    // log unless told to copy its messages to standard error, where the
    // parent reads them, and stops the child at its first error.
    let shader = [
        "MTL_SHADER_VALIDATION",
        "MTL_SHADER_VALIDATION_GLOBAL_MEMORY",
        "MTL_SHADER_VALIDATION_ENABLE_ERROR_REPORTING",
        "MTL_SHADER_VALIDATION_REPORT_TO_STDERR",
        "MTL_SHADER_VALIDATION_ABORT_ON_FAULT",
    ];
    for name in shader {
        match validation {
            Validation::Full => command.env(name, "1"),
            Validation::ApiOnly => command.env_remove(name),
        };
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child process starts");
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let mut faults = Vec::new();
    let status = loop {
        if let Some(status) = child.try_wait().expect("the child's status") {
            break Some(status);
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            faults.push(Fault::Timeout(timeout));
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let out = stdout.join().unwrap_or_default();
    let err = stderr.join().unwrap_or_default();
    let output = format!("--- stdout\n{out}\n--- stderr\n{err}");
    eprintln!(
        "GPU case {case}: {:.1?} in the child\n{out}",
        start.elapsed()
    );
    if let Some(status) = status
        && !status.success()
    {
        faults.push(Fault::Exit(status));
    }
    let lines = || out.lines().chain(err.lines());
    let validation: Vec<String> = lines()
        .filter(|line| is_validation_message(line))
        .map(str::to_owned)
        .collect();
    if !validation.is_empty() {
        faults.push(Fault::Validation(validation));
    }
    let command_buffer: Vec<String> = lines()
        .filter(|line| line.contains(COMMAND_BUFFER_ERROR))
        .map(str::to_owned)
        .collect();
    if !command_buffer.is_empty() {
        faults.push(Fault::CommandBuffer(command_buffer));
    }
    if faults.is_empty() && out.contains(NO_DEVICE) {
        no_metal(case, "no default Metal device");
        return Ok(Ran::Skipped);
    }
    if !out.contains(&format!("{PASSED}: {case}")) {
        faults.push(Fault::NoPassMarker);
    }
    if faults.is_empty() {
        Ok(Ran::Passed)
    } else {
        Err(Failure {
            case: case.to_owned(),
            faults,
            output,
        })
    }
}

/// Runs `case` and fails the test if it does not pass.
fn run_in_child(case: &str, timeout: Duration) {
    if let Err(failure) = run_case(case, timeout, Validation::Full) {
        panic!("{failure}");
    }
}

/// Runs the faulty `case` and fails the test unless the harness reports a
/// fault of `kind` with the case named.
fn expect_fault(case: &str, timeout: Duration, validation: Validation, kind: &str) {
    match run_case(case, timeout, validation) {
        Ok(Ran::Skipped) => {}
        Ok(Ran::Passed) => panic!("GPU case {case} passed; the harness missed its {kind} fault"),
        Err(failure) => {
            let text = failure.to_string();
            eprintln!("GPU case {case} failed, as it must:\n{text}");
            assert!(
                failure.has(kind),
                "GPU case {case}: no {kind} fault reported\n{text}"
            );
            assert!(
                text.contains(&format!("GPU case {case}: ")),
                "GPU case {case}: the report does not name the case\n{text}"
            );
        }
    }
}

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
/// the case. The case runs under API validation only: under shader
/// validation every fault a kernel can cause (an out-of-bounds or wild
/// access, a trap, a call-stack overflow) stops the child before the
/// command buffer's status is read, so the status is the check that
/// catches faults only where shader validation is off, as in design/006's
/// repeated runs.
///
/// Mutation checked: with `commit_and_wait` ignoring the command buffer's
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
    use super::{COMMAND_BUFFER_ERROR, NO_DEVICE, PASSED};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_foundation::{NSArray, NSString};
    use objc2_metal::{
        MTLCommandQueue, MTLComputePipelineDescriptor, MTLDevice, MTLLibrary, MTLLinkedFunctions,
        MTLPipelineOption,
    };
    use spinext_core::layout::{PACKED, STRUCTS, Scalar};
    use spinext_metal::metal::{
        Buffer, CommandBuffer, Device, MTLCreateSystemDefaultDevice, commit_and_wait, compile,
        dispatch, pipeline, read_shared, shared_buffer,
    };
    use spinext_metal::msl;

    pub fn run(case: &str) {
        let Some(device) = MTLCreateSystemDefaultDevice() else {
            println!("{NO_DEVICE}");
            return;
        };
        autoreleasepool(|_| match case {
            "layout" => layout(&device, case),
            "fault_timeout" => fault_timeout(&device, case),
            "fault_out_of_bounds" => fault_out_of_bounds(&device, case),
            "fault_command_buffer" => fault_command_buffer(&device, case),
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

    /// A command buffer that ends in an error: a visible function recurses
    /// 64 deep, bounded before it starts, in a pipeline whose call stack
    /// holds 2 frames. On the M1 Max the command buffer ends with
    /// "Discarded (victim of GPU error/recovery)": the GPU recovers from
    /// the overflow, so this case runs only under the GPU lock, as every
    /// case does.
    fn fault_command_buffer(device: &Device, case: &str) {
        const BODY: &str = "[[visible]] uint deep(uint n) {\n\
             \x20   return n == 0u ? 1u : (deep(n - 1u) * 2654435761u) ^ n;\n\
             }\n\
             kernel void recurse(device uint* io [[buffer(0)]],\n\
             \x20                   uint tid [[thread_position_in_grid]]) {\n\
             \x20   if (tid != 0) { return; }\n\
             \x20   io[1] = deep(min(io[0], 64u));\n\
             }\n";
        let library = compile(device, BODY).expect("compiling recurse");
        let function = |name: &str| {
            library
                .newFunctionWithName(&NSString::from_str(name))
                .expect("a function")
        };
        let linked = MTLLinkedFunctions::new();
        linked.setFunctions(Some(&NSArray::from_retained_slice(&[function("deep")])));
        let descriptor = MTLComputePipelineDescriptor::new();
        descriptor.setComputeFunction(Some(&function("recurse")));
        descriptor.setLinkedFunctions(Some(&linked));
        descriptor.setMaxCallStackDepth(2);
        let pipeline = device
            .newComputePipelineStateWithDescriptor_options_reflection_error(
                &descriptor,
                MTLPipelineOption::None,
                None,
            )
            .expect("the recurse pipeline");
        let mut words = [0u8; 8];
        words[..4].copy_from_slice(&64u32.to_le_bytes());
        let io = shared_buffer(device, &words);
        let queue = device.newCommandQueue().expect("a command queue");
        let command_buffer = queue.commandBuffer().expect("a command buffer");
        dispatch(&command_buffer, &pipeline, &[&io], 1, 1);
        report(case, commit_and_wait(&command_buffer));
    }
}
