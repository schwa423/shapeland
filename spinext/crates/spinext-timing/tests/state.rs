// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `spinext_timing::state` from design/009 ("Machine state", the
//! per-run table) and the documented forms of `RunState`'s items.
//!
//! The items depend on how the machine is set up (power source, energy
//! mode, thermal state, which applications hold the GPU, which is
//! frontmost): these tests assert each item's form, never its value, and
//! never print the values of the GPU client list or the frontmost
//! application in an assertion message.

use std::time::Duration;

use spinext_timing::state::{ReadOptions, RunState};
use spinext_timing::{Item, Unavailable};

/// A short GPU utilization sampling, so the tests stay quick: 2 samples
/// 10 ms apart.
fn quick() -> ReadOptions {
    ReadOptions {
        gpu_samples: 2,
        gpu_interval: Duration::from_millis(10),
    }
}

/// An unavailable item carries a non-empty reason.
fn reason_ok(name: &str, e: &Unavailable) {
    assert!(!e.0.trim().is_empty(), "{name}: unavailable with no reason");
}

/// Checks `item`: a value passing `form`, or unavailable with a reason.
/// Returns whether it was present.
#[cfg(target_os = "macos")]
fn check<T>(name: &str, item: &Item<T>, form: impl FnOnce(&T) -> bool) -> bool {
    match item {
        Ok(v) => {
            assert!(form(v), "{name}: a value not of the documented form");
            true
        }
        Err(e) => {
            reason_ok(name, e);
            false
        }
    }
}

#[cfg(target_os = "macos")]
fn one_line(s: &str) -> bool {
    !s.contains(['\n', '\r'])
}

#[cfg(target_os = "macos")]
fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `pid N, name`: the `IOUserClientCreator` form.
#[cfg(target_os = "macos")]
fn is_gpu_client(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("pid ") else {
        return false;
    };
    let Some((pid, name)) = rest.split_once(", ") else {
        return false;
    };
    !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && !name.is_empty()
}

/// Every per-run item of design/009's table is either a value of its
/// documented form or unavailable with a reason; the GPU clock is
/// unavailable by design. The state is read on a thread of the test's own
/// that set no profile, so the thread items read the defaults.
#[cfg(target_os = "macos")]
#[test]
fn every_item_documented_form_or_unavailable() {
    let opts = quick();
    let s = std::thread::spawn(move || RunState::read(&opts))
        .join()
        .unwrap();

    check("load_average", &s.load_average, |l| {
        l.iter().all(|x| x.is_finite() && *x >= 0.0)
    });
    check("thermal_state", &s.thermal_state, |t| {
        ["nominal", "fair", "serious", "critical"].contains(&t.as_str())
    });
    // `parse_pmset_therm`: nonempty lines joined with "; ", one line.
    check("thermal_warnings", &s.thermal_warnings, |t| one_line(t));
    check("low_power_mode", &s.low_power_mode, |_| true);
    // 0 automatic, 1 low, 2 high on this model; another model may have
    // another number, named by its number.
    check("power_mode", &s.power_mode, |_| true);
    check("power_source", &s.power_source, |p| {
        !p.is_empty() && one_line(p) && !p.contains('\'')
    });
    check("battery", &s.battery, |b| !b.is_empty() && one_line(b));
    check("frontmost", &s.frontmost, |f| {
        !f.name.is_empty() && one_line(&f.name) && f.pid > 0
    });
    check("display_refresh_hz", &s.display_refresh_hz, |hz| {
        hz.is_finite() && *hz >= 0.0 && *hz <= 1000.0
    });
    check("gpu_clients", &s.gpu_clients, |v| {
        v.iter().all(|c| is_gpu_client(c)) && v.windows(2).all(|w| w[0] < w[1])
    });
    check("gpu_utilization", &s.gpu_utilization, |v| {
        v.len() == quick().gpu_samples && v.iter().all(|&u| u <= 100)
    });
    match &s.gpu_clock {
        Ok(_) => panic!("gpu_clock: read, but design/009 says it is never readable"),
        Err(e) => reason_ok("gpu_clock", e),
    }
    check("game_mode", &s.game_mode, |g| {
        g.starts_with("Game mode is") && one_line(g)
    });
    check("thread_qos", &s.thread_qos, |_| true);
    check("thread_time_constraint", &s.thread_time_constraint, |p| {
        p.is_default
    });
    check("thread_timeshare", &s.thread_timeshare, |p| p.value);
    let pid = format!("pid {}(", std::process::id());
    check("activity_assertions", &s.activity_assertions, |v| {
        v.iter().all(|l| l.starts_with(&pid))
    });
    check("build", &s.build, |b| {
        is_hex(&b.commit, 40)
            && ["build-rev.sh", "source tree at run time"].contains(&b.commit_source)
    });
    check("binary_sha256", &s.binary_sha256, |h| is_hex(h, 64));
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    assert_eq!(s.build_profile, profile);
    assert!(s.mtl_variables.iter().all(|v| v.starts_with("MTL_")));
    assert!(s.mtl_variables.windows(2).all(|w| w[0] <= w[1]));
    check("model", &s.model, |m| {
        !m.is_empty() && !m.contains(char::is_whitespace)
    });
    // `kern.osproductversion` and `kern.osversion`: as "26.6.2 (25G83)".
    check("macos_version", &s.macos_version, |v| {
        let Some((ver, build)) = v.split_once(" (") else {
            return false;
        };
        ver.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            && build.ends_with(')')
            && build.len() > 1
    });
    check("core_map", &s.core_map, |m| !m.cpus.is_empty());
    check("uptime_s", &s.uptime_s, |u| u.is_finite() && *u > 0.0);
}

