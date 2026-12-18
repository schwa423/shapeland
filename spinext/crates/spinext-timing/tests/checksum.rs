// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of `spinext_timing::checksum` from its documented contract
//! (D-47; design/009, "What is committed"): on macOS, the SHA-256 of a
//! file equals what `shasum -a 256` prints for it, run as a child with a
//! timeout; on other hosts the hash is absent and written `-`. The size
//! is the file's in either case.
//!
//! The crate's unit tests already cover the known digests of "", "abc"
//! and a million 'a' through the reader, and an input of one chunk and 5
//! bytes. These take the file path, against an independent tool, and a
//! file longer than two chunks.
//!
//! Mutation, run and restored: `checksum_file` hashing the path's text in
//! place of the file's bytes: caught by `digests_against_shasum` (and by
//! `compare_binary.rs`'s `summarize_checksums_and_export`).

use std::fs;
use std::path::PathBuf;

use spinext_timing::checksum::{CHUNK, Checksum, checksum_file};
use spinext_timing::stats::SplitMix64;

/// A file in a directory of the system's for this test, removed when
/// dropped.
struct TempFile(PathBuf);

impl TempFile {
    fn new(tag: &str, bytes: &[u8]) -> TempFile {
        let p = std::env::temp_dir().join(format!(
            "spinext-timing-checksum-test-{}-{tag}",
            std::process::id()
        ));
        fs::write(&p, bytes).unwrap();
        TempFile(p)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// `2 * CHUNK + 123` bytes from SplitMix64, seed 0x00C0_FFEE.
fn long_input() -> Vec<u8> {
    let mut g = SplitMix64::new(0x00C0_FFEE);
    (0..2 * CHUNK + 123).map(|_| g.next_u64() as u8).collect()
}

#[cfg(target_os = "macos")]
fn shasum(path: &std::path::Path) -> String {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut child = Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("shasum starts");
    let start = Instant::now();
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("shasum timed out after 60 s and was killed");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "shasum exited {:?}", out.status);
    let text = String::from_utf8(out.stdout).unwrap();
    text.split_whitespace()
        .next()
        .expect("shasum prints a digest")
        .to_string()
}

/// The digests of a file of 0 bytes, of "abc", and of one longer than two
/// chunks, against `shasum -a 256`; the sizes against the inputs'; the
/// header pairs carry the same values and read back.
#[cfg(target_os = "macos")]
#[test]
fn digests_against_shasum() {
    let long = long_input();
    let cases: [(&str, &[u8]); 3] = [("empty", b""), ("abc", b"abc"), ("long", &long)];
    for (tag, bytes) in cases {
        let f = TempFile::new(tag, bytes);
        let c = checksum_file(&f.0).unwrap();
        let want = shasum(&f.0);
        assert_eq!(want.len(), 64, "{tag}: shasum's digest");
        assert_eq!(c.sha256.as_deref(), Some(want.as_str()), "{tag}");
        assert_eq!(c.bytes, bytes.len() as u64, "{tag}");
        let pairs = c.header_pairs("x_samples");
        assert_eq!(
            pairs,
            [
                ("x_samples_sha256".to_string(), want.clone()),
                ("x_samples_bytes".to_string(), bytes.len().to_string()),
            ]
        );
        assert_eq!(Checksum::from_header(&pairs, "x_samples"), Some(c));
    }
    // The known values of the two short inputs, as `shasum` gives them.
    let f = TempFile::new("abc2", b"abc");
    assert_eq!(
        checksum_file(&f.0).unwrap().sha256.unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// Off macOS there is no hash: `None`, written `-`; the size is still the
/// file's.
#[cfg(not(target_os = "macos"))]
#[test]
fn no_hash_off_macos() {
    let long = long_input();
    let f = TempFile::new("long", &long);
    let c = checksum_file(&f.0).unwrap();
    assert_eq!(c.sha256, None);
    assert_eq!(c.bytes, long.len() as u64);
    let pairs = c.header_pairs("x_samples");
    assert_eq!(pairs[0], ("x_samples_sha256".to_string(), "-".to_string()));
    assert_eq!(Checksum::from_header(&pairs, "x_samples"), Some(c));
}

/// A missing file is an error, not a checksum.
#[test]
fn missing_file_is_an_error() {
    let p = std::env::temp_dir().join(format!(
        "spinext-timing-checksum-test-{}-absent",
        std::process::id()
    ));
    assert!(checksum_file(&p).is_err());
}
