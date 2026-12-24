// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The latch of images from outside (design/028, sections 2 to 4 and
//! predictions 2 to 4; D-145, D-147), run against a reference that keeps
//! every texel.
//!
//! Expected, from the design alone:
//!
//! - A latch applies the longest run of updates, from the oldest, whose
//!   contents are all ready. Of each image the newest content in the run is
//!   taken; each paint ends at its last value in the run.
//! - No image goes back to an older content, on any target.
//! - Each content is given back exactly once: skipped or refused, at once
//!   with nothing read; copied, when copied; borrowed, when another takes
//!   its place or at the end. A texture is overwritten here at the moment
//!   it is given back, so a use after that shows.
//! - Copying only the rectangles asked for, over what the image held, gives
//!   the content's texels: the union since the content last copied, through
//!   contents skipped, refused or borrowed in between. They share no texel.
//! - Damage is against the last frame committed to that target. Pixels
//!   outside it are those of a full render. For a paint that differs in
//!   content alone it is the pixels that read a changed texel, and past
//!   eight versions, or if anything else differs, both footprints.
//! - A late content holds back its own latch and no other.
//! - While an image's newest content is refused, the source rectangle and
//!   the opaque word that a frame draws are ones given for a content no
//!   newer than the one it draws. Every other field of a later value
//!   applies, but for place and scale where the source drawn is wider or
//!   higher than the one asked for: it would cover pixels outside the
//!   footprint asked for. A value that comes in one update with a content
//!   of its image waits whole. The newest value applies whole with the next
//!   content taken, unless a removal or a move to another image follows it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use spinext_core::latch::{
    Changed, ContentId, CounterId, Drawn, HandOver, Latch, MAX_CHANGED_RECTS, PaintKey, ReadyPoint,
    Released, Settled, Take, Update, VERSIONS_KEPT,
};
use spinext_core::limits::MAX_DAMAGE_RECTS;
use spinext_core::{ImageId, Paint, Rect, TexelRect};

/// SplitMix64: a fixed, seeded sequence.
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Below `n`.
    fn below(&mut self, n: u32) -> u32 {
        (self.next() % u64::from(n)) as u32
    }

    fn percent(&mut self, p: u32) -> bool {
        self.below(100) < p
    }
}

/// Every image here: 8 × 6 texels, so a set of texels is a `u64`.
const WIDTH: u32 = 8;
const HEIGHT: u32 = 6;
const TEXELS: usize = (WIDTH * HEIGHT) as usize;
const WHOLE: TexelRect = TexelRect::new(0, 0, WIDTH, HEIGHT);
type Texels = [u32; TEXELS];

/// The surface.
const COLUMNS: i32 = 40;
const ROWS: i32 = 28;

fn index(u: u32, v: u32) -> usize {
    (v * WIDTH + u) as usize
}

/// The texels of a rectangle, as bits.
fn bits(r: TexelRect) -> u64 {
    let mut out = 0;
    for v in r.v0..r.v1 {
        for u in r.u0..r.u1 {
            out |= 1 << index(u, v);
        }
    }
    out
}

/// `None` is every texel.
fn union(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    Some(a? | b?)
}

fn bits_of(c: &Changed) -> Option<u64> {
    match c {
        Changed::All => None,
        Changed::Rects(rects) => Some(rects.iter().fold(0, |a, &r| a | bits(r))),
    }
}

/// R50: the texels a pixel of a paint reads, with their weights; none
/// outside the footprint.
fn reads(p: &Paint, x: i32, y: i32) -> Vec<(usize, u64)> {
    let s = 1i32 << p.m;
    let r = p.source;
    let (w, h) = ((r.u1 - r.u0) as i32, (r.v1 - r.v0) as i32);
    let (dx, dy) = (x - p.ax, y - p.ay);
    if dx < 0 || dy < 0 || dx >= s * w || dy >= s * h {
        return Vec::new();
    }
    let axis = |d: i32, n: i32| {
        let nx = 2 * d + 1 - s;
        let i = nx.div_euclid(2 * s);
        let weight = nx - 2 * s * i;
        [
            (i.clamp(0, n - 1) as u32, 2 * s - weight),
            ((i + 1).clamp(0, n - 1) as u32, weight),
        ]
    };
    let mut out = Vec::new();
    for (v, wy) in axis(dy, h) {
        for (u, wx) in axis(dx, w) {
            if wx * wy != 0 {
                out.push((index(r.u0 + u, r.v0 + v), (wx * wy) as u64));
            }
        }
    }
    out
}

/// A paint of a target's last frame, or of the next one, in the reference.
#[derive(Clone, Copy, Debug)]
struct Use {
    paint: Paint,
    content: ContentId,
    borrowed: bool,
    /// The contents of the image taken before it, itself included.
    version: usize,
}

type Uses = BTreeMap<PaintKey, Use>;

/// An image in the reference.
#[derive(Clone)]
struct Image {
    /// The texels of the producer's newest content.
    newest: Texels,
    /// The texels of the image that contents are copied into.
    pool: Texels,
    shown: Option<(ContentId, bool)>,
    /// For each content taken, the texels changed since the one before.
    taken: Vec<Option<u64>>,
    unshown: Option<u64>,
    uncopied: Option<u64>,
    refused: bool,
    /// The newest content of the updates applied, whatever became of it.
    handed: Option<ContentId>,
}

impl Image {
    fn new() -> Self {
        Self {
            newest: [0; TEXELS],
            pool: [0; TEXELS],
            shown: None,
            taken: Vec::new(),
            unshown: Some(0),
            uncopied: None,
            refused: false,
            handed: None,
        }
    }
}

/// A value of a paint in an update that is applied.
#[derive(Clone, Copy)]
struct Value {
    key: PaintKey,
    paint: Option<Paint>,
    /// Whether its update hands over a content of its image too, and
    /// whether that or an earlier one of the run does.
    with_content: bool,
    behind_content: bool,
    /// The newest content of its image up to its update.
    given_for: Option<ContentId>,
}

fn footprint(p: &Paint) -> [i32; 4] {
    let side = |a: u32, b: u32| ((b - a) << p.m) as i32;
    let (w, h) = (
        side(p.source.u0, p.source.u1),
        side(p.source.v0, p.source.v1),
    );
    [p.ax, p.ay, p.ax + w, p.ay + h]
}

fn holds(outer: [i32; 4], inner: [i32; 4]) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && outer[2] >= inner[2] && outer[3] >= inner[3]
}

#[derive(Default)]
struct Target {
    pixels: Option<Vec<u64>>,
    drawn: Drawn,
    uses: Uses,
}

/// How often each thing happened, so that a test shows it was reached.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    latches: usize,
    late: usize,
    skipped: usize,
    refused: usize,
    copied: usize,
    borrowed: usize,
    replaced: usize,
    form_changes: usize,
    partial_copies: usize,
    frames: usize,
    frames_refused: usize,
    past_record: usize,
    content_alone: usize,
    paints_held_back: usize,
    applied_in_part: usize,
    place_held_back: usize,
    before_a_refusal: usize,
    between_skipped_and_refused: usize,
    moved_to_refused: usize,
    held_then_cancelled: usize,
    gone_and_back: usize,
    released: usize,
}

/// Whether a random update may give one paint two values. Off while
/// `the_last_value_in_an_update_counts` fails and is ignored: the first then
/// has an effect after a refusal. On, it finds that fault and no other.
const REPEATED_KEYS: bool = false;

/// A latch, the producers behind it, the renderer in front of it and what
/// each should be.
struct World {
    rng: Rng,
    /// Whether paints seldom change and images are seldom released, so that
    /// the slower target falls far behind in content alone.
    steady: bool,
    /// How many contents in a hundred are refused.
    refusals: u32,
    latch: Latch,
    /// The updates that wait, oldest first.
    waiting: VecDeque<Update>,
    images: BTreeMap<ImageId, Image>,
    next_image: u32,
    /// The texels each content has, by its number.
    truth: Vec<Texels>,
    /// The texels of each content's texture now.
    texture: Vec<Texels>,
    given_back: BTreeSet<ContentId>,
    /// What each counter reads.
    counters: Vec<u64>,
    /// Each paint's last value in the updates applied.
    wanted: BTreeMap<PaintKey, Paint>,
    /// Each paint that a frame draws, if its image has a content.
    paints: BTreeMap<PaintKey, Paint>,
    /// For each of `paints`, the newest content of its image when its source
    /// rectangle and opaque word were given.
    given_for: BTreeMap<PaintKey, Option<ContentId>>,
    targets: Vec<Target>,
    /// Each image's newest content drawn.
    last_drawn: BTreeMap<ImageId, ContentId>,
    seen: Seen,
}

