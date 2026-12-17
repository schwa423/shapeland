// The sort study's probe (see README.md beside this file; not part of the
// workspace): does a stable sort on the tile fields
// alone give the bytes of the sort on (ty, tx, k, slot)? See
// research/gpu-sort-study-findings.md, technique 1.

#![allow(dead_code)]

mod common;
mod stage_check;

use std::collections::BTreeMap;
use std::time::Instant;

use common::{generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills};
use spinext_core::layout::{FrameKey, PlaceItem, SLOT_CLIP, WHO, record_words};
use spinext_core::{
    Error, Frame, PreparedFill, RasterId, RasterValue, Rect, Renderer, Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::band::Band;
use spinext_metal::model::composite::{CompositeInputs, Rgba8};
use spinext_metal::model::packed::{self, RasterBound};
use spinext_metal::model::place::{self, Damage, FrameTables};
use spinext_metal::model::pool::RasterPool;
use spinext_metal::model::rasterize;
use spinext_testkit::generate::Sequence;
use stage_check::{damages, fill_bounds, scenes};

#[derive(Default)]
struct Stats {
    frames: usize,
    passes: usize,
    identical: usize,
    different: usize,
    bits_a: Vec<u32>,
    bits_b: Vec<u32>,
    // Mutations: passes where the mutated B differs from A.
    mut_reverse_diff: usize,
    mut_row_only_diff: usize,
    mut_eligible: usize,
    // Clip passes: B on the reordered items (clip item just before its
    // first instance's item) against A.
    alt_checked: usize,
    alt_same_order: usize,
    alt_same_pixels: usize,
    b_pixels_differ: usize,
    // Differing tiles: those holding a clip key; those that do not.
    diff_tiles: usize,
    diff_tiles_without_clip: usize,
    examples: Vec<String>,
}

fn is_clip(item: &PlaceItem) -> bool {
    WHO.field("clip").get(item.who.into()) == 1
}

fn sort_lo(keys: &[u64], lo: u32) -> Vec<u64> {
    let mut v = keys.to_vec();
    spinext_sort::sort_reference(&mut v, lo);
    v
}

fn decode(key: FrameKey, d: &Damage, k: u64) -> (u32, u32, u32, u32) {
    let f = key.unpack(k);
    (f.ty + d.ty0, f.tx + d.tx0, f.k, f.slot)
}

/// Clip items moved to just before their first instance's item, ties in
/// group order; prefixes recomputed.
fn reorder(items: &[PlaceItem]) -> Vec<PlaceItem> {
    let mut clips: Vec<PlaceItem> = items.iter().copied().filter(is_clip).collect();
    clips.sort_by_key(|i| i.k); // stable: group order on ties
    let inst: Vec<PlaceItem> = items.iter().copied().filter(|i| !is_clip(i)).collect();
    let mut out = Vec::with_capacity(items.len());
    let mut c = 0;
    for i in inst {
        while c < clips.len() && clips[c].k <= i.k {
            out.push(clips[c]);
            c += 1;
        }
        out.push(i);
    }
    out.extend_from_slice(&clips[c..]);
    let mut prefix = 0u32;
    for i in &mut out {
        i.prefix = prefix;
        prefix += (i.tx1 - i.tx0) * (i.ty1 - i.ty0);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn composite_of(
    tables: &FrameTables,
    view: spinext_metal::model::pool::PoolView<'_>,
    damage: &Damage,
    tile: TileSize,
    size: spinext_core::SurfaceSize,
    key: FrameKey,
    sorted: &[u64],
    records: &[u32],
    counts: &[u32],
) -> (Vec<u32>, Vec<u32>) {
    let ranges = packed::segment_packed(sorted, damage, key);
    let mut target = vec![0x1234_5678u32; size.width as usize * size.height as usize];
    let mut counts = counts.to_vec();
    packed::composite_packed::<Rgba8>(
        &CompositeInputs {
            tile,
            size,
            background: tables.background,
            sorted_keys: sorted,
            tile_ranges: &ranges,
            records,
            pool: view,
            instances: &tables.instances,
            groups: &tables.groups,
            damage,
        },
        key,
        &mut target,
        &mut counts,
    );
    (target, counts)
}

/// One pass over `damage`: A against B, the mutations, and on clip passes
/// the reordered items.
#[allow(clippy::too_many_arguments)]
fn check_pass(
    st: &mut Stats,
    what: &str,
    pool: &RasterPool,
    bounds: &[RasterBound],
    tables: &FrameTables,
    damage: &Damage,
    tile: TileSize,
    size: spinext_core::SurfaceSize,
) {
    let view = pool.view();
    let items = packed::place_items_from_bounds(tables, bounds, damage, tile, size);
    let key = packed::frame_key(tables, &items, damage);
    let placed = packed::place_packed(&items, tables, &view, damage, tile, key);
    let a = packed::sort_packed(&placed.keys, key);
    let b = sort_lo(&placed.keys, key.tile_lo());
    st.passes += 1;
    st.bits_a.push(key.sorted_bits());
    st.bits_b.push(key.row_bits() + key.column_bits());
    if what.contains("Glyph") && tile == TileSize::T16 && (what.ends_with("frame 0") || what.ends_with("frame 4"))
    {
        println!(
            "GLYPH {what} box {}x{}: A {} bits {} passes, B {} bits {} passes, keys {}, slot_bits {}",
            damage.height(),
            damage.width(),
            key.sorted_bits(),
            key.sort_passes(),
            key.row_bits() + key.column_bits(),
            (key.row_bits() + key.column_bits()).div_ceil(8),
            placed.keys.len(),
            key.slot_bits()
        );
    }
    // Mutations.
    if placed.keys.len() > 1 {
        st.mut_eligible += 1;
        let mut rev = placed.keys.clone();
        rev.reverse();
        let rev = sort_lo(&rev, key.tile_lo());
        if rev != a {
            st.mut_reverse_diff += 1;
        }
        let row_only = sort_lo(&placed.keys, key.tile_lo() + key.column_bits());
        if row_only != a {
            st.mut_row_only_diff += 1;
        }
    }
    if a == b {
        st.identical += 1;
    } else {
        st.different += 1;
        // Every differing tile.
        let tile_of = |k: u64| k.checked_shr(key.tile_lo()).unwrap_or(0);
        let mut i = 0;
        while i < a.len() {
            let t = tile_of(a[i]);
            let mut j = i;
            while j < a.len() && tile_of(a[j]) == t {
                j += 1;
            }
            if a[i..j] != b[i..j] {
                st.diff_tiles += 1;
                let has_clip = a[i..j].iter().any(|&k| key.unpack(k).slot == SLOT_CLIP);
                if !has_clip {
                    st.diff_tiles_without_clip += 1;
                }
                if st.examples.len() < 3 {
                    let fa: Vec<_> = a[i..j].iter().map(|&k| decode(key, damage, k)).take(8).collect();
                    let fb: Vec<_> = b[i..j].iter().map(|&k| decode(key, damage, k)).take(8).collect();
                    st.examples.push(format!(
                        "{what}: tile (row {}, col {}), {} keys\n    A (ty,tx,k,slot): {fa:?}\n    B (ty,tx,k,slot): {fb:?}",
                        fa[0].0, fa[0].1, j - i
                    ));
                }
            }
            i = j;
        }
        // Pixels B would give.
        let (ta, ca) = composite_of(tables, view, damage, tile, size, key, &a, &placed.records, &placed.counts);
        let (tb, cb) = composite_of(tables, view, damage, tile, size, key, &b, &placed.records, &placed.counts);
        if ta != tb || ca != cb {
            st.b_pixels_differ += 1;
        }
    }
    if key.slot_bits() == 1 {
        st.alt_checked += 1;
        let alt = reorder(&items);
        let alt_placed = packed::place_packed(&alt, tables, &view, damage, tile, key);
        let alt_b = sort_lo(&alt_placed.keys, key.tile_lo());
        let words = record_words(tile.pixels()) as usize;
        let content = |keys: &[u64], recs: &[u32]| -> Vec<((u32, u32, u32, u32), Vec<u32>)> {
            keys.iter()
                .map(|&k| {
                    let f = key.unpack(k);
                    let r = f.record as usize * words;
                    (decode(key, damage, k), recs[r..r + words].to_vec())
                })
                .collect()
        };
        if content(&a, &placed.records) == content(&alt_b, &alt_placed.records) {
            st.alt_same_order += 1;
        }
        let (ta, ca) = composite_of(tables, view, damage, tile, size, key, &a, &placed.records, &placed.counts);
        let (tb, cb) = composite_of(tables, view, damage, tile, size, key, &alt_b, &alt_placed.records, &alt_placed.counts);
        if ta == tb && ca == cb && placed.counts == alt_placed.counts {
            st.alt_same_pixels += 1;
        }
    }
}

/// The whole-damage pass, then the bands at model_packed's capacity
/// (the most items one tile meets, or a quarter of the candidates).
#[allow(clippy::too_many_arguments)]
fn check_frame(
    whole: &mut Stats,
    banded: &mut Stats,
    what: &str,
    pool: &RasterPool,
    bounds: &[RasterBound],
    tables: &FrameTables,
    frame: &Frame,
    tile: TileSize,
) {
    let size = frame.size;
    let damage = Damage::of(&frame.damage, tile, size);
    whole.frames += 1;
    check_pass(whole, what, pool, bounds, tables, &damage, tile, size);

    let items = packed::place_items_from_bounds(tables, bounds, &damage, tile, size);
    let candidates = packed::candidates(&items);
    let wb = Band::of(&damage);
    let (w, h) = (wb.width() as usize, wb.height() as usize);
    let mut per_tile = vec![0u64; w * h];
    for i in &items {
        for ty in i.ty0..i.ty1 {
            for tx in i.tx0..i.tx1 {
                per_tile[(ty - wb.ty0) as usize * w + (tx - wb.tx0) as usize] += 1;
            }
        }
    }
    let largest = per_tile.iter().copied().max().unwrap_or(0);
    let capacity = largest.max(candidates.div_ceil(4)).max(1) as u32;
    if candidates <= u64::from(capacity) {
        return;
    }
    banded.frames += 1;
    for b in packed::candidate_bands(&items, &damage, capacity) {
        let bd = damage.band(b);
        if bd.tiles.is_empty() {
            continue;
        }
        check_pass(banded, &format!("{what}, band {b:?}"), pool, bounds, tables, &bd, tile, size);
    }
}

fn hold(fills: &[PreparedFill]) -> (RasterPool, Vec<RasterBound>) {
    let mut pool = RasterPool::default();
    for (n, f) in fills.iter().enumerate() {
        let (buffers, _) =
            rasterize::rasterize(&rasterize::segments_of(f), rasterize::rule_word(f.rule));
        assert_eq!(pool.add(buffers), n as u32);
    }
    (pool, fill_bounds(fills))
}

fn sequence_frames(sequence: &Sequence) -> (Vec<PreparedFill>, Vec<Frame>) {
    let mut fills = Vec::new();
    let mut ids = BTreeMap::new();
    for (n, (id, fill)) in sequence_fills(sequence).into_iter().enumerate() {
        fills.push(spinext_core::prepare(&fill).expect("a valid fill"));
        ids.insert(id, RasterId(n as u32));
    }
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
    (fills, frames)
}

type Groups = BTreeMap<String, (Stats, Stats)>;

fn group<'a>(g: &'a mut Groups, name: &str, clip: bool) -> &'a mut (Stats, Stats) {
    g.entry(format!("{name} [{}]", if clip { "clip groups" } else { "no clip groups" }))
        .or_default()
}

fn frame_has_clip(tables: &FrameTables) -> bool {
    tables
        .groups
        .iter()
        .skip(1)
        .any(|r| r.clip_header != spinext_core::layout::NO_CLIP && r.first_instance != place::NO_INSTANCE)
}

fn run_sequence(g: &mut Groups, group_name: &str, case_name: &str, sequence: &Sequence) {
    let (fills, frames) = sequence_frames(sequence);
    let (pool, bounds) = hold(&fills);
    for tile in TileSize::ALL {
        for (k, frame) in frames.iter().enumerate() {
            let tables = place::frame_tables(frame, |id| id.0);
            let clip = frame_has_clip(&tables);
            let (w, b) = group(g, group_name, clip);
            let what = format!("{case_name}, T{}, frame {k}", tile.pixels());
            check_frame(w, b, &what, &pool, &bounds, &tables, frame, tile);
        }
    }
}

/// Records each corpus render: `cpu` does the work; each render's frame
/// is checked at every tile size with the fills it uses.
struct Recorder {
    cpu: CpuRenderer,
    fills: BTreeMap<RasterId, PreparedFill>,
    groups: Groups,
    renders: usize,
}

impl Renderer for Recorder {
    fn name(&self) -> &str {
        "recorder"
    }
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let id = self.cpu.rasterize(fill)?;
        self.fills.insert(id, fill.clone());
        Ok(id)
    }
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.fills.remove(&raster);
        self.cpu.release(raster)
    }
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.cpu.raster_value(raster)
    }
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.renders += 1;
        let mut used: Vec<RasterId> = frame.instances.iter().map(|i| i.raster).collect();
        used.extend(frame.groups.iter().filter_map(|g| g.clip.map(|c| c.raster)));
        used.sort();
        used.dedup();
        let index: BTreeMap<RasterId, u32> =
            used.iter().enumerate().map(|(n, &id)| (id, n as u32)).collect();
        let fills: Vec<PreparedFill> = used.iter().map(|id| self.fills[id].clone()).collect();
        let (pool, bounds) = hold(&fills);
        let tables = place::frame_tables(frame, |id| index[&id]);
        let clip = frame_has_clip(&tables);
        for t in TileSize::ALL {
            let (w, b) = group(&mut self.groups, "corpus", clip);
            let what = format!("corpus render {}, T{}", self.renders, t.pixels());
            check_frame(w, b, &what, &pool, &bounds, &tables, frame, t);
        }
        self.cpu.render(frame, tile, target)
    }
}

