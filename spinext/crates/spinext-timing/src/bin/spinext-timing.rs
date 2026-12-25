// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `spinext-timing`, Spinext's timing harness (design/009).
//!
//! - `spinext-timing state`: prints the per-run machine state, one line
//!   `name: value` per item of `RunState::items` (which name no process
//!   but the harness), then `perflevel_counts (hw.perflevel0.logicalcpu
//!   P, hw.perflevel1.logicalcpu E): P E` and `core_map_counts: P p E e;
//!   equal to perflevel counts: BOOL`. Exits with status 1 if the counts
//!   differ.
//! - `spinext-timing profile`: applies the full thread profile (process
//!   activity, user-interactive QoS, the time-constraint policy for an
//!   8.33 ms period, a workgroup interval) on a thread that runs a bounded
//!   amount of work (6 frames of 8.33 ms, under 100 ms in all), reads each
//!   part back and prints it, then leaves each part and reads that back.
//!   It prints `core_map: ...`, `perflevel_counts (P E): ...` and
//!   `timebase: numer/denom`; then for each part three lines, `PART: ok`
//!   (or `PART: DIFFERS`), `  set: ...` and `  read back: ...`, the parts
//!   being, in order: `process activity`, `default QoS`, `default
//!   time-constraint policy`, `default extended policy`, `QoS`,
//!   `time-constraint policy`, `extended policy under time constraint
//!   (recorded, not set)`, `workgroup create`, `workgroup join`,
//!   `workgroup interval start and finish`, `workgroup membership while
//!   joined`, `workgroup leave`, `CPU at each frame's start and end`,
//!   `time-constraint policy after the frames`, `process P-core CPU time
//!   over the frames`, `standard policy (time constraint left)`, `process
//!   activity ended`; last `every part read back as set: BOOL`. Exits with
//!   status 1 if a part does not read back as set.
//! - `spinext-timing run --out DIR ...`: one run of the workloads
//!   (`spinext_timing::run` documents the arguments and files). Prints
//!   the run's number, its blocks and rows, each paced block's missed
//!   frames, and per scene the gap between paced and back-to-back frames
//!   in the directory's summary (`spinext_timing::run::gap_lines`); exits with status 1, writing nothing, if a frame's pixels
//!   differ from `cpu`'s (naming the block) or another error stops it,
//!   and with status 2 on bad arguments.
//! - `spinext-timing compare BIN_A BIN_B (--out DIR | --name NAME)
//!   [--runs N] [--timeout-s S] [--pause-s P] [--b-arg ARG]... [run's
//!   options]`,
//!   `spinext-timing compare --summarize DIR`, `spinext-timing compare
//!   --rejudge DIR` and `spinext-timing compare --export DIR [--to DEST]`
//!   (`spinext_timing::compare` documents the four): two builds' runs
//!   alternated as child processes, then `DIR/compare.tsv`; or that file
//!   alone from the directory's runs, after a line `compare: samples
//!   match` (or which differ, or why nothing was checked); or, after the
//!   same line, a finished comparison judged again by D-166's rule into
//!   `DIR/compare-d166.tsv`, `compare.tsv` untouched; or the small tables
//!   copied for a report. The first three print the table
//!   `spinext_timing::compare::report_lines` gives, the last each file
//!   written; each exits with status 1 on an error (a child that fails or
//!   passes its timeout, naming the run; an export refused; a table that
//!   would be overwritten) and 2 on bad arguments.
//! - `spinext-timing app --out DIR [--readback] [--timeout-s N] ...`
//!   (`app --help` prints its usage and exits 0): the
//!   same run in a window (`spinext_timing::run::parse_app_args`,
//!   `spinext_timing::window`), started as a foreground app by
//!   `open -n -W` on the bundle `spinext/scripts/make-app.sh` makes. It
//!   prints what `run` prints and, in the window, the readback, frontmost
//!   and occlusion items; exits with status 1 on an error or a readback
//!   that differs (after writing the run), 2 on bad arguments, and 3 when
//!   its watchdog's timeout (default 120 s) passes, whatever the event
//!   loop is doing.
//! - `spinext-timing demo [--scene NAME]` (`demo --help` prints its
//!   usage and exits 0): the interactive viewer of design/013
//!   (`spinext_timing::demo`), macOS only. Exits with status 1, before any
//!   window opens, when the first scene's file is missing or differs (a message
//!   naming the path, the expected SHA-256 and URL), or on an error; 2 on
//!   bad arguments; 0 on escape or the window's close.
//! - `spinext-timing flat-counts --out DIR [--scenes LIST]`
//!   (`spinext_timing::workloads::flat_counts`, macOS only): design/017's
//!   counts, CPU only; prints a line per scene and view and writes
//!   `DIR/counts.tsv` and `DIR/r.tsv`. Exits with status 1 when a bound
//!   is below an actual count, R's brute force and sweep disagree, or
//!   another error stops it, and 2 on bad arguments.
//! - `spinext-timing trace-summary DIR|FILE... [--out TSV]`,
//!   `spinext-timing trace-diff --a DIR... --b DIR... [--judged
//!   COMPARE.TSV] [--top N] [--out TSV]`, `spinext-timing symbol-diff
//!   BIN_A BIN_B` and `spinext-timing trace-cost`
//!   (`spinext_timing::trace`, design/021): what a traced `run` recorded,
//!   two builds' traces side by side, the function symbols one binary has
//!   and the other has not (nothing printed when none), and what a slice
//!   costs. Each exits with status 1 on an error and 2 on bad arguments.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use spinext_timing::profile::{
    self, ACTIVITY_USER_INTERACTIVE, Activity, Membership, PolicyReadback, QosClass,
    TimeConstraint, Workgroup,
};
use spinext_timing::state::{ReadOptions, RunState};
use spinext_timing::trace;
use spinext_timing::{Item, Unavailable};

