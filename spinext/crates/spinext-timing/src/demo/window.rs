// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's window (design/013, "The view and the input", "Threads",
//! "Renderers and presentation", "The readout"), macOS only.
//!
//! The main thread runs the `winit` event loop: one window, not
//! resizable, with a `CAMetalLayer` as the `app` subcommand's (design/009,
//! "The window"), and forwards every input event over a channel; escape
//! or closing the window quits. A render thread owns the renderer
//! (`metal`, `simd` or `cpu`, with its rasters: [`super::frame::Stage`]),
//! the display link ([`crate::window::link`]) and the present
//! ([`crate::window::present`]). It applies the events at each display
//! update (and one step of spin) and renders only if something changed:
//! the frame ([`super::frame::build_frame_guarded`]: culling and
//! clipping against the guard rectangle); on `metal`,
//! `render_in_place`, `wait()` and the present of the renderer's target
//! buffer (seam H2); on `cpu` and `simd`, a render into a `Target` copied
//! into a shared buffer of the demo's, then the same present; then the
//! rasters the frame replaced are released. Keys `1` to `5`, `c`, `s`,
//! `m` and `t` switch scene, renderer and tile size; a scene or renderer
//! switch is a full redraw. A bench scene's file is read, checked and
//! parsed on the render thread the first time it is shown, the title
//! saying so; a missing or different file leaves the scene as it was,
//! with the message in the title. With nothing to render it pauses the
//! display link and waits for the next event. The window title carries
//! the readout, at most four times a second.
//!
//! A frame in which a command buffer of `metal` ended in error is not
//! presented, so the last picture stays; the renderer recovers and the next
//! display update draws everything again (design/030, section 2). After a
//! second failure within [`TOO_SOON`] nothing more is drawn until a
//! renderer key makes a new renderer.
//!
//! The scene `meadow` ([`crate::meadow`]) plays by itself: every display
//! update draws the frame of the time it is shown at, on whichever
//! renderer, from rasters of its own rather than the stage's. Space
//! stops and starts its time; it has no view to move. The scene `cards`
//! ([`crate::cards`]) plays in the same way; on a target that holds its last
//! frame it draws only what differs. Its shadows' images and its blurred
//! and glass panels are made by the passes of `spinext-effects`: on `metal`
//! the GPU's. Key `a` steps through its animations ([`crate::cards::show`]).
//! If asked, the title tells what its effects cost ([`crate::cards::cost`],
//! design/035); a frame nobody asks about is drawn without a word to it.
//!
//! The demo reads no other process's state and writes no file (D-41).

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLBuffer, MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};
use objc2_quartz_core::CAMetalLayer;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use spinext_core::{Frame, SurfaceSize, Target, TileSize};
use spinext_effects::{CpuPasses, Made, MetalPasses, Passes};
use spinext_metal::metal::{Buffer, Device};
use spinext_metal::renderer::testing::Hooks;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::{Window, WindowId};

use super::Effects;
use super::frame::{DemoRenderer, DemoScene, Preparation, Stage, load_scene, multiapp_scene};
use super::scenes::{self, KeyedScene, Source, stroke_level};
use super::view::{
    Command, Controller, FrameKind, Freedom, Input, Key, Readout, RendererKind, View, frame_kind,
    next_tile,
};
use crate::cards;
use crate::cards::cost::{Costed, Costs, Report, Timers};
use crate::cards::show::Stop;
use crate::meadow::{self, RATE};
use crate::window::PREFERRED_HZ;
use crate::window::link::DisplayLink;
use crate::window::present::{PIXEL_FORMAT, Presenter};

/// The window's default size, physical pixels (design/009's window);
/// `--size` chooses another ([`super::DemoArgs::size`]).
pub const SIZE: (u32, u32) = super::DEFAULT_SIZE;
/// The first tile size; `t` cycles 16, 8, 4.
pub const TILE: TileSize = TileSize::T16;

/// The tile size of `px` pixels (16, 8 or 4; T16 for any other).
pub fn tile_of(px: u32) -> TileSize {
    match px {
        8 => TileSize::T8,
        4 => TileSize::T4,
        _ => TileSize::T16,
    }
}

/// What the main thread sends the render thread.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    /// The view's input.
    Input(Input),
    /// A scene, renderer, tile-size or animation key.
    Command(Command),
}
/// The shortest time between two titles.
const TITLE_EVERY: Duration = Duration::from_millis(250);
/// How long the render thread waits for a display update before it
/// checks its channel again.
const UPDATE_LIMIT: Duration = Duration::from_secs(1);

/// A frame begun no later than this after the recovery from a failure of
/// the GPU, and met by another: the demo stops drawing (design/030's
/// advice, "within a second or so"). Not from failure to failure: a kernel
/// that hangs may run for longer before it is stopped.
const TOO_SOON: Duration = Duration::from_secs(1);

/// The render thread's events for the main thread.
#[derive(Debug)]
enum AppEvent {
    /// A new window title.
    Title(String),
    /// The render thread is done.
    Done,
}

/// The layer, moved to the render thread.
struct SendLayer(Retained<CAMetalLayer>);

// SAFETY: a `CAMetalLayer` may be used from any thread (Core Animation's
// thread safety), as the `app` subcommand's window relies on; the main
// thread does not touch it after the move.
unsafe impl Send for SendLayer {}

/// Sends [`AppEvent::Done`] when dropped, so the event loop exits on every
/// path out of the render thread.
struct DoneOnDrop(EventLoopProxy<AppEvent>);

impl Drop for DoneOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send_event(AppEvent::Done);
    }
}

/// What the render thread starts from.
struct Job {
    scene: &'static KeyedScene,
    /// The first scene's checked file, if it has one.
    text: Option<String>,
    /// An error to show from the start (the file of the scene asked for
    /// was missing or different).
    error: Option<String>,
    size: (u32, u32),
    /// The preparation the stage draws with (`--preparation`).
    preparation: Preparation,
    /// What is asked of the cards' effects.
    effects: Effects,
}

/// The event loop's state on the main thread.
struct App {
    proxy: EventLoopProxy<AppEvent>,
    job: Option<Job>,
    window: Option<Window>,
    input: Option<Sender<Event>>,
    render: Option<std::thread::JoinHandle<Result<(), String>>>,
    error: Option<String>,
}

impl App {
    fn view(&self) -> Option<NonNull<c_void>> {
        match self.window.as_ref()?.window_handle().ok()?.as_raw() {
            RawWindowHandle::AppKit(h) => Some(h.ns_view),
            _ => None,
        }
    }

    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let job = self.job.take().ok_or("the window was opened twice")?;
        let window = event_loop
            .create_window(
                Window::default_attributes()
                    .with_title(format!("spinext-timing demo: {} (loading)", job.scene.name))
                    .with_inner_size(PhysicalSize::new(job.size.0, job.size.1))
                    .with_resizable(false),
            )
            .map_err(|e| format!("the window: {e}"))?;
        self.window = Some(window);
        let view = self.view().ok_or("the window has no AppKit view")?;
        // SAFETY: `view` is the window's live `NSView`, on the main thread.
        let layer = unsafe { raw_window_metal::Layer::from_ns_view(view) };
        let ptr: *mut CAMetalLayer = layer.into_raw().as_ptr().cast();
        // SAFETY: `into_raw` returns a `CAMetalLayer` with a +1 retain count.
        let layer = unsafe { Retained::from_raw(ptr) }.ok_or("no layer")?;
        let device = MTLCreateSystemDefaultDevice().ok_or("no Metal device")?;
        layer.setDevice(Some(&device));
        layer.setPixelFormat(PIXEL_FORMAT);
        layer.setFramebufferOnly(true);
        layer.setOpaque(true);
        layer.setDrawableSize(CGSize {
            width: f64::from(job.size.0),
            height: f64::from(job.size.1),
        });
        let layer = SendLayer(layer);
        let (tx, rx) = mpsc::channel();
        self.input = Some(tx);
        let proxy = self.proxy.clone();
        let render = std::thread::Builder::new()
            .name("spinext-timing-demo-render".into())
            .spawn(move || render_main(job, layer, rx, proxy))
            .map_err(|e| format!("the render thread: {e}"))?;
        self.render = Some(render);
        Ok(())
    }

    /// Forwards `input`; quits when the render thread is gone.
    fn send(&mut self, event_loop: &ActiveEventLoop, input: Event) {
        if let Some(tx) = &self.input
            && tx.send(input).is_err()
        {
            event_loop.exit();
        }
    }
}

