# f0-t: tests and skeletons for step f0 of design/019 (rows, log fields, units)

Design: `design/019-spinext-flush-overlap.md` (Draft; built on the side
branch `spinext-019` under D-83 item 3, never merged before approval).
You are the test agent (D-19): you write skeletons and tests; a
different agent builds.

## What f0 is

The "Steps" table's row f0, and the sections it names: section 7
(`FlushLog`'s two new fields and the meaning of `flush_log()` as a
group's sum), section 8 (the rows added to `bench` and `bench-second`
frames; in f0 the early rows are zero and `gpu_frame` equals
`gpu_cb_plain`, since nothing flushes early yet), `take_flush_times`
(section 7 or 8, as the design places it), the Tiger row pair that
measures one more command buffer's cost (the flush in a command buffer
of its own, unwaited, against joined), and a paced Paris zoom unit
beside `Unit::Paced`'s present units. f0 changes no behaviour of the
renderer: no early flush exists after it.

## Your work

1. Skeletons with `todo!()` bodies (or zero-returning where a `todo!()`
   would break existing tests) for every public or hidden item f0 adds,
   with the names and types the design gives. Where the design does not
   give a name or a type, stop and report rather than choose.
2. New test files only (no existing test file is edited; the design
   promises "existing tests unedited"):
   - in `spinext-metal/tests/`: the new `FlushLog` fields' values for
     frames of today's renderer (no early flush: `early == 0`,
     `early_deferred == 0`, the group sum equal to today's log), on
     `metal` with `SPINEXT_REQUIRE_METAL=1`; `take_flush_times` returning
     one entry per flush in commit order and draining;
   - in `spinext-timing/tests/`: every row of section 8 present on the
     `bench` and `bench-second` frame blocks with the f0 values; the
     Tiger row pair present; the paced Paris unit present, named as the
     design names it, and not in the default set if paced units are not.
   Mark what cannot pass before the builder with `#[ignore = "f0"]`.
3. Show for at least three tests that a wrong implementation fails them
   (a mutation of your skeleton's stand-in value, CPU side only), and
   restore the file exactly (`cp`, `touch`, `cmp`).

## Must pass

`spinext/scripts/check.sh fast OUT spinext-metal spinext-timing` with
`GPU_LOCK`, `SPINEXT_CORPUS`, `SPINEXT_BENCH_SCENES` set as your prompt
says and `IGNORED="-p spinext-metal -p spinext-timing"`: fmt, clippy,
android, gpu 0; the ignored run fails only at your `todo!()`s.

## Report

Files added and skeleton signatures; tests by name with what each pins;
the check's status lines and totals; the mutations; every place the
design left a name, type or value open.
