// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frames and passes of step sp1's checks (design/010, "Testing
//! plan"), shared by `sp1_model.rs` and `gpu_sp1.rs`: the per-stage
//! scenes, the banded frames, frames generated with nested clipped groups
//! that start at the same instance, the generated sequences, the
//! multi-app scenes (plain and rounded) and resvg's corpus; each frame's
//! passes at T4, T8 and T16, with its own damage and with the whole
//! surface, each as one pass and as bands; today's item order (clip
//! items first), kept here; and the order sp1 places items in.
//!
//! Each test file includes this module and the `common` and
//! `stage_check` modules it uses.

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use std::collections::BTreeMap;

use spinext_core::layout::{FrameKey, NO_CLIP, PlaceItem, WHO};
use spinext_core::{Color, Frame, PreparedFill, RasterId, Rect, SurfaceSize, TileSize};
use spinext_metal::model::band::Band;
use spinext_metal::model::packed::{self, RasterBound};
use spinext_metal::model::place::{self, Damage, FrameTables, NO_INSTANCE, Placed};
use spinext_metal::model::pool::RasterPool;
use spinext_metal::model::rasterize;
use spinext_testkit::generate::Sequence;
use spinext_testkit::scene::FillId;

use super::common::{generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills};
use super::stage_check::{
    BandedDamage, banded_fills, banded_frames, damages, fill_bounds, group, groups, instance,
    scenes,
};

// ------------------------------------------------------------- the sets

/// Frames that share their fills: fill `n` is `RasterId(n)` in every
/// frame and header `n` of the pool.
pub struct FrameSet {
    /// Names the set in failure messages.
    pub name: String,
    /// The prepared fills.
    pub fills: Vec<PreparedFill>,
    /// The frames, in the order a renderer draws them.
    pub frames: Vec<Frame>,
}

/// A sequence's prepared fills in id order and the raster id of each:
/// fill `n` is `RasterId(n)`.
fn sequence_held(sequence: &Sequence) -> (Vec<PreparedFill>, BTreeMap<FillId, RasterId>) {
    let mut fills = Vec::new();
    let mut ids = BTreeMap::new();
    for (n, (id, fill)) in sequence_fills(sequence).into_iter().enumerate() {
        fills.push(spinext_core::prepare(&fill).expect("a valid fill"));
        ids.insert(id, RasterId(n as u32));
    }
    (fills, ids)
}

/// Each frame of `sequence` with its own damage (frame 0 the whole
/// surface), then its last frame again with the whole surface.
fn sequence_set(name: &str, sequence: &Sequence) -> FrameSet {
    let (fills, ids) = sequence_held(sequence);
    let mut frames: Vec<Frame> = sequence
        .scenes()
        .enumerate()
        .map(|(k, scene)| {
            let mut f = scene.to_frame(&ids).expect("every fill held");
            if k == 0 {
                f.damage = vec![Rect::of_surface(f.size)];
            }
            f
        })
        .collect();
    let mut last = frames.last().expect("a frame").clone();
    last.damage = vec![Rect::of_surface(last.size)];
    frames.push(last);
    FrameSet {
        name: name.to_string(),
        fills,
        frames,
    }
}

/// The per-stage scenes, each with every damage list of `damages()`.
pub fn per_stage_sets() -> Vec<FrameSet> {
    scenes()
        .into_iter()
        .map(|s| FrameSet {
            name: s.name.to_string(),
            frames: damages()
                .into_iter()
                .map(|d| {
                    let mut f = s.frame.clone();
                    f.damage = d;
                    f
                })
                .collect(),
            fills: s.fills,
        })
        .collect()
}

/// The banded frames, whole and partly damaged.
pub fn banded_sets() -> Vec<FrameSet> {
    [BandedDamage::Full, BandedDamage::Part]
        .into_iter()
        .map(|d| FrameSet {
            name: format!("banded {d:?}"),
            fills: banded_fills(),
            frames: banded_frames(d),
        })
        .collect()
}

