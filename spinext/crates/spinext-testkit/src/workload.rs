// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Workload statistics: what changes from frame to frame of a sequence.
//!
//! [`analyze`] takes a [`Sequence`], a stable [`InstanceKey`] for every
//! instance of every frame (so that an instance can be followed from one
//! frame to the next), and a preparation function that gives each fill's
//! segment count. For every frame it classifies each instance against the
//! previous frame and counts, weighted by instances and by prepared
//! segments:
//!
//! - instances unchanged; moved by whole pixels, and of those moved by a
//!   multiple of each tile size; given a new fill because of a fractional
//!   move; given a new fill because its content changed; with only colour,
//!   opacity or clip changed; added; removed;
//! - fills new this frame against fills in use (what retaining rasters
//!   saves);
//! - the damaged area and the instances whose bounds meet the damage
//!   (what damage-only placement touches);
//! - whether each move happened at a window (every instance of a group
//!   moved by the same amount) or inside one.
//!
//! Group clips (R13) count as part of a group: a fill a clip names is
//! counted with the fills in use and, in the frame where it is first
//! used, with the new fills, as an instance's fill is; and an instance
//! whose chain has a group whose clip was added, removed, moved or given
//! another fill counts as restyled (or moved, or new, if it is also that).
//!
//! [`format_table`] lays the result out for a report. [`keyed_damage`]
//! computes a step's damage from the same keys.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::{self, Write as _};
use std::ops::AddAssign;

use spinext_core::{Error, Fill, GroupClip, Rect, TileSize};

use crate::PrepareFn;
use crate::generate::{Sequence, clip_bounds};
use crate::scene::{
    FillId, InstanceDesc, SceneDesc, bounds_at, clip_fill, fill_bounds, intersect,
    transformed_points,
};

/// A stable name for an instance across the frames of a sequence: the
/// instance with key k in one frame is the same element of the scene as
/// the instance with key k in the next. Keys are unique within a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceKey(pub u64);

impl fmt::Display for InstanceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "key {:#x}", self.0)
    }
}

/// A count of instances and the prepared segments of their fills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Instances.
    pub instances: u64,
    /// Segments of the instances' prepared fills, one fill counted once
    /// per instance.
    pub segments: u64,
}

impl Tally {
    /// A tally from its two counts.
    pub const fn new(instances: u64, segments: u64) -> Self {
        Self {
            instances,
            segments,
        }
    }

    fn add(&mut self, segments: u64) {
        self.instances += 1;
        self.segments += segments;
    }
}

impl AddAssign for Tally {
    fn add_assign(&mut self, other: Self) {
        self.instances += other.instances;
        self.segments += other.segments;
    }
}

/// The statistics of one frame against the frame before it. Frame 0 is
/// compared against an empty frame: every instance is added.
///
/// Every instance of the frame falls in exactly one of `unchanged`,
/// `moved_whole`, `new_fill_fractional`, `new_fill_content`, `restyled`
/// and `added`; `removed` counts instances of the previous frame that are
/// gone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// Every instance of the frame.
    pub instances: Tally,
    /// Same fill, offset, colour, opacity, clip, group, and opacities and
    /// clips of the groups in its chain.
    pub unchanged: Tally,
    /// Same fill at a different whole-pixel offset.
    pub moved_whole: Tally,
    /// Of `moved_whole`, those moved by a multiple of each tile size, in
    /// the order of [`TileSize::ALL`] (4, 8, 16) in both x and y.
    pub moved_tiles: [Tally; 3],
    /// A new fill that is the old fill's path translated by a
    /// non-integer number of pixels (a fractional move, R10).
    pub new_fill_fractional: Tally,
    /// A new fill for any other reason: its content changed.
    pub new_fill_content: Tally,
    /// Same fill and offset; only colour, opacity, clip, group, or the
    /// opacity or clip (R13) of a group in its chain changed.
    pub restyled: Tally,
    /// A key the previous frame lacks.
    pub added: Tally,
    /// Keys of the previous frame this frame lacks, weighted by the
    /// previous frame's fills.
    pub removed: Tally,
    /// Moves (`moved_whole` and `new_fill_fractional`) of instances in a
    /// group whose every instance moved by the same amount: a window moved.
    pub moved_at_window: Tally,
    /// The other moves: content moved inside a window.
    pub moved_inside: Tally,
    /// Distinct fills the frame uses, in instances or group clips
    /// ([`crate::scene::FrameDesc::used_fills`]).
    pub fills_in_use: u64,
    /// Segments of the distinct fills the frame uses.
    pub segments_in_use: u64,
    /// Distinct fills the frame uses that no earlier frame used: those a
    /// renderer that retains rasters from first to last use must
    /// rasterize this frame.
    pub new_fills: u64,
    /// Segments of `new_fills`.
    pub new_fill_segments: u64,
    /// Pixels in the union of the frame's damage, clipped to the surface.
    pub damaged_pixels: u64,
    /// Pixels of the surface.
    pub surface_pixels: u64,
    /// Instances whose bounds ([`crate::scene::instance_bounds`]) meet the
    /// damage.
    pub in_damage: Tally,
}

