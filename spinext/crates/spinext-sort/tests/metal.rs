// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Metal sorter on this machine's GPU.
//!
//! Every test runs its GPU work in a child process: this test binary run
//! again with `--exact child` and the environment variable
//! `SPINEXT_SORT_GPU_CASE` naming the case. The parent sets
//! `MTL_DEBUG_LAYER=1`, `MTL_SHADER_VALIDATION=1` and the variables that
//! check every device memory access, send shader validation's messages to
//! standard error and stop the child at the first, in the child's
//! environment, kills the child when the case's timeout expires, and fails
//! the test on a timeout, a non-zero exit, a validation message in the
//! child's output, or a missing pass marker. A lock runs the cases one at
//! a time.
//!
//! Without a Metal device (no default device, or not macOS) the cases
//! print a message and pass; with `SPINEXT_REQUIRE_METAL=1` they fail.

use std::env;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const CASE_VAR: &str = "SPINEXT_SORT_GPU_CASE";
const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const PASSED: &str = "SPINEXT-SORT GPU CASE PASSED";
const NO_DEVICE: &str = "SPINEXT-SORT GPU CASE FOUND NO METAL DEVICE";

/// Held while a child runs, so that GPU cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

const SMALL: Duration = Duration::from_secs(60);
const KERNEL: Duration = Duration::from_secs(120);
const SUITE: Duration = Duration::from_secs(600);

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

