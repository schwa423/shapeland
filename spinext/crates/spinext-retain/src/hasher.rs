// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The word hasher of the layer's maps.

use std::hash::{BuildHasher, Hasher};

/// The hasher builder of the layer's map: makes a [`WordHasher`] from
/// zero, so it hashes as `BuildHasherDefault<WordHasher>` does, and a
/// map with it iterates in the same order for the same sequence of
/// operations at the same capacities.
#[derive(Clone, Copy, Debug, Default)]
pub struct WordBuild;

impl BuildHasher for WordBuild {
    type Hasher = WordHasher;

    #[inline]
    fn build_hasher(&self) -> WordHasher {
        WordHasher::default()
    }
}

/// FxHash's word step (a rotate, an xor and a multiply per 8 bytes) with
/// a final rotate that brings the product's well-mixed high bits down to
/// the bits a table indexes by. Much cheaper than the standard library's
/// SipHash on a key of several words; no defence against chosen keys.
///
/// `write` takes the bytes in 8-byte little-endian words, the last one
/// zero-padded; `write_u8`, `write_u32`, `write_u64` and `write_usize`
/// add their value as one word; the other integer writes are the
/// standard library's defaults, which reach these.
#[derive(Clone, Copy, Debug, Default)]
pub struct WordHasher(u64);

impl WordHasher {
    #[inline]
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for WordHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.add(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let mut b = [0u8; 8];
            b[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(b));
        }
    }

    #[inline]
    fn write_u8(&mut self, v: u8) {
        self.add(u64::from(v));
    }

    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.add(u64::from(v));
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }

    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

#[cfg(test)]
mod tests {
    use std::hash::BuildHasher;

    use super::WordBuild;

    /// The shape of the demo's raster key (`demo/frame.rs`, `Key`).
    #[derive(Clone, Copy, Hash)]
    struct FillId(u32);
    #[derive(Clone, Copy, Hash)]
    struct Key {
        fill: FillId,
        l: [u64; 4],
        phase: [u64; 2],
        clip: Option<[i64; 2]>,
    }

    fn key(i: u64) -> Key {
        let f = |x: f64| x.to_bits();
        Key {
            fill: FillId((i * 7 % 1000) as u32),
            l: [
                f(1.0 + (i % 5) as f64 * 0.25),
                f(0.0),
                f(-0.5 * (i % 3) as f64),
                f(2.0),
            ],
            phase: [f((i % 4) as f64 / 4.0), f((i % 9) as f64 / 9.0)],
            clip: if i.is_multiple_of(3) {
                Some([i as i64 - 50, -(i as i64)])
            } else {
                None
            },
        }
    }

    /// Values of the demo's `BuildHasherDefault<WordHasher>`, printed by
    /// a scratch program that included the demo's hasher lines verbatim;
    /// the first also by hand: (7 · 0x517c_c1b7_2722_0a95) rotated left
    /// by 26.
    #[test]
    fn hashes_equal_the_demo_hashers() {
        let w = WordBuild;
        assert_eq!(w.hash_one(7u8), 0x0847_b928_4ce9_a530);
        assert_eq!(w.hash_one(0xdead_beefu32), 0xdca5_4ddc_6d9f_cf00);
        assert_eq!(w.hash_one(1u64 << 63 | 5), 0x4f0e_a8d3_a45d_bf22);
        assert_eq!(w.hash_one((7u8, [1u64, 2, 3])), 0xdc80_212c_4a03_25c9);
        assert_eq!(w.hash_one(&b"hello world"[..]), 0x51c8_f758_76ce_cee4);
        assert_eq!(w.hash_one(key(0)), 0x7f53_8e56_0b49_8fdc);
        assert_eq!(w.hash_one(key(1)), 0x51db_ef2e_ae15_854b);
        assert_eq!(w.hash_one(key(12345)), 0x29f4_40d1_f555_d67d);
    }
}