/// A fixed linear congruential sequence.
pub struct Lcg(u64);

impl Lcg {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// A value in `0..m`.
    pub fn below(&mut self, m: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % u64::from(m)) as u32
    }
}

/// The number of frames [`tied_clip_set`] generates beside its fixed one.
pub const TIED_GENERATED: usize = 40;

/// Frames on the groups scene's fills (64 × 48) with clipped groups
/// nested in one another that start at the same instance: first a fixed
/// frame (groups 1 to 3 each clipped and each in the one before, group 3
/// holding instances 2 and 3, group 4 clipped beside them holding
/// instance 4, instances 0, 1 and 5 in the root), then
/// [`TIED_GENERATED`] frames from a fixed seed, each a chain of two to
/// four clipped groups (each in the one before) whose innermost holds the
/// first instance after one to three root instances, plus up to three
/// groups with random parents, clips and opacities, with instances in
/// depth-first order of the groups so that each group's are consecutive
/// (R15). Odd frames have the whole surface damaged, even ones
/// two rectangles.
pub fn tied_clip_set() -> FrameSet {
    let base = groups();
    let size = base.frame.size;
    let r = RasterId;
    let c = |n: u32| Color::new((40 * n) as u8, 100, (255 - 30 * n) as u8, 255);
    let mut frames = Vec::new();

    let mut f = Frame::new(size, Color::new(0, 0, 40, 255));
    f.groups = vec![
        group(0, 255, Some((r(2), 1, 2))),
        group(1, 200, Some((r(1), 3, 1))),
        group(2, 255, Some((r(0), -2, 4))),
        group(0, 255, Some((r(2), 20, 10))),
    ];
    f.instances = vec![
        instance(r(0), 0, 0, c(0), 0),
        instance(r(3), 10, 6, c(1), 0),
        instance(r(0), 4, 3, c(2), 3),
        instance(r(3), 12, 9, c(3), 3),
        instance(r(1), 22, 12, c(4), 4),
        instance(r(0), 30, 20, c(5), 0),
    ];
    f.damage = vec![Rect::of_surface(size)];
    frames.push(f);

    let mut x = Lcg::new(0x5eed_0001_d00d_cafe);
    for n in 0..TIED_GENERATED {
        let mut f = Frame::new(size, Color::new(0, 0, 40, 255));
        let chain = 2 + x.below(3);
        let first = 1 + x.below(3);
        let clip = |x: &mut Lcg| {
            (
                r(x.below(4)),
                x.below(40) as i32 - 8,
                x.below(30) as i32 - 6,
            )
        };
        for g in 0..chain {
            f.groups
                .push(group(g, 255 - x.below(2) as u8 * 55, Some(clip(&mut x))));
        }
        for _ in 0..x.below(4) {
            let parent = x.below(f.groups.len() as u32 + 1);
            let clipped = x.below(3) > 0;
            let opacity = 255 - x.below(2) as u8 * 100;
            f.groups
                .push(group(parent, opacity, clipped.then(|| clip(&mut x))));
        }
        // Instances in depth-first order of the groups, so that each
        // group's are consecutive (R15): `first` root instances, then the
        // chain's subtree (its groups other than the innermost holding no
        // instance of their own before their subgroups', the innermost
        // one to three), then the other subtrees of the root, a root
        // instance or none before each.
        let mut groups_k: Vec<u32> = vec![0; first as usize];
        let children = |f: &Frame, g: u32| -> Vec<u32> {
            (1..=f.groups.len() as u32)
                .filter(|&h| f.groups[h as usize - 1].parent == g)
                .collect()
        };
        let mut stack = Vec::new();
        let mut visit = |f: &Frame, x: &mut Lcg, out: &mut Vec<u32>, start: u32| {
            stack.clear();
            stack.push(start);
            while let Some(g) = stack.pop() {
                let own = if g < chain {
                    0
                } else if g == chain {
                    1 + x.below(3)
                } else {
                    x.below(3)
                };
                for _ in 0..own {
                    out.push(g);
                }
                let mut kids = children(f, g);
                kids.reverse();
                stack.extend(kids);
            }
        };
        visit(&f, &mut x, &mut groups_k, 1);
        for h in children(&f, 0).into_iter().filter(|&h| h != 1) {
            if x.below(2) == 1 {
                groups_k.push(0);
            }
            visit(&f, &mut x, &mut groups_k, h);
        }
        for (k, g) in groups_k.into_iter().enumerate() {
            f.instances.push(instance(
                r(x.below(4)),
                x.below(50) as i32 - 10,
                x.below(40) as i32 - 10,
                c(k as u32 % 6),
                g,
            ));
        }
        f.damage = if n % 2 == 1 {
            vec![Rect::of_surface(size)]
        } else {
            damages()[1].clone()
        };
        frames.push(f);
    }
    FrameSet {
        name: "tied clips".into(),
        fills: base.fills,
        frames,
    }
}

