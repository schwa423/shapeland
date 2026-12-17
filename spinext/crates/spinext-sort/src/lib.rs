// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stable radix sort of 64-bit keys on the bit range `lo` to 63
//! (`design/004-spinext-sort.md`).
//!
//! This crate holds what needs no GPU:
//!
//! - the arithmetic that callers and kernels share: [`SortedBits`] (pass
//!   count, digit positions and widths, which buffer holds the result),
//!   the count limit [`MAX_COUNT`], and the argument checks
//!   [`check_direct`] and [`check_indirect`], which return [`SortError`];
//! - the oracle [`sort_reference`];
//! - [`ReferenceSorter`], which sorts with the oracle, and
//!   [`model::ModelSorter`], a CPU model of the count, scan and scatter
//!   passes the kernels run;
//! - the test [`suite`], which every implementation of
//!   [`suite::SorterUnderTest`] must pass;
//! - on macOS, `metal`, the Metal sorter: `MetalSorter` (`new()`,
//!   `sort()`, `sort_indirect()`, `block_size()`, `max_count()`, `path()`),
//!   the `Path` it runs and that path's options (`Count`, `WriteOut`,
//!   `PostOrder`, `LookBackOptions`), the `IndirectCount` an indirect sort
//!   reads, the [`ResultBuffer`] a sort returns, the errors [`SortError`]
//!   and `CreateError`, and the type names `Device`, `Buffer` and
//!   `CommandBuffer`; and `metal::testing`, for this crate's tests and
//!   measurement program and not a stable interface (stage encoders,
//!   the suite's adapter, bound kernels, timestamps, buffer helpers).

#[cfg(target_os = "macos")]
pub mod metal;
pub mod model;
mod reference;
pub mod suite;

pub use reference::ReferenceSorter;

use core::fmt;

/// The most keys one sort may take: 2²⁸.
pub const MAX_COUNT: usize = 1 << 28;

/// Bits in one digit, except a narrower top digit.
pub const DIGIT_BITS: u32 = 8;

/// The number of digit values, and so of counts per block in a pass.
pub const RADIX: usize = 1 << DIGIT_BITS;

/// One of the two key buffers a sort ping-pongs between.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResultBuffer {
    /// The buffer that holds the input keys.
    A,
    /// The scratch buffer.
    B,
}

impl ResultBuffer {
    /// The other buffer.
    pub fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

impl fmt::Display for ResultBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::A => "A",
            Self::B => "B",
        })
    }
}

/// An invalid argument to a sort or to a sorter's creation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortError {
    /// `lo` is not in 0 to 63.
    LoOutOfRange {
        /// The `lo` given.
        lo: u32,
    },
    /// A count (or, for an indirect sort, the maximum count given) is
    /// above the sorter's maximum.
    CountAboveMaximum {
        /// The count given.
        count: usize,
        /// The sorter's maximum count.
        maximum: usize,
    },
    /// A sorter's maximum count is above [`MAX_COUNT`].
    MaximumAboveLimit {
        /// The maximum asked for.
        maximum: usize,
    },
    /// A key buffer holds fewer keys than the sort needs.
    BufferTooShort {
        /// Which buffer.
        buffer: ResultBuffer,
        /// Its length in keys.
        len: usize,
        /// The keys it must hold: the count, or for an indirect sort the
        /// maximum count.
        needed: usize,
    },
    /// The byte offset of an indirect sort's count is not a multiple of
    /// 4, or the 4 bytes there do not lie within the count buffer.
    CountOffsetInvalid {
        /// The byte offset given.
        offset: usize,
        /// The count buffer's length in bytes.
        len: usize,
    },
    /// A block size of zero.
    BlockSizeZero,
    /// Buffers `A` and `B` of a GPU sort are the same buffer. A sort
    /// reads each pass's input from one and writes its output to the
    /// other, so they must be two different buffers.
    SameBuffer,
}

impl fmt::Display for SortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::LoOutOfRange { lo } => write!(f, "lo {lo} is not in 0 to 63"),
            Self::CountAboveMaximum { count, maximum } => {
                write!(f, "count {count} is above the maximum {maximum}")
            }
            Self::MaximumAboveLimit { maximum } => {
                write!(f, "maximum count {maximum} is above the limit {MAX_COUNT}")
            }
            Self::BufferTooShort {
                buffer,
                len,
                needed,
            } => write!(f, "buffer {buffer} holds {len} keys, {needed} needed"),
            Self::CountOffsetInvalid { offset, len } => write!(
                f,
                "count offset {offset} is not a 4-byte aligned word within {len} bytes"
            ),
            Self::BlockSizeZero => f.write_str("block size is zero"),
            Self::SameBuffer => f.write_str("A and B are the same buffer"),
        }
    }
}

impl std::error::Error for SortError {}

/// The position and width of one pass's digit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digit {
    /// The digit's lowest bit.
    pub shift: u32,
    /// The digit's width in bits, 1 to 8.
    pub width: u32,
}

impl Digit {
    /// The mask of `width` low bits.
    pub fn mask(self) -> u64 {
        (1u64 << self.width) - 1
    }

    /// The digit's value in `key`, below `2^width`.
    pub fn of(self, key: u64) -> usize {
        ((key >> self.shift) & self.mask()) as usize
    }
}