/// The render thread's event for a `winit` window event, if it is one.
fn input_of(event: &WindowEvent) -> Option<Event> {
    if let WindowEvent::KeyboardInput { event, .. } = event
        && event.state == ElementState::Pressed
        && let WKey::Character(c) = &event.logical_key
        && let Some(command) = Command::from_char(c)
    {
        return Some(Event::Command(command));
    }
    Some(Event::Input(match event {
        WindowEvent::CursorMoved { position, .. } => Input::Cursor {
            x: position.x,
            y: position.y,
        },
        WindowEvent::MouseInput {
            state,
            button: MouseButton::Left,
            ..
        } => Input::LeftButton(*state == ElementState::Pressed),
        WindowEvent::MouseWheel { delta, .. } => match *delta {
            MouseScrollDelta::PixelDelta(p) => Input::PixelScroll { dx: p.x, dy: p.y },
            MouseScrollDelta::LineDelta(_, y) => Input::LineScroll {
                lines: f64::from(y),
            },
        },
        WindowEvent::PinchGesture { delta, .. } => Input::Pinch { delta: *delta },
        WindowEvent::RotationGesture { delta, .. } => Input::Rotate {
            degrees: f64::from(*delta),
        },
        WindowEvent::DoubleTapGesture { .. } => Input::DoubleTap,
        WindowEvent::ModifiersChanged(m) => Input::Shift(m.state().shift_key()),
        WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
            Input::Key(match &event.logical_key {
                WKey::Named(NamedKey::ArrowLeft) => Key::Left,
                WKey::Named(NamedKey::ArrowRight) => Key::Right,
                WKey::Named(NamedKey::ArrowUp) => Key::Up,
                WKey::Named(NamedKey::ArrowDown) => Key::Down,
                WKey::Named(NamedKey::Space) => Key::Spin,
                WKey::Character(c) => Key::from_char(c)?,
                _ => return None,
            })
        }
        _ => return None,
    }))
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.job.is_some()
            && let Err(e) = self.open(event_loop)
        {
            self.error = Some(e);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match &event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event: k, .. }
                if k.state == ElementState::Pressed
                    && k.logical_key == WKey::Named(NamedKey::Escape) =>
            {
                event_loop.exit()
            }
            _ => {
                if let Some(input) = input_of(&event) {
                    self.send(event_loop, input);
                }
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Title(t) => {
                if let Some(w) = &self.window {
                    w.set_title(&t);
                }
            }
            AppEvent::Done => event_loop.exit(),
        }
    }
}

/// The title's throttle: a new title goes out at once if the last went
/// out at least [`TITLE_EVERY`] ago, else when that time has passed.
struct Titles {
    /// Shows a title.
    show: Box<dyn Fn(String)>,
    pace: Pace,
}

/// The throttle alone. Of the titles set in between, the last goes out.
#[derive(Default)]
struct Pace {
    last: Option<Instant>,
    pending: Option<String>,
}

impl Pace {
    /// The pending title if it is due at `at`, or in any case with `now`.
    fn take(&mut self, at: Instant, now: bool) -> Option<String> {
        let is_due = |last| at.duration_since(last) >= TITLE_EVERY;
        let goes_out = now || self.last.is_none_or(is_due);
        if !goes_out {
            return None;
        }
        let title = self.pending.take()?;
        self.last = Some(at);
        Some(title)
    }
}

impl Titles {
    fn set(&mut self, title: String) {
        self.pace.pending = Some(title);
        self.flush(false);
    }

    /// Sends the pending title if it is due (or `now`).
    fn flush(&mut self, now: bool) {
        if let Some(t) = self.pace.take(Instant::now(), now) {
            (self.show)(t);
        }
    }

    /// How long until the pending title is due; `None` without one.
    fn wait(&self) -> Option<Duration> {
        self.pace.pending.as_ref()?;
        Some(
            self.pace
                .last
                .map_or(Duration::ZERO, |l| TITLE_EVERY.saturating_sub(l.elapsed())),
        )
    }
}

/// The demo's shared buffer: `cpu`'s and `simd`'s target bytes are copied
/// into it before the present, which reads it as it reads `metal`'s
/// target buffer.
struct Shared {
    buffer: Retained<Buffer>,
    bytes: usize,
}

impl Shared {
    fn new(device: &Device, size: (u32, u32)) -> Result<Shared, String> {
        let bytes = 4 * size.0 as usize * size.1 as usize;
        let buffer = device
            .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
            .ok_or("the demo's shared buffer")?;
        Ok(Shared { buffer, bytes })
    }

    /// Copies `pixels` (exactly the buffer's length) into the buffer.
    fn write(&self, pixels: &[u8]) -> Result<(), String> {
        if pixels.len() != self.bytes {
            return Err(format!(
                "a target of {} bytes for a shared buffer of {}",
                pixels.len(),
                self.bytes
            ));
        }
        // SAFETY: a shared buffer of `bytes` bytes; the last present that
        // read it has completed (`Presenter::present` waits), so the GPU
        // is not reading it.
        unsafe {
            std::ptr::copy_nonoverlapping(
                pixels.as_ptr(),
                self.buffer.contents().cast::<u8>().as_ptr(),
                self.bytes,
            );
        }
        Ok(())
    }
}

// One clock serves both scenes that play by themselves.
const _: () = assert!(RATE == cards::RATE);

/// A scene that plays by itself, with what it holds on a renderer, which
/// every call must be given.
enum Player {
    Meadow(Box<meadow::play::Player>),
    Cards(Box<cards::play::Player>, CardPasses),
}

/// The passes of the cards' effects, for the kind of renderer they are on.
enum CardPasses {
    /// `cpu` and `simd`.
    Cpu(CpuPasses),
    Metal(Box<MetalPasses>),
}

impl CardPasses {
    fn new(r: &mut DemoRenderer) -> Result<CardPasses, String> {
        let DemoRenderer::Metal(r) = r else {
            return Ok(CardPasses::Cpu(CpuPasses::new()));
        };
        let mut passes = MetalPasses::new(r)?;
        passes.set_timed(true);
        Ok(CardPasses::Metal(Box::new(passes)))
    }

    /// Calls `f` with the passes on `r`, the renderer they were made for.
    fn on<T>(
        &mut self,
        r: &mut DemoRenderer,
        f: impl FnOnce(&mut dyn Passes) -> Result<T, String>,
    ) -> Result<T, String> {
        match (self, r) {
            (CardPasses::Metal(passes), DemoRenderer::Metal(r)) => f(&mut passes.on(r)),
            (CardPasses::Metal(_), _) => Err("the passes of another renderer".into()),
            (CardPasses::Cpu(passes), r) => f(&mut passes.on(r.renderer())),
        }
    }
}