fn summary(v: &[u32]) -> String {
    if v.is_empty() {
        return "-".into();
    }
    let mut s = v.to_vec();
    s.sort();
    let (lo, med, hi) = (s[0], s[s.len() / 2], s[s.len() - 1]);
    format!(
        "bits {lo}/{med}/{hi} passes {}/{}/{}",
        lo.div_ceil(8),
        med.div_ceil(8),
        hi.div_ceil(8)
    )
}

fn print(name: &str, s: &Stats) {
    println!(
        "{name}: frames {} passes {} identical {} different {} | A {} | B {} | mut(reverse) {}/{} mut(row only) {}/{} | diff tiles {} (without clip key {}), B pixels differ {} | alt order: checked {} same order {} same pixels {}",
        s.frames,
        s.passes,
        s.identical,
        s.different,
        summary(&s.bits_a),
        summary(&s.bits_b),
        s.mut_reverse_diff,
        s.mut_eligible,
        s.mut_row_only_diff,
        s.mut_eligible,
        s.diff_tiles,
        s.diff_tiles_without_clip,
        s.b_pixels_differ,
        s.alt_checked,
        s.alt_same_order,
        s.alt_same_pixels
    );
    for e in &s.examples {
        println!("  {e}");
    }
}

#[test]
fn tile_fields_only_sort() {
    let start = Instant::now();
    let mut g = Groups::new();

    for scene in scenes() {
        let (pool, bounds) = hold(&scene.fills);
        for tile in TileSize::ALL {
            for (d, damage) in damages().into_iter().enumerate() {
                let mut frame = scene.frame.clone();
                frame.damage = damage;
                let tables = place::frame_tables(&frame, |id| id.0);
                let clip = frame_has_clip(&tables);
                let (w, b) = group(&mut g, "per-stage scenes", clip);
                let what = format!("{}, T{}, damage {d}", scene.name, tile.pixels());
                check_frame(w, b, &what, &pool, &bounds, &tables, &frame, tile);
            }
        }
    }
    for case in generated_cases() {
        run_sequence(&mut g, "generated", &case.name, &case.sequence);
    }
    for case in multiapp_cases(None) {
        run_sequence(&mut g, "multiapp plain", &case.name, &case.sequence);
    }
    for case in rounded_multiapp_cases() {
        run_sequence(&mut g, "multiapp rounded", &case.name, &case.sequence);
    }
    let t_synth = start.elapsed();

    let mut rec = Recorder {
        cpu: CpuRenderer::new(),
        fills: BTreeMap::new(),
        groups: Groups::new(),
        renders: 0,
    };
    let _ = spinext_testkit::conformance::check_corpus(spinext_core::prepare, &mut rec);
    println!("corpus renders: {}", rec.renders);
    g.extend(rec.groups);

    for (name, (w, b)) in &g {
        print(&format!("{name} whole"), w);
        if b.frames > 0 {
            print(&format!("{name} banded"), b);
        }
    }
    println!("elapsed: synthetic {t_synth:?}, total {:?}", start.elapsed());
}