/// The generated sequences, half of them with group clips.
pub fn generated_sets() -> Vec<FrameSet> {
    generated_cases()
        .iter()
        .map(|c| sequence_set(&c.name, &c.sequence))
        .collect()
}

/// The multi-app scenes, plain windows.
pub fn multiapp_sets() -> Vec<FrameSet> {
    multiapp_cases(None)
        .iter()
        .map(|c| sequence_set(&c.name, &c.sequence))
        .collect()
}

/// The multi-app scenes, rounded windows (clip groups).
pub fn rounded_multiapp_sets() -> Vec<FrameSet> {
    rounded_multiapp_cases()
        .iter()
        .map(|c| sequence_set(&c.name, &c.sequence))
        .collect()
}

/// Whether resvg's corpus is present; when it is absent and
/// `SPINEXT_REQUIRE_CORPUS` is set, panics.
pub fn corpus_present() -> bool {
    let present = spinext_testkit::corpus::corpus_tests_dir().is_dir();
    assert!(
        present || !spinext_testkit::conformance::corpus_required(),
        "resvg's corpus is absent and required"
    );
    present
}

/// Every entry of resvg's corpus manifest, converted as check 12 converts
/// it, one set of one frame each (the whole surface damaged); none when
/// the corpus is absent ([`corpus_present`]). With `clipped_only`, only
/// the entries whose frame has a clipped group with an instance.
pub fn corpus_sets(clipped_only: bool) -> Vec<FrameSet> {
    use spinext_testkit::corpus;
    if !corpus_present() {
        eprintln!("resvg's corpus is absent: its frames skipped");
        return Vec::new();
    }
    let manifest = std::fs::read_to_string(corpus::manifest_path()).expect("the corpus manifest");
    let dir = corpus::corpus_tests_dir();
    let mut sets = Vec::new();
    for rel in corpus::manifest_entries(&manifest) {
        let scene = corpus::load_svg(&dir.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let desc = spinext_testkit::scene::from_corpus(&scene);
        let mut fills = Vec::new();
        let mut ids = BTreeMap::new();
        for (n, (&id, fill)) in desc.fills.iter().enumerate() {
            fills.push(spinext_core::prepare(fill).unwrap_or_else(|e| panic!("{rel}: {e}")));
            ids.insert(id, RasterId(n as u32));
        }
        let frame = desc.to_frame(&ids).expect("every fill held");
        if clipped_only && !has_clip_groups(&frame) {
            continue;
        }
        sets.push(FrameSet {
            name: rel.to_string(),
            fills,
            frames: vec![frame],
        });
    }
    assert!(!sets.is_empty(), "no corpus entry");
    sets
}

/// Whether some clipped group of `frame` has an instance: whether its
/// passes have clip items.
pub fn has_clip_groups(frame: &Frame) -> bool {
    let tables = place::frame_tables(frame, |id| id.0);
    tables
        .groups
        .iter()
        .skip(1)
        .any(|g| g.clip_header != NO_CLIP && g.first_instance != NO_INSTANCE)
}

/// Every set the model's checks run on.
pub fn all_sets() -> Vec<FrameSet> {
    let mut sets = per_stage_sets();
    sets.extend(banded_sets());
    sets.push(tied_clip_set());
    sets.extend(generated_sets());
    sets.extend(multiapp_sets());
    sets.extend(rounded_multiapp_sets());
    sets.extend(corpus_sets(false));
    sets
}

// ---------------------------------------------------------- item orders

/// Whether `item` is a clipped group's.
pub fn is_clip(item: &PlaceItem) -> bool {
    is_clip_who(item.who)
}

/// Whether the `who` word names a clipped group.
pub fn is_clip_who(who: u32) -> bool {
    WHO.field("clip").get(who.into()) == 1
}

/// The group or instance index of `who`.
pub fn who_index(who: u32) -> u32 {
    WHO.field("index").get(who.into()) as u32
}

/// The order sp1 places items in, as `(who, header, k)`: for each
/// instance k in ascending order, the clip item of every clipped group
/// whose first instance is k, in ascending group index, then instance
/// k's item.
pub fn sp1_order(tables: &FrameTables) -> Vec<(u32, u32, u32)> {
    let mut order = Vec::new();
    for (k, row) in tables.instances.iter().enumerate() {
        for (g, grp) in tables.groups.iter().enumerate().skip(1) {
            if grp.clip_header != NO_CLIP && grp.first_instance == k as u32 {
                order.push((place::clip_who(g as u32), grp.clip_header, k as u32));
            }
        }
        order.push((k as u32, row.header, k as u32));
    }
    order
}

/// Today's order of `items` (before sp1): every clip item first, in
/// ascending group index, then every instance in ascending index; each
/// item's rectangle kept and its prefix recomputed, saturated at
/// `u32::MAX` as `place_items_from_bounds` saturates it.
pub fn today_order(items: &[PlaceItem]) -> Vec<PlaceItem> {
    let mut clips: Vec<PlaceItem> = items.iter().filter(|i| is_clip(i)).copied().collect();
    clips.sort_by_key(|i| who_index(i.who));
    let mut instances: Vec<PlaceItem> = items.iter().filter(|i| !is_clip(i)).copied().collect();
    instances.sort_by_key(|i| who_index(i.who));
    let mut prefix = 0u64;
    clips
        .into_iter()
        .chain(instances)
        .map(|mut i| {
            i.prefix = u32::try_from(prefix).unwrap_or(u32::MAX);
            prefix += u64::from(i.tx1 - i.tx0) * u64::from(i.ty1 - i.ty0);
            i
        })
        .collect()
}

// ---------------------------------------------------------- the passes

/// A set's rasters in a pool, fill `n` as header `n`, and their bounds.
pub fn hold(fills: &[PreparedFill]) -> (RasterPool, Vec<RasterBound>) {
    let mut pool = RasterPool::default();
    for (n, f) in fills.iter().enumerate() {
        let (buffers, _) =
            rasterize::rasterize(&rasterize::segments_of(f), rasterize::rule_word(f.rule));
        assert_eq!(pool.add(buffers), n as u32, "header index of fill {n}");
    }
    (pool, fill_bounds(fills))
}

/// One pass of a frame, as the renderer would place it: its items from
/// the bounds (in `item_order`'s order), its key and its placed keys.
pub struct Pass<'a> {
    pub what: String,
    pub tables: &'a FrameTables,
    pub pool: &'a RasterPool,
    pub size: SurfaceSize,
    pub damage: Damage,
    pub tile: TileSize,
    pub items: Vec<PlaceItem>,
    pub key: FrameKey,
    pub placed: Placed,
}

