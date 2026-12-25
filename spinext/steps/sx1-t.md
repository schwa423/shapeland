# sx1-t: tests for Shapeland drawing with Spinext, step s1 (design/038)

You write the tests of s1 before its builder starts (D-19). Your tree is
`../spinext-sx1`, branch `spinext-sx1`, taken from `spinext-paint-core`, whose merge
s1 waits for; the design itself is on `spinext` only: read it there.

**What s1 builds.** `PixelRenderer` in `crates/render` (a renderer that returns its
own bytes, whole surface, with their channel order); the engine's upload of damaged
rows and a public constructor; `Engine::draw` with `FrameError::Lost` and refusals;
the crate `crates/render-spinext`, generic over `spinext_core::Renderer`, every shape
rasterized each frame; the variable `SHAPELAND_RENDERER`.

**Tests**, each with the mutation it must catch named beside it, and why (D-164):

1. A damaged frame equals a full one in bytes, over random scenes and damage, also
   where the renderer repaints one rectangle around the damage, as Forma would.
2. A stub renderer, not Spinext, pins the contract: damaged rows only are uploaded;
   bytes outside the damage may be old or new; both channel orders; padding of rows.
3. Red and blue: an RGBA and a BGRA engine agree after `Pixels::to_rgba`, with colours
   whose red and blue differ.
4. Resize, larger and smaller, draws in full; a size of one row or one column.
5. A stub that fails once gives `Lost`, the frame loop does not advance, and the next
   full draw is right; twice in a row; a refusal leaves the picture and says why.
6. `SHAPELAND_CHECK_BLITS=1` holds over a run of the harness's demo scenes.
7. `cpu`, `simd` and `metal` behind the crate give the same bytes for the demo's
   scenes; circles and rectangles at fractional places; alpha.
8. The variable: each name, no name, an unknown name (an error that lists the names).

Names you must assume stand in one table in one file. GPU tests skip without a GPU as
the crate's existing ones do. No existing test is edited except the one line the
design names (`spinext_tests.rs` line 59 belongs to s2, not to you).

**Now: writing only**: no cargo, no rustc, no GPU; `rustfmt --check` on a file is fine.

Rules: `o1.md` "Rules"; no commit but `wip` by path on your branch. Hand back: files,
cases, what the design left unclear with the reading you took, mutations expected.
