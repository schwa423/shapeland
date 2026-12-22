// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counts of design/020 section 2 and the `tile-copy` group, macOS and
//! the feature `app-blocks` only: `spinext-timing app-counts damage
//! --out DIR [--s2 FILE]` ([`super::app_counts`]) and the blocks
//! `tile-copy/{T} tiles; cpu; b2b warm`.

#[cfg(test)]
mod tests {
    use super::super::app_counts;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// Bad arguments are refused with status 2 before anything is
    /// counted or written: no subcommand, an unknown one, `damage`
    /// without `--out DIR`, `--s2` without its file, an unknown flag.
    ///
    /// READING: the statuses are `flat-counts`' (2 for bad arguments, 1
    /// for a failed check), design/020 section 1 ("CPU only as
    /// `flat-counts`") and section 2 (`--s2`: "else exit 1").
    ///
    /// Catches: an unknown flag or subcommand ignored (the counts run
    /// anyway, into a directory nobody asked for); a missing `--out`
    /// defaulted; a failed parse reported as a failed check (status 1).
    #[test]
    #[ignore = "a1"]
    fn bad_arguments_are_status_2() {
        let dir = std::env::temp_dir().join("spinext-timing-app-counts-args");
        let out = dir.to_str().expect("a UTF-8 temporary directory");
        for bad in [
            &[][..],
            &["nosuch", "--out", out][..],
            &["damage"][..],
            &["damage", "--out"][..],
            &["damage", "--out", out, "--s2"][..],
            &["damage", "--out", out, "--bogus"][..],
        ] {
            match app_counts(&args(bad)) {
                Err((2, _)) => {}
                other => panic!("{bad:?}: {other:?}"),
            }
        }
        assert!(!dir.join("damage.tsv").exists(), "{}", dir.display());
    }
}
