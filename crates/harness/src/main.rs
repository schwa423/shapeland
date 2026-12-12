// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windowed macOS demo harness (design/002): bouncing shapes with
//! a-priori damage rects, driven through the double-buffer blit/render loop.
//!
//! Keys: **F** forces one `Full` frame (exercising the OQ-5 recovery path
//! live), **Esc** quits. Environment: `SHAPELAND_CHECK_BLITS=1` verifies the
//! blit-identity invariant by readback every frame (slow, debug only);
//! `SHAPELAND_DUMP_DIR` chooses where mismatch evidence goes.

mod demo;

use std::sync::Arc;

use demo::Demo;
use shapeland_damage::Damage;
use shapeland_frameloop::FrameLoop;
use shapeland_render::{Engine, Gpu, PresentSurface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

/// How often to print the counters, in frames.
const COUNTER_PERIOD: u64 = 300;

/// Everything that exists only while the window does.
struct Running {
    window: Arc<Window>,
    engine: Engine,
    surface: PresentSurface,
    frame_loop: FrameLoop<2>,
    demo: Demo,
    /// Set by the F key; the next frame renders `Full`.
    force_full: bool,
    last_counter_frames: u64,
}

#[derive(Default)]
struct App {
    running: Option<Running>,
}

impl App {
    fn start(&mut self, event_loop: &ActiveEventLoop) {
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title("shapeland harness — F: full frame, Esc: quit")
                        .with_inner_size(LogicalSize::new(960.0, 640.0)),
                )
                .expect("create window"),
        );
        let size = window.inner_size();
        let (gpu, surface) =
            Gpu::windowed(window.clone(), size.width, size.height).expect("GPU setup");
        let mut engine = Engine::for_surface(gpu, &surface);
        if std::env::var_os("SHAPELAND_CHECK_BLITS").is_some_and(|v| v == "1") {
            eprintln!("SHAPELAND_CHECK_BLITS=1: verifying blit identity by readback every frame");
            engine.set_check_blits(true);
        }
        eprintln!("adapter: {}", engine.adapter_summary());
        let demo = Demo::new(size.width, size.height);
        self.running = Some(Running {
            window,
            engine,
            surface,
            frame_loop: FrameLoop::new(),
            demo,
            force_full: false,
            last_counter_frames: 0,
        });
    }
}

impl Running {
    fn redraw(&mut self) {
        let (scene, mut damage) = self.demo.frame();
        if std::mem::take(&mut self.force_full) {
            damage = Damage::Full;
        }
        let report = self.engine.run_frame(&mut self.frame_loop, &scene, damage);
        self.engine.present(&mut self.surface, report.current);

        let c = self.engine.counters();
        if c.frames - self.last_counter_frames >= COUNTER_PERIOD {
            self.last_counter_frames = c.frames;
            let per = |v: u64| v as f64 / c.frames as f64;
            eprintln!(
                "{} frames: per frame avg {:.0} px blitted ({:.1} rects), \
                 {:.0} px rendered ({:.1} rects), {:.0} px copied out",
                c.frames,
                per(c.pixels_blitted),
                per(c.blit_rects),
                per(c.pixels_rendered),
                per(c.render_rects),
                per(c.pixels_copied_out),
            );
        }
        // Continuous animation: immediately schedule the next frame.
        self.window.request_redraw();
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.surface.resize(self.engine.gpu(), width, height);
        self.engine.resize(&mut self.frame_loop, width, height);
        self.demo.resize(width, height);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.running.is_none() {
            self.start(event_loop);
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(running) = &mut self.running else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => running.resize(size.width, size.height),
            WindowEvent::RedrawRequested => running.redraw(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => match logical_key {
                Key::Named(NamedKey::Escape) => event_loop.exit(),
                Key::Character(c) if c == "f" => {
                    eprintln!("forcing a Full frame");
                    running.force_full = true;
                }
                _ => {}
            },
            _ => {}
        }
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("create event loop");
    let mut app = App::default();
    event_loop.run_app(&mut app).expect("run event loop");
    if let Some(running) = &app.running {
        let c = running.engine.counters();
        eprintln!(
            "total: {} frames, {} px blitted, {} px rendered, {} px copied out",
            c.frames, c.pixels_blitted, c.pixels_rendered, c.pixels_copied_out
        );
    }
}
