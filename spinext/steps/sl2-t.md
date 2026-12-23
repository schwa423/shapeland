# sl2-t: tests for step s2 of design/027, the timing group `shared-levels` (test agent, D-19)

Design: `design/027-spinext-shared-levels.md` (**In review, not
approved**; side branch under D-83 item 3): row s2, section 5 "Group
`shared-levels`", "Testing plan" (New, s2, if it has one). s0 and s1 are
built and committed (`Stage::set_shared_levels`, `flats_shared`).

Worktree `../spinext-sl`, crate `spinext-timing` only. The group is its
own module (beside `workloads/bench_second` and `workloads/bench_blocks`,
whose kinds, checks and items it follows), opt-in, registered as other
opt-in groups are. Write the skeleton (`todo!("sl2")` bodies; everything
existing unchanged with the group not named) and the tests, ignored for
`sl2`:
- the blocks' names, order, sizes and count, and that a default run does
  not contain them;
- the constant: `None` in s2; every stage of the group takes it from that
  one place, so that changing the constant alone changes every block (a
  test that takes the setting as a parameter, below the constant);
- each kind by its definition: `in-cold` (clear, A; timed B), `out-cold`
  (clear, B; timed A), `out-seen` (clear, A, B; timed A), `zoom`; what is
  held and uploaded before and in the timed frame, by `SecondBuilt`;
- checks: `metal` against `simd`, and with the setting at `Some(16 MB)`
  the check frames' bytes equal those with `None`;
- items: equal to `bench-second`'s for the kinds they share; the new ones
  the design names (`paths_uploaded`, `flat_bytes_held`, flats retired by
  the cap, `flats_shared`), against counts taken from the loaded scene,
  with s3's figures for Paris (`out-seen` 14,744; `in-cold` about 5,840;
  `out-cold` about 35,860 with the setting off) where the file is present;
- that the timed part holds no clear and no set-up.

**Phase 1 only for now: write without compiling** (single-file
`rustfmt --check` is fine). A timing run is about to use the machine: no
cargo, no GPU until told "build now". No existing test is edited; no
other group changes. Phase 2 as in `spinext/steps/night-rules.md`: your
own reference outside the tree, a mutation list for the builder. Open
points with a proposal each. Report under 350 words.

## Rulings (2026-12-23, D-119)

1. The brief's "with the setting off" was wrong: s3's three Paris figures
   are with it **on**, as the design says. Both states are tested.
2. `simd` is the reference for both scenes; `pixels` and `note` stay out
   of the item equality.
3. 16 MB is 16,000,000 bytes, as the design's other figures.
4. Flats retired by the cap are derived per frame from the release
   counts (`flats_cap_retired_*`).
5. `frame_fnv_{A,B,A2}` is added: s3 needs it to show equal bytes between
   two builds.
6. `arena_log` is added in s3.
7. `zoom` alternates its views as `bench-second` does.
8. The check's pixel comparison is shown by a fault of the builder's own
   (a frame altered in one stage), since no test can make the stages
   differ.
