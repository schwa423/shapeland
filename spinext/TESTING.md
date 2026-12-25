# How Spinext's pixels are tested

For someone new to the project. The binding rules are `SPEC.md`'s, R47 above all; this page
says why they look as they do.

## The idea

One renderer, `cpu`, is slow and written to be read. It is the reference: the others are right
when they equal it, byte for byte. A fault then shows as a difference and not as a matter of
taste, and no picture has to be approved by eye.

We compare at more than one place, since a wrong pixel at the end does not say which stage was
wrong:

```
shape -> lines -> what is kept of the shape -> coverage -> colours, blending -> pixels
                          |                       |                               |
                     compared (1)            compared (2)                    compared (3)
```

**Coverage** is how much of a pixel a shape covers, 0 to 255, before any colour.

1. **What is kept.** `simd` and the GPU's sort-based path keep the same list of entries for a
   shape as `cpu` does, so the lists are compared.
2. **Coverage.** The GPU's per-tile path (design/034, on a side branch until it merges) keeps
   finished coverage, one byte a pixel, and no such list. The list cannot be had back from the
   bytes: many lists give the same coverage. So its test makes the shape twice, works out the
   exact coverage from `cpu`'s list, reads back the GPU's bytes, and wants them equal at every
   pixel, with zeros outside the shape.
3. **Pixels.** Whole frames are compared with `cpu`'s.

## What is on disk, and what is not

Coverage is never stored: both sides are worked out in each run. What is stored is a hash of
each golden scene's final pixels (`crates/spinext-testkit/goldens/`), so that a change of `cpu`
itself is noticed too. The PNG files beside them are for people to look at; nothing reads them.

## What comparing coverage buys

- **It tells the stage.** Coverage equal and pixels unequal: the fault lies behind coverage, in
  colours, blending, images or effects. Coverage unequal: it lies in or before coverage, and
  nothing behind it needs looking at.
- **It keeps a permitted difference in its place.** Effects such as blurs may differ from the
  CPU's by a few levels, within limits of their own. Because coverage is held to equality by
  itself, such a limit cannot hide a wrong shape.
- **It finds faults that a frame hides**, such as a wrong value beneath an opaque shape.

What it does not do: it sets no limit on the differences behind coverage. Those have their own
checks. And if coverage itself is ever allowed to differ, first where it is made from distance
formulas (D-157), the comparison stays at this place with a limit in place of equality, and
what lies behind is still to be exact for the same coverage (D-158; not built).

## Later

Drawn diagrams in place of the sketch above, with one shape followed through all the stages.
