// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `prepare` blocks: `spinext_core::prepare` on every fill of a
//! scene, in fill order, back to back, as a renderer's full redraw
//! without retained paths prepares them. CPU only: the block does no GPU
//! work of its own (the host's calibration probes before and after it
//! still run their kernel).
//!
//! Each timed frame's region is the calls to `prepare` alone; the frame's
//! outputs are kept past the frame's end and dropped in the next frame's
//! setup, outside the timed region and the frame's wall span. The block's
//! items name what was prepared: the fills, the output segments, and the
//! SHA-256 of the outputs ([`outputs_sha256`]), so that two builds'
//! outputs can be compared from `runs.tsv` alone.

use std::sync::Arc;
use std::time::Instant;

use spinext_core::{Fill, FillRule, PreparedFill};
use spinext_metal::metal::MTLCreateSystemDefaultDevice;

use super::host::{FrameOut, Frames, Host, Pace};
use super::stages::multiapp;
use super::{PREPARE_FRAMES, PREPARE_PREFIX};

/// The bytes [`outputs_sha256`] hashes: for each fill in order, its rule
/// as one byte (0 non-zero, 1 even-odd), its number of segments as a
/// little-endian `u64`, then each segment's `x0`, `y0`, `x1`, `y1` as
/// little-endian `i32`.
pub(super) fn outputs_bytes(out: &[PreparedFill]) -> Vec<u8> {
    let n: usize = out.iter().map(|f| 9 + 16 * f.segments.len()).sum();
    let mut b = Vec::with_capacity(n);
    for f in out {
        b.push(match f.rule {
            FillRule::NonZero => 0,
            FillRule::EvenOdd => 1,
        });
        b.extend_from_slice(&(f.segments.len() as u64).to_le_bytes());
        for s in &f.segments {
            for v in [s.x0, s.y0, s.x1, s.y1] {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    b
}

/// The SHA-256 of [`outputs_bytes`] in lower-case hex, by the crate's
/// hash ([`crate::checksum::checksum_reader`], CommonCrypto's).
pub(super) fn outputs_sha256(out: &[PreparedFill]) -> Result<String, String> {
    crate::checksum::checksum_reader(&outputs_bytes(out)[..])
        .map_err(|e| format!("outputs hash: {e}"))?
        .sha256
        .ok_or_else(|| "outputs hash: no SHA-256 on this host".to_string())
}

/// Every fill prepared, in order.
fn prepare_all(fills: &[Arc<Fill>]) -> Result<Vec<PreparedFill>, String> {
    fills
        .iter()
        .map(|f| spinext_core::prepare(f).map_err(|e| format!("prepare: {e:?}")))
        .collect()
}

/// The `prepare` block's state between frames.
struct PrepareAll {
    fills: Vec<Arc<Fill>>,
    /// The last frame's outputs, dropped in the next frame's setup.
    last: Option<Vec<PreparedFill>>,
}

impl Frames for PrepareAll {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let out = prepare_all(&self.fills)?;
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("prepare", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some(out);
        Ok(FrameOut {
            rows: vec![
                ("prepare_wall".to_string(), wall),
                (
                    "prepare_cpu".to_string(),
                    c1.saturating_sub(c0) as f64 / 1e3,
                ),
            ],
            gpu: None,
        })
    }
}

/// The `prepare` block of `scene` (`glyph`, `line`, `paragraph`) at the
/// parameters' size: the scene's fills prepared once untimed (their
/// outputs hashed), then the b2b warm-up and [`PREPARE_FRAMES`] timed
/// frames, probes before and after the block only. Rows `prepare_wall`
/// and `prepare_cpu` (the measuring thread's CPU time over the timed
/// region), microseconds. Items: `fills`, `output_segments` and
/// `outputs_sha256` ([`outputs_sha256`]); the last timed frame's outputs
/// are hashed too, and a hash that differs from the untimed one is an
/// error.
pub(super) fn prepare_block(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    let block = format!("{PREPARE_PREFIX}{scene}/crate prepare; every fill in order; back to back");
    let desc = multiapp(scene, h.size())?;
    let fills: Vec<Arc<Fill>> = desc.fills.values().cloned().collect();
    let first = prepare_all(&fills).map_err(|e| format!("{block}: {e}"))?;
    let segments: usize = first.iter().map(|f| f.segments.len()).sum();
    let hash = outputs_sha256(&first).map_err(|e| format!("{block}: {e}"))?;
    drop(first);
    // The host's calibration probes run on the system's default device,
    // the one `MetalRenderer::new` takes.
    let device =
        MTLCreateSystemDefaultDevice().ok_or_else(|| format!("{block}: no Metal device"))?;
    let mut w = PrepareAll { fills, last: None };
    let items = vec![
        ("fills".to_string(), w.fills.len().to_string()),
        ("output_segments".to_string(), segments.to_string()),
        ("outputs_sha256".to_string(), hash.clone()),
    ];
    h.block(
        block.clone(),
        Pace::B2b,
        PREPARE_FRAMES,
        &device,
        &mut w,
        items,
    )?;
    let last = w
        .last
        .take()
        .ok_or_else(|| format!("{block}: no timed frame"))?;
    let again = outputs_sha256(&last).map_err(|e| format!("{block}: {e}"))?;
    if again != hash {
        return Err(format!(
            "{block}: the last timed frame's outputs hash to {again}, the untimed call's to {hash}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::Segment;

    /// The encoding by hand for two fills, and the hash's sensitivity to
    /// a rule, a coordinate and the split of segments between fills.
    /// Mutation run: `outputs_bytes` with the segment count left out (the
    /// `extend_from_slice` of the length removed): the bytes differed
    /// from the expected ones and the test failed; restored.
    #[test]
    fn outputs_bytes_and_hash() {
        let s = |a, b, c, d| Segment::new(a, b, c, d);
        let a = PreparedFill {
            segments: vec![s(1, -2, 3, 4)],
            rule: FillRule::NonZero,
        };
        let b = PreparedFill {
            segments: vec![s(5, 6, 7, 8)],
            rule: FillRule::EvenOdd,
        };
        let mut want = vec![0u8];
        want.extend_from_slice(&1u64.to_le_bytes());
        for v in [1i32, -2, 3, 4] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.push(1);
        want.extend_from_slice(&1u64.to_le_bytes());
        for v in [5i32, 6, 7, 8] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(outputs_bytes(&[a.clone(), b.clone()]), want);

        let h = outputs_sha256(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(h.len(), 64);
        assert_eq!(h, outputs_sha256(&[a.clone(), b.clone()]).unwrap());
        // One fill with both segments against two fills of one each.
        let both = PreparedFill {
            segments: vec![s(1, -2, 3, 4), s(5, 6, 7, 8)],
            rule: FillRule::NonZero,
        };
        let one = PreparedFill {
            segments: vec![s(1, -2, 3, 4)],
            rule: FillRule::NonZero,
        };
        let other = PreparedFill {
            segments: vec![s(5, 6, 7, 8)],
            rule: FillRule::NonZero,
        };
        assert_ne!(
            outputs_sha256(&[both]).unwrap(),
            outputs_sha256(&[one, other]).unwrap()
        );
        let mut b2 = b.clone();
        b2.rule = FillRule::NonZero;
        assert_ne!(h, outputs_sha256(&[a.clone(), b2]).unwrap());
        let mut b3 = b;
        b3.segments[0].y1 = 9;
        assert_ne!(h, outputs_sha256(&[a, b3]).unwrap());
    }
}
