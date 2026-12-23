# sl1: the demo requests paths without curves once for all levels (builder; design/027 s1)

Design: `design/027-spinext-shared-levels.md` (**In review, not
approved**; side branch under D-83 item 3), row s1, sections 1 and 5.
Worktree `../spinext-sl`, crate `spinext-timing`. Tests and skeleton are
committed: `src/demo/frame.rs` (`curve_free_fills`, `place_shared`,
`Stage::set_shared_levels`, `DemoScene::curve_free`, the two loaders
marked `// sl1:`), `tests/demo_second_shared.rs` (16 ignored),
`tests/gpu_demo_second_shared.rs` (5 ignored). Remove the ignores and
nothing else in a test.

Rulings on the test agent's open points: all four proposals stand.
1. A move just after the setting changes makes no layer call, as with
   `set_levels_kept`.
2. A path replaced in place leaves the mark wrong: the caller computes
   it again and clears the stage; the field's doc says so.
3. **Cost with the setting off is the point to get right.** Read the
   setting once a frame; with it off, no lookup and no other work per
   fill or instance. With it on, do not search a tree per miss: carry
   the mark where the fill is already resolved. Show in the report what
   is added to the path with the setting off.
4. The two getters stay.

Must pass: row s1's; every existing test unedited; the fast tier for
`spinext-timing` with `FEATURES=baselines`; the test agent's mutation
list (below) and three of your own.

Mutations: a curve-free fill requested at the frame's level; every fill
requested as shared; shared fills flattened at a level other than S; S in
the raster key; in `place_shared`: no refusal, `>=` for `>`, the empty
path refused, `segments` tested instead of `empty`, refusing before
`place_figures`, the figures' level used, the norm summed in another
order or with `hypot`; in the mark: only `QuadTo` or only `CubicTo`, only
the first two commands, a `LineTo` required, clip fills omitted, a
loader's set left empty; the setting on by default; dropped on switch, on
clear or in `set_preparation`; the cap scaled, constant, or a changed cap
ignored; `refuse_fills` ignored for shared fills.

Binding: `spinext/steps/night-rules.md`, `steps/o1.md` "Rules". No
commit. Report under 350 words.
