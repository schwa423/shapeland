// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's window (design/013, "The view and the input", "Threads",
//! "Renderers and presentation", "The readout"), macOS only.
//!
//! The main thread runs the `winit` event loop: one window, not
//! resizable, with a `CAMetalLayer` as the `app` subcommand's (design/009,
//! "The window"), and forwards every input event over a channel; escape
//! or closing the window quits. A render thread owns `metal`, the
//! display link ([`crate::window::link`]) and the present
//! ([`crate::window::present`]). It applies the events at each display
//! update and renders only if the view changed: the frame
//! ([`super::frame::build_frame`]), `render_in_place`, `wait()`, the
//! present of the renderer's target buffer (seam H2), then the rasters
//! the frame replaced are released. With nothing to render it pauses the
//! display link and waits for the next event. The window title carries
//! the readout, at most four times a second.
//!
//! The demo reads no other process's state and writes no file (D-41).

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2_core_foundation::CGSize;
use objc2_metal::MTLCreateSystemDefaultDevice;
use objc2_quartz_core::CAMetalLayer;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use spinext_core::{Color, Renderer, SurfaceSize, TileSize};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::{Window, WindowId};

use super::frame::{DemoScene, RasterCache, build_frame, load_scene};
use super::scenes::{BenchScene, stroke_level};
use super::view::{Controller, FrameKind, Input, Key, Readout, View, frame_kind};
use crate::window::PREFERRED_HZ;
use crate::window::link::DisplayLink;
use crate::window::present::{PIXEL_FORMAT, Presenter};

/// The window's size, physical pixels (design/009's window).
pub const SIZE: (u32, u32) = (1280, 800);
/// The tile size (this step has no key to change it).
pub const TILE: TileSize = TileSize::T16;
/// The background: white, as a browser shows the files.
pub const BACKGROUND: Color = Color::WHITE;
/// The shortest time between two titles.
const TITLE_EVERY: Duration = Duration::from_millis(250);
/// How long the render thread waits for a display update before it
/// checks its channel again.
const UPDATE_LIMIT: Duration = Duration::from_secs(1);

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
    scene: BenchScene,
    text: String,
}

/// The event loop's state on the main thread.
struct App {
    proxy: EventLoopProxy<AppEvent>,
    job: Option<Job>,
    window: Option<Window>,
    input: Option<Sender<Input>>,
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
                    .with_inner_size(PhysicalSize::new(SIZE.0, SIZE.1))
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
            width: f64::from(SIZE.0),
            height: f64::from(SIZE.1),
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
    fn send(&mut self, event_loop: &ActiveEventLoop, input: Input) {
        if let Some(tx) = &self.input
            && tx.send(input).is_err()
        {
            event_loop.exit();
        }
    }
}

/// The view's input for a `winit` window event, if it is one.
fn input_of(event: &WindowEvent) -> Option<Input> {
    Some(match event {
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
                WKey::Character(c) => Key::from_char(c)?,
                _ => return None,
            })
        }
        _ => return None,
    })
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
    proxy: EventLoopProxy<AppEvent>,
    last: Option<Instant>,
    pending: Option<String>,
}

impl Titles {
    fn set(&mut self, title: String) {
        self.pending = Some(title);
        self.flush(false);
    }

    /// Sends the pending title if it is due (or `now`).
    fn flush(&mut self, now: bool) {
        let due = self.last.is_none_or(|l| l.elapsed() >= TITLE_EVERY);
        if (due || now)
            && let Some(t) = self.pending.take()
        {
            let _ = self.proxy.send_event(AppEvent::Title(t));
            self.last = Some(Instant::now());
        }
    }

    /// How long until the pending title is due; `None` without one.
    fn wait(&self) -> Option<Duration> {
        self.pending.as_ref()?;
        Some(
            self.last
                .map_or(Duration::ZERO, |l| TITLE_EVERY.saturating_sub(l.elapsed())),
        )
    }
}

/// The render thread's state.
struct Render {
    r: MetalRenderer,
    presenter: Presenter,
    link: DisplayLink,
    paused: bool,
    scene: DemoScene,
    text: String,
    bench: BenchScene,
    controller: Controller,
    cache: RasterCache,
    /// The view of the last frame drawn; `None` when the next is a full
    /// redraw.
    shown: Option<View>,
    readout: Readout,
    titles: Titles,
}

impl Render {
    fn title(&mut self) {
        let home = *self.controller.home();
        self.readout.set_view(&self.controller.view, &home);
        self.titles.set(self.readout.title());
    }

    fn pause(&mut self, paused: bool) {
        if self.paused != paused {
            self.link.set_paused(paused);
            self.paused = paused;
        }
    }