impl FrameStats {
    /// `damaged_pixels / surface_pixels`, 0 for no surface.
    pub fn damage_fraction(&self) -> f64 {
        if self.surface_pixels == 0 {
            0.0
        } else {
            self.damaged_pixels as f64 / self.surface_pixels as f64
        }
    }

    /// Instances whose fill is new to them this frame: fractional moves,
    /// content changes and additions.
    pub fn changed_fill(&self) -> Tally {
        let mut t = self.new_fill_fractional;
        t += self.new_fill_content;
        t += self.added;
        t
    }

    fn accumulate(&mut self, o: &Self) {
        self.instances += o.instances;
        self.unchanged += o.unchanged;
        self.moved_whole += o.moved_whole;
        for (a, b) in self.moved_tiles.iter_mut().zip(o.moved_tiles) {
            *a += b;
        }
        self.new_fill_fractional += o.new_fill_fractional;
        self.new_fill_content += o.new_fill_content;
        self.restyled += o.restyled;
        self.added += o.added;
        self.removed += o.removed;
        self.moved_at_window += o.moved_at_window;
        self.moved_inside += o.moved_inside;
        self.fills_in_use += o.fills_in_use;
        self.segments_in_use += o.segments_in_use;
        self.new_fills += o.new_fills;
        self.new_fill_segments += o.new_fill_segments;
        self.damaged_pixels += o.damaged_pixels;
        self.surface_pixels += o.surface_pixels;
        self.in_damage += o.in_damage;
    }
}

/// The statistics of a whole sequence.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workload {
    /// One entry per frame, frame 0 first.
    pub frames: Vec<FrameStats>,
    /// Every field summed over the frames after frame 0, which is all
    /// additions and would swamp the steady state.
    pub steps_total: FrameStats,
}

/// Why [`analyze`] failed. Frames are numbered from 0.
#[derive(Clone, Debug, PartialEq)]
pub enum WorkloadError {
    /// The number of key lists differs from the number of frames.
    FrameCount {
        /// Frames in the sequence.
        expected: usize,
        /// Key lists given.
        got: usize,
    },
    /// A frame's key list differs in length from its instance count.
    KeyCount {
        /// The frame.
        frame: usize,
        /// Instances in the frame.
        expected: usize,
        /// Keys given.
        got: usize,
    },
    /// A key appears twice in one frame.
    DuplicateKey {
        /// The frame.
        frame: usize,
        /// The key.
        key: InstanceKey,
    },
    /// An instance or a group clip names a fill the scene lacks.
    MissingFill {
        /// The frame.
        frame: usize,
        /// The fill.
        fill: FillId,
    },
    /// The preparation function failed.
    Prepare {
        /// The fill.
        fill: FillId,
        /// The error.
        error: Error,
    },
}

impl fmt::Display for WorkloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrameCount { expected, got } => {
                write!(f, "{expected} frames but {got} key lists")
            }
            Self::KeyCount {
                frame,
                expected,
                got,
            } => write!(f, "frame {frame}: {expected} instances but {got} keys"),
            Self::DuplicateKey { frame, key } => write!(f, "frame {frame}: {key} twice"),
            Self::MissingFill { frame, fill } => {
                write!(f, "frame {frame}: {fill} named but missing")
            }
            Self::Prepare { fill, error } => write!(f, "preparing {fill}: {error}"),
        }
    }
}

impl std::error::Error for WorkloadError {}

// ------------------------------------------------------------ shared pieces

/// Fill bounds by id, computed once.
#[derive(Default)]
struct BoundsCache(HashMap<FillId, Option<Rect>>);

