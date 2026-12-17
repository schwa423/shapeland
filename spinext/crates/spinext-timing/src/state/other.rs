// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine state off macOS: every item unavailable.

use super::{ReadOptions, RunState, build_profile, mtl_variables};
use crate::Unavailable;

pub(super) fn read(_options: &ReadOptions) -> RunState {
    let na = || Unavailable::new("not macOS");
    RunState {
        load_average: Err(na()),
        thermal_state: Err(na()),
        thermal_warnings: Err(na()),
        low_power_mode: Err(na()),
        power_mode: Err(na()),
        power_source: Err(na()),
        battery: Err(na()),
        frontmost: Err(na()),
        display_refresh_hz: Err(na()),
        gpu_clients: Err(na()),
        gpu_utilization: Err(na()),
        gpu_clock: Err(na()),
        game_mode: Err(na()),
        thread_qos: Err(na()),
        thread_time_constraint: Err(na()),
        thread_timeshare: Err(na()),
        activity_assertions: Err(na()),
        build: Err(na()),
        binary_sha256: Err(na()),
        build_profile: build_profile(),
        mtl_variables: mtl_variables(),
        model: Err(na()),
        macos_version: Err(na()),
        core_map: Err(na()),
        uptime_s: Err(na()),
    }
}
