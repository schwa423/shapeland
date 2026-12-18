// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `app` subcommand's window (design/009, "The window"), macOS only.
//!
//! - The main thread runs the `winit` event loop only: it opens one
//!   window, not resizable, whose view gets a `CAMetalLayer` through
//!   `raw-window-metal` (`BGRA8Unorm`, `framebufferOnly` YES unless the
//!   run reads a frame back, opaque, the drawable the run's surface size,
//!   on the system's default Metal device), and records the window's
//!   occlusion: read from the window at its opening, at the run's start
//!   and end, and every change `winit` reports between.
//! - A render thread owns the renderers and the display: a
//!   `CAMetalDisplayLink` on its own run loop at 120 Hz ([`link`]) and the
//!   present P1 ([`present`]). It waits up to 3 s for the window to be
//!   visible and the harness frontmost, then runs the run's blocks with
//!   the thread profile as `run` does; the paced full redraws are
//!   display-paced and presented, the other blocks run as on the command
//!   line. Each block checks the layer's device is the renderer's (seam
//!   H2).
//! - A monitor thread reads the frontmost application every second while
//!   the blocks run (D-41: whether it is the harness goes to `runs.tsv`,
//!   another application's name only to `names.local.tsv`).
//!
//! When the render thread ends, by its blocks' end or an error, the event
//! loop exits; [`run_window`] returns the run's output with the window's
//! items and flags (`not-frontmost`, `occluded`, `readback-differs`).

pub mod link;
pub mod present;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::CGSize;
use objc2_metal::MTLCreateSystemDefaultDevice;
use objc2_quartz_core::CAMetalLayer;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use spinext_metal::metal::{Buffer, Device};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::state;
use crate::workloads::display::{first_swapped_difference, periods};
use crate::workloads::{Params, Profile, RunOutput, Unit, run_units_in};
use link::{DisplayLink, Update};
use present::{PIXEL_FORMAT, Presenter};

/// The display link's preferred rate, Hz.
pub const PREFERRED_HZ: f32 = 120.0;

/// How long the render thread waits for the window to be visible and the
/// harness frontmost before it starts the blocks anyway (the run is then
/// flagged).
const SETTLE_LIMIT: Duration = Duration::from_secs(3);

/// The window's display link, layer and present, owned by the render
/// thread.
pub(crate) struct Display {
    layer: Retained<CAMetalLayer>,
    link: DisplayLink,
    presenter: Option<Presenter>,
    width: u32,
    height: u32,
    period_s: f64,
    readback: Readback,
    periods: Vec<f64>,
    presents: u64,
}

/// The readback's progress.
enum Readback {
    /// Not asked for.
    Off,
    /// Asked for, no frame presented yet.
    Pending,
    /// Done: the first pixel that differs, `None` when every pixel equals.
    Done(Option<usize>),
}

impl Display {
    /// The display of `layer` for a surface of `width` by `height`, the
    /// display's period `period_ns` (the grid's slot), reading back the
    /// first presented frame when `readback`. Makes the display link on
    /// the calling thread's run loop.
    fn new(
        layer: Retained<CAMetalLayer>,
        (width, height): (u32, u32),
        period_ns: u64,
        readback: bool,
    ) -> Display {
        let link = DisplayLink::new(&layer, PREFERRED_HZ);
        Display {
            layer,
            link,
            presenter: None,
            width,
            height,
            period_s: period_ns as f64 / 1e9,
            readback: if readback {
                Readback::Pending
            } else {
                Readback::Off
            },
            periods: Vec::new(),
            presents: 0,
        }
    }

    /// The display's period the grid uses, seconds.
    pub(crate) fn period_s(&self) -> f64 {
        self.period_s
    }

    /// Starts a display-paced block whose renderer is on `device`: checks
    /// the layer is on the same device object (seam H2), makes the present
    /// on it if needed, sets the drawable's size again, resumes the
    /// display link.
    pub(crate) fn begin(&mut self, device: &Device) -> Result<(), String> {
        let layer_device = self.layer.device().ok_or("the layer has no device")?;
        if !std::ptr::eq(&*layer_device, device) {
            return Err("the layer's device is not the renderer's device (seam H2)".into());
        }
        if self.presenter.as_ref().is_none_or(|p| !p.is_on(device)) {
            self.presenter = Some(Presenter::new(device, self.width, self.height)?);
        }
        self.layer.setDrawableSize(CGSize {
            width: f64::from(self.width),
            height: f64::from(self.height),
        });
        self.link.set_paused(false);
        Ok(())
    }

    /// Ends a display-paced block: pauses the display link.
    pub(crate) fn end(&mut self) {
        self.link.set_paused(true);
    }