/// A validated lowest sorted bit `lo`, and the pass arithmetic that
/// follows from it.
///
/// Digit `i` is bits `lo + 8i` to `lo + 8i + 7`; the top digit is
/// narrower when `64 - lo` is not a multiple of 8. No bit below `lo` is
/// in any digit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortedBits {
    lo: u32,
}

impl SortedBits {
    /// Checks that `lo` is in 0 to 63.
    pub fn new(lo: u32) -> Result<Self, SortError> {
        if lo < 64 {
            Ok(Self { lo })
        } else {
            Err(SortError::LoOutOfRange { lo })
        }
    }

    /// The lowest sorted bit.
    pub fn lo(self) -> u32 {
        self.lo
    }

    /// The number of passes, `ceil((64 - lo) / 8)`, 1 to 8.
    pub fn passes(self) -> u32 {
        (64 - self.lo).div_ceil(DIGIT_BITS)
    }

    /// The digit of pass `pass`, counted from 0 at the least significant.
    ///
    /// # Panics
    ///
    /// If `pass` is not below [`passes`](Self::passes).
    pub fn digit(self, pass: u32) -> Digit {
        assert!(pass < self.passes(), "pass {pass} of {}", self.passes());
        let shift = self.lo + DIGIT_BITS * pass;
        Digit {
            shift,
            width: DIGIT_BITS.min(64 - shift),
        }
    }

    /// Every pass's digit, least significant first.
    pub fn digits(self) -> impl Iterator<Item = Digit> {
        (0..self.passes()).map(move |pass| self.digit(pass))
    }

    /// The buffer that holds the result: `A` when the pass count is even,
    /// `B` when odd.
    pub fn result_buffer(self) -> ResultBuffer {
        if self.passes().is_multiple_of(2) {
            ResultBuffer::A
        } else {
            ResultBuffer::B
        }
    }
}

/// Checks a sorter's maximum count against [`MAX_COUNT`].
pub fn check_maximum(maximum: usize) -> Result<(), SortError> {
    if maximum > MAX_COUNT {
        Err(SortError::MaximumAboveLimit { maximum })
    } else {
        Ok(())
    }
}

fn check_buffers(a_len: usize, b_len: usize, needed: usize) -> Result<(), SortError> {
    for (buffer, len) in [(ResultBuffer::A, a_len), (ResultBuffer::B, b_len)] {
        if len < needed {
            return Err(SortError::BufferTooShort {
                buffer,
                len,
                needed,
            });
        }
    }
    Ok(())
}

/// Checks a direct sort's arguments, in this order: `lo`, then `count`
/// against the sorter's `maximum`, then buffer `A`'s length, then `B`'s.
/// The first that fails is the error.
pub fn check_direct(
    lo: u32,
    count: usize,
    maximum: usize,
    a_len: usize,
    b_len: usize,
) -> Result<SortedBits, SortError> {
    let bits = SortedBits::new(lo)?;
    if count > maximum {
        return Err(SortError::CountAboveMaximum { count, maximum });
    }
    check_buffers(a_len, b_len, count)?;
    Ok(bits)
}

/// Checks an indirect sort's arguments, in this order: `lo`, then the
/// caller's `max_count` against the sorter's `maximum`, then buffer `A`'s
/// length, then `B`'s (each must hold `max_count` keys), then the count's
/// byte offset within a count buffer of `count_len` bytes.
pub fn check_indirect(
    lo: u32,
    max_count: usize,
    maximum: usize,
    a_len: usize,
    b_len: usize,
    count_offset: usize,
    count_len: usize,
) -> Result<SortedBits, SortError> {
    let bits = SortedBits::new(lo)?;
    if max_count > maximum {
        return Err(SortError::CountAboveMaximum {
            count: max_count,
            maximum,
        });
    }
    check_buffers(a_len, b_len, max_count)?;
    let in_range = count_offset
        .checked_add(4)
        .is_some_and(|end| end <= count_len);
    if !count_offset.is_multiple_of(4) || !in_range {
        return Err(SortError::CountOffsetInvalid {
            offset: count_offset,
            len: count_len,
        });
    }
    Ok(bits)
}

/// Reads an indirect sort's count as the GPU does: a little-endian `u32`
/// at a 4-byte aligned byte offset.
pub fn read_count(source: &[u8], offset: usize) -> Result<u32, SortError> {
    let invalid = SortError::CountOffsetInvalid {
        offset,
        len: source.len(),
    };
    if !offset.is_multiple_of(4) {
        return Err(invalid);
    }
    let end = offset.checked_add(4).ok_or(invalid)?;
    let bytes = source.get(offset..end).ok_or(invalid)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// The number of keys an indirect sort sorts: the count read, clamped to
/// the caller's maximum count.
pub fn clamp_count(read: u32, max_count: usize) -> usize {
    (read as usize).min(max_count)
}

/// The oracle: a stable sort on bits `lo` to 63.
///
/// `lo` above 63 is treated as 64, which sorts on no bits and leaves the
/// keys in place; the GPU sorters reject it instead.
pub fn sort_reference(keys: &mut [u64], lo: u32) {
    if lo < 64 {
        keys.sort_by_key(|k| k >> lo);
    }
}
