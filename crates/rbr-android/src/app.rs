//! The app: the Android entry point, one window, its surface, and a frame that clears it.
//!
//! Android ends the surface whenever the app leaves the foreground (the home button, the screen locking, another
//! app): `suspended` drops the window and the surface, and `resumed` makes both again. Everything the screen holds
//! must therefore be rebuildable, which is why the GPU lives beside the window and not in a `static`.
//!
//! The frame is a clear until the game's own screens exist: the launcher's pages are milestone 3, the drive is
//! milestone 5 (`PORTING.md`).

use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::window::{Window, WindowId};

use crate::{crash, logging, paths, perf};

/// The colour the screen clears to until the launcher draws (a dark red, so that a black screen is never mistaken
/// for a frame).
const CLEAR: wgpu::Color = wgpu::Color { r: 0.12, g: 0.02, b: 0.03, a: 1.0 };

/// The Android entry point: `android-activity`'s native-activity glue calls it from `ANativeActivity_onCreate`.
// `AndroidApp` is the glue's own type, passed by value as its macro expects.
#[allow(improper_ctypes_definitions)]
#[no_mangle]
pub extern "C" fn android_main(app: android_activity::AndroidApp) {
    let private_logs = app.internal_data_path().unwrap_or_else(std::env::temp_dir).join("logs");
    let shared_logs = app.external_data_path().as_deref().and_then(paths::shared_media_dir).map(|dir| dir.join("logs"));
    let files = logging::init(&private_logs, shared_logs.as_deref());
    logging::install_panic_hook();
    if let Some(file) = files.shared.as_ref().or(files.private.as_ref()) {
        crash::install(file);
    }
    logging::info(&format!("rbr-android {} starting", env!("CARGO_PKG_VERSION")));
    match (&files.shared, &files.private) {
        (Some(shared), Some(private)) => {
            logging::info(&format!("log: {} (copy: {})", shared.display(), private.display()))
        }
        (Some(shared), None) => logging::info(&format!("log: {}", shared.display())),
        (None, Some(private)) => {
            logging::info(&format!("log: {} (no folder a file manager can open)", private.display()))
        }
        (None, None) => logging::error("no log file: nothing this run writes will outlive it"),
    }
    let event_loop = match EventLoop::builder().with_android_app(app).build() {
        Ok(event_loop) => event_loop,
        Err(e) => {
            logging::error(&format!("event loop: {e}"));
            return;
        }
    };
    let mut shell = Shell::default();
    if let Err(e) = event_loop.run_app(&mut shell) {
        logging::error(&format!("event loop: {e}"));
    }
    logging::info("event loop ended");
}

/// The window and the surface that draws to it, or neither before the app is resumed.
#[derive(Default)]
struct Shell {
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
}

/// The surface and the device that draws to it.
struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    frames: perf::FrameTimes,
    last_frame: Option<Instant>,
}

impl ApplicationHandler for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        match self.open(event_loop) {
            Ok(()) => logging::info("window and surface ready"),
            Err(e) => {
                logging::error(&format!("window: {e}"));
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.gpu = None;
        self.window = None;
        logging::info("suspended");
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _window: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.resize(size),
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }
}

impl Shell {
    /// Makes the window, its surface and the device, and draws the first frame.
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let attributes = Window::default_attributes().with_title("ReRBR");
        let window = Arc::new(event_loop.create_window(attributes).map_err(|e| e.to_string())?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = futures_executor::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        logging::info(&format!("adapter: {:?}", adapter.get_info()));
        let (device, queue) = futures_executor::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("no GPU device: {e}"))?;
        let capabilities = surface.get_capabilities(&adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| capabilities.formats.first().copied())
            .ok_or("the surface has no formats")?;
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: capabilities.alpha_modes[0],
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);
        logging::info(&format!("surface {}x{} {format:?}", config.width, config.height));
        self.window = Some(window);
        self.gpu = Some(Gpu { surface, device, queue, config, frames: perf::FrameTimes::default(), last_frame: None });
        self.redraw();
        Ok(())
    }

    /// The surface's size follows the window's (the screen's, on Android).
    fn resize(&mut self, size: winit::dpi::PhysicalSize<u32>) {
        let Some(gpu) = &mut self.gpu else { return };
        if size.width == 0 || size.height == 0 {
            return;
        }
        gpu.config.width = size.width;
        gpu.config.height = size.height;
        gpu.surface.configure(&gpu.device, &gpu.config);
        logging::info(&format!("surface {}x{}", size.width, size.height));
        self.redraw();
    }

    fn redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Clears the screen to [`CLEAR`].
    fn draw(&mut self) {
        let (Some(window), Some(gpu)) = (&self.window, &mut self.gpu) else { return };
        let now = Instant::now();
        if let Some(last) = gpu.last_frame {
            gpu.frames.record(now, now.saturating_duration_since(last));
        }
        gpu.last_frame = Some(now);
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            other => {
                logging::info(&format!("frame skipped: {other:?}"));
                return;
            }
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("clear") });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(CLEAR), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
        }
        gpu.queue.submit(Some(encoder.finish()));
        gpu.queue.present(frame);
        if let Some(line) = gpu.frames.summary(now) {
            logging::info(&line);
        }
        window.request_redraw();
    }
}