/// `items()`: one pair per item, names unique, values on one line; an
/// unavailable item's value is `unavailable: reason` with a reason. The
/// GPU clock's is.
#[cfg(target_os = "macos")]
#[test]
fn items_form() {
    let s = RunState::read(&quick());
    let items = s.items();
    let mut names: Vec<&str> = items.iter().map(|(k, _)| k.as_str()).collect();
    let n = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), n, "duplicate item names");
    for (k, v) in &items {
        assert!(!k.is_empty() && !k.contains(char::is_whitespace));
        assert!(one_line(v), "{k}: a value over more than one line");
        if let Some(reason) = v.strip_prefix("unavailable: ") {
            assert!(!reason.trim().is_empty(), "{k}: no reason");
        }
    }
    let clock = &items.iter().find(|(k, _)| k == "gpu_clock").unwrap().1;
    assert!(clock.starts_with("unavailable: "));
    // The items `RunState::read` and the struct agree on order: a second
    // call gives the same names in the same order.
    let again: Vec<String> = s.items().into_iter().map(|(k, _)| k).collect();
    let first: Vec<String> = items.into_iter().map(|(k, _)| k).collect();
    assert_eq!(first, again);
}

/// Reading twice in a row gives the same value for the items that cannot
/// change in between: model, OS build, the core map (and so its counts),
/// and the display mode's rate when one is present.
#[cfg(target_os = "macos")]
#[test]
fn stable_items_read_twice() {
    let a = RunState::read(&quick());
    let b = RunState::read(&quick());
    assert_eq!(a.model, b.model);
    assert_eq!(a.macos_version, b.macos_version);
    assert_eq!(a.core_map, b.core_map);
    if let (Ok(x), Ok(y)) = (&a.display_refresh_hz, &b.display_refresh_hz) {
        assert_eq!(x, y);
    }
    assert_eq!(a.build_profile, b.build_profile);
    assert_eq!(a.binary_sha256, b.binary_sha256);
}

/// Off macOS every item `RunState::read` reads is unavailable, with a
/// reason.
#[cfg(not(target_os = "macos"))]
#[test]
fn every_item_unavailable_off_macos() {
    let s = RunState::read(&quick());
    fn un<T>(name: &str, i: &Item<T>) {
        match i {
            Ok(_) => panic!("{name}: read off macOS"),
            Err(e) => reason_ok(name, e),
        }
    }
    un("load_average", &s.load_average);
    un("thermal_state", &s.thermal_state);
    un("thermal_warnings", &s.thermal_warnings);
    un("low_power_mode", &s.low_power_mode);
    un("power_mode", &s.power_mode);
    un("power_source", &s.power_source);
    un("battery", &s.battery);
    un("frontmost", &s.frontmost);
    un("display_refresh_hz", &s.display_refresh_hz);
    un("gpu_clients", &s.gpu_clients);
    un("gpu_utilization", &s.gpu_utilization);
    un("gpu_clock", &s.gpu_clock);
    un("game_mode", &s.game_mode);
    un("thread_qos", &s.thread_qos);
    un("thread_time_constraint", &s.thread_time_constraint);
    un("thread_timeshare", &s.thread_timeshare);
    un("activity_assertions", &s.activity_assertions);
    un("build", &s.build);
    un("binary_sha256", &s.binary_sha256);
    un("model", &s.model);
    un("macos_version", &s.macos_version);
    un("core_map", &s.core_map);
    un("uptime_s", &s.uptime_s);
}
