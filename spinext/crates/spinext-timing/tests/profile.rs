// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `spinext_timing::profile` on macOS, from design/009 ("The
//! thread profile", "Testing plan": the profile read back after setting
//! each part, the default read back without, the core map against the
//! kernel's `hw.perflevel*` counts) and the module's documented contracts.
//!
//! Every part is applied on a thread the test spawns, never on the test
//! harness's own thread. A thread under the time-constraint policy runs a
//! fixed loop well under 100 ms (`fixed_loop`, a few milliseconds) and
//! then returns to the standard policy and exits; it reads values back
//! and returns them, and the assertions run on the test's thread after
//! it has exited.

#![cfg(target_os = "macos")]

use std::hint::black_box;
use std::process::Command;
use std::time::{Duration, Instant};

use spinext_timing::profile::{
    self, ACTIVITY_USER_INTERACTIVE, Activity, CoreType, QosClass, TimeConstraint, Workgroup,
};

/// 8.33 ms, the 120 Hz frame period, in nanoseconds.
const PERIOD_NS: u64 = 8_333_333;

/// A fixed loop of `n` dependent multiply-adds (as design/009's CPU
/// calibration probe). 20,000 of them take well under a millisecond.
fn fixed_loop(n: u32) -> f64 {
    let mut x = 1.0f64;
    for _ in 0..n {
        x = black_box(x * 1.000_000_1 + 1e-9);
    }
    x
}

/// Runs `f` on a new thread and returns its result.
fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(f)
        .join()
        .expect("the test thread panicked")
}

/// `sysctl -n name` as a number, run as a child process; `None` when the
/// name does not exist.
fn sysctl(name: &str) -> Option<u32> {
    let out = Command::new("sysctl").args(["-n", name]).output().unwrap();
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).unwrap().trim().parse().ok()
}

fn logical_cpus() -> u32 {
    sysctl("hw.logicalcpu").expect("hw.logicalcpu")
}

// ---------------------------------------------------------------------
// Quality of service

/// A thread that set nothing reads back the default class
/// (`QOS_CLASS_DEFAULT`: a new pthread gets no class of its own); after
/// `set_qos_self`, the class set; `QosClass::Other` is refused.
#[test]
fn qos_set_and_read_back() {
    let (default, after_ui, after_utility, other) = on_thread(|| {
        let default = profile::qos_self();
        profile::set_qos_self(QosClass::UserInteractive).unwrap();
        let ui = profile::qos_self();
        profile::set_qos_self(QosClass::Utility).unwrap();
        let utility = profile::qos_self();
        let other = profile::set_qos_self(QosClass::Other(5));
        (default, ui, utility, other)
    });
    assert_eq!(default, Ok(QosClass::Default));
    assert_eq!(after_ui, Ok(QosClass::UserInteractive));
    assert_eq!(after_utility, Ok(QosClass::Utility));
    let e = other.unwrap_err();
    assert!(!e.0.is_empty());
}

/// The raw values are the SDK header's (`sys/qos.h`).
#[test]
fn qos_raw_values() {
    let pairs = [
        (QosClass::UserInteractive, 0x21),
        (QosClass::UserInitiated, 0x19),
        (QosClass::Default, 0x15),
        (QosClass::Utility, 0x11),
        (QosClass::Background, 0x09),
        (QosClass::Unspecified, 0x00),
    ];
    for (c, raw) in pairs {
        assert_eq!(c.raw(), raw);
        assert_eq!(QosClass::from_raw(raw), c);
    }
    assert_eq!(QosClass::from_raw(0x30), QosClass::Other(0x30));
}

// ---------------------------------------------------------------------
// The time-constraint policy

/// What a time-constraint thread reads back.
struct TcReadback {
    before: profile::PolicyReadback<TimeConstraint>,
    timeshare_before: profile::PolicyReadback<bool>,
    set: TimeConstraint,
    after_set: profile::PolicyReadback<TimeConstraint>,
    after_loop: profile::PolicyReadback<TimeConstraint>,
    timeshare_under: profile::PolicyReadback<bool>,
    after_standard: profile::PolicyReadback<TimeConstraint>,
    timeshare_after: profile::PolicyReadback<bool>,
    under_policy: Duration,
}

