// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's per-run state (design/009, "Machine state", the per-run
//! table), each item read without root through a public interface, or
//! recorded as [`Unavailable`] with the reason.
//!
//! [`RunState::read`] reads every item; [`frontmost`] alone is the item
//! read every second. Items that come from a child process (`pmset`,
//! `lsappinfo`, `ioreg`, `gamepolicyctl`, `git`, `shasum`) are parsed by
//! the plain functions here, which run on every host; the reads
//! themselves are macOS only, and elsewhere every item is unavailable.

use std::fmt;
use std::process::Command;
use std::time::Duration;

use crate::profile::{CoreMap, PolicyReadback, QosClass, TimeConstraint};
use crate::{Item, Unavailable};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(not(target_os = "macos"))]
mod other;
#[cfg(not(target_os = "macos"))]
use other as platform;

/// Runs `program` with `args` and returns its standard output as text;
/// unavailable when it cannot be started or exits with a failure status.
pub fn run_command(program: &str, args: &[&str]) -> Item<String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| Unavailable::new(format!("cannot run {program}: {e}")))?;
    if !out.status.success() {
        return Err(Unavailable::new(format!(
            "{program} {} exited with {}: {}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The frontmost application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frontmost {
    /// Its display name (`LSDisplayName`).
    pub name: String,
    /// Its process id.
    pub pid: u32,
}

impl fmt::Display for Frontmost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (pid {})", self.name, self.pid)
    }
}

/// The value of the `powermode` line of `pmset -g` (0 automatic, 1 low,
/// 2 high on a MacBook Pro); `None` if there is no such line.
///
/// ```
/// use spinext_timing::state::parse_pmset_powermode;
/// assert_eq!(parse_pmset_powermode(" sleep 1\n powermode            2\n"), Some(2));
/// ```
pub fn parse_pmset_powermode(text: &str) -> Option<u32> {
    text.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        (it.next()? == "powermode").then_some(())?;
        it.next()?.parse().ok()
    })
}

/// The name of a `powermode` value: `automatic`, `low`, `high`, or the
/// number.
pub fn power_mode_name(mode: u32) -> String {
    match mode {
        0 => "automatic".into(),
        1 => "low".into(),
        2 => "high".into(),
        m => m.to_string(),
    }
}

/// `pmset -g batt`'s power source (the quoted name in its first line,
/// `Now drawing from 'AC Power'`) and, if listed, the internal battery's
/// status (the text after the tab of its `-InternalBattery-` line).
///
/// ```
/// use spinext_timing::state::parse_pmset_batt;
/// let t = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining present: true\n";
/// let (source, battery) = parse_pmset_batt(t).unwrap();
/// assert_eq!(source, "AC Power");
/// assert_eq!(battery.as_deref(), Some("100%; charged; 0:00 remaining present: true"));
/// ```
pub fn parse_pmset_batt(text: &str) -> Option<(String, Option<String>)> {
    let first = text.lines().next()?;
    let start = first.find('\'')? + 1;
    let end = start + first[start..].find('\'')?;
    let source = first[start..end].to_string();
    let battery = text
        .lines()
        .find(|l| l.contains("InternalBattery"))
        .and_then(|l| l.split_once('\t'))
        .map(|(_, s)| s.trim().to_string());
    Some((source, battery))
}

/// `pmset -g therm`'s nonempty lines, trimmed and joined with `"; "`.
pub fn parse_pmset_therm(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// The name and pid in `lsappinfo info -only name -only pid` output
/// (`"LSDisplayName"="Finder"` and `"pid"=123` lines).
///
/// ```
/// use spinext_timing::state::parse_lsappinfo_info;
/// let f = parse_lsappinfo_info("\"LSDisplayName\"=\"Finder\"\n\"pid\"=123\n").unwrap();
/// assert_eq!((f.name.as_str(), f.pid), ("Finder", 123));
/// ```
pub fn parse_lsappinfo_info(text: &str) -> Option<Frontmost> {
    let mut name = None;
    let mut pid = None;
    for l in text.lines() {
        if let Some((k, v)) = l.trim().split_once('=') {
            match k.trim_matches('"') {
                "LSDisplayName" => name = Some(v.trim_matches('"').to_string()),
                "pid" => pid = v.trim().parse().ok(),
                _ => {}
            }
        }
    }
    Some(Frontmost {
        name: name?,
        pid: pid?,
    })
}

/// The quoted value of a `"key" = "value"` ioreg line, or `None`.
fn ioreg_string_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = &line[line.find(&format!("\"{key}\""))? + key.len() + 2..];
    let rest = rest.trim_start().strip_prefix('=')?.trim();
    rest.strip_prefix('"')?.strip_suffix('"')
}

