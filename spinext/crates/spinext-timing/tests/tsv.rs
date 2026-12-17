// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `spinext_timing::tsv` from design/009 ("Measurement method",
//! Files) and the module's documented format: each of the three files
//! round-trips, header parameters included; malformed lines are refused
//! with the line named; output is deterministic.

use std::collections::BTreeMap;

use spinext_timing::profile::CoreType;
use spinext_timing::stats::{EstablishedRule, SlowThresholds};
use spinext_timing::tsv::{
    RunRecord, RunsFile, SAMPLE_COLUMNS, SUMMARY_COLUMNS, SampleRecord, SamplesFile, SummaryFile,
    SummaryRecord, Table, escape, field, method_params, opt_field, parse_method_params, read_table,
    unescape, write_table,
};

fn header_with_params() -> Vec<(String, String)> {
    let slow = SlowThresholds {
        row: 1.3,
        chain: 1.45,
    };
    let rule = EstablishedRule {
        min_runs: 20,
        confidence: 0.9,
        resamples: 5_000,
        seed: u64::MAX,
        band_lo: 0.97,
        band_hi: 1.03,
    };
    let mut h = vec![
        ("invocation".to_string(), "run --scene glyph".to_string()),
        // A key-less comment line, and one whose text contains ": ".
        (String::new(), "free text".to_string()),
        (String::new(), "note: with a colon".to_string()),
        // A value with a tab, a line break and a backslash.
        ("odd".to_string(), "a\tb\nc\\d".to_string()),
    ];
    h.extend(method_params(&slow, &rule));
    h
}

fn sample_runs() -> RunsFile {
    let mut items1 = BTreeMap::new();
    items1.insert("load_average".to_string(), "2.15 2.08 2.17".to_string());
    items1.insert(
        "gpu_clock".to_string(),
        "unavailable: readable only through a private interface".to_string(),
    );
    items1.insert(
        "odd".to_string(),
        "tab\there; newline\nhere \\ -".to_string(),
    );
    // A present value that is exactly "-" (written `\-`).
    items1.insert("dash".to_string(), "-".to_string());
    items1.insert("empty".to_string(), String::new());
    let mut items2 = BTreeMap::new();
    // Run 2 lacks "odd", "dash" and "empty": they are written "-" and must
    // read back as absent.
    items2.insert("load_average".to_string(), "0.00 0.00 0.00".to_string());
    items2.insert("gpu_clock".to_string(), "unavailable: x".to_string());
    items2.insert("only_in_2".to_string(), "v".to_string());
    RunsFile {
        header: header_with_params(),
        runs: vec![
            RunRecord {
                run: 0,
                build: "abc123".to_string(),
                flags: String::new(),
                items: items1,
            },
            RunRecord {
                run: u32::MAX,
                build: "b\tuild".to_string(),
                flags: "not-frontmost".to_string(),
                items: items2,
            },
        ],
    }
}

fn sample_samples() -> SamplesFile {
    let full = SampleRecord {
        run: u32::MAX,
        block: "glyph\tb2b".to_string(),
        row: "-".to_string(),
        sample: u32::MAX,
        value_us: Some(f64::MAX),
        wall_start: Some(0),
        wall_end: Some(u64::MAX),
        thread_cpu_ns: Some(u64::MAX),
        cpu_start: Some(0),
        cpu_end: Some(u32::MAX),
        core_start: Some(CoreType::E),
        core_end: Some(CoreType::P),
        process_cpu_ns: Some(1),
        process_p_cpu_ns: Some(0),
        gpu_start_s: Some(f64::MIN_POSITIVE),
        gpu_end_s: Some(5e-324),
        clock_proxy_ns: Some(12_345),
        target_s: Some(-1.5e300),
        target_present_s: Some(0.1 + 0.2),
    };
    let sparse = SampleRecord {
        run: 0,
        block: String::new(),
        row: "stage\\n".to_string(),
        sample: 0,
        value_us: Some(f64::INFINITY),
        ..SampleRecord::default()
    };
    SamplesFile {
        header: header_with_params(),
        samples: vec![full, sparse],
    }
}