fn run_in_child(case: &str, timeout: Duration) {
    let _one_at_a_time = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    if !cfg!(target_os = "macos") {
        no_metal(case, "not macOS");
        return;
    }
    let start = Instant::now();
    let mut child = Command::new(env::current_exe().expect("the test binary's path"))
        .args(["--exact", "child", "--nocapture", "--test-threads=1"])
        .env(CASE_VAR, case)
        .env("MTL_DEBUG_LAYER", "1")
        .env("MTL_SHADER_VALIDATION", "1")
        // Shader validation checks every device memory access, logs to the
        // OS log unless told to copy its messages to standard error, where
        // the parent reads them, and stops the child at its first error.
        .env("MTL_SHADER_VALIDATION_GLOBAL_MEMORY", "1")
        .env("MTL_SHADER_VALIDATION_ENABLE_ERROR_REPORTING", "1")
        .env("MTL_SHADER_VALIDATION_REPORT_TO_STDERR", "1")
        .env("MTL_SHADER_VALIDATION_ABORT_ON_FAULT", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child process starts");
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = loop {
        if let Some(status) = child.try_wait().expect("the child's status") {
            break status;
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            let out = stdout.join().unwrap_or_default();
            let err = stderr.join().unwrap_or_default();
            panic!(
                "GPU case {case} timed out after {timeout:?} and was killed\n\
                 --- stdout\n{out}\n--- stderr\n{err}"
            );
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
    assert!(
        status.success(),
        "GPU case {case} failed ({status})\n{output}"
    );
    let validation: Vec<&str> = out
        .lines()
        .chain(err.lines())
        .filter(|line| is_validation_message(line))
        .collect();
    assert!(
        validation.is_empty(),
        "GPU case {case}: validation messages:\n{}\n{output}",
        validation.join("\n")
    );
    if out.contains(NO_DEVICE) {
        no_metal(case, "no default Metal device");
        return;
    }
    assert!(
        out.contains(&format!("{PASSED}: {case}")),
        "GPU case {case} did not report passing\n{output}"
    );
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

#[test]
fn count_one_block() {
    run_in_child("count_one_block", SMALL);
}

#[test]
fn scan_one_block() {
    run_in_child("scan_one_block", SMALL);
}

#[test]
fn scatter_one_block() {
    run_in_child("scatter_one_block", SMALL);
}

#[test]
fn sort_few_keys() {
    run_in_child("sort_few_keys", SMALL);
}

#[test]
fn count_matches_model() {
    run_in_child("count", KERNEL);
}

#[test]
fn scan_matches_model() {
    run_in_child("scan", KERNEL);
}

#[test]
fn scatter_matches_model() {
    run_in_child("scatter", KERNEL);
}

#[test]
fn suite_passes_with_blocks_of_7() {
    run_in_child("suite_block_7", SUITE);
}

#[test]
fn suite_passes_with_blocks_of_1024() {
    run_in_child("suite_block_1024", SUITE);
}

#[cfg(target_os = "macos")]
mod gpu {
    use super::{NO_DEVICE, PASSED};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_metal::{MTLCommandQueue, MTLDevice};
    use spinext_sort::metal::{
        CommandQueue, Device, MTLCreateSystemDefaultDevice, MetalSorter, SuiteSorter,
        commit_and_wait, read_shared, shared_buffer,
    };
    use spinext_sort::model::{self, block_count};
    use spinext_sort::suite::{self, Rng, SkipReason, SorterUnderTest};
    use spinext_sort::{Digit, RADIX, ResultBuffer, SortedBits, sort_reference};

    /// A table word no kernel writes, marking entries that must not
    /// change.
    const UNTOUCHED: u32 = 0xdead_beef;

    /// Keys after the count in source and destination buffers, which must
    /// be neither read nor written.
    const GUARDS: usize = 9;

    /// (block size, count) for the per-kernel cases: one block, whole
    /// blocks, a partial last block, more blocks than one scan chunk, and
    /// a last chunk of one row.
    const CONFIGS: [(usize, usize); 7] = [
        (8, 5),
        (4, 8),
        (7, 50),
        (1, 600),
        (256, 1000),
        (1024, 5000),
        (3, 3 * 2 * 256 + 1),
    ];

    /// Digits of width 8 and narrower top digits.
    fn digits() -> [Digit; 4] {
        [
            SortedBits::new(0).unwrap().digit(0),
            SortedBits::new(1).unwrap().digit(7),
            SortedBits::new(29).unwrap().digit(4),
            SortedBits::new(63).unwrap().digit(0),
        ]
    }

    struct Gpu {
        device: Retained<Device>,
        queue: Retained<CommandQueue>,
    }

    pub fn run(case: &str) {
        let Some(device) = MTLCreateSystemDefaultDevice() else {
            println!("{NO_DEVICE}");
            return;
        };
        let queue = device.newCommandQueue().expect("a command queue");
        let gpu = Gpu { device, queue };
        match case {
            "count_one_block" => kernel_case(&gpu, Kernel::Count, &CONFIGS[..1]),
            "scan_one_block" => kernel_case(&gpu, Kernel::Scan, &CONFIGS[..1]),
            "scatter_one_block" => kernel_case(&gpu, Kernel::Scatter, &CONFIGS[..1]),
            "count" => kernel_case(&gpu, Kernel::Count, &CONFIGS),
            "scan" => kernel_case(&gpu, Kernel::Scan, &CONFIGS),
            "scatter" => kernel_case(&gpu, Kernel::Scatter, &CONFIGS),
            "sort_few_keys" => sort_few_keys(&gpu),
            "suite_block_7" => suite_case(&gpu, 7),
            "suite_block_1024" => suite_case(&gpu, 1024),
            other => panic!("unknown GPU case {other}"),
        }
        println!("{PASSED}: {case}");
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kernel {
        Count,
        Scan,
        Scatter,
    }

    fn random_keys(n: usize, seed: u64) -> Vec<u64> {
        let mut rng = Rng::new(seed);
        (0..n).map(|_| rng.next_u64()).collect()
    }

    /// Runs one kernel on each configuration and digit and compares its
    /// output buffer, whole, with the model's.
    fn kernel_case(gpu: &Gpu, kernel: Kernel, configs: &[(usize, usize)]) {
        for (c, &(block_size, count)) in configs.iter().enumerate() {
            let sorter = MetalSorter::new(&gpu.device, block_size, count).expect("a sorter");
            for (d, digit) in digits().into_iter().enumerate() {
                let seed = 0x6b65_726e_656c ^ ((c as u64) << 8) ^ d as u64;
                autoreleasepool(|_| one_kernel(gpu, &sorter, kernel, count, digit, seed));
            }
        }
    }

    fn one_kernel(
        gpu: &Gpu,
        sorter: &MetalSorter,
        kernel: Kernel,
        count: usize,
        digit: Digit,
        seed: u64,
    ) {
        let block_size = sorter.block_size();
        let what = format!("{kernel:?}, block size {block_size}, count {count}, {digit:?}");
        // The source holds guard keys after the count, which change the
        // counts if read.
        let src = random_keys(count + GUARDS, seed);
        let blocks = block_count(count, block_size);
        let rows = blocks * RADIX;
        // One untouched row after the table's rows must stay untouched.
        let mut table = vec![UNTOUCHED; rows + RADIX];
        let src_buffer = shared_buffer(&gpu.device, &src);
        let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
        let (expected, out_buffer, out_len): (Vec<u64>, _, usize) = match kernel {
            Kernel::Count => {
                let mut expected = table.clone();
                model::count(&src[..count], digit, block_size, &mut expected[..rows]);
                let table_buffer = shared_buffer(&gpu.device, &table);
                sorter.encode_count(&command_buffer, &src_buffer, count, digit, &table_buffer);
                let expected = expected.iter().map(|&w| w as u64).collect();
                (expected, table_buffer, table.len())
            }
            Kernel::Scan => {
                model::count(&src[..count], digit, block_size, &mut table[..rows]);
                let mut expected = table.clone();
                model::scan(&mut expected[..rows], blocks);
                let table_buffer = shared_buffer(&gpu.device, &table);
                sorter.encode_scan(&command_buffer, &table_buffer, blocks);
                let expected = expected.iter().map(|&w| w as u64).collect();
                (expected, table_buffer, table.len())
            }
            Kernel::Scatter => {
                model::count(&src[..count], digit, block_size, &mut table[..rows]);
                model::scan(&mut table[..rows], blocks);
                let dst = random_keys(count + GUARDS, !seed);
                let mut expected = dst.clone();
                model::scatter(
                    &src[..count],
                    &mut expected[..count],
                    digit,
                    block_size,
                    &table,
                );
                let table_buffer = shared_buffer(&gpu.device, &table);
                let dst_buffer = shared_buffer(&gpu.device, &dst);
                sorter.encode_scatter(
                    &command_buffer,
                    &src_buffer,
                    &dst_buffer,
                    count,
                    digit,
                    &table_buffer,
                );
                (expected, dst_buffer, dst.len())
            }
        };
        if let Err(e) = commit_and_wait(&command_buffer) {
            panic!("{what}: {e}");
        }
        let actual: Vec<u64> = if kernel == Kernel::Scatter {
            let mut keys = vec![0u64; out_len];
            // SAFETY: made by `shared_buffer`; its command buffer completed.
            unsafe { read_shared(&out_buffer, &mut keys) };
            keys
        } else {
            let mut words = vec![0u32; out_len];
            // SAFETY: made by `shared_buffer`; its command buffer completed.
            unsafe { read_shared(&out_buffer, &mut words) };
            words.iter().map(|&w| w as u64).collect()
        };
        if let Some(i) = (0..out_len).find(|&i| actual[i] != expected[i]) {
            panic!(
                "{what}: entry {i} is {:#x}, the model's is {:#x}",
                actual[i], expected[i]
            );
        }
    }

    /// Whole sorts of a few keys through the suite's adapter, before the
    /// suite itself.
    fn sort_few_keys(gpu: &Gpu) {
        let mut sorter = SuiteSorter::new(gpu.device.clone(), 8, 64).expect("a sorter");
        for (count, lo) in [(5, 0), (5, 28), (8, 63), (20, 1), (64, 56)] {
            let keys = random_keys(count, 0x0066_6577 ^ ((count as u64) << 8) ^ lo as u64);
            let mut a = keys.clone();
            a.extend(random_keys(GUARDS, 1));
            let mut b = random_keys(count + GUARDS, 2);
            let (a_before, b_before) = (a.clone(), b.clone());
            let mut expected = keys;
            sort_reference(&mut expected, lo);
            let result = sorter.sort(&mut a, &mut b, count, lo).expect("a sort");
            let bits = SortedBits::new(lo).unwrap();
            assert_eq!(result, bits.result_buffer(), "count {count}, lo {lo}");
            let out = match result {
                ResultBuffer::A => &a,
                ResultBuffer::B => &b,
            };
            assert_eq!(&out[..count], &expected[..], "count {count}, lo {lo}");
            assert_eq!(&a[count..], &a_before[count..], "count {count}, lo {lo}");
            assert_eq!(&b[count..], &b_before[count..], "count {count}, lo {lo}");
        }
    }

    /// The suite on the Metal sorter: every direct check passes, and the
    /// only skips are the indirect cases and sizes above the maximum.
    fn suite_case(gpu: &Gpu, block_size: usize) {
        let mut sorter =
            SuiteSorter::new(gpu.device.clone(), block_size, suite::LARGE_SIZE).expect("a sorter");
        let report = suite::run(&mut sorter);
        println!("block size {block_size}: {report}");
        assert!(report.passed(), "block size {block_size}:\n{report}");
        assert!(
            report
                .skipped
                .get(&SkipReason::NoIndirectForm)
                .is_some_and(|&n| n > 0),
            "{report}"
        );
        for reason in report.skipped.keys() {
            assert!(
                matches!(
                    reason,
                    SkipReason::NoIndirectForm | SkipReason::AboveMaximum { .. }
                ),
                "unexpected skip {reason}\n{report}"
            );
        }
        assert!(report.cases_run > 400, "{report}");
        assert!(!sorter.has_indirect());
    }
}