    /// The next display update, waiting at most `limit`.
    pub(crate) fn next(&self, limit: Duration) -> Result<Update, String> {
        self.link.next(limit)
    }

    /// Presents `target` to `u`'s drawable; the first present of a run
    /// with a readback reads the drawable back and compares it with
    /// `cpu` with red and blue swapped. Returns the present's GPU start
    /// and end, host seconds.
    pub(crate) fn present(
        &mut self,
        u: &Update,
        target: &Buffer,
        cpu: &[u8],
    ) -> Result<(f64, f64), String> {
        let presenter = self
            .presenter
            .as_ref()
            .ok_or("no present: no block began")?;
        let readback = matches!(self.readback, Readback::Pending);
        if readback && self.layer.framebufferOnly() {
            return Err("a readback with the layer's framebufferOnly YES".into());
        }
        let p = presenter.present(&u.drawable, target, readback)?;
        if let Some(bytes) = p.readback {
            self.readback = Readback::Done(first_swapped_difference(&bytes, cpu));
        }
        self.presents += 1;
        Ok(p.gpu)
    }

    /// Records a block's updates' target presentation times; returns their
    /// periods ([`periods`]).
    pub(crate) fn record_periods(&mut self, presentations: &[f64]) -> Vec<f64> {
        let p = periods(presentations);
        self.periods.extend(&p);
        p
    }

    /// The display's run items, the readback's result (`None` without
    /// one) and its flag.
    fn items(&self) -> (Vec<(String, String)>, Option<bool>) {
        let mut items = vec![
            (
                "window".to_string(),
                format!(
                    "{} x {} drawable, {PIXEL_FORMAT:?}, framebufferOnly {}, opaque, display link \
                     preferred {PREFERRED_HZ} Hz",
                    self.width,
                    self.height,
                    self.layer.framebufferOnly()
                ),
            ),
            (
                "display_period_measured_us".to_string(),
                crate::stats::median(&self.periods)
                    .map_or_else(|| "-".to_string(), |p| format!("{:.1}", p * 1e6)),
            ),
            (
                "display_updates_replaced".to_string(),
                self.link.replaced().to_string(),
            ),
            ("presents".to_string(), self.presents.to_string()),
        ];
        let readback = match self.readback {
            Readback::Off => None,
            Readback::Pending => {
                items.push(("readback".into(), "not run: no frame was presented".into()));
                Some(false)
            }
            Readback::Done(None) => {
                items.push((
                    "readback".into(),
                    "equal to cpu with red and blue swapped".into(),
                ));
                Some(true)
            }
            Readback::Done(Some(px)) => {
                items.push((
                    "readback".into(),
                    format!("differs from cpu with red and blue swapped at pixel {px}"),
                ));
                Some(false)
            }
        };
        (items, readback)
    }
}

/// What the window's run is asked to do.
struct Job {
    units: Vec<Unit>,
    params: Params,
    profile: Profile,
    display_period_ns: u64,
    readback: bool,
}

/// The main thread's events from the render thread.
#[derive(Clone, Copy, Debug)]
enum AppEvent {
    /// The blocks start.
    Started,
    /// The render thread is done.
    Done,
}

/// The window's visibility as read or reported, with the seconds since
/// the window opened.
#[derive(Default)]
struct Occlusion {
    /// `(seconds, when, visible)`: `when` is `open`, `start`, `change` or
    /// `end`; `visible` is `None` where it could not be read.
    log: Vec<(f64, &'static str, Option<bool>)>,
    /// The latest state.
    visible: Option<bool>,
}

/// What the main, render and monitor threads share.
struct Shared {
    opened: Instant,
    occlusion: Mutex<Occlusion>,
}

impl Shared {
    fn record(&self, when: &'static str, visible: Option<bool>) {
        let t = self.opened.elapsed().as_secs_f64();
        let mut o = self.occlusion.lock().expect("the occlusion log's lock");
        o.log.push((t, when, visible));
        if visible.is_some() {
            o.visible = visible;
        }
    }

