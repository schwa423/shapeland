# shapeland

A prototype vector scene graph in the shape of Fuchsia's
[Flatland2](https://fuchsia.dev) composition API: multiple components
compose a global scene via view/viewport linking, and no pixel data exists
anywhere until the final render — enabling near-optimal damage-rect
incremental rendering.

This crate is the umbrella for the `shapeland-*` family
(`shapeland-damage`, `shapeland-frameloop`, `shapeland-render`, …). It is
under active early development; see the
[repository](https://github.com/schwa423/shapeland) for design documents
and status.

## License

Apache-2.0 OR MIT, at your option.