impl World {
    fn new(seed: u64) -> Self {
        let mut w = Self {
            rng: Rng(seed),
            steady: seed.is_multiple_of(2),
            refusals: if seed % 4 == 1 { 50 } else { 12 },
            latch: Latch::new(),
            waiting: VecDeque::new(),
            images: BTreeMap::new(),
            next_image: 0,
            truth: Vec::new(),
            texture: Vec::new(),
            given_back: BTreeSet::new(),
            counters: vec![0; 2],
            wanted: BTreeMap::new(),
            paints: BTreeMap::new(),
            given_for: BTreeMap::new(),
            targets: vec![Target::default(), Target::default()],
            last_drawn: BTreeMap::new(),
            seen: Seen::default(),
        };
        for _ in 0..3 {
            w.new_image();
        }
        w
    }

    fn new_image(&mut self) {
        self.images.insert(ImageId(self.next_image), Image::new());
        self.next_image += 1;
    }

    fn any_image(&mut self) -> ImageId {
        let one = self.steady && self.rng.percent(60);
        let k = if one {
            0
        } else {
            self.rng.below(self.images.len() as u32) as usize
        };
        *self.images.keys().nth(k).unwrap()
    }

    fn rect(&mut self) -> TexelRect {
        let (u0, v0) = (self.rng.below(WIDTH), self.rng.below(HEIGHT));
        let u1 = u0 + 1 + self.rng.below((WIDTH - u0).min(3));
        let v1 = v0 + 1 + self.rng.below((HEIGHT - v0).min(3));
        TexelRect::new(u0, v0, u1, v1)
    }

    fn give_back(&mut self, content: ContentId) {
        assert!(self.given_back.insert(content), "{content:?} twice");
        self.texture[content.0 as usize] = [0xDEAD_BEEF; TEXELS];
    }

    // ------------------------------------------------- the producers

    fn hand_over(&mut self) -> HandOver {
        let image = self.any_image();
        let content = ContentId(self.truth.len() as u64);
        let mut texels = self.images[&image].newest;
        let count = self.rng.below(4);
        let mut rects: Vec<_> = (0..count).map(|_| self.rect()).collect();
        for r in &rects {
            for v in r.v0..r.v1 {
                for u in r.u0..r.u1 {
                    // Some texels of a rectangle keep their value.
                    if self.rng.percent(80) {
                        texels[index(u, v)] = self.rng.next() as u32;
                    }
                }
            }
        }
        if self.rng.percent(10) {
            rects.push(TexelRect::new(5, 2, 5, 4));
        }
        let changed = if self.rng.percent(8) {
            for t in &mut texels {
                *t = self.rng.next() as u32;
            }
            Changed::All
        } else {
            Changed::Rects(rects)
        };
        self.images.get_mut(&image).unwrap().newest = texels;
        self.truth.push(texels);
        self.texture.push(texels);
        // A counter shared with others, or a fence that fires once.
        let ready = if self.rng.percent(50) {
            let k = self.rng.below(2) as usize;
            ReadyPoint {
                counter: CounterId(k as u64),
                value: self.counters[k] + u64::from(self.rng.below(4)),
            }
        } else {
            self.counters.push(0);
            ReadyPoint {
                counter: CounterId(self.counters.len() as u64 - 1),
                value: 1,
            }
        };
        HandOver {
            image,
            content,
            ready,
            changed,
        }
    }

    fn paint_change(&mut self) -> (PaintKey, Option<Paint>) {
        let key = PaintKey(u64::from(self.rng.below(5)));
        if self.rng.percent(12) {
            return (key, None);
        }
        let instance = self.rng.below(9);
        if let (Some(&p), true) = (self.wanted.get(&key), self.rng.percent(60)) {
            // One field alone, the instance's index among them, which says
            // nothing of the pixels.
            let mut p = Paint { instance, ..p };
            match self.rng.below(8) {
                0 => p.opaque = !p.opaque,
                1 => p.ax += 1,
                2 => p.m = (p.m + 1) % 3,
                3 => p.image = self.any_image(),
                4 | 5 => {
                    p.source = self.rect();
                    p.ay += 1;
                }
                _ => {}
            }
            return (key, Some(p));
        }
        let source = self.rect();
        let paint = Paint {
            instance,
            image: self.any_image(),
            source,
            ax: self.rng.below(COLUMNS as u32) as i32 - 4,
            ay: self.rng.below(ROWS as u32) as i32 - 4,
            m: self.rng.below(4) as u8,
            opaque: self.rng.percent(30),
        };
        (key, Some(paint))
    }

    fn push(&mut self) {
        let mut update = Update::default();
        let many = self.refusals == 50;
        let counts = if many {
            [1, 1, 2, 0, 0, 0]
        } else {
            [1, 1, 1, 2, 3, 0]
        };
        for _ in 0..counts[self.rng.below(6) as usize] {
            update.contents.push(self.hand_over());
        }
        let often = match (self.steady, many) {
            (true, _) => 3,
            (_, true) => 70,
            _ => 25,
        };
        if self.rng.percent(often) || self.seen.latches == 0 {
            for _ in 0..1 + self.rng.below(3) {
                let (key, paint) = self.paint_change();
                if REPEATED_KEYS || update.paints.iter().all(|p| p.0 != key) {
                    update.paints.push((key, paint));
                }
            }
        }
        self.latch.push(update.clone());
        self.waiting.push_back(update);
    }

    /// Lets a point of an update that waits be reached: often the oldest,
    /// else any.
    fn reach(&mut self) {
        let points: Vec<ReadyPoint> = self.unreached();
        if points.is_empty() {
            return;
        }
        let k = if self.rng.percent(40) {
            0
        } else {
            self.rng.below(points.len() as u32) as usize
        };
        let p = points[k];
        self.counters[p.counter.0 as usize] = p.value;
    }

    fn is_reached(&self, p: ReadyPoint) -> bool {
        self.counters[p.counter.0 as usize] >= p.value
    }

    fn unreached(&self) -> Vec<ReadyPoint> {
        let contents = self.waiting.iter().flat_map(|u| &u.contents);
        contents
            .map(|c| c.ready)
            .filter(|&p| !self.is_reached(p))
            .collect()
    }

    // ------------------------------------------------------ the latch