impl BoundsCache {
    /// [`crate::scene::instance_bounds`], with the fill's bounds cached.
    fn instance(&mut self, fill: &Fill, inst: &InstanceDesc) -> Rect {
        let b = *self.0.entry(inst.fill).or_insert_with(|| fill_bounds(fill));
        bounds_at(b, inst.dx, inst.dy, inst.clip)
    }
}

/// A group of an instance's chain as [`GroupPair`] compares it: its
/// number, its opacity and its clip, whose `raster` names a fill
/// ([`crate::scene::FrameDesc::groups`]).
type ChainLink = (u32, u8, Option<GroupClip>);

/// Each group's chain (R13), outermost first; entry g - 1 for group g.
/// Assumes a valid group structure.
fn group_chains(scene: &SceneDesc) -> Vec<Vec<ChainLink>> {
    let groups = &scene.frame.groups;
    let mut out: Vec<Vec<ChainLink>> = Vec::with_capacity(groups.len());
    for (i, g) in groups.iter().enumerate() {
        let mut chain = if g.parent == 0 {
            Vec::new()
        } else {
            out[g.parent as usize - 1].clone()
        };
        chain.push((i as u32 + 1, g.opacity, g.clip));
        out.push(chain);
    }
    out
}

fn chain_of(chains: &[Vec<ChainLink>], group: u32) -> &[ChainLink] {
    if group == 0 {
        &[]
    } else {
        &chains[group as usize - 1]
    }
}

/// The groups of two frames, for comparing instances' chains. Group
/// numbers are frame-local: a number names the same group in both frames
/// only when the two frames have the same group structure (the same
/// parents, in order).
struct GroupPair {
    before: Vec<Vec<ChainLink>>,
    after: Vec<Vec<ChainLink>>,
    same_structure: bool,
}

impl GroupPair {
    fn new(before: &SceneDesc, after: &SceneDesc) -> Self {
        let parents = |s: &SceneDesc| s.frame.groups.iter().map(|g| g.parent).collect::<Vec<_>>();
        Self {
            before: group_chains(before),
            after: group_chains(after),
            same_structure: parents(before) == parents(after),
        }
    }

    /// True when instance `a` of the before frame and `b` of the after
    /// frame are in the same chain of groups with the same opacities and
    /// clips. When the group structure changed, only two root instances
    /// are.
    fn same_chain(&self, a: &InstanceDesc, b: &InstanceDesc) -> bool {
        let (ca, cb) = (
            chain_of(&self.before, a.group),
            chain_of(&self.after, b.group),
        );
        if self.same_structure {
            ca == cb
        } else {
            ca.is_empty() && cb.is_empty()
        }
    }
}

/// True when two instances, in chains compared by [`GroupPair`], draw the
/// same pixels given the same fill content.
fn same_instance(a: &InstanceDesc, b: &InstanceDesc, groups: &GroupPair) -> bool {
    a.fill == b.fill
        && a.dx == b.dx
        && a.dy == b.dy
        && a.color == b.color
        && a.opacity == b.opacity
        && a.clip == b.clip
        && groups.same_chain(a, b)
}

fn key_map(keys: &[InstanceKey]) -> HashMap<InstanceKey, usize> {
    keys.iter().enumerate().map(|(k, &key)| (key, k)).collect()
}

/// Rectangles sharing one clip are replaced by their bounding box when
/// there are more than this many of them.
const MAX_RECTS_PER_CLIP: usize = 8;

