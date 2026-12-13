// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The measurement of design/004's testing plan: the Metal sort and the
//! bound kernels on this machine's GPU, timed from each command buffer's
//! own GPU start and end times.
//!
//! ```text
//! measure run [--out FILE] [--max-log2 N] [--repeats N]
//! measure table FILE
//! measure compare FIRST SECOND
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
//! `table` prints every table of `spinext/reports/sort.md` from a data
//! file. `compare` prints, for each measurement, whether the median of the
//! second file lies within the range (minimum to maximum) of the first.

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
    use objc2_metal::{MTLCommandQueue, MTLDevice, MTLResourceOptions};
    use spinext_sort::metal::bounds::{self, Bounds, Pattern};
    use spinext_sort::metal::{
        Buffer, CommandQueue, Device, MTLCreateSystemDefaultDevice, MetalSorter, commit_and_wait,
        gpu_seconds, read_shared, shared_buffer, write_shared,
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
    /// Timed runs of each measurement, after one untimed run.
    const DEFAULT_REPEATS: usize = 15;
    /// A child is killed after this.
    const CHILD_TIMEOUT: Duration = Duration::from_secs(120);
    /// Marks a sample line in a child's standard output.
    const SAMPLE: &str = "sample\t";
    const HEADER: &str = "measurement\tkeys\tlo\tdistribution\tblock\trepeat\tgpu_seconds";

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
            _ => {
                eprintln!(
                    "usage: measure run [--out FILE] [--max-log2 N] [--repeats N]\n       \
                     measure table FILE\n       measure compare FIRST SECOND"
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
                } => vec![
                    "sort".into(),
                    log2.to_string(),
                    lo.to_string(),
                    distribution.name().into(),
                    block.to_string(),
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
                Self::Sort { log2, block, .. } => {
                    let n = 1usize << log2;
                    let blocks = block_count(n, block);
                    let table = 4 * blocks * RADIX;
                    let chunk_totals = 4 * blocks.div_ceil(256) * RADIX;
                    // A, B, the sorter's table and chunk totals, and the
                    // staged sort's own table.
                    2 * 8 * n + 2 * table + chunk_totals + 4 * RADIX + 64
                }
            }
        }
    }

    fn configs(max_log2: u32) -> Vec<Config> {
        let mut out = Vec::new();
        for log2 in (MIN_LOG2..=max_log2).step_by(LOG2_STEP) {
            out.push(Config::Bounds { log2 });
            for block in BLOCK_SIZES {
                for lo in LOS {
                    for distribution in DISTRIBUTIONS {
                        out.push(Config::Sort {
                            log2,
                            lo,
                            distribution,
                            block,
                        });
                    }
                }
            }
        }
        out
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
        let mut max_log2 = MAX_LOG2;
        let mut repeats = DEFAULT_REPEATS;
        let mut i = 0;
        while i < args.len() {
            let value = args.get(i + 1).expect("a value after each option");
            match args[i].as_str() {
                "--out" => out_path = value.clone(),
                "--max-log2" => max_log2 = value.parse().expect("a number"),
                "--repeats" => repeats = value.parse().expect("a number"),
                other => panic!("unknown option {other}"),
            }
            i += 2;
        }
        assert!(
            max_log2 <= MAX_LOG2,
            "design/004's largest size is 2^{MAX_LOG2}"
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

        let mut rows = String::new();
        for config in configs(max_log2) {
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
            let samples = run_child(&args, repeats);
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

    /// Runs one child and returns its sample rows, without the marker.
    /// Exits the program on a timeout or a failed child.
    fn run_child(args: &[String], repeats: usize) -> String {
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
        out.lines()
            .filter_map(|l| l.strip_prefix(SAMPLE))
            .map(|l| format!("{l}\n"))
            .collect()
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
                child_sort(&device, &queue, 1 << log2, lo, distribution, block, repeats);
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

        let encode = |name: &str,
                      kind: Option<(usize, Pattern)>,
                      cb: &spinext_sort::metal::CommandBuffer| {
            match (name, kind) {
                ("read", _) => bounds.encode_read(cb, &src, n, &read_out),
                ("copy", _) => bounds.encode_copy(cb, &src, &dst, n),
                ("copy_blocked", Some((block, _))) => {
                    bounds.encode_copy_blocked(cb, &src, &dst, n, block)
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

    fn child_sort(
        device: &Device,
        queue: &CommandQueue,
        n: usize,
        lo: u32,
        distribution: Distribution,
        block: usize,
        repeats: usize,
    ) {
        let sorter = MetalSorter::new(device, block, n).expect("a sorter");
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

        for repeat in 0..repeats {
            let (s, _) = whole();
            sample("sort", n, &lo_s, dist_s, &block_s, repeat, s);
            let (stages, _) = staged();
            for (name, s) in ["stage_count", "stage_scan", "stage_scatter"]
                .iter()
                .zip(stages)
            {
                sample(name, n, &lo_s, dist_s, &block_s, repeat, s);
            }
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
    /// 8 per key read and 8 per key written; the sort 24 per pass.
    fn bytes_per_key(measurement: &str, lo: &str) -> f64 {
        match measurement {
            "read" => 8.0,
            "sort" => {
                let lo: u32 = lo.parse().expect("lo");
                24.0 * SortedBits::new(lo).unwrap().passes() as f64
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
        let mut v = Vec::new();
        for block in BLOCK_SIZES {
            for lo in LOS {
                for d in DISTRIBUTIONS {
                    let k = key("sort", n, &lo.to_string(), d.name(), &block.to_string());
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
        o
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
