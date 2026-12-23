// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The composite stage (design/006, "Stage 1" and "Clips, groups and the
//! tile stack"): each damaged tile walks its sorted keys in order and runs
//! R40 per pixel on a stack of at most [`MAX_LEVELS`] levels.
//!
//! The tile's open groups are the same for every pixel; each pixel keeps
//! its own levels and, per open group, its factor f_g, which says whether
//! it pushed (f_g below 255) or passed the group through. A clip key
//! remembers its record for its group's depth; opening a clipped group
//! takes c_g from that record if it is the group's, and 0 otherwise.

use spinext_core::layout::{
    COUNT_ERROR, COUNT_TOTAL, Entry, GroupRow, InstanceRow, MAX_LEVELS, NO_CLIP, RULE_EVEN_ODD,
    RULE_NON_ZERO, SLOT_CLIP, TILE, TileRange, WHO, record_words,
};
use spinext_core::{SurfaceSize, TileSize};

use super::place::{Damage, unpack_key};
use super::pool::PoolView;

/// R4: the integer nearest v / 255, for v ≤ 65025.
pub fn div255(v: u32) -> u32 {
    (v + 128 + ((v + 128) >> 8)) >> 8
}

/// R32, R33: the coverage of accumulated value `v` under fill rule
/// `rule` ([`RULE_NON_ZERO`] or [`RULE_EVEN_ODD`]).
pub fn coverage(v: i64, rule: u32) -> u8 {
    let v = if rule == RULE_EVEN_ODD {
        let m = v.unsigned_abs() % 4096;
        if m > 2048 { 4096 - m } else { m }
    } else {
        debug_assert_eq!(rule, RULE_NON_ZERO);
        v.unsigned_abs().min(2048)
    };
    ((255 * v + 1024) / 2048) as u8
}

/// [`coverage`] of V = 64·`p` − `a` under `rule`, computed with every
/// quantity a 32-bit integer: equal to `coverage(64 * p - a, rule)` for
/// every `p` and `a`, so that composite needs no 64-bit value (`p` is a
/// row's carry or an entry's `prefix`, `a` the entry's `area` or 0).
///
/// With a = 64·⌊a / 64⌋ + ρ, 0 ≤ ρ < 64, V = 64·q − ρ where
/// q = p − ⌊a / 64⌋. Under `RULE_EVEN_ODD` only V mod 4096 matters, since
/// folding |V| mod 4096 and V mod 4096 give the same value, and V mod 4096
/// is (64·(q mod 64) − ρ) mod 4096. Under `RULE_NON_ZERO` |V| ≥ 2048
/// whenever q ≥ 33 or q ≤ −32, so q may be clamped to [−32, 33] first.
/// Since |⌊a / 64⌋| ≤ 2^25, q formed in wrapping i32 arithmetic is
/// either exact or, for |p| near 2^31, at least 2^31 − 2^25 from 0 on the
/// wrong side, which the clamp saturates as it should.
pub fn coverage_32(p: i32, a: i32, rule: u32) -> u8 {
    // ⌊a / 64⌋ (an arithmetic shift) and ρ = a mod 64 in [0, 64).
    let fa = a >> 6;
    let rho = a & 63;
    let q = p.wrapping_sub(fa);
    let v = if rule == RULE_EVEN_ODD {
        // 64·(q mod 64) − ρ lies in [−63, 4032]; reduce mod 4096, fold.
        let m = ((q & 63) * 64 - rho) & 4095;
        if m > 2048 { 4096 - m } else { m }
    } else {
        debug_assert_eq!(rule, RULE_NON_ZERO);
        (64 * q.clamp(-32, 33) - rho).abs().min(2048)
    };
    ((255 * v + 1024) / 2048) as u8
}

