// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU test harness, shared by the `gpu*.rs` test files (`gpu.rs`
//! describes it and tests it): each case runs in a child process under
//! Metal's validation layers, with a timeout, up to [`CHILDREN`] at once
//! within one test binary (or alone, for a case that must be: see
//! [`Share`]), and only when `SPINEXT_REQUIRE_METAL=1` is set (D-21,
//! D-97).

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use std::env;
use std::fmt;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub const CASE_VAR: &str = "SPINEXT_METAL_GPU_CASE";
pub const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
pub const PASSED: &str = "SPINEXT-METAL GPU CASE PASSED";
pub const NO_DEVICE: &str = "SPINEXT-METAL GPU CASE FOUND NO METAL DEVICE";
/// The child prints this, the case and the error's text when a command
/// buffer does not complete.
pub const COMMAND_BUFFER_ERROR: &str = "SPINEXT-METAL GPU CASE COMMAND BUFFER ERROR";

/// The most children that run at once in one test binary. The cases are
/// latency-bound: a child mostly waits for its command buffers, so a few
/// at once use the GPU and the CPU that one leaves idle.
pub const CHILDREN: usize = 4;

/// How a case's child shares the GPU with the other children of its
/// test binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Share {
    /// Beside up to [`CHILDREN`] - 1 others.
    Shared,
    /// Alone: no other child runs while it does. For a case whose result
    /// another child's GPU work could change: one that compares GPU times,
    /// or the harness's own self-tests, which provoke a timeout or a
    /// fault and must see their own.
    Alone,
}

/// The children running now, as a count of [`CHILDREN`] places: a shared
/// child holds one, a child alone holds them all.
struct GateState {
    held: usize,
    /// Children waiting to run alone. While one waits, no shared child
    /// starts, so that it runs once those running end.
    alone_waiting: usize,
}

/// The gate every child passes: a counting semaphore over [`CHILDREN`]
/// places, std only.
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

static GATE: Gate = Gate {
    state: Mutex::new(GateState {
        held: 0,
        alone_waiting: 0,
    }),
    changed: Condvar::new(),
};

/// The places a child holds; given back when dropped, also when the test
/// panics.
struct Pass {
    places: usize,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, guard: MutexGuard<'a, GateState>) -> MutexGuard<'a, GateState> {
        self.changed
            .wait(guard)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the places `share` needs and takes them.
    fn enter(&self, share: Share) -> Pass {
        let mut s = self.lock();
        match share {
            Share::Shared => {
                while s.held >= CHILDREN || s.alone_waiting > 0 {
                    s = self.wait(s);
                }
                s.held += 1;
                Pass { places: 1 }
            }
            Share::Alone => {
                s.alone_waiting += 1;
                while s.held > 0 {
                    s = self.wait(s);
                }
                s.alone_waiting -= 1;
                s.held = CHILDREN;
                Pass { places: CHILDREN }
            }
        }
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        let mut s = GATE.lock();
        s.held -= self.places;
        drop(s);
        GATE.changed.notify_all();
    }
}

pub const SMALL: Duration = Duration::from_secs(60);
/// The timeout of the case whose kernel outlasts it.
pub const SHORT: Duration = Duration::from_secs(2);

pub fn require_metal() -> bool {
    env::var(REQUIRE_VAR).is_ok_and(|v| v == "1")
}

pub fn no_metal(case: &str, why: &str) {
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
pub fn is_validation_message(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    (lower.contains("validation") && !lower.contains("validation enabled"))
        || lower.contains("failed assertion")
        || lower.contains("invalid device")
        || lower.contains("executing kernel function")
        || lower.contains("trap hit in kernel function")
}

pub fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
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
pub enum Fault {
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
pub struct Failure {
    pub case: String,
    pub faults: Vec<Fault>,
    pub output: String,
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
pub enum Validation {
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
pub enum Ran {
    Passed,
    Skipped,
}

/// Runs `case` in a child under validation, beside other children, and
/// returns every fault found.
pub fn run_case(case: &str, timeout: Duration, validation: Validation) -> Result<Ran, Failure> {
    run_case_shared(case, timeout, validation, Share::Shared)
}

/// Runs `case` in a child under validation, sharing the GPU as `share`
/// says, and returns every fault found. The timeout counts from the
/// child's start, after the wait for its turn.
pub fn run_case_shared(
    case: &str,
    timeout: Duration,
    validation: Validation,
    share: Share,
) -> Result<Ran, Failure> {
    if !require_metal() {
        eprintln!("GPU case {case} skipped: set {REQUIRE_VAR}=1 to run it");
        return Ok(Ran::Skipped);
    }
    let _turn = GATE.enter(share);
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

/// Runs `case` beside other children and fails the test if it does not
/// pass.
pub fn run_in_child(case: &str, timeout: Duration) {
    if let Err(failure) = run_case(case, timeout, Validation::Full) {
        panic!("{failure}");
    }
}

/// Runs `case` with no other child running and fails the test if it does
/// not pass: for a case whose result another child's GPU work could
/// change ([`Share::Alone`]).
pub fn run_alone(case: &str, timeout: Duration) {
    if let Err(failure) = run_case_shared(case, timeout, Validation::Full, Share::Alone) {
        panic!("{failure}");
    }
}

/// Runs the faulty `case`, alone ([`Share::Alone`]: a harness self-test
/// must see the fault it provokes and no other child's), and fails the
/// test unless the harness reports a fault of `kind` with the case named.
pub fn expect_fault(case: &str, timeout: Duration, validation: Validation, kind: &str) {
    match run_case_shared(case, timeout, validation, Share::Alone) {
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
