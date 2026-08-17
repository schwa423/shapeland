# shapeland

A prototype vector scene graph in the shape of Fuchsia's Flatland2:
multiple components compose a global scene via view/viewport linking, and
no pixel data exists anywhere until the final render — enabling
near-optimal damage-rect incremental rendering.

Start with [plan/background.md](plan/background.md). Approved designs live
in [design/](design/), research notes in [research/](research/).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in this work by you, as defined in the Apache-2.0
license, shall be dual licensed as above, without any additional terms or
conditions.