impl Costed for Player {
    fn timers(&mut self) -> Option<&mut dyn Timers> {
        match self {
            Player::Cards(_, CardPasses::Metal(passes)) => Some(&mut **passes),
            Player::Cards(_, CardPasses::Cpu(_)) | Player::Meadow(_) => None,
        }
    }

    fn report(&self) -> Option<&Report> {
        match self {
            Player::Meadow(_) => None,
            Player::Cards(p, _) => p.report(),
        }
    }
}

impl Player {
    /// The scene of `source`, the cards or else the meadow, on `r`, with
    /// `effects` asked of the cards.
    fn new(
        source: Source,
        r: &mut DemoRenderer,
        size: SurfaceSize,
        effects: Effects,
    ) -> Result<Player, String> {
        Ok(match source {
            Source::Cards => {
                let mut passes = CardPasses::new(r)?;
                let mut cards = passes.on(r, |on| cards::play::Player::with_glass(on, size))?;
                cards.set_limits(effects.area, effects.passes);
                cards.keep_report(effects.costs);
                Player::Cards(Box::new(cards), passes)
            }
            _ => Player::Meadow(Box::new(meadow::play::Player::new(r.flat(), size)?)),
        })
    }

    /// Frame `f`, of the cards at `stop`, whose damage is relative to the
    /// last frame built unless [`Self::redraw`] came between.
    fn build(&mut self, r: &mut DemoRenderer, f: u64, stop: Stop) -> Result<&Frame, String> {
        match self {
            Player::Meadow(p) => p.build(r.flat(), f),
            Player::Cards(p, passes) => {
                passes.on(r, |on| p.build_shown(on, f, stop).map(|_| ()))?;
                Ok(p.frame())
            }
        }
    }

    /// Makes the next frame's damage all of the surface, as the meadow's
    /// always is.
    fn redraw(&mut self) {
        if let Player::Cards(p, _) = self {
            p.redraw();
        }
    }

    /// Releases what a frame no longer needs: after its render.
    fn release(&mut self, r: &mut DemoRenderer) -> Result<(), String> {
        match self {
            Player::Meadow(p) => p.release(r.flat()),
            Player::Cards(p, _) => p.release(r.renderer()),
        }
    }

    /// The frame of [`Self::build`] drawn into `target`, which holds the
    /// last one.
    fn draw(
        &mut self,
        r: &mut DemoRenderer,
        f: u64,
        stop: Stop,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<(), String> {
        match self {
            Player::Meadow(p) => p.draw(r.flat(), f, tile, target),
            Player::Cards(p, passes) => passes.on(r, |on| p.draw_shown(on, f, stop, tile, target)),
        }
    }

    /// How many rasters the last frame built made.
    fn made(&self) -> usize {
        match self {
            Player::Meadow(p) => p.made(),
            Player::Cards(p, _) => p.counts().rasters_made as usize,
        }
    }

    /// How much of the cards' blurred panel the last frame built made;
    /// `None` if it drew no blur.
    fn blur_made(&self) -> Option<Made> {
        match self {
            Player::Meadow(_) => None,
            Player::Cards(p, _) => p.blur_made(),
        }
    }

    /// The GPU's time for the passes since the last call, which waits for
    /// those still running; an error if one failed.
    fn pass_seconds(&mut self) -> Result<f64, String> {
        match self {
            Player::Cards(_, CardPasses::Metal(passes)) => {
                Ok(passes.take_times()?.iter().map(|t| t.gpu_seconds).sum())
            }
            _ => Ok(0.0),
        }
    }

    /// After a frame that failed, wherever it did: the next one is drawn
    /// whole and trusts no effect made so far. The error to tell of is the
    /// frame's.
    fn start_over(&mut self, r: &mut DemoRenderer) {
        self.redraw();
        let _ = self.pass_seconds();
        if let Player::Cards(p, passes) = self {
            let _ = passes.on(r, |on| p.drop_kept_on(on));
        }
    }

    /// Releases everything it holds on `r`.
    fn close(self, r: &mut DemoRenderer) -> Result<(), String> {
        match self {
            Player::Meadow(p) => p.close(r.flat()),
            Player::Cards(p, mut passes) => passes.on(r, |on| p.close_on(on)),
        }
    }
}

/// A scene that plays by itself, while it is shown.
struct Playing {
    /// The scene with what it holds on the stage's renderer; `None` before
    /// the first frame on it.
    player: Option<Player>,
    /// What the frames of that player cost; `None` unless asked for. It goes
    /// with the player, whose passes hold the times it waits for.
    costs: Option<Costs>,
    /// Whether the last frame failed, on the renderer that is still there.
    has_failed: bool,
    /// Whether the scene could not be made on that renderer: it is not
    /// tried again there.
    is_lost: bool,
    /// The last frame's number.
    frame: u64,
    /// The time frame 0 would have been shown at, host seconds; `None`
    /// while time stands still, or before the first frame after it.
    origin: Option<f64>,
    /// Whether time stands still.
    paused: bool,
    /// What is shown of a scene with animations to choose from.
    stop: Option<Stop>,
    /// Whether another animation was chosen since the last frame, which is
    /// then drawn even while time stands still.
    is_owed: bool,
}

impl Playing {
    fn new() -> Playing {
        Playing {
            player: None,
            costs: None,
            has_failed: false,
            is_lost: false,
            frame: 0,
            origin: None,
            paused: false,
            stop: None,
            is_owed: false,
        }
    }

    /// Forgets the player with all that was on its renderer, which is gone.
    /// The next frame tries the scene on the new one, and if it cannot be
    /// made there, no costs of the old one stand beside the error.
    fn forget_player(&mut self) {
        (self.player, self.costs) = (None, None);
        (self.has_failed, self.is_lost) = (false, false);
    }

    /// Of the GPU time `read` in a frame that `failed` or did not, what the
    /// title shows: nothing in the first frame after one that failed. Such a
    /// frame may leave a render of a blur's input on the GPU, whose time is
    /// read with those of the next frame, since the renderer gives all that
    /// have finished and does not say whose they are. The sum would be of
    /// two frames, and the effects' times no longer all of it but the frame's
    /// own render. That one reading takes what was left, so the frame after
    /// it is right again. To wait here for what a failed frame left would
    /// need no gap, but would wait for a GPU that may be what failed.
    fn gpu_shown(&mut self, read: Option<f64>, failed: bool) -> Option<f64> {
        let is_after_failure = std::mem::replace(&mut self.has_failed, failed);
        read.filter(|_| !is_after_failure)
    }

    /// The next animation from its start, of a scene that has some. Time
    /// goes on or stands still as before.
    fn next_animation(&mut self) {
        if let Some(stop) = &mut self.stop {
            *stop = stop.following();
            (self.frame, self.origin) = (0, None);
            self.is_owed = true;
        }
    }

    /// Whether what is shown changes with time, and time goes on.
    fn is_moving(&self) -> bool {
        !self.paused && self.stop != Some(Stop::Still)
    }

    /// Stops time, or lets it go on from the last frame.
    fn toggle(&mut self) {
        self.paused = !self.paused;
        self.origin = None;
    }