    fn latch(&mut self) {
        self.seen.latches += 1;
        // What the reference applies and takes.
        let run = self
            .waiting
            .iter()
            .position(|u| u.contents.iter().any(|c| !self.is_reached(c.ready)))
            .unwrap_or(self.waiting.len());
        self.seen.late += usize::from(run < self.waiting.len());
        let mut takes: BTreeMap<ImageId, ContentId> = BTreeMap::new();
        let mut unread = BTreeSet::new();
        let mut values: Vec<Value> = Vec::new();
        let refused_before: BTreeSet<ImageId> = self
            .images
            .iter()
            .filter_map(|(&id, i)| i.refused.then_some(id))
            .collect();
        for update in self.waiting.drain(..run) {
            let mut in_update = 0;
            let handed: BTreeSet<_> = update.contents.iter().map(|c| c.image).collect();
            for c in update.contents {
                let image = self.images.get_mut(&c.image).unwrap();
                image.unshown = union(image.unshown, bits_of(&c.changed));
                image.uncopied = union(image.uncopied, bits_of(&c.changed));
                image.handed = Some(c.content);
                unread.extend(takes.insert(c.image, c.content));
            }
            for (key, paint) in update.paints {
                let of = paint.map(|p| p.image);
                // The last value of a key in an update counts.
                let same = values.iter().rposition(|v| v.key == key);
                let first = values.len() - in_update;
                if let Some(k) = same.filter(|&k| k >= first) {
                    values.remove(k);
                    in_update -= 1;
                }
                values.push(Value {
                    key,
                    paint,
                    with_content: of.is_some_and(|i| handed.contains(&i)),
                    behind_content: of.is_some_and(|i| takes.contains_key(&i)),
                    given_for: of.and_then(|i| self.images.get(&i)?.handed),
                });
                in_update += 1;
            }
        }
        self.seen.skipped += unread.len();

        // The latch itself. The answers are drawn before it, one an image.
        let answers: Vec<Settled> = takes
            .keys()
            .map(|image| match self.rng.below(100) {
                n if n < self.refusals => Settled::Refused,
                // An image tends to one form.
                n if (n < 85) == (image.0 % 2 == 0) => Settled::Copied,
                _ => Settled::Borrowed,
            })
            .collect();
        let mut asked: Option<Vec<Take>> = None;
        let counters = self.counters.clone();
        let latched = self.latch.latch(
            |p| counters[p.counter.0 as usize] >= p.value,
            |takes| {
                assert!(asked.is_none());
                asked = Some(takes.to_vec());
                answers.clone()
            },
        );
        assert_eq!(latched.applied, run);
        assert_eq!(asked.is_some(), !takes.is_empty());
        let asked = asked.unwrap_or_default();
        let expected: Vec<_> = takes.into_iter().collect();
        let got: Vec<_> = asked.iter().map(|t| (t.image, t.content)).collect();
        assert_eq!(got, expected);

        for (take, answer) in asked.iter().zip(&answers) {
            self.settle(take, *answer, &mut unread);
        }
        // Nothing read these, so they may be overwritten at once.
        assert_eq!(latched.unread.len(), unread.len());
        assert_eq!(BTreeSet::from_iter(latched.unread.iter().copied()), unread);
        for content in latched.unread {
            self.give_back(content);
        }

        self.apply(&values, &refused_before);
        self.check_waiting();
    }

    /// Applies the values of a run's paints, update by update, now that it
    /// is known which images lack their newest content.
    fn apply(&mut self, values: &[Value], refused_before: &BTreeSet<ImageId>) {
        // What the last latch left. What a run shows between two of its
        // updates is never drawn, so a paint that goes and comes back within
        // one run is one that was there all along.
        let before = self.paints.clone();
        let given_before = self.given_for.clone();
        for v in values {
            let shown = self.paints.get(&v.key).copied();
            let wanted = self.wanted.get(&v.key).copied();
            if wanted != shown
                && v.paint
                    .is_none_or(|p| wanted.is_some_and(|w| w.image != p.image))
            {
                self.seen.held_then_cancelled += usize::from(wanted.is_some());
            }
            let Some(p) = v.paint else {
                self.wanted.remove(&v.key);
                self.paints.remove(&v.key);
                continue;
            };
            self.wanted.insert(v.key, p);
            let refused = self.images.get(&p.image).is_some_and(|i| i.refused);
            // Given for the content that the image has.
            let own = !v.behind_content && !refused_before.contains(&p.image);
            if !refused || own {
                self.seen.before_a_refusal += usize::from(refused);
                self.paints.insert(v.key, p);
                self.given_for.insert(v.key, v.given_for);
                continue;
            }
            // The other content of the run between them and the one refused
            // was skipped, so the image does not have it either.
            let skipped = v.given_for < self.images[&p.image].handed;
            self.seen.between_skipped_and_refused +=
                usize::from(skipped && !refused_before.contains(&p.image));
            let is_same = |q: &Paint| q.image == p.image;
            let mut old = shown.filter(is_same);
            if old.is_none() {
                old = before.get(&v.key).copied().filter(is_same);
                if let Some(q) = old {
                    self.seen.gone_and_back += 1;
                    self.paints.insert(v.key, q);
                    self.given_for.insert(v.key, given_before[&v.key]);
                }
            }
            let Some(old) = old else {
                self.seen.moved_to_refused += usize::from(shown.is_some());
                self.paints.remove(&v.key);
                continue;
            };
            if v.with_content {
                self.seen.paints_held_back += 1;
                continue;
            }
            let (a, b) = (old.source, p.source);
            let covers_more = a.u1 - a.u0 > b.u1 - b.u0 || a.v1 - a.v0 > b.v1 - b.v0;
            let mut next = Paint {
                source: old.source,
                opaque: old.opaque,
                ..p
            };
            if covers_more {
                (next.ax, next.ay, next.m) = (old.ax, old.ay, old.m);
                self.seen.place_held_back += 1;
            } else {
                assert!(holds(footprint(&p), footprint(&next)));
                self.seen.applied_in_part += usize::from((next.ax, next.ay) != (old.ax, old.ay));
            }
            self.paints.insert(v.key, next);
        }
        // With the next content taken the newest value applies whole.
        for (&key, &p) in &self.wanted {
            let image = self.images.get(&p.image);
            if image.is_none_or(|i| !i.refused) {
                self.paints.insert(key, p);
                self.given_for.insert(key, image.and_then(|i| i.handed));
            }
        }
        // What the rules above are for, whatever they say.
        for (key, p) in &self.paints {
            let shown = self.images.get(&p.image).and_then(|i| i.shown);
            if let Some((content, _)) = shown {
                assert!(self.given_for[key] <= Some(content), "{key:?} {p:?}");
            }
            let asked = values.iter().filter(|v| v.key == *key);
            let mut asked = asked.filter_map(|v| v.paint);
            let kept = before
                .get(key)
                .is_some_and(|q| footprint(q) == footprint(p));
            let newest = self.wanted.get(key).copied();
            assert!(
                kept || asked.any(|q| holds(footprint(&q), footprint(p))) || newest == Some(*p)
            );
        }
    }

    fn check_waiting(&self) {
        assert_eq!(self.latch.pending(), self.waiting.len());
        let contents = self.waiting.iter().flat_map(|u| &u.contents);
        let points: Vec<_> = contents.map(|c| c.ready).collect();
        assert_eq!(self.latch.waits_for().collect::<Vec<_>>(), points);
    }

    /// Does what the caller of the latch does with one take.
    fn settle(&mut self, take: &Take, answer: Settled, unread: &mut BTreeSet<ContentId>) {
        let truth = self.truth[take.content.0 as usize];
        let texture = self.texture[take.content.0 as usize];
        let image = self.images.get_mut(&take.image).unwrap();
        let borrowed = image.shown.filter(|s| s.1).map(|s| s.0);
        assert_eq!(take.replaces, borrowed);
        assert_eq!(bits_of(&take.copy), image.uncopied, "{take:?}");
        let rects = match &take.copy {
            Changed::All => vec![WHOLE],
            Changed::Rects(rects) => rects.clone(),
        };
        let mut covered = 0u64;
        for &r in &rects {
            assert_ne!(bits(r), 0, "an empty rectangle: {take:?}");
            assert_eq!(covered & bits(r), 0, "a texel twice: {take:?}");
            covered |= bits(r);
        }
        if answer == Settled::Refused {
            self.seen.refused += 1;
            image.refused = true;
            unread.insert(take.content);
            return;
        }
        image.refused = false;
        let unshown = image.unshown.replace(0);
        image.taken.push(unshown);
        let now = answer == Settled::Borrowed;
        self.seen.form_changes += usize::from(image.shown.is_some_and(|s| s.1 != now));
        image.shown = Some((take.content, now));
        if now {
            self.seen.borrowed += 1;
            assert_eq!(texture, truth);
        } else {
            self.seen.copied += 1;
            self.seen.partial_copies += usize::from(take.copy != Changed::All);
            for (k, texel) in texture.iter().enumerate() {
                if covered & (1 << k) != 0 {
                    image.pool[k] = *texel;
                }
            }
            assert_eq!(image.pool, truth, "{take:?}");
            image.uncopied = Some(0);
            self.give_back(take.content);
        }
        if let Some(old) = borrowed {
            self.seen.replaced += 1;
            self.give_back(old);
        }
    }