/// The frame period the profile is set for: 120 Hz.
const PERIOD_NS: u64 = 8_333_333;
/// Frames the profile thread runs under the time-constraint policy.
const FRAMES: u32 = 6;
/// Dependent multiply-adds per frame (as `paced_cpu.rs`'s fixed loop).
const LOOP: u32 = 20_000;
/// The profile thread leaves the time-constraint policy once this much
/// time has passed, whatever the frame count.
const TIME_LIMIT: Duration = Duration::from_millis(80);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("state") => state(),
        Some("profile") => profile_cmd(),
        Some("run") => run_cmd(&args[1..]),
        Some("app") => app_cmd(&args[1..]),
        Some("compare") => compare_cmd(&args[1..]),
        Some("demo") => demo_cmd(&args[1..]),
        Some("flat-counts") => flat_counts_cmd(&args[1..]),
        #[cfg(feature = "app-blocks")]
        Some("app-counts") => app_counts_cmd(&args[1..]),
        Some("trace-summary") => trace_cmd("trace-summary", trace::summary::command(&args[1..])),
        Some("trace-diff") => trace_cmd("trace-diff", trace::diff::command(&args[1..])),
        Some("symbol-diff") => trace_cmd("symbol-diff", trace::symbols::command(&args[1..])),
        Some("trace-cost") => trace_cmd("trace-cost", trace::cost::command(&args[1..])),
        _ => {
            eprintln!(
                "usage: spinext-timing state | profile | run --out DIR [options] | app --out DIR \
                 [--readback] [--timeout-s N] [options] | compare BIN_A BIN_B (--out DIR | \
                 --name NAME) [--runs N] [--timeout-s S] [--pause-s P] [--b-arg ARG]... \
                 [options] | compare \
                 --summarize DIR | compare --rejudge DIR | compare --export DIR [--to DEST] | \
                 demo [--scene NAME] | \
                 flat-counts --out DIR [--scenes LIST] | trace-summary DIR|FILE... [--out TSV] | \
                 trace-diff --a DIR... --b DIR... [--judged COMPARE.TSV] [--top N] [--out TSV] | \
                 symbol-diff BIN_A BIN_B | trace-cost"
            );
            ExitCode::from(2)
        }
    }
}

