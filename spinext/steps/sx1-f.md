# sx1-f: what the review of design/038 s1 found, to mend (builder)

Tree `../spinext-sx1`, branch `spinext-sx1`, tip efa17866. Design: `design/038-*.md`; earlier
briefs `sx1-t.md`, `sx1.md`. The review (by reading) found no wrong pixels.

**Code, yours:**

1. **S2, the boundary.** `crates/harness/src/main.rs:71` and `:80` name Spinext types. Give
   `render-spinext` two constructors, simd and metal (`cfg(target_os = "macos")`), each returning
   `Box<dyn PixelRenderer>`; the harness names only them. Recovery then lives in that crate.
2. **M1, prepared.** On `spinext` a lost Metal GPU returns `Error::GpuFailed`; this branch does not
   have that variant yet, so the metal constructor cannot use it. Leave one marked place there for
   `with_recovery(metal, |m, e| ...)`: lost if `e == Error::GpuFailed`, then `m.recover()`, then
   true whether or not it succeeded. Write the exact code for the merge into
   `spinext/reports/sx1-merge.md`, with the test it needs (Metal's failure hook through
   `Engine::draw` gives `Lost`, then a full frame).
3. **S1, giving up.** The rule (two losses under 1 s apart) cannot fire on a stuck GPU, since
   `recover()` waits up to 2 s. Count losses with no good frame between them instead: give up at the
   third. A pure function decides what follows an outcome (draw in full next, skip, give up), so that
   it can be tested without a window.
4. **S3.** One private function in `crates/render/src/engine.rs` from the surface's format to the
   channel order, used by `for_surface_with` and `headless_with`; an unknown format is refused.
5. **N8**: remove `Engine::limits()` if nothing calls it. **N9**: wrap `translate.rs:33`.
6. **N2**: say in the crate's docs that a raster id is used once and what that costs until s2.

**Tests, a different agent's next** (do not write them; make them possible): S3's mapping; S4, a
coordinate past the limit refused through the engine; S5, counters unchanged after `Lost`; S6, the
choice of renderer and the function of item 3; N1, `rasters_do_not_pile_up` at 0 held; N4, a
translucent background; N5, a loss while the blit check is on; N6, the upload's length assert.

**Now: writing only**: a timing run is starting. No cargo, no rustc, no GPU, no window; `rustfmt
--check --edition 2024 --config skip_children=true` on single files is allowed. `git --no-pager diff
--no-ext-diff` always. Commit by path as "wip s1: ...", no push. Rules: `o1.md` "Rules". Hand back
once: what changed, what each test of the list can call, anything unclear.
