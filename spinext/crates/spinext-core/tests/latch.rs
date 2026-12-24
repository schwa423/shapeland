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
        }
    }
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
    released: usize,
}

/// A latch, the producers behind it, the renderer in front of it and what
/// each should be.
struct World {
    rng: Rng,
    /// Whether paints seldom change and images are seldom released, so that
    /// the slower target falls far behind in content alone.
    steady: bool,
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
            match self.rng.below(6) {
                0 => p.opaque = !p.opaque,
                1 => p.ax += 1,
                2 => p.m = (p.m + 1) % 3,
                3 => p.image = self.any_image(),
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
        for _ in 0..[1, 1, 1, 2, 3, 0][self.rng.below(6) as usize] {
            update.contents.push(self.hand_over());
        }
        let often = if self.steady { 3 } else { 25 };
        if self.rng.percent(often) || self.seen.latches == 0 {
            for _ in 0..1 + self.rng.below(3) {
                update.paints.push(self.paint_change());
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
        for update in self.waiting.drain(..run) {
            for c in update.contents {
                let image = self.images.get_mut(&c.image).unwrap();
                image.unshown = union(image.unshown, bits_of(&c.changed));
                image.uncopied = union(image.uncopied, bits_of(&c.changed));
                unread.extend(takes.insert(c.image, c.content));
            }
            for (key, paint) in update.paints {
                match paint {
                    Some(p) => self.wanted.insert(key, p),
                    None => self.wanted.remove(&key),
                };
            }
        }
        self.seen.skipped += unread.len();

        // The latch itself. The answers are drawn before it, one an image.
        let answers: Vec<Settled> = takes
            .keys()
            .map(|image| match self.rng.below(100) {
                0..12 => Settled::Refused,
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

        // A paint keeps what it shows while its image lacks the content the
        // new value came with.
        for key in (0..5).map(PaintKey) {
            let wanted = self.wanted.get(&key).copied();
            let shown = self.paints.get(&key).copied();
            let next = match wanted {
                Some(p) if self.images.get(&p.image).is_some_and(|i| i.refused) => {
                    self.seen.paints_held_back += usize::from(shown != wanted);
                    shown.filter(|q| q.image == p.image)
                }
                _ => wanted,
            };
            match next {
                Some(p) => self.paints.insert(key, p),
                None => self.paints.remove(&key),
            };
        }
        self.check_waiting();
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
        let got: Vec<_> = drawn
            .paints()
            .map(|(key, d)| (key, d.paint, d.content, d.borrowed))
            .collect();
        let expected: Vec<_> = uses
            .iter()
            .map(|(&key, u)| (key, u.paint, u.content, u.borrowed))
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