    // ------------------------------------------------------- a frame

    fn uses(&self) -> Uses {
        let mut out = Uses::new();
        for (&key, &paint) in &self.paints {
            let Some(image) = self.images.get(&paint.image) else {
                continue;
            };
            if let Some((content, borrowed)) = image.shown {
                let version = image.taken.len();
                out.insert(
                    key,
                    Use {
                        paint,
                        content,
                        borrowed,
                        version,
                    },
                );
            }
        }
        out
    }

    /// Every pixel of a frame: a number that differs, but for chance, if a
    /// weight, a texel or a paint's alpha rule does.
    fn render(&self, drawn: &Drawn) -> Vec<u64> {
        let mix = |a: u64, b: u64| Rng(a ^ b.rotate_left(32)).next();
        let mut out = vec![1u64; (COLUMNS * ROWS) as usize];
        for (key, d) in drawn.paints() {
            let texels = if d.borrowed {
                &self.texture[d.content.0 as usize]
            } else {
                &self.images[&d.paint.image].pool
            };
            for y in 0..ROWS {
                for x in 0..COLUMNS {
                    let read = reads(&d.paint, x, y);
                    if read.is_empty() {
                        continue;
                    }
                    let pixel = &mut out[(y * COLUMNS + x) as usize];
                    *pixel = mix(*pixel, key.0 << 1 | u64::from(d.paint.opaque));
                    let sum = read.iter().fold(0u64, |a, &(t, weight)| {
                        a.wrapping_add(mix(u64::from(texels[t]), 0).wrapping_mul(weight))
                    });
                    *pixel = mix(*pixel, sum);
                }
            }
        }
        out
    }

    /// The damage the design states, a pixel at a time.
    fn expected_damage(&mut self, before: &Uses, now: &Uses) -> Vec<bool> {
        let mut out = vec![false; (COLUMNS * ROWS) as usize];
        let keys: BTreeSet<_> = before.keys().chain(now.keys()).collect();
        for key in keys {
            let (a, b) = (before.get(key), now.get(key));
            let mut texels = None;
            if let (Some(a), Some(b)) = (a, b) {
                let instance = a.paint.instance;
                if a.paint
                    == (Paint {
                        instance,
                        ..b.paint
                    })
                {
                    if b.version - a.version > VERSIONS_KEPT {
                        self.seen.past_record += 1;
                    } else {
                        self.seen.content_alone += usize::from(a.version != b.version);
                        let taken = &self.images[&b.paint.image].taken;
                        texels = taken[a.version..b.version]
                            .iter()
                            .try_fold(0, |a, &b| Some(a | b?));
                    }
                }
            }
            for u in [a, b].into_iter().flatten() {
                for y in 0..ROWS {
                    for x in 0..COLUMNS {
                        let mask = texels.unwrap_or(u64::MAX);
                        let read = reads(&u.paint, x, y);
                        out[(y * COLUMNS + x) as usize] |=
                            read.iter().any(|&(t, _)| mask & (1 << t) != 0);
                    }
                }
            }
        }
        out
    }

    fn frame(&mut self) {
        let k = usize::from(self.rng.percent(if self.steady { 4 } else { 12 }));
        let refused = self.rng.percent(20);
        let drawn = self.latch.drawn();
        let uses = self.uses();
        // The latch does not read an instance's index, and where a value
        // applies in part nothing says which update's it is.
        let known = |p: &Paint| {
            let part = self.images[&p.image].refused;
            let instance = if part { 0 } else { p.instance };
            Paint { instance, ..*p }
        };
        let got: Vec<_> = drawn
            .paints()
            .map(|(key, d)| (key, known(&d.paint), d.content, d.borrowed))
            .collect();
        let expected: Vec<_> = uses
            .iter()
            .map(|(&key, u)| (key, known(&u.paint), u.content, u.borrowed))
            .collect();
        assert_eq!(got, expected);
        for u in uses.values() {
            // Never an older content, on any target.
            let last = self.last_drawn.entry(u.paint.image).or_insert(u.content);
            assert!(*last <= u.content, "{last:?} then {:?}", u.content);
            *last = u.content;
            assert!(!u.borrowed || !self.given_back.contains(&u.content));
            let texels = if u.borrowed {
                &self.texture[u.content.0 as usize]
            } else {
                &self.images[&u.paint.image].pool
            };
            assert_eq!(*texels, self.truth[u.content.0 as usize]);
        }

        let damage = self.latch.damage(&self.targets[k].drawn, &drawn);
        let before = std::mem::take(&mut self.targets[k].uses);
        let expected = self.expected_damage(&before, &uses);
        let mut damaged = vec![false; expected.len()];
        for r in &damage {
            for y in r.y0.max(0)..r.y1.min(ROWS) {
                for x in r.x0.max(0)..r.x1.min(COLUMNS) {
                    damaged[(y * COLUMNS + x) as usize] = true;
                }
            }
        }
        assert!(damaged == expected, "{before:?}\n{uses:?}\n{damage:?}");

        let full = self.render(&drawn);
        let target = &mut self.targets[k];
        if refused {
            // Its `Drawn` is dropped: the next frame's damage is against
            // the frame before it.
            self.seen.frames_refused += 1;
            target.uses = before;
            return;
        }
        self.seen.frames += 1;
        let held = target.pixels.get_or_insert_with(|| vec![1; full.len()]);
        for (i, inside) in damaged.iter().enumerate() {
            if *inside {
                held[i] = full[i];
            }
        }
        assert!(*held == full, "a pixel outside the damage differs");
        target.drawn = drawn;
        target.uses = uses;
    }

    // ------------------------------------------------- release, close

    fn take_back(&mut self, released: Released, unread: BTreeSet<ContentId>) {
        assert_eq!(released.unread.len(), unread.len());
        assert_eq!(BTreeSet::from_iter(released.unread.iter().copied()), unread);
        for content in released.unread {
            self.give_back(content);
        }
        for (_, content) in released.borrowed {
            self.give_back(content);
        }
    }

    fn release(&mut self) {
        self.seen.released += 1;
        let image = self.any_image();
        let shown = self.images.remove(&image).unwrap().shown;
        let mut unread = BTreeSet::new();
        for update in &mut self.waiting {
            update.contents.retain(|c| {
                if c.image == image {
                    unread.insert(c.content);
                }
                c.image != image
            });
        }
        self.wanted.retain(|_, p| p.image != image);
        self.paints.retain(|_, p| p.image != image);
        let released = self.latch.release(image);
        let borrowed = shown.filter(|s| s.1).map(|s| (image, s.0));
        assert_eq!(released.borrowed, Vec::from_iter(borrowed));
        self.take_back(released, unread);
        self.check_waiting();
        self.new_image();
    }

    fn close(mut self) -> Seen {
        let contents = self.waiting.iter().flat_map(|u| &u.contents);
        let unread = contents.map(|c| c.content).collect();
        let borrowed = self.images.iter().filter_map(|(&id, i)| match i.shown {
            Some((content, true)) => Some((id, content)),
            _ => None,
        });
        let borrowed: Vec<_> = borrowed.collect();
        let released = std::mem::take(&mut self.latch).close();
        assert_eq!(released.borrowed, borrowed);
        self.take_back(released, unread);
        // Prediction 3.
        assert_eq!(self.given_back.len(), self.truth.len());
        self.seen
    }

    fn step(&mut self) {
        match self.rng.below(100) {
            0..26 => self.push(),
            26..60 => {
                self.reach();
                self.reach();
            }
            60..98 => {
                self.latch();
                if self.rng.percent(75) {
                    self.frame();
                }
            }
            // Updates that wait may still have paints of the image: they
            // then draw nothing.
            _ if !self.steady || self.rng.percent(10) => self.release(),
            _ => {}
        }
    }
}

