// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shared arithmetic against the formulas of design/004, written out
//! here independently, and every argument error.

use spinext_sort::{
    MAX_COUNT, ResultBuffer, SortError, SortedBits, check_direct, check_indirect, check_maximum,
    clamp_count, read_count, sort_reference,
};

#[test]
fn every_lo_against_the_formulas() {
    for lo in 0u32..64 {
        let bits = SortedBits::new(lo).unwrap();
        assert_eq!(bits.lo(), lo);
        // P = ceil((64 - lo) / 8), written without `div_ceil`, which the
        // crate uses, so the two are independent.
        #[allow(clippy::manual_div_ceil)]
        let passes = (64 - lo + 7) / 8;
        assert_eq!(bits.passes(), passes, "lo {lo}");
        let expected_result = if passes % 2 == 0 {
            ResultBuffer::A
        } else {
            ResultBuffer::B
        };
        assert_eq!(bits.result_buffer(), expected_result, "lo {lo}");
        // Digits tile bits lo to 63 exactly, upward, all 8 wide except a
        // narrower top digit.
        let mut covered = 0u64;
        let mut next = lo;
        for (i, digit) in bits.digits().enumerate() {
            assert_eq!(digit.shift, lo + 8 * i as u32, "lo {lo} pass {i}");
            assert_eq!(digit.shift, next, "lo {lo} pass {i}");
            let top = i as u32 == passes - 1;
            let width = if top { 64 - digit.shift } else { 8 };
            assert_eq!(digit.width, width, "lo {lo} pass {i}");
            assert!((1..=8).contains(&digit.width), "lo {lo} pass {i}");
            let field = ((1u128 << digit.width) - 1) << digit.shift;
            assert_eq!(covered as u128 & field, 0, "lo {lo}: digits overlap");
            covered |= field as u64;
            next = digit.shift + digit.width;
            assert_eq!(digit.of(u64::MAX), (1usize << digit.width) - 1);
            assert_eq!(digit.of(1u64 << digit.shift), 1);
        }
        assert_eq!(next, 64, "lo {lo}");
        let wanted = if lo == 0 {
            u64::MAX
        } else {
            !((1u64 << lo) - 1)
        };
        assert_eq!(covered, wanted, "lo {lo}");
    }
}

#[test]
fn examples_from_the_design() {
    // Spinel's composition keys: lo 28, 5 passes, result in B.
    let bits = SortedBits::new(28).unwrap();
    assert_eq!(bits.passes(), 5);
    assert_eq!(bits.result_buffer(), ResultBuffer::B);
    assert_eq!(bits.digit(4).width, 4);
    assert_eq!(SortedBits::new(0).unwrap().passes(), 8);
    assert_eq!(SortedBits::new(63).unwrap().passes(), 1);
    assert_eq!(MAX_COUNT, 268_435_456);
}

#[test]
fn lo_errors() {
    for lo in [64, 65, 1000, u32::MAX] {
        assert_eq!(SortedBits::new(lo), Err(SortError::LoOutOfRange { lo }));
        assert_eq!(
            check_direct(lo, 1, 10, 1, 1),
            Err(SortError::LoOutOfRange { lo })
        );
        assert_eq!(
            check_indirect(lo, 1, 10, 1, 1, 0, 4),
            Err(SortError::LoOutOfRange { lo })
        );
    }
}

#[test]
fn maximum_errors() {
    assert_eq!(check_maximum(MAX_COUNT), Ok(()));
    assert_eq!(check_maximum(0), Ok(()));
    assert_eq!(
        check_maximum(MAX_COUNT + 1),
        Err(SortError::MaximumAboveLimit {
            maximum: MAX_COUNT + 1
        })
    );
}

#[test]
fn direct_errors_in_order() {
    assert_eq!(
        check_direct(28, 10, 10, 10, 10),
        Ok(SortedBits::new(28).unwrap())
    );
    assert_eq!(
        check_direct(28, 0, 0, 0, 0),
        Ok(SortedBits::new(28).unwrap())
    );
    assert_eq!(
        check_direct(28, 11, 10, 11, 11),
        Err(SortError::CountAboveMaximum {
            count: 11,
            maximum: 10
        })
    );
    // The count is checked before the buffers.
    assert_eq!(
        check_direct(28, 11, 10, 0, 0),
        Err(SortError::CountAboveMaximum {
            count: 11,
            maximum: 10
        })
    );
    assert_eq!(
        check_direct(28, 10, 10, 9, 9),
        Err(SortError::BufferTooShort {
            buffer: ResultBuffer::A,
            len: 9,
            needed: 10
        })
    );
    assert_eq!(
        check_direct(28, 10, 10, 10, 9),
        Err(SortError::BufferTooShort {
            buffer: ResultBuffer::B,
            len: 9,
            needed: 10
        })
    );
}

#[test]
fn indirect_errors_in_order() {
    let ok = Ok(SortedBits::new(0).unwrap());
    assert_eq!(check_indirect(0, 10, 10, 10, 10, 0, 4), ok);
    assert_eq!(check_indirect(0, 10, 10, 10, 10, 28, 32), ok);
    assert_eq!(
        check_indirect(0, 11, 10, 11, 11, 0, 4),
        Err(SortError::CountAboveMaximum {
            count: 11,
            maximum: 10
        })
    );
    assert_eq!(
        check_indirect(0, 10, 10, 9, 10, 0, 4),
        Err(SortError::BufferTooShort {
            buffer: ResultBuffer::A,
            len: 9,
            needed: 10
        })
    );
    assert_eq!(
        check_indirect(0, 10, 10, 10, 9, 0, 4),
        Err(SortError::BufferTooShort {
            buffer: ResultBuffer::B,
            len: 9,
            needed: 10
        })
    );
    for (offset, len) in [(2, 8), (4, 4), (4, 7), (usize::MAX - 3, 8), (0, 0)] {
        assert_eq!(
            check_indirect(0, 10, 10, 10, 10, offset, len),
            Err(SortError::CountOffsetInvalid { offset, len }),
            "offset {offset} len {len}"
        );
    }
}

#[test]
fn reading_and_clamping_the_count() {
    let source: Vec<u8> = [7u32, 0x0102_0304, u32::MAX]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    assert_eq!(read_count(&source, 0), Ok(7));
    assert_eq!(read_count(&source, 4), Ok(0x0102_0304));
    assert_eq!(read_count(&source, 8), Ok(u32::MAX));
    for offset in [1, 12, usize::MAX - 3] {
        assert_eq!(
            read_count(&source, offset),
            Err(SortError::CountOffsetInvalid { offset, len: 12 })
        );
    }
    assert_eq!(clamp_count(0, 10), 0);
    assert_eq!(clamp_count(10, 10), 10);
    assert_eq!(clamp_count(11, 10), 10);
    assert_eq!(clamp_count(u32::MAX, MAX_COUNT), MAX_COUNT);
}

#[test]
fn reference_is_stable_on_the_sorted_bits_only() {
    let mut keys = vec![0x30, 0x21, 0x12, 0x03, 0x1f];
    sort_reference(&mut keys, 4);
    assert_eq!(keys, vec![0x03, 0x12, 0x1f, 0x21, 0x30]);
    let mut keys = vec![0x13, 0x12, 0x11];
    sort_reference(&mut keys, 4);
    assert_eq!(keys, vec![0x13, 0x12, 0x11]);
}
