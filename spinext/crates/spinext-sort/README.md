# spinext-sort

A stable sort of 64-bit keys on the bits `lo` to 63, for Spinext's
`metal` implementation, as `design/004-spinext-sort.md` describes: an
LSD radix sort with 8-bit digits, each pass a count, a scan and a
scatter over fixed-size blocks, alternating between a key buffer `A`
and a scratch buffer `B`.

## What exists

This crate has no GPU code yet, and no dependencies. It builds on any
host.

- **Shared arithmetic** (`src/lib.rs`): `SortedBits` (pass count
  `ceil((64 - lo) / 8)`, each pass's `Digit`, the result buffer: `A`
  when the pass count is even, `B` when odd), `MAX_COUNT` (2²⁸), and the
  argument checks `check_direct`, `check_indirect`, `check_maximum` and
  `read_count`, which return a `SortError` rather than panicking.
- **The oracle** `sort_reference`: `keys.sort_by_key(|k| k >> lo)`.
- **`suite`**: the `SorterUnderTest` trait, the seam every sorter is
  tested through, and `suite::run`, which returns a `Report` of named
  `Failure`s: sizes around the sorter's block size up to 2²⁰, eight
  values of `lo`, six seeded key distributions, stability, guard keys
  after the count in both buffers, reuse, indirect counts (zero,
  ordinary, above the maximum) and invalid arguments.
- **`ReferenceSorter`**: the oracle behind the seam.
- **`model::ModelSorter`**: a CPU model of the kernels' algorithm, with
  the block size a parameter; `model::count`, `model::scan` and
  `model::scatter` each do what one dispatch does.

`tests/faulty.rs` holds faulty versions of the model, one fault each
(unstable, comparing bits below `lo`, dropping the last partial block,
the wrong result buffer, writing past the count, indirect counts not
clamped or not read, state left from an earlier sort, and others), and
checks that the suite fails each with the check named for its fault.

## Running the suite

```sh
cargo test -p spinext-sort            # about 75 s of tests in debug
cargo test -p spinext-sort --release  # under 10 s
```

To run it on another sorter, implement `suite::SorterUnderTest` and
call `suite::run` on a newly created sorter (the reuse cases run first,
on its first use). `report.passed()` says whether every check passed,
and the report's `Display` lists each failure with its check, case and
first differing index.