    fn visible(&self) -> Option<bool> {
        self.occlusion
            .lock()
            .expect("the occlusion log's lock")
            .visible
    }
}

/// The layer, moved to the render thread.
struct SendLayer(Retained<CAMetalLayer>);

// SAFETY: a `CAMetalLayer` may be used from any thread (Core Animation's
// thread safety; `raw-window-metal`'s `Layer` is `Send` on the same
// grounds). The main thread does not touch it after the move.
unsafe impl Send for SendLayer {}

/// Whether the window of `view` (an `NSView`) is visible:
/// `NSWindow.occlusionState` has `NSWindowOcclusionStateVisible`. Main
/// thread only. `None` if the view has no window.
fn window_visible(view: NonNull<c_void>) -> Option<bool> {
    // SAFETY: `view` is the live `NSView` of the window `winit` made, read
    // on the main thread; `window` and `occlusionState` are `NSView`'s and
    // `NSWindow`'s documented methods.
    unsafe {
        let view: &AnyObject = view.cast().as_ref();
        let window: Option<Retained<AnyObject>> = msg_send![view, window];
        let state: usize = msg_send![&*window?, occlusionState];
        // NSWindowOcclusionStateVisible = 1 << 1.
        Some(state & (1 << 1) != 0)
    }
}

/// The event loop's state on the main thread.
struct App {
    proxy: EventLoopProxy<AppEvent>,
    job: Option<Job>,
    shared: Arc<Shared>,
    window: Option<Window>,
    render: Option<std::thread::JoinHandle<Result<RunOutput, String>>>,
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
        let (w, h) = (job.params.width, job.params.height);
        let window = event_loop
            .create_window(
                Window::default_attributes()
                    .with_title("spinext-timing")
                    .with_inner_size(PhysicalSize::new(w, h))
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
        layer.setFramebufferOnly(!job.readback);
        layer.setOpaque(true);
        layer.setDrawableSize(CGSize {
            width: f64::from(w),
            height: f64::from(h),
        });
        self.shared.record("open", window_visible(view));
        let layer = SendLayer(layer);
        let (proxy, shared) = (self.proxy.clone(), self.shared.clone());
        let render = std::thread::Builder::new()
            .name("spinext-timing-render".into())
            .spawn(move || render_main(job, layer, proxy, shared))
            .map_err(|e| format!("the render thread: {e}"))?;
        self.render = Some(render);
        Ok(())
    }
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

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let WindowEvent::Occluded(occluded) = event {
            self.shared.record("change", Some(!occluded));
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        let visible = self.view().and_then(window_visible);
        match event {
            AppEvent::Started => self.shared.record("start", visible),
            AppEvent::Done => {
                self.shared.record("end", visible);
                event_loop.exit();
            }
        }
    }
}

/// Sends [`AppEvent::Done`] when dropped, so that the event loop exits on
/// every path out of the render thread, a panic's included.
struct DoneOnDrop(EventLoopProxy<AppEvent>);

impl Drop for DoneOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send_event(AppEvent::Done);
    }
}

/// The frontmost application read every second on a thread of its own.
struct Monitor {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<Vec<(f64, Result<state::Frontmost, String>)>>,
}

impl Monitor {
    fn start(opened: Instant) -> Result<Monitor, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("spinext-timing-frontmost".into())
            .spawn(move || {
                let mut samples = Vec::new();
                loop {
                    let f = state::frontmost().map_err(|e| e.to_string());
                    samples.push((opened.elapsed().as_secs_f64(), f));
                    if flag.load(Ordering::Relaxed) {
                        return samples;
                    }
                    for _ in 0..20 {
                        if flag.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            })
            .map_err(|e| format!("the frontmost monitor: {e}"))?;
        Ok(Monitor { stop, thread })
    }

    /// Stops the monitor after one last reading; its readings.
    fn stop(self) -> Vec<(f64, Result<state::Frontmost, String>)> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.join().unwrap_or_default()
    }
}

/// Whether the frontmost application is this process.
fn harness_frontmost() -> bool {
    state::frontmost().is_ok_and(|f| f.pid == std::process::id())
}