/// The element type of a stack level, with the operations R38 to R40
/// apply to it. Today [`Rgba8`], as SPEC requires; OQ-28 would change
/// this type and these operations, not the pipeline.
pub trait Level: Copy {
    /// (0, 0, 0, 0), what opening a group pushes.
    const TRANSPARENT: Self;
    /// A colour given as an `RGBA8` word.
    fn from_rgba8(word: u32) -> Self;
    /// R38: the source colour of an instance with coverage `cov`,
    /// opacity `opacity` and colour `color` (`RGBA8`).
    fn source(cov: u8, opacity: u8, color: u32) -> Self;
    /// R39: `self` composited onto `dst`.
    fn over(self, dst: Self) -> Self;
    /// R40 step 4: `self` scaled by the factor `f`.
    fn scale(self, f: u8) -> Self;
    /// The level stored as an `RGBA8` word.
    fn to_rgba8(self) -> u32;
}

/// Four premultiplied bytes r, g, b, a.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba8(pub [u8; 4]);

impl Level for Rgba8 {
    const TRANSPARENT: Self = Self([0; 4]);

    fn from_rgba8(word: u32) -> Self {
        Self(word.to_le_bytes())
    }

    fn source(cov: u8, opacity: u8, color: u32) -> Self {
        let s = div255(u32::from(cov) * u32::from(opacity));
        Self(color.to_le_bytes().map(|c| div255(u32::from(c) * s) as u8))
    }

    fn over(self, dst: Self) -> Self {
        let inv = 255 - u32::from(self.0[3]);
        Self(core::array::from_fn(|c| {
            (u32::from(self.0[c]) + div255(u32::from(dst.0[c]) * inv)) as u8
        }))
    }

    fn scale(self, f: u8) -> Self {
        Self(self.0.map(|c| div255(u32::from(c) * u32::from(f)) as u8))
    }

    fn to_rgba8(self) -> u32 {
        u32::from_le_bytes(self.0)
    }
}

/// Everything composite reads besides the target and the counts.
#[derive(Clone, Copy, Debug)]
pub struct CompositeInputs<'a> {
    /// The tile size.
    pub tile: TileSize,
    /// The surface, which is the target buffer's size.
    pub size: SurfaceSize,
    /// The background colour, `RGBA8`.
    pub background: u32,
    /// The sorted keys.
    pub sorted_keys: &'a [u64],
    /// The tile ranges of D_T's box.
    pub tile_ranges: &'a [TileRange],
    /// The records.
    pub records: &'a [u32],
    /// The raster pool.
    pub pool: PoolView<'a>,
    /// The instance table.
    pub instances: &'a [InstanceRow],
    /// The group table.
    pub groups: &'a [GroupRow],
    /// The damaged tiles and D_T's box.
    pub damage: &'a Damage,
}

/// Fills `out` (T × T, row-major) with the coverage, under `rule`, of the
/// tile whose record starts at word `rec`, for raster columns
/// `c0..c0 + T`: V = 64·(carry + the covers of the row's entries in the
/// tile at or left of the pixel) − its area, read from each entry's
/// `prefix` (R31).
pub(crate) fn record_coverage(
    records: &[u32],
    rec: usize,
    entries: &[Entry],
    rule: u32,
    c0: i64,
    t: usize,
    out: &mut [u8],
) {
    for r in 0..t {
        let row = &records[rec + 1 + 3 * r..rec + 4 + 3 * r];
        let (first, n, carry) = (row[0] as usize, row[1] as usize, row[2] as i32);
        let mut e = first;
        let end = first + n;
        let mut left = i64::from(carry);
        for c in 0..t {
            let i = c0 + c as i64;
            while e < end && i64::from(entries[e].i) < i {
                left = entries[e].prefix.into();
                e += 1;
            }
            let v = if e < end && i64::from(entries[e].i) == i {
                64 * i64::from(entries[e].prefix) - i64::from(entries[e].area)
            } else {
                64 * left
            };
            out[r * t + c] = coverage(v, rule);
        }
    }
}

/// One tile's per-pixel state: each pixel's stack, and its factor for
/// each open group.
struct TileState<L> {
    /// `MAX_LEVELS` levels per pixel.
    levels: Vec<L>,
    /// Each pixel's number of levels.
    len: Vec<usize>,
    /// `MAX_LEVELS` factors per pixel, by open group's position.
    factors: Vec<u8>,
    /// The open groups, outermost first.
    open: Vec<u32>,
    /// Per depth, the group and record word of the last clip key seen.
    clips: Vec<Option<(u32, usize)>>,
    /// Scratch coverage, T × T.
    cov: Vec<u8>,
}