/// The GPU's user clients in `ioreg -r -c AGXAccelerator -l` output: the
/// value of each `"IOUserClientCreator" = "pid N, name"` line, sorted,
/// duplicates removed.
///
/// ```
/// use spinext_timing::state::parse_ioreg_gpu_clients;
/// let t = "  |  \"IOUserClientCreator\" = \"pid 2, b\"\n  |  \"IOUserClientCreator\" = \"pid 1, a\"\n  |  \"IOUserClientCreator\" = \"pid 2, b\"\n";
/// assert_eq!(parse_ioreg_gpu_clients(t), vec!["pid 1, a", "pid 2, b"]);
/// ```
pub fn parse_ioreg_gpu_clients(text: &str) -> Vec<String> {
    let mut v: Vec<String> = text
        .lines()
        .filter_map(|l| ioreg_string_value(l, "IOUserClientCreator"))
        .map(str::to_string)
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The `"Device Utilization %"=N` value of the first
/// `PerformanceStatistics` in `ioreg -r -c AGXAccelerator -l` output.
///
/// ```
/// use spinext_timing::state::parse_ioreg_device_utilization;
/// let t = "\"PerformanceStatistics\" = {\"Tiler Utilization %\"=14,\"Device Utilization %\"=40,\"x\"=0}";
/// assert_eq!(parse_ioreg_device_utilization(t), Some(40));
/// ```
pub fn parse_ioreg_device_utilization(text: &str) -> Option<u32> {
    let key = "\"Device Utilization %\"=";
    let rest = &text[text.find(key)? + key.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// `text` without ANSI escape sequences (`ESC [` ... a letter).
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' && it.peek() == Some(&'[') {
            it.next();
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The first nonempty line of `gamepolicyctl game-mode status`, without
/// its color escapes, as `Game mode is off.`.
///
/// ```
/// use spinext_timing::state::parse_game_mode;
/// let t = "Game mode is \u{1b}[0;31moff\u{1b}[0;0m.\u{1b}[0;33m\u{1b}[0;0m\nGame mode enablement ...\n";
/// assert_eq!(parse_game_mode(t).as_deref(), Some("Game mode is off."));
/// ```
pub fn parse_game_mode(text: &str) -> Option<String> {
    strip_ansi(text)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

/// How [`RunState::read`] samples the GPU's utilization: `count` samples
/// `interval` apart, with the harness idle (design/009: 2 s).
#[derive(Clone, Copy, Debug)]
pub struct ReadOptions {
    /// Number of samples of "Device Utilization %". Default 5.
    pub gpu_samples: usize,
    /// Time between samples. Default 0.5 s.
    pub gpu_interval: Duration,
}

impl Default for ReadOptions {
    fn default() -> Self {
        ReadOptions {
            gpu_samples: 5,
            gpu_interval: Duration::from_millis(500),
        }
    }
}

/// The build that is running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    /// The commit.
    pub commit: String,
    /// Where the commit came from: `build-rev.sh` (embedded at build time
    /// from a clean worktree) or `source tree at run time` (`git` in the
    /// crate's source directory when the binary runs).
    pub commit_source: &'static str,
    /// Whether the source tree had uncommitted changes.
    pub dirty: bool,
}

/// The per-run items (design/009, "Machine state", per run).
#[derive(Clone, Debug)]
pub struct RunState {
    /// `getloadavg`: 1, 5 and 15 minutes.
    pub load_average: Item<[f64; 3]>,
    /// `NSProcessInfo.thermalState`: nominal, fair, serious, critical.
    pub thermal_state: Item<String>,
    /// `pmset -g therm`: the warning levels, as [`parse_pmset_therm`].
    pub thermal_warnings: Item<String>,
    /// `NSProcessInfo.isLowPowerModeEnabled`.
    pub low_power_mode: Item<bool>,
    /// `pmset -g`'s `powermode` (0 automatic, 1 low, 2 high).
    pub power_mode: Item<u32>,
    /// `pmset -g batt`'s power source.
    pub power_source: Item<String>,
    /// `pmset -g batt`'s internal battery status.
    pub battery: Item<String>,
    /// `lsappinfo front` and `lsappinfo info -only name -only pid`. Its
    /// name is written only by [`RunState::names`]; [`RunState::items`]
    /// says whether it is the harness.
    pub frontmost: Item<Frontmost>,
    /// The main display's mode's refresh rate
    /// (`CGDisplayModeGetRefreshRate`), Hz.
    pub display_refresh_hz: Item<f64>,
    /// `ioreg -r -c AGXAccelerator -l`: the GPU's user clients, as
    /// [`parse_ioreg_gpu_clients`]. The list is written only by
    /// [`RunState::names`]; [`RunState::items`] gives its length.
    pub gpu_clients: Item<Vec<String>>,
    /// The same node's "Device Utilization %", sampled as [`ReadOptions`]
    /// says, before the run.
    pub gpu_utilization: Item<Vec<u32>>,
    /// The GPU's clock: never readable here (a private interface or root).
    pub gpu_clock: Item<String>,
    /// `gamepolicyctl game-mode status`, when Xcode is installed.
    pub game_mode: Item<String>,
    /// The reading thread's quality of service (`qos_class_self`).
    pub thread_qos: Item<QosClass>,
    /// The reading thread's time-constraint policy (`thread_policy_get`).
    pub thread_time_constraint: Item<PolicyReadback<TimeConstraint>>,
    /// The reading thread's extended policy's `timeshare`
    /// (`thread_policy_get`).
    pub thread_timeshare: Item<PolicyReadback<bool>>,
    /// The process's power assertions (`pmset -g assertions`), where an
    /// activity shows.
    pub activity_assertions: Item<Vec<String>>,
    /// The commit and dirty flag.
    pub build: Item<Build>,
    /// SHA-256 of the running binary (`shasum -a 256`).
    pub binary_sha256: Item<String>,
    /// `release` or `debug` (whether debug assertions are on).
    pub build_profile: String,
    /// Names of `MTL_*` variables in the environment (they change Metal's
    /// behaviour; a timed child runs without them).
    pub mtl_variables: Vec<String>,
    /// `sysctl hw.model`.
    pub model: Item<String>,
    /// `sysctl kern.osproductversion` and `kern.osversion`.
    pub macos_version: Item<String>,
    /// The CPU to core-type map ([`crate::profile::core_map`]).
    pub core_map: Item<CoreMap>,
    /// `NSProcessInfo.systemUptime`, seconds.
    pub uptime_s: Item<f64>,
}

/// The frontmost application: `lsappinfo front`, then `lsappinfo info
/// -only name -only pid` of the ASN it prints.
pub fn frontmost() -> Item<Frontmost> {
    if !cfg!(target_os = "macos") {
        return Err(Unavailable::new("not macOS"));
    }
    let asn = run_command("lsappinfo", &["front"])?;
    let asn = asn.trim();
    if asn.is_empty() || asn == "[ NULL ]" {
        return Err(Unavailable::new("lsappinfo front printed no application"));
    }
    let info = run_command("lsappinfo", &["info", "-only", "name", "-only", "pid", asn])?;
    parse_lsappinfo_info(&info)
        .ok_or_else(|| Unavailable::new(format!("cannot parse lsappinfo info: {info:?}")))
}

fn format_item<T>(item: &Item<T>, f: impl FnOnce(&T) -> String) -> String {
    match item {
        Ok(v) => f(v),
        Err(e) => e.to_string(),
    }
}

impl RunState {
    /// Reads every item. Takes about `gpu_samples * gpu_interval` (the GPU
    /// utilization samples) plus the child processes' time.
    pub fn read(options: &ReadOptions) -> RunState {
        platform::read(options)
    }

    /// Every item as a `(name, value)` pair, in this order; an
    /// unavailable item's value is `unavailable: reason`. These are the
    /// `runs.tsv` items, and they name no process but the harness (D-41):
    /// the frontmost application and the GPU's clients appear only as
    /// `frontmost_is_harness` and `gpu_client_count`, their names in
    /// [`Self::names`].
    ///
    /// | Name | Value |
    /// |---|---|
    /// | `load_average` | the 1, 5 and 15 minute averages, two decimals, separated by spaces: `1.52 1.70 1.81` |
    /// | `thermal_state` | `nominal`, `fair`, `serious`, `critical`, or the state's number |
    /// | `thermal_warnings` | as [`parse_pmset_therm`]: `pmset -g therm`'s nonempty lines joined with `"; "` |
    /// | `low_power_mode` | `true` or `false` |
    /// | `power_mode` | the number and its name: `2 (high)`, as [`power_mode_name`] |
    /// | `power_source` | `pmset -g batt`'s source: `AC Power`, `Battery Power` |
    /// | `battery` | the internal battery's status, as [`parse_pmset_batt`] |
    /// | `frontmost_is_harness` | `true` when the frontmost application's pid is this process's, else `false` |
    /// | `display_refresh_hz` | the main display mode's rate, as Rust prints an `f64`: `120` |
    /// | `gpu_client_count` | the number of distinct GPU user clients (`IOUserClientCreator` values), a decimal integer |
    /// | `gpu_utilization_pct` | the samples of "Device Utilization %", integers separated by spaces |
    /// | `gpu_clock` | always `unavailable: ...` (a private interface or root) |
    /// | `game_mode` | the first line of `gamepolicyctl game-mode status`: `Game mode is off.` |
    /// | `thread_qos` | the reading thread's class: `user-interactive`, ..., as [`QosClass`] prints |
    /// | `thread_time_constraint` | `period P computation C constraint K preemptible B`, or `default (...)` of the same form |
    /// | `thread_timeshare` | `true` or `false`, with ` (default)` when the value is the default |
    /// | `activity_assertions` | this process's `pmset -g assertions` lines joined with `"; "`, or `none` |
    /// | `commit` | the commit's 40 hexadecimal digits |
    /// | `commit_source` | `build-rev.sh` or `source tree at run time` |
    /// | `dirty` | `true` or `false` |
    /// | `binary_sha256` | 64 hexadecimal digits |
    /// | `build_profile` | `release` or `debug` |
    /// | `mtl_variables` | the `MTL_*` variable names joined with `"; "`, or `none` |
    /// | `model` | `sysctl hw.model`: `MacBookPro18,2` |
    /// | `macos_version` | `26.6.2 (25G83)` |
    /// | `core_map` | `cpu:type` pairs separated by spaces: `0:E 1:E 2:P` |
    /// | `uptime_s` | whole seconds since boot |
    pub fn items(&self) -> Vec<(String, String)> {
        let policy = |p: &PolicyReadback<TimeConstraint>| {
            if p.is_default {
                format!("default ({})", p.value)
            } else {
                p.value.to_string()
            }
        };
        let list = |v: &Vec<String>| {
            if v.is_empty() {
                "none".to_string()
            } else {
                v.join("; ")
            }
        };
        let v: Vec<(&str, String)> = vec![
            (
                "load_average",
                format_item(&self.load_average, |l| {
                    format!("{:.2} {:.2} {:.2}", l[0], l[1], l[2])
                }),
            ),
            (
                "thermal_state",
                format_item(&self.thermal_state, String::clone),
            ),
            (
                "thermal_warnings",
                format_item(&self.thermal_warnings, String::clone),
            ),
            (
                "low_power_mode",
                format_item(&self.low_power_mode, bool::to_string),
            ),
            (
                "power_mode",
                format_item(&self.power_mode, |m| {
                    format!("{m} ({})", power_mode_name(*m))
                }),
            ),
            (
                "power_source",
                format_item(&self.power_source, String::clone),
            ),
            ("battery", format_item(&self.battery, String::clone)),
            (
                "frontmost_is_harness",
                format_item(&self.frontmost, |f| {
                    (f.pid == std::process::id()).to_string()
                }),
            ),
            (
                "display_refresh_hz",
                format_item(&self.display_refresh_hz, f64::to_string),
            ),
            (
                "gpu_client_count",
                format_item(&self.gpu_clients, |v| v.len().to_string()),
            ),
            (
                "gpu_utilization_pct",
                format_item(&self.gpu_utilization, |v| {
                    v.iter().map(u32::to_string).collect::<Vec<_>>().join(" ")
                }),
            ),
            ("gpu_clock", format_item(&self.gpu_clock, String::clone)),
            ("game_mode", format_item(&self.game_mode, String::clone)),
            (
                "thread_qos",
                format_item(&self.thread_qos, QosClass::to_string),
            ),
            (
                "thread_time_constraint",
                format_item(&self.thread_time_constraint, policy),
            ),
            (
                "thread_timeshare",
                format_item(&self.thread_timeshare, |p| {
                    format!(
                        "{}{}",
                        p.value,
                        if p.is_default { " (default)" } else { "" }
                    )
                }),
            ),
            (
                "activity_assertions",
                format_item(&self.activity_assertions, list),
            ),
            ("commit", format_item(&self.build, |b| b.commit.clone())),
            (
                "commit_source",
                format_item(&self.build, |b| b.commit_source.to_string()),
            ),
            ("dirty", format_item(&self.build, |b| b.dirty.to_string())),
            (
                "binary_sha256",
                format_item(&self.binary_sha256, String::clone),
            ),
            ("build_profile", self.build_profile.clone()),
            ("mtl_variables", list(&self.mtl_variables)),
            ("model", format_item(&self.model, String::clone)),
            (
                "macos_version",
                format_item(&self.macos_version, String::clone),
            ),
            ("core_map", format_item(&self.core_map, CoreMap::to_string)),
            (
                "uptime_s",
                format_item(&self.uptime_s, |u| format!("{u:.0}")),
            ),
        ];
        v.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }
}

impl RunState {
    /// The items that name processes (D-41), for the local file
    /// `names.local.tsv` only, never `runs.tsv`: `frontmost` (the
    /// application's name and pid, as [`Frontmost`] prints it) and
    /// `gpu_clients` (the `IOUserClientCreator` values, `pid N, name`,
    /// joined with `"; "`, or `none`). An unavailable item's value is
    /// `unavailable: reason`.
    pub fn names(&self) -> Vec<(String, String)> {
        vec![
            (
                "frontmost".to_string(),
                format_item(&self.frontmost, Frontmost::to_string),
            ),
            (
                "gpu_clients".to_string(),
                format_item(&self.gpu_clients, |v| {
                    if v.is_empty() {
                        "none".to_string()
                    } else {
                        v.join("; ")
                    }
                }),
            ),
        ]
    }
}

/// The build profile of this binary: `debug` with debug assertions,
/// else `release`.
pub fn build_profile() -> String {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
    .to_string()
}

/// Names of `MTL_*` variables in this process's environment, sorted.
pub fn mtl_variables() -> Vec<String> {
    let mut v: Vec<String> = std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| k.starts_with("MTL_"))
        .collect();
    v.sort();
    v
}

/// The commit: embedded by `spinext/scripts/build-rev.sh` through the
/// `SPINEXT_TIMING_COMMIT` variable at build time (then clean), else
/// `git rev-parse HEAD` and `git status --porcelain` in this crate's
/// source directory when called.
pub fn build() -> Item<Build> {
    if let Some(c) = option_env!("SPINEXT_TIMING_COMMIT") {
        return Ok(Build {
            commit: c.to_string(),
            commit_source: "build-rev.sh",
            dirty: false,
        });
    }
    let dir = env!("CARGO_MANIFEST_DIR");
    let commit = run_command("git", &["-C", dir, "rev-parse", "HEAD"])?;
    let status = run_command("git", &["-C", dir, "status", "--porcelain"])?;
    Ok(Build {
        commit: commit.trim().to_string(),
        commit_source: "source tree at run time",
        dirty: !status.trim().is_empty(),
    })
}

/// SHA-256 of the running binary, by `shasum -a 256`.
pub fn binary_sha256() -> Item<String> {
    let exe = std::env::current_exe().map_err(|e| Unavailable::new(format!("current_exe: {e}")))?;
    let exe = exe
        .to_str()
        .ok_or_else(|| Unavailable::new("the binary's path is not UTF-8"))?;
    let out = run_command("shasum", &["-a", "256", exe])?;
    out.split_whitespace()
        .next()
        .map(str::to_string)
        .ok_or_else(|| Unavailable::new("shasum printed nothing"))
}