/// On a fresh thread: read the default, set the policy for `period_ns`,
/// read it back, run a fixed loop of a few milliseconds, read again,
/// return to the standard policy, read again. The thread is under the
/// policy for well under 100 ms (`under_policy` records how long).
fn time_constraint_round(period_ns: u64) -> TcReadback {
    on_thread(move || {
        let before = profile::time_constraint().unwrap();
        let timeshare_before = profile::timeshare().unwrap();
        let tb = profile::timebase().unwrap();
        let ticks = u32::try_from(tb.ns_to_ticks(period_ns)).unwrap();
        let set = TimeConstraint::for_period(ticks);
        let t0 = Instant::now();
        let r = profile::set_time_constraint(&set);
        let after_set = profile::time_constraint();
        let timeshare_under = profile::timeshare();
        // Six frames' worth of the fixed loop: a few milliseconds.
        for _ in 0..6 {
            black_box(fixed_loop(20_000));
        }
        let after_loop = profile::time_constraint();
        let left = profile::set_standard_policy();
        let under_policy = t0.elapsed();
        r.unwrap();
        left.unwrap();
        TcReadback {
            before,
            timeshare_before,
            set,
            after_set: after_set.unwrap(),
            after_loop: after_loop.unwrap(),
            timeshare_under: timeshare_under.unwrap(),
            after_standard: profile::time_constraint().unwrap(),
            timeshare_after: profile::timeshare().unwrap(),
            under_policy,
        }
    })
}

/// The time-constraint policy for 8.33 ms and for 16.7 ms periods reads
/// back as set, with the values `TimeConstraint::for_period` documents:
/// constraint = period, computation = period / 2 rounded down,
/// preemptible. For 8.33 ms on a 125/3 timebase: 8,333,333 × 3 / 125 =
/// 199,999.99 ticks, rounded down 199,999; computation 99,999. A thread
/// that set nothing, and the thread after `set_standard_policy`, read
/// back the default (`is_default`) and are timeshare.
#[test]
fn time_constraint_set_and_read_back() {
    for period_ns in [PERIOD_NS, 16_666_667] {
        let r = time_constraint_round(period_ns);
        assert!(r.under_policy < Duration::from_millis(100));
        assert!(
            r.before.is_default,
            "a fresh thread's policy is not default"
        );
        assert!(r.timeshare_before.value, "a fresh thread is not timeshare");

        assert_eq!(r.set.constraint, r.set.period);
        assert_eq!(r.set.computation, r.set.period / 2);
        assert!(r.set.preemptible);
        assert!(!r.after_set.is_default);
        assert_eq!(r.after_set.value, r.set);
        // Still set after a short fixed loop.
        assert!(!r.after_loop.is_default);
        assert_eq!(r.after_loop.value, r.set);

        assert!(r.after_standard.is_default);
        assert!(r.timeshare_after.value);
    }
    let tb = profile::timebase().unwrap();
    if (tb.numer, tb.denom) == (125, 3) {
        let r = time_constraint_round(PERIOD_NS);
        assert_eq!(r.after_set.value.period, 199_999);
        assert_eq!(r.after_set.value.computation, 99_999);
        assert_eq!(r.after_set.value.constraint, 199_999);
    }
}

/// `timeshare()`'s documentation: the item is recorded, not a readback of
/// the time-constraint policy; on macOS 26.6.2 a thread under the policy
/// still reads `true` with the default flag set, as a thread that set
/// nothing does. So under the policy the readback is `true` with
/// `is_default` set, and the same thread before it set anything reads
/// `true` too. (Its default flag is not asserted: on this machine a
/// thread that set nothing reads `is_default` false, so the doc's "as a
/// thread that set nothing does" holds for the value only.)
///
/// Mutation checked: `timeshare()` reporting `is_default` inverted
/// (`get_default == 0`) fails
/// `assert_eq!(r.timeshare_under, expected)` (left `is_default: false`).
#[test]
fn timeshare_recorded_under_time_constraint() {
    let r = time_constraint_round(PERIOD_NS);
    let expected = profile::PolicyReadback {
        value: true,
        is_default: true,
    };
    assert_eq!(r.timeshare_under, expected);
    assert!(r.timeshare_before.value);
}

