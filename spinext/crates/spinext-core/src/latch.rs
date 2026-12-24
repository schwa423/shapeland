// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The latch of images from outside (design/028, sections 2 and 4): which
//! contents of a producer's images a frame shows, what is to be copied for
//! them, and which pixels they change.
//!
//! A producer's texels are a *content*, complete at a [`ReadyPoint`]. The
//! layer above hands contents over in [`Update`]s and, when it fixes what a
//! frame shows, calls [`Latch::latch`]: the longest run of updates from the
//! oldest whose contents are all ready is applied, and of each image the
//! newest content in that run is taken. Nothing here waits, and nothing is
//! decided before that call, so it can be made as late as the frame allows,
//! and made again if no frame was committed since.
//!
//! One [`Latch`] is one order of updates: a session's. Another session's
//! late content is in another latch and holds nothing back in this one.
//!
//! What a frame then draws is a value, [`Drawn`]. The caller keeps, for each
//! target, the one of the last frame committed to it; [`Latch::damage`] is
//! the difference of two. A frame refused or abandoned is one whose `Drawn`
//! is dropped, and so clears nothing.
//!
//! No type of a renderer or of a platform is here: a counter, a content and
//! a paint are numbers the caller gives.

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec;
use alloc::vec::Vec;
use core::mem;

use crate::frame::Rect;
use crate::image::{ImageId, Paint, TexelRect};
use crate::limits::MAX_DAMAGE_RECTS;

/// The versions of an image whose changed rectangles are kept (design/028,
/// section 4). Uses further apart than this differ everywhere.
pub const VERSIONS_KEPT: usize = 8;

/// The rectangles a [`Changed`] holds before it becomes [`Changed::All`]:
/// a bound on the work a producer can ask for. Chosen, not measured.
pub const MAX_CHANGED_RECTS: usize = 256;

/// A counter that only rises, as the caller names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CounterId(pub u64);

/// The point at which a content is complete: a counter and a value. A fence
/// that fires once is a counter of its own at value 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReadyPoint {
    /// The counter.
    pub counter: CounterId,
    /// The value that it reaches.
    pub value: u64,
}

impl ReadyPoint {
    /// Whether the point is reached once its counter reads `count`.
    pub const fn is_reached(self, count: u64) -> bool {
        count >= self.value
    }
}

/// One content of one image, as the caller names it: a number it gives to
/// one hand-over only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentId(pub u64);

/// A paint that shows an image, as the caller names it: the same number for
/// the same paint from one update to the next, whatever its instance's
/// index in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaintKey(pub u64);

/// The texels in which a content differs from the one it is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Changed {
    /// Any texel may differ.
    All,
    /// No texel outside these rectangles differs. An empty rectangle holds
    /// no texel.
    Rects(Vec<TexelRect>),
}

impl Changed {
    const NONE: Self = Self::Rects(Vec::new());

    /// Adds the texels of `more`. The rectangles held share no texel, as a
    /// copy asks, and every edge of theirs is an edge of one added, so they
    /// are aligned for a coverage image if those were.
    fn add(&mut self, more: &Self) {
        if let (Self::Rects(held), Self::Rects(more)) = (&mut *self, more) {
            for &rect in more {
                let mut parts = vec![rect];
                parts.retain(|r| !is_empty(*r));
                for &cut in held.iter() {
                    parts = parts.into_iter().flat_map(|r| outside(r, cut)).collect();
                }
                held.append(&mut parts);
                if held.len() > MAX_CHANGED_RECTS {
                    break;
                }
            }
            if held.len() <= MAX_CHANGED_RECTS {
                return;
            }
        }
        *self = Self::All;
    }
}

const fn is_empty(r: TexelRect) -> bool {
    r.u0 >= r.u1 || r.v0 >= r.v1
}