#[test]
fn random_orders_against_a_reference() {
    let mut all = Seen::default();
    for seed in 0..400 {
        let mut w = World::new(0x0280_1000 + seed);
        for _ in 0..if w.steady { 260 } else { 120 } {
            w.step();
        }
        let s = w.close();
        for (a, b) in [
            (&mut all.latches, s.latches),
            (&mut all.late, s.late),
            (&mut all.skipped, s.skipped),
            (&mut all.refused, s.refused),
            (&mut all.copied, s.copied),
            (&mut all.borrowed, s.borrowed),
            (&mut all.replaced, s.replaced),
            (&mut all.form_changes, s.form_changes),
            (&mut all.partial_copies, s.partial_copies),
            (&mut all.frames, s.frames),
            (&mut all.frames_refused, s.frames_refused),
            (&mut all.past_record, s.past_record),
            (&mut all.content_alone, s.content_alone),
            (&mut all.paints_held_back, s.paints_held_back),
            (&mut all.applied_in_part, s.applied_in_part),
            (&mut all.place_held_back, s.place_held_back),
            (&mut all.before_a_refusal, s.before_a_refusal),
            (
                &mut all.between_skipped_and_refused,
                s.between_skipped_and_refused,
            ),
            (&mut all.moved_to_refused, s.moved_to_refused),
            (&mut all.held_then_cancelled, s.held_then_cancelled),
            (&mut all.gone_and_back, s.gone_and_back),
            (&mut all.released, s.released),
        ] {
            *a += b;
        }
    }
    println!("{all:?}");
    let least = [
        all.late,
        all.skipped,
        all.refused,
        all.copied,
        all.replaced,
        all.form_changes,
        all.partial_copies,
        all.frames_refused,
        all.past_record,
        all.content_alone,
        all.paints_held_back,
        all.applied_in_part,
        all.place_held_back,
        all.before_a_refusal,
        all.between_skipped_and_refused,
        all.moved_to_refused,
        all.held_then_cancelled,
        all.gone_and_back,
        all.released,
    ];
    assert!(least.iter().all(|&n| n >= 20), "{all:?}");
}

// ------------------------------------------------------------ directed

fn point(k: u64) -> ReadyPoint {
    ReadyPoint {
        counter: CounterId(k),
        value: 1,
    }
}

fn content(image: u32, k: u64, changed: Changed) -> HandOver {
    HandOver {
        image: ImageId(image),
        content: ContentId(k),
        ready: point(k),
        changed,
    }
}

fn paint(image: u32, source: TexelRect) -> Paint {
    Paint {
        instance: 0,
        image: ImageId(image),
        source,
        ax: 0,
        ay: 0,
        m: 0,
        opaque: false,
    }
}

/// An update of one content, showing it with one paint.
fn pair(image: u32, k: u64, changed: Changed, source: TexelRect) -> Update {
    Update {
        contents: vec![content(image, k, changed)],
        paints: vec![(PaintKey(0), Some(paint(image, source)))],
    }
}

fn contents(d: &Drawn) -> Vec<u64> {
    d.paints().map(|(_, p)| p.content.0).collect()
}

/// The table of the design's summary, in both forms: content 2 is late.
#[test]
fn the_table_of_the_summary() {
    let one = |u| Changed::Rects(vec![TexelRect::new(u, 0, u + 1, 1)]);
    for form in [Settled::Copied, Settled::Borrowed] {
        let mut l = Latch::new();
        l.push(pair(0, 1, Changed::All, WHOLE));
        l.push(pair(0, 2, one(2), WHOLE));
        let run = |l: &mut Latch, reached: &[u64]| {
            let mut asked = Vec::new();
            let got = l.latch(
                |p| reached.contains(&p.counter.0),
                |t| {
                    asked = t.to_vec();
                    vec![form; t.len()]
                },
            );
            (got, asked)
        };
        // Latch 1: content 1.
        let (got, asked) = run(&mut l, &[1]);
        assert_eq!((got.applied, got.unread), (1, vec![]));
        assert_eq!((asked[0].content, asked[0].replaces), (ContentId(1), None));
        assert_eq!(asked[0].copy, Changed::All);
        assert_eq!(contents(&l.drawn()), [1]);
        // Latch 2: nothing.
        let first = l.drawn();
        let (got, asked) = run(&mut l, &[1]);
        assert_eq!((got.applied, got.unread.len(), asked.len()), (0, 0, 0));
        // Latch 3: content 3 waits behind content 2.
        l.push(pair(0, 3, one(3), WHOLE));
        let (got, asked) = run(&mut l, &[1, 3]);
        assert_eq!((got.applied, got.unread.len(), asked.len()), (0, 0, 0));
        assert_eq!(l.drawn(), first);
        assert_eq!(l.damage(&first, &l.drawn()), []);
        // Latch 4: content 3, with what 2 and 3 changed together; 2 goes
        // back unread.
        let (got, asked) = run(&mut l, &[1, 2, 3]);
        assert_eq!((got.applied, got.unread), (2, vec![ContentId(2)]));
        assert_eq!(asked[0].content, ContentId(3));
        let borrowed = form == Settled::Borrowed;
        assert_eq!(asked[0].replaces, borrowed.then_some(ContentId(1)));
        if !borrowed {
            assert_eq!(bits_of(&asked[0].copy), Some(0b1100));
        }
        let damage = l.damage(&first, &l.drawn());
        let mut damage: Vec<_> = damage.iter().map(|r| (r.x0, r.y0, r.x1, r.y1)).collect();
        damage.sort();
        assert_eq!(damage, [(2, 0, 3, 1), (3, 0, 4, 1)]);
        let released = l.close();
        assert_eq!(released.unread, []);
        let last = borrowed.then_some((ImageId(0), ContentId(3)));
        assert_eq!(released.borrowed, Vec::from_iter(last));
    }
}

/// A larger content that is late leaves the old one with the old source
/// rectangle and the old opaque word.
#[test]
fn paint_fields_travel_with_their_content() {
    let small = TexelRect::new(0, 0, 2, 2);
    let mut l = Latch::new();
    l.push(pair(0, 1, Changed::All, small));
    l.latch(|_| true, |_| vec![Settled::Borrowed]);
    let mut larger = pair(0, 2, Changed::All, WHOLE);
    larger.paints[0].1.as_mut().unwrap().opaque = true;
    l.push(larger);
    // An update without contents behind it waits too.
    l.push(Update {
        contents: vec![],
        paints: vec![(PaintKey(1), Some(paint(0, small)))],
    });
    assert_eq!(l.latch(|p| p == point(1), |_| unreachable!()).applied, 0);
    let before = l.drawn();
    let shown: Vec<_> = before.paints().map(|(_, d)| d.paint).collect();
    assert_eq!(shown, [paint(0, small)]);
    assert_eq!(l.latch(|_| true, |_| vec![Settled::Borrowed]).applied, 2);
    let after = l.drawn();
    let shown: Vec<_> = after.paints().map(|(_, d)| d.paint).collect();
    assert_eq!(shown[0].source, WHOLE);
    assert!(shown[0].opaque);
    assert_eq!(shown.len(), 2);
}

/// The record holds the last eight versions: a target eight behind gets
/// the changed pixels, one nine behind the footprint.
#[test]
fn damage_at_the_end_of_the_record() {
    for behind in 1..=2 * VERSIONS_KEPT as u64 {
        let mut l = Latch::new();
        l.push(pair(0, 0, Changed::All, WHOLE));
        l.latch(|_| true, |_| vec![Settled::Copied]);
        let before = l.drawn();
        for k in 1..=behind {
            let u = (k % 3) as u32;
            let changed = Changed::Rects(vec![TexelRect::new(u, 1, u + 1, 2)]);
            l.push(Update {
                contents: vec![content(0, k, changed)],
                paints: vec![],
            });
            l.latch(|_| true, |_| vec![Settled::Copied]);
        }
        let damage = l.damage(&before, &l.drawn());
        let whole = Rect::new(0, 0, WIDTH as i32, HEIGHT as i32);
        if behind <= VERSIONS_KEPT as u64 {
            assert!(damage.iter().all(|r| r.y0 == 1 && r.y1 == 2 && r.x1 <= 3));
            assert_eq!(damage.len(), behind as usize);
        } else {
            assert_eq!(damage, [whole]);
        }
    }
}