impl Pass<'_> {
    /// Whether the pass has clip items (its key has a slot bit).
    pub fn clip(&self) -> bool {
        packed::has_clip_items(&self.items)
    }
}

/// What [`for_each_pass`] went through.
#[derive(Debug, Default, Clone, Copy)]
pub struct Coverage {
    pub frames: usize,
    pub passes: usize,
    pub banded_passes: usize,
    pub clipped_passes: usize,
}

/// The bands a frame's pass over `damage` is drawn in at a capacity
/// below its candidates (the most items one tile meets, or a quarter of
/// the candidates, whichever is more), or none when its candidates fit
/// that capacity; as `model_packed.rs` chooses them.
fn bands(items: &[PlaceItem], damage: &Damage) -> Vec<Band> {
    let candidates = packed::candidates(items);
    let whole = Band::of(damage);
    let (w, h) = (whole.width() as usize, whole.height() as usize);
    let mut per_tile = vec![0u64; w * h];
    for i in items {
        for ty in i.ty0..i.ty1 {
            for tx in i.tx0..i.tx1 {
                per_tile[(ty - whole.ty0) as usize * w + (tx - whole.tx0) as usize] += 1;
            }
        }
    }
    let largest = per_tile.iter().copied().max().unwrap_or(0);
    let capacity = largest.max(candidates.div_ceil(4)).max(1) as u32;
    if candidates <= u64::from(capacity) {
        return Vec::new();
    }
    packed::candidate_bands(items, damage, capacity)
}