/// The parts of `r`, which is not empty, outside `cut`, none of them empty.
fn outside(r: TexelRect, cut: TexelRect) -> impl Iterator<Item = TexelRect> {
    const NONE: TexelRect = TexelRect::new(0, 0, 0, 0);
    let (u0, u1) = (cut.u0.max(r.u0), cut.u1.min(r.u1));
    let (v0, v1) = (cut.v0.max(r.v0), cut.v1.min(r.v1));
    let parts = if u0 >= u1 || v0 >= v1 {
        [r, NONE, NONE, NONE]
    } else {
        [
            TexelRect::new(r.u0, r.v0, r.u1, v0),
            TexelRect::new(r.u0, v0, u0, v1),
            TexelRect::new(u1, v0, r.u1, v1),
            TexelRect::new(r.u0, v1, r.u1, r.v1),
        ]
    };
    parts.into_iter().filter(|p| !is_empty(*p))
}

/// The statement that a content of an image is complete at a point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandOver {
    /// The image, as the layer above names it: an image of the renderer's
    /// that contents are copied into, or, for an image read in place, a name
    /// that its producer's several textures share. A name is not used again
    /// after [`Latch::release`].
    pub image: ImageId,
    /// The content.
    pub content: ContentId,
    /// When it is complete.
    pub ready: ReadyPoint,
    /// Where it differs from the image's hand-over before this one, whether
    /// that one was shown or not. It is trusted: a texel left out shows its
    /// old value.
    pub changed: Changed,
}

/// What the layer above applies together: all of it, or none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Update {
    /// The contents handed over. Of two of one image the later is newer.
    pub contents: Vec<HandOver>,
    /// The paints that change, each with its new value, or `None` for one
    /// that is gone; the last value of a key counts. `Paint::image` is the
    /// image as [`HandOver::image`] names it. `Paint::instance` is not read.
    pub paints: Vec<(PaintKey, Option<Paint>)>,
}

/// A content that a latch takes: the caller has it copied, or borrows its
/// texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Take {
    /// The image.
    pub image: ImageId,
    /// The content.
    pub content: ContentId,
    /// The content of the image that is borrowed until this one takes its
    /// place. The caller gives it back in the same call, unless it answers
    /// [`Settled::Refused`].
    pub replaces: Option<ContentId>,
    /// What to copy, if it is copied: where it differs from the content of
    /// the image last copied, in rectangles that share no texel. With none,
    /// nothing is read and its done value is zero.
    pub copy: Changed,
}

/// What the caller did with a [`Take`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Settled {
    /// [`Take::copy`] is copied into the image. The content goes back to its
    /// producer with the copy's done value.
    Copied,
    /// Its texture is borrowed. The content goes back when another replaces
    /// it ([`Take::replaces`]) or at [`Latch::release`].
    Borrowed,
    /// Neither, since the renderer refused it. The image keeps the content
    /// it has, and the paints of the run that show the image wait for its
    /// next content.
    ///
    /// The refused content's rectangles stay in the next [`Take::copy`],
    /// since the image still lacks them. If one of them was the reason, the
    /// next copy is refused too: the caller gets out of it by handing over
    /// the next content with [`Changed::All`], which takes their place.
    Refused,
}

/// What [`Latch::latch`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Latched {
    /// How many updates were applied.
    pub applied: usize,
    /// The contents skipped or refused. Nothing read them: they go back to
    /// their producers with done value zero.
    pub unread: Vec<ContentId>,
}

/// The contents that an image or a latch still had when it was released.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Released {
    /// Contents never taken: they go back with done value zero.
    pub unread: Vec<ContentId>,
    /// Contents that are borrowed, with their images: the caller gives each
    /// texture back to the renderer, which says its done value.
    pub borrowed: Vec<(ImageId, ContentId)>,
}

/// The content an image has.
#[derive(Clone, Copy, Debug)]
struct Shown {
    content: ContentId,
    borrowed: bool,
}

#[derive(Clone, Debug)]
struct Image {
    /// `None` until the first content is taken.
    shown: Option<Shown>,
    /// The contents taken so far.
    version: u64,
    /// What each of the last [`VERSIONS_KEPT`] versions changed, the newest
    /// last.
    record: VecDeque<Changed>,
    /// The union of the changes handed over since the content shown.
    unshown: Changed,
    /// The same since the content last copied.
    uncopied: Changed,
    /// Whether the newest content that was to be taken was refused.
    refused: bool,
}