/// `Timebase` conversions round down, as documented: on 125/3, 1 tick is
/// 41.67 ns (41), 3 ticks 125 ns, and 125 ns is 3 ticks, 124 ns 2.976
/// ticks (2).
#[test]
fn timebase_conversions() {
    let tb = profile::Timebase {
        numer: 125,
        denom: 3,
    };
    assert_eq!(tb.ticks_to_ns(1), 41);
    assert_eq!(tb.ticks_to_ns(3), 125);
    assert_eq!(tb.ns_to_ticks(125), 3);
    assert_eq!(tb.ns_to_ticks(124), 2);
    assert_eq!(tb.ticks_to_ns(u64::MAX), u64::MAX);
    let real = profile::timebase().unwrap();
    assert!(real.numer > 0 && real.denom > 0);
}

// ---------------------------------------------------------------------
// The workgroup interval

/// What the workgroup thread observed.
struct WgReadback {
    joined: bool,
    second_join_while_member_refused: bool,
    start: Result<(), String>,
    second_start_refused: bool,
    finish: Result<(), String>,
    second_join_after_leave: Result<(), String>,
    under_policy: Duration,
}

/// On a fresh thread: set the time-constraint policy; create
/// two workgroups, join one, read membership back by joining the second
/// (refused while a member), start an interval for one 8.33 ms period,
/// start again (refused: one is started), finish, leave, then join the
/// second (accepted) and leave it; return to the standard policy.
fn workgroup_round() -> WgReadback {
    on_thread(|| {
        let wg = Workgroup::create("spinext-timing t1t").unwrap();
        let wg2 = Workgroup::create("spinext-timing t1t second").unwrap();
        let tb = profile::timebase().unwrap();
        let ticks = u32::try_from(tb.ns_to_ticks(PERIOD_NS)).unwrap();
        let t0 = Instant::now();
        profile::set_time_constraint(&TimeConstraint::for_period(ticks)).unwrap();
        let m = wg.join();
        let joined = m.is_ok();
        let mut second_join_while_member_refused = false;
        let mut start = Err("not joined".to_string());
        let mut second_start_refused = false;
        let mut finish = Err("not joined".to_string());
        if let Ok(m) = m {
            second_join_while_member_refused = match wg2.join() {
                Ok(m2) => {
                    m2.leave();
                    false
                }
                Err(_) => true,
            };
            let now = profile::now_ticks().unwrap();
            start = m.interval_start(now, now + ticks as u64).map_err(|e| e.0);
            second_start_refused = m.interval_start(now, now + ticks as u64).is_err();
            black_box(fixed_loop(20_000));
            finish = m.interval_finish().map_err(|e| e.0);
            m.leave();
        }
        let second_join_after_leave = wg2.join().map(|m2| m2.leave()).map_err(|e| e.0);
        profile::set_standard_policy().unwrap();
        WgReadback {
            joined,
            second_join_while_member_refused,
            start,
            second_start_refused,
            finish,
            second_join_after_leave,
            under_policy: t0.elapsed(),
        }
    })
}

/// Joining and leaving the workgroup interval, read back as the module
/// documents (membership by a second workgroup's join, refused while a
/// member and accepted after leaving), with one interval started and
/// finished.
#[test]
fn workgroup_join_interval_leave() {
    let r = workgroup_round();
    assert!(r.under_policy < Duration::from_millis(100));
    assert!(r.joined, "join under the time-constraint policy failed");
    assert!(r.second_join_while_member_refused);
    assert_eq!(r.start, Ok(()));
    assert!(
        r.second_start_refused,
        "a second interval_start was accepted"
    );
    assert_eq!(r.finish, Ok(()));
    assert_eq!(r.second_join_after_leave, Ok(()));
}