fn sample_summary() -> SummaryFile {
    SummaryFile {
        header: header_with_params(),
        rows: vec![
            SummaryRecord {
                block: "glyph paced".to_string(),
                row: "frame".to_string(),
                runs: u32::MAX,
                median_us: 1234.5678901234567,
                q1_us: f64::MIN_POSITIVE,
                q3_us: f64::MAX,
                pooled_median_us: -0.0,
                slow_share: Some(1.0 / 3.0),
                e_start_share: Some(0.0),
                p_cpu_share: Some(1.0),
            },
            SummaryRecord {
                block: "b".to_string(),
                row: "r\tx".to_string(),
                runs: 0,
                median_us: f64::NEG_INFINITY,
                q1_us: 0.0,
                q3_us: 1e-10,
                pooled_median_us: 7.0,
                slow_share: None,
                e_start_share: None,
                p_cpu_share: None,
            },
        ],
    }
}

fn bytes(f: impl FnOnce(&mut Vec<u8>) -> std::io::Result<()>) -> Vec<u8> {
    let mut v = Vec::new();
    f(&mut v).unwrap();
    v
}

/// `runs.tsv` round-trips: header (with the method parameters, a key-less
/// line, a value with ": ", tab, line feed and backslash), a field holding
/// "unavailable: reason", a field that is exactly "-", an empty field,
/// items one run lacks, run numbers 0 and `u32::MAX`.
#[test]
fn runs_round_trip() {
    let f = sample_runs();
    let out = bytes(|w| f.write(w));
    let back = RunsFile::read(&out[..]).unwrap();
    assert_eq!(back, f);
    let (slow, rule) = parse_method_params(&back.header).unwrap();
    assert_eq!(slow.row, 1.3);
    assert_eq!(slow.chain, 1.45);
    assert_eq!(rule.min_runs, 20);
    assert_eq!(rule.seed, u64::MAX);
    assert_eq!((rule.band_lo, rule.band_hi), (0.97, 1.03));
    assert_eq!(
        back.runs[0].items["gpu_clock"],
        "unavailable: readable only through a private interface"
    );
}

/// `runs.tsv`'s columns: run, build, flags, then every item name any run
/// has, sorted.
#[test]
fn runs_columns() {
    let out = String::from_utf8(bytes(|w| sample_runs().write(w))).unwrap();
    let t = read_table(out.as_bytes()).unwrap();
    assert_eq!(
        t.columns,
        vec![
            "run",
            "build",
            "flags",
            "dash",
            "empty",
            "gpu_clock",
            "load_average",
            "odd",
            "only_in_2"
        ]
    );
    // Run 2 lacks "dash", "empty" and "odd": "-"; run 1's "-" is `\-`.
    assert_eq!(t.rows[1][3], "-");
    assert_eq!(t.rows[0][3], "\\-");
}

/// `samples.tsv` round-trips with values at the extremes of their types:
/// `u32::MAX`, `u64::MAX`, 0, `f64::MAX`, the smallest normal and
/// subnormal, infinity, a negative value, 0.1 + 0.2 (shortest form
/// 0.30000000000000004), every optional item absent.
#[test]
fn samples_round_trip() {
    let f = sample_samples();
    let out = bytes(|w| f.write(w));
    let back = SamplesFile::read(&out[..]).unwrap();
    assert_eq!(back, f);
    let t = read_table(&out[..]).unwrap();
    assert_eq!(t.columns, SAMPLE_COLUMNS.to_vec());
}