impl Image {
    fn new() -> Self {
        Self {
            shown: None,
            version: 0,
            record: VecDeque::new(),
            unshown: Changed::NONE,
            // The first content is copied whole.
            uncopied: Changed::All,
            refused: false,
        }
    }

    fn borrowed(&self) -> Option<ContentId> {
        self.shown.filter(|s| s.borrowed).map(|s| s.content)
    }

    fn show(&mut self, content: ContentId, borrowed: bool) {
        self.shown = Some(Shown { content, borrowed });
        self.refused = false;
        self.version += 1;
        let changed = mem::replace(&mut self.unshown, Changed::NONE);
        self.record.push_back(changed);
        if self.record.len() > VERSIONS_KEPT {
            self.record.pop_front();
        }
    }

    /// What the versions after `a`, up to `b`, changed; `None` past the
    /// record.
    fn changes(&self, a: u64, b: u64) -> Option<impl Iterator<Item = &Changed>> {
        let first = self.version - self.record.len() as u64;
        let from = usize::try_from(a.checked_sub(first)?).ok()?;
        let count = usize::try_from(b.checked_sub(a)?).ok()?;
        Some(self.record.iter().skip(from).take(count))
    }
}

/// A paint as a frame draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawnPaint {
    /// The paint, as the update gave it: for a content that is borrowed,
    /// the caller puts the borrowed texture's id in the place of its image.
    pub paint: Paint,
    /// The content it shows.
    pub content: ContentId,
    /// Whether the content is borrowed, and not in the image itself.
    pub borrowed: bool,
    /// The image's version.
    version: u64,
}

/// What a frame draws of a latch's images. The default draws none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    paints: BTreeMap<PaintKey, DrawnPaint>,
}

impl Drawn {
    /// The paints, in ascending key.
    pub fn paints(&self) -> impl Iterator<Item = (PaintKey, &DrawnPaint)> {
        self.paints.iter().map(|(&key, paint)| (key, paint))
    }
}

/// The updates of one session that wait, and what its images show.
#[derive(Clone, Debug, Default)]
pub struct Latch {
    /// Oldest first.
    pending: VecDeque<Update>,
    images: BTreeMap<ImageId, Image>,
    paints: BTreeMap<PaintKey, Paint>,
    /// The new values of paints whose image refused the content they came
    /// with: they take effect with the image's next content.
    withheld: BTreeMap<PaintKey, Paint>,
}

impl Latch {
    /// A latch with no update and no image.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an update behind those that wait.
    pub fn push(&mut self, update: Update) {
        self.pending.push_back(update);
    }

    /// How many updates wait. The layer above bounds it.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// The ready points of the updates that wait, oldest first: what the
    /// layer above watches while no frame is drawn.
    pub fn waits_for(&self) -> impl Iterator<Item = ReadyPoint> {
        self.pending
            .iter()
            .flat_map(|u| u.contents.iter().map(|c| c.ready))
    }

