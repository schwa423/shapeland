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
fn setup_one_count() {
    run_in_child("setup_one_count", SMALL);
}

#[test]
fn setup_matches_cpu() {
    run_in_child("setup", KERNEL);
}

#[test]
fn sort_indirect_few_keys() {
    run_in_child("sort_indirect_few_keys", SMALL);
}

#[test]
fn sort_indirect_leaves_count_buffer_unchanged() {
    run_in_child("count_buffer_unchanged", SMALL);
}

#[test]
fn sort_indirect_reads_count_written_by_earlier_dispatch() {
    run_in_child("count_from_earlier_dispatch", SMALL);
}

#[test]
fn sort_indirect_over_several_threadgroups_with_a_partial_last() {
    run_in_child("indirect_partial_group", KERNEL);
}

#[test]
fn bound_kernels_match_cpu() {
    run_in_child("bounds", KERNEL);
}

#[test]
fn suite_passes_with_blocks_of_7() {
    run_in_child("suite_block_7", SUITE);
}

#[test]
fn suite_passes_with_blocks_of_1024() {
    run_in_child("suite_block_1024", SUITE);
}

#[test]
fn ranked_scatter_one_block() {
    run_in_child("ranked_scatter_one_block", SMALL);
}

#[test]
fn ranked_scatter_matches_model() {
    run_in_child("ranked_scatter", KERNEL);
}

#[test]
fn ranked_scatter_matches_model_on_adversarial_blocks() {
    run_in_child("ranked_adversarial", KERNEL);
}

#[test]
fn ranked_sort_few_keys() {
    run_in_child("ranked_sort_few_keys", SMALL);
}

#[test]
fn ranked_sort_indirect_few_keys() {
    run_in_child("ranked_sort_indirect_few_keys", SMALL);
}

#[test]
fn ranked_sort_indirect_over_several_threadgroups() {
    run_in_child("ranked_indirect_partial_group", KERNEL);
}

#[test]
fn ranked_suite_passes_with_blocks_of_7() {
    run_in_child("ranked_suite_block_7", SUITE);
}

#[test]
fn ranked_suite_passes_with_blocks_of_256() {
    run_in_child("ranked_suite_block_256", SUITE);
}

#[test]
fn ranked_suite_passes_with_blocks_of_1024() {
    run_in_child("ranked_suite_block_1024", SUITE);
}

#[test]
fn sampled_sort_matches_reference() {
    run_in_child("sampled_sort", KERNEL);
}

