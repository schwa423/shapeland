// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The measurement of design/004's testing plan: the Metal sort and the
//! bound kernels on this machine's GPU, timed from each command buffer's
//! own GPU start and end times.
//!
//! ```text
//! measure run [--out FILE] [--min-log2 N] [--max-log2 N] [--repeats N]
//!             [--rereads N] [--path NAME | --select NAME:BLOCKS ...]
//!             [--log2s N,...] [--cases LO:DISTRIBUTION,...]
//! measure table FILE
//! measure compare FIRST SECOND
//! measure counters
//! ```
//!
//! `run` measures every configuration, each in a child process (this
//! program again, `measure child ...`) that is killed after
//! [`CHILD_TIMEOUT`], writes every timed sample to a data file, and prints
//! the tables. Metal's API and shader validation are off in the children:
//! every `MTL_*` variable is removed from their environment. Before each
//! child starts, the bytes of the GPU buffers it needs are compared with a
//! quarter of the device's recommended working set, and a configuration
//! above it is skipped and recorded as skipped. The first timeout stops
//! the run.
//!
//! Each child runs its configuration once untimed and checks the output
//! (the sort against `sort_reference`, the bounds against their CPU
//! expectations), then times it `repeats` times, interleaving the
//! measurements of the configuration.
//!
//! The sort is measured with each scatter ([`Ranking`]): the first
//! version's (measurement names as before) and the ranking scatter's
//! (names prefixed `ranked_`), at the same sizes, keys and `lo`. Each is
//! timed three ways: whole in one command buffer; each stage of each pass
//! in its own command buffer; and each stage of each pass in its own
//! compute pass of one command buffer, with GPU timestamps sampled at the
//! start and end of each pass (`sampled_*` and `ticks_*` samples). The
//! timestamps are recorded in ticks. The tables establish the tick rate
//! by comparing each sampled sort's span of timestamps with its command
//! buffer's own GPU start and end times, set it beside the device's
//! stated frequency, and convert ticks to seconds at the measured rate.
//!
//! The look-back path ([`Ranking::LookBack`], names prefixed
//! `lookback_`) is timed the same three ways, its stages being the
//! histogram read (init, histogram and digit starts) and each pass's
//! scatter; after each whole sort its counters are recorded as samples
//! (counts rather than seconds), with measurement names after the path's
//! prefix and `counter_` (`lookback_counter_*` for the default look-back
//! path). `--rereads` sets its re-read limit (default
//! `LookBackOptions::DEFAULT_REREADS`), and `--path` measures one path
//! only.
//!
//! Three more are measured after them at the same sizes, keys and `lo`:
//! the ranking scatter with the threadgroup count (`Count::Threadgroup`,
//! names prefixed `rankedtg_`) at the same block sizes; the look-back path
//! at blocks of 2048, 4096 and 8192 keys besides 256 and 1024 (names
//! prefixed `lookback_`, told apart by the block column); and the
//! look-back path with its block's steps in the two other orders
//! (`PostOrder::CountRankPost`, prefixed `lbcount_`, and
//! `PostOrder::CountPostRank`, prefixed `lbpost_`) at all five block
//! sizes. Tables 10 to 13 set them beside the paths as they are; Tables 1
//! to 9 print the same rows as before.
//!
//! Last come the staged write-outs (`WriteOut::Staged`): the ranking
//! scatter with the threadgroup count (`rankedtgs_`) at the first paths'
//! block sizes, and the look-back path rank then post (`lbstaged_`) and
//! count, post, rank (`lbpoststaged_`) at blocks of 256, 1024 and 2048;
//! and the staged scatter bound (`scatter_staged`) at blocks of 1024 and
//! 2048 with the other bounds. Tables 14 to 17 give the bound beside the
//! copy and 256-stream bounds, each staged variant beside its unstaged
//! twin, the scatter per pass at the largest size, and the look-back
//! counters; Tables 1 to 13 print the same rows as before.
//!
//! `--select NAME:BLOCK,...` (repeatable) measures only the named paths
//! at the given block sizes, and no bounds; with it, `--log2s N,...`
//! limits the sizes and `--cases LO:DISTRIBUTION,...` the (lo,
//! distribution) pairs. Either of those without `--select` is refused.
//!
//! `table` prints every table of `spinext/reports/sort.md` from a data
//! file, the side-by-side tables of the two scatters when the file holds
//! both, and the three-path tables when it holds the look-back path. `compare` prints, for each measurement, whether the median
//! of the second file lies within the range (minimum to maximum) of the
//! first. `counters` prints the device's counter sets and sampling
//! points.