    /// Fixes what the next frame shows. Applies the longest run of updates,
    /// from the oldest, whose contents are all ready by `reached`; each
    /// paint ends at its last value in the run.
    ///
    /// `settle` gets the newest content in the run of each image, in
    /// ascending image, and does with each what it answers, one answer a
    /// take in the same order. It is not called when there is none.
    ///
    /// # Panics
    ///
    /// If `settle` answers for more or fewer.
    pub fn latch(
        &mut self,
        mut reached: impl FnMut(ReadyPoint) -> bool,
        settle: impl FnOnce(&[Take]) -> Vec<Settled>,
    ) -> Latched {
        let ready = |u: &&Update| u.contents.iter().all(|c| reached(c.ready));
        let applied = self.pending.iter().take_while(ready).count();
        let mut unread = Vec::new();
        let mut newest: BTreeMap<ImageId, ContentId> = BTreeMap::new();
        let mut paints: BTreeMap<PaintKey, Option<Paint>> = mem::take(&mut self.withheld)
            .into_iter()
            .map(|(key, paint)| (key, Some(paint)))
            .collect();
        for update in self.pending.drain(..applied) {
            for c in update.contents {
                let image = self.images.entry(c.image).or_insert_with(Image::new);
                image.unshown.add(&c.changed);
                image.uncopied.add(&c.changed);
                unread.extend(newest.insert(c.image, c.content));
            }
            paints.extend(update.paints);
        }

        let takes: Vec<Take> = newest
            .into_iter()
            .map(|(image, content)| Take {
                image,
                content,
                replaces: self.images[&image].borrowed(),
                copy: self.images[&image].uncopied.clone(),
            })
            .collect();
        let settled = if takes.is_empty() {
            Vec::new()
        } else {
            settle(&takes)
        };
        assert_eq!(settled.len(), takes.len(), "one answer a take");
        for (take, settled) in takes.iter().zip(settled) {
            let image = self.images.get_mut(&take.image).expect("made above");
            match settled {
                Settled::Copied => {
                    image.uncopied = Changed::NONE;
                    image.show(take.content, false);
                }
                Settled::Borrowed => image.show(take.content, true),
                Settled::Refused => {
                    image.refused = true;
                    unread.push(take.content);
                }
            }
        }

        for (key, paint) in paints {
            match paint {
                Some(p) if self.images.get(&p.image).is_some_and(|i| i.refused) => {
                    // Until then the paint shows the image as before, or
                    // nothing if it showed another.
                    if self.paints.get(&key).is_some_and(|q| q.image != p.image) {
                        self.paints.remove(&key);
                    }
                    self.withheld.insert(key, p);
                }
                Some(p) => {
                    self.paints.insert(key, p);
                }
                None => {
                    self.paints.remove(&key);
                }
            }
        }
        Latched { applied, unread }
    }

    /// What a frame draws of the images now. A paint of an image that has no
    /// content yet is left out.
    pub fn drawn(&self) -> Drawn {
        let shown = self.paints.iter().filter_map(|(&key, &paint)| {
            let image = self.images.get(&paint.image)?;
            let shown = image.shown?;
            let drawn = DrawnPaint {
                paint,
                content: shown.content,
                borrowed: shown.borrowed,
                version: image.version,
            };
            Some((key, drawn))
        });
        Drawn {
            paints: shown.collect(),
        }
    }

    /// The pixels in which a frame that draws `now` can differ, by this
    /// latch's images, from the one that drew `before`; both are this
    /// latch's [`Latch::drawn`], `before` no newer than `now`.
    ///
    /// A paint that changed in its content alone gives the pixels that read
    /// a changed texel; one that changed otherwise, or by more versions than
    /// are kept, both its footprints. A paint's place among the instances is
    /// not known here, nor what it changes. The rectangles may overlap and
    /// reach beyond the surface; were there more than [`MAX_DAMAGE_RECTS`],
    /// the one that holds them all is given.
    pub fn damage(&self, before: &Drawn, now: &Drawn) -> Vec<Rect> {
        let mut out = Vec::new();
        let keys: BTreeSet<_> = before.paints.keys().chain(now.paints.keys()).collect();
        for key in keys {
            let (old, new) = (before.paints.get(key), now.paints.get(key));
            let changes = old.zip(new).and_then(|(a, b)| self.changes(a, b));
            if let (Some(rects), Some(b)) = (changes, new) {
                out.extend(rects.iter().filter_map(|&r| b.paint.pixels_reading(r)));
            } else {
                let footprint =
                    |d: Option<&DrawnPaint>| d.and_then(|d| d.paint.pixels_reading(d.paint.source));
                let (a, b) = (footprint(old), footprint(new));
                out.extend(a);
                if a != b {
                    out.extend(b);
                }
            }
        }
        if out.len() > MAX_DAMAGE_RECTS {
            let all = out.into_iter().reduce(|a, b| {
                Rect::new(
                    a.x0.min(b.x0),
                    a.y0.min(b.y0),
                    a.x1.max(b.x1),
                    a.y1.max(b.y1),
                )
            });
            out = all.into_iter().collect();
        }
        out
    }