/// `summary.tsv` round-trips, figures at the extremes and absent shares;
/// columns as documented.
#[test]
fn summary_round_trip() {
    let f = sample_summary();
    let out = bytes(|w| f.write(w));
    let back = SummaryFile::read(&out[..]).unwrap();
    assert_eq!(back, f);
    // -0.0 equals 0.0 under ==; its sign must survive too.
    assert!(back.rows[0].pooled_median_us.is_sign_negative());
    let t = read_table(&out[..]).unwrap();
    assert_eq!(t.columns, SUMMARY_COLUMNS.to_vec());
}

/// Each file with no record and no header round-trips; so does each with
/// a header and no record.
#[test]
fn empty_tables_round_trip() {
    let r = RunsFile::default();
    assert_eq!(RunsFile::read(&bytes(|w| r.write(w))[..]).unwrap(), r);
    let s = SamplesFile::default();
    assert_eq!(SamplesFile::read(&bytes(|w| s.write(w))[..]).unwrap(), s);
    let m = SummaryFile::default();
    assert_eq!(SummaryFile::read(&bytes(|w| m.write(w))[..]).unwrap(), m);

    let r = RunsFile {
        header: header_with_params(),
        runs: vec![],
    };
    assert_eq!(RunsFile::read(&bytes(|w| r.write(w))[..]).unwrap(), r);
    let s = SamplesFile {
        header: header_with_params(),
        samples: vec![],
    };
    assert_eq!(SamplesFile::read(&bytes(|w| s.write(w))[..]).unwrap(), s);
    let m = SummaryFile {
        header: header_with_params(),
        rows: vec![],
    };
    assert_eq!(SummaryFile::read(&bytes(|w| m.write(w))[..]).unwrap(), m);
}

/// The generic table round-trips and the format is as documented: `#
/// key: value` lines, the key-less form `# text`, `# : value` for a
/// key-less value containing ": ", then the columns, then records.
#[test]
fn table_format() {
    let header = vec![
        ("k".to_string(), "v".to_string()),
        (String::new(), "plain".to_string()),
        (String::new(), "a: b".to_string()),
    ];
    let rows = vec![
        vec![field("x"), opt_field::<u32>(&None)],
        vec![field("a\tb"), opt_field(&Some(3u32))],
    ];
    let out = bytes(|w| write_table(w, &header, &["c1", "c2"], &rows));
    let text = String::from_utf8(out.clone()).unwrap();
    assert_eq!(text, "# k: v\n# plain\n# : a: b\nc1\tc2\nx\t-\na\\tb\t3\n");
    let t = read_table(&out[..]).unwrap();
    assert_eq!(
        t,
        Table {
            header,
            columns: vec!["c1".to_string(), "c2".to_string()],
            rows,
        }
    );
}

/// Escapes as documented, and their inverse; an unknown escape or a
/// trailing backslash is refused.
#[test]
fn escapes() {
    assert_eq!(escape("\\\t\n\r"), "\\\\\\t\\n\\r");
    assert_eq!(escape("-"), "\\-");
    assert_eq!(escape("--"), "--");
    for s in ["", "-", "a-b", "\\-", "x\r\ny\t\\", "unavailable: why"] {
        assert_eq!(unescape(&escape(s)).as_deref(), Some(s));
        assert!(!escape(s).contains(['\t', '\n', '\r']));
    }
    assert_eq!(unescape("\\q"), None);
    assert_eq!(unescape("abc\\"), None);
}

/// Removes or adds a field on 1-based line `line` of `text`.
fn edit_line(text: &str, line: usize, extra: bool) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let l = &mut lines[line - 1];
    if extra {
        l.push_str("\textra");
    } else {
        let cut = l.rfind('\t').unwrap();
        l.truncate(cut);
    }
    lines.join("\n") + "\n"
}

/// The 1-based line number of the `k`-th record (0-based) in `text`: the
/// header lines, then the column line, then the records.
fn record_line(text: &str, k: usize) -> usize {
    let headers = text.lines().take_while(|l| l.starts_with('#')).count();
    headers + 1 + k + 1
}

