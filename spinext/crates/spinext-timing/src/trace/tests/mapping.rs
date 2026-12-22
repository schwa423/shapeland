// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clock's mapping on host time (design/021 section 3, "The
//! mapping").

use crate::profile::Timebase;
use crate::trace::mapping::{Bracket, Mapping};

const TB: Timebase = Timebase {
    numer: 125,
    denom: 3,
};

/// Of eight brackets the tightest is kept, neither first nor last, with
/// its own clock read; H is its midpoint through the timebase, not its
/// first or last read; the slack is its whole width.
#[test]
#[ignore = "t1"]
fn the_tightest_bracket_is_kept() {
    let widths = [48, 30, 12, 36, 6, 24, 18, 60];
    let brackets: Vec<Bracket> = widths
        .iter()
        .enumerate()
        .map(|(i, &w)| {
            let before = 24_000_000 + 3_000 * i as u64;
            Bracket {
                before,
                clock_ns: 7_000_000 + i as u64,
                after: before + w,
            }
        })
        .collect();
    let m = Mapping::of(&brackets, TB).unwrap();
    // The fifth: 24,012,000 to 24,012,006 ticks, its midpoint 24,012,003
    // ticks, x 125 / 3 = 1,000,500,125 ns; 6 ticks = 250 ns.
    assert_eq!(
        m,
        Mapping {
            c_ns: 7_000_004,
            h_ns: 1_000_500_125,
            slack_ns: 250
        }
    );
    assert_eq!(Mapping::of(&[], TB), None);
}

/// A GPU time g, in host seconds, is at c + g x 10^9 - H; host time of a
/// clock's read is the other way.
#[test]
#[ignore = "t1"]
fn host_seconds_map_to_the_clock() {
    let m = Mapping {
        c_ns: 5_000_000,
        h_ns: 2_000_000_000,
        slack_ns: 42,
    };
    assert_eq!(m.at(2.0), 5_000_000);
    assert_eq!(m.at(2.000_250), 5_250_000);
    assert_eq!(m.at(1.996), 1_000_000);
    assert_eq!(m.at(1.5), -495_000_000);
    assert_eq!(m.host_ns(5_250_000), 2_000_250_000);
    assert_eq!(m.host_ns(1_000_000), 1_996_000_000);
}

/// On this machine: the slack is at most 5 µs, and an event's host time
/// lies between two `now_ticks()` reads taken around it, less the slack.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "t1"]
fn an_events_host_time_lies_between_reads_around_it() {
    use crate::profile::{now_ticks, timebase};
    use spinext_trace::{Session, scope, test_lock};
    let _lock = test_lock();
    let tb = timebase().unwrap();
    let session = Session::start(256).unwrap();
    Session::name_thread("mapped");
    // The best of a few: a loaded machine may preempt every bracket of one.
    let m = (0..10)
        .map(|_| Mapping::read().unwrap())
        .min_by_key(|m| m.slack_ns)
        .unwrap();
    assert!(m.slack_ns <= 5_000, "{} ns", m.slack_ns);
    session.record(true);
    let mut reads = vec![now_ticks().unwrap()];
    for _ in 0..100 {
        scope!("event");
        drop(std::hint::black_box(vec![0u8; 64]));
        reads.push(now_ticks().unwrap());
    }
    session.record(false);
    let d = session.drain();
    let events = &d.tracks.iter().find(|t| t.name == "mapped").unwrap().slices;
    assert_eq!(events.len(), 100);
    let slack = m.slack_ns as i64 + 1;
    for (e, r) in events.iter().zip(reads.windows(2)) {
        let [lo, hi] = [r[0], r[1]].map(|t| tb.ticks_to_ns(t) as i64);
        let at = m.host_ns(e.start_ns);
        assert!((lo - slack..=hi + slack).contains(&at), "{lo} {at} {hi}");
    }
}
