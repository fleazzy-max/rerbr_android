//! The app: the Android entry point, one window, its surface, and a frame that clears it.
//!
//! Android ends the surface whenever the app leaves the foreground (the home button, the screen locking, another
//! app): `suspended` drops the window and the surface, and `resumed` makes both again. Everything the screen holds
//! must therefore be rebuildable, which is why the GPU lives beside the window and not in a `static`.
//!
//! The frame is a clear until the game's own screens exist: the launcher's pages are milestone 3, the drive is
//! milestone 5 (`PORTING.md`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use winit::application::ApplicationHandler;
use winit::event::{TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::window::{Window, WindowId};

use crate::{content, crash, game, logging, paths, perf, quality, render, settings, sim, stage, touch, ui};

/// How often the status line is rewritten: often enough to be live, rarely enough not to cost a JNI call a frame.
const STATUS_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// How often the frame rate and the memory on the overlay are refreshed.
const HUD_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// The file the folder picker leaves the chosen path in (`Picker.RESULT` in `RerbrActivity`'s package).
const PICKED: &str = "picked_folder.txt";

/// The colour the screen clears to when nothing is touched (a dark red, so that a black screen is never mistaken for
/// a frame).
const CLEAR: wgpu::Color = wgpu::Color { r: 0.12, g: 0.02, b: 0.03, a: 1.0 };

/// What the controls make the screen show, until the launcher and the game draw: the steering strip brightens to the
/// right, the throttle turns the screen green, the brake blue, the handbrake white.
///
/// It is how a touch is seen without a renderer, and it is the one place the controls are used until milestone 5.
fn clear_colour(controls: touch::Controls) -> wgpu::Color {
    let steering = f64::from((controls.steering + 1.0) / 2.0);
    let throttle = f64::from(controls.throttle);
    let brake = f64::from(controls.brake);
    let handbrake = if controls.handbrake { 0.4 } else { 0.0 };
    wgpu::Color {
        r: CLEAR.r + 0.35 * steering + handbrake,
        g: CLEAR.g + 0.75 * throttle + handbrake,
        b: CLEAR.b + 0.75 * brake + handbrake,
        a: CLEAR.a,
    }
}

/// The Android entry point: `android-activity`'s native-activity glue calls it from `ANativeActivity_onCreate`.
// `AndroidApp` is the glue's own type, passed by value as its macro expects.
#[allow(improper_ctypes_definitions)]
#[no_mangle]
pub extern "C" fn android_main(app: android_activity::AndroidApp) {
    let data = app.internal_data_path().unwrap_or_else(std::env::temp_dir);
    let private_logs = data.join("logs");
    let shared_logs = app.external_data_path().as_deref().and_then(paths::log_dir);
    let shared_settings = app.external_data_path().as_deref().and_then(paths::settings_file);
    let files = logging::init(&private_logs, shared_logs.as_deref());
    logging::install_panic_hook();
    if let Some(file) = files.shared.as_ref().or(files.private.as_ref()) {
        crash::install(file);
    }
    logging::info(&format!("rbr-android {} ({}) starting", env!("CARGO_PKG_VERSION"), env!("RBR_COMMIT")));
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
    let log = files.shared.clone().or_else(|| files.private.clone());
    let event_loop = match EventLoop::builder().with_android_app(app.clone()).build() {
        Ok(event_loop) => event_loop,
        Err(e) => {
            // winit keeps one event loop per process, so this is a launch in a process that outlived its activity.
            // The activity is alive, so the reason can be shown; then the process ends and the next launch is a new
            // one. (`RerbrActivity` ends the process with the activity, so this is the leftover case.)
            logging::error(&format!("event loop: {e}"));
            let text = ui::message("ReRBR could not start its event loop", &e.to_string(), log.as_deref());
            ui::show_and_wait(&app, &text);
            end_process("the event loop could not be made");
        }
    };
    let mut shell = Shell {
        app: Some(app),
        log,
        data: data.clone(),
        settings: settings_paths(&data, shared_settings.as_deref()),
        ..Shell::default()
    };
    let settings_text = shell.settings_text();
    shell.layout = settings_text.as_deref().map_or_else(touch::Layout::default, touch::Layout::from_settings);
    shell.hud_on = settings_text.as_deref().is_none_or(|text| !settings::off(text, "hud"));
    shell.stage_camera = settings_text.as_deref().map_or(stage::FRAMING, settings::stage_camera);
    shell.stage_setting = settings_text.as_deref().and_then(settings::stage);
    shell.survey_on = settings_text.as_deref().is_some_and(settings::survey);
    shell.physics_on = settings_text.as_deref().is_none_or(|text| !settings::off(text, "physics"));
    shell.tyre = settings_text.as_deref().and_then(settings::tyre);
    shell.step = settings_text.as_deref().and_then(settings::step);
    logging::info(&format!(
        "stage setting: {} (stage = in settings.txt)",
        shell.stage_setting.as_deref().unwrap_or("none, the first stage whose textures exist")
    ));
    logging::info(&format!("survey: {} (survey = on in settings.txt)", if shell.survey_on { "on" } else { "off" }));
    logging::info(&format!(
        "physics: the game's own physics {} (physics = off in settings.txt keeps the app's own model)",
        if shell.physics_on { "drives the car" } else { "is off, the app's own model drives" }
    ));
    logging::info(&format!(
        "physics: tyre {} (tyre = in settings.txt)",
        shell.tyre.map_or_else(|| "the game's own table picks it".to_owned(), |tyre| tyre.to_string())
    ));
    shell.stage_line = "stage: none".to_owned();
    shell.car_line = "car: none".to_owned();
    logging::info(&format!(
        "stage camera: framing x{:.2} (stage_camera in settings.txt, {} to {})",
        shell.stage_camera,
        *stage::FRAMING_RANGE.start(),
        *stage::FRAMING_RANGE.end()
    ));
    logging::info(&format!("overlay: {}", if shell.hud_on { "on" } else { "off (hud = off)" }));
    if let Err(e) = event_loop.run_app(&mut shell) {
        logging::error(&format!("event loop: {e}"));
    }
    end_process("the event loop ended");
}

/// Ends the process, because winit cannot build a second event loop in one: a process that outlives its loop can
/// never start the app again (`EventLoop can't be recreated`, the A04e's relaunch failure).
fn end_process(reason: &str) -> ! {
    logging::info(&format!("ending the process: {reason}"));
    std::process::exit(0)
}

/// The backends tried in order: Vulkan first (the A04e has it), then OpenGL ES for a phone whose Vulkan driver
/// refuses the surface or the device.
const BACKENDS: [(wgpu::Backends, &str); 2] = [(wgpu::Backends::VULKAN, "Vulkan"), (wgpu::Backends::GL, "OpenGL ES")];

/// The GPU, by the first backend that gives one: an instance, a surface on it, and an adapter that can draw to it.
///
/// A backend that fails is logged and the next one is tried, because a phone whose Vulkan driver is present but
/// unusable still has OpenGL ES, and a phone with neither still has the software adapter: a slow screen beats a
/// closed app.
fn open_gpu(window: &Arc<Window>) -> Result<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter), String> {
    let mut failures = Vec::new();
    for (backends, name) in BACKENDS {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle_from_env()
        });
        let surface = match instance.create_surface(window.clone()) {
            Ok(surface) => surface,
            Err(e) => {
                failures.push(format!("{name}: no surface: {e}"));
                continue;
            }
        };
        for fallback in [false, true] {
            let request = futures_executor::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: fallback,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            }));
            match request {
                Ok(adapter) => {
                    logging::info(&format!("backend: {name}{}", if fallback { " (software adapter)" } else { "" }));
                    return Ok((instance, surface, adapter));
                }
                Err(e) => failures.push(format!("{name}{}: {e}", if fallback { " (software)" } else { "" })),
            }
        }
    }
    Err(format!("no GPU adapter on any backend ({})", failures.join("; ")))
}

