# r2-t: tests of `cpu` on rule I (design/034; test agent)

Tree: worktree `spinext-rule`, on r2's builder's `dad8fd41` and the
regenerated fixtures. Read `SPEC.md` sections 4 and 9 first, then design/034
section 1 ("The goldens, made anew"). Tests follow the text, not the code.

1. Unit tests of `spinext-cpu/src/rasterize.rs` that name the old helpers:
   rewritten by the text (values below come from the builder: work each out
   yourself, and report any that differs).
2. `spinext-cpu/tests/counters.rs` "shallow": pieces 4, entries 3 (hand sum in
   the test's comment); stale comments about cuts there.
3. `spinext-testkit/src/fixtures/examples.rs`, `example_9_2`; the old 9.2
   values in `spinext-cpu/src/coverage.rs`, `spinext-core/src/raster.rs`, the
   comment in `spinext-cpu/src/arith.rs` and in
   `spinext-timing/src/workloads/flat_bounds.rs`.
4. New: `spinext/reports/rule-i/cases.md`'s hand cases as a test of `cpu`
   (band pieces, pairs, raster value, coverage), worked by neither writer.
5. New: the design's check 3 (exact area of every golden scene's fills, within
   R36's bound) and check 4 (what may change against the old goldens) as
   ignored tests or a tool in `spinext-testkit`'s tests, the old rule's bytes
   read from `refs/heads/spinext`'s goldens, or from the old rule kept in test
   code; say which you chose and why.
6. Mutations of `rasterize.rs`: K rounded to nearest and up; ties down;
   ⌊w/h⌋ for ⌈w/h⌉; 1023 for 1024; q one late; the band's cut by the segment's
   direction; (0, 0) counted. Each caught by a named test; restore with `cp`,
   `touch`, `cmp`.

Compile and run: `spinext-core`, `-testkit`, `-cpu`. The goldens are not yet
written anew: list which golden tests fail, change none. `simd` and `metal`
fail until r3 and r4. No assertion is loosened. Files outside this list:
report first. Rules: "Rules" of `spinext/steps/o1.md`; `wip` commits by path.