/// The damage of the change from `before` to `after`, with instances
/// matched by key: the bounds ([`crate::scene::instance_bounds`]) before
/// and after of every instance that was added, removed, or changed in
/// fill, offset, colour, opacity, clip, group or the opacity or clip
/// (R13) of a group in its chain, clipped to the surface. Group numbers
/// are frame-local, so when the group structure (the groups' parents)
/// differs between the frames, every instance in a group counts as
/// changed. This is the rule of [`crate::generate`] applied to keyed
/// instances. To keep the list short, the rectangles of instances that
/// share a clip are replaced by their bounding box (which lies within the
/// clip) when there are more than eight.
///
/// When the group structure is the same, a group whose clip was added,
/// removed, moved or given another fill also damages its clip's bounds
/// ([`clip_bounds`]) before and after, clipped to the surface, as up to
/// two rectangles (one for each frame where it has a clip), because a
/// scene layer that does not track a clip's per-instance effects must
/// repaint the area the clip covered and covers. Its instances are
/// damaged as above, which covers what a clip added or removed changes
/// outside those bounds. Empty when nothing changed.
///
/// The rule covers no change of z-order: instances present in both
/// frames must keep their relative order, which is checked.
///
/// # Panics
///
/// If a key list's length differs from its frame's instance count, an
/// instance names a missing fill, two instances present in both frames
/// swap order, or a group clip that changed names a missing fill.
pub fn keyed_damage(
    before: &SceneDesc,
    before_keys: &[InstanceKey],
    after: &SceneDesc,
    after_keys: &[InstanceKey],
) -> Vec<Rect> {
    assert_eq!(before.frame.instances.len(), before_keys.len());
    assert_eq!(after.frame.instances.len(), after_keys.len());
    let surface = Rect::of_surface(after.frame.size);
    let groups = GroupPair::new(before, after);
    let mut bounds = BoundsCache::default();
    let mut by_clip: BTreeMap<(i32, i32, i32, i32), Vec<Rect>> = BTreeMap::new();
    let mut add = |inst: &InstanceDesc, scene: &SceneDesc, bounds: &mut BoundsCache| {
        let r = intersect(bounds.instance(&scene.fills[&inst.fill], inst), surface);
        if !r.is_empty() {
            let c = inst.clip;
            by_clip.entry((c.x0, c.y0, c.x1, c.y1)).or_default().push(r);
        }
    };
    let after_map = key_map(after_keys);
    let before_map = key_map(before_keys);
    let mut last: Option<usize> = None;
    for key in before_keys {
        if let Some(&j) = after_map.get(key) {
            assert!(
                last.is_none_or(|l| l < j),
                "keyed_damage: {key} changed z-order relative to the instance before it"
            );
            last = Some(j);
        }
    }
    for (k, inst) in before.frame.instances.iter().enumerate() {
        let changed = match after_map.get(&before_keys[k]) {
            None => true,
            Some(&j) => !same_instance(inst, &after.frame.instances[j], &groups),
        };
        if changed {
            add(inst, before, &mut bounds);
            if let Some(&j) = after_map.get(&before_keys[k]) {
                add(&after.frame.instances[j], after, &mut bounds);
            }
        }
    }
    for (j, inst) in after.frame.instances.iter().enumerate() {
        if !before_map.contains_key(&after_keys[j]) {
            add(inst, after, &mut bounds);
        }
    }
    let mut out: Vec<Rect> = Vec::new();
    if groups.same_structure {
        for g in 1..=after.frame.groups.len() as u32 {
            let i = g as usize - 1;
            if before.frame.groups[i].clip == after.frame.groups[i].clip {
                continue;
            }
            for scene in [before, after] {
                if let Some(b) = clip_bounds(scene, g) {
                    let r = intersect(b, surface);
                    if !r.is_empty() {
                        out.push(r);
                    }
                }
            }
        }
    }
    for (_, rects) in by_clip {
        if rects.len() > MAX_RECTS_PER_CLIP {
            let mut b = rects[0];
            for r in &rects[1..] {
                b = Rect::new(
                    b.x0.min(r.x0),
                    b.y0.min(r.y0),
                    b.x1.max(r.x1),
                    b.y1.max(r.y1),
                );
            }
            out.push(b);
        } else {
            out.extend(rects);
        }
    }
    let mut seen = BTreeSet::new();
    out.retain(|r| seen.insert((r.x0, r.y0, r.x1, r.y1)));
    out
}

/// The number of pixels in the union of `rects` clipped to `surface`.
pub fn union_area(rects: &[Rect], surface: Rect) -> u64 {
    let rects: Vec<Rect> = rects
        .iter()
        .map(|&r| intersect(r, surface))
        .filter(|r| !r.is_empty())
        .collect();
    let mut xs: Vec<i32> = rects.iter().flat_map(|r| [r.x0, r.x1]).collect();
    xs.sort_unstable();
    xs.dedup();
    let mut area = 0u64;
    for w in xs.windows(2) {
        let (x0, x1) = (w[0], w[1]);
        let mut spans: Vec<(i32, i32)> = rects
            .iter()
            .filter(|r| r.x0 <= x0 && x1 <= r.x1)
            .map(|r| (r.y0, r.y1))
            .collect();
        spans.sort_unstable();
        let mut covered = 0u64;
        let mut cur: Option<(i32, i32)> = None;
        for (y0, y1) in spans {
            match cur {
                Some((a, b)) if y0 <= b => cur = Some((a, b.max(y1))),
                Some((a, b)) => {
                    covered += (b - a) as u64;
                    cur = Some((y0, y1));
                }
                None => cur = Some((y0, y1)),
            }
        }
        if let Some((a, b)) = cur {
            covered += (b - a) as u64;
        }
        area += covered * (x1 - x0) as u64;
    }
    area
}

