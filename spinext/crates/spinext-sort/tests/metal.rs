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
//! A case runs only when `SPINEXT_REQUIRE_METAL=1` is set (decision
//! D-21). With it unset, each case prints one skip line naming the
//! variable and passes, without starting a child or touching Metal. With
//! it set, a case fails if there is no Metal device (no default device,
//! or not macOS).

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
    if !require_metal() {
        eprintln!("GPU case {case} skipped: set {REQUIRE_VAR}=1 to run it");
        return;
    }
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
fn sort_indirect_and_direct_with_scan_chunks_from_the_count() {
    run_in_child("chunk_rows_from_count", KERNEL);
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

#[test]
fn atomics_behave() {
    run_in_child("atomics", SMALL);
}

#[test]
fn lookback_pass_one_block() {
    run_in_child("lookback_pass_one_block", SMALL);
}

#[test]
fn lookback_pass_matches_model() {
    run_in_child("lookback_pass", KERNEL);
}

#[test]
fn lookback_sort_few_keys() {
    run_in_child("lookback_sort_few_keys", SMALL);
}

#[test]
fn lookback_sort_indirect_few_keys() {
    run_in_child("lookback_sort_indirect_few_keys", SMALL);
}

#[test]
fn lookback_sort_indirect_over_several_threadgroups() {
    run_in_child("lookback_indirect_partial_group", KERNEL);
}

#[test]
fn lookback_suite_passes_with_blocks_of_7() {
    run_in_child("lookback_suite_block_7", SUITE);
}

#[test]
fn lookback_suite_passes_with_blocks_of_256() {
    run_in_child("lookback_suite_block_256", SUITE);
}

#[test]
fn lookback_suite_passes_with_blocks_of_1024() {
    run_in_child("lookback_suite_block_1024", SUITE);
}

#[test]
fn lookback_forced_fallback() {
    run_in_child("lookback_forced", SUITE);
}

#[test]
fn lookback_withheld_posts() {
    run_in_child("lookback_withheld", SUITE);
}

#[test]
fn lookback_delayed_blocks() {
    run_in_child("lookback_delayed", SUITE);
}

#[test]
fn lookback_repetitions() {
    run_in_child("lookback_repetitions", SUITE);
}

#[test]
fn grouped_count_one_block() {
    run_in_child("grouped_count_one_block", SMALL);
}

#[test]
fn grouped_count_matches_model() {
    run_in_child("grouped_count", KERNEL);
}

#[test]
fn grouped_count_matches_model_on_adversarial_blocks() {
    run_in_child("grouped_count_adversarial", KERNEL);
}

#[test]
fn grouped_count_sort_few_keys() {
    run_in_child("grouped_sort_few_keys", SMALL);
}

#[test]
fn grouped_count_sort_indirect_few_keys() {
    run_in_child("grouped_sort_indirect_few_keys", SMALL);
}

#[test]
fn grouped_count_sort_indirect_over_several_threadgroups() {
    run_in_child("grouped_indirect_partial_group", KERNEL);
}

#[test]
fn grouped_count_suite_passes_with_blocks_of_7() {
    run_in_child("grouped_suite_block_7", SUITE);
}

#[test]
fn grouped_count_suite_passes_with_blocks_of_256() {
    run_in_child("grouped_suite_block_256", SUITE);
}

#[test]
fn grouped_count_suite_passes_with_blocks_of_1024() {
    run_in_child("grouped_suite_block_1024", SUITE);
}

#[test]
fn lookback_large_pass_matches_model() {
    run_in_child("lookback_large_pass", KERNEL);
}

#[test]
fn lookback_suite_passes_with_blocks_of_2048() {
    run_in_child("lookback_suite_block_2048", SUITE);
}

#[test]
fn lookback_suite_passes_with_blocks_of_4096() {
    run_in_child("lookback_suite_block_4096", SUITE);
}

#[test]
fn lookback_suite_passes_with_blocks_of_8192() {
    run_in_child("lookback_suite_block_8192", SUITE);
}

#[test]
fn lookback_large_forced_fallback() {
    run_in_child("lookback_large_forced", SUITE);
}

#[test]
fn lookback_large_withheld_posts() {
    run_in_child("lookback_large_withheld", SUITE);
}

#[test]
fn lookback_large_delayed_blocks() {
    run_in_child("lookback_large_delayed", SUITE);
}

#[test]
fn lookback_large_repetitions() {
    run_in_child("lookback_large_repetitions", SUITE);
}

#[test]
fn lookback_count_first_pass_one_block() {
    run_in_child("lookback_count_first_pass_one_block", SMALL);
}

#[test]
fn lookback_count_first_pass_matches_model() {
    run_in_child("lookback_count_first_pass", KERNEL);
}

#[test]
fn lookback_count_first_sort_few_keys() {
    run_in_child("lookback_count_first_sort_few_keys", SMALL);
}

#[test]
fn lookback_count_first_sort_indirect_few_keys() {
    run_in_child("lookback_count_first_sort_indirect_few_keys", SMALL);
}

#[test]
fn lookback_count_first_sort_indirect_over_several_threadgroups() {
    run_in_child("lookback_count_first_indirect_partial_group", KERNEL);
}

#[test]
fn lookback_count_first_suite_passes_with_blocks_of_7() {
    run_in_child("lookback_count_first_suite_block_7", SUITE);
}

#[test]
fn lookback_count_first_suite_passes_with_blocks_of_256() {
    run_in_child("lookback_count_first_suite_block_256", SUITE);
}

#[test]
fn lookback_count_first_suite_passes_with_blocks_of_1024() {
    run_in_child("lookback_count_first_suite_block_1024", SUITE);
}

#[test]
fn lookback_count_first_suite_passes_with_blocks_of_2048() {
    run_in_child("lookback_count_first_suite_block_2048", SUITE);
}

#[test]
fn lookback_count_first_suite_passes_with_blocks_of_4096() {
    run_in_child("lookback_count_first_suite_block_4096", SUITE);
}

#[test]
fn lookback_count_first_suite_passes_with_blocks_of_8192() {
    run_in_child("lookback_count_first_suite_block_8192", SUITE);
}

#[test]
fn lookback_count_first_forced_fallback() {
    run_in_child("lookback_count_first_forced", SUITE);
}

#[test]
fn lookback_count_first_withheld_posts() {
    run_in_child("lookback_count_first_withheld", SUITE);
}

#[test]
fn lookback_count_first_delayed_blocks() {
    run_in_child("lookback_count_first_delayed", SUITE);
}

#[test]
fn lookback_count_first_repetitions() {
    run_in_child("lookback_count_first_repetitions", SUITE);
}

#[test]
fn lookback_post_first_pass_one_block() {
    run_in_child("lookback_post_first_pass_one_block", SMALL);
}

#[test]
fn lookback_post_first_pass_matches_model() {
    run_in_child("lookback_post_first_pass", KERNEL);
}

#[test]
fn lookback_post_first_sort_few_keys() {
    run_in_child("lookback_post_first_sort_few_keys", SMALL);
}

#[test]
fn lookback_post_first_sort_indirect_few_keys() {
    run_in_child("lookback_post_first_sort_indirect_few_keys", SMALL);
}

#[test]
fn lookback_post_first_sort_indirect_over_several_threadgroups() {
    run_in_child("lookback_post_first_indirect_partial_group", KERNEL);
}

#[test]
fn lookback_post_first_suite_passes_with_blocks_of_7() {
    run_in_child("lookback_post_first_suite_block_7", SUITE);
}

#[test]
fn lookback_post_first_suite_passes_with_blocks_of_256() {
    run_in_child("lookback_post_first_suite_block_256", SUITE);
}

#[test]
fn lookback_post_first_suite_passes_with_blocks_of_1024() {
    run_in_child("lookback_post_first_suite_block_1024", SUITE);
}

#[test]
fn lookback_post_first_suite_passes_with_blocks_of_2048() {
    run_in_child("lookback_post_first_suite_block_2048", SUITE);
}

#[test]
fn lookback_post_first_suite_passes_with_blocks_of_4096() {
    run_in_child("lookback_post_first_suite_block_4096", SUITE);
}

#[test]
fn lookback_post_first_suite_passes_with_blocks_of_8192() {
    run_in_child("lookback_post_first_suite_block_8192", SUITE);
}

#[test]
fn lookback_post_first_forced_fallback() {
    run_in_child("lookback_post_first_forced", SUITE);
}

#[test]
fn lookback_post_first_withheld_posts() {
    run_in_child("lookback_post_first_withheld", SUITE);
}

#[test]
fn lookback_post_first_delayed_blocks() {
    run_in_child("lookback_post_first_delayed", SUITE);
}

#[test]
fn lookback_post_first_repetitions() {
    run_in_child("lookback_post_first_repetitions", SUITE);
}

#[test]
fn staged_bound_matches_cpu() {
    run_in_child("staged_bound", KERNEL);
}

#[test]
fn ranked_staged_scatter_one_block() {
    run_in_child("ranked_staged_scatter_one_block", KERNEL);
}

#[test]
fn ranked_staged_scatter_matches_model() {
    run_in_child("ranked_staged_scatter", KERNEL);
}

#[test]
fn ranked_staged_scatter_matches_model_on_adversarial_blocks() {
    run_in_child("ranked_staged_adversarial", KERNEL);
}

#[test]
fn ranked_staged_sort_few_keys() {
    run_in_child("ranked_staged_sort_few_keys", SMALL);
}

#[test]
fn ranked_staged_sort_indirect_few_keys() {
    run_in_child("ranked_staged_sort_indirect_few_keys", SMALL);
}

#[test]
fn ranked_staged_sort_indirect_over_several_threadgroups() {
    run_in_child("ranked_staged_indirect_partial_group", KERNEL);
}

#[test]
fn ranked_staged_suite_passes_with_blocks_of_7() {
    run_in_child("ranked_staged_suite_block_7", SUITE);
}

#[test]
fn ranked_staged_suite_passes_with_blocks_of_256() {
    run_in_child("ranked_staged_suite_block_256", SUITE);
}

#[test]
fn ranked_staged_suite_passes_with_blocks_of_1024() {
    run_in_child("ranked_staged_suite_block_1024", SUITE);
}

#[test]
fn ranked_staged_suite_passes_with_blocks_of_1280() {
    run_in_child("ranked_staged_suite_block_1280", SUITE);
}

#[test]
fn lookback_staged_pass_one_block() {
    run_in_child("lookback_staged_pass_one_block", KERNEL);
}

#[test]
fn lookback_staged_pass_matches_model() {
    run_in_child("lookback_staged_pass", KERNEL);
}

#[test]
fn lookback_staged_sort_few_keys() {
    run_in_child("lookback_staged_sort_few_keys", SMALL);
}

#[test]
fn lookback_staged_sort_indirect_few_keys() {
    run_in_child("lookback_staged_sort_indirect_few_keys", SMALL);
}

#[test]
fn lookback_staged_sort_indirect_over_several_threadgroups() {
    run_in_child("lookback_staged_indirect_partial_group", KERNEL);
}

#[test]
fn lookback_staged_suite_passes_with_blocks_of_7() {
    run_in_child("lookback_staged_suite_block_7", SUITE);
}

#[test]
fn lookback_staged_suite_passes_with_blocks_of_256() {
    run_in_child("lookback_staged_suite_block_256", SUITE);
}

#[test]
fn lookback_staged_suite_passes_with_blocks_of_1024() {
    run_in_child("lookback_staged_suite_block_1024", SUITE);
}

#[test]
fn lookback_staged_suite_passes_with_blocks_of_1280() {
    run_in_child("lookback_staged_suite_block_1280", SUITE);
}

#[test]
fn lookback_staged_forced_fallback() {
    run_in_child("lookback_staged_forced", SUITE);
}

#[test]
fn lookback_staged_withheld_posts() {
    run_in_child("lookback_staged_withheld", SUITE);
}

#[test]
fn lookback_staged_delayed_blocks() {
    run_in_child("lookback_staged_delayed", SUITE);
}

#[test]
fn lookback_staged_repetitions() {
    run_in_child("lookback_staged_repetitions", SUITE);
}

#[test]
fn lookback_post_first_staged_pass_one_block() {
    run_in_child("lookback_post_first_staged_pass_one_block", KERNEL);
}

#[test]
fn lookback_post_first_staged_pass_matches_model() {
    run_in_child("lookback_post_first_staged_pass", KERNEL);
}

#[test]
fn lookback_post_first_staged_sort_few_keys() {
    run_in_child("lookback_post_first_staged_sort_few_keys", SMALL);
}

#[test]
fn lookback_post_first_staged_sort_indirect_few_keys() {
    run_in_child("lookback_post_first_staged_sort_indirect_few_keys", SMALL);
}

#[test]
fn lookback_post_first_staged_sort_indirect_over_several_threadgroups() {
    run_in_child("lookback_post_first_staged_indirect_partial_group", KERNEL);
}

#[test]
fn lookback_post_first_staged_suite_passes_with_blocks_of_7() {
    run_in_child("lookback_post_first_staged_suite_block_7", SUITE);
}

#[test]
fn lookback_post_first_staged_suite_passes_with_blocks_of_256() {
    run_in_child("lookback_post_first_staged_suite_block_256", SUITE);
}

#[test]
fn lookback_post_first_staged_suite_passes_with_blocks_of_1024() {
    run_in_child("lookback_post_first_staged_suite_block_1024", SUITE);
}

#[test]
fn lookback_post_first_staged_suite_passes_with_blocks_of_1280() {
    run_in_child("lookback_post_first_staged_suite_block_1280", SUITE);
}

#[test]
fn lookback_post_first_staged_forced_fallback() {
    run_in_child("lookback_post_first_staged_forced", SUITE);
}

#[test]
fn lookback_post_first_staged_withheld_posts() {
    run_in_child("lookback_post_first_staged_withheld", SUITE);
}

#[test]
fn lookback_post_first_staged_delayed_blocks() {
    run_in_child("lookback_post_first_staged_delayed", SUITE);
}

#[test]
fn lookback_post_first_staged_repetitions() {
    run_in_child("lookback_post_first_staged_repetitions", SUITE);
}

#[test]
fn ranked_staged_one_thread_count_pass_matches_model() {
    run_in_child("group_staged_pass", KERNEL);
}

#[test]
fn ranked_staged_one_thread_count_suite_passes_with_blocks_of_1024() {
    run_in_child("group_staged_suite_block_1024", SUITE);
}

#[test]
fn lookback_count_first_staged_pass_matches_model() {
    run_in_child("lookback_count_first_staged_pass", KERNEL);
}

#[test]
fn lookback_count_first_staged_suite_passes_with_blocks_of_1024() {
    run_in_child("lookback_count_first_staged_suite_block_1024", SUITE);
}

#[test]
fn threadgroup_count_and_staged_ranked_write_only_with_ranking_scatter() {
    run_in_child("ranking_choices", SMALL);
}

#[test]
fn lookback_mismatch_counted() {
    run_in_child("lookback_mismatch", KERNEL);
}

#[test]
fn same_buffer_refused() {
    run_in_child("same_buffer", KERNEL);
}

#[test]
fn sort_indirect_checks_its_arguments_in_order() {
    run_in_child("indirect_count_checks", SMALL);
}

#[test]
fn encode_scan_refused_on_lookback() {
    run_in_child("encode_scan_refusal", SMALL);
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
    use spinext_sort::metal::testing::bounds::{self, Bounds, Pattern};
    use spinext_sort::metal::testing::timestamps::{self, StageSamples};
    use spinext_sort::metal::testing::{
        CONTROL_BLOCK_GROUPS, CONTROL_BLOCK_THREADGROUPS, CONTROL_CHUNK_GROUPS, CONTROL_WORDS,
        CommandQueue, Hooks, MTLCreateSystemDefaultDevice, Ranking, SuiteSorter, TestOptions,
        commit_and_wait, read_shared, scan_rows, shared_buffer, with_test_options,
    };
    use spinext_sort::metal::{
        Buffer, Count, CreateError, Device, IndirectCount, LookBackOptions, MetalSorter,
        Path as SortPath, PostOrder, WriteOut,
    };
    use spinext_sort::model::{self, FAULT_DIGIT0_ONLY, FAULT_WITHHOLD, block_count};
    use spinext_sort::suite::{self, Rng, SkipReason, SorterUnderTest};
    use spinext_sort::{Digit, RADIX, ResultBuffer, SortError, SortedBits, sort_reference};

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

    /// (block size, count) for the look-back path's blocks above 1024
    /// keys: one whole block, a partial last block, several rounds of
    /// several blocks, and a count below one block.
    const LARGE_CONFIGS: [(usize, usize); 5] = [
        (2048, 2048),
        (2048, 5000),
        (4096, 4096 * 3 + 1),
        (8192, 8192 * 2 + 300),
        (8192, 100),
    ];

    /// (block size, count) for the staged scatters: blocks of 1280 (5
    /// rounds, the largest tested size that fits beside shader
    /// validation's threadgroup memory), one whole and several with a last
    /// block shorter than a SIMD-group; and blocks of 1024 and 256 with
    /// such a last block.
    const STAGED_CONFIGS: [(usize, usize); 4] = [
        (1280, 1280),
        (1280, 1280 * 3 + 5),
        (1024, 1024 * 3 + 17),
        (256, 256 * 9 + 1),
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
            "atomics" => atomics(&gpu),
            "lookback_pass_one_block" => {
                lookback_pass_case(&gpu, &CONFIGS[..1], PostOrder::RankThenPost)
            }
            "lookback_pass" => lookback_pass_case(&gpu, &CONFIGS, PostOrder::RankThenPost),
            "lookback_sort_few_keys" => sort_few_keys(&gpu, LOOK),
            "lookback_sort_indirect_few_keys" => sort_indirect_few_keys(&gpu, LOOK),
            "lookback_indirect_partial_group" => indirect_partial_group(&gpu, LOOK),
            "lookback_suite_block_7" => suite_case(&gpu, 7, LOOK),
            "lookback_suite_block_256" => suite_case(&gpu, 256, LOOK),
            "lookback_suite_block_1024" => suite_case(&gpu, 1024, LOOK),
            "lookback_forced" => lookback::forced(&gpu, &lookback::TODAY),
            "lookback_withheld" => lookback::withheld(&gpu, &lookback::TODAY),
            "lookback_delayed" => lookback::delayed(&gpu, &lookback::TODAY),
            "lookback_repetitions" => lookback::repetitions(&gpu, &lookback::TODAY),
            "grouped_count_one_block" => {
                kernel_case(&gpu, Kernel::Count, &CONFIGS[..1], GROUP_COUNT)
            }
            "grouped_count" => kernel_case(&gpu, Kernel::Count, &CONFIGS, GROUP_COUNT),
            "grouped_count_adversarial" => grouped_count_adversarial(&gpu),
            "grouped_sort_few_keys" => sort_few_keys(&gpu, GROUP_COUNT),
            "grouped_sort_indirect_few_keys" => sort_indirect_few_keys(&gpu, GROUP_COUNT),
            "grouped_indirect_partial_group" => indirect_partial_group(&gpu, GROUP_COUNT),
            "grouped_suite_block_7" => suite_case(&gpu, 7, GROUP_COUNT),
            "grouped_suite_block_256" => suite_case(&gpu, 256, GROUP_COUNT),
            "grouped_suite_block_1024" => suite_case(&gpu, 1024, GROUP_COUNT),
            "lookback_large_pass" => {
                lookback_pass_case(&gpu, &LARGE_CONFIGS, PostOrder::RankThenPost)
            }
            "lookback_suite_block_2048" => suite_case(&gpu, 2048, LOOK),
            "lookback_suite_block_4096" => suite_case(&gpu, 4096, LOOK),
            "lookback_suite_block_8192" => suite_case(&gpu, 8192, LOOK),
            "lookback_large_forced" => lookback::forced(&gpu, &lookback::LARGE),
            "lookback_large_withheld" => lookback::withheld(&gpu, &lookback::LARGE),
            "lookback_large_delayed" => lookback::delayed(&gpu, &lookback::LARGE),
            "lookback_large_repetitions" => lookback::repetitions(&gpu, &lookback::LARGE),
            "lookback_count_first_pass_one_block" => {
                lookback_pass_case(&gpu, &CONFIGS[..1], PostOrder::CountRankPost)
            }
            "lookback_count_first_pass" => {
                lookback_pass_case(&gpu, &CONFIGS, PostOrder::CountRankPost);
                lookback_pass_case(&gpu, &LARGE_CONFIGS, PostOrder::CountRankPost)
            }
            "lookback_count_first_sort_few_keys" => sort_few_keys(&gpu, LOOK_COUNT_FIRST),
            "lookback_count_first_sort_indirect_few_keys" => {
                sort_indirect_few_keys(&gpu, LOOK_COUNT_FIRST)
            }
            "lookback_count_first_indirect_partial_group" => {
                indirect_partial_group(&gpu, LOOK_COUNT_FIRST)
            }
            "lookback_count_first_suite_block_7" => suite_case(&gpu, 7, LOOK_COUNT_FIRST),
            "lookback_count_first_suite_block_256" => suite_case(&gpu, 256, LOOK_COUNT_FIRST),
            "lookback_count_first_suite_block_1024" => suite_case(&gpu, 1024, LOOK_COUNT_FIRST),
            "lookback_count_first_suite_block_2048" => suite_case(&gpu, 2048, LOOK_COUNT_FIRST),
            "lookback_count_first_suite_block_4096" => suite_case(&gpu, 4096, LOOK_COUNT_FIRST),
            "lookback_count_first_suite_block_8192" => suite_case(&gpu, 8192, LOOK_COUNT_FIRST),
            "lookback_count_first_forced" => lookback::forced(&gpu, &lookback::COUNT_FIRST),
            "lookback_count_first_withheld" => lookback::withheld(&gpu, &lookback::COUNT_FIRST),
            "lookback_count_first_delayed" => lookback::delayed(&gpu, &lookback::COUNT_FIRST),
            "lookback_count_first_repetitions" => {
                lookback::repetitions(&gpu, &lookback::COUNT_FIRST)
            }
            "lookback_post_first_pass_one_block" => {
                lookback_pass_case(&gpu, &CONFIGS[..1], PostOrder::CountPostRank)
            }
            "lookback_post_first_pass" => {
                lookback_pass_case(&gpu, &CONFIGS, PostOrder::CountPostRank);
                lookback_pass_case(&gpu, &LARGE_CONFIGS, PostOrder::CountPostRank)
            }
            "lookback_post_first_sort_few_keys" => sort_few_keys(&gpu, LOOK_POST_FIRST),
            "lookback_post_first_sort_indirect_few_keys" => {
                sort_indirect_few_keys(&gpu, LOOK_POST_FIRST)
            }
            "lookback_post_first_indirect_partial_group" => {
                indirect_partial_group(&gpu, LOOK_POST_FIRST)
            }
            "lookback_post_first_suite_block_7" => suite_case(&gpu, 7, LOOK_POST_FIRST),
            "lookback_post_first_suite_block_256" => suite_case(&gpu, 256, LOOK_POST_FIRST),
            "lookback_post_first_suite_block_1024" => suite_case(&gpu, 1024, LOOK_POST_FIRST),
            "lookback_post_first_suite_block_2048" => suite_case(&gpu, 2048, LOOK_POST_FIRST),
            "lookback_post_first_suite_block_4096" => suite_case(&gpu, 4096, LOOK_POST_FIRST),
            "lookback_post_first_suite_block_8192" => suite_case(&gpu, 8192, LOOK_POST_FIRST),
            "lookback_post_first_forced" => lookback::forced(&gpu, &lookback::POST_FIRST),
            "lookback_post_first_withheld" => lookback::withheld(&gpu, &lookback::POST_FIRST),
            "lookback_post_first_delayed" => lookback::delayed(&gpu, &lookback::POST_FIRST),
            "lookback_post_first_repetitions" => lookback::repetitions(&gpu, &lookback::POST_FIRST),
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
                // Blocks of one key, with reads on both sides of each row
                // change and odd bit counts (257, 300 and 4097 blocks give
                // 9, 9 and 13 bits), where rounding the bits down halves
                // the rows. Mutation checked: `1u << (bits / 2u)` in
                // `scan_rows` in `src/sort.metal` fails this case.
                let reads = [256, 257, 300, 1024, 1025, 4096, 4097];
                let rows = reads.map(|n| scan_rows(n as usize));
                assert_eq!(rows, [16, 32, 32, 32, 64, 64, 128]);
                setup_case(&gpu, &[(1, 4097)], &reads);
            }
            "sort_indirect_few_keys" => sort_indirect_few_keys(&gpu, ONE),
            "count_buffer_unchanged" => count_buffer_unchanged(&gpu),
            "count_from_earlier_dispatch" => count_from_earlier_dispatch(&gpu),
            "indirect_partial_group" => indirect_partial_group(&gpu, ONE),
            "chunk_rows_from_count" => chunk_rows_from_count(&gpu, ONE),
            "bounds" => bounds_case(&gpu),
            "suite_block_7" => suite_case(&gpu, 7, ONE),
            "suite_block_1024" => suite_case(&gpu, 1024, ONE),
            "staged_bound" => staged_bound_case(&gpu),
            "ranked_staged_scatter_one_block" => {
                staged_limits(&gpu);
                kernel_case(&gpu, Kernel::Scatter, &CONFIGS[..1], GROUP_COUNT_STAGED)
            }
            "ranked_staged_scatter" => {
                kernel_case(&gpu, Kernel::Scatter, &CONFIGS, GROUP_COUNT_STAGED);
                kernel_case(&gpu, Kernel::Scatter, &STAGED_CONFIGS, GROUP_COUNT_STAGED)
            }
            "ranked_staged_adversarial" => {
                ranked_adversarial_with(&gpu, GROUP_COUNT_STAGED, &[(1280, 1280 * 3 + 17)])
            }
            "ranked_staged_sort_few_keys" => sort_few_keys(&gpu, GROUP_COUNT_STAGED),
            "ranked_staged_sort_indirect_few_keys" => {
                sort_indirect_few_keys(&gpu, GROUP_COUNT_STAGED)
            }
            "ranked_staged_indirect_partial_group" => {
                indirect_partial_group(&gpu, GROUP_COUNT_STAGED)
            }
            "ranked_staged_suite_block_7" => suite_case(&gpu, 7, GROUP_COUNT_STAGED),
            "ranked_staged_suite_block_256" => suite_case(&gpu, 256, GROUP_COUNT_STAGED),
            "ranked_staged_suite_block_1024" => suite_case(&gpu, 1024, GROUP_COUNT_STAGED),
            "ranked_staged_suite_block_1280" => suite_case(&gpu, 1280, GROUP_COUNT_STAGED),
            "lookback_staged_pass_one_block" => lookback_pass_case_with(
                &gpu,
                &CONFIGS[..1],
                PostOrder::RankThenPost,
                WriteOut::Staged,
            ),
            "lookback_staged_pass" => {
                for configs in [&CONFIGS[..], &STAGED_CONFIGS] {
                    lookback_pass_case_with(
                        &gpu,
                        configs,
                        PostOrder::RankThenPost,
                        WriteOut::Staged,
                    )
                }
            }
            "lookback_staged_sort_few_keys" => sort_few_keys(&gpu, LOOK_STAGED),
            "lookback_staged_sort_indirect_few_keys" => sort_indirect_few_keys(&gpu, LOOK_STAGED),
            "lookback_staged_indirect_partial_group" => indirect_partial_group(&gpu, LOOK_STAGED),
            "lookback_staged_suite_block_7" => suite_case(&gpu, 7, LOOK_STAGED),
            "lookback_staged_suite_block_256" => suite_case(&gpu, 256, LOOK_STAGED),
            "lookback_staged_suite_block_1024" => suite_case(&gpu, 1024, LOOK_STAGED),
            "lookback_staged_suite_block_1280" => suite_case(&gpu, 1280, LOOK_STAGED),
            "lookback_staged_forced" => lookback::forced(&gpu, &lookback::STAGED),
            "lookback_staged_withheld" => lookback::withheld(&gpu, &lookback::STAGED),
            "lookback_staged_delayed" => lookback::delayed(&gpu, &lookback::STAGED),
            "lookback_staged_repetitions" => lookback::repetitions(&gpu, &lookback::STAGED),
            "lookback_post_first_staged_pass_one_block" => lookback_pass_case_with(
                &gpu,
                &CONFIGS[..1],
                PostOrder::CountPostRank,
                WriteOut::Staged,
            ),
            "lookback_post_first_staged_pass" => {
                for configs in [&CONFIGS[..], &STAGED_CONFIGS] {
                    lookback_pass_case_with(
                        &gpu,
                        configs,
                        PostOrder::CountPostRank,
                        WriteOut::Staged,
                    )
                }
            }
            "lookback_post_first_staged_sort_few_keys" => {
                sort_few_keys(&gpu, LOOK_POST_FIRST_STAGED)
            }
            "lookback_post_first_staged_sort_indirect_few_keys" => {
                sort_indirect_few_keys(&gpu, LOOK_POST_FIRST_STAGED)
            }
            "lookback_post_first_staged_indirect_partial_group" => {
                indirect_partial_group(&gpu, LOOK_POST_FIRST_STAGED)
            }
            "lookback_post_first_staged_suite_block_7" => {
                suite_case(&gpu, 7, LOOK_POST_FIRST_STAGED)
            }
            "lookback_post_first_staged_suite_block_256" => {
                suite_case(&gpu, 256, LOOK_POST_FIRST_STAGED)
            }
            "lookback_post_first_staged_suite_block_1024" => {
                suite_case(&gpu, 1024, LOOK_POST_FIRST_STAGED)
            }
            "lookback_post_first_staged_suite_block_1280" => {
                suite_case(&gpu, 1280, LOOK_POST_FIRST_STAGED)
            }
            "lookback_post_first_staged_forced" => {
                lookback::forced(&gpu, &lookback::STAGED_POST_FIRST)
            }
            "lookback_post_first_staged_withheld" => {
                lookback::withheld(&gpu, &lookback::STAGED_POST_FIRST)
            }
            "lookback_post_first_staged_delayed" => {
                lookback::delayed(&gpu, &lookback::STAGED_POST_FIRST)
            }
            "lookback_post_first_staged_repetitions" => {
                lookback::repetitions(&gpu, &lookback::STAGED_POST_FIRST)
            }
            "group_staged_pass" => {
                for configs in [&CONFIGS[..], &STAGED_CONFIGS] {
                    chained_pass_case(&gpu, configs, GROUP_STAGED)
                }
            }
            "group_staged_suite_block_1024" => suite_case(&gpu, 1024, GROUP_STAGED),
            "lookback_count_first_staged_pass" => {
                for configs in [&CONFIGS[..], &STAGED_CONFIGS] {
                    lookback_pass_case_with(
                        &gpu,
                        configs,
                        PostOrder::CountRankPost,
                        WriteOut::Staged,
                    )
                }
            }
            "lookback_count_first_staged_suite_block_1024" => {
                suite_case(&gpu, 1024, LOOK_COUNT_FIRST_STAGED)
            }
            "ranking_choices" => ranking_choices(&gpu),
            "lookback_mismatch" => lookback_mismatch(&gpu),
            "same_buffer" => same_buffer(&gpu),
            "indirect_count_checks" => indirect_count_checks(&gpu),
            "encode_scan_refusal" => encode_scan_refusal(&gpu),
            other => panic!("unknown GPU case {other}"),
        }
        println!("{PASSED}: {case}");
    }

    /// A path and its choices: the scatter, the count kernel of the first
    /// two paths, and the look-back path's order.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Path {
        ranking: Ranking,
        count: Count,
        order: PostOrder,
        write: WriteOut,
    }

    impl Path {
        /// The sorter's path value for this path.
        fn path(self) -> SortPath {
            match self.ranking {
                Ranking::OneThread => SortPath::Reference,
                Ranking::Threadgroup => SortPath::Ranking {
                    count: self.count,
                    write: self.write,
                },
                Ranking::LookBack => SortPath::LookBack(LookBackOptions {
                    order: self.order,
                    write: self.write,
                    ..LookBackOptions::default()
                }),
            }
        }

        /// A sorter of this path.
        fn sorter(self, device: &Device, block_size: usize, maximum: usize) -> MetalSorter {
            MetalSorter::new(device, block_size, maximum, self.path()).expect("a sorter")
        }

        /// A suite sorter of this path.
        fn suite_sorter(
            self,
            device: &Retained<Device>,
            block_size: usize,
            maximum: usize,
        ) -> SuiteSorter {
            SuiteSorter::new(device.clone(), block_size, maximum, self.path()).expect("a sorter")
        }
    }

    /// The first version's scatter.
    const ONE: Path = Path {
        ranking: Ranking::OneThread,
        count: Count::OneThread,
        order: PostOrder::RankThenPost,
        write: WriteOut::Direct,
    };
    /// The ranking scatter.
    const GROUP: Path = Path {
        ranking: Ranking::Threadgroup,
        ..ONE
    };
    /// The ranking scatter with the threadgroup count.
    const GROUP_COUNT: Path = Path {
        count: Count::Threadgroup,
        ..GROUP
    };
    /// The look-back path.
    const LOOK: Path = Path {
        ranking: Ranking::LookBack,
        ..ONE
    };
    /// The look-back path, counting before ranking and posting after.
    const LOOK_COUNT_FIRST: Path = Path {
        order: PostOrder::CountRankPost,
        ..LOOK
    };
    /// The look-back path, counting and posting before ranking.
    const LOOK_POST_FIRST: Path = Path {
        order: PostOrder::CountPostRank,
        ..LOOK
    };
    /// The ranking scatter with the threadgroup count, staged.
    const GROUP_COUNT_STAGED: Path = Path {
        write: WriteOut::Staged,
        ..GROUP_COUNT
    };
    /// The look-back path, staged.
    const LOOK_STAGED: Path = Path {
        write: WriteOut::Staged,
        ..LOOK
    };
    /// The look-back path, counting and posting before ranking, staged.
    const LOOK_POST_FIRST_STAGED: Path = Path {
        write: WriteOut::Staged,
        ..LOOK_POST_FIRST
    };
    /// The ranking scatter with the first version's count, staged.
    const GROUP_STAGED: Path = Path {
        write: WriteOut::Staged,
        ..GROUP
    };
    /// The look-back path, counting before ranking and posting after,
    /// staged.
    const LOOK_COUNT_FIRST_STAGED: Path = Path {
        write: WriteOut::Staged,
        ..LOOK_COUNT_FIRST
    };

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
    /// output buffer, whole, with the model's. `path` selects the
    /// scatter and the count.
    fn kernel_case(gpu: &Gpu, kernel: Kernel, configs: &[(usize, usize)], path: Path) {
        for (c, &(block_size, count)) in configs.iter().enumerate() {
            let sorter = path.sorter(&gpu.device, block_size, count);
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
            sorter.path()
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
                    Ranking::LookBack => unreachable!("no kernel case for the look-back path"),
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
    fn sort_few_keys(gpu: &Gpu, path: Path) {
        let mut sorter = path.suite_sorter(&gpu.device, 8, 64);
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
    fn suite_case(gpu: &Gpu, block_size: usize, path: Path) {
        let mut sorter = path.suite_sorter(&gpu.device, block_size, suite::LARGE_SIZE);
        assert!(sorter.has_indirect());
        let report = suite::run(&mut sorter);
        println!("block size {block_size}, {path:?}: {report}");
        if path.ranking == Ranking::LookBack {
            let (c, sorts) = sorter.lookback_counters();
            println!("look-back counters over {sorts} sorts: {c:?}");
            assert_eq!(c.mismatches, 0, "{c:?}");
            assert_eq!(c.started, c.completed, "{c:?}");
        }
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
    /// description in design/004 and `Hooks::encode_setup`.
    fn expected_control(read: u32, max_count: usize, block_size: usize, width: usize) -> Vec<u32> {
        let n = (read as usize).min(max_count);
        let blocks = n.div_ceil(block_size);
        let rows = scan_rows(blocks);
        let chunks = blocks.div_ceil(rows);
        let mut words = vec![0u32; CONTROL_WORDS];
        words[0] = n as u32;
        words[1] = block_size as u32;
        words[2] = blocks as u32;
        words[3] = chunks as u32;
        words[4] = rows as u32;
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
            let sorter = MetalSorter::new(&gpu.device, block_size, maximum, SortPath::Reference)
                .expect("a sorter");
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
    fn sort_indirect_few_keys(gpu: &Gpu, path: Path) {
        let sorter = path.sorter(&gpu.device, 8, 64);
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
                        IndirectCount {
                            buffer: &count_buffer,
                            offset: COUNT_WORD * 4,
                            max_count,
                        },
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
        let sorter =
            MetalSorter::new(&gpu.device, 16, max_count, SortPath::Reference).expect("a sorter");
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
                        IndirectCount {
                            buffer: &count_buffer,
                            offset: COUNT_WORD * 4,
                            max_count,
                        },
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
        let sorter =
            MetalSorter::new(&gpu.device, 8, max_count, SortPath::Reference).expect("a sorter");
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
                        IndirectCount {
                            buffer: &count_buffer,
                            offset: COUNT_WORD * 4,
                            max_count,
                        },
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
    fn indirect_partial_group(gpu: &Gpu, path: Path) {
        let block_size = 4;
        let probe =
            MetalSorter::new(&gpu.device, block_size, 1, SortPath::Reference).expect("a sorter");
        let width = probe.group_width();
        // Two whole threadgroups of blocks and part of a third, with a
        // partial last block.
        let blocks = 2 * width + width / 3 + 1;
        let max_count = blocks * block_size;
        let sorter = path.sorter(&gpu.device, block_size, max_count);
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
                        IndirectCount {
                            buffer: &count_buffer,
                            offset: COUNT_WORD * 4,
                            max_count,
                        },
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

    /// Indirect and direct sorts on one sorter whose maximum gives the
    /// scan more rows per chunk than the counts sorted: the indirect
    /// form's setup kernel chooses the rows from the count it reads, the
    /// direct form from the count on the CPU. Blocks of one key, so that
    /// the counts span several row sizes; one count leaves a last chunk
    /// of one row, and one read is above the maximum. Then a maximum of
    /// 257 blocks and a sort of 256: 256 blocks give 16 rows and 16
    /// chunks, 257 give 32 rows and 9 chunks, so the chunk-totals buffer
    /// must hold more chunks than the maximum's own count; a buffer sized
    /// for the maximum's 9 is written past, which shader validation
    /// reports. Mutation checked: `max_scan_chunks` returning
    /// `max_blocks.div_ceil(scan_rows(max_blocks))` in `src/metal.rs`
    /// fails this case (the 256-key sort, in a debug build).
    fn chunk_rows_from_count(gpu: &Gpu, path: Path) {
        let block_size = 1;
        let max_count = 3000;
        let sorter = path.sorter(&gpu.device, block_size, max_count);
        let max_rows = scan_rows(max_count);
        for (read, lo) in [(100, 28), (300, 0), (2049, 28), (3000, 8), (3001, 28)] {
            let count = (read as usize).min(max_count);
            let rows = scan_rows(count);
            assert!(
                count != 2049 || count.div_ceil(rows) * rows == count + rows - 1,
                "2049 blocks leave a last chunk of one row"
            );
            assert!(
                count >= 2049 || rows < max_rows,
                "{count} blocks give {rows} rows, the maximum {max_rows}"
            );
            sort_both_forms(gpu, &sorter, max_count, read, lo);
        }
        let max_count = 257;
        let sorter = path.sorter(&gpu.device, block_size, max_count);
        let chunks = |blocks: usize| blocks.div_ceil(scan_rows(blocks));
        assert_eq!((chunks(256), chunks(257)), (16, 9));
        sort_both_forms(gpu, &sorter, max_count, 256, 0);
    }

    /// An indirect sort of `read` keys (at most `max_count`) and a direct
    /// sort of as many, from bit `lo`, on `sorter`, each checked with its
    /// guards.
    fn sort_both_forms(gpu: &Gpu, sorter: &MetalSorter, max_count: usize, read: u32, lo: u32) {
        let count = (read as usize).min(max_count);
        let rows = scan_rows(count);
        autoreleasepool(|_| {
            let what = format!("maximum {max_count}, read {read}, lo {lo}, {rows} rows per chunk");
            let seed = 0x726f_7773 ^ ((read as u64) << 8) ^ lo as u64;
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
                    IndirectCount {
                        buffer: &count_buffer,
                        offset: COUNT_WORD * 4,
                        max_count,
                    },
                    lo,
                )
                .expect("a sort");
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("{what}, indirect: {e}");
            }
            check_indirect_result(
                &format!("{what}, indirect"),
                &keys,
                lo,
                result,
                &a_buffer,
                &b_buffer,
            );

            let a_buffer = shared_buffer(&gpu.device, &keys.a);
            let b_buffer = shared_buffer(&gpu.device, &keys.b);
            let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
            let result = sorter
                .sort(&command_buffer, &a_buffer, &b_buffer, count, lo)
                .expect("a sort");
            if let Err(e) = commit_and_wait(&command_buffer) {
                panic!("{what}, direct: {e}");
            }
            check_indirect_result(
                &format!("{what}, direct"),
                &keys,
                lo,
                result,
                &a_buffer,
                &b_buffer,
            );
        });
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

    /// The staged bound against `bounds::staged_destination`, which must
    /// be a permutation that moves keys, the whole output buffer with
    /// guard keys after the count, at counts of one key, part of a block,
    /// whole blocks, and whole blocks with a partial last one.
    fn staged_bound_case(gpu: &Gpu) {
        let bounds = Bounds::new(&gpu.device).expect("the bound kernels");
        for (c, count) in [1usize, 3, 1000, 4096, 4097, 70_001, 1 << 16, 2048 * 3 + 5]
            .into_iter()
            .enumerate()
        {
            let src = random_keys(count + GUARDS, 0x7374_6167 ^ c as u64);
            let src_buffer = shared_buffer(&gpu.device, &src);
            for block_size in [256, 1024, 2048] {
                autoreleasepool(|_| {
                    let what = format!("staged bound, block {block_size}, count {count}");
                    let dst = random_keys(count + GUARDS, !(c as u64) ^ block_size as u64);
                    let dst_buffer = shared_buffer(&gpu.device, &dst);
                    let mut expected = dst.clone();
                    let mut seen = vec![false; count];
                    for (i, &key) in src[..count].iter().enumerate() {
                        let d = bounds::staged_destination(i, count, block_size);
                        assert!(d < count && !seen[d], "{what}: {d} twice or out of range");
                        seen[d] = true;
                        expected[d] = key;
                    }
                    if count >= 2 * block_size {
                        assert!(
                            (0..count)
                                .any(|i| bounds::staged_destination(i, count, block_size) != i),
                            "{what}: the pattern moves no key"
                        );
                    }
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    bounds.encode_scatter_staged(
                        &command_buffer,
                        &src_buffer,
                        &dst_buffer,
                        count,
                        block_size,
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
                            "{what}: entry {i} is {:#x}, expected {:#x}",
                            actual[i], expected[i]
                        );
                    }
                });
            }
        }
    }

    /// The staged scatters' threadgroup memory at each block size, printed,
    /// and the block sizes that do not fit refused when the sorter is
    /// created. Shader validation, on in every case, about doubles the
    /// threadgroup memory a pipeline reports, so blocks that fit without
    /// it may be refused here; blocks of up to 1280 keys must fit with it,
    /// and blocks above `MAX_STAGED_BLOCK` are refused before compiling.
    /// At each block size where both are created, the look-back scatter
    /// that counts and posts before ranking (order 2, whose `first` shares
    /// the memory of `early`) takes less threadgroup memory than the one
    /// that counts, ranks, then posts (order 1, which declares its own
    /// `first`): a comparison of two pipelines, so shader validation's
    /// inflation applies to both. Mutation checked: order 2 declaring
    /// `threadgroup uint first[RADIX];` in `lb_scatter` in
    /// `src/lookback.metal` fails this case.
    fn staged_limits(gpu: &Gpu) {
        // (order, block size, threadgroup memory) of the staged look-back
        // scatters created.
        let mut lookback_used = Vec::new();
        for path in [
            GROUP_COUNT_STAGED,
            GROUP_STAGED,
            LOOK_STAGED,
            LOOK_COUNT_FIRST_STAGED,
            LOOK_POST_FIRST_STAGED,
        ] {
            for block_size in [7, 256, 1024, 1280, 2048, 3072, 4096, 8192] {
                let created = MetalSorter::new(&gpu.device, block_size, block_size, path.path());
                match created {
                    Ok(sorter) => {
                        let (used, limit) = sorter.scatter_threadgroup_memory();
                        println!(
                            "{:?} {:?}, staged, block {block_size}: {used} of {limit} bytes of threadgroup memory",
                            path.ranking, path.order
                        );
                        assert!(used <= limit && used >= 8 * block_size);
                        assert!(block_size <= model::MAX_STAGED_BLOCK);
                        if path.ranking == Ranking::LookBack {
                            lookback_used.push((path.order, block_size, used));
                        }
                    }
                    Err(CreateError::Unsupported(why)) => {
                        println!(
                            "{:?} {:?}, staged, block {block_size}: refused: {why}",
                            path.ranking, path.order
                        );
                        assert!(block_size > 1280, "block {block_size} refused: {why}");
                    }
                    Err(e) => panic!("block {block_size}: {e}"),
                }
            }
        }
        let mut compared = 0;
        for &(order, block_size, shared) in &lookback_used {
            if order != PostOrder::CountPostRank {
                continue;
            }
            let own = lookback_used
                .iter()
                .find(|&&(o, b, _)| o == PostOrder::CountRankPost && b == block_size);
            if let Some(&(_, _, own)) = own {
                assert!(
                    shared < own,
                    "block {block_size}: count, post, rank takes {shared} bytes, \
                     count, rank, post {own}"
                );
                compared += 1;
            }
        }
        assert!(compared > 0, "no block size with both orders staged");
    }

    /// The threadgroup count and the ranking scatter's write-out reach a
    /// sorter only with the ranking scatter: the threadgroup count, or
    /// the ranking scatter's staged write-out, with the first version's
    /// or the look-back scatter has no path value, and every path value
    /// (each count and write-out of the ranking scatter, each order and
    /// write-out of the look-back path) creates a sorter that reports
    /// that path and whose scatter is the ranking scatter exactly when
    /// the path carries a count and a write-out. Mutation checked:
    /// `Parts::of` giving `Path::Ranking` the look-back scatter
    /// (`ranking: Ranking::LookBack`) fails this case.
    fn ranking_choices(gpu: &Gpu) {
        let mut paths = vec![SortPath::Reference];
        for count in [Count::OneThread, Count::Threadgroup] {
            for write in WriteOut::ALL {
                paths.push(SortPath::Ranking { count, write });
            }
        }
        for order in PostOrder::ALL {
            for write in WriteOut::ALL {
                paths.push(SortPath::LookBack(LookBackOptions {
                    order,
                    write,
                    ..LookBackOptions::default()
                }));
            }
        }
        for path in paths {
            let sorter = MetalSorter::new(&gpu.device, 256, 256, path).expect("a sorter");
            println!("{path:?}: {:?} scatter", sorter.ranking());
            assert_eq!(sorter.path(), path);
            let carries = matches!(path, SortPath::Ranking { .. });
            assert_eq!(
                sorter.ranking() == Ranking::Threadgroup,
                carries,
                "{path:?}: {:?} scatter",
                sorter.ranking()
            );
        }
    }

    /// One pass of `path`'s count, scan and scatter, each encoded alone
    /// in one command buffer, so that the scatter reads the table the
    /// count kernel wrote, against the model's count, scan and scatter on
    /// every configuration and digit: the destination, guards included,
    /// and the table.
    fn chained_pass_case(gpu: &Gpu, configs: &[(usize, usize)], path: Path) {
        for (c, &(block_size, count)) in configs.iter().enumerate() {
            let sorter = path.sorter(&gpu.device, block_size, count);
            for (d, digit) in digits().into_iter().enumerate() {
                let seed = 0x6368_6169 ^ ((c as u64) << 8) ^ d as u64;
                autoreleasepool(|_| {
                    let what = format!(
                        "chained pass {path:?}, block size {block_size}, count {count}, {digit:?}"
                    );
                    let src = random_keys(count + GUARDS, seed);
                    let dst = random_keys(count + GUARDS, !seed);
                    let blocks = block_count(count, block_size);
                    let rows = blocks * RADIX;
                    let mut expected_table = vec![UNTOUCHED; rows + RADIX];
                    model::count(
                        &src[..count],
                        digit,
                        block_size,
                        &mut expected_table[..rows],
                    );
                    model::scan(&mut expected_table[..rows], blocks);
                    let mut expected = dst.clone();
                    let scatter = match sorter.ranking() {
                        Ranking::OneThread => model::scatter,
                        Ranking::Threadgroup => model::ranked_scatter,
                        Ranking::LookBack => {
                            unreachable!("no count and scan in the look-back path")
                        }
                    };
                    scatter(
                        &src[..count],
                        &mut expected[..count],
                        digit,
                        block_size,
                        &expected_table,
                    );
                    let src_buffer = shared_buffer(&gpu.device, &src);
                    let dst_buffer = shared_buffer(&gpu.device, &dst);
                    let table_buffer = shared_buffer(&gpu.device, &vec![UNTOUCHED; rows + RADIX]);
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    sorter.encode_count(&command_buffer, &src_buffer, count, digit, &table_buffer);
                    sorter.encode_scan(&command_buffer, &table_buffer, blocks);
                    sorter.encode_scatter(
                        &command_buffer,
                        &src_buffer,
                        &dst_buffer,
                        count,
                        digit,
                        &table_buffer,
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
                            "{what}: key {i} is {:#x}, the model's is {:#x}",
                            actual[i], expected[i]
                        );
                    }
                    // The ranking scatter leaves the table as the scan
                    // wrote it; the first version's advances its rows.
                    if sorter.ranking() == Ranking::Threadgroup {
                        let table = read_words(&table_buffer, rows + RADIX);
                        assert!(table == expected_table, "{what}: the table differs");
                    }
                });
            }
        }
    }

    /// The test variant's `FAULT_POST_PLUS_ONE` on block 1, with a busy
    /// loop before it posts and a re-read limit of 0: block 2 finds block
    /// 1 not posted and posts its true counts as a fallback, and block
    /// 1's own post of each count plus one then replaces a word holding a
    /// different count, so the mismatch counter must be above zero. One
    /// pass per order and write-out; the output is not checked, since the
    /// fault is a wrong post.
    ///
    /// The case depends on scheduling: block 2 must look back while block
    /// 1 is in its busy loop of 100,000 iterations, which every Apple GPU
    /// tested does. On a GPU that ran block 1 to its end before block 2
    /// looked back, no fallback would happen; a failure there with
    /// `delays: 1` and no mismatch means that ordering did not occur, not
    /// that the counter is wrong.
    ///
    /// This pins the post-site increments (block 1's own post finding a
    /// fallback's word); the fallback site needs a fallback to post after
    /// block 1, which no fault orders on the GPU (the model test
    /// `a_fallback_that_differs_from_a_post_is_a_mismatch` pins it there).
    /// Mutation checked: deleting the `mismatches += 1` at the two
    /// aggregate-post sites in `lb_scatter` (both post orders' code)
    /// fails this case.
    fn lookback_mismatch(gpu: &Gpu) {
        let (block_size, count) = (256, 1 << 14);
        let blocks = block_count(count, block_size);
        let mut faults = vec![0u32; blocks];
        faults[1] = model::FAULT_DELAY | model::FAULT_POST_PLUS_ONE;
        let digit = SortedBits::new(0).unwrap().digit(0);
        for order in PostOrder::ALL {
            for write in WriteOut::ALL {
                let options = LookBackOptions {
                    rereads: 0,
                    order,
                    write,
                };
                let test = TestOptions {
                    faults: Some(faults.clone()),
                    delay: 100_000,
                };
                let sorter = with_test_options(&gpu.device, block_size, count, options, &test)
                    .expect("a sorter");
                autoreleasepool(|_| {
                    let what = format!("post plus one, {order:?}, {write:?}");
                    let src = random_keys(count, 0x706c_7573);
                    let hist = model::histograms(&src, SortedBits::new(0).unwrap());
                    let starts = model::digit_starts(&hist[0]);
                    let src_buffer = shared_buffer(&gpu.device, &src);
                    let dst_buffer = shared_buffer(&gpu.device, &vec![0u64; count]);
                    let starts_buffer = shared_buffer(&gpu.device, &starts);
                    let status_buffer = shared_buffer(&gpu.device, &vec![0u32; 2 * blocks * RADIX]);
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    sorter.encode_lookback_pass(
                        &command_buffer,
                        &src_buffer,
                        &dst_buffer,
                        count,
                        digit,
                        &starts_buffer,
                        &status_buffer,
                    );
                    if let Err(e) = commit_and_wait(&command_buffer) {
                        panic!("{what}: {e}");
                    }
                    // SAFETY: the sorter's only command buffer has completed.
                    let c = unsafe { sorter.lookback_counters() }.expect("look-back counters");
                    println!("{what}: {c:?}");
                    assert!(c.mismatches > 0, "{what}: no mismatch counted: {c:?}");
                    assert_eq!(c.delays, 1, "{what}: {c:?}");
                });
            }
        }
    }

    /// The buffer `a` passed as both A and B is refused with
    /// `SortError::SameBuffer` by `sort`, `sort_indirect` and
    /// `sort_sampled` on every path, and makes `encode_lookback_stage`
    /// panic, in each case before anything is encoded: the command buffer
    /// is committed and completes, and the buffer's keys, after the count
    /// included, are unchanged. Two different buffers still sort. Mutation
    /// checked: deleting `check_distinct` from each of the four entry
    /// points in turn fails this case.
    fn same_buffer(gpu: &Gpu) {
        let (count, lo) = (1000, 0);
        let keys = random_keys(count + GUARDS, 0x7361_6d65);
        let mut expected = keys[..count].to_vec();
        sort_reference(&mut expected, lo);
        let bits = SortedBits::new(lo).unwrap();
        let samples = StageSamples::new(&gpu.device, 48).expect("timestamp samples");
        for path in [ONE, GROUP, LOOK] {
            let sorter = path.sorter(&gpu.device, 256, count);
            let mut entries = vec!["sort", "sort_indirect", "sort_sampled"];
            if path.ranking == Ranking::LookBack {
                entries.push("encode_lookback_stage");
            }
            for entry in entries {
                autoreleasepool(|_| {
                    let what = format!("{:?}, {entry}, A as B", path.ranking);
                    let a_buffer = shared_buffer(&gpu.device, &keys);
                    let count_buffer = shared_buffer(&gpu.device, &[count as u32]);
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    let (a, cb) = (&*a_buffer, &*command_buffer);
                    let result = match entry {
                        "sort" => sorter.sort(cb, a, a, count, lo).map(|_| ()),
                        "sort_indirect" => sorter
                            .sort_indirect(
                                cb,
                                a,
                                a,
                                IndirectCount {
                                    buffer: &count_buffer,
                                    offset: 0,
                                    max_count: count,
                                },
                                lo,
                            )
                            .map(|_| ()),
                        "sort_sampled" => sorter
                            .sort_sampled(cb, a, a, count, lo, &samples)
                            .map(|_| ()),
                        _ => {
                            let hook = std::panic::take_hook();
                            std::panic::set_hook(Box::new(|_| {}));
                            let caught =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    sorter.encode_lookback_stage(cb, a, a, count, lo, 0)
                                }));
                            std::panic::set_hook(hook);
                            let message = match caught {
                                Ok(()) => panic!("{what}: encoded"),
                                Err(payload) => payload
                                    .downcast_ref::<String>()
                                    .cloned()
                                    .unwrap_or_default(),
                            };
                            assert!(
                                message.contains("SameBuffer"),
                                "{what}: panicked with {message:?}"
                            );
                            Err(SortError::SameBuffer)
                        }
                    };
                    assert_eq!(result, Err(SortError::SameBuffer), "{what}");
                    if let Err(e) = commit_and_wait(&command_buffer) {
                        panic!("{what}: {e}");
                    }
                    let mut after = vec![0u64; keys.len()];
                    // SAFETY: made by `shared_buffer`; its command buffer
                    // completed.
                    unsafe { read_shared(&a_buffer, &mut after) };
                    assert!(after == keys, "{what}: the buffer changed");
                });
            }
            autoreleasepool(|_| {
                let what = format!("{:?}, two buffers", path.ranking);
                let a_buffer = shared_buffer(&gpu.device, &keys);
                let b_buffer = shared_buffer(&gpu.device, &vec![0u64; count + GUARDS]);
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                let result = sorter
                    .sort(&command_buffer, &a_buffer, &b_buffer, count, lo)
                    .expect("a sort");
                assert_eq!(result, bits.result_buffer(), "{what}");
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
                assert!(out == expected, "{what}: not sorted");
            });
        }
    }

    /// `sort_indirect` checks its arguments in the order its
    /// documentation gives, before anything is encoded: `lo`, then the
    /// `IndirectCount`'s `max_count` against the sorter's maximum, then
    /// `A`'s length and `B`'s, then the count's offset (not a multiple of
    /// 4, then a whole word past the end of the count buffer), and last
    /// that `A` and `B` are two different buffers. On every path the case
    /// starts with every argument wrong, `A` passed as `B` included, and
    /// puts one right at a time in that order, checking each error; each
    /// command buffer is committed and completes and `A`'s keys are
    /// unchanged. With two buffers the sort then runs and sorts. Mutation
    /// checked: moving `check_distinct(a, b)?` before `check_indirect` in
    /// `MetalSorter::sort_indirect` fails this case.
    fn indirect_count_checks(gpu: &Gpu) {
        let (count, maximum, lo) = (1000, 1000, 0);
        let keys = random_keys(count, 0x696e_6469);
        let mut expected = keys.clone();
        sort_reference(&mut expected, lo);
        let bits = SortedBits::new(lo).unwrap();
        for path in [ONE, GROUP, LOOK] {
            let sorter = path.sorter(&gpu.device, 256, maximum);
            autoreleasepool(|_| {
                let short = shared_buffer(&gpu.device, &keys[..count - 1]);
                let a_buffer = shared_buffer(&gpu.device, &keys);
                let b_buffer = shared_buffer(&gpu.device, &vec![0u64; count]);
                // Eight bytes, the count in the second word.
                let count_buffer = shared_buffer(&gpu.device, &[0u32, count as u32]);
                let at = |offset, max_count| IndirectCount {
                    buffer: &count_buffer,
                    offset,
                    max_count,
                };
                let (a, b, s) = (&*a_buffer, &*b_buffer, &*short);
                let steps = [
                    (
                        "every argument wrong",
                        s,
                        s,
                        at(2, maximum + 1),
                        64,
                        SortError::LoOutOfRange { lo: 64 },
                    ),
                    (
                        "lo right",
                        s,
                        s,
                        at(2, maximum + 1),
                        lo,
                        SortError::CountAboveMaximum {
                            count: maximum + 1,
                            maximum,
                        },
                    ),
                    (
                        "maximum count right",
                        s,
                        s,
                        at(2, count),
                        lo,
                        SortError::BufferTooShort {
                            buffer: ResultBuffer::A,
                            len: count - 1,
                            needed: count,
                        },
                    ),
                    (
                        "A right",
                        a,
                        s,
                        at(2, count),
                        lo,
                        SortError::BufferTooShort {
                            buffer: ResultBuffer::B,
                            len: count - 1,
                            needed: count,
                        },
                    ),
                    (
                        "B long enough, A as B",
                        a,
                        a,
                        at(2, count),
                        lo,
                        SortError::CountOffsetInvalid { offset: 2, len: 8 },
                    ),
                    (
                        "offset aligned, past the end",
                        a,
                        a,
                        at(8, count),
                        lo,
                        SortError::CountOffsetInvalid { offset: 8, len: 8 },
                    ),
                    (
                        "offset right",
                        a,
                        a,
                        at(4, count),
                        lo,
                        SortError::SameBuffer,
                    ),
                ];
                for (step, x, y, indirect, step_lo, error) in steps {
                    let what = format!("{:?}, {step}", path.ranking);
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    let result = sorter.sort_indirect(&command_buffer, x, y, indirect, step_lo);
                    assert_eq!(result, Err(error), "{what}");
                    if let Err(e) = commit_and_wait(&command_buffer) {
                        panic!("{what}: {e}");
                    }
                    let mut after = vec![0u64; count];
                    // SAFETY: made by `shared_buffer`; its command buffer
                    // completed.
                    unsafe { read_shared(a, &mut after) };
                    assert!(after == keys, "{what}: the buffer changed");
                }
                let what = format!("{:?}, two buffers", path.ranking);
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                let result = sorter
                    .sort_indirect(&command_buffer, a, b, at(4, count), lo)
                    .expect("a sort");
                assert_eq!(result, bits.result_buffer(), "{what}");
                if let Err(e) = commit_and_wait(&command_buffer) {
                    panic!("{what}: {e}");
                }
                let mut out = vec![0u64; count];
                let buffer = match result {
                    ResultBuffer::A => a,
                    ResultBuffer::B => b,
                };
                // SAFETY: made by `shared_buffer`; its command buffer
                // completed.
                unsafe { read_shared(buffer, &mut out) };
                assert!(out == expected, "{what}: not sorted");
            });
        }
    }

    /// `encode_scan` on a look-back sorter, from `MetalSorter::new` and
    /// from `with_test_options` with no faults, panics before encoding
    /// anything: such a sorter's chunk and digit totals are one-word
    /// stand-ins the scan would write past. The command buffer is then
    /// committed and completes, and the table is unchanged. Mutation
    /// checked: deleting the `self.ranking != Ranking::LookBack` assertion
    /// in `Hooks::encode_scan` fails this case.
    fn encode_scan_refusal(gpu: &Gpu) {
        let (block_size, maximum) = (256, 256 * 40);
        let blocks = block_count(maximum, block_size);
        let created = [
            (
                "new",
                MetalSorter::new(
                    &gpu.device,
                    block_size,
                    maximum,
                    SortPath::LookBack(LookBackOptions::default()),
                ),
            ),
            (
                "with_test_options",
                with_test_options(
                    &gpu.device,
                    block_size,
                    maximum,
                    LookBackOptions::default(),
                    &TestOptions::default(),
                ),
            ),
        ];
        for (how, sorter) in created {
            let sorter = sorter.expect("a sorter");
            autoreleasepool(|_| {
                let what = format!("encode_scan on a look-back sorter from {how}");
                let table = vec![UNTOUCHED; blocks * RADIX];
                let table_buffer = shared_buffer(&gpu.device, &table);
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                let hook = std::panic::take_hook();
                std::panic::set_hook(Box::new(|_| {}));
                let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    sorter.encode_scan(&command_buffer, &table_buffer, blocks)
                }));
                std::panic::set_hook(hook);
                let message = match caught {
                    Ok(()) => panic!("{what}: encoded"),
                    Err(payload) => payload
                        .downcast_ref::<&str>()
                        .map(|s| s.to_string())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_default(),
                };
                assert_eq!(message, "a look-back sorter has no scan buffers", "{what}");
                if let Err(e) = commit_and_wait(&command_buffer) {
                    panic!("{what}: {e}");
                }
                assert_eq!(read_words(&table_buffer, table.len()), table, "{what}");
            });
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
        ranked_adversarial_with(gpu, GROUP, &[]);
    }

    /// `ranked_adversarial` with the ranking scatter of `path`, on its
    /// configurations and then on `extra`.
    fn ranked_adversarial_with(gpu: &Gpu, path: Path, extra: &[(usize, usize)]) {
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
        .chain(extra)
        .enumerate()
        {
            let sorter = path.sorter(&gpu.device, block_size, count);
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
                        "block size {block_size}, count {count}, {digit:?}, {:?}, blocks {kinds:?}",
                        path.write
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

    /// The threadgroup count alone against `model::count`, the whole
    /// table with one untouched row after it, on blocks that each hold one
    /// adversarial pattern of digits: a SIMD-group of one digit takes the
    /// kernel's other branch.
    fn grouped_count_adversarial(gpu: &Gpu) {
        for (c, &(block_size, count)) in [
            (1, 1),
            (32, 32 * 5),
            (7, 7 * 5 + 1),
            (100, 100 * 5 + 1),
            (256, 256 * 5 + 255),
            (1024, 1024 * 5 + 33),
            (4096, 4096 * 2 + 1),
        ]
        .iter()
        .enumerate()
        {
            let sorter = GROUP_COUNT.sorter(&gpu.device, block_size, count);
            for (d, digit) in digits().into_iter().enumerate() {
                autoreleasepool(|_| {
                    let seed = 0x6763_6e74 ^ ((c as u64) << 8) ^ d as u64;
                    let mut rng = Rng::new(seed);
                    let mut src = Vec::with_capacity(count + GUARDS);
                    for block in 0..block_count(count, block_size) {
                        let n = block_size.min(count - block * block_size);
                        let kind = block % KINDS.len();
                        let place = digit.mask() << digit.shift;
                        for value in adversarial_digits(kind, n, digit.width, &mut rng) {
                            let other = rng.next_u64() & !place;
                            src.push(other | ((value as u64) << digit.shift));
                        }
                    }
                    src.extend(random_keys(GUARDS, !seed));
                    let rows = block_count(count, block_size) * RADIX;
                    let table = vec![UNTOUCHED; rows + RADIX];
                    let mut expected = table.clone();
                    model::count(&src[..count], digit, block_size, &mut expected[..rows]);
                    let src_buffer = shared_buffer(&gpu.device, &src);
                    let table_buffer = shared_buffer(&gpu.device, &table);
                    let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                    sorter.encode_count(&command_buffer, &src_buffer, count, digit, &table_buffer);
                    let what = format!("block size {block_size}, count {count}, {digit:?}");
                    if let Err(e) = commit_and_wait(&command_buffer) {
                        panic!("{what}: {e}");
                    }
                    let actual = read_words(&table_buffer, table.len());
                    if let Some(i) = (0..actual.len()).find(|&i| actual[i] != expected[i]) {
                        panic!(
                            "{what}: entry {i} is {:#x}, the model's is {:#x}",
                            actual[i], expected[i]
                        );
                    }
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
                MetalSorter::new(&gpu.device, 256, 5000, ranking.path()).expect("a sorter");
            for (count, lo) in [(1, 0), (5000, 0), (4097, 28), (300, 63)] {
                autoreleasepool(|_| {
                    let what = format!("{ranking:?}, count {count}, lo {lo}");
                    let keys = random_keys(count, 0x7361_6d70 ^ ((count as u64) << 8) ^ lo as u64);
                    let mut expected = keys.clone();
                    sort_reference(&mut expected, lo);
                    let a_buffer = shared_buffer(&gpu.device, &keys);
                    let b_buffer = shared_buffer(&gpu.device, &vec![0u64; count]);
                    let n = 2 * sorter.stages(lo);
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

    /// The test's own kernel for the atomic operations the look-back path
    /// uses, on device and threadgroup memory: fetch-add, fetch-max (on
    /// values with the top bits set, which must compare as unsigned),
    /// exchange, store and load, from threads of many threadgroups.
    const ATOMICS_SOURCE: &str = "
        #include <metal_stdlib>
        using namespace metal;
        kernel void probe(device atomic_uint *w [[buffer(0)]],
                          device uint *out [[buffer(1)]],
                          constant uint &n [[buffer(2)]],
                          uint id [[thread_position_in_grid]],
                          uint tid [[thread_index_in_threadgroup]],
                          uint group [[threadgroup_position_in_grid]]) {
            threadgroup atomic_uint local[2];
            if (tid == 0) {
                atomic_store_explicit(&local[0], 0u, memory_order_relaxed);
                atomic_store_explicit(&local[1], 0u, memory_order_relaxed);
            }
            threadgroup_barrier(mem_flags::mem_threadgroup);
            uint value = ((id % 3u) << 30) | id;
            out[id] = atomic_fetch_add_explicit(&w[0], 1u, memory_order_relaxed);
            out[n + id] = atomic_fetch_max_explicit(&w[1], value, memory_order_relaxed);
            out[2 * n + id] = atomic_exchange_explicit(&w[2], id + 1u, memory_order_relaxed);
            uint before = atomic_fetch_add_explicit(&local[0], 1u, memory_order_relaxed);
            atomic_fetch_max_explicit(&local[1], value, memory_order_relaxed);
            threadgroup_barrier(mem_flags::mem_threadgroup);
            if (tid == 0) {
                out[3 * n + group] = atomic_load_explicit(&local[0], memory_order_relaxed);
                out[4 * n + group] = atomic_exchange_explicit(&local[1], 0u, memory_order_relaxed);
            }
            out[5 * n + id] = before;
        }
    ";

    /// The atomic operations the look-back path uses behave as the
    /// kernels need: every fetch-add returns a distinct earlier value,
    /// fetch-max keeps the unsigned maximum and returns earlier values,
    /// exchange hands each value on once, and threadgroup atomics count
    /// every thread of the threadgroup.
    fn atomics(gpu: &Gpu) {
        let library = gpu
            .device
            .newLibraryWithSource_options_error(&NSString::from_str(ATOMICS_SOURCE), None)
            .expect("the probe compiles");
        let function = library
            .newFunctionWithName(&NSString::from_str("probe"))
            .expect("the probe");
        let pipeline = gpu
            .device
            .newComputePipelineStateWithFunction_error(&function)
            .expect("the probe's pipeline");
        let width = 256usize;
        let groups = 64usize;
        let n = width * groups;
        let words = shared_buffer(&gpu.device, &[0u32; 4]);
        let out = shared_buffer(&gpu.device, &vec![0u32; 6 * n]);
        let n_buffer = shared_buffer(&gpu.device, &[n as u32]);
        let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
        let encoder = command_buffer
            .computeCommandEncoder()
            .expect("a compute encoder");
        encoder.setComputePipelineState(&pipeline);
        // SAFETY: the command buffer retains the buffers until it
        // completes; offsets 0, indices below 31, and the kernel touches
        // words 0 to 2 of the first, 6n of the second and 1 of the third.
        unsafe {
            encoder.setBuffer_offset_atIndex(Some(&words), 0, 0);
            encoder.setBuffer_offset_atIndex(Some(&out), 0, 1);
            encoder.setBuffer_offset_atIndex(Some(&n_buffer), 0, 2);
        }
        encoder.dispatchThreadgroups_threadsPerThreadgroup(
            MTLSize {
                width: groups,
                height: 1,
                depth: 1,
            },
            MTLSize {
                width,
                height: 1,
                depth: 1,
            },
        );
        encoder.endEncoding();
        commit_and_wait(&command_buffer).expect("the probe completes");
        let w = read_words(&words, 3);
        let o = read_words(&out, 6 * n);
        let value = |id: usize| ((id as u32 % 3) << 30) | id as u32;
        assert_eq!(w[0], n as u32, "fetch-add total");
        let mut adds: Vec<u32> = o[..n].to_vec();
        adds.sort_unstable();
        assert!(
            adds.iter().enumerate().all(|(i, &v)| v == i as u32),
            "fetch-add returned each earlier value once"
        );
        let max = (0..n).map(value).max().unwrap();
        assert_eq!(w[1], max, "fetch-max keeps the unsigned maximum");
        assert!(
            o[n..2 * n]
                .iter()
                .all(|&old| old == 0 || (0..n).any(|id| value(id) == old)),
            "fetch-max returned a value some thread stored"
        );
        assert!(o[n..2 * n].iter().all(|&old| old <= max));
        let mut handed: Vec<u32> = o[2 * n..3 * n].to_vec();
        handed.push(w[2]);
        handed.sort_unstable();
        assert!(
            handed.iter().enumerate().all(|(i, &v)| v == i as u32),
            "exchange handed each value on once"
        );
        for g in 0..groups {
            assert_eq!(
                o[3 * n + g],
                width as u32,
                "threadgroup fetch-add, group {g}"
            );
            let group_max = (g * width..(g + 1) * width).map(value).max().unwrap();
            assert_eq!(o[4 * n + g], group_max, "threadgroup fetch-max, group {g}");
            let mut before: Vec<u32> = o[5 * n + g * width..5 * n + (g + 1) * width].to_vec();
            before.sort_unstable();
            assert!(before.iter().enumerate().all(|(i, &v)| v == i as u32));
        }
        println!("atomics: fetch-add, fetch-max, exchange, store and load behave");
    }

    /// One pass of the look-back scatter alone (init and scatter) against
    /// the model on every configuration and digit, with the default and a
    /// zero re-read limit and, in the test variant, with withheld and
    /// partly posted blocks: the destination, guards included, equals the
    /// first version's, the pass's status array equals
    /// `model::lookback_final_status`, and the other array is zeroed.
    fn lookback_pass_case(gpu: &Gpu, configs: &[(usize, usize)], order: PostOrder) {
        lookback_pass_case_with(gpu, configs, order, WriteOut::Direct);
    }

    /// As `lookback_pass_case`, with the scatter's write-out `write`.
    fn lookback_pass_case_with(
        gpu: &Gpu,
        configs: &[(usize, usize)],
        order: PostOrder,
        write: WriteOut,
    ) {
        for (c, &(block_size, count)) in configs.iter().enumerate() {
            let blocks = block_count(count, block_size);
            let patterns: Vec<(&str, Option<Vec<u32>>)> = vec![
                ("no faults, measured kernel", None),
                ("no faults, test variant", Some(vec![0; blocks])),
                (
                    "every 3rd withheld",
                    Some(
                        (0..blocks)
                            .map(|b| if b % 3 == 1 { FAULT_WITHHOLD } else { 0 })
                            .collect(),
                    ),
                ),
                (
                    "first withheld, every 2nd digit 0 only",
                    Some(
                        (0..blocks)
                            .map(|b| match b {
                                0 => FAULT_WITHHOLD,
                                b if b % 2 == 0 => FAULT_DIGIT0_ONLY,
                                _ => 0,
                            })
                            .collect(),
                    ),
                ),
            ];
            for (name, faults) in patterns {
                for rereads in [LookBackOptions::DEFAULT_REREADS, 0] {
                    let options = LookBackOptions {
                        rereads,
                        order,
                        write,
                    };
                    let test = TestOptions {
                        faults: faults.clone(),
                        delay: 0,
                    };
                    let sorter = with_test_options(&gpu.device, block_size, count, options, &test)
                        .expect("a sorter");
                    for (d, digit) in digits().into_iter().enumerate() {
                        let seed = 0x6c6f_6f6b ^ ((c as u64) << 8) ^ d as u64;
                        autoreleasepool(|_| {
                            let what = format!(
                                "block size {block_size}, count {count}, {digit:?}, {name}, rereads {rereads}, {order:?}, {write:?}"
                            );
                            let flags = faults.clone().unwrap_or_default();
                            let pass = PassCase {
                                count,
                                digit,
                                seed,
                                faults: &flags,
                                rereads,
                            };
                            one_lookback_pass(gpu, &sorter, &what, &pass);
                        });
                    }
                }
            }
        }
    }

    /// One pass of `lookback_pass_case`.
    struct PassCase<'a> {
        count: usize,
        digit: Digit,
        seed: u64,
        faults: &'a [u32],
        rereads: u32,
    }

    fn one_lookback_pass(gpu: &Gpu, sorter: &MetalSorter, what: &str, pass: &PassCase) {
        let &PassCase {
            count,
            digit,
            seed,
            faults,
            rereads,
        } = pass;
        let block_size = sorter.block_size();
        let blocks = block_count(count, block_size);
        let src = random_keys(count + GUARDS, seed);
        let dst = random_keys(count + GUARDS, !seed);
        let mut table = vec![0u32; blocks * RADIX];
        model::count(&src[..count], digit, block_size, &mut table);
        model::scan(&mut table, blocks);
        let mut expected = dst.clone();
        model::scatter(
            &src[..count],
            &mut expected[..count],
            digit,
            block_size,
            &table,
        );
        let hist = model::histograms(&src[..count], SortedBits::new(digit.shift).unwrap());
        let starts = model::digit_starts(&hist[0]);
        // The pass's array zeroed, the other full of a word the pass must
        // overwrite, and one untouched row after both.
        let mut status = vec![0u32; blocks * RADIX];
        status.extend(vec![UNTOUCHED; blocks * RADIX]);
        status.extend([UNTOUCHED; RADIX]);
        let src_buffer = shared_buffer(&gpu.device, &src);
        let dst_buffer = shared_buffer(&gpu.device, &dst);
        let starts_buffer = shared_buffer(&gpu.device, &starts);
        let status_buffer = shared_buffer(&gpu.device, &status);
        let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
        sorter.encode_lookback_pass(
            &command_buffer,
            &src_buffer,
            &dst_buffer,
            count,
            digit,
            &starts_buffer,
            &status_buffer,
        );
        if let Err(e) = commit_and_wait(&command_buffer) {
            panic!("{what}: {e}");
        }
        let mut actual = vec![0u64; dst.len()];
        // SAFETY: made by `shared_buffer`; its command buffer completed.
        unsafe { read_shared(&dst_buffer, &mut actual) };
        if let Some(i) = (0..actual.len()).find(|&i| actual[i] != expected[i]) {
            panic!(
                "{what}: entry {i} is {:#x}, the first version's is {:#x}",
                actual[i], expected[i]
            );
        }
        let words = read_words(&status_buffer, status.len());
        let mut expected_status =
            model::lookback_final_status(&src[..count], digit, block_size, faults);
        expected_status.extend(vec![0u32; blocks * RADIX]);
        expected_status.extend([UNTOUCHED; RADIX]);
        if let Some(i) = (0..words.len()).find(|&i| words[i] != expected_status[i]) {
            panic!(
                "{what}: status word {i} is {:#x}, the model's is {:#x}",
                words[i], expected_status[i]
            );
        }
        // SAFETY: the sorter's only command buffer has completed.
        let counters = unsafe { sorter.lookback_counters() }.expect("look-back counters");
        lookback::check_counters(what, &counters, faults, 1, rereads);
    }

    /// The look-back path's four required tests (design/004): forced
    /// fallback, withheld posts, delayed blocks, and repetitions.
    mod lookback {
        use super::{GUARDS, Gpu, random_keys};
        use objc2::rc::autoreleasepool;
        use objc2_metal::MTLCommandQueue;
        use spinext_sort::metal::testing::{
            Hooks, TestOptions, commit_and_wait, read_shared, shared_buffer, with_test_options,
        };
        use spinext_sort::metal::{
            IndirectCount, LookBackOptions, MetalSorter, Path as SortPath, PostOrder, WriteOut,
        };
        use spinext_sort::model::{
            FAULT_DELAY, FAULT_DELAY_PARTIAL, FAULT_DIGIT0_ONLY, FAULT_WITHHOLD, LookBackCounters,
            block_count,
        };
        use spinext_sort::suite::{self, Distribution, Rng};
        use spinext_sort::{ResultBuffer, SortedBits, sort_reference};

        /// The blocks that post at most part of their words and are not
        /// the last, each of which a fallback must post for in every pass.
        fn unposted_not_last(faults: &[u32], blocks: usize) -> u64 {
            faults[..blocks.saturating_sub(1).min(faults.len())]
                .iter()
                .filter(|&&f| f & (FAULT_WITHHOLD | FAULT_DIGIT0_ONLY) != 0)
                .count() as u64
        }

        /// What holds whatever the interleaving: no mismatched post,
        /// every fallback completed, and in the test variant (`faults`
        /// not empty) at least one insertion per unposted block per pass,
        /// and at most `rereads` re-reads of each word whose first read
        /// found it not posted.
        pub fn check_counters(
            what: &str,
            c: &LookBackCounters,
            faults: &[u32],
            passes: u64,
            rereads: u32,
        ) {
            assert_eq!(c.mismatches, 0, "{what}: {c:?}");
            assert_eq!(c.started, c.completed, "{what}: {c:?}");
            assert!(c.insertions <= c.completed * 256, "{what}: {c:?}");
            if !faults.is_empty() {
                let blocks = faults.len();
                assert!(
                    c.insertions >= passes * unposted_not_last(faults, blocks),
                    "{what}: fewer insertions than unposted blocks: {c:?}"
                );
                assert!(c.insertions <= c.exhausted, "{what}: {c:?}");
                assert_eq!(
                    c.started == 0,
                    c.exhausted == 0,
                    "{what}: fallbacks without exhausted words: {c:?}"
                );
                assert!(
                    c.rereads <= u64::from(rereads) * c.waits,
                    "{what}: more re-reads than the limit allows: {c:?}"
                );
                assert!(
                    c.rereads >= u64::from(rereads) * c.exhausted,
                    "{what}: a word given up before the limit: {c:?}"
                );
            }
        }

        /// Sorts `keys` on `lo` with `sorter`, directly or with the count
        /// read on the GPU, and checks the result against the oracle byte
        /// for byte, keys after the count included: `A` holds `keys` and
        /// then `GUARDS` random keys, `B` random keys throughout, and both
        /// buffers' keys from the count on must be unchanged. Returns the
        /// counters. Mutation checked: `lb_scatter` writing `dst[p.count]`
        /// from block 0's thread 0 when the count is above 2^20 fails
        /// `lookback_forced_fallback` here (B after the count).
        fn sort_checked(
            gpu: &Gpu,
            sorter: &MetalSorter,
            what: &str,
            keys: &[u64],
            expected: &[u64],
            lo: u32,
            indirect: bool,
        ) -> LookBackCounters {
            autoreleasepool(|_| {
                let count = keys.len();
                let seed = 0x6775_6172 ^ count as u64;
                let mut a = keys.to_vec();
                a.extend(random_keys(GUARDS, seed));
                let b = random_keys(count + GUARDS, !seed);
                let a_buffer = shared_buffer(&gpu.device, &a);
                let b_buffer = shared_buffer(&gpu.device, &b);
                let count_buffer = shared_buffer(&gpu.device, &[count as u32]);
                let command_buffer = gpu.queue.commandBuffer().expect("a command buffer");
                let result = if indirect {
                    sorter.sort_indirect(
                        &command_buffer,
                        &a_buffer,
                        &b_buffer,
                        IndirectCount {
                            buffer: &count_buffer,
                            offset: 0,
                            max_count: count,
                        },
                        lo,
                    )
                } else {
                    sorter.sort(&command_buffer, &a_buffer, &b_buffer, count, lo)
                }
                .expect("a sort");
                if let Err(e) = commit_and_wait(&command_buffer) {
                    panic!("{what}: {e}");
                }
                assert_eq!(
                    result,
                    SortedBits::new(lo).unwrap().result_buffer(),
                    "{what}"
                );
                let read_keys = |buffer| {
                    let mut out = vec![0u64; count + GUARDS];
                    // SAFETY: made by `shared_buffer`; its command buffer
                    // completed.
                    unsafe { read_shared(buffer, &mut out) };
                    out
                };
                let (a_after, b_after) = (read_keys(&a_buffer), read_keys(&b_buffer));
                let out = match result {
                    ResultBuffer::A => &a_after,
                    ResultBuffer::B => &b_after,
                };
                if let Some(i) = (0..count).find(|&i| out[i] != expected[i]) {
                    panic!(
                        "{what}: key {i} is {:#x}, the oracle's is {:#x}",
                        out[i], expected[i]
                    );
                }
                for (name, after, before) in [("A", &a_after, &a), ("B", &b_after, &b)] {
                    if let Some(i) = (count..count + GUARDS).find(|&i| after[i] != before[i]) {
                        panic!(
                            "{what}: {name}'s key {i}, after the count, is {:#x}, was {:#x}",
                            after[i], before[i]
                        );
                    }
                }
                // SAFETY: the sorter's only command buffer has completed.
                unsafe { sorter.lookback_counters() }.expect("look-back counters")
            })
        }

        fn keys_and_expected(
            distribution: Distribution,
            n: usize,
            lo: u32,
            seed: u64,
        ) -> (Vec<u64>, Vec<u64>) {
            let keys = suite::generate(distribution, n, lo, seed);
            let mut expected = keys.clone();
            sort_reference(&mut expected, lo);
            (keys, expected)
        }

        /// The re-read limit at zero, so that every look-back that meets a
        /// word not posted falls back at once: the measured kernel at
        /// several sizes and block sizes, both forms; and the test variant
        /// with withheld blocks, where the re-read count must be zero.
        pub fn forced(gpu: &Gpu, plan: &Plan) {
            let options = LookBackOptions {
                rereads: 0,
                order: plan.order,
                write: plan.write,
            };
            let mut total = LookBackCounters::default();
            for &(block_size, n) in plan.forced {
                let sorter =
                    MetalSorter::new(&gpu.device, block_size, n, SortPath::LookBack(options))
                        .expect("a sorter");
                for lo in [0, 28] {
                    let (keys, expected) =
                        keys_and_expected(Distribution::Uniform, n, lo, 0x666f_7263 ^ n as u64);
                    for indirect in [false, true] {
                        let what = format!(
                            "forced, {}: block {block_size}, {n} keys, lo {lo}, indirect {indirect}",
                            plan.name
                        );
                        let c = sort_checked(gpu, &sorter, &what, &keys, &expected, lo, indirect);
                        println!("{what}: {c:?}");
                        check_counters(&what, &c, &[], 0, 0);
                        // The measured kernel counts no re-reads at any
                        // limit, so this holds whatever limit it was
                        // compiled with; `kernel_source_define_lines` (in
                        // `src/metal.rs`) checks that the limit of 0
                        // reaches its source, and `total.started` below
                        // that it falls back.
                        assert_eq!(
                            c.rereads, 0,
                            "{what}: the measured kernel counts no re-reads"
                        );
                        total.add(&c);
                    }
                }
            }
            println!("forced, {}, measured kernel, total: {total:?}", plan.name);
            assert!(
                total.started > 0,
                "forced, {}: no fallback in any sort by the measured kernel at a re-read \
                 limit of 0 (an aggregate over every configuration, not a per-sort \
                 requirement): {total:?}",
                plan.name
            );

            for &(block_size, n) in plan.forced_withheld {
                let blocks = block_count(n, block_size);
                let faults: Vec<u32> = (0..blocks)
                    .map(|b| {
                        if b == 0 || b % 5 == 3 {
                            FAULT_WITHHOLD
                        } else {
                            0
                        }
                    })
                    .collect();
                let options = LookBackOptions {
                    rereads: 0,
                    order: plan.order,
                    write: plan.write,
                };
                let test = TestOptions {
                    faults: Some(faults.clone()),
                    delay: 0,
                };
                let sorter = with_test_options(&gpu.device, block_size, n, options, &test)
                    .expect("a sorter");
                for lo in [0, 28] {
                    let passes = u64::from(SortedBits::new(lo).unwrap().passes());
                    let (keys, expected) =
                        keys_and_expected(Distribution::SpinelLike, n, lo, 0x6677 ^ n as u64);
                    let what = format!(
                        "forced, withheld, {}: block {block_size}, {n} keys, lo {lo}",
                        plan.name
                    );
                    let c = sort_checked(gpu, &sorter, &what, &keys, &expected, lo, false);
                    println!("{what}: {c:?}");
                    check_counters(&what, &c, &faults, passes, 0);
                    assert_eq!(c.rereads, 0, "{what}: a re-read with the limit at zero");
                    assert!(c.exhausted > 0, "{what}: {c:?}");
                }
            }
        }

        /// Fault patterns for `blocks` blocks: every k-th withheld for two
        /// k, a seeded random set, the first, and every third posting
        /// digit 0 only.
        fn withheld_patterns(blocks: usize, seed: u64) -> Vec<(String, Vec<u32>)> {
            let mut rng = Rng::new(seed);
            let mut out = Vec::new();
            for k in [2, 7] {
                out.push((
                    format!("every k-th withheld, k = {k}"),
                    (0..blocks)
                        .map(|b| if b % k == k - 1 { FAULT_WITHHOLD } else { 0 })
                        .collect(),
                ));
            }
            out.push((
                "random set withheld".to_owned(),
                (0..blocks)
                    .map(|_| if rng.below(5) == 0 { FAULT_WITHHOLD } else { 0 })
                    .collect(),
            ));
            out.push((
                "first withheld".to_owned(),
                (0..blocks)
                    .map(|b| if b == 0 { FAULT_WITHHOLD } else { 0 })
                    .collect(),
            ));
            out.push((
                "every 3rd digit 0 only".to_owned(),
                (0..blocks)
                    .map(|b| if b % 3 == 0 { FAULT_DIGIT0_ONLY } else { 0 })
                    .collect(),
            ));
            out
        }

        /// Chosen blocks post nothing (or digit 0 only), so their
        /// successors must fall back: whole sorts, both forms, against the
        /// oracle, with the counters showing at least one insertion per
        /// unposted block per pass.
        pub fn withheld(gpu: &Gpu, plan: &Plan) {
            for &(block_size, n) in plan.withheld {
                let blocks = block_count(n, block_size);
                for (name, faults) in withheld_patterns(blocks, 0x7769 ^ n as u64) {
                    let options = LookBackOptions {
                        rereads: LookBackOptions::DEFAULT_REREADS,
                        order: plan.order,
                        write: plan.write,
                    };
                    let test = TestOptions {
                        faults: Some(faults.clone()),
                        delay: 0,
                    };
                    let sorter = with_test_options(&gpu.device, block_size, n, options, &test)
                        .expect("a sorter");
                    for (lo, distribution) in [
                        (0, Distribution::Uniform),
                        (28, Distribution::SpinelLike),
                        (63, Distribution::Uniform),
                    ] {
                        let passes = u64::from(SortedBits::new(lo).unwrap().passes());
                        let (keys, expected) = keys_and_expected(
                            distribution,
                            n,
                            lo,
                            0x7769_7468 ^ n as u64 ^ u64::from(lo),
                        );
                        for indirect in [false, true] {
                            let what = format!(
                                "withheld, {}, {name}: block {block_size}, {n} keys, lo {lo}, indirect {indirect}",
                                plan.name
                            );
                            let c =
                                sort_checked(gpu, &sorter, &what, &keys, &expected, lo, indirect);
                            println!("{what}: {c:?}");
                            check_counters(
                                &what,
                                &c,
                                &faults,
                                passes,
                                LookBackOptions::DEFAULT_REREADS,
                            );
                        }
                    }
                }
            }
        }

        /// A bounded busy loop before chosen blocks post (all their words,
        /// or every word but digit 0's), so that fallbacks race with the
        /// real posts: sorts against the oracle; the counters are reported,
        /// and must show no mismatch and every fallback completed. The
        /// test variant counts the block-passes whose busy loop ran
        /// (`delays`), which must be one per delayed block per pass; and
        /// over the whole test some block must find its words already
        /// posted by a fallback. Mutation checked: `lb_delay` returning at
        /// once (no iterations) fails the `delays` assertion.
        pub fn delayed(gpu: &Gpu, plan: &Plan) {
            let mut total = LookBackCounters::default();
            for &(block_size, n) in plan.delayed {
                let blocks = block_count(n, block_size);
                let mut rng = Rng::new(0x646c ^ n as u64);
                let patterns: Vec<(&str, Vec<u32>)> = vec![
                    (
                        "every 3rd delayed",
                        (0..blocks)
                            .map(|b| if b % 3 == 0 { FAULT_DELAY } else { 0 })
                            .collect(),
                    ),
                    (
                        "random set delayed, partly",
                        (0..blocks)
                            .map(|_| match rng.below(4) {
                                0 => FAULT_DELAY,
                                1 => FAULT_DELAY_PARTIAL,
                                _ => 0,
                            })
                            .collect(),
                    ),
                    (
                        "first delayed",
                        (0..blocks)
                            .map(|b| if b == 0 { FAULT_DELAY } else { 0 })
                            .collect(),
                    ),
                ];
                for (name, faults) in patterns {
                    let delayed_blocks = faults
                        .iter()
                        .filter(|&&f| f & (FAULT_DELAY | FAULT_DELAY_PARTIAL) != 0)
                        .count() as u64;
                    assert!(delayed_blocks > 0, "{name}: no delayed block");
                    for (rereads, delay) in [
                        (0, 2000),
                        (2, 20_000),
                        (LookBackOptions::DEFAULT_REREADS, 100_000),
                    ] {
                        let options = LookBackOptions {
                            rereads,
                            order: plan.order,
                            write: plan.write,
                        };
                        let test = TestOptions {
                            faults: Some(faults.clone()),
                            delay,
                        };
                        let sorter = with_test_options(&gpu.device, block_size, n, options, &test)
                            .expect("a sorter");
                        for lo in [0, 28] {
                            let passes = u64::from(SortedBits::new(lo).unwrap().passes());
                            let (keys, expected) = keys_and_expected(
                                Distribution::Uniform,
                                n,
                                lo,
                                0x6465_6c61 ^ n as u64 ^ u64::from(lo),
                            );
                            let what = format!(
                                "delayed, {}, {name}: block {block_size}, {n} keys, lo {lo}, rereads {rereads}, delay {delay}",
                                plan.name
                            );
                            let c = sort_checked(gpu, &sorter, &what, &keys, &expected, lo, false);
                            println!("{what}: {c:?}");
                            check_counters(&what, &c, &faults, passes, rereads);
                            assert_eq!(
                                c.delays,
                                passes * delayed_blocks,
                                "{what}: one busy loop per delayed block and pass: {c:?}"
                            );
                            total.add(&c);
                        }
                    }
                }
            }
            println!("delayed, {}, total: {total:?}", plan.name);
            assert!(
                total.found_posted > 0,
                "delayed, {}: no block found its words posted by a fallback in any sort \
                 (an aggregate over every configuration, not a per-sort requirement): \
                 {total:?}",
                plan.name
            );
        }

        /// Many sorts by the measured kernel at 2^20 to 2^24 keys, both
        /// key distributions, two values of lo and the plan's block sizes,
        /// each against the oracle, with the counters reported per
        /// configuration.
        pub fn repetitions(gpu: &Gpu, plan: &Plan) {
            let mut total = LookBackCounters::default();
            let mut sorts = 0;
            for &(log2, reps) in plan.repetitions {
                let n = 1usize << log2;
                for &block_size in plan.repetition_blocks {
                    let options = LookBackOptions {
                        order: plan.order,
                        write: plan.write,
                        ..LookBackOptions::default()
                    };
                    let sorter =
                        MetalSorter::new(&gpu.device, block_size, n, SortPath::LookBack(options))
                            .expect("a sorter");
                    for lo in [0, 28] {
                        for distribution in [Distribution::Uniform, Distribution::SpinelLike] {
                            let (keys, expected) = keys_and_expected(
                                distribution,
                                n,
                                lo,
                                0x7265_7073 ^ n as u64 ^ u64::from(lo),
                            );
                            let mut config = LookBackCounters::default();
                            for rep in 0..reps {
                                let what = format!(
                                    "{}: 2^{log2} {} keys, block {block_size}, lo {lo}, repeat {rep}",
                                    plan.name,
                                    distribution.name()
                                );
                                let c = sort_checked(
                                    gpu,
                                    &sorter,
                                    &what,
                                    &keys,
                                    &expected,
                                    lo,
                                    rep % 2 == 1,
                                );
                                check_counters(&what, &c, &[], 0, LookBackOptions::DEFAULT_REREADS);
                                config.add(&c);
                                sorts += 1;
                            }
                            println!(
                                "repetitions, {}: 2^{log2} {} keys, block {block_size}, lo {lo}, {reps} sorts: {config:?}",
                                plan.name,
                                distribution.name()
                            );
                            total.add(&config);
                        }
                    }
                }
            }
            println!("repetitions, {}: {sorts} sorts, total {total:?}", plan.name);
        }

        /// What one variant of the look-back path runs design/004's four
        /// tests with: its order, and the block sizes and key counts of
        /// each test.
        pub struct Plan {
            pub name: &'static str,
            pub order: PostOrder,
            pub write: WriteOut,
            /// (block size, keys) of the forced fallback on the measured
            /// kernel, both forms.
            pub forced: &'static [(usize, usize)],
            /// (block size, keys) of the forced fallback with withheld
            /// blocks.
            pub forced_withheld: &'static [(usize, usize)],
            pub withheld: &'static [(usize, usize)],
            pub delayed: &'static [(usize, usize)],
            /// (log2 of the keys, sorts per configuration).
            pub repetitions: &'static [(u32, usize)],
            pub repetition_blocks: &'static [usize],
        }

        /// The look-back path as first built: blocks of at most 1024,
        /// rank then post.
        pub const TODAY: Plan = Plan {
            name: "rank then post",
            order: PostOrder::RankThenPost,
            write: WriteOut::Direct,
            forced: &[
                (7, 20_000),
                (256, 1 << 16),
                (1024, (1 << 20) + 3),
                (256, 1 << 20),
            ],
            forced_withheld: &[(7, 5000), (256, 1 << 16), (1024, 1 << 18)],
            withheld: &[(7, 3001), (256, (1 << 16) + 77), (1024, 1 << 18)],
            delayed: &[(32, 1 << 14), (256, 1 << 18), (1024, 1 << 18)],
            repetitions: &[(20, 6), (22, 3), (24, 2)],
            repetition_blocks: &[256, 1024],
        };

        /// Blocks of 2048 to 8192 keys, rank then post.
        pub const LARGE: Plan = Plan {
            name: "large blocks",
            order: PostOrder::RankThenPost,
            write: WriteOut::Direct,
            forced: &[
                (2048, (1 << 18) + 5),
                (4096, 1 << 20),
                (8192, (1 << 20) + 3),
            ],
            forced_withheld: &[(2048, 1 << 16), (8192, (1 << 18) + 1)],
            withheld: &[(2048, (1 << 16) + 77), (4096, 1 << 18), (8192, 1 << 18)],
            delayed: &[(2048, 1 << 16), (8192, 1 << 18)],
            repetitions: &[(20, 4), (22, 2), (24, 1)],
            repetition_blocks: &[2048, 4096, 8192],
        };

        /// Count first, rank, then post.
        pub const COUNT_FIRST: Plan = Plan {
            name: "count, rank, post",
            order: PostOrder::CountRankPost,
            write: WriteOut::Direct,
            forced: &[
                (7, 20_000),
                (256, 1 << 16),
                (1024, (1 << 20) + 3),
                (8192, 1 << 20),
            ],
            forced_withheld: &[(7, 5000), (1024, 1 << 18), (8192, 1 << 18)],
            withheld: &[(7, 3001), (256, (1 << 16) + 77), (8192, 1 << 18)],
            delayed: &[(32, 1 << 14), (1024, 1 << 18), (4096, 1 << 18)],
            repetitions: &[(20, 4), (22, 2), (24, 1)],
            repetition_blocks: &[256, 1024, 8192],
        };

        /// Count and post first, then rank.
        pub const POST_FIRST: Plan = Plan {
            name: "count, post, rank",
            order: PostOrder::CountPostRank,
            ..COUNT_FIRST
        };

        /// Rank then post, the block staged in threadgroup memory before
        /// the walk and written out in local order: blocks of 7 to 1280
        /// keys (the largest tested size that fits beside shader
        /// validation's threadgroup memory; 1280 takes 5 rounds); last
        /// blocks of 1 to 5 keys.
        pub const STAGED: Plan = Plan {
            name: "rank then post, staged",
            order: PostOrder::RankThenPost,
            write: WriteOut::Staged,
            forced: &[
                (7, 20_000),
                (256, 1 << 16),
                (1024, (1 << 20) + 3),
                (1280, (1 << 18) + 5),
            ],
            forced_withheld: &[(7, 5000), (1024, 1 << 18), (1280, (1 << 16) + 1)],
            withheld: &[(7, 3001), (256, (1 << 16) + 77), (1280, (1 << 16) + 77)],
            delayed: &[(32, 1 << 14), (1024, 1 << 18), (1280, 1 << 16)],
            repetitions: &[(20, 4), (22, 2), (24, 1)],
            repetition_blocks: &[256, 1024, 1280],
        };

        /// Count, post, then rank, staged.
        pub const STAGED_POST_FIRST: Plan = Plan {
            name: "count, post, rank, staged",
            order: PostOrder::CountPostRank,
            ..STAGED
        };
    }
}