    /// The changed texels between two uses that differ in their content
    /// alone; `None` for others, and where any texel may have changed.
    fn changes(&self, a: &DrawnPaint, b: &DrawnPaint) -> Option<Vec<TexelRect>> {
        let instance = a.paint.instance;
        if a.paint
            != (Paint {
                instance,
                ..b.paint
            })
        {
            return None;
        }
        if a.version == b.version {
            return Some(Vec::new());
        }
        let mut rects = Vec::new();
        for changed in self
            .images
            .get(&b.paint.image)?
            .changes(a.version, b.version)?
        {
            match changed {
                Changed::All => return None,
                Changed::Rects(r) => rects.extend_from_slice(r),
            }
        }
        Some(rects)
    }

    /// Forgets `image`, its paints, and its contents in the updates that
    /// wait, which it then no longer holds back.
    pub fn release(&mut self, image: ImageId) -> Released {
        let mut unread = Vec::new();
        for update in &mut self.pending {
            update.contents.retain(|c| {
                if c.image == image {
                    unread.push(c.content);
                }
                c.image != image
            });
        }
        self.paints.retain(|_, p| p.image != image);
        self.withheld.retain(|_, p| p.image != image);
        let content = self.images.remove(&image).and_then(|i| i.borrowed());
        Released {
            unread,
            borrowed: content.map(|c| (image, c)).into_iter().collect(),
        }
    }

