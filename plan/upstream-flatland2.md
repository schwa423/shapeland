# Upstream notes: Flatland2

A parking lot for ideas arising from shapeland that are worth rolling back
into Fuchsia's Flatland2 design. These are not tasks for this repo — they're
recorded here so they aren't lost.

## Layer fast-path via API restriction *(2026-08-16)*

Flatland2 can reuse the previous frame's global transform graph bit-identically
when a frame's updates touch only Layer/LayerStack properties — but nothing
*prevents* a client from modifying the transform graph and falling off that
fast path. A trusted-factory-granted restricted protocol variant — allowing
only `CreateTransform()` (exactly once), `SetRootTransform()` (callable once),
`SetTransformContent(LayerStack)`, and layer-related methods — would make
unprivileged clients statically incapable of invalidating the cached global
transform graph. Shapeland will prototype this via `ShapelandFactory`
capability profiles (OQ-15); the same shape should be considered for the
Flatland2 API itself (cf. `TrustedFlatlandFactory`).