/// Calls `f` with every pass of every frame of `sets` at T4, T8 and T16:
/// for each frame, its own damage and (when that is not already the
/// whole surface) the whole surface, each as one pass over D_T's box and
/// as the bands [`bands`] chooses. A damage with no tile has no pass.
pub fn for_each_pass(sets: &[FrameSet], mut f: impl FnMut(&Pass<'_>)) -> Coverage {
    let mut cov = Coverage::default();
    for set in sets {
        let (pool, bounds) = hold(&set.fills);
        for (n, frame) in set.frames.iter().enumerate() {
            cov.frames += 1;
            let size = frame.size;
            let tables = place::frame_tables(frame, |id| id.0);
            let whole = vec![Rect::of_surface(size)];
            let mut lists = vec![("own", frame.damage.clone())];
            if frame.damage != whole {
                lists.push(("whole", whole));
            }
            for tile in TileSize::ALL {
                for (dname, list) in &lists {
                    let damage = Damage::of(list, tile, size);
                    if damage.tiles.is_empty() {
                        continue;
                    }
                    let items =
                        packed::place_items_from_bounds(&tables, &bounds, &damage, tile, size);
                    let mut runs = vec![(None, damage.clone(), items.clone())];
                    for b in bands(&items, &damage) {
                        let bd = damage.band(b);
                        if bd.tiles.is_empty() {
                            continue;
                        }
                        let bi = packed::place_items_from_bounds(&tables, &bounds, &bd, tile, size);
                        runs.push((Some(b), bd, bi));
                    }
                    for (band, damage, items) in runs {
                        let key = packed::frame_key(&tables, &items, &damage);
                        let placed =
                            packed::place_packed(&items, &tables, &pool.view(), &damage, tile, key);
                        let pass = Pass {
                            what: format!(
                                "{}, frame {n}, T{}, {dname} damage, {}",
                                set.name,
                                tile.pixels(),
                                band.map_or("one pass".to_string(), |b| format!("band {b:?}"))
                            ),
                            tables: &tables,
                            pool: &pool,
                            size,
                            damage,
                            tile,
                            items,
                            key,
                            placed,
                        };
                        cov.passes += 1;
                        cov.banded_passes += usize::from(band.is_some());
                        cov.clipped_passes += usize::from(pass.clip());
                        f(&pass);
                    }
                }
            }
        }
    }
    cov
}
