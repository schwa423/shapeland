// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Writes `corpus-manifest.txt`: the resvg corpus tests that load as
//! Spinext scenes. Needs the corpus from `spinext/scripts/fetch-corpus.sh`.

use std::process::ExitCode;

use spinext_testkit::corpus;

fn main() -> ExitCode {
    let tests_dir = corpus::corpus_tests_dir();
    if !tests_dir.is_dir() {
        eprintln!(
            "resvg corpus not found at {}; run spinext/scripts/fetch-corpus.sh",
            tests_dir.display()
        );
        return ExitCode::FAILURE;
    }
    let text = match corpus::manifest_text(&tests_dir) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("reading {}: {e}", tests_dir.display());
            return ExitCode::FAILURE;
        }
    };
    let out = corpus::manifest_path();
    if let Err(e) = std::fs::write(&out, &text) {
        eprintln!("writing {}: {e}", out.display());
        return ExitCode::FAILURE;
    }
    let count = corpus::manifest_entries(&text).len();
    println!("wrote {count} tests to {}", out.display());
    ExitCode::SUCCESS
}