    /// The number of the frame shown at `time`, host seconds.
    fn at(&mut self, time: f64) -> u64 {
        if !self.paused {
            let from = time - self.frame as f64 / RATE;
            let origin = *self.origin.get_or_insert(from);
            self.frame = ((time - origin) * RATE).round().max(0.0) as u64;
        }
        self.frame
    }
}

/// What is shown.
enum Content {
    /// A scene the stage draws under the controller's view.
    Scene(Box<DemoScene>),
    /// A scene that plays by itself.
    Playing(Box<Playing>),
}

/// The scene shown and where it came from.
struct Shown {
    keyed: &'static KeyedScene,
    content: Content,
}

/// What draws a frame: given the presenter and the buffer that holds the
/// frame's pixels, brings them to the screen.
type Present<'a> = &'a mut dyn FnMut(&Presenter, &Buffer) -> Result<(), String>;

/// The failures of the GPU, for when to stop trying.
#[derive(Debug, Default)]
struct Failures {
    /// When the last recovery ended.
    recovered: Option<Instant>,
    /// Whether the last came too soon after the one before: nothing is
    /// drawn any more on this renderer.
    gave_up: bool,
}

impl Failures {
    /// Notes the failure of a frame begun at `begun`; whether to go on.
    fn note(&mut self, begun: Instant) -> bool {
        let is_soon = |last| begun.duration_since(last) <= TOO_SOON;
        self.gave_up |= self.recovered.is_some_and(is_soon);
        !self.gave_up
    }
}

/// The render thread's state.
struct Render {
    stage: Stage,
    presenter: Presenter,
    shared: Shared,
    target: Target,
    size: (u32, u32),
    tile: TileSize,
    shown_scene: Shown,
    /// Each bench scene's checked text, by name, once read.
    texts: HashMap<&'static str, String>,
    controller: Controller,
    /// The view of the last frame drawn; `None` when the next is a full
    /// redraw.
    shown: Option<View>,
    /// The next frame is drawn even with the view unchanged (a new tile
    /// size).
    retile: bool,
    readout: Readout,
    titles: Titles,
    /// What is asked of the cards' effects.
    effects: Effects,
    /// The missing or different file of the scene asked for at start: in
    /// the title until another scene is shown.
    notice: Option<String>,
    failures: Failures,
}

/// The scene of `keyed` on a surface of `size`, with its home view: a
/// multi-app scene, a bench scene from `text` with its strokes at the
/// home view's level, or the meadow or the cards from their start.
fn load_keyed(
    keyed: &'static KeyedScene,
    text: Option<&str>,
    size: (u32, u32),
) -> Result<(Content, View), String> {
    let surface = SurfaceSize::new(size.0, size.1);
    match keyed.source {
        Source::MultiApp(kind) => {
            let scene = multiapp_scene(keyed.name, kind, surface)?;
            let home = View::home(scene.home, size).ok_or("the scene's home rectangle is empty")?;
            Ok((Content::Scene(Box::new(scene)), home))
        }
        Source::Meadow | Source::Cards => {
            let whole = [0.0, 0.0, f64::from(size.0), f64::from(size.1)];
            let home = View::home(whole, size).ok_or("the window is empty")?;
            let mut playing = Playing::new();
            playing.stop = (keyed.source == Source::Cards).then(Stop::default);
            Ok((Content::Playing(Box::new(playing)), home))
        }
        Source::Bench(b) => {
            let text = text.ok_or_else(|| format!("scene {}: no text", b.name))?;
            let first = load_scene(b.name, text, b.home, 0)?;
            let home = View::home(first.home, size).ok_or("the scene's home rectangle is empty")?;
            let scene = match stroke_level(home.scale) {
                level if level != 0 && b.strokes => load_scene(b.name, text, b.home, level)?,
                _ => first,
            };
            Ok((Content::Scene(Box::new(scene)), home))
        }
    }
}

/// What a keyed scene lets the view do.
fn freedom_of(keyed: &KeyedScene) -> Freedom {
    match keyed.source {
        Source::MultiApp(_) | Source::Meadow | Source::Cards => Freedom::PanZoom,
        Source::Bench(_) => Freedom::Full,
    }
}

impl Render {
    /// The state before the first frame of `job`, on `device`, the layer's;
    /// titles go to `show`.
    fn new(job: Job, device: &Device, show: Box<dyn Fn(String)>) -> Result<Render, String> {
        let size = job.size;
        let mut stage = Stage::with_preparation(RendererKind::Metal, job.preparation)?;
        // design/018 section 2 (a): the window keeps the level it leaves.
        stage.set_levels_kept(2);
        let presenter = Presenter::new(device, size.0, size.1)?;
        if let DemoRenderer::Metal(r) = stage.renderer()
            && !presenter.is_on(r.device())
        {
            return Err("the layer's device is not the renderer's device (seam H2)".into());
        }
        let shared = Shared::new(device, size)?;
        let (content, home) = load_keyed(job.scene, job.text.as_deref(), size)?;
        Ok(Render {
            stage,
            presenter,
            shared,
            target: Target::new(SurfaceSize::new(size.0, size.1)),
            size,
            tile: TILE,
            shown_scene: Shown {
                keyed: job.scene,
                content,
            },
            texts: match (job.scene.source, job.text) {
                (Source::Bench(b), Some(t)) => HashMap::from([(b.name, t)]),
                _ => HashMap::new(),
            },
            controller: Controller::with_freedom(home, size, freedom_of(job.scene)),
            shown: None,
            retile: false,
            readout: Readout {
                scene: job.scene.name.to_string(),
                renderer: RendererKind::Metal.name().to_string(),
                tile: TILE.pixels(),
                error: job.error.clone(),
                ..Readout::default()
            },
            effects: job.effects,
            notice: job.error,
            failures: Failures::default(),
            titles: Titles {
                show,
                pace: Pace::default(),
            },
        })
    }

    /// Whether there is a frame to draw.
    fn is_dirty(&self) -> bool {
        self.shown != Some(self.controller.view) || self.retile || self.moving()
    }

    fn title(&mut self) {
        let home = *self.controller.home();
        self.readout.set_view(&self.controller.view, &home);
        self.titles.set(self.readout.title());
    }

    fn error(&mut self, e: String) {
        self.readout.error = Some(e);
    }

    fn apply(&mut self, event: Event) {
        match event {
            Event::Input(i) => match &mut self.shown_scene.content {
                Content::Scene(_) => _ = self.controller.apply(i),
                Content::Playing(p) if i == Input::Key(Key::Spin) => p.toggle(),
                Content::Playing(_) => {}
            },
            Event::Command(c) => self.command(c),
        }
    }