/// The surface's size: the screen scaled for the quality level, then fitted inside the GPU's largest texture.
fn fit(size: winit::dpi::PhysicalSize<u32>, quality: quality::Quality, max_dimension: u32) -> (u32, u32) {
    let (width, height) = quality::scaled_size(size.width, size.height, quality.render_scale());
    quality::fit_within(width, height, max_dimension)
}

/// Where `settings.txt` may be, best first: the media folder, then the app's own folder.
///
/// The shared path is passed in whole. Taking it from the log folder's parent is what moved the settings into `rbr/`
/// when the logs moved there, and the game then looked in `rbr/rbr`.
fn settings_paths(data: &std::path::Path, shared_settings: Option<&std::path::Path>) -> Vec<PathBuf> {
    shared_settings.map(std::path::Path::to_path_buf).into_iter().chain([data.join("settings.txt")]).collect()
}

/// The game's own physics, driving the car: a driver thread on arm64 and nothing at all elsewhere (the emulator's
/// x86_64 has no `ispc_rt` kernel, so there is no boot to keep alive).
///
/// The car is drawn where the physics puts it from the first pose it gives, and the app's own bicycle model steps again
/// only if the boot fails: `physics = off` in `settings.txt` is the way back to it.
#[derive(Default)]
// Where the game's physics is not built, two of these are never written: nothing is handed over and nothing stops.
#[cfg_attr(not(all(target_os = "android", target_arch = "aarch64")), allow(dead_code))]
struct Physics {
    /// Set once the stage and the car have been handed over, so they are handed over once and not every frame.
    asked: bool,
    /// Why it stopped, once it has: said once.
    stopped: bool,
    /// The last line the physics said about itself, for the overlay.
    line: String,
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    driver: Option<crate::driver::Driver>,
}

impl Physics {
    /// Hands the stage and the car to the game's physics, once, on its own thread.
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    fn start(&mut self, install: std::path::PathBuf, stage: String, car: u32, tyre: Option<u32>, step: Option<f32>) {
        if self.asked {
            return;
        }
        self.asked = true;
        logging::info(&format!(
            "physics: the game's own physics drives the car from here ({stage}, car {car}); physics = off in \
             settings.txt keeps the app's own model"
        ));
        self.line = "physics: booting the game's own physics".to_owned();
        self.driver = Some(crate::driver::Driver::start(install, stage, car, tyre, step));
    }

    /// Nothing to hand over where the game's physics is not built.
    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    fn start(
        &mut self,
        _install: std::path::PathBuf,
        _stage: String,
        _car: u32,
        _tyre: Option<u32>,
        _step: Option<f32>,
    ) {
    }

    /// Gives the physics this frame's thumbs and takes the pose it has given since the last frame.
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    fn drive(&mut self, controls: &touch::Controls) -> Option<sim::Placed> {
        let Some(driver) = self.driver.as_ref() else { return None };
        driver.set_inputs(crate::driver::Inputs {
            steering: controls.steering,
            throttle: controls.throttle,
            brake: controls.brake,
            handbrake: if controls.handbrake { 1.0 } else { 0.0 },
            recover: controls.recover,
        });
        self.line = if driver.ready() {
            driver.line()
        } else {
            format!("physics: booting the game's own physics, {:.0} s", driver.waited())
        };
        let pose = driver.take_pose();
        if let Some(reason) = driver.failed() {
            self.driver = None;
            if !self.stopped {
                self.stopped = true;
                logging::error(&format!("physics: {reason}; the app's own model drives again"));
            }
        }
        pose
    }

    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    fn drive(&mut self, _controls: &touch::Controls) -> Option<sim::Placed> {
        None
    }

    /// Whether the physics—not the app's own model—is what moves the car: true from the moment the boot answers.
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    fn driving(&self) -> bool {
        self.driver.as_ref().is_some_and(|driver| driver.ready())
    }

    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    fn driving(&self) -> bool {
        false
    }

    /// Whether the car is waiting for the boot: the physics is up and has not answered yet, so nothing else may move
    /// the car — driving it for fourteen seconds and then teleporting it to the start is worse than waiting.
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    fn booting(&self) -> bool {
        self.driver.as_ref().is_some_and(|driver| !driver.ready())
    }

    #[cfg(not(all(target_os = "android", target_arch = "aarch64")))]
    fn booting(&self) -> bool {
        false
    }
}