/// `Workgroup::join`'s documentation: the system does not require the
/// time-constraint policy (a thread without it joins too on macOS
/// 26.6.2), and a thread already a member of a workgroup is refused. On a
/// thread that never sets the policy: `join` gives a membership or an
/// `Unavailable` with a non-empty reason. With a membership, a second
/// workgroup's join is refused while it is held, and after `leave` the
/// same workgroup can be joined again (so `leave` did leave). The thread
/// reads the default time-constraint policy throughout.
///
/// Mutation checked: `Membership::leave` not calling `os_workgroup_leave`
/// fails the test, though not at an assertion: the test process stops
/// with SIGTRAP (the system traps on the thread that is still a member),
/// so `cargo test` reports the test binary failed.
#[test]
fn workgroup_join_without_policy() {
    let (join, second_refused, rejoin, policy_default) = on_thread(|| {
        let wg = Workgroup::create("spinext-timing t1t no policy").unwrap();
        let wg2 = Workgroup::create("spinext-timing t1t no policy second").unwrap();
        let mut second_refused = None;
        let mut rejoin = None;
        let join = match wg.join() {
            Ok(m) => {
                second_refused = Some(match wg2.join() {
                    Ok(m2) => {
                        m2.leave();
                        false
                    }
                    Err(_) => true,
                });
                m.leave();
                rejoin = Some(wg.join().map(|m| m.leave()).map_err(|e| e.0));
                Ok(())
            }
            Err(e) => Err(e.0),
        };
        let policy_default = profile::time_constraint().unwrap().is_default;
        (join, second_refused, rejoin, policy_default)
    });
    assert!(policy_default);
    match join {
        Ok(()) => {
            assert_eq!(second_refused, Some(true), "a second join while a member");
            assert_eq!(rejoin, Some(Ok(())));
        }
        Err(reason) => assert!(!reason.trim().is_empty(), "refused with no reason"),
    }
}

// ---------------------------------------------------------------------
// The process activity

/// No assertion carries the activity's reason before it begins; while it
/// runs, `activity_assertions` lists a `PreventUserIdleSystemSleep` line
/// named with its reason; after it ends, none does. The options are
/// `NSActivityUserInteractive`: `0x00FFFFFF | 1 << 20` (user-initiated,
/// bit 20 already inside the low 24 bits) `| 0xFF00000000`
/// (latency-critical) = 0xFF00FFFFFF.
#[test]
fn activity_begin_and_end() {
    assert_eq!(ACTIVITY_USER_INTERACTIVE, 0xFF_00FF_FFFF);
    let reason = format!("spinext-timing t1t activity {}", std::process::id());
    let r = reason.clone();
    let (before, options, during, after) = on_thread(move || {
        let before = profile::activity_assertions().unwrap();
        let a = Activity::begin(ACTIVITY_USER_INTERACTIVE, &r).unwrap();
        let options = a.options();
        let during = profile::activity_assertions().unwrap();
        a.end();
        let after = profile::activity_assertions().unwrap();
        (before, options, during, after)
    });
    let pid_prefix = format!("pid {}(", std::process::id());
    for l in before.iter().chain(&during).chain(&after) {
        assert!(l.starts_with(&pid_prefix), "{l}");
    }
    assert!(!before.iter().any(|l| l.contains(&reason)));
    assert_eq!(options, ACTIVITY_USER_INTERACTIVE);
    assert!(
        during
            .iter()
            .any(|l| l.contains(&reason) && l.contains("PreventUserIdleSystemSleep")),
        "{during:?}"
    );
    assert!(!after.iter().any(|l| l.contains(&reason)), "{after:?}");
}

// ---------------------------------------------------------------------
// Observations

/// The calling thread's CPU number is below the logical CPU count, on
/// the test's thread and on spawned threads, over many calls.
#[test]
fn cpu_number_below_logical_count() {
    let n = logical_cpus();
    for _ in 0..200 {
        let c = profile::cpu_number().unwrap();
        assert!(c < n, "cpu {c} of {n}");
    }
    let seen: Vec<u32> = on_thread(|| {
        (0..200)
            .map(|_| {
                black_box(fixed_loop(1_000));
                profile::cpu_number().unwrap()
            })
            .collect()
    });
    assert!(seen.iter().all(|&c| c < n));
}