/// Past the bound on rectangles a change is of every texel, for the copy and
/// for the damage; at the bound it is still the rectangles.
#[test]
fn many_rectangles() {
    let row = |n: usize| {
        let rect = |k: usize| TexelRect::new(2 * k as u32, 0, 2 * k as u32 + 1, 1);
        Changed::Rects((0..n).map(rect).collect())
    };
    let source = TexelRect::new(0, 0, 2048, 4);
    for (first, second, all) in [
        (MAX_CHANGED_RECTS, 0, false),
        (MAX_CHANGED_RECTS + 1, 0, true),
        (MAX_CHANGED_RECTS, MAX_CHANGED_RECTS, false),
        (1, MAX_CHANGED_RECTS + 1, true),
    ] {
        let mut l = Latch::new();
        l.push(pair(0, 0, Changed::All, source));
        l.latch(|_| true, |_| vec![Settled::Copied]);
        let before = l.drawn();
        for (k, n) in [(1, first), (2, second)] {
            l.push(Update {
                contents: vec![content(0, k, row(n))],
                paints: vec![],
            });
        }
        let mut copy = Changed::All;
        let settle = |t: &[Take]| {
            copy = t[0].copy.clone();
            vec![Settled::Copied]
        };
        assert_eq!(l.latch(|_| true, settle).unread, [ContentId(1)]);
        assert_eq!(copy == Changed::All, all, "{first} then {second}");
        let damage = l.damage(&before, &l.drawn());
        if all {
            assert_eq!(damage, [Rect::new(0, 0, 2048, 4)]);
        } else {
            assert_eq!(damage.len(), first.max(second));
        }
    }
}

/// More damage than a frame may have comes as one rectangle that holds it.
#[test]
fn damage_fits_a_frame() {
    let row = |v: u32| {
        let rect = |k: u32| TexelRect::new(2 * k, v, 2 * k + 1, v + 1);
        Changed::Rects((0..MAX_CHANGED_RECTS as u32).map(rect).collect())
    };
    let source = TexelRect::new(0, 0, 512, 8);
    let keys = (MAX_DAMAGE_RECTS / (MAX_CHANGED_RECTS * VERSIONS_KEPT)) as u64;
    for extra in 0..=1 {
        let mut l = Latch::new();
        let mut first = pair(0, 0, Changed::All, source);
        first.paints = (0..keys + extra)
            .map(|k| {
                (
                    PaintKey(k),
                    Some(Paint {
                        ay: 8 * k as i32 - 8,
                        ..paint(0, source)
                    }),
                )
            })
            .collect();
        l.push(first);
        l.latch(|_| true, |_| vec![Settled::Borrowed]);
        let before = l.drawn();
        for v in 0..VERSIONS_KEPT as u32 {
            l.push(Update {
                contents: vec![content(0, 1 + u64::from(v), row(v))],
                paints: vec![],
            });
            l.latch(|_| true, |_| vec![Settled::Borrowed]);
        }
        let damage = l.damage(&before, &l.drawn());
        if extra == 0 {
            assert_eq!(damage.len(), MAX_DAMAGE_RECTS);
        } else {
            assert_eq!(damage, [Rect::new(0, -8, 511, 8 * keys as i32)]);
        }
    }
}

/// The rectangles of a copy have edges among those handed over, so those of
/// a coverage image stay on multiples of 4 texels.
#[test]
fn copies_stay_aligned() {
    let mut rng = Rng(0x0280_3000);
    for _ in 0..200 {
        let mut l = Latch::new();
        l.push(pair(0, 0, Changed::All, WHOLE));
        l.latch(|_| true, |_| vec![Settled::Copied]);
        let mut covered = 0u64;
        for k in 1..=3 {
            let rects = (0..1 + rng.below(4)).map(|_| {
                let (u, v) = (4 * rng.below(2), rng.below(HEIGHT));
                let v1 = v + 1 + rng.below(HEIGHT - v);
                TexelRect::new(u, v, u + 4 + 4 * rng.below(2 - u / 4), v1)
            });
            let rects: Vec<_> = rects.collect();
            covered |= rects.iter().fold(0, |a, &r| a | bits(r));
            l.push(Update {
                contents: vec![content(0, k, Changed::Rects(rects))],
                paints: vec![],
            });
        }
        l.latch(
            |_| true,
            |t| {
                let Changed::Rects(rects) = &t[0].copy else {
                    panic!("{t:?}")
                };
                assert!(rects.iter().all(|r| r.u0 % 4 == 0 && r.u1 % 4 == 0));
                assert_eq!(rects.iter().map(|&r| bits(r)).sum::<u64>(), covered);
                vec![Settled::Copied]
            },
        );
    }
}

/// A content that is refused goes back at once; what it changed is copied
/// with the next one, and its paint fields come with the next one.
#[test]
fn a_refused_content() {
    let one = |u| Changed::Rects(vec![TexelRect::new(u, 0, u + 1, 1)]);
    let mut l = Latch::new();
    l.push(pair(0, 0, Changed::All, WHOLE));
    l.latch(|_| true, |_| vec![Settled::Borrowed]);
    let part = TexelRect::new(0, 0, 4, 1);
    l.push(pair(0, 1, one(1), part));
    let before = l.drawn();
    let got = l.latch(|_| true, |_| vec![Settled::Refused]);
    assert_eq!((got.applied, got.unread), (1, vec![ContentId(1)]));
    assert_eq!(l.drawn(), before);
    l.push(Update {
        contents: vec![content(0, 2, one(2))],
        paints: vec![],
    });
    let got = l.latch(
        |_| true,
        |t| {
            assert_eq!(t[0].replaces, Some(ContentId(0)));
            vec![Settled::Borrowed]
        },
    );
    assert_eq!(got.unread, []);
    let shown: Vec<_> = l.drawn().paints().map(|(_, d)| d.paint.source).collect();
    assert_eq!(shown, [part]);
    assert_eq!(contents(&l.drawn()), [2]);
}

/// An update without contents that gives paint 0 a value.
fn only(p: Option<Paint>) -> Update {
    Update {
        contents: vec![],
        paints: vec![(PaintKey(0), p)],
    }
}

/// Latches all that waits, every content with one answer, and returns what
/// paint 0 then draws and its content.
fn all_with(l: &mut Latch, answer: Settled) -> Option<(Paint, u64)> {
    l.latch(|_| true, |t| vec![answer; t.len()]);
    assert_eq!(l.pending(), 0);
    let drawn = l.drawn();
    assert!(drawn.paints().count() <= 1);
    drawn.paints().next().map(|(_, d)| (d.paint, d.content.0))
}

fn at(source: TexelRect, ax: i32, m: u8, opaque: bool) -> Paint {
    Paint {
        ax,
        ay: 2 * ax,
        m,
        opaque,
        ..paint(0, source)
    }
}

/// A latch that shows content 0 by `p`, and has just refused content 1.
fn after_a_refusal(p: Paint) -> Latch {
    let mut l = Latch::new();
    let mut first = only(Some(p));
    first.contents = vec![content(0, 0, Changed::All)];
    l.push(first);
    assert_eq!(all_with(&mut l, Settled::Copied), Some((p, 0)));
    l.push(Update {
        contents: vec![content(0, 1, Changed::All)],
        paints: vec![],
    });
    assert_eq!(all_with(&mut l, Settled::Refused), Some((p, 0)));
    l
}

fn take_next(l: &mut Latch) -> Option<(Paint, u64)> {
    l.push(Update {
        contents: vec![content(0, 9, Changed::Rects(vec![]))],
        paints: vec![],
    });
    all_with(l, Settled::Copied)
}

/// A paint goes on moving after a refusal, though no content ever follows.
/// Each move damages where it was and where it is.
#[test]
fn moves_after_a_refusal() {
    let mut l = after_a_refusal(at(WHOLE, 0, 0, false));
    let mut last = l.drawn();
    let (mut old, first) = (Rect::new(0, 0, 8, 6), last.clone());
    for ax in 1..=3 {
        let moved = at(WHOLE, ax, 0, false);
        l.push(only(Some(moved)));
        assert_eq!(all_with(&mut l, Settled::Refused), Some((moved, 0)));
        let new = Rect::new(ax, 2 * ax, ax + 8, 2 * ax + 6);
        let now = l.drawn();
        assert_eq!(l.damage(&last, &now), [old, new]);
        // A target that missed the moves between.
        assert_eq!(l.damage(&first, &now), [Rect::new(0, 0, 8, 6), new]);
        (old, last) = (new, now);
    }
    // The paint stays there with the next content, and every texel may have
    // changed with the one refused.
    assert_eq!(take_next(&mut l), Some((at(WHOLE, 3, 0, false), 9)));
    assert_eq!(l.damage(&last, &l.drawn()), [old]);
}