/// If `b` is `a` translated, the translation in pixels (after each fill's
/// transform). Requires the same rule, transform and command kinds.
fn translation(a: &Fill, b: &Fill) -> Option<(f64, f64)> {
    if a.rule != b.rule
        || a.transform != b.transform
        || a.path.commands.len() != b.path.commands.len()
        || a.path
            .commands
            .iter()
            .zip(&b.path.commands)
            .any(|(x, y)| std::mem::discriminant(x) != std::mem::discriminant(y))
    {
        return None;
    }
    let (pa, pb) = (transformed_points(a), transformed_points(b));
    let (&a0, &b0) = (pa.first()?, pb.first()?);
    let d = (b0.0 - a0.0, b0.1 - a0.1);
    pa.iter()
        .zip(&pb)
        .all(|(p, q)| same_pixels(q.0 - p.0, d.0) && same_pixels(q.1 - p.1, d.1))
        .then_some(d)
}

/// Two pixel distances closer than this are the same. Distances come
/// from fill coordinates transformed in f64, whose rounding is far
/// smaller; distinct moves the generators make differ by at least 1/3200
/// pixel, far more.
const PIXEL_TOLERANCE: f64 = 1e-6;

fn same_pixels(u: f64, v: f64) -> bool {
    (u - v).abs() <= PIXEL_TOLERANCE
}

fn is_integer(v: f64) -> bool {
    same_pixels(v, v.round())
}

// ------------------------------------------------------------------ analyze

/// What the instances of a group, in its chain, did this frame.
#[derive(Clone, Copy)]
enum GroupMove {
    /// No instance of the group seen yet.
    Unseen,
    /// Some instance did not move, or two moved by different amounts.
    Mixed,
    /// Every instance seen so far moved by this many pixels.
    AllMoved((f64, f64)),
}

/// How one instance changed.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    Unchanged,
    /// A move by the total translation in pixels; `fractional` when it
    /// needed a new fill.
    Moved {
        delta: (f64, f64),
        fractional: bool,
    },
    Content,
    Restyled,
    Added,
}