/// The render thread: waits for the window to settle, runs the blocks on
/// the display, and returns the run's output with the display's and the
/// frontmost monitor's items, flags and names.
fn render_main(
    job: Job,
    layer: SendLayer,
    proxy: EventLoopProxy<AppEvent>,
    shared: Arc<Shared>,
) -> Result<RunOutput, String> {
    let _done = DoneOnDrop(proxy.clone());
    let settle = Instant::now();
    while settle.elapsed() < SETTLE_LIMIT {
        if shared.visible() == Some(true) && harness_frontmost() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let settled_ms = settle.elapsed().as_millis();
    let monitor = Monitor::start(shared.opened)?;
    let _ = proxy.send_event(AppEvent::Started);
    let mut display = Display::new(
        layer.0,
        (job.params.width, job.params.height),
        job.display_period_ns,
        job.readback,
    );
    let result = run_units_in(
        &job.units,
        &job.params,
        job.profile,
        job.display_period_ns,
        Some(&mut display),
    );
    let samples = monitor.stop();
    let mut output = result?;

    let (items, readback) = display.items();
    output.items.extend(items);
    output
        .items
        .push(("window_settle_ms".into(), settled_ms.to_string()));
    output.readback = readback;
    if readback == Some(false) {
        output.flags.push("readback-differs".into());
    }
    let own = std::process::id();
    let not_harness = samples
        .iter()
        .filter(|(_, f)| f.as_ref().is_ok_and(|f| f.pid != own))
        .count();
    let unavailable = samples.iter().filter(|(_, f)| f.is_err()).count();
    let throughout = !samples.is_empty() && not_harness == 0 && unavailable == 0;
    output.items.extend([
        ("frontmost_samples".to_string(), samples.len().to_string()),
        ("frontmost_not_harness".to_string(), not_harness.to_string()),
        ("frontmost_unavailable".to_string(), unavailable.to_string()),
        ("frontmost_throughout".to_string(), throughout.to_string()),
    ]);
    if !throughout {
        output.flags.push("not-frontmost".into());
    }
    for (t, f) in &samples {
        match f {
            Ok(f) if f.pid == own => {}
            Ok(f) => output
                .names
                .push((format!("frontmost at {t:.1} s"), f.to_string())),
            Err(e) => output
                .names
                .push((format!("frontmost at {t:.1} s"), e.clone())),
        }
    }
    Ok(output)
}

/// The occlusion items of `o`'s log and whether the window was occluded
/// (or its state unknown) at the run's start, end, or any change
/// between.
fn occlusion_items(o: &Occlusion) -> (Vec<(String, String)>, bool) {
    let show = |v: Option<bool>| match v {
        Some(true) => "visible",
        Some(false) => "occluded",
        None => "unknown",
    };
    let at = |when: &str| o.log.iter().find(|e| e.1 == when).map(|e| e.2);
    let (start, end) = (at("start").flatten(), at("end").flatten());
    let start_t = o.log.iter().find(|e| e.1 == "start").map_or(0.0, |e| e.0);
    let end_t = o
        .log
        .iter()
        .find(|e| e.1 == "end")
        .map_or(f64::INFINITY, |e| e.0);
    let changes: Vec<String> = o
        .log
        .iter()
        .filter(|e| e.1 == "change")
        .map(|e| format!("{:.2}s {}", e.0, show(e.2)))
        .collect();
    let occluded_between = o
        .log
        .iter()
        .any(|e| e.1 == "change" && e.0 >= start_t && e.0 <= end_t && e.2 == Some(false));
    let occluded = start != Some(true) || end != Some(true) || occluded_between;
    (
        vec![
            (
                "occlusion_open".to_string(),
                show(at("open").flatten()).to_string(),
            ),
            ("occlusion_start".to_string(), show(start).to_string()),
            ("occlusion_end".to_string(), show(end).to_string()),
            (
                "occlusion_changes".to_string(),
                if changes.is_empty() {
                    "none".to_string()
                } else {
                    changes.join("; ")
                },
            ),
            ("occluded_during_run".to_string(), occluded.to_string()),
        ],
        occluded,
    )
}

/// Runs `units` in a window on the calling thread, which must be the main
/// thread: opens the window, runs the event loop until the render thread
/// is done, and returns the run's output with the window's items: the
/// display's (`window`, `display_period_measured_us`,
/// `display_updates_replaced`, `presents`, `readback` with `--readback`),
/// `window_settle_ms`, the frontmost monitor's (`frontmost_samples`,
/// `frontmost_not_harness`, `frontmost_unavailable`,
/// `frontmost_throughout`) and the occlusion's (`occlusion_open`,
/// `occlusion_start`, `occlusion_end`, `occlusion_changes`,
/// `occluded_during_run`).
pub fn run_window(
    units: Vec<Unit>,
    params: Params,
    profile: Profile,
    display_period_ns: u64,
    readback: bool,
) -> Result<RunOutput, String> {
    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .map_err(|e| format!("the event loop: {e}"))?;
    let shared = Arc::new(Shared {
        opened: Instant::now(),
        occlusion: Mutex::new(Occlusion::default()),
    });
    let mut app = App {
        proxy: event_loop.create_proxy(),
        job: Some(Job {
            units,
            params,
            profile,
            display_period_ns,
            readback,
        }),
        shared: shared.clone(),
        window: None,
        render: None,
        error: None,
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("the event loop: {e}"))?;
    if let Some(e) = app.error.take() {
        return Err(e);
    }
    let render = app.render.take().ok_or("the window did not open")?;
    let mut output = render
        .join()
        .map_err(|_| "the render thread panicked".to_string())??;
    let (items, occluded) =
        occlusion_items(&shared.occlusion.lock().expect("the occlusion log's lock"));
    output.items.extend(items);
    if occluded {
        output.flags.push("occluded".into());
    }
    drop(app);
    Ok(output)
}