    /// Applies every event waiting; `false` when the main thread has gone.
    fn drain(&mut self, rx: &Receiver<Input>) -> bool {
        loop {
            match rx.try_recv() {
                Ok(i) => {
                    self.controller.apply(i);
                }
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
    }

    /// Reloads the scene's strokes when the zoom has entered another
    /// level; the old rasters are released.
    fn stroke_level(&mut self) {
        let level = stroke_level(self.controller.view.scale);
        if level == self.scene.level {
            return;
        }
        match load_scene(self.bench.name, &self.text, self.bench.home, level) {
            Ok(s) => {
                self.scene = s;
                for id in self.cache.take_all() {
                    if let Err(e) = self.r.release(id) {
                        self.readout.error = Some(format!("release: {e:?}"));
                    }
                }
                self.shown = None;
            }
            Err(e) => self.readout.error = Some(e),
        }
    }

    /// Draws the controller's view to `drawable`'s update, if it differs
    /// from the last frame's.
    fn frame(&mut self, update: &crate::window::link::Update) {
        self.stroke_level();
        let view = self.controller.view;
        let kind = frame_kind(self.shown.as_ref(), &view);
        if kind == FrameKind::Unchanged {
            return;
        }
        let t0 = Instant::now();
        let size = SurfaceSize::new(SIZE.0, SIZE.1);
        // The view is shown (or failed) either way: a failed frame is not
        // retried until the view changes; the previous frame stays.
        self.shown = Some(view);
        let built = match build_frame(
            &self.scene,
            &view,
            size,
            BACKGROUND,
            &mut self.r,
            &mut self.cache,
        ) {
            Ok(b) => b,
            Err(e) => {
                self.readout.error = Some(e);
                return;
            }
        };
        let token = match self
            .r
            .render_in_place(&built.frame, TILE, &built.frame.damage)
        {
            Ok(t) => t,
            Err(e) => {
                self.readout.error = Some(format!("render: {e:?}"));
                // The frame's rasters stay in the cache; the stale ones go.
                self.release(&built.stale);
                return;
            }
        };
        token.wait();
        let cpu_ms = t0.elapsed().as_secs_f64() * 1e3;
        let times = self.r.take_render_times();
        let present =
            self.presenter
                .present(&update.drawable, self.r.in_place_buffer(&token), false);
        drop(token);
        self.release(&built.stale);
        self.readout.kind = Some(kind);
        self.readout.prepared = built.prepared;
        self.readout.cpu_ms = cpu_ms;
        self.readout.gpu_ms =
            (!times.is_empty()).then(|| times.iter().map(|t| t.gpu_seconds).sum::<f64>() * 1e3);
        self.readout.error = present.err().map(|e| format!("present: {e}"));
    }

    fn release(&mut self, ids: &[spinext_core::RasterId]) {
        for id in ids {
            if let Err(e) = self.r.release(*id) {
                self.readout.error = Some(format!("release: {e:?}"));
            }
        }
    }
}

/// The render thread: loads the scene, then renders on display updates
/// while the view changes, until the main thread's channel closes.
fn render_main(
    job: Job,
    layer: SendLayer,
    rx: Receiver<Input>,
    proxy: EventLoopProxy<AppEvent>,
) -> Result<(), String> {
    let _done = DoneOnDrop(proxy.clone());
    let layer = layer.0;
    let mut r = MetalRenderer::new().ok_or("no Metal device")?;
    r.set_probe(false)?;
    let layer_device = layer.device().ok_or("the layer has no device")?;
    if !std::ptr::eq(&*layer_device, r.device()) {
        return Err("the layer's device is not the renderer's device (seam H2)".into());
    }
    let presenter = Presenter::new(r.device(), SIZE.0, SIZE.1)?;
    let link = DisplayLink::new(&layer, PREFERRED_HZ);
    // The home view, then the scene with its strokes at that zoom's level.
    let first = load_scene(job.scene.name, &job.text, job.scene.home, 0)?;
    let home = View::home(first.home, SIZE).ok_or("the scene's home rectangle is empty")?;
    let scene = match stroke_level(home.scale) {
        0 => first,
        level => load_scene(job.scene.name, &job.text, job.scene.home, level)?,
    };
    let mut s = Render {
        r,
        presenter,
        link,
        paused: true,
        scene,
        text: job.text,
        bench: job.scene,
        controller: Controller::new(home, SIZE),
        cache: RasterCache::new(),
        shown: None,
        readout: Readout {
            scene: job.scene.name.to_string(),
            renderer: "metal".to_string(),
            tile: TILE.pixels(),
            ..Readout::default()
        },
        titles: Titles {
            proxy,
            last: None,
            pending: None,
        },
    };
    s.title();
    loop {
        let dirty = s.shown != Some(s.controller.view);
        if !dirty {
            // Idle: no display updates; wait for an event (or the title).
            s.pause(true);
            let event = match s.titles.wait() {
                Some(d) => rx.recv_timeout(d),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(i) => {
                    s.controller.apply(i);
                }
                Err(RecvTimeoutError::Timeout) => s.titles.flush(true),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            if !s.drain(&rx) {
                return Ok(());
            }
            continue;
        }
        s.pause(false);
        let update = match s.link.next(UPDATE_LIMIT) {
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
        s.frame(&update);
        s.title();
    }
}

/// Runs the demo of `scene`, whose file's checked bytes are `bytes`, in a
/// window on the calling thread, which must be the main thread, until
/// escape or the window's close.
pub fn run(scene: BenchScene, bytes: Vec<u8>) -> Result<(), String> {
    let text = String::from_utf8(bytes).map_err(|e| format!("scene {}: {e}", scene.name))?;
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|e| format!("the event loop: {e}"))?;
    let mut app = App {
        proxy: event_loop.create_proxy(),
        job: Some(Job { scene, text }),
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