/// The core map has one entry per logical CPU (keys 0 to n - 1), and its
/// P and E counts equal `sysctl -n hw.perflevel0.logicalcpu` and
/// `hw.perflevel1.logicalcpu` (E is 0 when perflevel1 does not exist).
/// `perflevel_counts` agrees with the same child processes.
///
/// Mutation checked: `core_map` counting every CPU as P (each entry
/// recorded as `CoreType::P`) fails
/// `assert_eq!(map.counts(), (p, e))` (left `(10, 0)`, right `(8, 2)`).
#[test]
fn core_map_against_sysctl() {
    let n = logical_cpus();
    let p = sysctl("hw.perflevel0.logicalcpu").expect("hw.perflevel0.logicalcpu");
    let e = sysctl("hw.perflevel1.logicalcpu").unwrap_or(0);
    assert_eq!(p + e, n);
    let map = match profile::core_map() {
        // A virtual machine need not say which core type a CPU has.
        Err(e) if sysctl("kern.hv_vmm_present") == Some(1) => {
            eprintln!("skipped on a virtual machine: {e}");
            return;
        }
        map => map.unwrap(),
    };
    assert_eq!(map.cpus.len() as u32, n);
    assert!(map.cpus.keys().copied().eq(0..n));
    assert_eq!(map.counts(), (p, e));
    let by_hand = (
        map.cpus.values().filter(|&&t| t == CoreType::P).count() as u32,
        map.cpus.values().filter(|&&t| t == CoreType::E).count() as u32,
    );
    assert_eq!(by_hand, (p, e));
    assert_eq!(profile::perflevel_counts().unwrap(), (p, e));
    // Every CPU the thread can be on has a core type.
    let c = profile::cpu_number().unwrap();
    assert!(map.core_type(c).is_some());
}

/// The P-core CPU time is at most the total, and neither decreases over a
/// bounded busy loop (a fixed 2,000,000 multiply-adds, a few ms) on the
/// test's thread at its own default profile. `rusage_self_cpu_ns`, read
/// just before and just after `process_cpu_time`, brackets its total
/// within 2 ms either side (a units error would be a factor of about 41
/// on a 125/3 timebase).
#[test]
fn p_core_time_bounded_and_monotone() {
    let a = profile::process_cpu_time().unwrap();
    assert!(a.p_ns() <= a.total_ns());
    let t0 = profile::thread_cpu_ns().unwrap();
    black_box(fixed_loop(2_000_000));
    let t1 = profile::thread_cpu_ns().unwrap();
    let b = profile::process_cpu_time().unwrap();
    assert!(b.p_ns() <= b.total_ns());
    assert!(b.total_ns() >= a.total_ns());
    assert!(b.p_ns() >= a.p_ns());
    assert!(b.user_ns >= a.user_ns && b.system_ns >= a.system_ns);
    assert!(b.user_p_ns >= a.user_p_ns && b.system_p_ns >= a.system_p_ns);
    assert!(t1 > t0, "thread CPU time did not advance over the loop");
    // The process spent at least the thread's loop time.
    assert!(b.total_ns() - a.total_ns() + 2_000_000 >= t1 - t0);
    if let Some(s) = b.p_share_since(&a) {
        assert!((0.0..=1.0).contains(&s));
    }

    let slack = 2_000_000;
    let r0 = profile::rusage_self_cpu_ns().unwrap();
    let c = profile::process_cpu_time().unwrap();
    let r1 = profile::rusage_self_cpu_ns().unwrap();
    assert!(
        c.total_ns() + slack >= r0 && c.total_ns() <= r1 + slack,
        "rusage {r0}..{r1} ns, proc_pid_rusage {} ns",
        c.total_ns()
    );
}

/// `now_ticks` does not go backwards.
#[test]
fn now_ticks_monotone() {
    let mut last = profile::now_ticks().unwrap();
    for _ in 0..1000 {
        let t = profile::now_ticks().unwrap();
        assert!(t >= last);
        last = t;
    }
}