/// Classifies every frame of `sequence`; see [`FrameStats`]. `keys[f][k]`
/// is the key of instance k of frame f. Each fill is prepared once with
/// `prepare`, for its segment count.
pub fn analyze(
    sequence: &Sequence,
    keys: &[Vec<InstanceKey>],
    prepare: PrepareFn,
) -> Result<Workload, WorkloadError> {
    let scenes: Vec<&SceneDesc> = sequence.scenes().collect();
    if keys.len() != scenes.len() {
        return Err(WorkloadError::FrameCount {
            expected: scenes.len(),
            got: keys.len(),
        });
    }
    for (f, (scene, keys)) in scenes.iter().zip(keys).enumerate() {
        if scene.frame.instances.len() != keys.len() {
            return Err(WorkloadError::KeyCount {
                frame: f,
                expected: scene.frame.instances.len(),
                got: keys.len(),
            });
        }
        let mut seen = BTreeSet::new();
        for &key in keys {
            if !seen.insert(key) {
                return Err(WorkloadError::DuplicateKey { frame: f, key });
            }
        }
        let named = scene.frame.instances.iter().map(|inst| inst.fill);
        for fill in named.chain(scene.frame.groups.iter().filter_map(clip_fill)) {
            if !scene.fills.contains_key(&fill) {
                return Err(WorkloadError::MissingFill { frame: f, fill });
            }
        }
    }

    let mut segments: HashMap<FillId, u64> = HashMap::new();
    let mut seg = |id: FillId, fill: &Fill| -> Result<u64, WorkloadError> {
        if let Some(&n) = segments.get(&id) {
            return Ok(n);
        }
        let n = prepare(fill)
            .map_err(|error| WorkloadError::Prepare { fill: id, error })?
            .segments
            .len() as u64;
        segments.insert(id, n);
        Ok(n)
    };
    let mut bounds = BoundsCache::default();
    let mut ever_used: BTreeSet<FillId> = BTreeSet::new();
    let mut out = Workload::default();

    for (f, scene) in scenes.iter().enumerate() {
        let mut st = FrameStats::default();
        let frame = &scene.frame;
        let prev = f.checked_sub(1).map(|p| {
            (
                scenes[p],
                GroupPair::new(scenes[p], scene),
                key_map(&keys[p]),
                keys[p].as_slice(),
            )
        });

        // Classify each instance.
        let mut changes = Vec::with_capacity(frame.instances.len());
        let mut inst_segments = Vec::with_capacity(frame.instances.len());
        for (k, inst) in frame.instances.iter().enumerate() {
            let fill = &scene.fills[&inst.fill];
            let n = seg(inst.fill, fill)?;
            inst_segments.push(n);
            let found = prev
                .as_ref()
                .and_then(|(ps, pg, pm, _)| pm.get(&keys[f][k]).map(|&j| (ps, pg, j)));
            let change = match found {
                None => Change::Added,
                Some((ps, pg, j)) => {
                    let old = &ps.frame.instances[j];
                    let old_fill = &ps.fills[&old.fill];
                    let dd = (f64::from(inst.dx - old.dx), f64::from(inst.dy - old.dy));
                    if old.fill == inst.fill {
                        if (old.dx, old.dy) != (inst.dx, inst.dy) {
                            Change::Moved {
                                delta: dd,
                                fractional: false,
                            }
                        } else if same_instance(old, inst, pg) {
                            Change::Unchanged
                        } else {
                            Change::Restyled
                        }
                    } else {
                        match translation(old_fill, fill) {
                            Some(t) if !(is_integer(t.0) && is_integer(t.1)) => Change::Moved {
                                delta: (dd.0 + t.0, dd.1 + t.1),
                                fractional: true,
                            },
                            _ => Change::Content,
                        }
                    }
                }
            };
            changes.push(change);
        }

        // Groups every one of whose instances moved by the same amount.
        let mut group_moves = vec![GroupMove::Unseen; frame.groups.len()];
        for (k, inst) in frame.instances.iter().enumerate() {
            let d = match changes[k] {
                Change::Moved { delta, .. } => Some(delta),
                _ => None,
            };
            for g in frame.chain(inst.group) {
                let slot = &mut group_moves[g as usize - 1];
                *slot = match (*slot, d) {
                    (GroupMove::Unseen, Some(d)) => GroupMove::AllMoved(d),
                    (GroupMove::AllMoved(e), Some(d))
                        if same_pixels(d.0, e.0) && same_pixels(d.1, e.1) =>
                    {
                        GroupMove::AllMoved(e)
                    }
                    _ => GroupMove::Mixed,
                };
            }
        }
        let window_moved = |g: u32| matches!(group_moves[g as usize - 1], GroupMove::AllMoved(_));

        for (k, inst) in frame.instances.iter().enumerate() {
            let n = inst_segments[k];
            st.instances.add(n);
            match changes[k] {
                Change::Unchanged => st.unchanged.add(n),
                Change::Restyled => st.restyled.add(n),
                Change::Content => st.new_fill_content.add(n),
                Change::Added => st.added.add(n),
                Change::Moved { delta, fractional } => {
                    if fractional {
                        st.new_fill_fractional.add(n);
                    } else {
                        st.moved_whole.add(n);
                        for (t, tally) in TileSize::ALL.iter().zip(&mut st.moved_tiles) {
                            let p = f64::from(t.pixels());
                            if (delta.0 / p).fract() == 0.0 && (delta.1 / p).fract() == 0.0 {
                                tally.add(n);
                            }
                        }
                    }
                    if frame.chain(inst.group).into_iter().any(window_moved) {
                        st.moved_at_window.add(n);
                    } else {
                        st.moved_inside.add(n);
                    }
                }
            }
        }

        if let Some((ps, _, _, pkeys)) = &prev {
            let now: BTreeSet<InstanceKey> = keys[f].iter().copied().collect();
            for (j, old) in ps.frame.instances.iter().enumerate() {
                if !now.contains(&pkeys[j]) {
                    st.removed.add(seg(old.fill, &ps.fills[&old.fill])?);
                }
            }
        }

        // Fills.
        for id in frame.used_fills() {
            let n = seg(id, &scene.fills[&id])?;
            st.fills_in_use += 1;
            st.segments_in_use += n;
            if ever_used.insert(id) {
                st.new_fills += 1;
                st.new_fill_segments += n;
            }
        }

        // Damage.
        let surface = Rect::of_surface(frame.size);
        let damage: &[Rect] = if f == 0 {
            std::slice::from_ref(&surface)
        } else {
            &frame.damage
        };
        st.surface_pixels = surface.area();
        st.damaged_pixels = union_area(damage, surface);
        for (k, inst) in frame.instances.iter().enumerate() {
            let b = bounds.instance(&scene.fills[&inst.fill], inst);
            if damage.iter().any(|d| !intersect(*d, b).is_empty()) {
                st.in_damage.add(inst_segments[k]);
            }
        }

        if f > 0 {
            out.steps_total.accumulate(&st);
        }
        out.frames.push(st);
    }
    Ok(out)
}