fn run_cmd(args: &[String]) -> ExitCode {
    let parsed = match spinext_timing::run::parse_run_args(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("spinext-timing run: {e}");
            return ExitCode::from(2);
        }
    };
    match spinext_timing::run::execute(&parsed) {
        Ok(r) => {
            println!(
                "run {}: {} blocks, {} rows written to {}",
                r.run,
                r.blocks,
                r.samples,
                parsed.out.display()
            );
            for l in r.lines {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("spinext-timing run: stopped: {e}");
            ExitCode::FAILURE
        }
    }
}

fn compare_cmd(args: &[String]) -> ExitCode {
    use spinext_timing::compare::{self, CompareCmd};
    let cmd = match compare::parse_compare_args(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("spinext-timing compare: {e}");
            return ExitCode::from(2);
        }
    };
    let (written, result) = match &cmd {
        CompareCmd::Run(a) => (a.out.join("compare.tsv"), compare::execute(a)),
        CompareCmd::Summarize(d) | CompareCmd::Rejudge(d) => {
            let first = !d.join("compare.tsv").exists();
            match compare::check_samples(d) {
                Ok(line) => println!("compare: {line}"),
                Err(e) => {
                    eprintln!("spinext-timing compare: stopped: {e}");
                    return ExitCode::FAILURE;
                }
            }
            if matches!(cmd, CompareCmd::Rejudge(_)) {
                println!(
                    "compare: of a comparison started before D-166 (2026-12-24 15:22 PST) the \
                     verdicts of compare.tsv count, and those written now are for information"
                );
                (d.join(compare::REJUDGED), compare::rejudge_dir(d))
            } else {
                // A stopped comparison's first table: nothing else tells the
                // reader that the rule may be younger than the runs.
                if first {
                    println!(
                        "compare: judged by the rule of D-166 (2026-12-24 15:22 PST); of a \
                         comparison started before it the verdicts in the column verdict_d45 count"
                    );
                }
                (d.join("compare.tsv"), compare::summarize_dir(d))
            }
        }
        CompareCmd::Export { dir, dest } => {
            return match compare::export(dir, dest) {
                Ok(written) => {
                    for p in written {
                        println!("compare: {} written", p.display());
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("spinext-timing compare: export refused: {e}");
                    ExitCode::FAILURE
                }
            };
        }
    };
    match result {
        Ok(file) => {
            println!("compare: {} written", written.display());
            for l in compare::report_lines(&file) {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("spinext-timing compare: stopped: {e}");
            if let CompareCmd::Run(a) = &cmd {
                eprintln!(
                    "spinext-timing compare: the completed runs stay in {}; `compare --summarize` \
                     compares them",
                    a.out.display()
                );
            }
            ExitCode::FAILURE
        }
    }
}

fn flat_counts_cmd(args: &[String]) -> ExitCode {
    #[cfg(target_os = "macos")]
    let result = spinext_timing::workloads::flat_counts(args);
    #[cfg(not(target_os = "macos"))]
    let result: Result<Vec<String>, (u8, String)> = {
        let _ = args;
        Err((1, "flat-counts runs on macOS only".into()))
    };
    match result {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err((code, e)) => {
            eprintln!("spinext-timing flat-counts: {e}");
            ExitCode::from(code)
        }
    }
}

/// `app-counts`, with the feature `app-blocks`: as `flat-counts`.
#[cfg(feature = "app-blocks")]
fn app_counts_cmd(args: &[String]) -> ExitCode {
    #[cfg(target_os = "macos")]
    let result = spinext_timing::workloads::app_counts(args);
    #[cfg(not(target_os = "macos"))]
    let result: Result<Vec<String>, (u8, String)> = {
        let _ = args;
        Err((1, "app-counts runs on macOS only".into()))
    };
    match result {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err((code, e)) => {
            eprintln!("spinext-timing app-counts: {e}");
            ExitCode::from(code)
        }
    }
}

/// Prints what a subcommand of `spinext_timing::trace` gave.
fn trace_cmd(name: &str, result: trace::CmdResult) -> ExitCode {
    match result {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err((code, e)) => {
            eprintln!("spinext-timing {name}: {e}");
            ExitCode::from(code)
        }
    }
}

fn demo_cmd(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{}", spinext_timing::demo::HELP);
        return ExitCode::SUCCESS;
    }
    let parsed = match spinext_timing::demo::parse_demo_args(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("spinext-timing demo: {e}");
            return ExitCode::from(2);
        }
    };
    #[cfg(target_os = "macos")]
    let result = spinext_timing::demo::run(&parsed);
    #[cfg(not(target_os = "macos"))]
    let result: Result<(), String> = {
        let _ = parsed;
        Err("the demo runs on macOS only".into())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("spinext-timing demo: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `app --help`'s text.
const APP_HELP: &str = "\
usage: spinext-timing app --out DIR [--readback] [--timeout-s N] [run's options]

Runs one run in a window (design/009, \"The window\"): the paced full redraws
display-paced by a CAMetalDisplayLink at 120 Hz on a render thread and
presented (P1), the other blocks as `run` runs them. Start it as a foreground
app through Launch Services, on the bundle spinext/scripts/make-app.sh makes:

  open -n -W --stdout LOG --stderr LOG target/timing-app/SpinextTiming.app \\
      --args app --out DIR [options]

  --readback      the layer's framebufferOnly NO; the first presented frame read
                  back and compared with cpu's pixels, red and blue swapped
  --timeout-s N   exit after N seconds whatever happens (default 120)
  run's options   --profile v1|v2, --blocks LIST, --size WxH (the drawable's
                  size too), --tile, --period-ms, --samples, --paced-frames,
                  --warmup, --probe-factor, --busy-loop (spinext_timing::run)

Exit status: 0 done; 1 an error or a readback that differs; 2 bad arguments;
3 the timeout passed. `open -W` does not return it: read LOG and DIR/runs.tsv.
";

fn app_cmd(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{APP_HELP}");
        return ExitCode::SUCCESS;
    }
    let parsed = match spinext_timing::run::parse_app_args(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("spinext-timing app: {e}");
            return ExitCode::from(2);
        }
    };
    // The watchdog: the process exits after the timeout whatever the event
    // loop and the render thread are doing.
    let timeout = parsed.timeout;
    let watchdog = std::thread::Builder::new()
        .name("spinext-timing-watchdog".into())
        .spawn(move || {
            std::thread::sleep(timeout);
            eprintln!(
                "spinext-timing app: watchdog: {} s passed; exiting",
                timeout.as_secs()
            );
            std::process::exit(3);
        });
    if let Err(e) = watchdog {
        eprintln!("spinext-timing app: the watchdog: {e}");
        return ExitCode::FAILURE;
    }
    match spinext_timing::run::execute_app(&parsed) {
        Ok(r) => {
            println!(
                "app run {}: {} blocks, {} rows written to {}",
                r.run,
                r.blocks,
                r.samples,
                parsed.run.out.display()
            );
            for l in r.lines {
                println!("{l}");
            }
            if r.readback == Some(false) {
                eprintln!("spinext-timing app: the readback differs");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("spinext-timing app: stopped: {e}");
            ExitCode::FAILURE
        }
    }
}

fn show<T: std::fmt::Display>(item: &Item<T>) -> String {
    match item {
        Ok(v) => v.to_string(),
        Err(e) => e.to_string(),
    }
}

fn state() -> ExitCode {
    let s = RunState::read(&ReadOptions::default());
    for (k, v) in s.items() {
        println!("{k}: {v}");
    }
    let counts = profile::perflevel_counts();
    println!(
        "perflevel_counts (hw.perflevel0.logicalcpu P, hw.perflevel1.logicalcpu E): {}",
        show(&counts.clone().map(|(p, e)| format!("{p} {e}")))
    );
    match (&s.core_map, &counts) {
        (Ok(map), Ok(c)) => {
            let ok = map.counts() == *c;
            let (p, e) = map.counts();
            println!("core_map_counts: P {p} E {e}; equal to perflevel counts: {ok}");
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        _ => {
            println!("core_map_counts: not compared (an item is unavailable)");
            ExitCode::SUCCESS
        }
    }
}

/// One line of the profile report: what was set, what was read back, and
/// whether they agree.
struct Check {
    part: String,
    expected: String,
    read: String,
    ok: bool,
}

fn check(part: &str, expected: impl ToString, read: impl ToString, ok: bool) -> Check {
    Check {
        part: part.to_string(),
        expected: expected.to_string(),
        read: read.to_string(),
        ok,
    }
}

fn tc_show(r: &Item<PolicyReadback<TimeConstraint>>) -> String {
    match r {
        Ok(p) if p.is_default => format!("default ({})", p.value),
        Ok(p) => p.value.to_string(),
        Err(e) => e.to_string(),
    }
}

fn ts_show(r: &Item<PolicyReadback<bool>>) -> String {
    match r {
        Ok(p) => format!(
            "timeshare {}{}",
            p.value,
            if p.is_default { " (default)" } else { "" }
        ),
        Err(e) => e.to_string(),
    }
}

/// A fixed loop of `LOOP` dependent multiply-adds.
fn fixed_loop(seed: f64) -> f64 {
    let mut x = seed;
    for _ in 0..LOOP {
        x = std::hint::black_box(x * 1.000_000_1 + 0.000_000_1);
    }
    x
}

/// Per-frame observations on the profile thread.
struct Frame {
    cpu_start: Item<u32>,
    cpu_end: Item<u32>,
    start: Item<()>,
    finish: Item<()>,
}

fn profile_thread() -> Vec<Check> {
    let mut c = Vec::new();

    // Defaults, before anything is set.
    let qos0 = profile::qos_self();
    let tc0 = profile::time_constraint();
    let ts0 = profile::timeshare();
    c.push(check(
        "default QoS",
        "(as created)",
        show(&qos0),
        qos0.is_ok(),
    ));
    c.push(check(
        "default time-constraint policy",
        "default",
        tc_show(&tc0),
        matches!(tc0, Ok(p) if p.is_default),
    ));
    c.push(check(
        "default extended policy",
        "timeshare true",
        ts_show(&ts0),
        matches!(ts0, Ok(p) if p.value),
    ));

    // QoS.
    let set = profile::set_qos_self(QosClass::UserInteractive);
    let qos = profile::qos_self();
    c.push(check(
        "QoS",
        QosClass::UserInteractive,
        format!("{} (set: {})", show(&qos), show(&set.clone().map(|_| "ok"))),
        set.is_ok() && qos == Ok(QosClass::UserInteractive),
    ));

    // Time-constraint policy.
    let tb = match profile::timebase() {
        Ok(tb) => tb,
        Err(e) => {
            c.push(check("timebase", "mach_timebase_info", e, false));
            return c;
        }
    };
    let period = tb.ns_to_ticks(PERIOD_NS) as u32;
    let policy = TimeConstraint::for_period(period);
    let set = profile::set_time_constraint(&policy);
    let tc = profile::time_constraint();
    c.push(check(
        "time-constraint policy",
        policy,
        format!(
            "{} (set: {})",
            tc_show(&tc),
            show(&set.clone().map(|_| "ok"))
        ),
        set.is_ok() && matches!(tc, Ok(p) if !p.is_default && p.value == policy),
    ));
    // Not a part of the profile: recorded to show what the extended
    // policy reports under the time constraint.
    let ts = profile::timeshare();
    c.push(check(
        "extended policy under time constraint (recorded, not set)",
        "-",
        ts_show(&ts),
        ts.is_ok(),
    ));

    // Workgroup interval: create, join, then frames with interval start
    // and finish around a fixed amount of work. Membership is read back by
    // joining a second workgroup: refused while a member of the first,
    // accepted after leaving it.
    let wg = Workgroup::create("spinext-timing profile");
    let probe = Workgroup::create("spinext-timing membership probe");
    let mut frames = Vec::new();
    let mut probe_member: Option<Item<()>> = None;
    let mut probe_left: Option<Item<()>> = None;
    let mut joined: Option<Item<()>> = None;
    let mut max_threads = None;
    let p0 = profile::process_cpu_time();
    let r0 = profile::rusage_self_cpu_ns();
    let began = Instant::now();
    if let (Ok(wg), Ok(probe)) = (&wg, &probe) {
        max_threads = Some(wg.max_parallel_threads());
        match wg.join() {
            Ok(m) => {
                joined = Some(Ok(()));
                probe_member = Some(probe.join().map(Membership::leave));
                for f in 0..FRAMES {
                    if began.elapsed() >= TIME_LIMIT {
                        break;
                    }
                    let now = profile::now_ticks().unwrap_or(0);
                    let deadline = now + period as u64;
                    let cpu_start = profile::cpu_number();
                    let start = m.interval_start(now, deadline);
                    std::hint::black_box(fixed_loop(f as f64));
                    let cpu_end = profile::cpu_number();
                    let finish = if start.is_ok() {
                        m.interval_finish()
                    } else {
                        Err(Unavailable::new("not started"))
                    };
                    frames.push(Frame {
                        cpu_start,
                        cpu_end,
                        start,
                        finish,
                    });
                    // Sleep out the rest of the period.
                    let left = deadline.saturating_sub(profile::now_ticks().unwrap_or(deadline));
                    std::thread::sleep(Duration::from_nanos(tb.ticks_to_ns(left)));
                }
                m.leave();
                probe_left = Some(probe.join().map(Membership::leave));
            }
            Err(e) => joined = Some(Err(e)),
        }
    }
    let elapsed = began.elapsed();
    let p1 = profile::process_cpu_time();
    let r1 = profile::rusage_self_cpu_ns();

    // The policy after the work: demoted or kept.
    let tc_after = profile::time_constraint();

    c.push(check(
        "workgroup create",
        "AudioWorkIntervalCreate, twice",
        match (&wg, &probe) {
            (Ok(_), Ok(_)) => format!(
                "created; max parallel threads {}",
                max_threads.unwrap_or_default()
            ),
            (Err(e), _) | (_, Err(e)) => e.to_string(),
        },
        wg.is_ok() && probe.is_ok(),
    ));
    let joined = joined.unwrap_or_else(|| Err(Unavailable::new("not attempted")));
    c.push(check(
        "workgroup join",
        "joined",
        show(&joined.clone().map(|_| "joined")),
        joined.is_ok(),
    ));
    let starts = frames.iter().filter(|f| f.start.is_ok()).count();
    let finishes = frames.iter().filter(|f| f.finish.is_ok()).count();
    let first_err = frames
        .iter()
        .find_map(|f| f.start.clone().err().or_else(|| f.finish.clone().err()));
    c.push(check(
        "workgroup interval start and finish",
        format!("{} frames, each started and finished", frames.len()),
        format!(
            "{starts} started, {finishes} finished{}",
            first_err.map(|e| format!(" ({e})")).unwrap_or_default()
        ),
        !frames.is_empty() && starts == frames.len() && finishes == frames.len(),
    ));
    let refused = |r: &Option<Item<()>>| match r {
        None => "not attempted".to_string(),
        Some(Ok(())) => "a second workgroup's join accepted".to_string(),
        Some(Err(e)) => format!("a second workgroup's join refused ({e})"),
    };
    c.push(check(
        "workgroup membership while joined",
        "a second workgroup's join refused",
        refused(&probe_member),
        matches!(probe_member, Some(Err(_))),
    ));
    c.push(check(
        "workgroup leave",
        "a second workgroup's join accepted",
        refused(&probe_left),
        matches!(probe_left, Some(Ok(()))),
    ));
    let cpus: Vec<String> = frames
        .iter()
        .map(|f| format!("{}>{}", show(&f.cpu_start), show(&f.cpu_end)))
        .collect();
    c.push(check(
        "CPU at each frame's start and end",
        "pthread_cpu_number_np",
        cpus.join(" "),
        frames
            .iter()
            .all(|f| f.cpu_start.is_ok() && f.cpu_end.is_ok()),
    ));
    c.push(check(
        "time-constraint policy after the frames",
        policy,
        format!(
            "{} ({:.1} ms of frames)",
            tc_show(&tc_after),
            elapsed.as_secs_f64() * 1e3
        ),
        matches!(tc_after, Ok(p) if !p.is_default && p.value == policy),
    ));
    // The units of proc_pid_rusage, converted from Mach ticks, are checked
    // against getrusage over the same span: within 20% or 100 us.
    let (share, units_ok) = match (&p0, &p1, &r0, &r1) {
        (Ok(a), Ok(b), Ok(ra), Ok(rb)) => {
            let total = b.total_ns() - a.total_ns();
            let by_getrusage = rb - ra;
            let diff = total.abs_diff(by_getrusage);
            (
                format!(
                    "process CPU {} us (getrusage: {} us), on P cores {} us, P share {}",
                    total / 1000,
                    by_getrusage / 1000,
                    (b.p_ns() - a.p_ns()) / 1000,
                    b.p_share_since(a)
                        .map(|s| format!("{s:.3}"))
                        .unwrap_or_else(|| "-".into())
                ),
                diff <= 100_000 || diff * 5 <= by_getrusage,
            )
        }
        (Err(e), ..) | (_, Err(e), ..) | (.., Err(e), _) | (.., Err(e)) => (e.to_string(), false),
    };
    c.push(check(
        "process P-core CPU time over the frames",
        "proc_pid_rusage(RUSAGE_INFO_V6), total agreeing with getrusage",
        share,
        units_ok,
    ));

    // Leave the time-constraint policy.
    let set = profile::set_standard_policy();
    let tc = profile::time_constraint();
    let ts = profile::timeshare();
    c.push(check(
        "standard policy (time constraint left)",
        "default time constraint, timeshare true",
        format!(
            "{}; {} (set: {})",
            tc_show(&tc),
            ts_show(&ts),
            show(&set.clone().map(|_| "ok"))
        ),
        set.is_ok() && matches!(tc, Ok(p) if p.is_default) && matches!(ts, Ok(p) if p.value),
    ));
    c
}

fn profile_cmd() -> ExitCode {
    let mut checks = Vec::new();
    println!("core_map: {}", show(&profile::core_map()));
    println!(
        "perflevel_counts (P E): {}",
        show(&profile::perflevel_counts().map(|(p, e)| format!("{p} {e}")))
    );
    println!(
        "timebase: {}",
        show(&profile::timebase().map(|t| format!("{}/{}", t.numer, t.denom)))
    );

    // Process activity.
    let reason = format!("spinext-timing profile {}", std::process::id());
    let activity = Activity::begin(ACTIVITY_USER_INTERACTIVE, &reason);
    let found = profile::activity_assertions();
    let named = |r: &Item<Vec<String>>| -> Item<Vec<String>> {
        r.clone()
            .map(|v| v.into_iter().filter(|l| l.contains(&reason)).collect())
    };
    let during = named(&found);
    checks.push(check(
        "process activity",
        format!("options 0x{ACTIVITY_USER_INTERACTIVE:x}, an assertion named {reason:?}"),
        match (&activity, &during) {
            (Err(e), _) | (_, Err(e)) => e.to_string(),
            (Ok(a), Ok(v)) => format!(
                "options 0x{:x}; {}",
                a.options(),
                if v.is_empty() {
                    "no assertion".to_string()
                } else {
                    v.join("; ")
                }
            ),
        },
        activity.is_ok() && matches!(&during, Ok(v) if !v.is_empty()),
    ));

    let thread = std::thread::Builder::new()
        .name("spinext-timing-profile".into())
        .spawn(profile_thread);
    match thread.map(|t| t.join()) {
        Ok(Ok(c)) => checks.extend(c),
        _ => checks.push(check("profile thread", "ran", "failed", false)),
    }

    if let Ok(a) = activity {
        a.end();
    }
    let after = named(&profile::activity_assertions());
    checks.push(check(
        "process activity ended",
        "no assertion",
        match &after {
            Ok(v) if v.is_empty() => "no assertion".to_string(),
            Ok(v) => v.join("; "),
            Err(e) => e.to_string(),
        },
        matches!(&after, Ok(v) if v.is_empty()),
    ));

    let mut all = true;
    for ch in &checks {
        all &= ch.ok;
        println!(
            "{}: {}\n  set: {}\n  read back: {}",
            ch.part,
            if ch.ok { "ok" } else { "DIFFERS" },
            ch.expected,
            ch.read
        );
    }
    println!("every part read back as set: {all}");
    if all {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