    /// Ends the session: every content that is still here.
    pub fn close(self) -> Released {
        let contents = self.pending.into_iter().flat_map(|u| u.contents);
        let images = self.images.into_iter();
        Released {
            unread: contents.map(|c| c.content).collect(),
            borrowed: images
                .filter_map(|(id, i)| Some((id, i.borrowed()?)))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: ImageId = ImageId(4);
    const KEY: PaintKey = PaintKey(1);

    fn rect(u0: u32, u1: u32) -> TexelRect {
        TexelRect::new(u0, 0, u1, 1)
    }

    /// Row 0 of texels [0, `width`) of the image, texel (u, 0) at pixel
    /// (u, 0).
    fn paint(width: u32) -> Paint {
        Paint {
            instance: 0,
            image: IMAGE,
            source: rect(0, width),
            ax: 0,
            ay: 0,
            m: 0,
            opaque: false,
        }
    }

    /// Content `n` of the image, ready when counter `n` reads 1, with `rect`
    /// changed.
    fn hand(n: u64, rect: TexelRect) -> HandOver {
        HandOver {
            image: IMAGE,
            content: ContentId(n),
            ready: ReadyPoint {
                counter: CounterId(n),
                value: 1,
            },
            changed: Changed::Rects(vec![rect]),
        }
    }

    fn update(contents: Vec<HandOver>, width: Option<u32>) -> Update {
        let paints = width.map(|w| (KEY, Some(paint(w))));
        Update {
            contents,
            paints: paints.into_iter().collect(),
        }
    }

    /// Latches with the contents `ready` complete, answering `how` to every
    /// take, and returns the takes too.
    fn latch(l: &mut Latch, ready: &[u64], how: Settled) -> (Latched, Vec<Take>) {
        let mut seen = Vec::new();
        let latched = l.latch(
            |p| p.is_reached(ready.contains(&p.counter.0).into()),
            |takes| {
                seen = takes.to_vec();
                vec![how; takes.len()]
            },
        );
        (latched, seen)
    }

    fn content(l: &Latch) -> Option<u64> {
        l.drawn().paints().next().map(|(_, d)| d.content.0)
    }

    fn ids(ids: &[u64]) -> Vec<ContentId> {
        ids.iter().map(|&n| ContentId(n)).collect()
    }

    /// The table of design/028's Summary, both forms, with an update of
    /// texels 2 and 3 and no frame at latches 2 and 3.
    ///
    /// Mutations: a ready content taken past a late one; the skipped one
    /// not given back; the last content's rectangles alone copied; the
    /// first content not copied whole.
    #[test]
    fn a_late_content_holds_back_the_next() {
        for how in [Settled::Copied, Settled::Borrowed] {
            let mut l = Latch::new();
            l.push(update(vec![hand(1, rect(0, 1))], Some(8)));
            l.push(update(vec![hand(2, rect(2, 4))], None));
            l.push(update(vec![hand(3, rect(3, 6))], None));

            let (latched, takes) = latch(&mut l, &[1], how);
            assert_eq!((latched.applied, latched.unread), (1, vec![]));
            assert_eq!((takes.len(), &takes[0].copy), (1, &Changed::All));
            assert_eq!(takes[0].replaces, None);
            let before = l.drawn();
            assert_eq!(
                l.damage(&Drawn::default(), &before),
                [Rect::new(0, 0, 8, 1)]
            );

            for ready in [&[1][..], &[1, 3]] {
                let (latched, takes) = latch(&mut l, ready, how);
                assert_eq!((latched, takes), (Latched::default(), vec![]));
                assert_eq!(content(&l), Some(1));
                assert_eq!(l.damage(&before, &l.drawn()), []);
            }
            assert_eq!(
                l.waits_for().map(|p| p.counter.0).collect::<Vec<_>>(),
                [2, 3]
            );

            let (latched, takes) = latch(&mut l, &[1, 2, 3], how);
            assert_eq!((latched.applied, latched.unread), (2, ids(&[2])));
            assert_eq!(takes[0].content, ContentId(3));
            let together = Changed::Rects(vec![rect(2, 4), rect(4, 6)]);
            if how == Settled::Copied {
                assert_eq!((takes[0].replaces, &takes[0].copy), (None, &together));
            } else {
                // Nothing was copied yet.
                let old = Some(ContentId(1));
                assert_eq!((takes[0].replaces, &takes[0].copy), (old, &Changed::All));
            }
            assert_eq!(content(&l), Some(3));
            let damage = [Rect::new(2, 0, 4, 1), Rect::new(4, 0, 6, 1)];
            assert_eq!(l.damage(&before, &l.drawn()), damage);

            let borrowed = (how == Settled::Borrowed).then_some((IMAGE, ContentId(3)));
            let released = l.close();
            assert_eq!(released.unread, []);
            assert_eq!(released.borrowed, Vec::from_iter(borrowed));
        }
    }

    /// A refused content goes back unread; its image keeps its content and
    /// its paints until the next, whose copy and damage hold the refused
    /// one's rectangles too.
    ///
    /// Mutations: the paint applied without its content; the paint lost;
    /// either union cleared by the refusal.
    #[test]
    fn a_refused_content_changes_nothing() {
        let mut l = Latch::new();
        l.push(update(vec![hand(1, rect(0, 1))], Some(4)));
        latch(&mut l, &[1], Settled::Copied);
        let before = l.drawn();

        l.push(update(vec![hand(2, rect(1, 2))], Some(8)));
        let (latched, _) = latch(&mut l, &[2], Settled::Refused);
        assert_eq!((latched.applied, latched.unread), (1, ids(&[2])));
        assert_eq!(l.drawn(), before);

        // A change of the paint alone still waits for a content.
        l.push(update(vec![], Some(9)));
        latch(&mut l, &[], Settled::Copied);
        assert_eq!(l.drawn(), before);

        l.push(update(vec![hand(3, rect(3, 4))], None));
        let (_, takes) = latch(&mut l, &[3], Settled::Copied);
        let together = Changed::Rects(vec![rect(1, 2), rect(3, 4)]);
        assert_eq!(takes[0].copy, together);
        let now = l.drawn();
        assert_eq!(now.paints().next().unwrap().1.paint, paint(9));
        let both = [Rect::new(0, 0, 4, 1), Rect::new(0, 0, 9, 1)];
        assert_eq!(l.damage(&before, &now), both);
    }

    /// Damage since a frame [`VERSIONS_KEPT`] versions ago is the
    /// rectangles', and one more back the footprint.
    ///
    /// Mutations: the record one shorter or longer than its bound; the
    /// oldest version's rectangles used for the wrong step.
    #[test]
    fn damage_past_the_record_is_the_footprint() {
        let mut l = Latch::new();
        l.push(update(vec![hand(0, rect(0, 1))], Some(32)));
        latch(&mut l, &[0], Settled::Copied);
        let mut frames = vec![l.drawn()];
        for n in 1..=VERSIONS_KEPT as u64 + 1 {
            l.push(update(vec![hand(n, rect(n as u32, n as u32 + 1))], None));
            latch(&mut l, &[n], Settled::Copied);
            frames.push(l.drawn());
        }
        let now = l.drawn();
        assert_eq!(l.damage(&frames[0], &now), [Rect::new(0, 0, 32, 1)]);
        let last = VERSIONS_KEPT as i32 + 1;
        for (k, frame) in frames.iter().enumerate().skip(1) {
            let expected: Vec<Rect> = (k as i32 + 1..=last)
                .map(|u| Rect::new(u, 0, u + 1, 1))
                .collect();
            assert_eq!(l.damage(frame, &now), expected, "from frame {k}");
        }
    }

    /// A union holds each texel once and no other, and is everything past
    /// its bound.
    ///
    /// Mutations: a part of the cut left out or kept twice; the bound left
    /// out.
    #[test]
    fn a_union_holds_each_texel_once() {
        let given = [
            TexelRect::new(2, 2, 6, 6),
            TexelRect::new(0, 4, 8, 5),
            TexelRect::new(4, 0, 5, 9),
            TexelRect::new(5, 5, 5, 9),
            TexelRect::new(1, 1, 7, 7),
        ];
        let holds = |r: &TexelRect, u, v| r.u0 <= u && u < r.u1 && r.v0 <= v && v < r.v1;
        let mut union = Changed::NONE;
        for (n, &r) in given.iter().enumerate() {
            union.add(&Changed::Rects(vec![r]));
            let Changed::Rects(parts) = &union else {
                panic!("few rectangles");
            };
            for (u, v) in (0..100).map(|i| (i % 10, i / 10)) {
                let expected = given[..=n].iter().any(|r| holds(r, u, v));
                let count = parts.iter().filter(|r| holds(r, u, v)).count();
                assert_eq!(count, usize::from(expected), "({u}, {v}) after {n}");
            }
        }
        let apart = |n: usize| (0..n as u32).map(|i| rect(2 * i, 2 * i + 1)).collect();
        let mut union = Changed::NONE;
        union.add(&Changed::Rects(apart(MAX_CHANGED_RECTS)));
        assert_eq!(union, Changed::Rects(apart(MAX_CHANGED_RECTS)));
        union.add(&Changed::Rects(vec![rect(1, 2)]));
        assert_eq!(union, Changed::All);
    }

    /// An image released gives back every content of its own and holds back
    /// no update.
    ///
    /// Mutations: its waiting contents kept; its borrowed content lost.
    #[test]
    fn a_released_image_gives_its_contents_back() {
        let mut l = Latch::new();
        l.push(update(vec![hand(1, rect(0, 1))], Some(4)));
        latch(&mut l, &[1], Settled::Borrowed);
        let before = l.drawn();
        let other = HandOver {
            image: ImageId(9),
            ..hand(3, rect(0, 1))
        };
        l.push(update(vec![hand(2, rect(0, 1)), other], None));
        let released = l.release(IMAGE);
        assert_eq!(released.unread, ids(&[2]));
        assert_eq!(released.borrowed, [(IMAGE, ContentId(1))]);
        assert_eq!(l.damage(&before, &l.drawn()), [Rect::new(0, 0, 4, 1)]);
        let (latched, takes) = latch(&mut l, &[3], Settled::Borrowed);
        assert_eq!((latched.applied, takes[0].content), (1, ContentId(3)));
        assert_eq!(l.close().borrowed, [(ImageId(9), ContentId(3))]);
    }
}