/// Why composite stopped early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StackOverflow;

impl<L: Level> TileState<L> {
    fn new(t: usize) -> Self {
        let np = t * t;
        let m = MAX_LEVELS as usize;
        Self {
            levels: vec![L::TRANSPARENT; np * m],
            len: vec![0; np],
            factors: vec![0; np * m],
            open: Vec::with_capacity(m),
            clips: vec![None; m],
            cov: vec![0; np],
        }
    }

    fn reset(&mut self, background: L) {
        let m = MAX_LEVELS as usize;
        for p in 0..self.len.len() {
            self.levels[p * m] = background;
            self.len[p] = 1;
        }
        self.open.clear();
        self.clips.fill(None);
    }

    /// R40 step 4 for the innermost open group, at every pixel.
    fn close(&mut self) {
        let m = MAX_LEVELS as usize;
        let d = self.open.len() - 1;
        for p in 0..self.len.len() {
            let f = self.factors[p * m + d];
            if f == 255 {
                continue;
            }
            self.len[p] -= 1;
            let t = self.levels[p * m + self.len[p]];
            let top = &mut self.levels[p * m + self.len[p] - 1];
            *top = t.scale(f).over(*top);
        }
        self.open.pop();
    }

    /// R40 step 2b: opens group `g` at every pixel, with f_g from
    /// `self.cov` (c_g per pixel) and opacity `o`.
    fn open(&mut self, g: u32, o: u8) -> Result<(), StackOverflow> {
        let m = MAX_LEVELS as usize;
        let d = self.open.len();
        if d >= m {
            return Err(StackOverflow);
        }
        for p in 0..self.len.len() {
            let f = div255(u32::from(self.cov[p]) * u32::from(o)) as u8;
            self.factors[p * m + d] = f;
            if f == 255 {
                continue;
            }
            if self.len[p] >= m {
                return Err(StackOverflow);
            }
            self.levels[p * m + self.len[p]] = L::TRANSPARENT;
            self.len[p] += 1;
        }
        self.open.push(g);
        Ok(())
    }
}

/// The composite stage at level type `L`: writes the pixels of every
/// damaged tile into `target` (W × H `RGBA8` words, row-major) and
/// nothing else. Writes nothing when the count buffer's total exceeds
/// the keys (an overflowed pass). A push beyond [`MAX_LEVELS`] sets the
/// count buffer's error word and stops.
pub fn composite<L: Level>(inp: &CompositeInputs<'_>, target: &mut [u32], counts: &mut [u32]) {
    composite_with::<L>(inp, target, counts, |key| {
        let f = unpack_key(key);
        (f.slot, f.record)
    });
}

/// [`composite`] with each key's slot and record index read by
/// `slot_record`.
pub(crate) fn composite_with<L: Level>(
    inp: &CompositeInputs<'_>,
    target: &mut [u32],
    counts: &mut [u32],
    slot_record: impl Fn(u64) -> (u32, u32),
) {
    composite_sources::<L>(inp, target, counts, slot_record, |ins, _, _, cov| {
        L::source(cov, ins.opacity as u8, ins.color)
    });
}

/// [`composite_with`] with R38's source colour of an instance at a surface
/// pixel (x, y) with coverage above 0 given by `source`.
pub(crate) fn composite_sources<L: Level>(
    inp: &CompositeInputs<'_>,
    target: &mut [u32],
    counts: &mut [u32],
    slot_record: impl Fn(u64) -> (u32, u32),
    source: impl Fn(&InstanceRow, i32, i32, u8) -> L,
) {
    if counts[COUNT_TOTAL as usize] as usize > inp.sorted_keys.len() {
        return;
    }
    let t = inp.tile.pixels() as usize;
    let mut state = TileState::<L>::new(t);
    for &word in &inp.damage.tiles {
        let tx = TILE.field("tx").get(word.into()) as u32;
        let ty = TILE.field("ty").get(word.into()) as u32;
        let range = inp.tile_ranges[inp.damage.index(tx, ty)];
        if composite_tile(inp, &mut state, tx, ty, range, &slot_record, &source).is_err() {
            counts[COUNT_ERROR as usize] = 1;
            return;
        }
        let m = MAX_LEVELS as usize;
        let w = inp.size.width as usize;
        for r in 0..t {
            let y = ty as usize * t + r;
            if y >= inp.size.height as usize {
                break;
            }
            for c in 0..t {
                let x = tx as usize * t + c;
                if x >= w {
                    break;
                }
                let p = r * t + c;
                debug_assert_eq!(state.len[p], 1);
                target[y * w + x] = state.levels[p * m].to_rgba8();
            }
        }
    }
}