// ------------------------------------------------------------------- report

fn pct(part: u64, whole: u64) -> String {
    if whole == 0 {
        "-".into()
    } else {
        format!("{:.1}%", 100.0 * part as f64 / whole as f64)
    }
}

/// Two text tables, one weighted by instances and one by segments, with
/// one row per frame and a final row for the steps' total (frames after
/// frame 0). Columns: unchanged; moved by whole pixels, then of those by
/// multiples of 4, 8 and 16; new fill from a fractional move; new fill
/// from a content change; restyled; added; removed; moves at a window and
/// inside one; damaged share of the surface; and instances meeting the
/// damage. A third table gives fills and segments new against in use.
pub fn format_table(w: &Workload) -> String {
    let mut s = String::new();
    let rows = w
        .frames
        .iter()
        .enumerate()
        .map(|(f, st)| (f.to_string(), st))
        .chain(std::iter::once(("steps".to_string(), &w.steps_total)));
    let rows: Vec<(String, &FrameStats)> = rows.collect();
    for (title, pick) in [
        ("instances", (|t: Tally| t.instances) as fn(Tally) -> u64),
        ("segments", |t: Tally| t.segments),
    ] {
        let _ = writeln!(s, "weighted by {title}:");
        let _ = writeln!(
            s,
            "{:>6} {:>9} {:>9} {:>8} {:>8} {:>8} {:>8} {:>9} {:>9} {:>8} {:>8} {:>8} {:>8} {:>8} {:>7} {:>9}",
            "frame",
            "total",
            "unchanged",
            "whole",
            "x4",
            "x8",
            "x16",
            "fraction",
            "content",
            "style",
            "added",
            "removed",
            "@window",
            "inside",
            "damage",
            "in-dmg"
        );
        for (name, st) in &rows {
            let _ = writeln!(
                s,
                "{:>6} {:>9} {:>9} {:>8} {:>8} {:>8} {:>8} {:>9} {:>9} {:>8} {:>8} {:>8} {:>8} {:>8} {:>7} {:>9}",
                name,
                pick(st.instances),
                pick(st.unchanged),
                pick(st.moved_whole),
                pick(st.moved_tiles[0]),
                pick(st.moved_tiles[1]),
                pick(st.moved_tiles[2]),
                pick(st.new_fill_fractional),
                pick(st.new_fill_content),
                pick(st.restyled),
                pick(st.added),
                pick(st.removed),
                pick(st.moved_at_window),
                pick(st.moved_inside),
                pct(st.damaged_pixels, st.surface_pixels),
                pick(st.in_damage),
            );
        }
        s.push('\n');
    }
    let _ = writeln!(s, "fills (new / in use):");
    let _ = writeln!(
        s,
        "{:>6} {:>8} {:>8} {:>7} {:>10} {:>10} {:>7}",
        "frame", "new", "in use", "share", "new segs", "segs", "share"
    );
    for (name, st) in &rows {
        let _ = writeln!(
            s,
            "{:>6} {:>8} {:>8} {:>7} {:>10} {:>10} {:>7}",
            name,
            st.new_fills,
            st.fills_in_use,
            pct(st.new_fills, st.fills_in_use),
            st.new_fill_segments,
            st.segments_in_use,
            pct(st.new_fill_segments, st.segments_in_use),
        );
    }
    s
}