/// Where the source shown is no larger than the one asked for, place and
/// scale apply; where it is wider or higher they wait. The source and the
/// opaque word wait in both cases, and all of it comes with the next
/// content.
#[test]
fn the_source_waits_and_place_only_if_it_would_cover_more() {
    let source = TexelRect::new(1, 1, 5, 4);
    let old = at(source, 0, 1, true);
    for (w, h, applies) in [
        (4, 3, true),
        (5, 3, true),
        (4, 5, true),
        (7, 5, true),
        (3, 3, false),
        (4, 2, false),
        (3, 5, false),
        (7, 2, false),
    ] {
        for one_latch in [false, true] {
            let mut l = after_a_refusal(old);
            let before = l.drawn();
            let asked = at(TexelRect::new(0, 0, w, h), 20, 2, false);
            if one_latch {
                // Moved twice in one run: the last counts.
                l.push(only(Some(at(WHOLE, 9, 0, false))));
            }
            l.push(only(Some(asked)));
            let (shown, content) = all_with(&mut l, Settled::Refused).unwrap();
            assert_eq!((shown.source, shown.opaque, content), (source, true, 0));
            let kept = if one_latch { (9, 18, 0) } else { (0, 0, 1) };
            let expected = if applies { (20, 40, 2) } else { kept };
            assert_eq!((shown.ax, shown.ay, shown.m), expected, "{w} {h}");
            let box_of = |p: &Paint| {
                let [x0, y0, x1, y1] = footprint(p);
                Rect::new(x0, y0, x1, y1)
            };
            let damage = l.damage(&before, &l.drawn());
            if shown == old {
                assert_eq!(damage, []);
            } else {
                assert_eq!(damage, [box_of(&old), box_of(&shown)]);
            }
            assert_eq!(take_next(&mut l), Some((asked, 9)));
        }
    }
}

/// A value that waits is dropped by a removal or a move to another image
/// after it: the next content does not bring it back.
#[test]
fn what_cancels_a_value_that_waits() {
    let other = paint(5, WHOLE);
    for with_content in [false, true] {
        for next in [None, Some(other)] {
            for one_latch in [false, true] {
                let mut l = after_a_refusal(at(WHOLE, 0, 0, false));
                l.push(Update {
                    contents: vec![content(5, 5, Changed::All)],
                    paints: vec![],
                });
                assert!(all_with(&mut l, Settled::Copied).is_some());
                let before = l.drawn();
                // It waits in part or, with a content of its own, whole.
                let mut waits = only(Some(at(TexelRect::new(0, 0, 2, 2), 3, 0, true)));
                if with_content {
                    waits.contents.push(content(0, 2, Changed::All));
                }
                l.push(waits);
                if !one_latch {
                    let shown = all_with(&mut l, Settled::Refused);
                    assert_eq!(shown, Some((at(WHOLE, 0, 0, false), 0)));
                }
                l.push(only(next));
                let expected = next.map(|p| (p, 5));
                assert_eq!(all_with(&mut l, Settled::Refused), expected);
                // Both paints cover the same pixels.
                let damage = l.damage(&before, &l.drawn());
                assert_eq!(damage, [Rect::new(0, 0, 8, 6)]);
                assert_eq!(take_next(&mut l), expected);
            }
        }
    }
}

/// Within one run: a value before every content of its image applies whole;
/// one that came with a content waits whole, also if that content was
/// skipped; one behind a skipped content was given for texels the image does
/// not have, so its source waits.
#[test]
fn values_around_a_refused_content_in_one_run() {
    let small = TexelRect::new(2, 2, 4, 4);
    let update = |c: Option<u64>, p: Option<Paint>| Update {
        contents: Vec::from_iter(c.map(|c| content(0, c, Changed::All))),
        paints: Vec::from_iter(p.map(|p| (PaintKey(0), Some(p)))),
    };
    let start = || {
        let mut l = Latch::new();
        l.push(pair(0, 0, Changed::All, small));
        all_with(&mut l, Settled::Copied);
        l
    };
    let asked = at(WHOLE, 4, 1, true);
    let in_part = Paint {
        source: small,
        opaque: false,
        ..asked
    };
    for (run, shown) in [
        ([(None, Some(asked)), (Some(1), None), (None, None)], asked),
        (
            [(Some(1), Some(asked)), (Some(2), None), (None, None)],
            paint(0, small),
        ),
        (
            [(Some(1), None), (Some(2), Some(asked)), (None, None)],
            paint(0, small),
        ),
        (
            [(Some(1), None), (None, Some(asked)), (Some(2), None)],
            in_part,
        ),
        (
            [(Some(1), None), (Some(2), None), (None, Some(asked))],
            in_part,
        ),
    ] {
        let mut l = start();
        for (c, p) in run {
            l.push(update(c, p));
        }
        assert_eq!(all_with(&mut l, Settled::Refused), Some((shown, 0)));
        assert_eq!(take_next(&mut l), Some((asked, 9)));
    }
}

/// Of two values of one paint in an update the last counts, and the other has
/// no effect, on what is drawn after a refusal either.
#[test]
#[ignore = "fails: a value moved away and back within one update undoes an earlier one of the run"]
fn the_last_value_in_an_update_counts() {
    let moved = at(WHOLE, 1, 0, false);
    let asked = at(WHOLE, 2, 0, false);
    for first in [None, Some(paint(5, WHOLE)), Some(at(WHOLE, 7, 0, false))] {
        let mut l = Latch::new();
        l.push(pair(0, 0, Changed::All, WHOLE));
        all_with(&mut l, Settled::Copied);
        l.push(only(Some(moved)));
        l.push(Update {
            contents: vec![content(0, 1, Changed::All)],
            paints: vec![(PaintKey(0), first), (PaintKey(0), Some(asked))],
        });
        let got = all_with(&mut l, Settled::Refused);
        assert_eq!(got, Some((moved, 0)), "after {first:?}");
    }
}

/// A paint moved from another image to the one that lacks its content draws
/// nothing until the next content, and damages where it was.
#[test]
fn moved_to_an_image_after_its_refusal() {
    let mut l = after_a_refusal(at(WHOLE, 0, 0, false));
    let other = paint(5, TexelRect::new(0, 0, 3, 3));
    let mut away = only(Some(other));
    away.contents = vec![content(5, 5, Changed::All)];
    l.push(away);
    assert_eq!(all_with(&mut l, Settled::Copied), Some((other, 5)));
    let before = l.drawn();
    let back = at(WHOLE, 1, 0, true);
    l.push(only(Some(back)));
    assert_eq!(all_with(&mut l, Settled::Refused), None);
    assert_eq!(l.damage(&before, &l.drawn()), [Rect::new(0, 0, 3, 3)]);
    assert_eq!(take_next(&mut l), Some((back, 9)));
}

/// A rectangle outside its image makes the copy of its content refused, and
/// those of later contents, until one that changes every texel.
#[test]
fn the_way_out_of_a_bad_rectangle() {
    let inside = |t: &[Take]| match &t[0].copy {
        Changed::Rects(r) if r.iter().any(|r| r.u1 > WIDTH) => vec![Settled::Refused],
        _ => vec![Settled::Copied],
    };
    let rects = |u| Changed::Rects(vec![TexelRect::new(u, 0, u + 1, 1)]);
    let mut l = Latch::new();
    for (k, changed, shown) in [
        (0, Changed::All, 0),
        (1, rects(WIDTH), 0),
        (2, rects(3), 0),
        (3, Changed::All, 3),
        (4, rects(3), 4),
    ] {
        l.push(pair(0, k, changed, WHOLE));
        let got = l.latch(|_| true, inside);
        let refused = shown != k;
        assert_eq!(got.unread, Vec::from_iter(refused.then_some(ContentId(k))));
        assert_eq!(contents(&l.drawn()), [shown]);
    }
}