#[cfg(target_os = "macos")]
fn main() {
    macos::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("measure: the Metal sort runs on macOS only");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLDevice, MTLResourceOptions};
    use spinext_sort::metal::testing::bounds::{self, Bounds, Pattern};
    use spinext_sort::metal::testing::timestamps::{self, StageSamples};
    use spinext_sort::metal::testing::{
        CommandQueue, Hooks, MTLCreateSystemDefaultDevice, Ranking, SCAN_MIN_ROWS, commit_and_wait,
        gpu_seconds, read_shared, scan_rows, shared_buffer, write_shared,
    };
    use spinext_sort::metal::{
        Buffer, Count, Device, LookBackOptions, MetalSorter, Path as SortPath, PostOrder, WriteOut,
    };
    use spinext_sort::model::block_count;
    use spinext_sort::suite::{self, Distribution};
    use spinext_sort::{RADIX, ResultBuffer, SortedBits, sort_reference};
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use std::{env, fs, thread};

    /// The largest size design/004 measures: 2²⁴ keys.
    const MAX_LOG2: u32 = 24;
    /// The smallest: 2¹⁶ keys.
    const MIN_LOG2: u32 = 16;
    /// The sizes measured are 2^MIN_LOG2, then every LOG2_STEP powers.
    const LOG2_STEP: usize = 1;
    /// The bits sorted from: all 64 (8 passes), and Spinel's composition
    /// keys (5 passes).
    const LOS: [u32; 2] = [0, 28];
    /// Uniform keys and keys shaped like Spinel's.
    const DISTRIBUTIONS: [Distribution; 2] = [Distribution::Uniform, Distribution::SpinelLike];
    /// The sort's block sizes. design/004 names none for the measurement.
    const BLOCK_SIZES: [usize; 2] = [256, 1024];
    /// The look-back path's block sizes, the larger ones included.
    const LOOKBACK_BLOCKS: [usize; 5] = [256, 1024, 2048, 4096, 8192];
    /// The staged look-back variants' block sizes: those of
    /// [`LOOKBACK_BLOCKS`] whose staged keys fit in threadgroup memory.
    const STAGED_LOOKBACK_BLOCKS: [usize; 3] = [256, 1024, 2048];
    /// The staged scatter bound's block sizes.
    const STAGED_BOUND_BLOCKS: [usize; 2] = [1024, 2048];
    /// The paths of Tables 1 to 13.
    const EARLIER_PATHS: usize = 6;

    /// A measured path: the scatter, the count kernel of the first two
    /// paths, the look-back order, the name `--path` takes, the prefix of
    /// its measurement names, and its block sizes.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Path {
        name: &'static str,
        prefix: &'static str,
        ranking: Ranking,
        count: Count,
        order: PostOrder,
        write: WriteOut,
        blocks: &'static [usize],
    }

    /// The three paths as they are, then the ranking scatter with the
    /// threadgroup count and the look-back path in its two other orders,
    /// then the staged variants of the ranking scatter with the
    /// threadgroup count and of the look-back path in its first and third
    /// orders.
    const PATHS: [Path; 9] = [
        Path {
            name: "one_thread",
            prefix: "",
            ranking: Ranking::OneThread,
            count: Count::OneThread,
            order: PostOrder::RankThenPost,
            write: WriteOut::Direct,
            blocks: &BLOCK_SIZES,
        },
        Path {
            name: "threadgroup",
            prefix: "ranked_",
            ranking: Ranking::Threadgroup,
            count: Count::OneThread,
            order: PostOrder::RankThenPost,
            write: WriteOut::Direct,
            blocks: &BLOCK_SIZES,
        },
        Path {
            name: "lookback",
            prefix: "lookback_",
            ranking: Ranking::LookBack,
            count: Count::OneThread,
            order: PostOrder::RankThenPost,
            write: WriteOut::Direct,
            blocks: &LOOKBACK_BLOCKS,
        },
        Path {
            name: "threadgroup_count",
            prefix: "rankedtg_",
            ranking: Ranking::Threadgroup,
            count: Count::Threadgroup,
            order: PostOrder::RankThenPost,
            write: WriteOut::Direct,
            blocks: &BLOCK_SIZES,
        },
        Path {
            name: "lookback_count_first",
            prefix: "lbcount_",
            ranking: Ranking::LookBack,
            count: Count::OneThread,
            order: PostOrder::CountRankPost,
            write: WriteOut::Direct,
            blocks: &LOOKBACK_BLOCKS,
        },
        Path {
            name: "lookback_post_first",
            prefix: "lbpost_",
            ranking: Ranking::LookBack,
            count: Count::OneThread,
            order: PostOrder::CountPostRank,
            write: WriteOut::Direct,
            blocks: &LOOKBACK_BLOCKS,
        },
        Path {
            name: "threadgroup_count_staged",
            prefix: "rankedtgs_",
            ranking: Ranking::Threadgroup,
            count: Count::Threadgroup,
            order: PostOrder::RankThenPost,
            write: WriteOut::Staged,
            blocks: &BLOCK_SIZES,
        },
        Path {
            name: "lookback_staged",
            prefix: "lbstaged_",
            ranking: Ranking::LookBack,
            count: Count::OneThread,
            order: PostOrder::RankThenPost,
            write: WriteOut::Staged,
            blocks: &STAGED_LOOKBACK_BLOCKS,
        },
        Path {
            name: "lookback_post_first_staged",
            prefix: "lbpoststaged_",
            ranking: Ranking::LookBack,
            count: Count::OneThread,
            order: PostOrder::CountPostRank,
            write: WriteOut::Staged,
            blocks: &STAGED_LOOKBACK_BLOCKS,
        },
    ];

    /// Each staged variant's prefix, its unstaged twin's (the same path,
    /// count and order), and its name in the tables.
    const STAGED_TWINS: [(&str, &str, &str); 3] = [
        ("rankedtgs_", "rankedtg_", "ranking, threadgroup count"),
        ("lbstaged_", "lookback_", "look-back, rank then post"),
        ("lbpoststaged_", "lbpost_", "look-back, count, post, rank"),
    ];

    fn path_named(name: &str) -> Path {
        PATHS
            .into_iter()
            .find(|p| p.name == name)
            .unwrap_or_else(|| panic!("a path, not {name}"))
    }
    /// Timed runs of each measurement, after one untimed run.
    const DEFAULT_REPEATS: usize = 15;
    /// A child is killed after this.
    const CHILD_TIMEOUT: Duration = Duration::from_secs(120);
    /// Marks a sample line in a child's standard output.
    const SAMPLE: &str = "sample\t";
    /// Marks a line in a child's standard output that the parent copies
    /// into the data file's notes.
    const NOTE: &str = "note\t";
    /// Timestamps a sampled sort can write: 8 passes of 3 stages, a start
    /// and an end each.
    const MAX_SAMPLES: usize = 48;
    /// The name of the device's timestamp frequency in a data file's notes.
    const FREQUENCY_NOTE: &str = "timestamp frequency (queryTimestampFrequency, ticks per second)";
    const HEADER: &str = "measurement\tkeys\tlo\tdistribution\tblock\trepeat\tgpu_seconds";
    /// The name of the look-back path's re-read limit in a data file's
    /// notes.
    const REREADS_NOTE: &str = "look-back re-read limit";
    /// The look-back path's counters recorded per whole sort, as
    /// measurement names after the path's prefix and `counter_`
    /// (`lookback_counter_*` for the default look-back path).
    const COUNTERS: [&str; 6] = [
        "started",
        "completed",
        "insertions",
        "found",
        "mismatches",
        "visits",
    ];

    pub fn main() {
        let args: Vec<String> = env::args().skip(1).collect();
        match args.first().map(String::as_str) {
            Some("run") => run(&args[1..]),
            Some("child") => child(&args[1..]),
            Some("table") if args.len() == 2 => {
                print!("{}", tables(&Data::load(&args[1])));
            }
            Some("compare") if args.len() == 3 => {
                print!("{}", compare(&Data::load(&args[1]), &Data::load(&args[2])));
            }
            Some("counters") => {
                let device = MTLCreateSystemDefaultDevice().expect("a Metal device");
                println!("{}", timestamps::support(&device));
            }
            _ => {
                eprintln!(
                    "usage: measure run [--out FILE] [--min-log2 N] [--max-log2 N] [--repeats N] \
                     [--rereads N] [--path NAME | --select NAME:BLOCKS ...] [--log2s N,...] \
                     [--cases LO:DISTRIBUTION,...]\n       \
                     measure table FILE\n       measure compare FIRST SECOND\n       \
                     measure counters"
                );
                std::process::exit(2);
            }
        }
    }

    // ---- The parent ----

    /// One child's work.
    #[derive(Clone, Debug)]
    enum Config {
        /// Every bound kernel at 2^log2 keys, the block-dependent ones at
        /// each of [`BLOCK_SIZES`].
        Bounds { log2: u32 },
        /// The sort, whole and stage by stage.
        Sort {
            log2: u32,
            lo: u32,
            distribution: Distribution,
            block: usize,
            path: Path,
            /// The look-back path's re-read limit.
            rereads: u32,
        },
    }

    impl Config {
        fn args(&self) -> Vec<String> {
            match *self {
                Self::Bounds { log2 } => vec!["bounds".into(), log2.to_string()],
                Self::Sort {
                    log2,
                    lo,
                    distribution,
                    block,
                    path,
                    rereads,
                } => vec![
                    "sort".into(),
                    log2.to_string(),
                    lo.to_string(),
                    distribution.name().into(),
                    block.to_string(),
                    path.name.into(),
                    rereads.to_string(),
                ],
            }
        }

        /// Bytes of every GPU buffer the child allocates.
        fn gpu_bytes(&self) -> usize {
            match *self {
                Self::Bounds { log2 } => {
                    let n = 1usize << log2;
                    // Source, destination, and the read kernel's output
                    // (at most one word per thread, with guards).
                    2 * 8 * n + 8 * (n.div_ceil(bounds::READ_ITEMS) + 64)
                }
                Self::Sort {
                    log2, block, path, ..
                } => {
                    let n = 1usize << log2;
                    let blocks = block_count(n, block);
                    let table = 4 * blocks * RADIX;
                    let chunks = scan_rows(blocks).min(blocks.div_ceil(SCAN_MIN_ROWS));
                    let chunk_totals = 4 * chunks * RADIX;
                    // A, B and the timestamps, then for the look-back path
                    // its two status arrays, histograms, tickets, counters
                    // and control, and the one-word stand-ins for the
                    // first version's buffers; for the others the
                    // sorter's table, chunk totals, digit totals and
                    // control, and the staged sort's own table.
                    let path_bytes = match path.ranking {
                        Ranking::LookBack => 2 * table + 4 * 8 * RADIX + 4 * 64 + 4 * 4,
                        _ => 2 * table + chunk_totals + 4 * RADIX + 64,
                    };
                    2 * 8 * n + 8 * MAX_SAMPLES + path_bytes
                }
            }
        }
    }

    /// Per size: the bounds, the three paths as they are at
    /// [`BLOCK_SIZES`], then every path at each of its other block sizes
    /// and the new paths at all of theirs.
    fn configs(min_log2: u32, max_log2: u32, rereads: u32, only: Option<Path>) -> Vec<Config> {
        let mut out = Vec::new();
        for log2 in (min_log2..=max_log2).step_by(LOG2_STEP) {
            out.push(Config::Bounds { log2 });
            let sort = |block, lo, distribution, path| Config::Sort {
                log2,
                lo,
                distribution,
                block,
                path,
                rereads,
            };
            // The earlier runs' order.
            for block in BLOCK_SIZES {
                for lo in LOS {
                    for distribution in DISTRIBUTIONS {
                        for path in &PATHS[..3] {
                            if only.is_none_or(|p| p == *path) {
                                out.push(sort(block, lo, distribution, *path));
                            }
                        }
                    }
                }
            }
            for block in LOOKBACK_BLOCKS {
                for (i, path) in PATHS.iter().enumerate() {
                    let earlier = i < 3 && BLOCK_SIZES.contains(&block);
                    if !path.blocks.contains(&block) || earlier || only.is_some_and(|p| p != *path)
                    {
                        continue;
                    }
                    for lo in LOS {
                        for distribution in DISTRIBUTIONS {
                            out.push(sort(block, lo, distribution, *path));
                        }
                    }
                }
            }
        }
        out
    }

    /// Rows chosen on the command line (`--select`, `--log2s`,
    /// `--cases`): paths at given block sizes, at given sizes and given
    /// (lo, distribution) pairs, with no bounds.
    #[derive(Default)]
    struct Selection {
        /// Each path with its block sizes, in the order given.
        rows: Vec<(Path, Vec<usize>)>,
        /// Sizes as powers of two; empty for every size from the minimum
        /// to the maximum.
        log2s: Vec<u32>,
        /// (lo, distribution) pairs; empty for every pair.
        cases: Vec<(u32, Distribution)>,
    }

    impl Selection {
        /// `NAME:BLOCK,BLOCK...`: a path and some of its block sizes.
        fn add_rows(&mut self, value: &str) {
            let (name, blocks) = value.split_once(':').expect("NAME:BLOCKS");
            let path = path_named(name);
            let blocks: Vec<usize> = blocks
                .split(',')
                .map(|b| b.parse().expect("a block size"))
                .collect();
            for b in &blocks {
                assert!(path.blocks.contains(b), "{name} is not measured at {b}");
            }
            self.rows.push((path, blocks));
        }

        /// `N,N...`: sizes as powers of two.
        fn add_sizes(&mut self, value: &str) {
            self.log2s.extend(
                value
                    .split(',')
                    .map(|l| l.parse::<u32>().expect("a number")),
            );
        }

        /// `LO:DISTRIBUTION,...`: (lo, distribution) pairs.
        fn add_cases(&mut self, value: &str) {
            for case in value.split(',') {
                let (lo, name) = case.split_once(':').expect("LO:DISTRIBUTION");
                let lo: u32 = lo.parse().expect("a number");
                assert!(LOS.contains(&lo), "lo {lo} is not measured");
                let distribution = DISTRIBUTIONS
                    .into_iter()
                    .find(|d| d.name() == name)
                    .expect("a distribution");
                self.cases.push((lo, distribution));
            }
        }

        fn describe(&self) -> String {
            let rows: Vec<String> = self
                .rows
                .iter()
                .map(|(p, b)| format!("{} at {b:?}", p.name))
                .collect();
            format!(
                "{}; log2 sizes {:?}; cases {:?}",
                rows.join(", "),
                self.log2s,
                self.cases
                    .iter()
                    .map(|(lo, d)| format!("lo {lo} {}", d.name()))
                    .collect::<Vec<_>>()
            )
        }

        fn configs(&self, min_log2: u32, max_log2: u32, rereads: u32) -> Vec<Config> {
            let log2s = if self.log2s.is_empty() {
                (min_log2..=max_log2).collect()
            } else {
                self.log2s.clone()
            };
            let cases = if self.cases.is_empty() {
                LOS.into_iter()
                    .flat_map(|lo| DISTRIBUTIONS.map(|d| (lo, d)))
                    .collect()
            } else {
                self.cases.clone()
            };
            let mut out = Vec::new();
            for log2 in log2s {
                for (path, blocks) in &self.rows {
                    for &block in blocks {
                        for &(lo, distribution) in &cases {
                            out.push(Config::Sort {
                                log2,
                                lo,
                                distribution,
                                block,
                                path: *path,
                                rereads,
                            });
                        }
                    }
                }
            }
            out
        }
    }

    fn shell(program: &str, args: &[&str]) -> String {
        Command::new(program)
            .args(args)
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .replace('\n', "; ")
            })
            .unwrap_or_else(|e| format!("({program} failed: {e})"))
    }

    /// The CPU use of every process together, and of the Rust compiler
    /// and Cargo, from `ps`, in percent of one core. Process names are
    /// not recorded.
    fn cpu_use() -> String {
        Command::new("ps")
            .args(["-Ao", "%cpu=,comm="])
            .output()
            .map(|o| {
                let (mut all, mut rust) = (0.0, 0.0);
                for line in String::from_utf8_lossy(&o.stdout).lines() {
                    let line = line.trim();
                    let (cpu, comm) = line.split_once(' ').unwrap_or((line, ""));
                    let cpu: f64 = cpu.parse().unwrap_or(0.0);
                    all += cpu;
                    let name = comm.trim().rsplit('/').next().unwrap_or("");
                    if name == "rustc" || name == "cargo" || name == "clippy-driver" {
                        rust += cpu;
                    }
                }
                format!("all processes {all:.0}%, rustc and cargo {rust:.0}%")
            })
            .unwrap_or_else(|e| format!("(ps failed: {e})"))
    }

    fn run(args: &[String]) {
        let mut out_path = "sort-measurement.tsv".to_owned();
        let mut min_log2 = MIN_LOG2;
        let mut max_log2 = MAX_LOG2;
        let mut repeats = DEFAULT_REPEATS;
        let mut rereads = LookBackOptions::DEFAULT_REREADS;
        let mut path = None;
        let mut selection = Selection::default();
        let mut i = 0;
        while i < args.len() {
            let value = args.get(i + 1).expect("a value after each option");
            match args[i].as_str() {
                "--out" => out_path = value.clone(),
                "--min-log2" => min_log2 = value.parse().expect("a number"),
                "--max-log2" => max_log2 = value.parse().expect("a number"),
                "--repeats" => repeats = value.parse().expect("a number"),
                "--rereads" => rereads = value.parse().expect("a number"),
                "--path" => path = Some(path_named(value)),
                "--select" => selection.add_rows(value),
                "--log2s" => selection.add_sizes(value),
                "--cases" => selection.add_cases(value),
                other => panic!("unknown option {other}"),
            }
            i += 2;
        }
        assert!(
            min_log2 >= MIN_LOG2 && max_log2 <= MAX_LOG2,
            "design/004's sizes are 2^{MIN_LOG2} to 2^{MAX_LOG2}"
        );
        assert!(
            selection
                .log2s
                .iter()
                .all(|l| (MIN_LOG2..=MAX_LOG2).contains(l)),
            "design/004's sizes are 2^{MIN_LOG2} to 2^{MAX_LOG2}"
        );
        assert!(
            selection.rows.is_empty() || path.is_none(),
            "--select and --path together"
        );
        assert!(
            !selection.rows.is_empty()
                || (selection.log2s.is_empty() && selection.cases.is_empty()),
            "--log2s and --cases need --select"
        );
        assert!(repeats >= 1);
        let device = MTLCreateSystemDefaultDevice().expect("a Metal device");
        let working_set = device.recommendedMaxWorkingSetSize() as usize;
        let limit = working_set / 4;
        let started = Instant::now();

        let mut meta = String::new();
        let mut note = |key: &str, value: String| {
            writeln!(meta, "# {key}: {value}").unwrap();
        };
        note(
            "program",
            "spinext/crates/spinext-sort/examples/measure.rs".into(),
        );
        note("date", shell("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]));
        note("commit", shell("git", &["rev-parse", "--short", "HEAD"]));
        note(
            "uncommitted changes in the crate",
            shell(
                "git",
                &["status", "--porcelain", "--", "spinext/crates/spinext-sort"],
            ),
        );
        note("machine", shell("sysctl", &["-n", "hw.model"]));
        note("chip", shell("sysctl", &["-n", "machdep.cpu.brand_string"]));
        note("memory bytes", shell("sysctl", &["-n", "hw.memsize"]));
        note("os", shell("sw_vers", &["-productVersion"]));
        note("os build", shell("sw_vers", &["-buildVersion"]));
        note("rustc", shell("rustc", &["-V"]));
        note("metal device", device.name().to_string());
        note("recommended working set bytes", working_set.to_string());
        note("buffer limit bytes (a quarter of it)", limit.to_string());
        note(
            "validation",
            "off: MTL_* variables removed from every child's environment".into(),
        );
        note(
            "storage",
            "keys in shared buffers; tables in private buffers".into(),
        );
        note("repeats", format!("{repeats} timed after 1 untimed"));
        note("load before", shell("uptime", &[]));
        note("cores", shell("sysctl", &["-n", "hw.ncpu"]));
        note("cpu use before (100% is one core)", cpu_use());
        note("thermal before", shell("pmset", &["-g", "therm"]));
        let support = timestamps::support(&device);
        note("counter support", support.to_string());
        note(FREQUENCY_NOTE, support.timestamp_frequency.to_string());
        note(REREADS_NOTE, rereads.to_string());
        note(
            "paths",
            path.map_or("all".to_owned(), |p| p.name.to_owned()),
        );
        let configs = if selection.rows.is_empty() {
            configs(min_log2, max_log2, rereads, path)
        } else {
            note("selection", selection.describe());
            selection.configs(min_log2, max_log2, rereads)
        };

        let mut rows = String::new();
        for config in configs {
            let bytes = config.gpu_bytes();
            let args = config.args();
            if bytes > limit {
                eprintln!(
                    "skipped {}: {bytes} bytes of buffers above {limit}",
                    args.join(" ")
                );
                writeln!(meta, "# skipped: {} ({bytes} bytes)", args.join(" ")).unwrap();
                continue;
            }
            let t = Instant::now();
            let (samples, notes) = run_child(&args, repeats);
            for n in notes {
                writeln!(meta, "# child note: {}: {n}", args.join(" ")).unwrap();
            }
            eprintln!(
                "{}: {} samples, {:.1} s, {bytes} bytes of buffers",
                args.join(" "),
                samples.lines().count(),
                t.elapsed().as_secs_f64()
            );
            rows.push_str(&samples);
        }

        let mut meta_after = String::new();
        writeln!(meta_after, "# load after: {}", shell("uptime", &[])).unwrap();
        writeln!(
            meta_after,
            "# cpu use after (100% is one core): {}",
            cpu_use()
        )
        .unwrap();
        writeln!(
            meta_after,
            "# thermal after: {}",
            shell("pmset", &["-g", "therm"])
        )
        .unwrap();
        writeln!(
            meta_after,
            "# wall seconds: {:.0}",
            started.elapsed().as_secs_f64()
        )
        .unwrap();
        let text = format!("{meta}{meta_after}{HEADER}\n{rows}");
        fs::write(&out_path, &text).expect("the data file is written");
        eprintln!("wrote {out_path}");
        print!("{}", tables(&Data::parse(&text)));
    }

    fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    }

    /// Runs one child and returns its sample rows, without the marker,
    /// and its notes. Exits the program on a timeout or a failed child.
    fn run_child(args: &[String], repeats: usize) -> (String, Vec<String>) {
        let mut command = Command::new(env::current_exe().expect("this program's path"));
        command.arg("child").arg(repeats.to_string()).args(args);
        for (key, _) in env::vars_os() {
            if key.to_string_lossy().starts_with("MTL_") {
                command.env_remove(key);
            }
        }
        let start = Instant::now();
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the child starts");
        let stdout = drain(child.stdout.take());
        let stderr = drain(child.stderr.take());
        let status = loop {
            if let Some(status) = child.try_wait().expect("the child's status") {
                break status;
            }
            if start.elapsed() >= CHILD_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!(
                    "TIMEOUT: {} killed after {CHILD_TIMEOUT:?}\n{}\n{}",
                    args.join(" "),
                    stdout.join().unwrap_or_default(),
                    stderr.join().unwrap_or_default()
                );
                std::process::exit(3);
            }
            thread::sleep(Duration::from_millis(20));
        };
        let out = stdout.join().unwrap_or_default();
        let err = stderr.join().unwrap_or_default();
        if !status.success() {
            eprintln!("FAILED: {} ({status})\n{out}\n{err}", args.join(" "));
            std::process::exit(4);
        }
        let samples = out
            .lines()
            .filter_map(|l| l.strip_prefix(SAMPLE))
            .map(|l| format!("{l}\n"))
            .collect();
        let notes = out
            .lines()
            .filter_map(|l| l.strip_prefix(NOTE))
            .map(str::to_owned)
            .collect();
        (samples, notes)
    }

    // ---- The child ----

    fn child(args: &[String]) {
        let repeats: usize = args[0].parse().expect("repeats");
        let log2: u32 = args[2].parse().expect("log2");
        assert!(log2 <= MAX_LOG2);
        let device = MTLCreateSystemDefaultDevice().expect("a Metal device");
        let queue = device.newCommandQueue().expect("a command queue");
        match args[1].as_str() {
            "bounds" => child_bounds(&device, &queue, 1 << log2, repeats),
            "sort" => {
                let lo: u32 = args[3].parse().expect("lo");
                let distribution = DISTRIBUTIONS
                    .into_iter()
                    .find(|d| d.name() == args[4])
                    .expect("a distribution");
                let block: usize = args[5].parse().expect("block");
                let path = path_named(&args[6]);
                let rereads: u32 = args[7].parse().expect("rereads");
                let sort = SortConfig {
                    n: 1 << log2,
                    lo,
                    distribution,
                    block,
                    path,
                };
                if path.ranking == Ranking::LookBack {
                    child_sort_lookback(&device, &queue, &sort, rereads, repeats);
                } else {
                    child_sort(&device, &queue, &sort, repeats);
                }
            }
            other => panic!("unknown child {other}"),
        }
    }

    fn sample(
        measurement: &str,
        keys: usize,
        lo: &str,
        dist: &str,
        block: &str,
        repeat: usize,
        s: f64,
    ) {
        println!("{SAMPLE}{measurement}\t{keys}\t{lo}\t{dist}\t{block}\t{repeat}\t{s}");
    }

    fn private_buffer(device: &Device, bytes: usize) -> Retained<Buffer> {
        device
            .newBufferWithLength_options(bytes.max(4), MTLResourceOptions::StorageModePrivate)
            .expect("a private buffer")
    }

    fn read_keys(buffer: &Buffer, n: usize) -> Vec<u64> {
        let mut out = vec![0u64; n];
        // SAFETY: every caller passes a buffer made by `shared_buffer`
        // whose command buffers have all completed.
        unsafe { read_shared(buffer, &mut out) };
        out
    }

    /// One bound, run once: its GPU seconds.
    fn time_bound(
        queue: &CommandQueue,
        encode: &dyn Fn(&spinext_sort::metal::CommandBuffer),
    ) -> f64 {
        autoreleasepool(|_| {
            let command_buffer = queue.commandBuffer().expect("a command buffer");
            encode(&command_buffer);
            commit_and_wait(&command_buffer).expect("the bound completes");
            gpu_seconds(&command_buffer)
        })
    }

    /// A bound's name, its block size or "-", and its block size and
    /// pattern for the blocked copy and the scatters.
    type BoundRun = (String, String, Option<(usize, Pattern)>);

    fn child_bounds(device: &Device, queue: &CommandQueue, n: usize, repeats: usize) {
        let bounds = Bounds::new(device).expect("the bound kernels");
        let keys = suite::generate(Distribution::Uniform, n, 0, 0x626f_756e_6473 ^ n as u64);
        let src = shared_buffer(device, &keys);
        let dst = shared_buffer(device, &vec![0u64; n]);
        let read_out = shared_buffer(device, &vec![0u64; bounds.read_out_len(n)]);

        // Each bound: its name, block size, and how it is encoded and
        // checked.
        let mut names: Vec<BoundRun> = Vec::new();
        names.push(("read".into(), "-".into(), None));
        names.push(("copy".into(), "-".into(), None));
        for block in BLOCK_SIZES {
            names.push((
                "copy_blocked".into(),
                block.to_string(),
                Some((block, Pattern::Identity)),
            ));
        }
        names.push((
            "scatter_identity".into(),
            "-".into(),
            Some((1, Pattern::Identity)),
        ));
        for block in BLOCK_SIZES {
            names.push((
                "scatter_shuffled".into(),
                block.to_string(),
                Some((block, Pattern::Shuffled)),
            ));
        }
        names.push((
            "scatter_streams".into(),
            "-".into(),
            Some((1, Pattern::Streams)),
        ));
        for block in STAGED_BOUND_BLOCKS {
            names.push((
                "scatter_staged".into(),
                block.to_string(),
                Some((block, Pattern::Identity)),
            ));
        }

        let encode = |name: &str,
                      kind: Option<(usize, Pattern)>,
                      cb: &spinext_sort::metal::CommandBuffer| {
            match (name, kind) {
                ("read", _) => bounds.encode_read(cb, &src, n, &read_out),
                ("copy", _) => bounds.encode_copy(cb, &src, &dst, n),
                ("copy_blocked", Some((block, _))) => {
                    bounds.encode_copy_blocked(cb, &src, &dst, n, block)
                }
                ("scatter_staged", Some((block, _))) => {
                    bounds.encode_scatter_staged(cb, &src, &dst, n, block)
                }
                (_, Some((block, pattern))) => {
                    bounds.encode_scatter(cb, &src, &dst, n, block, pattern)
                }
                _ => unreachable!(),
            }
        };

        // Untimed: run each once and check its output.
        for (name, _, kind) in &names {
            time_bound(queue, &|cb| encode(name, *kind, cb));
            if name == "read" {
                let mut out = vec![0u64; bounds.read_out_len(n)];
                // SAFETY: made by `shared_buffer`; its command buffer
                // completed.
                unsafe { read_shared(&read_out, &mut out) };
                assert_eq!(
                    out,
                    bounds::read_expected(&keys, bounds.simd_width()),
                    "read"
                );
                continue;
            }
            let out = read_keys(&dst, n);
            let ok = match kind {
                Some((block, _)) if name == "scatter_staged" => {
                    (0..n).all(|i| out[bounds::staged_destination(i, n, *block)] == keys[i])
                }
                Some((block, pattern)) if name != "copy_blocked" => {
                    (0..n).all(|i| out[bounds::destination(i, n, *block, *pattern)] == keys[i])
                }
                _ => out == keys,
            };
            assert!(ok, "{name}: output differs from the CPU's");
        }
        for repeat in 0..repeats {
            for (name, block, kind) in &names {
                let s = time_bound(queue, &|cb| encode(name, *kind, cb));
                sample(name, n, "-", "-", block, repeat, s);
            }
        }
    }

    /// For a threadgroup scatter, at the smallest size, lo 0 and uniform
    /// keys only, a note of the scatter kernel's threadgroup memory (with
    /// validation off, as in every child) and the device's limit.
    fn note_threadgroup_memory(sorter: &MetalSorter, config: &SortConfig) {
        let first = config.n == 1 << MIN_LOG2
            && config.lo == 0
            && config.distribution == Distribution::Uniform
            && config.path.ranking != Ranking::OneThread;
        if first {
            let (used, limit) = sorter.scatter_threadgroup_memory();
            println!(
                "{NOTE}scatter threadgroup memory of {}: {used} of {limit} bytes",
                config.path.name
            );
        }
    }

    /// One sort configuration of a child.
    struct SortConfig {
        n: usize,
        lo: u32,
        distribution: Distribution,
        block: usize,
        path: Path,
    }

    fn child_sort(device: &Device, queue: &CommandQueue, config: &SortConfig, repeats: usize) {
        let &SortConfig {
            n,
            lo,
            distribution,
            block,
            path,
        } = config;
        let sort_path = match path.ranking {
            Ranking::OneThread => SortPath::Reference,
            Ranking::Threadgroup => SortPath::Ranking {
                count: path.count,
                write: path.write,
            },
            Ranking::LookBack => {
                unreachable!("the look-back path is measured by child_sort_lookback")
            }
        };
        let sorter = MetalSorter::new(device, block, n, sort_path).expect("a sorter");
        note_threadgroup_memory(&sorter, config);
        let pre = path.prefix;
        let name = |m: &str| format!("{pre}{m}");
        let keys = suite::generate(
            distribution,
            n,
            lo,
            0x736f_7274 ^ n as u64 ^ (lo as u64) << 40,
        );
        let mut expected = keys.clone();
        sort_reference(&mut expected, lo);
        let a = shared_buffer(device, &keys);
        let b = shared_buffer(device, &vec![0u64; n]);
        let table = private_buffer(device, 4 * block_count(n, block) * RADIX);
        let bits = SortedBits::new(lo).expect("lo below 64");
        let (lo_s, dist_s, block_s) = (lo.to_string(), distribution.name(), block.to_string());

        let refill = || {
            // SAFETY: made by `shared_buffer`; every command buffer that
            // uses it has completed (each is waited for).
            unsafe { write_shared(&a, &keys) };
        };
        let result = |r: ResultBuffer| match r {
            ResultBuffer::A => read_keys(&a, n),
            ResultBuffer::B => read_keys(&b, n),
        };

        // The whole sort in one command buffer.
        let whole = || -> (f64, ResultBuffer) {
            refill();
            autoreleasepool(|_| {
                let command_buffer = queue.commandBuffer().expect("a command buffer");
                let r = sorter.sort(&command_buffer, &a, &b, n, lo).expect("a sort");
                commit_and_wait(&command_buffer).expect("the sort completes");
                (gpu_seconds(&command_buffer), r)
            })
        };
        // The same passes, each stage in its own command buffer, each
        // waited for: the GPU seconds of all counts, all scans and all
        // scatters.
        let staged = || -> ([f64; 3], ResultBuffer) {
            refill();
            let mut seconds = [0.0; 3];
            let (mut src, mut dst) = (&a, &b);
            for digit in bits.digits() {
                for (stage, s) in seconds.iter_mut().enumerate() {
                    autoreleasepool(|_| {
                        let command_buffer = queue.commandBuffer().expect("a command buffer");
                        match stage {
                            0 => sorter.encode_count(&command_buffer, src, n, digit, &table),
                            1 => sorter.encode_scan(&command_buffer, &table, block_count(n, block)),
                            _ => sorter.encode_scatter(&command_buffer, src, dst, n, digit, &table),
                        }
                        commit_and_wait(&command_buffer).expect("the stage completes");
                        *s += gpu_seconds(&command_buffer);
                    });
                }
                (src, dst) = (dst, src);
            }
            (seconds, bits.result_buffer())
        };

        // The same passes, each stage in its own compute pass of one
        // command buffer, with a timestamp at the start and end of each:
        // the command buffer's GPU seconds and start time, and the
        // timestamps in ticks.
        let passes = bits.passes() as usize;
        let samples = match StageSamples::new(device, MAX_SAMPLES) {
            Ok(s) => Some(s),
            Err(e) => {
                println!("{NOTE}no sampled form: {e}");
                None
            }
        };
        let sampled = |samples: &StageSamples| -> (f64, f64, Vec<Option<u64>>, ResultBuffer) {
            refill();
            autoreleasepool(|_| {
                let command_buffer = queue.commandBuffer().expect("a command buffer");
                let r = sorter
                    .sort_sampled(&command_buffer, &a, &b, n, lo, samples)
                    .expect("a sort");
                commit_and_wait(&command_buffer).expect("the sort completes");
                (
                    gpu_seconds(&command_buffer),
                    command_buffer.GPUStartTime(),
                    samples.resolve(6 * passes),
                    r,
                )
            })
        };

        // Untimed: each form once, checked against the oracle.
        let (_, r) = whole();
        assert!(
            result(r) == expected,
            "the sort differs from sort_reference"
        );
        let (_, r) = staged();
        assert!(
            result(r) == expected,
            "the staged sort differs from sort_reference"
        );
        if let Some(samples) = &samples {
            let (_, _, ticks, r) = sampled(samples);
            assert!(
                result(r) == expected,
                "the sampled sort differs from sort_reference"
            );
            let invalid = ticks.iter().filter(|t| t.is_none()).count();
            if invalid > 0 {
                println!(
                    "{NOTE}{invalid} of {} timestamps zero or failed in the untimed run",
                    ticks.len()
                );
            }
        }

        for repeat in 0..repeats {
            let (s, _) = whole();
            sample(&name("sort"), n, &lo_s, dist_s, &block_s, repeat, s);
            let (stages, _) = staged();
            for (m, s) in ["stage_count", "stage_scan", "stage_scatter"]
                .iter()
                .zip(stages)
            {
                sample(&name(m), n, &lo_s, dist_s, &block_s, repeat, s);
            }
            let Some(samples) = &samples else {
                continue;
            };
            let (whole_s, start_s, ticks, _) = sampled(samples);
            sample(
                &name("sampled_whole"),
                n,
                &lo_s,
                dist_s,
                &block_s,
                repeat,
                whole_s,
            );
            let Some(ticks) = ticks.into_iter().collect::<Option<Vec<u64>>>() else {
                sample(
                    &name("invalid_samples"),
                    n,
                    &lo_s,
                    dist_s,
                    &block_s,
                    repeat,
                    1.0,
                );
                continue;
            };
            // Ticks of each stage summed over the passes, and from the
            // first pass's start to the last pass's end.
            let mut stage_ticks = [0u64; 3];
            for (k, pair) in ticks.as_chunks::<2>().0.iter().enumerate() {
                stage_ticks[k % 3] += pair[1].saturating_sub(pair[0]);
            }
            let span = ticks[ticks.len() - 1].saturating_sub(ticks[0]);
            for (m, t) in [
                ("ticks_count", stage_ticks[0]),
                ("ticks_scan", stage_ticks[1]),
                ("ticks_scatter", stage_ticks[2]),
                ("ticks_span", span),
            ] {
                sample(&name(m), n, &lo_s, dist_s, &block_s, repeat, t as f64);
            }
            // The first timestamp read as nanoseconds, less the command
            // buffer's start time in seconds: near zero if the timestamps
            // count nanoseconds of the clock the host times Metal reports
            // are taken from.
            sample(
                &name("start_offset_ns"),
                n,
                &lo_s,
                dist_s,
                &block_s,
                repeat,
                ticks[0] as f64 / 1e9 - start_s,
            );
        }
    }

    /// The look-back path's child: the sort whole, stage by stage in
    /// separate command buffers (the histogram read, then each pass's
    /// scatter), and stage by stage in sampled compute passes of one
    /// command buffer; the counters after each whole sort.
    fn child_sort_lookback(
        device: &Device,
        queue: &CommandQueue,
        config: &SortConfig,
        rereads: u32,
        repeats: usize,
    ) {
        let &SortConfig {
            n,
            lo,
            distribution,
            block,
            path,
        } = config;
        let options = LookBackOptions {
            rereads,
            order: path.order,
            write: path.write,
        };
        let sorter =
            MetalSorter::new(device, block, n, SortPath::LookBack(options)).expect("a sorter");
        note_threadgroup_memory(&sorter, config);
        let name = |m: &str| format!("{}{m}", path.prefix);
        let keys = suite::generate(
            distribution,
            n,
            lo,
            0x736f_7274 ^ n as u64 ^ (lo as u64) << 40,
        );
        let mut expected = keys.clone();
        sort_reference(&mut expected, lo);
        let a = shared_buffer(device, &keys);
        let b = shared_buffer(device, &vec![0u64; n]);
        let bits = SortedBits::new(lo).expect("lo below 64");
        let stages = sorter.stages(lo);
        let (lo_s, dist_s, block_s) = (lo.to_string(), distribution.name(), block.to_string());
        let refill = || {
            // SAFETY: made by `shared_buffer`; every command buffer that
            // uses it has completed (each is waited for).
            unsafe { write_shared(&a, &keys) };
        };
        let result = |r: ResultBuffer| match r {
            ResultBuffer::A => read_keys(&a, n),
            ResultBuffer::B => read_keys(&b, n),
        };
        let counters = || {
            // SAFETY: every command buffer the sorter used has completed.
            unsafe { sorter.lookback_counters() }.expect("look-back counters")
        };

        let whole = || -> (f64, ResultBuffer) {
            refill();
            autoreleasepool(|_| {
                let command_buffer = queue.commandBuffer().expect("a command buffer");
                let r = sorter.sort(&command_buffer, &a, &b, n, lo).expect("a sort");
                commit_and_wait(&command_buffer).expect("the sort completes");
                (gpu_seconds(&command_buffer), r)
            })
        };
        let staged = || -> Vec<f64> {
            refill();
            (0..stages)
                .map(|stage| {
                    autoreleasepool(|_| {
                        let command_buffer = queue.commandBuffer().expect("a command buffer");
                        sorter.encode_lookback_stage(&command_buffer, &a, &b, n, lo, stage);
                        commit_and_wait(&command_buffer).expect("the stage completes");
                        gpu_seconds(&command_buffer)
                    })
                })
                .collect()
        };
        let samples = match StageSamples::new(device, MAX_SAMPLES) {
            Ok(s) => Some(s),
            Err(e) => {
                println!("{NOTE}no sampled form: {e}");
                None
            }
        };
        let sampled = |samples: &StageSamples| -> (f64, f64, Vec<Option<u64>>, ResultBuffer) {
            refill();
            autoreleasepool(|_| {
                let command_buffer = queue.commandBuffer().expect("a command buffer");
                let r = sorter
                    .sort_sampled(&command_buffer, &a, &b, n, lo, samples)
                    .expect("a sort");
                commit_and_wait(&command_buffer).expect("the sort completes");
                (
                    gpu_seconds(&command_buffer),
                    command_buffer.GPUStartTime(),
                    samples.resolve(2 * stages),
                    r,
                )
            })
        };

        // Untimed: each form once, checked against the oracle.
        let (_, r) = whole();
        assert!(
            result(r) == expected,
            "the sort differs from sort_reference"
        );
        assert_eq!(counters().mismatches, 0, "a mismatched post");
        staged();
        assert!(
            result(bits.result_buffer()) == expected,
            "the staged sort differs from sort_reference"
        );
        if let Some(samples) = &samples {
            let (_, _, ticks, r) = sampled(samples);
            assert!(
                result(r) == expected,
                "the sampled sort differs from sort_reference"
            );
            let invalid = ticks.iter().filter(|t| t.is_none()).count();
            if invalid > 0 {
                println!(
                    "{NOTE}{invalid} of {} timestamps zero or failed in the untimed run",
                    ticks.len()
                );
            }
        }

        let put = |m: &str, repeat: usize, v: f64| {
            sample(&name(m), n, &lo_s, dist_s, &block_s, repeat, v);
        };
        for repeat in 0..repeats {
            let (s, _) = whole();
            put("sort", repeat, s);
            let c = counters();
            assert_eq!(c.mismatches, 0, "a mismatched post");
            for (m, v) in COUNTERS.iter().zip([
                c.started,
                c.completed,
                c.insertions,
                c.found_posted,
                c.mismatches,
                c.visits,
            ]) {
                put(&format!("counter_{m}"), repeat, v as f64);
            }
            let st = staged();
            put("stage_histogram", repeat, st[0]);
            put("stage_scatter", repeat, st[1..].iter().sum());
            for (p, s) in st[1..].iter().enumerate() {
                put(&format!("stage_pass{p}"), repeat, *s);
            }
            let Some(samples) = &samples else {
                continue;
            };
            let (whole_s, start_s, ticks, _) = sampled(samples);
            put("sampled_whole", repeat, whole_s);
            let Some(ticks) = ticks.into_iter().collect::<Option<Vec<u64>>>() else {
                put("invalid_samples", repeat, 1.0);
                continue;
            };
            let spans: Vec<u64> = ticks
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| pair[1].saturating_sub(pair[0]))
                .collect();
            put("ticks_histogram", repeat, spans[0] as f64);
            put(
                "ticks_scatter",
                repeat,
                spans[1..].iter().sum::<u64>() as f64,
            );
            for (p, t) in spans[1..].iter().enumerate() {
                put(&format!("ticks_pass{p}"), repeat, *t as f64);
            }
            let span = ticks[ticks.len() - 1].saturating_sub(ticks[0]);
            put("ticks_span", repeat, span as f64);
            put("start_offset_ns", repeat, ticks[0] as f64 / 1e9 - start_s);
        }
    }

    // ---- Tables from a data file ----

    /// Samples by measurement key.
    #[derive(Default)]
    struct Data {
        meta: Vec<(String, String)>,
        samples: BTreeMap<Key, Vec<f64>>,
    }

    /// (measurement, keys, lo, distribution, block), as in the data file.
    type Key = (String, usize, String, String, String);

    impl Data {
        fn load(path: &str) -> Self {
            Self::parse(&fs::read_to_string(path).expect("the data file is read"))
        }

        fn parse(text: &str) -> Self {
            let mut data = Self::default();
            for line in text.lines() {
                if let Some(m) = line.strip_prefix("# ") {
                    if let Some((k, v)) = m.split_once(": ") {
                        data.meta.push((k.to_owned(), v.to_owned()));
                    }
                    continue;
                }
                if line == HEADER || line.is_empty() {
                    continue;
                }
                let f: Vec<&str> = line.split('\t').collect();
                assert_eq!(f.len(), 7, "a row of seven fields: {line}");
                let key = (
                    f[0].to_owned(),
                    f[1].parse().expect("keys"),
                    f[2].to_owned(),
                    f[3].to_owned(),
                    f[4].to_owned(),
                );
                data.samples
                    .entry(key)
                    .or_default()
                    .push(f[6].parse().expect("seconds"));
            }
            data
        }

        fn stats(&self, key: &Key) -> Option<Stats> {
            self.samples.get(key).map(|s| Stats::of(s))
        }

        fn sizes(&self) -> Vec<usize> {
            let mut sizes: Vec<usize> = self.samples.keys().map(|k| k.1).collect();
            sizes.sort_unstable();
            sizes.dedup();
            sizes
        }
    }

    #[derive(Clone, Copy)]
    struct Stats {
        median: f64,
        min: f64,
        max: f64,
    }

    impl Stats {
        fn of(samples: &[f64]) -> Self {
            let mut s = samples.to_vec();
            s.sort_by(f64::total_cmp);
            let m = s.len() / 2;
            let median = if s.len() % 2 == 1 {
                s[m]
            } else {
                (s[m - 1] + s[m]) / 2.0
            };
            Self {
                median,
                min: s[0],
                max: s[s.len() - 1],
            }
        }

        /// The range as percentages below and above the median.
        fn spread(&self) -> String {
            format!(
                "-{:.0}/+{:.0}%",
                100.0 * (self.median - self.min) / self.median,
                100.0 * (self.max - self.median) / self.median
            )
        }
    }

    /// `x` to three significant digits.
    fn sig3(x: f64) -> String {
        if x == 0.0 || !x.is_finite() {
            return format!("{x}");
        }
        let digits = 2 - x.abs().log10().floor() as i32;
        if digits <= 0 {
            let p = 10f64.powi(-digits);
            format!("{}", (x / p).round() * p)
        } else {
            format!("{:.*}", digits as usize, x)
        }
    }

    fn log2_label(n: usize) -> String {
        format!("2^{}", n.trailing_zeros())
    }

    /// Bytes moved per key by the formula of design/004 and the survey:
    /// 8 per key read and 8 per key written; the first two paths' sort
    /// 24 per pass; the look-back path 8 for the histogram read and 16 per
    /// pass (keys only; Table 9 accounts the status words).
    fn bytes_per_key(measurement: &str, lo: &str) -> f64 {
        match measurement {
            "read" => 8.0,
            "sort" | "ranked_sort" | "rankedtg_sort" => {
                let lo: u32 = lo.parse().expect("lo");
                24.0 * SortedBits::new(lo).unwrap().passes() as f64
            }
            "lookback_sort" | "lbcount_sort" | "lbpost_sort" => {
                let lo: u32 = lo.parse().expect("lo");
                8.0 + 16.0 * SortedBits::new(lo).unwrap().passes() as f64
            }
            _ => 16.0,
        }
    }

    fn key(m: &str, n: usize, lo: &str, d: &str, b: &str) -> Key {
        (m.to_owned(), n, lo.to_owned(), d.to_owned(), b.to_owned())
    }

    /// The bounds, each with its block size or "-", in table order.
    fn bound_list() -> Vec<(String, String)> {
        let mut v = vec![
            ("read".to_owned(), "-".to_owned()),
            ("copy".into(), "-".into()),
        ];
        for b in BLOCK_SIZES {
            v.push(("copy_blocked".into(), b.to_string()));
        }
        v.push(("scatter_identity".into(), "-".into()));
        for b in BLOCK_SIZES {
            v.push(("scatter_shuffled".into(), b.to_string()));
        }
        v.push(("scatter_streams".into(), "-".into()));
        v
    }

    fn sort_list(data: &Data, n: usize) -> Vec<(String, String, String)> {
        sort_list_of(data, n, "sort")
    }

    /// The (lo, distribution, block) of every sort of `n` keys with a
    /// `measurement` sample.
    fn sort_list_of(data: &Data, n: usize, measurement: &str) -> Vec<(String, String, String)> {
        let mut v = Vec::new();
        for block in BLOCK_SIZES {
            for lo in LOS {
                for d in DISTRIBUTIONS {
                    let k = key(
                        measurement,
                        n,
                        &lo.to_string(),
                        d.name(),
                        &block.to_string(),
                    );
                    if data.samples.contains_key(&k) {
                        v.push((lo.to_string(), d.name().to_owned(), block.to_string()));
                    }
                }
            }
        }
        v
    }

    fn rate(
        data: &Data,
        m: &str,
        n: usize,
        lo: &str,
        d: &str,
        b: &str,
    ) -> Option<(Stats, f64, f64)> {
        let s = data.stats(&key(m, n, lo, d, b))?;
        let keys_per_s = n as f64 / s.median;
        let bytes_per_s = keys_per_s * bytes_per_key(m, lo);
        Some((s, keys_per_s, bytes_per_s))
    }

    fn tables(data: &Data) -> String {
        let mut o = String::new();
        let w = &mut o;
        writeln!(w, "Machine and run:\n").unwrap();
        for (k, v) in &data.meta {
            writeln!(w, "- {k}: {v}").unwrap();
        }

        writeln!(
            w,
            "\nTable 1. Bounds: GPU time (median of the repeats and the range \
             around it), keys per second and bytes moved per second \
             (8 bytes a key for read, 16 for the others).\n"
        )
        .unwrap();
        writeln!(w, "| keys | bound | block | ms | range | Gkeys/s | GB/s |").unwrap();
        writeln!(w, "|---|---|---|---|---|---|---|").unwrap();
        for n in data.sizes() {
            for (m, b) in bound_list() {
                if let Some((s, k, by)) = rate(data, &m, n, "-", "-", &b) {
                    writeln!(
                        w,
                        "| {} | {m} | {b} | {} | {} | {} | {} |",
                        log2_label(n),
                        sig3(s.median * 1e3),
                        s.spread(),
                        sig3(k / 1e9),
                        sig3(by / 1e9)
                    )
                    .unwrap();
                }
            }
        }

        writeln!(
            w,
            "\nTable 2. The sort, one command buffer: GPU time, keys per second, \
             bytes moved per second (24 bytes a key a pass: 5 passes at lo 28, \
             8 at lo 0), and the sort's bytes per second as a fraction of each \
             bound's at the same size (the blocked copy and the shuffled \
             scatter at the sort's block size).\n"
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | ms | range | Mkeys/s | GB/s | \
             /read | /copy | /copy_blocked | /scatter_identity | /scatter_shuffled | /scatter_streams |"
        )
        .unwrap();
        writeln!(
            w,
            "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        )
        .unwrap();
        for n in data.sizes() {
            for (lo, d, b) in sort_list(data, n) {
                let Some((s, k, by)) = rate(data, "sort", n, &lo, &d, &b) else {
                    continue;
                };
                let mut ratios = String::new();
                for (m, mb) in [
                    ("read", "-"),
                    ("copy", "-"),
                    ("copy_blocked", b.as_str()),
                    ("scatter_identity", "-"),
                    ("scatter_shuffled", b.as_str()),
                    ("scatter_streams", "-"),
                ] {
                    match rate(data, m, n, "-", "-", mb) {
                        Some((_, _, bound)) => write!(ratios, " {:.3} |", by / bound).unwrap(),
                        None => ratios.push_str(" n/a |"),
                    }
                }
                writeln!(
                    w,
                    "| {} | {lo} | {d} | {b} | {} | {} | {} | {} |{ratios}",
                    log2_label(n),
                    sig3(s.median * 1e3),
                    s.spread(),
                    sig3(k / 1e6),
                    sig3(by / 1e9),
                )
                .unwrap();
            }
        }

        writeln!(
            w,
            "\nTable 3. The sort stage by stage: each stage of each pass in its \
             own command buffer, waited for before the next is committed; GPU \
             time summed over the passes (median and range of the repeats), the \
             three stages' medians summed, the one-command-buffer sort's median, \
             and each stage's share of the summed medians.\n"
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | count ms | range | scan ms | range | \
             scatter ms | range | sum ms | whole ms | count % | scan % | scatter % |"
        )
        .unwrap();
        writeln!(
            w,
            "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
        )
        .unwrap();
        for n in data.sizes() {
            for (lo, d, b) in sort_list(data, n) {
                let st: Vec<Stats> = ["stage_count", "stage_scan", "stage_scatter"]
                    .iter()
                    .filter_map(|m| data.stats(&key(m, n, &lo, &d, &b)))
                    .collect();
                let Some(whole) = data.stats(&key("sort", n, &lo, &d, &b)) else {
                    continue;
                };
                if st.len() != 3 {
                    continue;
                }
                let sum: f64 = st.iter().map(|s| s.median).sum();
                writeln!(
                    w,
                    "| {} | {lo} | {d} | {b} | {} | {} | {} | {} | {} | {} | {} | {} | {:.0} | {:.0} | {:.0} |",
                    log2_label(n),
                    sig3(st[0].median * 1e3),
                    st[0].spread(),
                    sig3(st[1].median * 1e3),
                    st[1].spread(),
                    sig3(st[2].median * 1e3),
                    st[2].spread(),
                    sig3(sum * 1e3),
                    sig3(whole.median * 1e3),
                    100.0 * st[0].median / sum,
                    100.0 * st[1].median / sum,
                    100.0 * st[2].median / sum,
                )
                .unwrap();
            }
        }
        side_by_side(data, w);
        lookback_tables(data, w);
        new_tables(data, w);
        staged_tables(data, w);
        o
    }

    /// The tables comparing the two scatters, when `data` holds samples
    /// of the ranking scatter.
    fn side_by_side(data: &Data, w: &mut String) {
        if !data.samples.keys().any(|k| k.0 == "ranked_sort") {
            return;
        }
        let stated: Option<f64> = data
            .meta
            .iter()
            .find(|(k, _)| k == FREQUENCY_NOTE)
            .and_then(|(_, v)| v.parse().ok());
        let paths = [("first", ""), ("ranked", "ranked_")];
        let median = |m: &str, n: usize, lo: &str, d: &str, b: &str| {
            data.stats(&key(m, n, lo, d, b)).map(|s| s.median)
        };
        // The tick rate this run measured: for each sort sampled, its
        // median span of timestamps in ticks over its sampled command
        // buffer's median GPU seconds; the median of those.
        let mut rates = Vec::new();
        for n in data.sizes() {
            for (lo, d, b) in sort_list_of(data, n, "ranked_sort") {
                for (_, pre) in paths {
                    let m = |s: &str| median(&format!("{pre}{s}"), n, &lo, &d, &b);
                    if let Some((t, s)) = m("ticks_span").zip(m("sampled_whole")) {
                        rates.push(t / s);
                    }
                }
            }
        }
        let frequency = (!rates.is_empty()).then(|| Stats::of(&rates).median);

        writeln!(
            w,
            "\nTable 4. The two scatters side by side, the sort in one command \
             buffer: the first version's (one thread per block) and the \
             ranking scatter's (one threadgroup per block), at the same \
             sizes, keys and lo; GPU time (median and range), keys per \
             second, the first version's median over the ranking scatter's, \
             and each one's bytes per second as a fraction of the same bounds \
             as Table 2 (copy, the blocked copy and the shuffled scatter at \
             the sort's block size, and the 256-stream scatter).\n"
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | first ms | range | ranked ms | range | \
             first Mkeys/s | ranked Mkeys/s | first/ranked | \
             first /copy | ranked /copy | first /copy_blocked | ranked /copy_blocked | \
             first /scatter_shuffled | ranked /scatter_shuffled | \
             first /scatter_streams | ranked /scatter_streams |"
        )
        .unwrap();
        writeln!(w, "|{}", "---|".repeat(19)).unwrap();
        for n in data.sizes() {
            for (lo, d, b) in sort_list_of(data, n, "ranked_sort") {
                let (Some((fs, fk, fb)), Some((rs, rk, rb))) = (
                    rate(data, "sort", n, &lo, &d, &b),
                    rate(data, "ranked_sort", n, &lo, &d, &b),
                ) else {
                    continue;
                };
                let mut ratios = String::new();
                for (m, mb) in [
                    ("copy", "-"),
                    ("copy_blocked", b.as_str()),
                    ("scatter_shuffled", b.as_str()),
                    ("scatter_streams", "-"),
                ] {
                    match rate(data, m, n, "-", "-", mb) {
                        Some((_, _, bound)) => {
                            write!(ratios, " {:.3} | {:.3} |", fb / bound, rb / bound).unwrap()
                        }
                        None => ratios.push_str(" n/a | n/a |"),
                    }
                }
                writeln!(
                    w,
                    "| {} | {lo} | {d} | {b} | {} | {} | {} | {} | {} | {} | {:.2} |{ratios}",
                    log2_label(n),
                    sig3(fs.median * 1e3),
                    fs.spread(),
                    sig3(rs.median * 1e3),
                    rs.spread(),
                    sig3(fk / 1e6),
                    sig3(rk / 1e6),
                    fs.median / rs.median,
                )
                .unwrap();
            }
        }

        writeln!(
            w,
            "\nTable 5. Stage by stage, both scatters, two ways: each stage of \
             each pass in its own command buffer (\"separate\", as Table 3), \
             and each stage of each pass in its own compute pass of one \
             command buffer, timed by GPU timestamps at each pass's start and \
             end (\"sampled\", ticks converted at the rate Table 6 measures{}). \
             Times are summed over the passes (medians of the \
             repeats); shares are of each way's own sum of the three stages. \
             \"sampled cb\" is that command buffer's GPU time; \"whole\" is the \
             sort in one compute pass (Tables 2 and 4).\n",
            frequency.map_or(" (none: no sampled rows)".to_owned(), |f| format!(
                ", {f:.6e} ticks per second"
            ))
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | scatter | separate count ms | scan ms | scatter ms | \
             count % | scan % | scatter % | sampled count ms | scan ms | scatter ms | \
             count % | scan % | scatter % | sampled sum ms | sampled cb ms | whole ms |"
        )
        .unwrap();
        writeln!(w, "|{}", "---|".repeat(20)).unwrap();
        for n in data.sizes() {
            for (lo, d, b) in sort_list_of(data, n, "ranked_sort") {
                for (path, pre) in paths {
                    let m = |s: &str| median(&format!("{pre}{s}"), n, &lo, &d, &b);
                    let separate: Option<Vec<f64>> = ["stage_count", "stage_scan", "stage_scatter"]
                        .iter()
                        .map(|s| m(s))
                        .collect();
                    let sampled: Option<Vec<f64>> = ["ticks_count", "ticks_scan", "ticks_scatter"]
                        .iter()
                        .map(|s| Some(m(s)? / frequency?))
                        .collect();
                    let cells = |v: &Option<Vec<f64>>| match v {
                        Some(v) => {
                            let sum: f64 = v.iter().sum();
                            format!(
                                "{} | {} | {} | {:.0} | {:.0} | {:.0}",
                                sig3(v[0] * 1e3),
                                sig3(v[1] * 1e3),
                                sig3(v[2] * 1e3),
                                100.0 * v[0] / sum,
                                100.0 * v[1] / sum,
                                100.0 * v[2] / sum
                            )
                        }
                        None => "n/a | n/a | n/a | n/a | n/a | n/a".to_owned(),
                    };
                    let ms = |x: Option<f64>| x.map_or("n/a".to_owned(), |x| sig3(x * 1e3));
                    writeln!(
                        w,
                        "| {} | {lo} | {d} | {b} | {path} | {} | {} | {} | {} | {} |",
                        log2_label(n),
                        cells(&separate),
                        cells(&sampled),
                        ms(sampled.as_ref().map(|v| v.iter().sum())),
                        ms(m("sampled_whole")),
                        ms(m("sort")),
                    )
                    .unwrap();
                }
            }
        }

        writeln!(
            w,
            "\nTable 6. The tick rate: for each sampled sort, the span from \
             the first pass's start timestamp to the last pass's end, in \
             ticks, over the same command buffer's GPU time (`GPUEndTime - \
             GPUStartTime`), both medians; that ratio over the device's \
             stated frequency ({}); and the first timestamp read as \
             nanoseconds less the command buffer's `GPUStartTime` (median, \
             in microseconds). The median of the ratios, {}, is the rate \
             Table 5 uses. Repeats with a zero or failed timestamp are \
             counted, and left out of Tables 5 and 6.\n",
            stated.map_or("not recorded".to_owned(), |f| format!(
                "{f} ticks per second from `queryTimestampFrequency`"
            )),
            frequency.map_or("none".to_owned(), |f| format!("{f:.6e}"))
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | scatter | span ticks / cb s | / stated | \
             start offset us (ns reading) | repeats with invalid timestamps |"
        )
        .unwrap();
        writeln!(w, "|{}", "---|".repeat(9)).unwrap();
        for n in data.sizes() {
            for (lo, d, b) in sort_list_of(data, n, "ranked_sort") {
                for (path, pre) in paths {
                    let m = |s: &str| median(&format!("{pre}{s}"), n, &lo, &d, &b);
                    let invalid = data
                        .samples
                        .get(&key(&format!("{pre}invalid_samples"), n, &lo, &d, &b))
                        .map_or(0, Vec::len);
                    let rate = m("ticks_span").zip(m("sampled_whole")).map(|(t, s)| t / s);
                    writeln!(
                        w,
                        "| {} | {lo} | {d} | {b} | {path} | {} | {} | {} | {invalid} |",
                        log2_label(n),
                        rate.map_or("n/a".to_owned(), |r| format!("{r:.6e}")),
                        rate.zip(stated)
                            .map_or("n/a".to_owned(), |(r, f)| format!("{:.4}", r / f)),
                        m("start_offset_ns")
                            .map_or("n/a".to_owned(), |x| format!("{:.1}", x * 1e6)),
                    )
                    .unwrap();
                }
            }
        }
    }

    /// The tables of the look-back path beside the other two, when `data`
    /// holds samples of it.
    fn lookback_tables(data: &Data, w: &mut String) {
        if !data.samples.keys().any(|k| k.0 == "lookback_sort") {
            return;
        }
        let rereads = data
            .meta
            .iter()
            .find(|(k, _)| k == REREADS_NOTE)
            .map_or("not recorded", |(_, v)| v.as_str());
        let median = |m: &str, n: usize, lo: &str, d: &str, b: &str| {
            data.stats(&key(m, n, lo, d, b)).map(|s| s.median)
        };
        let ms = |x: Option<f64>| x.map_or("n/a".to_owned(), |x| sig3(x * 1e3));
        // The tick rate of the look-back path's sampled sorts, as Table 6
        // measures it.
        let mut rates = Vec::new();
        for n in data.sizes() {
            for (lo, d, b) in sort_list_of(data, n, "lookback_sort") {
                let m = |s: &str| median(&format!("lookback_{s}"), n, &lo, &d, &b);
                if let Some((t, s)) = m("ticks_span").zip(m("sampled_whole")) {
                    rates.push(t / s);
                }
            }
        }
        let frequency = (!rates.is_empty()).then(|| Stats::of(&rates).median);

        writeln!(
            w,
            "\nTable 7. The three paths side by side, the sort in one command \
             buffer: the first version, the ranking scatter, and the look-back \
             path (re-read limit {rereads}), at the same sizes, keys and lo; GPU \
             time (medians; the look-back path's range), the look-back path's \
             keys per second, the other two medians over its median, its bytes \
             of keys moved per key (one read for the histograms, then a read \
             and a write a pass: 8 + 16 P), and its bytes per second at that \
             count as a fraction of each bound, as in Table 2. Status words \
             are not counted here; Table 9 gives them.\n"
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | first ms | ranked ms | lookback ms | range | \
             lookback Mkeys/s | first/lookback | ranked/lookback | bytes/key | \
             /read | /copy | /copy_blocked | /scatter_identity | /scatter_shuffled | /scatter_streams |"
        )
        .unwrap();
        writeln!(w, "|{}", "---|".repeat(18)).unwrap();
        for n in data.sizes() {
            for (lo, d, b) in sort_list_of(data, n, "lookback_sort") {
                let Some((ls, lk, lb)) = rate(data, "lookback_sort", n, &lo, &d, &b) else {
                    continue;
                };
                let first = median("sort", n, &lo, &d, &b);
                let ranked = median("ranked_sort", n, &lo, &d, &b);
                let ratio = |x: Option<f64>| {
                    x.map_or("n/a".to_owned(), |x| format!("{:.2}", x / ls.median))
                };
                let mut ratios = String::new();
                for (m, mb) in [
                    ("read", "-"),
                    ("copy", "-"),
                    ("copy_blocked", b.as_str()),
                    ("scatter_identity", "-"),
                    ("scatter_shuffled", b.as_str()),
                    ("scatter_streams", "-"),
                ] {
                    match rate(data, m, n, "-", "-", mb) {
                        Some((_, _, bound)) => write!(ratios, " {:.3} |", lb / bound).unwrap(),
                        None => ratios.push_str(" n/a |"),
                    }
                }
                writeln!(
                    w,
                    "| {} | {lo} | {d} | {b} | {} | {} | {} | {} | {} | {} | {} | {} |{ratios}",
                    log2_label(n),
                    ms(first),
                    ms(ranked),
                    sig3(ls.median * 1e3),
                    ls.spread(),
                    sig3(lk / 1e6),
                    ratio(first),
                    ratio(ranked),
                    bytes_per_key("lookback_sort", &lo),
                )
                .unwrap();
            }
        }

        writeln!(
            w,
            "\nTable 8. The look-back path stage by stage: the histogram read \
             (init, histogram and digit starts) and the scatters, each in its \
             own command buffer (\"separate\") and each in its own compute pass \
             of one command buffer timed by GPU timestamps (\"sampled\", ticks \
             converted at {}), medians of the repeats, with each way's share \
             of the histogram; each pass's scatter from the timestamps; the \
             sampled command buffer's GPU time; the whole sort's; and, for the \
             ranking path, the count and scan stages it replaces and its \
             scatter (separate command buffers, Table 5).\n",
            frequency.map_or("no rate: no sampled rows".to_owned(), |f| format!(
                "{f:.6e} ticks per second, measured as in Table 6 on this path's rows"
            ))
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | separate histogram ms | scatter ms | histogram % | \
             sampled histogram ms | scatter ms | histogram % | sampled scatter per pass ms | \
             sampled cb ms | whole ms | ranked count+scan ms | ranked scatter ms |"
        )
        .unwrap();
        writeln!(w, "|{}", "---|".repeat(15)).unwrap();
        for n in data.sizes() {
            for (lo, d, b) in sort_list_of(data, n, "lookback_sort") {
                let m = |s: &str| median(&format!("lookback_{s}"), n, &lo, &d, &b);
                let share = |h: Option<f64>, s: Option<f64>| {
                    h.zip(s).map_or("n/a".to_owned(), |(h, s)| {
                        format!("{:.0}", 100.0 * h / (h + s))
                    })
                };
                let (sh, ss) = (m("stage_histogram"), m("stage_scatter"));
                let ticks = |s: &str| Some(m(s)? / frequency?);
                let (th, ts) = (ticks("ticks_histogram"), ticks("ticks_scatter"));
                let passes = SortedBits::new(lo.parse().expect("lo")).unwrap().passes();
                let per_pass: Vec<String> = (0..passes)
                    .map(|p| ms(ticks(&format!("ticks_pass{p}"))))
                    .collect();
                let ranked = |s: &str| median(&format!("ranked_{s}"), n, &lo, &d, &b);
                let count_scan = ranked("stage_count")
                    .zip(ranked("stage_scan"))
                    .map(|(c, s)| c + s);
                writeln!(
                    w,
                    "| {} | {lo} | {d} | {b} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    log2_label(n),
                    ms(sh),
                    ms(ss),
                    share(sh, ss),
                    ms(th),
                    ms(ts),
                    share(th, ts),
                    per_pass.join(", "),
                    ms(m("sampled_whole")),
                    ms(m("sort")),
                    ms(count_scan),
                    ms(ranked("stage_scatter")),
                )
                .unwrap();
            }
        }

        writeln!(
            w,
            "\nTable 9. The look-back path's counters, per whole sort (median \
             over the repeats, and the range): block-passes (blocks times \
             passes), fallbacks started and completed, the fallbacks started \
             per block-pass, insertions (status words a fallback posted before \
             their block did), blocks that found their own words already \
             posted by a fallback, the earlier blocks visited per block-pass, \
             the most mismatched posts in any repeat (must be 0), and the bytes \
             per key the status words and fallbacks move as accounted here: per \
             pass and block, 1 KB for each of its two posts, its zeroing of the \
             other array and each block it visits, plus 1 KB per block for the \
             histogram's zeroing of the first array, and 8 bytes per key a \
             fallback reads.\n"
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | block-passes | started | range | completed | \
             started / block-pass | insertions | found posted | found / block-pass | \
             visits / block-pass | mismatches | status and fallback bytes/key |"
        )
        .unwrap();
        writeln!(w, "|{}", "---|".repeat(15)).unwrap();
        for n in data.sizes() {
            for (lo, d, b) in sort_list_of(data, n, "lookback_sort") {
                let get =
                    |s: &str| data.stats(&key(&format!("lookback_counter_{s}"), n, &lo, &d, &b));
                let (
                    Some(started),
                    Some(completed),
                    Some(ins),
                    Some(found),
                    Some(mism),
                    Some(visits),
                ) = (
                    get("started"),
                    get("completed"),
                    get("insertions"),
                    get("found"),
                    get("mismatches"),
                    get("visits"),
                )
                else {
                    continue;
                };
                let block: usize = b.parse().expect("block");
                let passes = SortedBits::new(lo.parse().expect("lo")).unwrap().passes() as f64;
                let blocks = n.div_ceil(block) as f64;
                let block_passes = blocks * passes;
                let status_bytes = (block_passes * 3.0 + visits.median + blocks) * 1024.0
                    + started.median * block as f64 * 8.0;
                writeln!(
                    w,
                    "| {} | {lo} | {d} | {b} | {} | {} | {} to {} | {} | {:.3} | {} | {} | {:.4} | {:.2} | {} | {:.1} |",
                    log2_label(n),
                    block_passes,
                    started.median,
                    started.min,
                    started.max,
                    completed.median,
                    started.median / block_passes,
                    ins.median,
                    found.median,
                    found.median / block_passes,
                    visits.median / block_passes,
                    mism.max,
                    status_bytes / n as f64,
                )
                .unwrap();
            }
        }
    }

    /// A look-back variant's counters per whole sort (medians over the
    /// repeats), per block-pass, and its status and fallback bytes per key
    /// as Table 9 accounts them.
    struct CounterRow {
        started: f64,
        found: f64,
        visits: f64,
        status_bytes: f64,
        mismatches: f64,
    }

    fn counter_row(
        data: &Data,
        prefix: &str,
        n: usize,
        lo: &str,
        d: &str,
        b: &str,
    ) -> Option<CounterRow> {
        let get = |s: &str| data.stats(&key(&format!("{prefix}counter_{s}"), n, lo, d, b));
        let (started, found, visits, mism) = (
            get("started")?,
            get("found")?,
            get("visits")?,
            get("mismatches")?,
        );
        let block: usize = b.parse().expect("block");
        let passes = SortedBits::new(lo.parse().expect("lo")).unwrap().passes() as f64;
        let blocks = n.div_ceil(block) as f64;
        let block_passes = blocks * passes;
        let status_bytes = (block_passes * 3.0 + visits.median + blocks) * 1024.0
            + started.median * block as f64 * 8.0;
        Some(CounterRow {
            started: started.median / block_passes,
            found: found.median / block_passes,
            visits: visits.median / block_passes,
            status_bytes: status_bytes / n as f64,
            mismatches: mism.max,
        })
    }

    /// The (lo, distribution, block) of every sort of `n` keys with a
    /// `measurement` sample, at the block sizes `blocks`.
    fn sorts_at(
        data: &Data,
        n: usize,
        measurement: &str,
        blocks: &[usize],
    ) -> Vec<(String, String, String)> {
        let mut v = Vec::new();
        for block in blocks {
            for lo in LOS {
                for d in DISTRIBUTIONS {
                    let k = key(
                        measurement,
                        n,
                        &lo.to_string(),
                        d.name(),
                        &block.to_string(),
                    );
                    if data.samples.contains_key(&k) {
                        v.push((lo.to_string(), d.name().to_owned(), block.to_string()));
                    }
                }
            }
        }
        v
    }

    /// Tables 10 to 13: the ranking scatter with the threadgroup count, the
    /// look-back path's larger blocks, its other orders, and every path's
    /// whole-sort medians by size.
    fn new_tables(data: &Data, w: &mut String) {
        let median = |m: &str, n: usize, lo: &str, d: &str, b: &str| {
            data.stats(&key(m, n, lo, d, b)).map(|s| s.median)
        };
        let ms = |x: Option<f64>| x.map_or("n/a".to_owned(), |x| sig3(x * 1e3));
        let ratio = |a: Option<f64>, b: Option<f64>| {
            a.zip(b)
                .map_or("n/a".to_owned(), |(a, b)| format!("{:.2}", a / b))
        };

        if data.samples.keys().any(|k| k.0 == "rankedtg_sort") {
            writeln!(
                w,
                "\nTable 10. The ranking scatter with the threadgroup count \
                 (`sort_count_grouped`, one threadgroup per block) beside the \
                 ranking scatter as it is (`sort_count`, one thread per block): \
                 the count stage summed over the passes, each stage in its own \
                 command buffer (medians), the two counts' ratio, the new \
                 path's scan and scatter stages and its count's share of the \
                 three, and the whole sort in one command buffer for both \
                 (medians; the new path's range) and their ratio.\n"
            )
            .unwrap();
            writeln!(
                w,
                "| keys | lo | keys from | block | count ms as is | count ms grouped | as is / grouped | \
                 scan ms | scatter ms | grouped count % | ranked whole ms | grouped whole ms | range | \
                 ranked / grouped |"
            )
            .unwrap();
            writeln!(w, "|{}", "---|".repeat(14)).unwrap();
            for n in data.sizes() {
                for (lo, d, b) in sorts_at(data, n, "rankedtg_sort", &BLOCK_SIZES) {
                    let old = |s: &str| median(&format!("ranked_{s}"), n, &lo, &d, &b);
                    let new = |s: &str| median(&format!("rankedtg_{s}"), n, &lo, &d, &b);
                    let Some(whole) = data.stats(&key("rankedtg_sort", n, &lo, &d, &b)) else {
                        continue;
                    };
                    let share = new("stage_count")
                        .zip(new("stage_scan"))
                        .zip(new("stage_scatter"))
                        .map_or("n/a".to_owned(), |((c, s), t)| {
                            format!("{:.0}", 100.0 * c / (c + s + t))
                        });
                    writeln!(
                        w,
                        "| {} | {lo} | {d} | {b} | {} | {} | {} | {} | {} | {share} | {} | {} | {} | {} |",
                        log2_label(n),
                        ms(old("stage_count")),
                        ms(new("stage_count")),
                        ratio(old("stage_count"), new("stage_count")),
                        ms(new("stage_scan")),
                        ms(new("stage_scatter")),
                        ms(old("sort")),
                        sig3(whole.median * 1e3),
                        whole.spread(),
                        ratio(old("sort"), Some(whole.median)),
                    )
                    .unwrap();
                }
            }
        }

        if data
            .samples
            .keys()
            .any(|k| k.0 == "lookback_sort" && k.4 != "256" && k.4 != "1024")
        {
            writeln!(
                w,
                "\nTable 11. The look-back path (rank, then post) at each block \
                 size: the whole sort (median and range), keys per second, the \
                 histogram read and the scatters (each in its own command \
                 buffer, the scatters summed over the passes), and per \
                 block-pass the fallbacks started, the blocks that found their \
                 own words posted by a fallback and the earlier blocks visited; \
                 the status and fallback bytes per key as Table 9 accounts \
                 them; the most mismatched posts in a repeat (must be 0); and \
                 the ranking scatter's whole sort at blocks of 1024 over this \
                 row's.\n"
            )
            .unwrap();
            writeln!(
                w,
                "| keys | lo | keys from | block | whole ms | range | Mkeys/s | histogram ms | \
                 scatters ms | started / block-pass | found / block-pass | visits / block-pass | \
                 status B/key | mismatches | ranked 1024 / this |"
            )
            .unwrap();
            writeln!(w, "|{}", "---|".repeat(15)).unwrap();
            for n in data.sizes() {
                for (lo, d, b) in sorts_at(data, n, "lookback_sort", &LOOKBACK_BLOCKS) {
                    let Some(whole) = data.stats(&key("lookback_sort", n, &lo, &d, &b)) else {
                        continue;
                    };
                    let m = |s: &str| median(&format!("lookback_{s}"), n, &lo, &d, &b);
                    let c = counter_row(data, "lookback_", n, &lo, &d, &b);
                    let cells = c.map_or("n/a | n/a | n/a | n/a | n/a".to_owned(), |c| {
                        format!(
                            "{:.3} | {:.3} | {:.2} | {:.1} | {}",
                            c.started, c.found, c.visits, c.status_bytes, c.mismatches
                        )
                    });
                    writeln!(
                        w,
                        "| {} | {lo} | {d} | {b} | {} | {} | {} | {} | {} | {cells} | {} |",
                        log2_label(n),
                        sig3(whole.median * 1e3),
                        whole.spread(),
                        sig3(n as f64 / whole.median / 1e6),
                        ms(m("stage_histogram")),
                        ms(m("stage_scatter")),
                        ratio(
                            median("ranked_sort", n, &lo, &d, "1024"),
                            Some(whole.median)
                        ),
                    )
                    .unwrap();
                }
            }
        }

        let orders = [
            ("rank, post", "lookback_"),
            ("count, rank, post", "lbcount_"),
            ("count, post, rank", "lbpost_"),
        ];
        if data
            .samples
            .keys()
            .any(|k| k.0 == "lbcount_sort" || k.0 == "lbpost_sort")
        {
            writeln!(
                w,
                "\nTable 12. The look-back path's three orders of a block's steps \
                 before its walk back, at each block size: rank then post (as \
                 built); count the digits first with threadgroup atomics, rank, \
                 then post the counted values; count, post, then rank. The \
                 whole sort (median and range), the scatters summed over the \
                 passes (each in its own command buffer), the counters per \
                 block-pass and status bytes per key as in Table 11, and the \
                 whole sort and the scatters over the first order's.\n"
            )
            .unwrap();
            writeln!(
                w,
                "| keys | lo | keys from | block | order | whole ms | range | scatters ms | \
                 started / block-pass | found / block-pass | visits / block-pass | status B/key | \
                 mismatches | whole / first order's | scatters / first order's |"
            )
            .unwrap();
            writeln!(w, "|{}", "---|".repeat(15)).unwrap();
            for n in data.sizes() {
                for (lo, d, b) in sorts_at(data, n, "lookback_sort", &LOOKBACK_BLOCKS) {
                    let base = |s: &str| median(&format!("lookback_{s}"), n, &lo, &d, &b);
                    for (order, pre) in orders {
                        let Some(whole) = data.stats(&key(&format!("{pre}sort"), n, &lo, &d, &b))
                        else {
                            continue;
                        };
                        let m = |s: &str| median(&format!("{pre}{s}"), n, &lo, &d, &b);
                        let c = counter_row(data, pre, n, &lo, &d, &b);
                        let cells = c.map_or("n/a | n/a | n/a | n/a | n/a".to_owned(), |c| {
                            format!(
                                "{:.3} | {:.3} | {:.2} | {:.1} | {}",
                                c.started, c.found, c.visits, c.status_bytes, c.mismatches
                            )
                        });
                        writeln!(
                            w,
                            "| {} | {lo} | {d} | {b} | {order} | {} | {} | {} | {cells} | {} | {} |",
                            log2_label(n),
                            sig3(whole.median * 1e3),
                            whole.spread(),
                            ms(m("stage_scatter")),
                            ratio(Some(whole.median), base("sort")),
                            ratio(m("stage_scatter"), base("stage_scatter")),
                        )
                        .unwrap();
                    }
                }
            }
        }

        writeln!(
            w,
            "\nTable 13. Every path and variant, the whole sort in one command \
             buffer, by size: medians in milliseconds, for lo 0 and 28 and both \
             key distributions.\n"
        )
        .unwrap();
        let columns: Vec<(String, &str)> = LOS
            .iter()
            .flat_map(|lo| {
                DISTRIBUTIONS
                    .iter()
                    .map(move |d| (lo.to_string(), d.name()))
            })
            .collect();
        let header: String = columns
            .iter()
            .map(|(lo, d)| format!(" lo {lo} {d} ms |"))
            .collect();
        writeln!(w, "| keys | path | block |{header}").unwrap();
        writeln!(w, "|{}", "---|".repeat(3 + columns.len())).unwrap();
        for n in data.sizes() {
            for path in &PATHS[..EARLIER_PATHS] {
                for &block in path.blocks {
                    let b = block.to_string();
                    let cells: Vec<Option<f64>> = columns
                        .iter()
                        .map(|(lo, d)| median(&format!("{}sort", path.prefix), n, lo, d, &b))
                        .collect();
                    if cells.iter().all(Option::is_none) {
                        continue;
                    }
                    let cells: String = cells.iter().map(|&c| format!(" {} |", ms(c))).collect();
                    writeln!(w, "| {} | {} | {b} |{cells}", log2_label(n), path.name).unwrap();
                }
            }
        }
    }

    /// Tables 14 to 17: the staged scatter bound beside the copy and
    /// 256-stream bounds; each staged variant beside its unstaged twin,
    /// whole and by scatter; the scatter per pass at the largest size; and
    /// the look-back counters of the staged variants and their twins.
    fn staged_tables(data: &Data, w: &mut String) {
        let median = |m: &str, n: usize, lo: &str, d: &str, b: &str| {
            data.stats(&key(m, n, lo, d, b)).map(|s| s.median)
        };
        let ms = |x: Option<f64>| x.map_or("n/a".to_owned(), |x| sig3(x * 1e3));
        let ratio = |a: Option<f64>, b: Option<f64>| {
            a.zip(b)
                .map_or("n/a".to_owned(), |(a, b)| format!("{:.2}", a / b))
        };

        if data.samples.keys().any(|k| k.0 == "scatter_staged") {
            writeln!(
                w,
                "\nTable 14. The staged scatter bound: per block of B keys, 256 \
                 runs of B / 256 consecutive keys, run s going to output stream \
                 s after the same stream's runs from earlier blocks, written by \
                 consecutive threads (the pattern a scatter that stages its \
                 block in local sorted order writes for evenly spread digits); \
                 no ranking and no status traffic. Beside it the copy bound and \
                 the 256-stream scatter bound (key i to stream i mod 256), at \
                 the same size: GPU time (median and range), bytes moved per \
                 second (16 a key), and its time over the copy's and the \
                 256-stream scatter's.\n"
            )
            .unwrap();
            writeln!(
                w,
                "| keys | bound | block | ms | range | GB/s | / copy | / scatter_streams |"
            )
            .unwrap();
            writeln!(w, "|{}", "---|".repeat(8)).unwrap();
            for n in data.sizes() {
                let mut rows = vec![
                    ("copy".to_owned(), "-".to_owned()),
                    ("scatter_streams".to_owned(), "-".to_owned()),
                ];
                for b in STAGED_BOUND_BLOCKS {
                    rows.push(("scatter_staged".to_owned(), b.to_string()));
                }
                let copy = median("copy", n, "-", "-", "-");
                let streams = median("scatter_streams", n, "-", "-", "-");
                for (m, b) in rows {
                    let Some(st) = data.stats(&key(&m, n, "-", "-", &b)) else {
                        continue;
                    };
                    writeln!(
                        w,
                        "| {} | {m} | {b} | {} | {} | {} | {} | {} |",
                        log2_label(n),
                        sig3(st.median * 1e3),
                        st.spread(),
                        sig3(16.0 * n as f64 / st.median / 1e9),
                        ratio(Some(st.median), copy),
                        ratio(Some(st.median), streams),
                    )
                    .unwrap();
                }
            }
        }

        if !STAGED_TWINS
            .iter()
            .any(|(pre, ..)| data.samples.keys().any(|k| k.0 == format!("{pre}sort")))
        {
            return;
        }
        writeln!(
            w,
            "\nTable 15. Each staged variant beside its unstaged twin (the same \
             path, count, order and block size): the whole sort in one command \
             buffer (medians; the staged variant's range) and the scatters \
             summed over the passes, each stage in its own command buffer \
             (medians), with staged over direct for both.\n"
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | variant | direct whole ms | staged whole ms | range | \
             staged / direct | direct scatters ms | staged scatters ms | staged / direct |"
        )
        .unwrap();
        writeln!(w, "|{}", "---|".repeat(12)).unwrap();
        for n in data.sizes() {
            for (pre, twin, variant) in STAGED_TWINS {
                for (lo, d, b) in sorts_at(data, n, &format!("{pre}sort"), &LOOKBACK_BLOCKS) {
                    let Some(whole) = data.stats(&key(&format!("{pre}sort"), n, &lo, &d, &b))
                    else {
                        continue;
                    };
                    let direct = |s: &str| median(&format!("{twin}{s}"), n, &lo, &d, &b);
                    let staged = |s: &str| median(&format!("{pre}{s}"), n, &lo, &d, &b);
                    writeln!(
                        w,
                        "| {} | {lo} | {d} | {b} | {variant} | {} | {} | {} | {} | {} | {} | {} |",
                        log2_label(n),
                        ms(direct("sort")),
                        sig3(whole.median * 1e3),
                        whole.spread(),
                        ratio(Some(whole.median), direct("sort")),
                        ms(direct("stage_scatter")),
                        ms(staged("stage_scatter")),
                        ratio(staged("stage_scatter"), direct("stage_scatter")),
                    )
                    .unwrap();
                }
            }
        }

        if let Some(&n) = data.sizes().last() {
            writeln!(
                w,
                "\nTable 16. The scatter per pass at {} keys: the scatters summed \
                 over the passes, each stage in its own command buffer (median), \
                 divided by the number of passes, for each staged variant and \
                 its twin, and staged over direct.\n",
                log2_label(n)
            )
            .unwrap();
            writeln!(
                w,
                "| lo | keys from | block | variant | passes | direct ms / pass | staged ms / pass | staged / direct |"
            )
            .unwrap();
            writeln!(w, "|{}", "---|".repeat(8)).unwrap();
            for (pre, twin, variant) in STAGED_TWINS {
                for (lo, d, b) in sorts_at(data, n, &format!("{pre}sort"), &LOOKBACK_BLOCKS) {
                    let passes = SortedBits::new(lo.parse().expect("lo")).unwrap().passes();
                    let per = |p: &str| {
                        median(&format!("{p}stage_scatter"), n, &lo, &d, &b)
                            .map(|s| s / f64::from(passes))
                    };
                    writeln!(
                        w,
                        "| {lo} | {d} | {b} | {variant} | {passes} | {} | {} | {} |",
                        ms(per(twin)),
                        ms(per(pre)),
                        ratio(per(pre), per(twin)),
                    )
                    .unwrap();
                }
            }
        }

        writeln!(
            w,
            "\nTable 17. The look-back counters of the staged variants and \
             their twins, per block-pass, and status bytes per key, as in \
             Table 11.\n"
        )
        .unwrap();
        writeln!(
            w,
            "| keys | lo | keys from | block | variant | write | started / block-pass | \
             found / block-pass | visits / block-pass | status B/key | mismatches |"
        )
        .unwrap();
        writeln!(w, "|{}", "---|".repeat(11)).unwrap();
        for n in data.sizes() {
            for (pre, twin, variant) in &STAGED_TWINS[1..] {
                for (lo, d, b) in sorts_at(data, n, &format!("{pre}sort"), &LOOKBACK_BLOCKS) {
                    for (p, write) in [(*twin, "direct"), (*pre, "staged")] {
                        let Some(c) = counter_row(data, p, n, &lo, &d, &b) else {
                            continue;
                        };
                        writeln!(
                            w,
                            "| {} | {lo} | {d} | {b} | {variant} | {write} | {:.3} | {:.3} | {:.2} | {:.1} | {} |",
                            log2_label(n),
                            c.started,
                            c.found,
                            c.visits,
                            c.status_bytes,
                            c.mismatches
                        )
                        .unwrap();
                    }
                }
            }
        }
    }

    fn compare(first: &Data, second: &Data) -> String {
        let mut o = String::new();
        let (mut inside, mut outside, mut near) = (0, 0, 0);
        writeln!(
            o,
            "Medians of the second run outside the first run's range (minimum to maximum):\n"
        )
        .unwrap();
        writeln!(o, "| measurement | keys | lo | keys from | block | first median ms | first range ms | second median ms | change |").unwrap();
        writeln!(o, "|---|---|---|---|---|---|---|---|---|").unwrap();
        for (k, samples) in &first.samples {
            let a = Stats::of(samples);
            let Some(b) = second.stats(k) else {
                writeln!(
                    o,
                    "| {} | {} | missing from the second run |",
                    k.0,
                    log2_label(k.1)
                )
                .unwrap();
                continue;
            };
            if b.median >= a.min && b.median <= a.max {
                inside += 1;
            } else {
                outside += 1;
                if (b.median - a.median).abs() <= 0.05 * a.median {
                    near += 1;
                }
                writeln!(
                    o,
                    "| {} | {} | {} | {} | {} | {} | {} to {} | {} | {:+.0}% |",
                    k.0,
                    log2_label(k.1),
                    k.2,
                    k.3,
                    k.4,
                    sig3(a.median * 1e3),
                    sig3(a.min * 1e3),
                    sig3(a.max * 1e3),
                    sig3(b.median * 1e3),
                    100.0 * (b.median - a.median) / a.median
                )
                .unwrap();
            }
        }
        writeln!(
            o,
            "\n{inside} medians inside the first run's range, {outside} outside, of {}; \
             of those outside, {near} within 5% of the first run's median.",
            first.samples.len()
        )
        .unwrap();
        o
    }
}