    /// Applies every event waiting; `false` when the main thread has gone.
    fn drain(&mut self, rx: &Receiver<Event>) -> bool {
        loop {
            match rx.try_recv() {
                Ok(e) => self.apply(e),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Scene(k) => match scenes::by_key(k) {
                Some(keyed) => self.switch_scene(keyed),
                None => self.error(format!("no scene on key {k} in this step")),
            },
            Command::Renderer(kind) => self.switch_renderer(kind),
            Command::Tile => {
                self.tile = tile_of(next_tile(self.tile.pixels()));
                self.readout.tile = self.tile.pixels();
                self.retile = true;
            }
            Command::Animation => {
                if let Content::Playing(p) = &mut self.shown_scene.content {
                    p.next_animation();
                }
            }
        }
    }

    /// Drops the renderer with its rasters for a new one of `kind`; the
    /// next frame is a full redraw. On failure the old one stays.
    fn switch_renderer(&mut self, kind: RendererKind) {
        if let Err(e) = self.stage.switch(kind) {
            self.error(format!("renderer {}: {e}", kind.name()));
            return;
        }
        self.failures = Failures::default();
        // Its rasters went with the renderer.
        if let Content::Playing(p) = &mut self.shown_scene.content {
            p.forget_player();
        }
        self.readout.costs = None;
        if let DemoRenderer::Metal(r) = self.stage.renderer()
            && !self.presenter.is_on(r.device())
        {
            let e = "the renderer's device is not the layer's (seam H2)".to_string();
            if let Err(e2) = self.stage.switch(RendererKind::Cpu) {
                self.error(format!("{e}; cpu: {e2}"));
                return;
            }
            self.error(e);
        }
        self.readout.renderer = self.stage.kind().name().to_string();
        self.shown = None;
    }

    /// Shows `keyed` from its home view, its rasters made again; the old
    /// scene's are released. Fractional pans stay as they were. A bench
    /// scene is read, checked and parsed here the first time, the title
    /// saying `(loading)` meanwhile. On failure (its file missing or
    /// different, or refused by the loader) the old scene stays, with the
    /// message in the title.
    fn switch_scene(&mut self, keyed: &'static KeyedScene) {
        let loading = matches!(keyed.source, Source::Bench(_));
        if loading {
            let shown =
                std::mem::replace(&mut self.readout.scene, format!("{} (loading)", keyed.name));
            self.title();
            self.titles.flush(true);
            self.readout.scene = shown;
        }
        let text = match keyed.source {
            Source::Bench(b) => match self.texts.get(b.name) {
                Some(t) => Some(t.as_str()),
                None => {
                    let path = scenes::workspace_root().join(b.path);
                    match scenes::read_checked(b, &path)
                        .and_then(|bytes| String::from_utf8(bytes).map_err(|e| e.to_string()))
                    {
                        Ok(t) => Some(self.texts.entry(b.name).or_insert(t).as_str()),
                        Err(e) => {
                            self.error(e);
                            return self.title();
                        }
                    }
                }
            },
            Source::MultiApp(_) | Source::Meadow | Source::Cards => None,
        };
        let (content, home) = match load_keyed(keyed, text, self.size) {
            Ok(s) => s,
            Err(e) => {
                self.error(e);
                return self.title();
            }
        };
        if let Err(e) = self.stage.clear() {
            self.error(e);
        }
        if let Content::Playing(p) = &mut self.shown_scene.content
            && let Some(player) = p.player.take()
            && let Err(e) = player.close(self.stage.renderer())
        {
            self.error(e);
        }
        self.shown_scene = Shown { keyed, content };
        self.notice = None;
        let fractional = self.controller.fractional();
        self.controller = Controller::with_freedom(home, self.size, freedom_of(keyed));
        self.controller.set_fractional(fractional);
        self.readout.scene = keyed.name.to_string();
        (self.readout.animation, self.readout.costs) = (None, None);
        self.shown = None;
    }

    /// Reloads a bench scene's strokes when the zoom has entered another
    /// level; the old rasters are released.
    fn stroke_level(&mut self) {
        let Source::Bench(b) = self.shown_scene.keyed.source else {
            return;
        };
        if !b.strokes {
            return;
        }
        let level = stroke_level(self.controller.view.scale);
        let Content::Scene(scene) = &mut self.shown_scene.content else {
            return;
        };
        if level == scene.level {
            return;
        }
        let Some(text) = self.texts.get(b.name).map(String::as_str) else {
            return;
        };
        match load_scene(b.name, text, b.home, level) {
            Ok(s) => {
                **scene = s;
                if let Err(e) = self.stage.clear() {
                    self.error(e);
                }
                self.shown = None;
            }
            Err(e) => self.error(e),
        }
    }

    /// Whether every display update draws another frame.
    fn moving(&self) -> bool {
        match &self.shown_scene.content {
            _ if self.failures.gave_up => false,
            Content::Scene(_) => self.controller.spinning(),
            Content::Playing(p) => !p.is_lost && (p.is_owed || p.is_moving()),
        }
    }

    /// Draws the frame of the time `shown_at`, host seconds, of a scene that
    /// plays by itself, and presents it.
    fn playing_frame(&mut self, shown_at: f64, present: Present<'_>) {
        let Content::Playing(playing) = &mut self.shown_scene.content else {
            return;
        };
        if playing.is_lost {
            // Its error is shown.
            self.shown = Some(self.controller.view);
            self.retile = false;
            return;
        }
        let t0 = Instant::now();
        let first = self.shown.replace(self.controller.view).is_none();
        let retiled = std::mem::replace(&mut self.retile, false);
        let is_owed = std::mem::replace(&mut playing.is_owed, false);
        self.readout.kind = Some(match (first, is_owed || playing.is_moving()) {
            (true, _) => FrameKind::FullRedraw,
            (false, false) => FrameKind::TileChange,
            (false, true) => FrameKind::TransformChange,
        });
        let source = self.shown_scene.keyed.source;
        let f = playing.at(shown_at);
        let stop = playing.stop.unwrap_or_default();
        let size = SurfaceSize::new(self.size.0, self.size.1);
        let tile = self.tile;
        let effects = self.effects;
        let mut gpu_ms = None;
        let mut blur_made = None;
        let presented = (|| {
            let stage = self.stage.renderer();
            let player = match &mut playing.player {
                Some(p) => p,
                none => {
                    let player = none.insert(Player::new(source, stage, size, effects)?);
                    playing.costs = effects.costs.then(Costs::default);
                    player
                }
            };
            if retiled {
                player.redraw();
            }
            // All of the frame that can fail, for one place to decide by
            // whether it did: its costs, if they are asked for, and here.
            let mut draw = |player: &mut Player| {
                let shown = (|| {
                    if !matches!(stage, DemoRenderer::Metal(_)) {
                        player.draw(stage, f, stop, tile, &mut self.target)?;
                        self.readout.cpu_ms = t0.elapsed().as_secs_f64() * 1e3;
                        self.shared.write(self.target.as_bytes())?;
                        return present(&self.presenter, &self.shared.buffer);
                    }
                    let frame = player.build(stage, f, stop)?;
                    let DemoRenderer::Metal(r) = &mut *stage else {
                        unreachable!("the stage is not metal's");
                    };
                    let token = r
                        .render_in_place(frame, tile, &frame.damage)
                        .map_err(|e| format!("render: {e:?}"))?;
                    token.try_wait().map_err(|e| format!("render: {e}"))?;
                    self.readout.cpu_ms = t0.elapsed().as_secs_f64() * 1e3;
                    // The renders of a blur's input are among these, and the
                    // passes' times are of everything else: the sum has all
                    // of the frame once. The costs read the same command
                    // buffers again, so they are parts of it.
                    let times = r.take_render_times();
                    let renders: f64 = times.iter().map(|t| t.gpu_seconds).sum();
                    let passes = player.pass_seconds()?;
                    gpu_ms = (!times.is_empty()).then_some((renders + passes) * 1e3);
                    present(&self.presenter, r.in_place_buffer(&token))
                })();
                // Also what a frame that failed no longer needs.
                shown.and(player.release(stage))
            };
            let shown = match &mut playing.costs {
                Some(costs) => costs.frame(player, draw),
                None => draw(player),
            };
            if shown.is_err() {
                player.start_over(stage);
            }
            self.readout.prepared = player.made();
            blur_made = player.blur_made();
            shown
        })();
        playing.is_lost = playing.player.is_none();
        self.readout.costs = playing.costs.as_ref().and_then(Costs::text);
        self.readout.animation = playing.stop.map(|stop| stop.label(blur_made));
        (self.readout.clipped, self.readout.shortened) = (0, 0);
        self.readout.gpu_ms = playing.gpu_shown(gpu_ms, presented.is_err());
        self.readout.error = presented.err().or_else(|| self.notice.clone());
    }

    /// Draws and presents the frame of a display update shown at `shown_at`,
    /// host seconds, if there is one to draw. After a failure of the GPU
    /// the next one is a full redraw.
    fn frame(&mut self, shown_at: f64, present: Present<'_>) {
        if self.failures.gave_up {
            // Its error is shown.
            self.shown = Some(self.controller.view);
            self.retile = false;
            return;
        }
        let begun = Instant::now();
        match self.shown_scene.content {
            Content::Playing(_) => self.playing_frame(shown_at, present),
            Content::Scene(_) => self.scene_frame(present),
        }
        self.recover(begun);
    }

    /// After a frame begun at `begun`: if a command buffer of the renderer
    /// ended in error, the renderer is made as new, all that the scene held
    /// on it is forgotten, and the next frame is owed whole; or the demo
    /// gives up.
    fn recover(&mut self, begun: Instant) {
        let DemoRenderer::Metal(r) = self.stage.renderer() else {
            return;
        };
        let Some(failure) = r.failure() else {
            return;
        };
        let mut e = format!("the GPU failed: {}", failure.error);
        if self.failures.note(begun) {
            // Its rasters and images go with the recovery.
            if let Content::Playing(p) = &mut self.shown_scene.content {
                p.forget_player();
            }
            match self.stage.recover() {
                Ok(()) => {
                    self.shown = None;
                    self.failures.recovered = Some(Instant::now());
                }
                Err(e2) => {
                    e = format!("{e}; {e2}");
                    self.failures.gave_up = true;
                }
            }
        }
        if self.failures.gave_up {
            e += " (stopped; m, s or c starts again)";
        }
        eprintln!("spinext-timing demo: {e}");
        self.error(e);
    }

    /// Draws and presents the controller's view, if it or the tile size
    /// differs from the last frame's.
    fn scene_frame(&mut self, present: Present<'_>) {
        self.stroke_level();
        let view = self.controller.view;
        let kind = match (frame_kind(self.shown.as_ref(), &view), self.retile) {
            (FrameKind::Unchanged, true) => FrameKind::TileChange,
            (k, _) => k,
        };
        self.retile = false;
        if kind == FrameKind::Unchanged {
            return;
        }
        let t0 = Instant::now();
        let size = SurfaceSize::new(self.size.0, self.size.1);
        // The view is shown (or failed) either way: a failed frame is not
        // retried until the view changes; the previous frame stays.
        self.shown = Some(view);
        let Content::Scene(scene) = &self.shown_scene.content else {
            return;
        };
        let background = scene.background;
        let (presented, gpu_ms, built) = if self.stage.kind() == RendererKind::Metal {
            let built = match self.stage.build(scene, &view, size, background) {
                Ok(b) => b,
                Err(e) => return self.error(e),
            };
            let DemoRenderer::Metal(r) = self.stage.renderer() else {
                unreachable!("the stage's kind is metal");
            };
            let token = match r.render_in_place(&built.frame, self.tile, &built.frame.damage) {
                Ok(t) => t,
                Err(e) => {
                    self.error(format!("render: {e:?}"));
                    // The frame's rasters stay in the cache; the stale
                    // ones go.
                    if let Err(e) = self.stage.release(&built.stale) {
                        self.error(e);
                    }
                    return;
                }
            };
            let waited = token.try_wait().map_err(|e| format!("render: {e}"));
            let cpu_ms = t0.elapsed().as_secs_f64() * 1e3;
            let times = r.take_render_times();
            let present = waited.and_then(|()| present(&self.presenter, r.in_place_buffer(&token)));
            drop(token);
            let released = self.stage.release(&built.stale);
            self.readout.cpu_ms = cpu_ms;
            let gpu =
                (!times.is_empty()).then(|| times.iter().map(|t| t.gpu_seconds).sum::<f64>() * 1e3);
            (present.and(released), gpu, built)
        } else {
            let built =
                match self
                    .stage
                    .draw_into(scene, &view, background, self.tile, &mut self.target)
                {
                    Ok(b) => b,
                    Err(e) => return self.error(e),
                };
            self.readout.cpu_ms = t0.elapsed().as_secs_f64() * 1e3;
            let present = self
                .shared
                .write(self.target.as_bytes())
                .and_then(|()| present(&self.presenter, &self.shared.buffer));
            (present, None, built)
        };
        self.readout.kind = Some(kind);
        self.readout.prepared = built.prepared;
        self.readout.clipped = built.clipped;
        self.readout.shortened = built.shortened;
        self.readout.gpu_ms = gpu_ms;
        self.readout.error = presented.err().or_else(|| self.notice.clone());
    }
}

/// The render thread: loads the scene, then renders on display updates
/// while the view changes (or spins), until the main thread's channel
/// closes.
fn render_main(
    job: Job,
    layer: SendLayer,
    rx: Receiver<Event>,
    proxy: EventLoopProxy<AppEvent>,
) -> Result<(), String> {
    let _done = DoneOnDrop(proxy.clone());
    let layer = layer.0;
    let layer_device = layer.device().ok_or("the layer has no device")?;
    let show = Box::new(move |title| {
        let _ = proxy.send_event(AppEvent::Title(title));
    });
    let mut s = Render::new(job, &layer_device, show)?;
    let link = DisplayLink::new(&layer, PREFERRED_HZ);
    let mut is_paused = true;
    let mut pause = |paused| {
        if is_paused != paused {
            link.set_paused(paused);
            is_paused = paused;
        }
    };
    s.title();
    loop {
        if !s.is_dirty() {
            // Idle: no display updates; wait for an event (or the title).
            pause(true);
            let event = match s.titles.wait() {
                Some(d) => rx.recv_timeout(d),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(e) => s.apply(e),
                Err(RecvTimeoutError::Timeout) => s.titles.flush(true),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            if !s.drain(&rx) {
                return Ok(());
            }
            s.title();
            continue;
        }
        pause(false);
        let update = match link.next(UPDATE_LIMIT) {
            Ok(u) => u,
            Err(e) => {
                s.readout.error = Some(e);
                s.title();
                if !s.drain(&rx) {
                    return Ok(());
                }
                continue;
            }
        };
        if !s.drain(&rx) {
            return Ok(());
        }
        s.controller.tick();
        s.frame(update.presentation_s, &mut |on, pixels| {
            on.present(&update.drawable, pixels, false).map(|_| ())
        });
        s.title();
    }
}

/// Runs the demo from `scene` (with its file's checked `bytes`, if it has
/// a file, and `error` in the title from the start, if any) in a window
/// of `size` physical pixels on the calling thread, which must be the
/// main thread, until escape or the window's close; its stage draws by
/// `preparation`, and `effects` is asked of the scene `cards`.
pub fn run(
    scene: &'static KeyedScene,
    bytes: Option<Vec<u8>>,
    error: Option<String>,
    size: (u32, u32),
    preparation: Preparation,
    effects: Effects,
) -> Result<(), String> {
    let text = bytes
        .map(|b| String::from_utf8(b).map_err(|e| format!("scene {}: {e}", scene.name)))
        .transpose()?;
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|e| format!("the event loop: {e}"))?;
    let mut app = App {
        proxy: event_loop.create_proxy(),
        job: Some(Job {
            scene,
            text,
            error,
            size,
            preparation,
            effects,
        }),
        window: None,
        input: None,
        render: None,
        error: None,
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("the event loop: {e}"))?;
    // Closing the channel ends the render thread within UPDATE_LIMIT; the
    // window, whose view holds the layer, is dropped after it.
    app.input = None;
    let rendered = app.render.take().map(|r| {
        r.join()
            .map_err(|_| "the render thread panicked".to_string())
    });
    drop(app.window.take());
    if let Some(e) = app.error.take() {
        return Err(e);
    }
    rendered.ok_or("the window did not open")??
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The meadow's frame is the time's: 120 a second from the first
    /// update, two at a time on a display of 60 Hz; it stands still while
    /// time is stopped and goes on from there.
    ///
    /// Catches: frames counted by updates; time that ran on while stopped.
    #[test]
    fn the_meadow_keeps_time() {
        let mut p = Playing::new();
        let at = |p: &mut Playing, updates: std::ops::Range<u32>| -> Vec<u64> {
            updates.map(|u| p.at(50.0 + f64::from(u) / 60.0)).collect()
        };
        assert_eq!(at(&mut p, 0..4), [0, 2, 4, 6]);
        p.toggle();
        assert_eq!(at(&mut p, 4..6), [6, 6]);
        p.toggle();
        assert_eq!(at(&mut p, 600..603), [6, 8, 10]);
    }

    /// Another animation starts from its first frame and is owed a frame,
    /// also while time stands still. The meadow has none.
    ///
    /// Catches: an animation begun in its middle; a key that shows nothing
    /// while time is stopped, or that starts it; a still panel drawn at
    /// every update.
    #[test]
    fn the_next_animation_starts_anew() {
        let mut meadow = Playing::new();
        assert_eq!([meadow.at(1.0), meadow.at(2.0)], [0, 120]);
        meadow.next_animation();
        assert_eq!((meadow.frame, meadow.is_owed), (120, false));
        assert!(meadow.is_moving());

        let mut p = Playing::new();
        p.stop = Some(Stop::OwnPlay);
        assert_eq!([p.at(1.0), p.at(2.0)], [0, 120]);
        assert!(p.is_moving());

        p.next_animation();
        assert_eq!(p.stop, Some(Stop::Still));
        assert_eq!((p.frame, p.is_owed, p.is_moving()), (0, true, false));

        p.toggle();
        p.next_animation();
        assert_eq!(p.stop, Some(Stop::Fade));
        assert_eq!((p.at(9.0), p.is_owed, p.is_moving()), (0, true, false));
        p.toggle();
        assert_eq!([p.at(9.0), p.at(9.5)], [0, 60]);
        assert!(p.is_moving());
    }

    /// The cards on `cpu`, without the window: a frame that nobody asks about
    /// leaves no report. Asked, the costs are those of the frame, and say
    /// that the CPU made the effects. A frame that fails after it was built, as
    /// in its present, is given up: the title has nothing of it, and the next
    /// one is told as usual. A limit of no pass shows both panels without
    /// their blur, and says so.
    ///
    /// Catches: a report kept unasked; the costs of a failed frame shown; the
    /// options lost on their way to the player.
    #[test]
    fn the_costs_of_the_cards() {
        let size = SurfaceSize::new(320, 200);
        let mut r = DemoRenderer::new(RendererKind::Cpu).unwrap();
        let mut target = Target::new(size);
        let mut frame = |player: &mut Player, r: &mut DemoRenderer, f| {
            player.draw(r, f, Stop::OwnPlay, TILE, &mut target)
        };

        let mut unasked = Player::new(Source::Cards, &mut r, size, Effects::default()).unwrap();
        frame(&mut unasked, &mut r, 0).unwrap();
        assert_eq!(unasked.report(), None);
        unasked.close(&mut r).unwrap();

        let effects = Effects {
            costs: true,
            passes: Some(0),
            ..Effects::default()
        };
        let mut player = Player::new(Source::Cards, &mut r, size, effects).unwrap();
        let mut costs = Costs::default();
        let first = costs.frame(&mut player, |p| frame(p, &mut r, 0));
        assert_eq!(first, Ok(()));
        let text = costs.text().expect("a frame that was drawn");
        for part in [
            "the blurred panel without its blur: needs ",
            "the frosted glass without its blur: needs ",
            " passes, 0 left of the limit; ",
            "; effects made by the CPU; made in this frame: 0 px, 0 passes, ",
            "; charged, drawn or not: ",
        ] {
            assert!(text.contains(part), "{text:?} lacks {part:?}");
        }
        let failed = costs.frame(&mut player, |p| {
            frame(p, &mut r, 1)?;
            Err::<(), _>("present".to_string())
        });
        assert_eq!(failed, Err("present".to_string()));
        assert_eq!(costs.text(), None);
        player.start_over(&mut r);
        costs.frame(&mut player, |p| frame(p, &mut r, 0)).unwrap();
        assert_eq!(costs.text(), Some(text), "all is made anew again");
        player.close(&mut r).unwrap();
    }

    /// With the renderer go the player, its costs and the word that a frame
    /// failed there, and the scene is tried anew.
    ///
    /// Catches: the costs of the renderer before beside the error of the new
    /// one; a scene that was lost on one renderer lost on all.
    #[test]
    fn a_new_renderer_starts_without_costs() {
        let mut p = Playing::new();
        p.costs = Some(Costs::default());
        (p.has_failed, p.is_lost) = (true, true);
        p.forget_player();
        assert!(p.player.is_none() && p.costs.is_none() && !p.is_lost);
        assert_eq!(p.gpu_shown(Some(1.0), false), Some(1.0));
    }

    /// The first frame after a failed one shows no GPU time, also if it fails
    /// itself, and the one after it does.
    ///
    /// Catches: a time that is two frames'; a time that stays away.
    #[test]
    fn no_gpu_time_right_after_a_failure() {
        let mut p = Playing::new();
        assert_eq!(p.gpu_shown(Some(1.0), false), Some(1.0));
        assert_eq!(p.gpu_shown(None, true), None);
        assert_eq!(p.gpu_shown(Some(2.0), true), None);
        assert_eq!(p.gpu_shown(Some(3.0), false), None);
        assert_eq!(p.gpu_shown(Some(4.0), false), Some(4.0));
        assert_eq!(p.gpu_shown(None, false), None);
    }

    /// A title set at every update of 120 Hz for two seconds goes out four
    /// times a second, each the last one set.
    ///
    /// Catches: a title at every update; an old one sent late; the last one
    /// never sent.
    #[test]
    fn titles_can_be_read() {
        let start = Instant::now();
        let mut pace = Pace::default();
        let mut sent = Vec::new();
        for u in 0..240u64 {
            // Just over 1/120 s, so that 30 updates are 250 ms and more.
            let at = start + Duration::from_micros(u * 8334);
            pace.pending = Some(u.to_string());
            sent.extend(pace.take(at, false));
        }
        assert_eq!(sent, ["0", "30", "60", "90", "120", "150", "180", "210"]);
        let end = start + Duration::from_millis(2100);
        assert_eq!(pace.take(end, false).as_deref(), Some("239"));
        assert_eq!(pace.take(end, true), None, "nothing new");
    }

    /// A failure more than a second after the last recovery is recovered
    /// from; one that comes sooner ends it, for good.
    ///
    /// Catches: a time kept from the first recovery and not the last; a
    /// later failure that starts it again.
    #[test]
    fn a_second_failure_too_soon() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut failures = Failures::default();
        for ms in [0, 3001, 6002] {
            assert!(failures.note(at(ms)), "{ms}");
            failures.recovered = Some(at(ms + 2000));
        }
        assert_eq!([9002, 20000].map(|ms| failures.note(at(ms))), [false; 2]);
        assert!(failures.gave_up);
    }