/// R40 for every pixel of tile (`tx`, `ty`), over its keys
/// `range`; leaves each pixel's single remaining level in `state`.
fn composite_tile<L: Level>(
    inp: &CompositeInputs<'_>,
    state: &mut TileState<L>,
    tx: u32,
    ty: u32,
    range: TileRange,
    slot_record: &impl Fn(u64) -> (u32, u32),
    source: &impl Fn(&InstanceRow, i32, i32, u8) -> L,
) -> Result<(), StackOverflow> {
    let t = inp.tile.pixels() as usize;
    let words = record_words(t as u32) as usize;
    let (x0, y0) = (i64::from(tx) * t as i64, i64::from(ty) * t as i64);
    state.reset(L::from_rgba8(inp.background));
    let mut chain: Vec<u32> = Vec::with_capacity(MAX_LEVELS as usize);
    for &key in &inp.sorted_keys[range.start as usize..range.end as usize] {
        let (slot, record) = slot_record(key);
        let rec = record as usize * words;
        let who = inp.records[rec];
        let index = WHO.field("index").get(who.into()) as u32;
        if slot == SLOT_CLIP {
            let depth = inp.groups[index as usize].depth as usize;
            if depth >= state.clips.len() {
                return Err(StackOverflow);
            }
            state.clips[depth] = Some((index, rec));
            continue;
        }
        let ins = &inp.instances[index as usize];
        // C_k, outermost first.
        chain.clear();
        let mut g = ins.group;
        while g != 0 {
            if chain.len() >= MAX_LEVELS as usize {
                return Err(StackOverflow);
            }
            chain.push(g);
            g = inp.groups[g as usize].parent;
        }
        chain.reverse();
        // Step 2a.
        while !(state.open.len() <= chain.len() && state.open[..] == chain[..state.open.len()]) {
            state.close();
        }
        // Step 2b.
        while state.open.len() < chain.len() {
            let g = chain[state.open.len()];
            let row = &inp.groups[g as usize];
            let clip = state.clips.get(row.depth as usize).copied().flatten();
            if row.clip_header == NO_CLIP {
                state.cov.fill(255);
            } else if let Some((cg, crec)) = clip
                && cg == g
            {
                let h = &inp.pool.headers[row.clip_header as usize];
                record_coverage(
                    inp.records,
                    crec,
                    inp.pool.entries,
                    h.rule,
                    x0 - i64::from(row.clip_dx),
                    t,
                    &mut state.cov,
                );
            } else {
                // No clip key here: the clip covers nothing in the tile.
                state.cov.fill(0);
            }
            state.open(g, row.opacity as u8)?;
        }
        // Step 2c, R37 to R39.
        let h = &inp.pool.headers[ins.header as usize];
        record_coverage(
            inp.records,
            rec,
            inp.pool.entries,
            h.rule,
            x0 - i64::from(ins.dx),
            t,
            &mut state.cov,
        );
        let m = MAX_LEVELS as usize;
        for r in 0..t {
            let y = y0 + r as i64;
            if y < ins.clip_y0.into() || y >= ins.clip_y1.into() {
                continue;
            }
            for c in 0..t {
                let x = x0 + c as i64;
                let p = r * t + c;
                let cov = state.cov[p];
                if cov == 0 || x < ins.clip_x0.into() || x >= ins.clip_x1.into() {
                    continue;
                }
                let src = source(ins, x as i32, y as i32, cov);
                let top = &mut state.levels[p * m + state.len[p] - 1];
                *top = src.over(*top);
            }
        }
    }
    // Step 3.
    while !state.open.is_empty() {
        state.close();
    }
    Ok(())
}
