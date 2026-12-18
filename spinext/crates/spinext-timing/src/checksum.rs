// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The SHA-256 and size of a samples file, recorded in the headers of the
//! tables computed from it (D-47; design/009, "What is committed").
//!
//! The hash is the system library's: CommonCrypto's streaming
//! `CC_SHA256_Init`, `CC_SHA256_Update` and `CC_SHA256_Final` on macOS,
//! by FFI (no crate). On other hosts there is no hash and its value is
//! written `-`; the size is still recorded. `shasum -a 256 FILE` gives
//! the same lower-case hex by hand.

use std::io::{self, Read};
use std::path::Path;

/// The bytes read and hashed at a time.
pub const CHUNK: u64 = 1 << 20;
/// The largest input hashed: 1 TiB. A longer input is an error, so that
/// the reading loop has a bound.
pub const MAX_BYTES: u64 = 1 << 40;

/// A file's SHA-256 and size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checksum {
    /// The SHA-256 in lower-case hex; `None` off macOS.
    pub sha256: Option<String>,
    /// The size in bytes.
    pub bytes: u64,
}

impl Checksum {
    /// The header pairs `{prefix}_sha256` (the hex, `-` without a hash)
    /// and `{prefix}_bytes`.
    ///
    /// ```
    /// use spinext_timing::checksum::Checksum;
    /// let c = Checksum { sha256: None, bytes: 3 };
    /// assert_eq!(c.header_pairs("samples"), vec![
    ///     ("samples_sha256".to_string(), "-".to_string()),
    ///     ("samples_bytes".to_string(), "3".to_string())]);
    /// ```
    pub fn header_pairs(&self, prefix: &str) -> Vec<(String, String)> {
        vec![
            (
                format!("{prefix}_sha256"),
                self.sha256.clone().unwrap_or_else(|| "-".into()),
            ),
            (format!("{prefix}_bytes"), self.bytes.to_string()),
        ]
    }

    /// Reads back what [`header_pairs`](Self::header_pairs) wrote; `None`
    /// when either key is missing or the size does not parse.
    pub fn from_header(header: &[(String, String)], prefix: &str) -> Option<Checksum> {
        let get = |k: String| header.iter().find(|(key, _)| *key == k).map(|(_, v)| v);
        let sha = get(format!("{prefix}_sha256"))?;
        let bytes = get(format!("{prefix}_bytes"))?.parse().ok()?;
        Some(Checksum {
            sha256: (sha != "-").then(|| sha.clone()),
            bytes,
        })
    }
}

/// The SHA-256 and size of everything `r` gives, read [`CHUNK`] bytes at
/// a time; an error past [`MAX_BYTES`].
pub fn checksum_reader(mut r: impl Read) -> io::Result<Checksum> {
    let mut hasher = Hasher::new();
    let mut buf = Vec::with_capacity(CHUNK as usize);
    let mut bytes = 0u64;
    // Every pass but the last reads a full chunk, so MAX_BYTES / CHUNK + 1
    // passes reach the end of any input the hash accepts.
    for _ in 0..=MAX_BYTES / CHUNK {
        buf.clear();
        let n = (&mut r).take(CHUNK).read_to_end(&mut buf)?;
        if n == 0 {
            return Ok(Checksum {
                sha256: hasher.finish(),
                bytes,
            });
        }
        bytes += n as u64;
        if bytes > MAX_BYTES {
            break;
        }
        hasher.update(&buf);
    }
    Err(io::Error::other(format!(
        "input longer than {MAX_BYTES} bytes"
    )))
}

/// [`checksum_reader`] on the file at `path`.
pub fn checksum_file(path: &Path) -> Result<Checksum, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    checksum_reader(f).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(target_os = "macos")]
mod cc {
    use std::ffi::{c_int, c_void};

    /// CommonCrypto's `CC_SHA256_CTX` (`<CommonCrypto/CommonDigest.h>`):
    /// `CC_LONG count[2]; CC_LONG hash[8]; CC_LONG wbuf[16];`, `CC_LONG`
    /// being a 32-bit unsigned integer.
    #[repr(C)]
    pub struct Sha256Ctx {
        count: [u32; 2],
        hash: [u32; 8],
        wbuf: [u32; 16],
    }