    /// The scene `name` in the demo, without a window; `None` unless the
    /// GPU may be used.
    fn demo(name: &str) -> Option<Render> {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: demo::window: SPINEXT_REQUIRE_METAL is not set");
            return None;
        }
        let job = Job {
            scene: scenes::find_keyed(name).expect("a scene"),
            text: None,
            error: None,
            size: (640, 400),
            preparation: Preparation::Second,
            effects: Effects::default(),
        };
        let device = MTLCreateSystemDefaultDevice().expect("a Metal device");
        Some(Render::new(job, &device, Box::new(|_| ())).expect("the demo"))
    }

    /// The picture presented for a display update, if one was.
    fn update(s: &mut Render, shown_at: f64) -> Option<Vec<u8>> {
        let mut picture = None;
        s.frame(shown_at, &mut |_, pixels| {
            // SAFETY: a shared buffer that no GPU work writes: the frame's
            // render has completed.
            let bytes = unsafe {
                std::slice::from_raw_parts(pixels.contents().cast::<u8>().as_ptr(), 4 * 640 * 400)
            };
            picture = Some(bytes.to_vec());
            Ok(())
        });
        picture
    }

    /// Asks for the `n`-th command buffer from now to fail, and for a
    /// recovery to lose what the renderer held.
    fn fail(s: &mut Render, n: u64) {
        let DemoRenderer::Metal(r) = s.stage.renderer() else {
            panic!("the demo is not on metal");
        };
        r.fail_commit(n);
        r.lose_at_recovery(true);
    }

