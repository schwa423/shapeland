// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The verdict `traced` (design/021 section 7) on hand-made data, every
//! host. `tests/compare.rs` and `compare.rs`'s own tests pin a comparison
//! without a traced run and pass unedited: its verdicts and their order
//! (`every_verdict_and_its_order`), its counts line whole or by its end,
//! and the file's round trip.

use spinext_timing::compare::{
    BuildData, CompareFile, CompareRecord, Verdict, compare_file, report_lines,
};
use spinext_timing::tsv::{RunRecord, SampleRecord};

const ROWS: [(&str, &str, f64, f64); 5] = [
    // Established without a traced run: 10% slower in every run.
    ("b2b", "frame_cpu", 100.0, 110.0),
    ("b2b", "frame_wall", 200.0, 200.0),
    ("b2b", "cb_outside_span", 0.01, 0.02),
    ("b2b", "probe_after_gpu_us", 50.0, 50.0),
    ("paced", "frame_cpu", 100.0, 110.0),
];

/// 16 runs of one side: run `r`'s value of each row is the side's times
/// 1 + (r % 4) / 1000; `paced` is a paced block; run `traced`, if any, has
/// the flag.
fn side(b: bool, traced: Option<u32>) -> (Vec<RunRecord>, Vec<SampleRecord>) {
    let runs = (1..=16).map(|run| RunRecord {
        run,
        build: "made-up".into(),
        flags: match traced {
            Some(t) if t == run => "command-line traced".into(),
            _ => "command-line".into(),
        },
        items: [("paced::period_ns".to_string(), "8333333".to_string())].into(),
    });
    let samples = (1..=16u32).flat_map(|run| {
        ROWS.map(|(block, row, va, vb)| SampleRecord {
            run,
            block: block.into(),
            row: row.into(),
            value_us: Some(if b { vb } else { va } * (1.0 + f64::from(run % 4) / 1000.0)),
            ..SampleRecord::default()
        })
    });
    (runs.collect(), samples.collect())
}

fn compared(traced_a: Option<u32>, traced_b: Option<u32>) -> CompareFile {
    let (ra, sa) = side(false, traced_a);
    let (rb, sb) = side(true, traced_b);
    compare_file(
        BuildData {
            runs: &ra,
            samples: &sa,
        },
        BuildData {
            runs: &rb,
            samples: &sb,
        },
    )
}

fn counts(file: &CompareFile) -> String {
    report_lines(file)
        .into_iter()
        .find(|l| l.starts_with("counts: "))
        .expect("a counts line")
}

fn header<'a>(file: &'a CompareFile, key: &str) -> Option<&'a str> {
    let mut of = file.header.iter().filter(|(k, _)| k == key);
    let v = of.next().map(|(_, v)| v.as_str());
    assert!(of.next().is_none(), "{key} twice");
    v
}

/// One traced run of 16, of either side, or one of each: every row is
/// `traced`, the probe's, the paced block's, the near-zero and the
/// established one too, by the rule before D-166 as well (`verdict_d45`),
/// and nothing else of any row changes (figures, ratio, interval, paced
/// counts); the header has the item; the counts line ends `, traced N` with
/// no other verdict counted.
#[test]
fn one_traced_run_leaves_no_row_judged() {
    let plain = compared(None, None);
    let verdicts: Vec<_> = plain.rows.iter().map(|r| r.verdict).collect();
    assert_eq!(
        verdicts,
        [
            Verdict::Established,
            Verdict::NotEstablished,
            Verdict::NearZero,
            Verdict::Probe,
            Verdict::Paced
        ],
        "the data's verdicts"
    );
    for (a, b) in [(Some(16), None), (None, Some(3)), (Some(1), Some(1))] {
        let file = compared(a, b);
        let want: Vec<CompareRecord> = plain
            .rows
            .iter()
            .map(|r| CompareRecord {
                verdict: Verdict::Traced,
                verdict_d45: Verdict::Traced,
                ..r.clone()
            })
            .collect();
        assert_eq!(file.rows, want, "traced runs {a:?} {b:?}");
        assert!(header(&file, "traced").is_some_and(|v| !v.is_empty()));
        assert_eq!(
            counts(&file),
            "counts: rows compared 5, established faster 0, established slower 0, not \
             established 0, not enough runs 0, near zero 0, drift 0, probe 0, paced 0, traced 5"
        );
        assert_eq!(report_lines(&file)[0], "established: 0 rows");
    }
}

/// The verdict in the file: written `traced`, read back the same.
#[test]
fn a_traced_comparison_reads_back() {
    let file = compared(None, Some(3));
    let mut bytes = Vec::new();
    file.write(&mut bytes).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert_eq!(text.matches("\ttraced\t").count(), 5);
    assert_eq!(CompareFile::read(text.as_bytes()).unwrap(), file);
}

/// Without a traced run nothing says `traced`: no header item, not the
/// word anywhere in the file or the lines, and the counts line ends with
/// `paced`.
#[test]
fn an_untraced_comparison_says_nothing_of_it() {
    let file = compared(None, None);
    assert_eq!(header(&file, "traced"), None);
    let mut bytes = Vec::new();
    file.write(&mut bytes).unwrap();
    assert!(!String::from_utf8(bytes).unwrap().contains("traced"));
    let lines = report_lines(&file);
    assert!(lines.iter().all(|l| !l.contains("traced")), "{lines:?}");
    assert!(counts(&file).ends_with(", probe 1, paced 1"));
}

/// The verdict's name, both ways.
#[test]
fn the_verdicts_name() {
    assert_eq!(Verdict::Traced.name(), "traced");
    assert_eq!("traced".parse(), Ok(Verdict::Traced));
}