    impl Sha256Ctx {
        pub fn zeroed() -> Self {
            Sha256Ctx {
                count: [0; 2],
                hash: [0; 8],
                wbuf: [0; 16],
            }
        }
    }

    // CommonCrypto is part of libSystem, which every macOS binary links.
    unsafe extern "C" {
        pub fn CC_SHA256_Init(c: *mut Sha256Ctx) -> c_int;
        pub fn CC_SHA256_Update(c: *mut Sha256Ctx, data: *const c_void, len: u32) -> c_int;
        pub fn CC_SHA256_Final(md: *mut u8, c: *mut Sha256Ctx) -> c_int;
    }
}

/// A streaming SHA-256: CommonCrypto's on macOS, none elsewhere.
struct Hasher {
    #[cfg(target_os = "macos")]
    ctx: Box<cc::Sha256Ctx>,
}

#[cfg(target_os = "macos")]
impl Hasher {
    fn new() -> Self {
        let mut ctx = Box::new(cc::Sha256Ctx::zeroed());
        // SAFETY: `ctx` points to a live, writable `CC_SHA256_CTX` of the
        // header's layout, which `CC_SHA256_Init` initializes.
        unsafe { cc::CC_SHA256_Init(&mut *ctx) };
        Hasher { ctx }
    }

    fn update(&mut self, data: &[u8]) {
        // `CC_SHA256_Update` takes a 32-bit length: feed at most that much
        // at a time (a chunk is far smaller, so this runs once).
        for part in data.chunks(u32::MAX as usize) {
            // SAFETY: `self.ctx` was initialized by `CC_SHA256_Init` and not
            // finalized; `part` is valid for `part.len()` bytes, which fits
            // in a `u32` by the chunking above.
            unsafe {
                cc::CC_SHA256_Update(&mut *self.ctx, part.as_ptr().cast(), part.len() as u32)
            };
        }
    }

    fn finish(mut self) -> Option<String> {
        let mut md = [0u8; 32];
        // SAFETY: `md` holds the 32 bytes of a SHA-256 digest
        // (`CC_SHA256_DIGEST_LENGTH`); `self.ctx` was initialized and is
        // finalized once, as `self` is consumed.
        unsafe { cc::CC_SHA256_Final(md.as_mut_ptr(), &mut *self.ctx) };
        Some(md.iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(not(target_os = "macos"))]
impl Hasher {
    fn new() -> Self {
        Hasher {}
    }

    fn update(&mut self, _data: &[u8]) {}

    fn finish(self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The known digests of the empty input, of "abc" (FIPS 180-2's
    /// first example) and of a million 'a' (its third); an input one
    /// chunk and 5 bytes long, read as two chunks, against the same bytes
    /// fed to the hasher split elsewhere. Mutation run: `hasher.update(&buf)`
    /// given `&buf[1..]` (each chunk's first byte left out): the digest
    /// of "abc" differed and the test failed; restored.
    #[test]
    fn known_digests() {
        let empty = checksum_reader(&b""[..]).unwrap();
        let abc = checksum_reader(&b"abc"[..]).unwrap();
        assert_eq!((empty.bytes, abc.bytes), (0, 3));
        if cfg!(target_os = "macos") {
            assert_eq!(
                empty.sha256.as_deref(),
                Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
            );
            assert_eq!(
                abc.sha256.as_deref(),
                Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
            );
            // One million 'a', FIPS 180-2's third example; then CHUNK + 5
            // bytes, read as two chunks, against two other splits.
            let million = vec![b'a'; 1_000_000];
            assert_eq!(
                checksum_reader(&million[..]).unwrap().sha256.as_deref(),
                Some("cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
            );
            let long = vec![b'a'; CHUNK as usize + 5];
            let c = checksum_reader(&long[..]).unwrap();
            assert_eq!(c.bytes, CHUNK + 5);
            let mut h = Hasher::new();
            h.update(&long[..7]);
            h.update(&long[7..]);
            assert_eq!(c.sha256, h.finish());
        } else {
            assert_eq!((&empty.sha256, &abc.sha256), (&None, &None));
        }
        let pairs = abc.header_pairs("a_samples");
        assert_eq!(Checksum::from_header(&pairs, "a_samples"), Some(abc));
        assert_eq!(Checksum::from_header(&pairs, "b_samples"), None);
    }
}