/// A record with a missing or an extra field is refused by every reader
/// with an error naming its line (the error's `line` and its message).
///
/// Mutation checked: the reader accepting a short line (its field-count
/// check made `fields.len() > columns.len()`) fails
/// `assert!(r.is_err(), "read_table accepted {what}")` for the first
/// record of `runs.tsv` with a field missing.
#[test]
fn malformed_lines_refused() {
    let runs = String::from_utf8(bytes(|w| sample_runs().write(w))).unwrap();
    let samples = String::from_utf8(bytes(|w| sample_samples().write(w))).unwrap();
    let summary = String::from_utf8(bytes(|w| sample_summary().write(w))).unwrap();
    for (name, text) in [
        ("runs", &runs),
        ("samples", &samples),
        ("summary", &summary),
    ] {
        for k in [0, 1] {
            let line = record_line(text, k);
            for extra in [false, true] {
                let bad = edit_line(text, line, extra);
                let what = format!("{name} record {k} extra {extra}");
                let r = read_table(bad.as_bytes());
                assert!(r.is_err(), "read_table accepted {what}");
                let e = r.unwrap_err();
                assert_eq!(e.line, line, "{what}: {e}");
                assert!(e.to_string().contains(&line.to_string()), "{what}: {e}");
                let e = match name {
                    "runs" => RunsFile::read(bad.as_bytes()).map(|_| ()),
                    "samples" => SamplesFile::read(bad.as_bytes()).map(|_| ()),
                    _ => SummaryFile::read(bad.as_bytes()).map(|_| ()),
                }
                .expect_err(&what);
                assert_eq!(e.line, line, "{what}: {e}");
                assert!(e.to_string().contains(&line.to_string()), "{what}: {e}");
            }
        }
    }
}

/// A field that does not parse as its column's type is refused with the
/// line named.
#[test]
fn unparsable_field_refused() {
    let text = String::from_utf8(bytes(|w| sample_summary().write(w))).unwrap();
    let line = record_line(&text, 1);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut fields: Vec<String> = lines[line - 1].split('\t').map(str::to_string).collect();
    // "runs" is the third column, a u32.
    fields[2] = "many".to_string();
    lines[line - 1] = fields.join("\t");
    let bad = lines.join("\n") + "\n";
    let e = SummaryFile::read(bad.as_bytes()).unwrap_err();
    assert_eq!(e.line, line);
}

/// The output is deterministic: writing twice gives the same bytes, and
/// writing what was read gives the bytes read.
#[test]
fn deterministic_output() {
    let r = sample_runs();
    let a = bytes(|w| r.write(w));
    assert_eq!(a, bytes(|w| r.write(w)));
    assert_eq!(a, bytes(|w| RunsFile::read(&a[..]).unwrap().write(w)));

    let s = sample_samples();
    let a = bytes(|w| s.write(w));
    assert_eq!(a, bytes(|w| s.write(w)));
    assert_eq!(a, bytes(|w| SamplesFile::read(&a[..]).unwrap().write(w)));

    let m = sample_summary();
    let a = bytes(|w| m.write(w));
    assert_eq!(a, bytes(|w| m.write(w)));
    assert_eq!(a, bytes(|w| SummaryFile::read(&a[..]).unwrap().write(w)));
}

/// `method_params` writes the documented keys, and reading them back
/// gives the values written; a missing key gives `None`.
#[test]
fn method_params_keys() {
    let slow = SlowThresholds::default();
    let rule = EstablishedRule::default();
    let p = method_params(&slow, &rule);
    let keys: Vec<&str> = p.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "slow_row_threshold",
            "slow_chain_threshold",
            "established_min_runs",
            "established_confidence",
            "established_resamples",
            "established_seed",
            "established_band_lo",
            "established_band_hi",
        ]
    );
    assert_eq!(parse_method_params(&p), Some((slow, rule)));
    assert_eq!(parse_method_params(&p[1..]), None);
}