    /// Another view of a scene that has one, whose fills are made again.
    fn zoom(s: &mut Render) {
        s.apply(Event::Input(Input::Pinch { delta: 0.3 }));
    }

    /// What a demo with nothing before it draws of `s`'s last frame.
    fn anew(name: &str, s: &Render) -> Vec<u8> {
        let mut new = demo(name).expect("the GPU is in use");
        new.controller.view = s.controller.view;
        if let (Content::Playing(to), Content::Playing(from)) =
            (&mut new.shown_scene.content, &s.shown_scene.content)
        {
            to.frame = from.frame;
        }
        update(&mut new, 7.0).expect("nothing fails")
    }

    /// Each command buffer in turn of a scene's first or second frame ended
    /// in error: the frame is not presented, one is owed though nothing
    /// moves, and it and the one after it are those of a demo in which
    /// nothing failed. GPU, only with `SPINEXT_REQUIRE_METAL=1`.
    ///
    /// Catches: a lost frame presented; a panic of a wait; nothing drawn
    /// until the next input; rasters or images of before used again; the
    /// scene given up as one that cannot be made.
    #[test]
    fn gpu_a_failure_is_drawn_over() {
        for (name, is_first) in [
            ("glyph", false),
            ("glyph", true),
            ("meadow", false),
            ("meadow", true),
            ("cards", false),
            ("cards", true),
        ] {
            let mut failed = 0;
            for n in 1.. {
                let what = format!("{name}, first {is_first}, command buffer {n}");
                let Some(mut s) = demo(name) else {
                    return;
                };
                let mut before = None;
                if !is_first {
                    before = update(&mut s, 10.0);
                    assert!(before.is_some(), "{what}: the first frame");
                    zoom(&mut s);
                }
                fail(&mut s, n);
                if update(&mut s, 10.5).is_some() {
                    // The frame has fewer.
                    assert_eq!(s.readout.error, None, "{what}");
                    break;
                }
                failed += 1;
                let error = s.readout.error.clone().unwrap_or_default();
                assert!(error.starts_with("the GPU failed: "), "{what}: {error}");
                if let Content::Playing(p) = &mut s.shown_scene.content {
                    p.toggle();
                }
                assert!(s.is_dirty(), "{what}: no frame owed");

                let next = update(&mut s, 11.0).expect("a frame after a failure");
                assert_eq!(s.readout.error, None, "{what}: the next frame");
                assert!(next == anew(name, &s), "{what}: the next frame");
                assert!(before.as_ref() != Some(&next), "{what}: nothing moved");

                if let Content::Playing(p) = &mut s.shown_scene.content {
                    p.toggle();
                }
                zoom(&mut s);
                for shown_at in [11.0, 11.25] {
                    // None at the second time of a scene that stands still.
                    if let Some(after) = update(&mut s, shown_at) {
                        assert!(after == anew(name, &s), "{what}: at {shown_at}");
                    }
                }
            }
            println!("{name}, first {is_first}: {failed} command buffers failed");
            assert!(failed > 0, "{name}, first {is_first}: nothing failed");
        }
    }

