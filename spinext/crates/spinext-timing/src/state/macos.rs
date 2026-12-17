// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine state on macOS.

use std::ffi::{CStr, c_void};
use std::path::Path;
use std::ptr;

use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState};

use super::{
    ReadOptions, RunState, binary_sha256, build, build_profile, frontmost, mtl_variables,
    parse_game_mode, parse_ioreg_device_utilization, parse_ioreg_gpu_clients, parse_pmset_batt,
    parse_pmset_powermode, parse_pmset_therm, run_command,
};
use crate::profile;
use crate::{Item, Unavailable};

// `CoreGraphics/CGDirectDisplay.h`; `CGDisplayModeRef` is an opaque
// pointer, `CGDirectDisplayID` a `uint32_t`.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
    fn CGDisplayModeGetRefreshRate(mode: *mut c_void) -> f64;
    fn CGDisplayModeRelease(mode: *mut c_void);
}

fn load_average() -> Item<[f64; 3]> {
    let mut l = [0.0f64; 3];
    // SAFETY: `l` has room for the 3 values asked for.
    let n = unsafe { libc::getloadavg(l.as_mut_ptr(), 3) };
    if n != 3 {
        return Err(Unavailable::new(format!("getloadavg returned {n}")));
    }
    Ok(l)
}

fn thermal_state() -> Item<String> {
    let s = NSProcessInfo::processInfo().thermalState();
    Ok(match s {
        NSProcessInfoThermalState::Nominal => "nominal".into(),
        NSProcessInfoThermalState::Fair => "fair".into(),
        NSProcessInfoThermalState::Serious => "serious".into(),
        NSProcessInfoThermalState::Critical => "critical".into(),
        other => format!("{}", other.0),
    })
}

fn display_refresh_hz() -> Item<f64> {
    // SAFETY: takes no arguments.
    let display = unsafe { CGMainDisplayID() };
    // SAFETY: `display` is a display id; the call returns a mode we own
    // (the copy rule) or null.
    let mode = unsafe { CGDisplayCopyDisplayMode(display) };
    if mode.is_null() {
        return Err(Unavailable::new("CGDisplayCopyDisplayMode returned null"));
    }
    // SAFETY: `mode` is a live display mode, released once after the read.
    let hz = unsafe {
        let hz = CGDisplayModeGetRefreshRate(mode);
        CGDisplayModeRelease(mode);
        hz
    };
    if hz <= 0.0 {
        return Err(Unavailable::new(format!(
            "CGDisplayModeGetRefreshRate returned {hz} (the mode states no fixed rate)"
        )));
    }
    Ok(hz)
}

/// A string `sysctl` by name.
fn sysctl_string(name: &CStr) -> Item<String> {
    let mut len: libc::size_t = 0;
    // SAFETY: `name` is NUL-terminated; a null buffer asks for the size,
    // written to `len`.
    let rc =
        unsafe { libc::sysctlbyname(name.as_ptr(), ptr::null_mut(), &mut len, ptr::null_mut(), 0) };
    if rc != 0 {
        return Err(Unavailable::new(format!("sysctl {name:?} failed")));
    }
    let mut buf = vec![0u8; len];
    // SAFETY: `buf` has `len` writable bytes and `len` says so.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(Unavailable::new(format!("sysctl {name:?} failed")));
    }
    buf.truncate(len);
    while buf.last() == Some(&0) {
        buf.pop();
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn gpu_utilization(options: &ReadOptions) -> Item<Vec<u32>> {
    let mut v = Vec::with_capacity(options.gpu_samples);
    for i in 0..options.gpu_samples {
        if i > 0 {
            std::thread::sleep(options.gpu_interval);
        }
        let text = run_command("ioreg", &["-r", "-c", "AGXAccelerator", "-l"])?;
        v.push(parse_ioreg_device_utilization(&text).ok_or_else(|| {
            Unavailable::new("no \"Device Utilization %\" in the AGXAccelerator node")
        })?);
    }
    Ok(v)
}

fn game_mode() -> Item<String> {
    // `xcode-select -p` names the developer directory without prompting to
    // install tools; `xcrun` would.
    let dev = run_command("xcode-select", &["-p"])?;
    let tool = Path::new(dev.trim()).join("usr/bin/gamepolicyctl");
    if !tool.exists() {
        return Err(Unavailable::new(format!("no {}", tool.display())));
    }
    let tool = tool
        .to_str()
        .ok_or_else(|| Unavailable::new("gamepolicyctl's path is not UTF-8"))?;
    let text = run_command(tool, &["game-mode", "status"])?;
    parse_game_mode(&text).ok_or_else(|| Unavailable::new("gamepolicyctl printed nothing"))
}

pub(super) fn read(options: &ReadOptions) -> RunState {
    let info = NSProcessInfo::processInfo();
    let pmset = run_command("pmset", &["-g"]);
    let batt = run_command("pmset", &["-g", "batt"]).and_then(|t| {
        parse_pmset_batt(&t)
            .ok_or_else(|| Unavailable::new(format!("cannot parse pmset -g batt: {t:?}")))
    });
    let ioreg = run_command("ioreg", &["-r", "-c", "AGXAccelerator", "-l"]);
    RunState {
        load_average: load_average(),
        thermal_state: thermal_state(),
        thermal_warnings: run_command("pmset", &["-g", "therm"]).map(|t| parse_pmset_therm(&t)),
        low_power_mode: Ok(info.isLowPowerModeEnabled()),
        power_mode: pmset.and_then(|t| {
            parse_pmset_powermode(&t)
                .ok_or_else(|| Unavailable::new("no powermode line in pmset -g"))
        }),
        power_source: batt.clone().map(|(s, _)| s),
        battery: batt
            .and_then(|(_, b)| b.ok_or_else(|| Unavailable::new("no internal battery listed"))),
        frontmost: frontmost(),
        display_refresh_hz: display_refresh_hz(),
        gpu_clients: ioreg.map(|t| parse_ioreg_gpu_clients(&t)),
        gpu_utilization: gpu_utilization(options),
        gpu_clock: Err(Unavailable::new(
            "readable only through a private interface (IOReport) or root (powermetrics); \
             proxy: the GPU calibration probe",
        )),
        game_mode: game_mode(),
        thread_qos: profile::qos_self(),
        thread_time_constraint: profile::time_constraint(),
        thread_timeshare: profile::timeshare(),
        activity_assertions: profile::activity_assertions(),
        build: build(),
        binary_sha256: binary_sha256(),
        build_profile: build_profile(),
        mtl_variables: mtl_variables(),
        model: sysctl_string(c"hw.model"),
        macos_version: sysctl_string(c"kern.osproductversion")
            .and_then(|v| Ok(format!("{v} ({})", sysctl_string(c"kern.osversion")?))),
        core_map: profile::core_map(),
        uptime_s: Ok(info.systemUptime()),
    }
}
