// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The plain types of design/015's "The calls" (step rl0-t):
//! `TimelineValue` (moved to `spinext-core`, with `new`) and
//! `RasterBytes::size`, against hand numbers.

use spinext_core::{RasterBytes, TimelineValue};

#[test]
fn timeline_value_new_and_get() {
    for n in [0, 1, 2, 7, 1 << 40, u64::MAX] {
        assert_eq!(TimelineValue::new(n).get(), n);
    }
    assert_eq!(TimelineValue::ZERO, TimelineValue::default());
    assert_eq!(TimelineValue::ZERO, TimelineValue::new(0));
    assert_eq!(TimelineValue::ZERO.get(), 0);
}

#[test]
fn timeline_value_next() {
    assert_eq!(TimelineValue::ZERO.next(), TimelineValue::new(1));
    assert_eq!(TimelineValue::new(41).next(), TimelineValue::new(42));
    assert_eq!(TimelineValue::new(41).next().get(), 42);
    let mut v = TimelineValue::default();
    for n in 1..=5 {
        v = v.next();
        assert_eq!(v.get(), n);
    }
}

#[test]
fn timeline_value_ordering() {
    let a = TimelineValue::new(3);
    let b = TimelineValue::new(4);
    assert!(a < b && b > a && a <= a && a >= a);
    assert!(TimelineValue::ZERO < TimelineValue::new(1));
    assert!(a.next() == b && a < a.next());
    assert_eq!(a.max(b), b);
    assert_eq!(
        TimelineValue::new(u64::MAX).cmp(&TimelineValue::new(1)),
        std::cmp::Ordering::Greater
    );
    let mut v = vec![
        TimelineValue::new(9),
        TimelineValue::ZERO,
        TimelineValue::new(2),
    ];
    v.sort();
    assert_eq!(
        v,
        [
            TimelineValue::ZERO,
            TimelineValue::new(2),
            TimelineValue::new(9)
        ]
    );
}

#[test]
fn raster_bytes_size_by_hand() {
    // An empty raster: its header and one row start.
    assert_eq!(RasterBytes::size(0, 1), 36);
    // One entry on one row: two row starts.
    assert_eq!(RasterBytes::size(1, 2), 16 + 8 + 32);
    // 10 entries over 4 rows.
    assert_eq!(RasterBytes::size(10, 5), 160 + 20 + 32);
    assert_eq!(RasterBytes::size(0, 0), 32);
    assert_eq!(RasterBytes::size(1000, 101), 16_000 + 404 + 32);
    // Large counts do not overflow u64.
    assert_eq!(
        RasterBytes::size(1 << 40, 1 << 30),
        (1u64 << 44) + (1u64 << 32) + 32
    );
}

#[test]
fn raster_bytes_is_plain_data() {
    let a = RasterBytes {
        bytes: 36,
        exact: true,
    };
    let b = a;
    assert_eq!(a, b);
    assert_ne!(
        a,
        RasterBytes {
            bytes: 36,
            exact: false
        }
    );
}
