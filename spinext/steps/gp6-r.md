# gp6-r: review of gradients from stops (design/029, step p6)

Branch `spinext-paint-core`, commits 583c3cd3, b50806c4, 3b7021e3, against design/029
and `spinext/steps/gp6.md`. Reading only; terms as in `spinext/steps/r025.md`. Look
hardest at: the cache (can a row be rewritten while the last frame's items name it,
after a refused frame, after a full atlas, with two frames in flight?); K at octaves;
the map for turned, skewed and very large gradients, checked against exact arithmetic
of your own; damage when only a stop changes; what `SceneItem` no longer being `Copy`
costs a frame; the boundary (does an item name a renderer's type?); reasons missing in
the code (D-164). Report in the hand-back, must fix, should fix, may; at most 500 words.