/// The window and the surface that draws to it, or neither before the app is resumed.
#[derive(Default)]
struct Shell {
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    controls: touch::TouchControls,
    shown: touch::Controls,
    /// The places a `settings.txt` may be, best first: the folder a file manager can reach, then the app's own.
    settings: Vec<PathBuf>,
    /// The activity, for the things that must be said without a GPU.
    app: Option<android_activity::AndroidApp>,
    /// The app's own folder, where the folder picker leaves its answer (`Picker.RESULT`).
    data: PathBuf,
    /// The folder the game files are read from, once one is known.
    game: Option<PathBuf>,
    /// The installed game and any mods over it, once a folder is known.
    content: Option<content::Content>,
    /// When the overlay was last updated, and how many frames had been presented then.
    hud: Option<(Instant, u32)>,
    /// What the game's own lists name, once they have been read.
    lists: Option<game::Lists>,
    /// The touch layout the player set, read from `settings.txt` at startup.
    layout: touch::Layout,
    /// Whether the frame-rate overlay is wanted (`hud = off` turns it off).
    hud_on: bool,
    /// The fixed step the physics runs on, and the body it moves until a stage is loaded.
    clock: sim::Clock,
    body: sim::Body,
    /// When the last frame was, for the physics step.
    last_frame: Option<Instant>,
    /// When the status line was last written.
    status_at: Option<Instant>,
    /// Whether the overlay's failure has already been reported, so the report is shown once and not every frame.
    overlay_reported: bool,
    /// The status line as it was last written, drawn by the renderer as well as the Java overlay.
    status_line: String,
    /// Whether the control overlay has been reported as drawn, so the log says so once.
    controls_logged: std::cell::Cell<bool>,
    /// What the stage turned out to be: its name and its size, or why it could not be read.
    stage_line: String,
    /// The stage's triangles and start, once one has been read: the scene uploads them when it is built.
    stage_loaded: Option<stage::Loaded>,
    /// The stage's surface, for the car to stand on: built off the render thread with the stage.
    terrain: Option<crate::terrain::Field>,
    /// The stage's pictures, kept so a rebuilt scene gets them back: the GPU is thrown away when the app is suspended,
    /// the pictures are not.
    stage_textures: crate::textures::Loaded,
    /// Said once: the height the car was first found standing on.
    ground_logged: bool,
    /// How far the car's origin stands above the ground it rests on, from the model's own lowest point.
    car_lift: f32,
    /// The stage's name in the game's lists (`track-10_O`), which the game's physics boots by.
    stage_id: Option<String>,
    /// The game's own physics driving the car: booted once, when the stage and the car are both up.
    physics: Physics,
    /// The last pose the physics gave, kept between poses and used to place the car.
    physics_pose: Option<sim::Placed>,
    /// Whether the physics drives the car at all: `physics = off` in `settings.txt` keeps the bicycle model.
    physics_on: bool,
    /// The tyre the player asked for (`tyre =`), else the game's own table's choice.
    tyre: Option<u32>,
    /// The physics step the player asked for (`step =`), else the image's own.
    step: Option<f32>,
    /// What the controls view was last told, so a repaint is asked for only when a thumb asks for something new.
    controls_shown: Option<[f32; 5]>,
    /// Whether the view has been drawn once, and whether a failure has been logged once: two lines for the log.
    controls_drawn: bool,
    controls_reported: bool,
    /// The stage camera's distance multiplier (`stage_camera` in `settings.txt`), read at every start.
    stage_camera: f32,
    /// The stage whose files read (`track-4_E`) and the install root it was read under. The texture archive and the
    /// `.ini` are looked up from these — under `Maps`, matched ignoring case — not from the list's spelling.
    /// The status line last handed to the renderer, and the CPU time the frame's own work took: the two numbers that say
    /// whether a slow frame is this side or the GPU's.
    status_shown: std::cell::RefCell<Option<String>>,
    frame_cpu: std::cell::Cell<(u128, u32)>,
    /// Nanoseconds spent waiting for the display in `get_current_texture`, and the frames they were spent over.
    present_wait: std::cell::Cell<(u128, u32)>,
    /// The stage `settings.txt` names, and whether the archive survey was asked for: neither runs unless asked.
    stage_setting: Option<String>,
    survey_on: bool,
    /// Textures are loaded once, after the first frame, so a slow read can never leave the screen blank.
    /// What the loader thread has sent and the frame has not yet applied. `None` until the game folder is known.
    loading: Option<std::sync::mpsc::Receiver<crate::loader::Ready>>,
    /// The stage the frame is drawing, so the pictures that follow can be uploaded against the same geometry.
    stage_shown: bool,
    /// The car's triangles, once one has been read, and the line the overlay says about it.
    car_loaded: Option<crate::car::Loaded>,
    /// Where the car is and how fast it is going, once it has been put on the stage.
    driving: Option<crate::drive::Car>,
    car_line: String,
    stage_key: Option<String>,
    stage_install: Option<std::path::PathBuf>,
    /// The log a failure points at.
    log: Option<PathBuf>,
    /// A startup failure is said once, not on every resume that retries.
    error_shown: bool,
}

/// The surface and the device that draws to it.
struct Gpu {
    /// Kept so the surface's instance outlives the surface.
    _instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    quality: quality::Quality,
    /// Drops the level when the phone cannot hold the target frame rate.
    auto: quality::Auto,
    /// The adapter's largest texture on a side: nothing drawn may exceed it.
    max_dimension: u32,
    frames: perf::FrameTimes,
    /// Frames handed to the compositor, so the log says when the screen first had something on it.
    presented: u32,
    /// The scene, made once the surface exists.
    scene: Option<render::Scene>,
    /// Set when the scene could not be made, so the failure is said once and not every frame.
    scene_failed: bool,
    last_frame: Option<Instant>,
}

impl ApplicationHandler for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // A folder chosen while the app was away is applied first: it is cheap, and it is what the dialog asked for.
        self.take_picked();
        if self.window.is_some() {
            return;
        }
        // A panic while the GPU is set up would unwind out of an `extern "C"` frame and abort; the panic hook has
        // already written it to the log, so the app can close cleanly instead and leave the log readable.
        let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.open(event_loop)));
        match opened {
            Ok(Ok(())) => {
                logging::info("window and surface ready");
                self.error_shown = false;
                self.report_game();
            }
            Ok(Err(e)) => self.failed(event_loop, "The window and the GPU could not be made", &e),
            Err(_) => self.failed(event_loop, "The app failed while making the window", "the backtrace is in the log"),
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
            WindowEvent::Touch(touch) => self.touch(touch),
            WindowEvent::RedrawRequested => self.draw(),
            _ => {}
        }
    }
}

impl Shell {
    /// Says a startup failure on the screen, and leaves the loop running: the dialog's Close finishes the activity,
    /// and the activity's end is what ends the loop and the process.
    ///
    /// Without a dialog there is nothing to look at, so the app closes instead of sitting on a black screen.
    fn failed(&mut self, event_loop: &ActiveEventLoop, what: &str, detail: &str) {
        logging::error(&format!("startup: {what}: {detail}"));
        if self.error_shown {
            return;
        }
        self.error_shown = true;
        let text = ui::message(what, detail, self.log.as_deref());
        if !self.app.as_ref().is_some_and(|app| ui::show(app, &text)) {
            logging::error("startup: no dialog could be shown; closing");
            event_loop.exit();
        }
    }