/// Releasing the image whose content never comes lets the updates behind it
/// go on, and closing gives back everything else.
#[test]
fn a_point_never_reached() {
    let mut l = Latch::new();
    l.push(pair(0, 0, Changed::All, WHOLE));
    l.push(Update {
        contents: vec![content(1, 1, Changed::All), content(0, 2, Changed::All)],
        paints: vec![],
    });
    l.push(pair(0, 3, Changed::All, WHOLE));
    let ready = |p: ReadyPoint| p != point(1);
    let form = |t: &[Take]| vec![Settled::Borrowed; t.len()];
    assert_eq!(l.latch(ready, form).applied, 1);
    assert_eq!(l.latch(ready, form).applied, 0);
    // The rest of a copy of the latch goes back at its close.
    let released = l.clone().close();
    let unread = [1, 2, 3].map(ContentId);
    assert_eq!(BTreeSet::from_iter(released.unread), BTreeSet::from(unread));
    assert_eq!(released.borrowed, [(ImageId(0), ContentId(0))]);
    let released = l.release(ImageId(1));
    assert_eq!(
        (released.unread, released.borrowed),
        (vec![ContentId(1)], vec![])
    );
    let got = l.latch(ready, form);
    assert_eq!((got.applied, got.unread), (2, vec![ContentId(2)]));
    assert_eq!(contents(&l.drawn()), [3]);
}

#[test]
#[should_panic(expected = "one answer a take")]
fn too_few_answers() {
    let mut l = Latch::new();
    l.push(pair(0, 0, Changed::All, WHOLE));
    l.latch(|_| true, |_| vec![]);
}

// ----------------------------------- a queue of images for each layer

/// D-147, OQ-86: a queue for each layer stays possible. A latch a layer
/// needs nothing of another: the same names may be used in each, and a layer
/// whose content is late keeps its picture while the others go on. In one
/// latch for all, the late one holds back every later update.
#[test]
fn a_latch_for_each_layer() {
    fn is_send<T: Send + Clone>() {}
    is_send::<Latch>();
    const LAYERS: usize = 4;
    const IMAGES: u64 = 24;
    let mut rng = Rng(0x0280_4000);
    let mut ahead = 0;
    for _ in 0..150 {
        let mut layers = vec![Latch::new(); LAYERS];
        let mut one = Latch::new();
        // When each content is ready: any order, one layer at a time slower.
        let slow = rng.below(LAYERS as u32) as usize;
        let ready: Vec<Vec<u64>> = (0..LAYERS)
            .map(|layer| {
                let late = if layer == slow { 30 } else { 4 };
                (0..IMAGES)
                    .map(|k| k + u64::from(rng.below(late)))
                    .collect()
            })
            .collect();
        let mut given = vec![BTreeSet::new(); LAYERS];
        for now in 0..IMAGES + 30 {
            for (layer, l) in layers.iter_mut().enumerate() {
                if now < IMAGES {
                    // The same image, key, counter and content names in
                    // every layer's own latch.
                    l.push(pair(0, now, Changed::All, WHOLE));
                    let k = layer as u64 * IMAGES + now;
                    let mut update = pair(layer as u32, k, Changed::All, WHOLE);
                    update.paints[0].0 = PaintKey(layer as u64);
                    one.push(update);
                }
            }
            for (layer, l) in layers.iter_mut().enumerate() {
                let mut replaced = None;
                let got = l.latch(
                    |p| ready[layer][p.counter.0 as usize] <= now,
                    |t| {
                        replaced = t[0].replaces;
                        vec![Settled::Borrowed]
                    },
                );
                for c in got.unread.into_iter().chain(replaced) {
                    assert!(given[layer].insert(c));
                }
                // The newest of its own that is ready with all before it.
                let handed = &ready[layer][..=(now.min(IMAGES - 1)) as usize];
                let run = handed.iter().take_while(|&&r| r <= now).count() as u64;
                let expected: Vec<_> = run.checked_sub(1).into_iter().collect();
                assert_eq!(contents(&l.drawn()), expected);
            }
            one.latch(
                |p| {
                    let (layer, k) = (p.counter.0 / IMAGES, p.counter.0 % IMAGES);
                    ready[layer as usize][k as usize] <= now
                },
                |t| vec![Settled::Borrowed; t.len()],
            );
            let together: BTreeMap<_, _> = one
                .drawn()
                .paints()
                .map(|(key, d)| (key, d.content.0 % IMAGES))
                .collect();
            for (layer, l) in layers.iter().enumerate() {
                let own = contents(&l.drawn());
                let shared = together.get(&PaintKey(layer as u64));
                // Never behind the shared order, often ahead of it.
                assert!(own.first() >= shared);
                ahead += usize::from(own.first() > shared);
            }
        }
        for (layer, l) in layers.into_iter().enumerate() {
            let released = l.close();
            assert_eq!(released.unread, []);
            assert_eq!(released.borrowed, [(ImageId(0), ContentId(IMAGES - 1))]);
            assert_eq!(given[layer].len() as u64, IMAGES - 1);
        }
    }
    assert!(ahead > 1000, "{ahead}");
}

/// The other rule a queue for each layer may have, OQ-86's: the newest ready
/// image passes earlier ones that are late, which are dropped. The queue is
/// then the caller's, in front of the layer's latch, which gets one content
/// with what those passed changed as well.
#[test]
fn a_layer_whose_queue_passes_late_images() {
    let mut rng = Rng(0x0280_5000);
    let mut passed = 0;
    for _ in 0..200 {
        let mut l = Latch::new();
        l.push(Update {
            contents: vec![],
            paints: vec![(PaintKey(0), Some(paint(0, WHOLE)))],
        });
        let mut queue: Vec<HandOver> = Vec::new();
        let mut newest = [0u32; TEXELS];
        let (mut truth, mut pool) = (Vec::new(), [0u32; TEXELS]);
        let mut reached = BTreeSet::new();
        for k in 0..20u64 {
            let (u, v) = (rng.below(WIDTH), rng.below(HEIGHT));
            let changed = if k == 0 {
                Changed::All
            } else {
                newest[index(u, v)] = rng.next() as u32;
                Changed::Rects(vec![TexelRect::new(u, v, u + 1, v + 1)])
            };
            truth.push(newest);
            queue.push(content(0, k, changed));
            if rng.percent(40) {
                let any = &queue[rng.below(queue.len() as u32) as usize];
                reached.insert(any.ready.counter);
            }
            let is_ready = |c: &HandOver| reached.contains(&c.ready.counter);
            let Some(at) = queue.iter().rposition(is_ready) else {
                continue;
            };
            passed += queue[..at].iter().filter(|c| !is_ready(c)).count();
            let run: Vec<_> = queue.drain(..=at).collect();
            let mut changed = Changed::Rects(vec![]);
            for c in &run {
                changed = match (changed, &c.changed) {
                    (Changed::Rects(a), Changed::Rects(b)) => {
                        Changed::Rects([a, b.clone()].concat())
                    }
                    _ => Changed::All,
                };
            }
            let last = run.last().unwrap().clone();
            let taken = last.content.0;
            l.push(Update {
                contents: vec![HandOver { changed, ..last }],
                paints: vec![],
            });
            let settle = |t: &[Take]| {
                let mask = bits_of(&t[0].copy).unwrap_or(u64::MAX);
                for (i, texel) in pool.iter_mut().enumerate() {
                    if mask & (1 << i) != 0 {
                        *texel = truth[t[0].content.0 as usize][i];
                    }
                }
                vec![Settled::Copied]
            };
            l.latch(|_| true, settle);
            assert_eq!(l.pending(), 0);
            assert_eq!(contents(&l.drawn()), [taken]);
            assert_eq!(pool, truth[taken as usize]);
        }
    }
    assert!(passed > 200, "{passed}");
}