    /// A scene that plays by itself met by a failure while it is made is
    /// made again. GPU, only with `SPINEXT_REQUIRE_METAL=1`.
    ///
    /// Catches: the scene given up as one that cannot be made.
    #[test]
    fn gpu_a_failure_before_the_scene_is_made() {
        for name in ["meadow", "cards"] {
            let Some(mut s) = demo(name) else {
                return;
            };
            fail(&mut s, 1);
            let DemoRenderer::Metal(r) = s.stage.renderer() else {
                unreachable!("fail found metal's");
            };
            let frame = Frame::new(SurfaceSize::new(640, 400), spinext_core::Color::WHITE);
            let damage = [spinext_core::Rect::new(0, 0, 640, 400)];
            let token = r.render_in_place(&frame, TILE, &damage).expect("a render");
            assert!(token.try_wait().is_err());

            assert_eq!(update(&mut s, 10.0), None, "{name}");
            let next = update(&mut s, 10.5).expect("a frame after a failure");
            assert!(next == anew(name, &s), "{name}");
        }
    }

    /// After a second failure within a second nothing is drawn, however the
    /// scene moves, until a renderer key; that starts from the beginning.
    /// GPU, only with `SPINEXT_REQUIRE_METAL=1`.
    ///
    /// Catches: a demo that fails for ever; one that waits for no event; a
    /// new renderer that is not tried.
    #[test]
    fn gpu_the_demo_gives_up() {
        for name in ["glyph", "meadow"] {
            let Some(mut s) = demo(name) else {
                return;
            };
            for _ in 0..2 {
                // Long ago.
                s.failures.recovered = None;
                fail(&mut s, 1);
                assert_eq!(update(&mut s, 1.0), None);
                assert!(s.is_dirty(), "{name}: gave up at once");
                assert!(update(&mut s, 1.0).is_some(), "{name}");
                zoom(&mut s);
            }
            assert!(s.failures.recovered.is_some(), "{name}: no time kept");
            s.failures.recovered = Some(Instant::now());
            fail(&mut s, 1);
            assert_eq!(update(&mut s, 1.5), None);
            let error = s.readout.error.clone().unwrap_or_default();
            assert!(error.contains("stopped"), "{name}: {error}");

            zoom(&mut s);
            assert_eq!(update(&mut s, 2.0), None, "{name}: drawn");
            assert!(!s.is_dirty(), "{name}: not at rest");
            assert_eq!(s.readout.error, Some(error), "{name}: the error");

            s.command(Command::Renderer(RendererKind::Metal));
            let again = update(&mut s, 2.0).expect("a new renderer");
            assert!(again == anew(name, &s), "{name}: a new renderer");
            assert_eq!(s.readout.error, None);
        }
    }
}