    /// Makes the window, its surface and the device, and draws the first frame.
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let attributes = Window::default_attributes().with_title("ReRBR");
        let window = Arc::new(event_loop.create_window(attributes).map_err(|e| e.to_string())?);
        let (instance, surface, adapter) = open_gpu(&window)?;
        let info = adapter.get_info();
        logging::info(&format!("adapter: {info:?}"));
        // Ask for exactly what this GPU reports. `DeviceDescriptor::default()` asks for wgpu's own idea of a device
        // (8192-pixel textures), which a phone with 4096 refuses outright: the A04e's PowerVR GE8320 is one.
        let limits = adapter.limits();
        logging::info(&format!(
            "adapter limits: texture {}x{}, array layers {}, buffer {} bytes, storage buffer {} bytes",
            limits.max_texture_dimension_2d,
            limits.max_texture_dimension_2d,
            limits.max_texture_array_layers,
            limits.max_buffer_size,
            limits.max_storage_buffer_binding_size
        ));
        let descriptor = wgpu::DeviceDescriptor {
            label: Some("rbr"),
            required_features: wgpu::Features::empty(),
            required_limits: limits.clone(),
            ..Default::default()
        };
        let (device, queue) = futures_executor::block_on(adapter.request_device(&descriptor))
            .map_err(|e| format!("no GPU device: {e}"))?;
        let max_dimension = limits.max_texture_dimension_2d;
        let capabilities = surface.get_capabilities(&adapter);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
            .or_else(|| capabilities.formats.first().copied())
            .ok_or("the surface has no formats")?;
        let settings = self.settings_text();
        let from_file = settings.as_deref().and_then(quality::parse_settings);
        let crash_test = settings.as_deref().is_some_and(|text| settings::flag(text, "crash_test"));
        if settings.is_none() {
            // Leave the file where it can be edited on the phone; a folder that refuses it is not a failure.
            if let Some(path) = self.settings.first() {
                let _ = std::fs::write(path, settings::TEMPLATE);
            }
        }
        let software = info.device_type == wgpu::DeviceType::Cpu;
        let chosen = quality::choose(&info.name, software, from_file.map(|quality| quality.name()));
        let source = if from_file.is_some() {
            "settings.txt"
        } else if software {
            "a software renderer"
        } else {
            "the adapter's name"
        };
        logging::info(&format!(
            "quality: {} (render scale {:.2}, {} frames in flight, chosen from {source})",
            chosen.name(),
            chosen.render_scale(),
            chosen.frames_in_flight()
        ));
        let size = window.inner_size();
        let (width, height) = fit(size, chosen, max_dimension);
        // A steady 30 fps on a 60 Hz screen is what `Fifo` gives a frame that takes between 16.7 and 33.3 ms, so the
        // mode has to be visible and changeable to tell a vsync step from a cap. The default is unchanged.
        let asked = self.settings_text().as_deref().and_then(settings::present);
        let wanted = match asked {
            Some(settings::Present::Mailbox) => wgpu::PresentMode::Mailbox,
            Some(settings::Present::Immediate) => wgpu::PresentMode::Immediate,
            Some(settings::Present::Fifo) | None => wgpu::PresentMode::Fifo,
        };
        let present_mode = if capabilities.present_modes.contains(&wanted) {
            wanted
        } else {
            logging::info(&format!("present: {wanted:?} is not offered, using Fifo"));
            wgpu::PresentMode::Fifo
        };
        logging::info(&format!(
            "present: {present_mode:?} of {:?} offered by the surface ({} asked for)",
            capabilities.present_modes,
            match asked {
                Some(settings::Present::Mailbox) => "mailbox",
                Some(settings::Present::Immediate) => "immediate",
                Some(settings::Present::Fifo) => "fifo",
                None => "nothing, so fifo",
            }
        ));
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode,
            alpha_mode: capabilities.alpha_modes[0],
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
            desired_maximum_frame_latency: chosen.frames_in_flight(),
        };
        surface.configure(&device, &config);
        logging::info(&format!(
            "surface {}x{} {format:?} of a {}x{} screen, at most {max_dimension} on a side",
            config.width, config.height, size.width, size.height
        ));
        if crash_test {
            logging::info("crash test: the log gets a SIGSEGV line in two seconds, on purpose (settings.txt)");
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(2));
                // SAFETY: the handler in `crash` is installed, and `crash_test = 1` in settings.txt asked for this.
                unsafe { libc::raise(libc::SIGSEGV) };
            });
        }
        self.controls = touch::TouchControls::with_layout(size.width as f32, size.height as f32, self.layout);
        logging::info(&format!("touch layout: {}", self.layout.line()));
        self.window = Some(window);
        self.gpu = Some(Gpu {
            _instance: instance,
            surface,
            device,
            queue,
            config,
            quality: chosen,
            auto: quality::Auto::default(),
            max_dimension,
            frames: perf::FrameTimes::default(),
            presented: 0,
            scene: None,
            scene_failed: false,
            last_frame: None,
        });
        self.redraw();
        Ok(())
    }

    /// The folder the picker left behind, if any: checked before it is kept, so a wrong folder is named rather than
    /// half-used. The file is removed either way, so a choice is applied once.
    fn take_picked(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.data.join(PICKED)) else { return };
        let _ = std::fs::remove_file(self.data.join(PICKED));
        let path = text.trim();
        if path.is_empty() {
            logging::error("picker: no folder chosen (or it has no path the app can read)");
            return;
        }
        let folder = PathBuf::from(path);
        let report = game::check(&folder);
        if report.ready() {
            logging::info(&format!("picker: {} — {}", folder.display(), report.line()));
            self.save_game(&folder);
        } else {
            logging::error(&format!("picker: {} is not the game — {}", folder.display(), report.line()));
        }
        self.game = Some(folder);
        // The report below says what is missing, if anything.
        self.error_shown = false;
    }

    /// Writes `game = <folder>` into the settings file a file manager can reach, keeping every other line.
    fn save_game(&self, folder: &std::path::Path) {
        let Some(path) = self.settings.first() else { return };
        let text = std::fs::read_to_string(path).unwrap_or_else(|_| settings::TEMPLATE.to_owned());
        let text = settings::set(&text, "game", &folder.display().to_string());
        match std::fs::write(path, text) {
            Ok(()) => logging::info(&format!("settings: game = {} in {}", folder.display(), path.display())),
            Err(e) => logging::error(&format!("settings: {}: {e}", path.display())),
        }
    }

    /// The first `settings.txt` that reads, best first.
    fn settings_text(&self) -> Option<String> {
        self.settings.iter().find_map(|path| std::fs::read_to_string(path).ok())
    }

    /// The folder the game files are read from: `game` in `settings.txt`, else the `rbr` folder beside the settings
    /// file — `Android/media/dev.rerbr.android/rbr`, which no permission is needed to read.
    fn game_folder(&self) -> Option<PathBuf> {
        let chosen = self.settings_text().and_then(|text| settings::value(&text, "game").map(PathBuf::from));
        // Where the installer puts it, whether or not settings.txt says so: an install made before a settings file
        // existed, or after one was lost, is found again without being moved or reinstalled.
        let installed =
            self.app.as_ref().and_then(|app| app.external_data_path()).and_then(|path| paths::game_dir(&path));
        chosen
            .filter(|dir| dir.is_dir())
            .or_else(|| installed.filter(|dir| dir.is_dir()))
            .or_else(|| self.settings.first()?.parent().map(|dir| dir.join("rbr")))
    }

    /// Says whether the game files are there, and asks for the folder when they are not: once per resume.
    fn report_game(&mut self) {
        let Some(folder) = self.game.clone().or_else(|| self.game_folder()) else {
            logging::error("game files: no folder to look in");
            return;
        };
        let report = game::check(&folder);
        self.game = Some(folder.clone());
        let mods = folder.parent().map(|parent| parent.join("rbr-mods")).unwrap_or_else(|| folder.join("rbr-mods"));
        let content = content::Content::discover(
            &folder,
            &mods,
            content::Limits::for_adapter(self.gpu.as_ref().map_or(4096, |gpu| gpu.max_dimension)),
        );
        let cars =
            content.find("Cars/Cars.ini").map_or_else(|| "missing".to_owned(), |path| path.display().to_string());
        logging::info(&format!(
            "content: {} · base {} · car list {cars} · texture limit {} px",
            content.line(),
            content.base().path.display(),
            content.limits().max_texture
        ));
        self.content = Some(content);
        if report.ready() {
            logging::info(&format!("game files: {} — {}", folder.display(), report.line()));
            self.start_loading(&folder);
            return;
        }
        logging::error(&format!("game files: {} — {}", folder.display(), report.line()));
        if self.error_shown {
            return;
        }
        let Some(app) = &self.app else { return };
        self.error_shown = true;
        let text = ui::game_message(&report.line(), &folder, self.log.as_deref());
        if !ui::show_with_picker(app, &text) {
            logging::error("game files: the dialog could not be shown");
        }
    }

    /// Starts the loader: the car and stage lists, the stage parse and the pictures are read on its own thread, so the
    /// first frame is drawn at once and the stage swaps in when it is ready.
    fn start_loading(&mut self, folder: &std::path::Path) {
        if self.loading.is_some() || self.lists.is_some() {
            return;
        }
        logging::info(&format!("loading: reading {} off the render thread", folder.display()));
        self.stage_line = "stage: loading...".to_owned();
        logging::info(&format!("stage line: {}", self.stage_line));
        self.loading = Some(crate::loader::spawn(folder.to_path_buf(), self.stage_setting.clone(), self.survey_on));
    }

    /// Applies whatever the loader has finished since the last frame. Called once a frame, before the scene is built.
    fn poll_loading(&mut self) {
        let Some(receiver) = &self.loading else { return };
        let mut ready = Vec::new();
        while let Ok(message) = receiver.try_recv() {
            ready.push(message);
        }
        for message in ready {
            match message {
                crate::loader::Ready::Failed(reason) => {
                    logging::error(&format!("{reason}"));
                    self.stage_line = format!("stage: {reason}");
                }
                crate::loader::Ready::Stage(stage) => self.apply_stage(*stage),
                crate::loader::Ready::Car(car) => self.apply_car(*car),
                crate::loader::Ready::Textures(textures) => self.apply_textures(*textures),
            }
        }
    }

    /// The stage has been parsed: say so, keep it, and draw it if the scene already exists.
    fn apply_stage(&mut self, stage: crate::loader::Stage) {
        logging::info(&format!("game lists: {}", stage.lists.line()));
        logging::info(&format!(
            "loading: {} ms for the lists, {} ms for the stage, off the render thread",
            stage.lists_ms, stage.parse_ms
        ));
        logging::info(&format!(
            "stage: chose {} ({})",
            stage.winner.as_ref().map_or("none", |(id, _)| id.as_str()),
            if stage.textured { "pictures found" } else { "no pictures, drawn tinted" }
        ));
        for report in &stage.reports {
            logging::info(&format!("stage try: {report}"));
        }
        if let Some((id, loaded)) = &stage.winner {
            let summary = &loaded.summary;
            logging::info(&format!(
                "stage readable: {id} - {} bytes, {} meshes, {} vertices, {} triangles",
                summary.bytes, summary.meshes, summary.vertices, summary.triangles
            ));
            let geometry = &loaded.geometry;
            logging::info(&format!(
                "stage geometry: {} positions, {} triangles, {} materials, {} dropped{}, non-finite {}",
                geometry.positions.len(),
                geometry.triangles(),
                geometry.distinct_materials(),
                geometry.dropped,
                if geometry.truncated { " (cut short)" } else { "" },
                geometry.non_finite
            ));
            if let Some(bounds) = geometry.bounds {
                let (min, max, centre, size) = (bounds.min, bounds.max, bounds.centre(), bounds.size());
                logging::info(&format!(
                    "stage aabb: min ({:.1}, {:.1}, {:.1}) max ({:.1}, {:.1}, {:.1}) centre ({:.1}, {:.1}, \
                     {:.1}) size ({:.1}, {:.1}, {:.1}) radius {:.1}",
                    min[0],
                    min[1],
                    min[2],
                    max[0],
                    max[1],
                    max[2],
                    centre[0],
                    centre[1],
                    centre[2],
                    size[0],
                    size[1],
                    size[2],
                    bounds.radius()
                ));
            }
            if let Some(start) = loaded.start {
                logging::info(&format!("stage start: {:.1} {:.1} {:.1}", start[0], start[1], start[2]));
            }
            self.stage_key = Some(loaded.summary.file.clone());
            self.stage_install = Some(stage.install.clone());
            self.stage_line = format!("stage: {} - {}", crate::text::plain(&summary.file), summary.counts());
            logging::info(&format!("stage line: {}", self.stage_line));
            self.stage_id = stage.winner.as_ref().map(|(id, _)| id.clone());
            self.stage_loaded = Some(stage.winner.map(|(_, loaded)| loaded).unwrap_or_default());
            self.stage_shown = false;
            self.terrain = stage.terrain;
            self.ground_logged = false;
            self.physics = Physics::default();
            self.physics_pose = None;
            self.stage_textures = crate::textures::Loaded::default();
        } else {
            logging::error("stage: none of the first stages in the list could be read");
            self.stage_line = stage
                .reports
                .first()
                .map_or_else(|| "stage: none in the list".to_owned(), |first| format!("stage: {first}"));
            self.stage_loaded = None;
        }
        self.lists = Some(stage.lists);
        if self.gpu.is_some() {
            self.show_stage();
        }
        self.start_physics();
    }

    /// The car has been read: say what it is, and draw it where the stage put it.
    fn apply_car(&mut self, car: crate::loader::Car) {
        let geometry = &car.loaded.geometry;
        logging::info(&format!(
            "car: {} - {} meshes, {} triangles, {} ms off the render thread",
            car.name,
            car.loaded.meshes,
            geometry.triangles(),
            car.ms
        ));
        self.car_line = format!("car: {} - {} triangles", crate::text::plain(&car.name), geometry.triangles());
        self.car_lift = car.loaded.lift;
        for line in car.loaded.materials.iter().take(40) {
            logging::info(&format!("car material: {line}"));
        }
        for line in &car.loaded.skipped {
            logging::info(&format!("car not drawn: {line}"));
        }
        self.car_loaded = Some(car.loaded);
        if self.gpu.is_some() {
            self.show_car();
        }
        // The car is here and so is the stage: this is where both are known at once, so this is where the game's own
        // physics can be booted. Called from the stage's arrival it never ran, because the car was still loading.
        self.start_physics();
    }

    /// The pictures have been read: say how long, and redraw the stage with them.
    fn apply_textures(&mut self, textures: crate::loader::Textures) {
        logging::info(&format!(
            "textures: {} ms to read {} of {} textures",
            textures.ms, textures.loaded.loaded, textures.materials
        ));
        logging::info(&textures.loaded.report());
        for line in &textures.loaded.skipped {
            logging::info(&format!("textures: {line}"));
        }
        self.stage_textures = textures.loaded;
        self.stage_line =
            format!("{} - {} of {} textures", self.stage_line, self.stage_textures.loaded, textures.materials);
        logging::info(&format!("stage line: {}", self.stage_line));
        if self.gpu.is_some() {
            self.show_stage();
        }
    }

    /// Uploads the stage, or the stage's pictures, to the scene that is already on the screen.
    fn show_stage(&mut self) {
        let (Some(loaded), Some(gpu)) = (self.stage_loaded.as_ref(), self.gpu.as_mut()) else { return };
        let Some(scene) = gpu.scene.as_mut() else { return };
        let far_limit = render::draw_distance(gpu.quality);
        let Some(view) = loaded.view(self.stage_camera, far_limit) else { return };
        match scene.set_stage(&gpu.device, &gpu.queue, &loaded.geometry, &self.stage_textures, view) {
            Ok(0) => logging::error("stage: no drawable triangles or no finite box to frame; the ground and cube stay"),
            Ok(triangles) => {
                self.stage_shown = true;
                logging::info(&format!(
                    "stage: {triangles} triangles from {} positions, eye ({:.1}, {:.1}, {:.1}) -> target ({:.1}, \
                     {:.1}, {:.1}), near {:.1} m, far {:.1} m",
                    loaded.geometry.positions.len(),
                    view.eye[0],
                    view.eye[1],
                    view.eye[2],
                    view.target[0],
                    view.target[1],
                    view.target[2],
                    view.near,
                    view.far
                ));
            }
            Err(e) => logging::error(&format!("stage: {e}; the ground and cube stay as the fallback")),
        }
        if self.car_loaded.is_some() && !self.car_on_scene() {
            self.show_car();
        }
    }

    /// The yaw that puts the car's nose along the stage's start heading, or along the stage's -z without one.
    ///
    /// The car's nose is its model's -z, which [`render::pose`] turns by `yaw` to `(sin yaw, 0, -cos yaw)`, so the yaw
    /// for a heading `f` is `atan2(f.x, -f.z)`: 0 for the stage's -z, a quarter turn for +x.
    fn start_yaw(&self) -> f32 {
        let Some(forward) = self.stage_loaded.as_ref().and_then(|stage| stage.start_forward) else {
            return 0.0;
        };
        forward[0].atan2(-forward[2])
    }

    /// Uploads the car, once: it stands where the stage's start chunk put it, facing the heading that chunk gives it.
    /// Hands the stage and the car to the game's physics, once, on a thread of its own: this is where both are known at
    /// once, and where the car stops being driven by the app's own model.
    fn start_physics(&mut self) {
        if !self.physics_on {
            return;
        }
        // The stage by the name its files have (`track-10_O`, weather letter and all), not the `Maps\track-10` the list
        // is keyed by: the boot reads `track-10_O.lbs` and the install holds exactly that.
        let stage = self.stage_loaded.as_ref().map(|loaded| loaded.summary.file.clone());
        let (Some(install), Some(stage), Some(car)) = (self.stage_install.clone(), stage, self.car_loaded.as_ref())
        else {
            return;
        };
        self.physics.start(install, stage, car.index as u32, self.tyre, self.step);
    }

    /// Whether the scene already holds the car: a rebuilt scene holds nothing until it is uploaded again.
    fn car_on_scene(&self) -> bool {
        self.gpu.as_ref().and_then(|gpu| gpu.scene.as_ref()).is_some_and(|scene| scene.has_car())
    }

    /// The car's place and the surface's normal under it: its height from the stage's surface, its tilt from the
    /// surface's slope. A car with no surface under it keeps the height the stage's start gave it.
    fn on_ground(&self, car: &crate::drive::Car) -> ([f32; 3], [f32; 3]) {
        let Some(field) = &self.terrain else { return (car.position, [0.0, 1.0, 0.0]) };
        match field.at(car.position[0], car.position[2], car.position[1]) {
            Some((height, normal)) => ([car.position[0], height + self.car_lift, car.position[2]], normal),
            None => (car.position, [0.0, 1.0, 0.0]),
        }
    }

    /// The car's model matrix: its pose on the surface under it, or the start's place while nothing drives it.
    fn car_model(&self) -> render::Mat4 {
        match self.driving {
            Some(car) => {
                let (place, normal) = self.on_ground(&car);
                let normal = match self.physics_pose {
                    Some(pose) if self.physics.driving() => pose.up,
                    _ => normal,
                };
                render::pose_on(place, car.yaw, normal)
            }
            None => render::pose(
                self.stage_loaded.as_ref().and_then(|stage| stage.start).unwrap_or([0.0; 3]),
                self.start_yaw(),
            ),
        }
    }

    fn show_car(&mut self) {
        // Read before the GPU borrow: the yaw needs the whole of `self`, and the borrow needs `self.gpu`.
        let yaw = self.start_yaw();
        let start = self.stage_loaded.as_ref().and_then(|stage| stage.start).unwrap_or([0.0; 3]);
        let heading = self.stage_loaded.as_ref().and_then(|stage| stage.start_forward);
        // The surface's height from the first frame, so the car does not start a metre above or below the road.
        let mut car = crate::drive::Car::at(start, yaw);
        let (place, normal) = self.on_ground(&car);
        car.position = place;
        let model = render::pose_on(place, yaw, normal);
        let (Some(loaded), Some(gpu)) = (self.car_loaded.as_ref(), self.gpu.as_mut()) else { return };
        let Some(scene) = gpu.scene.as_mut() else { return };
        match scene.set_car(&gpu.device, &gpu.queue, &loaded.geometry, model, &loaded.pictures) {
            Ok(0) => logging::error("car: no drawable triangles; the stage is drawn without it"),
            Ok(triangles) => {
                self.driving = Some(car);
                logging::info(&format!(
                    "car: {} pictures ({} MiB){}",
                    loaded.pictures.len(),
                    loaded.pictures.values().map(|picture| picture.bytes()).sum::<usize>() / (1024 * 1024),
                    if loaded.picture_notes.is_empty() {
                        String::new()
                    } else {
                        format!("; not read: {}", loaded.picture_notes.join("; "))
                    }
                ));
                logging::info(&format!(
                    "car: {triangles} triangles from {} positions drawn at ({:.1}, {:.1}, {:.1}), facing yaw {:.3} rad ({})",
                    loaded.geometry.positions.len(),
                    start[0],
                    start[1],
                    start[2],
                    yaw,
                    match heading {
                        Some(forward) => format!("the start's heading {:.2}, {:.2}, {:.2}", forward[0], forward[1], forward[2]),
                        None => "no start heading, so the stage's -z".to_owned(),
                    }
                ));
            }
            Err(e) => logging::error(&format!("car: {e}")),
        }
    }

    /// The surface's size follows the window's (the screen's, on Android).
    fn resize(&mut self, size: winit::dpi::PhysicalSize<u32>) {
        let Some(gpu) = &mut self.gpu else { return };
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.controls.resize(size.width as f32, size.height as f32);
        let (width, height) = fit(size, gpu.quality, gpu.max_dimension);
        gpu.config.width = width;
        gpu.config.height = height;
        gpu.surface.configure(&gpu.device, &gpu.config);
        logging::info(&format!("surface {width}x{height} of a {}x{} screen", size.width, size.height));
        self.redraw();
    }

    /// A finger down, moving or up: what the car is asked for, and a line when that changes.
    fn touch(&mut self, event: winit::event::Touch) {
        let (x, y) = (event.location.x as f32, event.location.y as f32);
        match event.phase {
            TouchPhase::Started => self.controls.start(event.id, x, y),
            TouchPhase::Moved => self.controls.moved(event.id, x, y),
            TouchPhase::Ended | TouchPhase::Cancelled => self.controls.end(event.id),
        }
        let controls = self.controls.controls();
        if controls != self.shown {
            self.shown = controls;
            logging::info(&format!(
                "touch: steering {:.2}, throttle {:.2}, brake {:.2}, handbrake {}",
                controls.steering, controls.throttle, controls.brake, controls.handbrake
            ));
        }
    }

    fn redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Clears the screen to the colour the controls ask for ([`clear_colour`]).
    fn draw(&mut self) {
        self.poll_loading();
        self.advance_physics(Instant::now());
        self.paint_controls();
        let cube_height = self.body.height;
        let car_model = self.car_model();
        if let (Some(car), Some(gpu)) = (self.driving, &self.gpu) {
            if let Some(scene) = &gpu.scene {
                scene.place_car(car_model);
                let (eye, target) = crate::drive::chase(car.position, car.yaw);
                scene.chase(Some(stage::View { eye, target, near: 0.15, far: render::draw_distance(gpu.quality) }));
            }
        }
        let status = self.status_line.clone();
        let background = clear_colour(self.shown);
        let (Some(window), Some(gpu)) = (&self.window, &mut self.gpu) else { return };
        let now = Instant::now();
        if let Some(last) = gpu.last_frame {
            gpu.frames.record(now, now.saturating_duration_since(last));
        }
        gpu.last_frame = Some(now);
        // `get_current_texture` is where wgpu blocks waiting for the display in a vsynced mode: the wait is the
        // difference between the frame the GPU takes and the frame rate the screen allows.
        let waited = Instant::now();
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            other => {
                logging::info(&format!("frame skipped: {other:?}"));
                return;
            }
        };
        self.present_wait.set({
            let (nanos, frames) = self.present_wait.get();
            (nanos + waited.elapsed().as_nanos(), frames + 1)
        });
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("scene") });
        if gpu.scene.is_none() && !gpu.scene_failed {
            logging::info(&format!(
                "scene: {}x{}, draw distance {} m, textures up to {} px",
                gpu.config.width,
                gpu.config.height,
                render::draw_distance(gpu.quality),
                gpu.max_dimension
            ));
            // wgpu panics on a validation error, and a panic here would kill the process with a blank screen. The
            // scene is built inside a catch, and a failure is said on screen instead.
            let far_limit = render::draw_distance(gpu.quality);
            let stage = self
                .stage_loaded
                .as_ref()
                .and_then(|loaded| loaded.view(self.stage_camera, far_limit).map(|view| (loaded, view)));
            let textures = &self.stage_textures;
            let car = self.car_loaded.as_ref().map(|loaded| (loaded, car_model));
            let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut scene = render::Scene::new(
                    &gpu.device,
                    &gpu.queue,
                    gpu.config.format,
                    gpu.config.width,
                    gpu.config.height,
                    render::draw_distance(gpu.quality),
                );
                if let Some((loaded, view)) = stage {
                    // A scene rebuilt after the app was suspended gets the pictures back too: they were read once, and
                    // they outlive the GPU.
                    match scene.set_stage(&gpu.device, &gpu.queue, &loaded.geometry, textures, view) {
                        Ok(0) => logging::error(
                            "stage: no drawable triangles or no finite box to frame; the ground and cube stay as the \
                             fallback",
                        ),
                        Ok(triangles) => logging::info(&format!(
                            "stage: {triangles} triangles from {} positions, eye ({:.1}, {:.1}, {:.1}) -> target \
                             ({:.1}, {:.1}, {:.1}), near {:.1} m, far {:.1} m",
                            loaded.geometry.positions.len(),
                            view.eye[0],
                            view.eye[1],
                            view.eye[2],
                            view.target[0],
                            view.target[1],
                            view.target[2],
                            view.near,
                            view.far
                        )),
                        Err(e) => logging::error(&format!("stage: {e}; the ground and cube stay as the fallback")),
                    }
                }
                if let Some((loaded, model)) = car {
                    // The car too: a suspended app comes back with its scene empty, and the car must be on it.
                    match scene.set_car(&gpu.device, &gpu.queue, &loaded.geometry, model, &loaded.pictures) {
                        Ok(0) => logging::error("car: no drawable triangles after the scene was rebuilt"),
                        Ok(_) => logging::info("car: uploaded again into the rebuilt scene"),
                        Err(e) => logging::error(&format!("car: after the scene was rebuilt: {e}")),
                    }
                }
                if let Some(reason) = scene.texture_error() {
                    logging::error(&format!("textures: {reason}; the stage is drawn untextured"));
                }
                scene
            }));
            match built {
                Ok(scene) => gpu.scene = Some(scene),
                Err(_) => {
                    gpu.scene_failed = true;
                    logging::error("scene: the renderer could not be set up; the panic is above in this log");
                    if let Some(app) = self.app.clone() {
                        let text =
                            ui::message("The renderer", "could not be set up on this phone", self.log.as_deref());
                        if !ui::show(&app, &text) {
                            logging::error("scene: the message could not be shown");
                        }
                    }
                }
            }
        }
        if let Some(scene) = &mut gpu.scene {
            scene.set_size(&gpu.device, gpu.config.width, gpu.config.height);
            scene.set_far(&gpu.device, render::draw_distance(gpu.quality));
            let started = std::time::Instant::now();
            scene.frame(&gpu.queue, cube_height);
            // The quads are built on the CPU, so they are rebuilt only when the line changes: at 30 fps a phone should
            // not spend its frame on text that has not moved.
            if self.status_shown.borrow().as_deref() != Some(status.as_str()) {
                scene.set_status(&gpu.queue, &status);
                *self.status_shown.borrow_mut() = Some(status.clone());
            }
            scene.draw(&mut encoder, &view, background);
            // The controls, every frame: the knob follows the thumb and the boxes light while they are held.
            scene.set_controls(&gpu.queue, &self.layout, &self.shown);
            if !self.controls_logged.get() {
                self.controls_logged.set(true);
                logging::info("controls: the overlay is drawn over the scene");
            }
            scene.draw_overlay(&mut encoder, &view);
            let (nanos, frames) = self.frame_cpu.get();
            self.frame_cpu.set((nanos + started.elapsed().as_nanos(), frames + 1));
        }
        gpu.queue.submit(Some(encoder.finish()));
        gpu.queue.present(frame);
        gpu.presented += 1;
        if gpu.presented == 1 {
            logging::info("first frame presented");
        }
        let mut next = None;
        if let Some(summary) = gpu.frames.summary(now) {
            logging::info(&summary.to_string());
            next = gpu.auto.observe(gpu.quality, summary.fps);
        }
        window.request_redraw();
        if let Some(next) = next {
            self.apply_quality(next);
        }
        self.update_hud(now);
    }

    /// Steps the physics by the time this frame took, and says what it is doing.
    ///
    /// The clock does the arithmetic: the physics always runs at [`sim::HZ`], whatever the frame rate, and a stall is
    /// not replayed. The body it moves is a stand-in until a stage and a car are loaded (milestone 3).
    fn advance_physics(&mut self, now: Instant) {
        let elapsed = self.last_frame.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32());
        self.last_frame = Some(now);
        let steps = self.clock.advance(elapsed);
        let controls = self.controls.controls();
        if let Some(pose) = self.physics.drive(&controls) {
            self.physics_pose = Some(pose);
        }
        if self.physics.driving() {
            // The physics is the car's motion from here: the pose is the whole of it, and the surface below still sets
            // the height the model is drawn at, so the two agree about the road even where the collision image is coarse.
            if let (Some(pose), Some(car)) = (self.physics_pose, self.driving.as_mut()) {
                car.position[0] = pose.position[0];
                car.position[2] = pose.position[2];
                car.yaw = pose.yaw;
                car.speed = pose.speed;
            }
        } else if !self.physics.booting() {
            for _ in 0..steps {
                self.body.step(sim::STEP, 9.81);
                if let Some(car) = self.driving.as_mut() {
                    car.step(sim::STEP, &controls);
                }
            }
        }
        // The bicycle model has no suspension to hold the car up: the stage's surface does, so the camera behind it and
        // the pose on it agree about the height.
        if let (Some(car), Some(field)) = (self.driving.as_mut(), self.terrain.as_ref()) {
            if let Some((height, _)) = field.at(car.position[0], car.position[2], car.position[1]) {
                car.position[1] = height;
            }
        }
        if !self.ground_logged {
            if let Some(car) = self.driving {
                self.ground_logged = true;
                let (place, normal) = self.on_ground(&car);
                logging::info(&format!(
                    "terrain: the car stands at ({:.1}, {:.1}, {:.1}): surface {:.1} m, {:.2} m of lift, normal \
                     ({:.2}, {:.2}, {:.2})",
                    place[0],
                    place[1],
                    place[2],
                    place[1] - self.car_lift,
                    self.car_lift,
                    normal[0],
                    normal[1],
                    normal[2]
                ));
            }
        }
        if self.status_at.is_some_and(|at| now.saturating_duration_since(at) < STATUS_EVERY) {
            return;
        }
        self.status_at = Some(now);
        let presented = self.gpu.as_ref().map_or(0, |gpu| gpu.presented);
        let clock_line = if self.physics.driving() {
            self.physics.line.clone()
        } else {
            format!("physics {} Hz - {:.1} s", sim::HZ, self.clock.simulated())
        };
        let line = format!(
            "{clock_line}\n{}\n{}\n{}",
            self.driving.map_or_else(
                || format!("body {:.2} m", self.body.height),
                |car| {
                    format!("car {:.0} km/h at ({:.0}, {:.0})", car.speed * 3.6, car.position[0], car.position[2])
                }
            ),
            self.stage_line,
            self.car_line
        );
        self.status_line = line.clone();
        // The cube is the stand-in scene. With a stage up it is neither seen nor moved, so its line would only be noise
        // in the log — and a misleading one: the car is what moves now.
        if self.stage_loaded.is_none() {
            logging::info(&format!(
                "physics: {} steps, cube at (0.00, {:.2}, 0.00) m, camera 7.0 4.5 9.0 -> 0 1 0",
                self.clock.steps(),
                self.body.height
            ));
        }
        // Not before a frame has been presented: the activity's content view is not ready to take a child until the
        // surface exists, and a throw there poisons the thread's JNI calls for the rest of the run.
        if presented == 0 {
            return;
        }
        let Some(app) = self.app.clone() else { return };
        if !ui::status(&app, &line) {
            self.report_overlay(&app, "the status line");
        }
    }

    /// Paints the touch controls where they are touched, whenever what they ask for has changed.
    ///
    /// The zones have always been there and were never drawn, so the player tapped four invisible regions. The view is
    /// the same layout the input reads, so what is painted is what a thumb lands on. Not before a frame has been
    /// presented, for the same reason the status line waits: the content view takes no child until the surface exists.
    fn paint_controls(&mut self) {
        let Some(presented) = self.gpu.as_ref().map(|gpu| gpu.presented) else { return };
        if presented == 0 {
            return;
        }
        let controls = self.shown;
        let state = [
            controls.steering,
            controls.throttle,
            controls.brake,
            if controls.handbrake { 1.0 } else { 0.0 },
            if controls.recover { 1.0 } else { 0.0 },
        ];
        if self
            .controls_shown
            .is_some_and(|shown| shown.iter().zip(state.iter()).all(|(was, now)| was.to_bits() == now.to_bits()))
        {
            return;
        }
        let Some(app) = self.app.clone() else { return };
        match crate::ui::controls(&app, &self.layout, controls) {
            Ok(()) => {
                self.controls_shown = Some(state);
                if !self.controls_drawn {
                    self.controls_drawn = true;
                    logging::info(&format!(
                        "controls: drawn on the screen from the layout the input reads: {}",
                        self.layout.line()
                    ));
                }
            }
            // Once, with the reason: a view that is never added and one that is not drawn look the same on a phone.
            Err(e) if !self.controls_reported => {
                self.controls_reported = true;
                logging::error(&format!("controls: the touch controls could not be shown: {e}"));
            }
            Err(_) => {}
        }
    }

    /// Says on screen that the overlay could not be shown, once, with the reason: a missing line must not be silent.
    fn report_overlay(&mut self, app: &android_activity::AndroidApp, what: &str) {
        logging::error(&format!("overlay: {what} could not be shown"));
        if self.overlay_reported {
            return;
        }
        self.overlay_reported = true;
        let text = ui::message(what, "could not be shown on this phone", self.log.as_deref());
        if !ui::show(app, &text) {
            logging::error("overlay: the report itself could not be shown");
        }
    }

    /// The numbers on the overlay, once a second: the rate the screen is getting and the memory the process holds.
    ///
    /// The rate is counted between two updates, not averaged over a window, so it answers "what am I getting now".
    fn update_hud(&mut self, now: Instant) {
        if !self.hud_on {
            return;
        }
        let Some(app) = self.app.clone() else { return };
        let Some(presented) = self.gpu.as_ref().map(|gpu| gpu.presented) else { return };
        let Some((last_at, last_presented)) = self.hud else {
            self.hud = Some((now, presented));
            return;
        };
        let elapsed = now.saturating_duration_since(last_at);
        if elapsed < HUD_EVERY {
            return;
        }
        self.hud = Some((now, presented));
        let frames = presented.saturating_sub(last_presented);
        let fps = frames as f32 / elapsed.as_secs_f32();
        let (nanos, frames_cpu) = self.frame_cpu.replace((0, 0));
        let (wait_nanos, wait_frames) = self.present_wait.replace((0, 0));
        if frames_cpu > 0 {
            // The wait is what the display held the frame back for; the CPU figure is the work this side. A frame that
            // costs 20 ms and waits 13 ms is vsync at 30; a frame that costs 30 ms and waits 3 ms is the GPU.
            logging::info(&format!(
                "fps: {} frames, cpu {:.1} ms a frame (scene, text and draw recording), present wait {:.1} ms, {} \
                 triangles submitted, RSS {} MiB",
                frames_cpu,
                nanos as f64 / f64::from(frames_cpu) / 1e6,
                if wait_frames > 0 { wait_nanos as f64 / f64::from(wait_frames) / 1e6 } else { 0.0 },
                self.gpu.as_ref().and_then(|gpu| gpu.scene.as_ref()).map_or(0, |scene| scene.submitted()),
                crate::perf::rss_mib()
            ));
        }
        let mut line = perf::hud_text(fps, ui::memory(&app));
        if let Some(lists) = &self.lists {
            line.push_str(" · ");
            line.push_str(&lists.line());
        }
        if !ui::overlay(&app, &line) {
            self.report_overlay(&app, "the frame-rate line");
        }
    }

    /// Switches to a lighter level: the surface is rebuilt at its scale, and the log says why.
    fn apply_quality(&mut self, next: quality::Quality) {
        let (Some(window), Some(gpu)) = (&self.window, &mut self.gpu) else {
            return;
        };
        logging::info(&format!(
            "quality: {} -> {} (under {} fps for two windows in a row)",
            gpu.quality.name(),
            next.name(),
            quality::TARGET_FPS
        ));
        gpu.quality = next;
        let (width, height) = fit(window.inner_size(), next, gpu.max_dimension);
        gpu.config.width = width;
        gpu.config.height = height;
        gpu.config.desired_maximum_frame_latency = next.frames_in_flight();
        gpu.surface.configure(&gpu.device, &gpu.config);
        logging::info(&format!(
            "surface {width}x{height} at {:.2} scale, {} frames in flight",
            next.render_scale(),
            next.frames_in_flight()
        ));
    }
}