#[cfg(target_os = "macos")]
mod gpu {
    use super::{NO_DEVICE, PASSED};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_foundation::NSString;
    use objc2_metal::{
        MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLComputeCommandEncoder, MTLDevice,
        MTLLibrary, MTLSize,
    };
    use spinext_sort::metal::bounds::{self, Bounds, Pattern};
    use spinext_sort::metal::timestamps::{self, StageSamples};
    use spinext_sort::metal::{
        Buffer, CONTROL_BLOCK_GROUPS, CONTROL_BLOCK_THREADGROUPS, CONTROL_CHUNK_GROUPS,
        CONTROL_WORDS, CommandQueue, Device, MTLCreateSystemDefaultDevice, MetalSorter, Ranking,
        SCAN_CHUNK, SuiteSorter, commit_and_wait, read_shared, shared_buffer,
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
            "count_one_block" => kernel_case(&gpu, Kernel::Count, &CONFIGS[..1], ONE),
            "scan_one_block" => kernel_case(&gpu, Kernel::Scan, &CONFIGS[..1], ONE),
            "scatter_one_block" => kernel_case(&gpu, Kernel::Scatter, &CONFIGS[..1], ONE),
            "count" => kernel_case(&gpu, Kernel::Count, &CONFIGS, ONE),
            "scan" => kernel_case(&gpu, Kernel::Scan, &CONFIGS, ONE),
            "scatter" => kernel_case(&gpu, Kernel::Scatter, &CONFIGS, ONE),
            "sort_few_keys" => sort_few_keys(&gpu, ONE),
            "ranked_scatter_one_block" => kernel_case(&gpu, Kernel::Scatter, &CONFIGS[..1], GROUP),
            "ranked_scatter" => kernel_case(&gpu, Kernel::Scatter, &CONFIGS, GROUP),
            "ranked_adversarial" => ranked_adversarial(&gpu),
            "ranked_sort_few_keys" => sort_few_keys(&gpu, GROUP),
            "ranked_sort_indirect_few_keys" => sort_indirect_few_keys(&gpu, GROUP),
            "ranked_indirect_partial_group" => indirect_partial_group(&gpu, GROUP),
            "ranked_suite_block_7" => suite_case(&gpu, 7, GROUP),
            "ranked_suite_block_256" => suite_case(&gpu, 256, GROUP),
            "ranked_suite_block_1024" => suite_case(&gpu, 1024, GROUP),
            "sampled_sort" => sampled_sort(&gpu),
            "setup_one_count" => setup_case(&gpu, &[(8, 64)], &[5]),
            "setup" => {
                for (block_size, maximum) in [(7, 7 * 600 + 3), (1024, suite::LARGE_SIZE)] {
                    let reads = [
                        0,
                        1,
                        block_size - 1,
                        block_size,
                        block_size + 1,
                        maximum,
                        maximum + 1,
                        u32::MAX as usize,
                    ]
                    .map(|n| u32::try_from(n).unwrap());
                    setup_case(&gpu, &[(block_size, maximum)], &reads);
                }
            }
            "sort_indirect_few_keys" => sort_indirect_few_keys(&gpu, ONE),
            "count_buffer_unchanged" => count_buffer_unchanged(&gpu),
            "count_from_earlier_dispatch" => count_from_earlier_dispatch(&gpu),
            "indirect_partial_group" => indirect_partial_group(&gpu, ONE),
            "bounds" => bounds_case(&gpu),
            "suite_block_7" => suite_case(&gpu, 7, ONE),
            "suite_block_1024" => suite_case(&gpu, 1024, ONE),
            other => panic!("unknown GPU case {other}"),
        }
        println!("{PASSED}: {case}");
    }

    /// The first version's scatter.
    const ONE: Ranking = Ranking::OneThread;
    /// The ranking scatter.
    const GROUP: Ranking = Ranking::Threadgroup;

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
    /// output buffer, whole, with the model's. `ranking` selects the
    /// scatter.
    fn kernel_case(gpu: &Gpu, kernel: Kernel, configs: &[(usize, usize)], ranking: Ranking) {
        for (c, &(block_size, count)) in configs.iter().enumerate() {
            let sorter = MetalSorter::with_ranking(&gpu.device, block_size, count, ranking)
                .expect("a sorter");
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
        let what = format!(
            "{kernel:?} {:?}, block size {block_size}, count {count}, {digit:?}",
            sorter.ranking()
        );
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
                let scatter = match sorter.ranking() {
                    Ranking::OneThread => model::scatter,
                    Ranking::Threadgroup => model::ranked_scatter,
                };
                scatter(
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
    fn sort_few_keys(gpu: &Gpu, ranking: Ranking) {
        let mut sorter =
            SuiteSorter::with_ranking(gpu.device.clone(), 8, 64, ranking).expect("a sorter");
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

    /// The suite on the Metal sorter: every check passes, indirect ones
    /// included, and the only skips are sizes above the maximum.
    fn suite_case(gpu: &Gpu, block_size: usize, ranking: Ranking) {
        let mut sorter =
            SuiteSorter::with_ranking(gpu.device.clone(), block_size, suite::LARGE_SIZE, ranking)
                .expect("a sorter");
        assert!(sorter.has_indirect());
        let report = suite::run(&mut sorter);
        println!("block size {block_size}: {report}");
        assert!(report.passed(), "block size {block_size}:\n{report}");
        for reason in report.skipped.keys() {
            assert!(
                matches!(reason, SkipReason::AboveMaximum { .. }),
                "unexpected skip {reason}\n{report}"
            );
        }
        assert!(report.cases_run > 400, "{report}");
    }

    /// A count buffer of eight words, each different, with `read` at word
    /// `COUNT_WORD`, so that reading the wrong word shows.
    const COUNT_WORD: usize = 5;

    fn count_words(read: u32) -> Vec<u32> {
        (0..8u32)
            .map(|w| {
                if w as usize == COUNT_WORD {
                    read
                } else {
                    read.wrapping_add(7 * w + 3)
                }
            })
            .collect()
    }

    fn as_bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn read_words(buffer: &Buffer, n: usize) -> Vec<u32> {
        let mut words = vec![0u32; n];
        // SAFETY: every caller passes a buffer made by `shared_buffer`
        // whose command buffers have completed.
        unsafe { read_shared(buffer, &mut words) };
        words
    }

    /// What the setup kernel writes, computed on the CPU from the
    /// description in design/004 and `MetalSorter::encode_setup`.
    fn expected_control(read: u32, max_count: usize, block_size: usize, width: usize) -> Vec<u32> {
        let n = (read as usize).min(max_count);
        let blocks = n.div_ceil(block_size);
        let chunks = blocks.div_ceil(SCAN_CHUNK);
        let mut words = vec![0u32; CONTROL_WORDS];
        words[0] = n as u32;
        words[1] = block_size as u32;
        words[2] = blocks as u32;
        words[3] = chunks as u32;
        for (first, threads) in [
            (CONTROL_BLOCK_GROUPS, blocks),
            (CONTROL_CHUNK_GROUPS, chunks * RADIX),
        ] {
            words[first] = threads.div_ceil(width).max(1) as u32;
            words[first + 1] = 1;
            words[first + 2] = 1;
        }
        words[CONTROL_BLOCK_THREADGROUPS] = blocks.max(1) as u32;
        words[CONTROL_BLOCK_THREADGROUPS + 1] = 1;
        words[CONTROL_BLOCK_THREADGROUPS + 2] = 1;
        words
    }

    /// Runs the setup kernel alone for each (block size, maximum) and
    /// count read, with the count at a nonzero offset, and compares the
    /// control words, and the untouched words after them, with the CPU's.
    fn setup_case(gpu: &Gpu, configs: &[(usize, usize)], reads: &[u32]) {
        for &(block_size, maximum) in configs {
            let sorter = MetalSorter::new(&gpu.device, block_size, maximum).expect("a sorter");
            for &read in reads {
                autoreleasepool(|_| {
                    let what = format!("block size {block_size}, maximum {maximum}, read {read}");
                    let source = count_words(read);
                    let count_buffer = shared_buffer(&gpu.device, &source);
                    let control = vec![UNTOUCHED; CONTROL_WORDS + 4];
                    let control_buffer = shared_buffer(&gpu.device, &control);
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    sorter.encode_setup(
                        &command_buffer,
                        &count_buffer,
                        COUNT_WORD * 4,
                        maximum,
                        &control_buffer,
                    );
                    if let Err(e) = commit_and_wait(&command_buffer) {
                        panic!("{what}: {e}");
                    }
                    let mut expected =
                        expected_control(read, maximum, block_size, sorter.group_width());
                    expected.extend([UNTOUCHED; 4]);
                    assert_eq!(
                        read_words(&control_buffer, control.len()),
                        expected,
                        "{what}"
                    );
                    assert_eq!(read_words(&count_buffer, source.len()), source, "{what}");
                });
            }
        }
    }

    /// Key buffers for an indirect sort of up to `max_count` keys, with
    /// guards after them, and the expected result for `read`.
    struct IndirectKeys {
        a: Vec<u64>,
        b: Vec<u64>,
        expected: Vec<u64>,
        count: usize,
    }

    fn indirect_keys(max_count: usize, read: u32, lo: u32, seed: u64) -> IndirectKeys {
        let a = random_keys(max_count + GUARDS, seed);
        let b = random_keys(max_count + GUARDS, !seed);
        let count = (read as usize).min(max_count);
        let mut expected = a[..count].to_vec();
        sort_reference(&mut expected, lo);
        IndirectKeys {
            a,
            b,
            expected,
            count,
        }
    }

    /// Checks the result of an indirect sort: the sorted keys in the
    /// result buffer, and everything from the clamped count on in both
    /// buffers unchanged.
    fn check_indirect_result(
        what: &str,
        keys: &IndirectKeys,
        lo: u32,
        result: ResultBuffer,
        a_buffer: &Buffer,
        b_buffer: &Buffer,
    ) {
        let read_keys = |buffer: &Buffer| {
            let mut out = vec![0u64; keys.a.len()];
            // SAFETY: made by `shared_buffer`; its command buffer completed.
            unsafe { read_shared(buffer, &mut out) };
            out
        };
        let (a, b) = (read_keys(a_buffer), read_keys(b_buffer));
        assert_eq!(
            result,
            SortedBits::new(lo).unwrap().result_buffer(),
            "{what}"
        );
        let out = match result {
            ResultBuffer::A => &a,
            ResultBuffer::B => &b,
        };
        let count = keys.count;
        assert_eq!(&out[..count], &keys.expected[..], "{what}");
        assert_eq!(&a[count..], &keys.a[count..], "{what}: A after the count");
        assert_eq!(&b[count..], &keys.b[count..], "{what}: B after the count");
        if count == 0 {
            assert_eq!(a, keys.a, "{what}: A");
            assert_eq!(b, keys.b, "{what}: B");
        }
    }

    /// Indirect sorts of a few keys on one sorter, the count read at a
    /// nonzero offset: zero, a few, the caller's maximum and above it.
    fn sort_indirect_few_keys(gpu: &Gpu, ranking: Ranking) {
        let sorter = MetalSorter::with_ranking(&gpu.device, 8, 64, ranking).expect("a sorter");
        for (max_count, read, lo) in [
            (5, 5, 0),
            (64, 0, 0),
            (64, 20, 28),
            (64, 64, 63),
            (40, 41, 1),
            (64, u32::MAX, 56),
            (17, 9, 8),
        ] {
            autoreleasepool(|_| {
                let what = format!("maximum {max_count}, read {read}, lo {lo}");
                let seed = 0x696e_6469 ^ ((read as u64) << 16) ^ lo as u64;
                let keys = indirect_keys(max_count, read, lo, seed);
                let a_buffer = shared_buffer(&gpu.device, &keys.a);
                let b_buffer = shared_buffer(&gpu.device, &keys.b);
                let count_buffer = shared_buffer(&gpu.device, &count_words(read));
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                let result = sorter
                    .sort_indirect(
                        &command_buffer,
                        &a_buffer,
                        &b_buffer,
                        &count_buffer,
                        COUNT_WORD * 4,
                        max_count,
                        lo,
                    )
                    .expect("a sort");
                if let Err(e) = commit_and_wait(&command_buffer) {
                    panic!("{what}: {e}");
                }
                check_indirect_result(&what, &keys, lo, result, &a_buffer, &b_buffer);
            });
        }
    }

    /// Indirect sorts, with the count zero, ordinary and above the
    /// maximum, leave every byte of the count buffer as it was.
    fn count_buffer_unchanged(gpu: &Gpu) {
        let max_count = 300;
        let sorter = MetalSorter::new(&gpu.device, 16, max_count).expect("a sorter");
        for read in [0, 1, 150, 300, 301, u32::MAX] {
            autoreleasepool(|_| {
                let bytes = as_bytes(&count_words(read));
                let count_buffer = shared_buffer(&gpu.device, &bytes);
                let keys = indirect_keys(max_count, read, 28, read as u64);
                let a_buffer = shared_buffer(&gpu.device, &keys.a);
                let b_buffer = shared_buffer(&gpu.device, &keys.b);
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                sorter
                    .sort_indirect(
                        &command_buffer,
                        &a_buffer,
                        &b_buffer,
                        &count_buffer,
                        COUNT_WORD * 4,
                        max_count,
                        28,
                    )
                    .expect("a sort");
                if let Err(e) = commit_and_wait(&command_buffer) {
                    panic!("read {read}: {e}");
                }
                let mut after = vec![0u8; bytes.len()];
                // SAFETY: made by `shared_buffer`; its command buffer
                // completed.
                unsafe { read_shared(&count_buffer, &mut after) };
                assert_eq!(after, bytes, "read {read}: the count buffer changed");
            });
        }
    }

    /// The test's own kernel, which stores a count where the sort reads it.
    const STORE_SOURCE: &str = "
        #include <metal_stdlib>
        using namespace metal;
        kernel void store_count(device uint *words [[buffer(0)]],
                                uint id [[thread_position_in_grid]]) {
            if (id == 0) {
                words[5] = 37u;
            }
        }
    ";

    /// The count the test's kernel stores.
    const STORED: u32 = 37;

    /// The count buffer holds one count when the sort is encoded; a
    /// dispatch of the test's own, earlier in the same command buffer,
    /// stores another; the sort must sort the stored number of keys.
    fn count_from_earlier_dispatch(gpu: &Gpu) {
        let max_count = 100;
        let sorter = MetalSorter::new(&gpu.device, 8, max_count).expect("a sorter");
        let library = gpu
            .device
            .newLibraryWithSource_options_error(&NSString::from_str(STORE_SOURCE), None)
            .expect("the test kernel compiles");
        let function = library
            .newFunctionWithName(&NSString::from_str("store_count"))
            .expect("the test kernel");
        let pipeline = gpu
            .device
            .newComputePipelineStateWithFunction_error(&function)
            .expect("the test kernel's pipeline");
        for initial in [0, 80, u32::MAX] {
            autoreleasepool(|_| {
                let what = format!("count {initial} at encoding, {STORED} stored");
                let count_buffer = shared_buffer(&gpu.device, &count_words(initial));
                let keys = indirect_keys(max_count, STORED, 0, 0x7374 ^ initial as u64);
                let a_buffer = shared_buffer(&gpu.device, &keys.a);
                let b_buffer = shared_buffer(&gpu.device, &keys.b);
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                let encoder = command_buffer
                    .computeCommandEncoder()
                    .expect("a compute encoder");
                encoder.setComputePipelineState(&pipeline);
                // SAFETY: the command buffer retains the buffer until it
                // completes; offset 0, index 0, and the kernel writes word
                // 5 of its eight.
                unsafe { encoder.setBuffer_offset_atIndex(Some(&count_buffer), 0, 0) };
                let one = MTLSize {
                    width: 1,
                    height: 1,
                    depth: 1,
                };
                encoder.dispatchThreadgroups_threadsPerThreadgroup(one, one);
                encoder.endEncoding();
                let result = sorter
                    .sort_indirect(
                        &command_buffer,
                        &a_buffer,
                        &b_buffer,
                        &count_buffer,
                        COUNT_WORD * 4,
                        max_count,
                        0,
                    )
                    .expect("a sort");
                if let Err(e) = commit_and_wait(&command_buffer) {
                    panic!("{what}: {e}");
                }
                check_indirect_result(&what, &keys, 0, result, &a_buffer, &b_buffer);
                assert_eq!(read_words(&count_buffer, 8)[COUNT_WORD], STORED, "{what}");
            });
        }
    }

    /// Indirect sorts whose blocks span more than one threadgroup of the
    /// count and scatter dispatches, with a partial last threadgroup:
    /// every block must be counted and scattered, so a setup kernel that
    /// rounds a threadgroup count down fails here.
    /// With the ranking scatter, one threadgroup runs per block, so the
    /// same counts check that every block's threadgroup runs.
    fn indirect_partial_group(gpu: &Gpu, ranking: Ranking) {
        let block_size = 4;
        let probe = MetalSorter::new(&gpu.device, block_size, 1).expect("a sorter");
        let width = probe.group_width();
        // Two whole threadgroups of blocks and part of a third, with a
        // partial last block.
        let blocks = 2 * width + width / 3 + 1;
        let max_count = blocks * block_size;
        let sorter = MetalSorter::with_ranking(&gpu.device, block_size, max_count, ranking)
            .expect("a sorter");
        for (read, lo) in [
            (max_count - 1, 0),
            (max_count - block_size + 1, 28),
            ((width + 5) * block_size - 2, 8),
        ] {
            let read = u32::try_from(read).unwrap();
            let count_blocks = (read as usize).div_ceil(block_size);
            assert!(
                count_blocks > width && !count_blocks.is_multiple_of(width),
                "{count_blocks} blocks with groups of {width}"
            );
            autoreleasepool(|_| {
                let what = format!(
                    "{count_blocks} blocks of {block_size} keys, groups of {width}, read {read}, lo {lo}"
                );
                let seed = 0x7061_7274 ^ ((read as u64) << 8) ^ lo as u64;
                let keys = indirect_keys(max_count, read, lo, seed);
                let a_buffer = shared_buffer(&gpu.device, &keys.a);
                let b_buffer = shared_buffer(&gpu.device, &keys.b);
                let count_buffer = shared_buffer(&gpu.device, &count_words(read));
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                let result = sorter
                    .sort_indirect(
                        &command_buffer,
                        &a_buffer,
                        &b_buffer,
                        &count_buffer,
                        COUNT_WORD * 4,
                        max_count,
                        lo,
                    )
                    .expect("a sort");
                if let Err(e) = commit_and_wait(&command_buffer) {
                    panic!("{what}: {e}");
                }
                check_indirect_result(&what, &keys, lo, result, &a_buffer, &b_buffer);
            });
        }
    }

    /// Each bound kernel against the CPU's expectation, whole output
    /// buffer, guard keys after the count included, at counts of one
    /// key, part of a threadgroup, several threadgroups with partial
    /// blocks, partial streams and a whole number of everything.
    fn bounds_case(gpu: &Gpu) {
        let bounds = Bounds::new(&gpu.device).expect("the bound kernels");
        for (c, count) in [1usize, 3, 255, 1000, 4097, 70_001, 1 << 16]
            .into_iter()
            .enumerate()
        {
            let src = random_keys(count + GUARDS, 0x626f_756e ^ c as u64);
            let src_buffer = shared_buffer(&gpu.device, &src);
            autoreleasepool(|_| {
                let out_len = bounds.read_out_len(count) + GUARDS;
                let out = random_keys(out_len, !(c as u64));
                let out_buffer = shared_buffer(&gpu.device, &out);
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                bounds.encode_read(&command_buffer, &src_buffer, count, &out_buffer);
                if let Err(e) = commit_and_wait(&command_buffer) {
                    panic!("read, count {count}: {e}");
                }
                let mut expected = bounds::read_expected(&src[..count], bounds.simd_width());
                expected.extend_from_slice(&out[expected.len()..]);
                let mut actual = vec![0u64; out_len];
                // SAFETY: made by `shared_buffer`; its command buffer completed.
                unsafe { read_shared(&out_buffer, &mut actual) };
                assert_eq!(actual, expected, "read, count {count}");
            });
            let mut kinds: Vec<(String, Option<(usize, Pattern)>)> =
                vec![("copy".to_owned(), None)];
            for block_size in [1, 7, 256, 1024] {
                kinds.push((
                    format!("copy_blocked {block_size}"),
                    Some((block_size, Pattern::Identity)),
                ));
            }
            for block_size in [1, 256, 1024] {
                for pattern in Pattern::ALL {
                    kinds.push((
                        format!("scatter {} {block_size}", pattern.name()),
                        Some((block_size, pattern)),
                    ));
                }
            }
            for (k, (name, kind)) in kinds.into_iter().enumerate() {
                autoreleasepool(|_| {
                    let dst =
                        random_keys(count + GUARDS, 0x0064_7374 ^ ((c as u64) << 8) ^ k as u64);
                    let dst_buffer = shared_buffer(&gpu.device, &dst);
                    let mut expected = dst.clone();
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    match kind {
                        None => {
                            expected[..count].copy_from_slice(&src[..count]);
                            bounds.encode_copy(&command_buffer, &src_buffer, &dst_buffer, count);
                        }
                        Some((block_size, _)) if name.starts_with("copy_blocked") => {
                            expected[..count].copy_from_slice(&src[..count]);
                            bounds.encode_copy_blocked(
                                &command_buffer,
                                &src_buffer,
                                &dst_buffer,
                                count,
                                block_size,
                            );
                        }
                        Some((block_size, pattern)) => {
                            let mut seen = vec![false; count];
                            for (i, &key) in src[..count].iter().enumerate() {
                                let d = bounds::destination(i, count, block_size, pattern);
                                assert!(!seen[d], "{name}, count {count}: {d} twice");
                                seen[d] = true;
                                expected[d] = key;
                            }
                            bounds.encode_scatter(
                                &command_buffer,
                                &src_buffer,
                                &dst_buffer,
                                count,
                                block_size,
                                pattern,
                            );
                        }
                    }
                    if let Err(e) = commit_and_wait(&command_buffer) {
                        panic!("{name}, count {count}: {e}");
                    }
                    let mut actual = vec![0u64; dst.len()];
                    // SAFETY: made by `shared_buffer`; its command buffer
                    // completed.
                    unsafe { read_shared(&dst_buffer, &mut actual) };
                    if let Some(i) = (0..actual.len()).find(|&i| actual[i] != expected[i]) {
                        panic!(
                            "{name}, count {count}: entry {i} is {:#x}, expected {:#x}",
                            actual[i], expected[i]
                        );
                    }
                    if let Some((block_size, pattern)) = kind {
                        let moves = match pattern {
                            Pattern::Identity => false,
                            Pattern::Shuffled => block_size >= 256 && count >= block_size,
                            Pattern::Streams => count >= 2 * bounds::STREAMS,
                        };
                        if moves && !name.starts_with("copy_blocked") {
                            assert!(
                                (0..count).any(|i| bounds::destination(
                                    i, count, block_size, pattern
                                ) != i),
                                "{name}, count {count}: the pattern moves no key"
                            );
                        }
                    }
                });
            }
        }
    }

    /// Blocks of digits below `2^width` that stress the ranking: all
    /// equal, all distinct (as far as the width allows), two digits
    /// alternating, runs, and random; `n` digits.
    fn adversarial_digits(kind: usize, n: usize, width: u32, rng: &mut Rng) -> Vec<usize> {
        let values = 1usize << width;
        (0..n)
            .map(|i| match kind {
                0 => values - 1,
                1 => values - 1 - i % values,
                2 => {
                    if i % 2 == 0 {
                        0
                    } else {
                        values - 1
                    }
                }
                3 => (i / 5) % values,
                _ => rng.below(values as u64) as usize,
            })
            .collect()
    }

    /// The names of `adversarial_digits`' kinds.
    const KINDS: [&str; 5] = [
        "all equal",
        "all distinct",
        "two alternating",
        "runs of 5",
        "random",
    ];

    /// The ranking scatter alone against `model::ranked_scatter`, whole
    /// destination buffer with guards, on buffers whose blocks each hold
    /// one adversarial pattern of digits (the other bits random, so a
    /// misplaced key shows): block sizes of one SIMD-group, of a partial
    /// SIMD-group, of one threadgroup and of several rounds, counts with
    /// a partial last block, and a count of one key.
    fn ranked_adversarial(gpu: &Gpu) {
        for (c, &(block_size, count)) in [
            (1, 1),
            (32, 32 * 5),
            (7, 7 * 5 + 1),
            (100, 100 * 5 + 1),
            (256, 256 * 5 + 255),
            (1024, 1024 * 5 + 33),
            (1000, 1),
        ]
        .iter()
        .enumerate()
        {
            let sorter =
                MetalSorter::with_ranking(&gpu.device, block_size, count, GROUP).expect("a sorter");
            for (d, digit) in digits().into_iter().enumerate() {
                autoreleasepool(|_| {
                    let seed = 0x6164_7665 ^ ((c as u64) << 8) ^ d as u64;
                    let mut rng = Rng::new(seed);
                    let mut src = Vec::with_capacity(count + GUARDS);
                    let mut kinds = Vec::new();
                    for block in 0..block_count(count, block_size) {
                        let n = block_size.min(count - block * block_size);
                        let kind = block % KINDS.len();
                        kinds.push(KINDS[kind]);
                        let place = digit.mask() << digit.shift;
                        for value in adversarial_digits(kind, n, digit.width, &mut rng) {
                            let other = rng.next_u64() & !place;
                            src.push(other | ((value as u64) << digit.shift));
                        }
                    }
                    src.extend(random_keys(GUARDS, !seed));
                    let blocks = block_count(count, block_size);
                    let mut table = vec![UNTOUCHED; (blocks + 1) * RADIX];
                    model::count(
                        &src[..count],
                        digit,
                        block_size,
                        &mut table[..blocks * RADIX],
                    );
                    model::scan(&mut table[..blocks * RADIX], blocks);
                    let dst = random_keys(count + GUARDS, seed.rotate_left(17));
                    let mut expected = dst.clone();
                    model::ranked_scatter(
                        &src[..count],
                        &mut expected[..count],
                        digit,
                        block_size,
                        &table,
                    );
                    let src_buffer = shared_buffer(&gpu.device, &src);
                    let dst_buffer = shared_buffer(&gpu.device, &dst);
                    let table_buffer = shared_buffer(&gpu.device, &table);
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    sorter.encode_scatter(
                        &command_buffer,
                        &src_buffer,
                        &dst_buffer,
                        count,
                        digit,
                        &table_buffer,
                    );
                    let what = format!(
                        "block size {block_size}, count {count}, {digit:?}, blocks {kinds:?}"
                    );
                    if let Err(e) = commit_and_wait(&command_buffer) {
                        panic!("{what}: {e}");
                    }
                    let mut actual = vec![0u64; dst.len()];
                    // SAFETY: made by `shared_buffer`; its command buffer
                    // completed.
                    unsafe { read_shared(&dst_buffer, &mut actual) };
                    if let Some(i) = (0..actual.len()).find(|&i| actual[i] != expected[i]) {
                        panic!(
                            "{what}: entry {i} is {:#x}, the model's is {:#x}",
                            actual[i], expected[i]
                        );
                    }
                    assert_eq!(
                        read_words(&table_buffer, table.len()),
                        table,
                        "{what}: the table changed"
                    );
                });
            }
        }
    }

    /// The sort with each stage in its own sampled compute pass, for both
    /// scatters: its result matches the oracle, and when the device
    /// samples at stage boundaries, every timestamp is valid (neither
    /// zero nor Metal's error value) and each pass ends no earlier than it
    /// starts.
    fn sampled_sort(gpu: &Gpu) {
        let support = timestamps::support(&gpu.device);
        println!("counter support: {support}");
        if !support.stage_timestamps() {
            println!("no stage timestamps on this device; only the result is checked");
        }
        for ranking in Ranking::ALL {
            let sorter =
                MetalSorter::with_ranking(&gpu.device, 256, 5000, ranking).expect("a sorter");
            for (count, lo) in [(1, 0), (5000, 0), (4097, 28), (300, 63)] {
                autoreleasepool(|_| {
                    let what = format!("{ranking:?}, count {count}, lo {lo}");
                    let keys = random_keys(count, 0x7361_6d70 ^ ((count as u64) << 8) ^ lo as u64);
                    let mut expected = keys.clone();
                    sort_reference(&mut expected, lo);
                    let a_buffer = shared_buffer(&gpu.device, &keys);
                    let b_buffer = shared_buffer(&gpu.device, &vec![0u64; count]);
                    let bits = SortedBits::new(lo).unwrap();
                    let n = 6 * bits.passes() as usize;
                    let samples = StageSamples::new(&gpu.device, 48).ok();
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    let result = match &samples {
                        Some(samples) => sorter.sort_sampled(
                            &command_buffer,
                            &a_buffer,
                            &b_buffer,
                            count,
                            lo,
                            samples,
                        ),
                        None => sorter.sort(&command_buffer, &a_buffer, &b_buffer, count, lo),
                    }
                    .expect("a sort");
                    if let Err(e) = commit_and_wait(&command_buffer) {
                        panic!("{what}: {e}");
                    }
                    let mut out = vec![0u64; count];
                    let buffer = match result {
                        ResultBuffer::A => &a_buffer,
                        ResultBuffer::B => &b_buffer,
                    };
                    // SAFETY: made by `shared_buffer`; its command buffer
                    // completed.
                    unsafe { read_shared(buffer, &mut out) };
                    assert_eq!(out, expected, "{what}");
                    if let Some(samples) = &samples {
                        let ticks = samples.resolve(n);
                        println!("{what}: {ticks:?}");
                        assert!(
                            ticks.iter().all(Option::is_some),
                            "{what}: invalid samples {ticks:?}"
                        );
                        for pair in ticks.as_chunks::<2>().0 {
                            assert!(pair[1] >= pair[0], "{what}: a pass ends before it starts");
                        }
                    } else {
                        assert!(!support.stage_timestamps(), "{what}: no sample buffer");
                    }
                });
            }
        }
    }
}
