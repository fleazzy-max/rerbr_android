//! The game's own physics driving the car, on a thread of its own.
//!
//! `stage_files` reads what a stage's physics is made of and `physics_probe` measured what the boot and a step cost.
//! This is the same boot, kept alive and answered: one payload a frame built from the thumbs — the 32 bytes the desktop
//! viewer sends down its pipe (`rbr_recording::input::Input`) — and the car's pose read back after each one
//! (`rbr_physics::step::read::car_pose`), which is where the stage's collision finally reaches the car: the physics
//! steps the world the boot built, so a wall is what it is, not something the app has to invent.
//!
//! The thread owns everything the physics needs and the render thread owns nothing of it: the thumbs go one way as
//! four floats behind a mutex, the pose comes back the other as a copy, so a 14 second boot or a 4 ms step can never
//! stall a frame. A boot that fails, or a step that panics, is a line in the log and the app keeps drawing — the
//! bicycle model takes over again.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rbr_formats::data::Data;
use rbr_recording::input::Input;
use rbr_recording::CONTROL_BYTES;

use crate::sim::{self, placed};

/// The wall time one payload stands for, in seconds: the retail step (`PhysicsEngine.MaxTimeStep`), which is the 7 ms
/// the desktop viewer sends a payload for. Under NGP's own 1/720 s substep a payload is five or six physics steps.
pub const PERIOD: f64 = 0.007;

/// Our car's engine model: the curve the profile ships with is what the desktop drives by default (`--ct-engine`).
const ENGINE: &str = "curve";

/// How often the thread says what it is doing, in payloads: a second of driving.
const REPORT_EVERY: Duration = Duration::from_secs(1);

/// What the thumbs ask for, from the render thread to the physics thread. `touch::Controls` with the handbrake as a
/// number, which is what the payload holds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Inputs {
    /// -1 full left, 1 full right.
    pub steering: f32,
    pub throttle: f32,
    pub brake: f32,
    pub handbrake: f32,
    /// The restart button: a tap that puts the car back at the stage start. The payload does not carry it — the game has
    /// no such input — the thread acts on the press itself.
    pub recover: bool,
}

/// The 32-byte payload a frame of thumbs makes: the viewer's input payload, with the game's own filter and gearbox
/// behind it (the race is built with the automatic gears, because a touchscreen has no gear lever yet).
pub fn payload(inputs: &Inputs) -> [u8; CONTROL_BYTES] {
    let pedal = |value: f32| if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    let steering = if inputs.steering.is_finite() { inputs.steering.clamp(-1.0, 1.0) } else { 0.0 };
    Input {
        throttle: pedal(inputs.throttle),
        brake: pedal(inputs.brake),
        handbrake: pedal(inputs.handbrake),
        clutch: 0.0,
        steering,
        // No gear key and no call for help: the flags a keyboard's own keys would set.
        flags: 0,
        cells: [0; 5],
        aux: false,
        gear: 0,
        // One payload period, which `PERIOD` is.
        frames: 1,
        gears_held: 0,
        gears_bound: 0,
    }
    .to_bytes()
}

/// The render thread's end of the thread: the thumbs in, the pose and the lines out.
pub struct Driver {
    inputs: Arc<Mutex<Inputs>>,
    pose: Arc<Mutex<Option<sim::Placed>>>,
    failed: Arc<Mutex<Option<String>>>,
    line: Arc<Mutex<String>>,
    ready: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    started: Instant,
}

impl Driver {
    /// Boots the game's physics for `stage` in `car` on a thread of its own and drives it until the driver is dropped.
    pub fn start(install: PathBuf, stage: String, car: u32, tyre: Option<u32>, step: Option<f32>) -> Driver {
        let driver = Driver {
            inputs: Arc::new(Mutex::new(Inputs::default())),
            pose: Arc::new(Mutex::new(None)),
            failed: Arc::new(Mutex::new(None)),
            line: Arc::new(Mutex::new("physics: booting the game's own physics".to_owned())),
            ready: Arc::new(AtomicBool::new(false)),
            quit: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
        };
        let (inputs, pose, failed, line) = (
            Arc::clone(&driver.inputs),
            Arc::clone(&driver.pose),
            Arc::clone(&driver.failed),
            Arc::clone(&driver.line),
        );
        let (ready, quit) = (Arc::clone(&driver.ready), Arc::clone(&driver.quit));
        let spawned = std::thread::Builder::new().name("ngp-physics".to_owned()).spawn(move || {
            let handles = Handles { inputs, pose, failed, line, ready, quit };
            // The boot wants more stack than a thread's default, so this goes through the standalone's own guard.
            if let Err(e) = rbr_standalone::physics::run_guarded("the game's physics", || {
                drive(&install, &stage, car, tyre, step, &handles)
            }) {
                say(&format!("physics: {e}"));
                *handles.failed.lock().expect("the failure slot") = Some(e);
            }
        });
        if let Err(e) = spawned {
            say(&format!("physics: no thread for the game's physics: {e}"));
            *driver.failed.lock().expect("the failure slot") = Some(format!("no thread: {e}"));
        }
        driver
    }

    /// The thumbs for the next payload.
    pub fn set_inputs(&self, inputs: Inputs) {
        if let Ok(mut slot) = self.inputs.lock() {
            *slot = inputs;
        }
    }

    /// The latest pose, if the physics has given one since the last call.
    pub fn take_pose(&self) -> Option<sim::Placed> {
        self.pose.lock().ok().and_then(|mut slot| slot.take())
    }

    /// Why the physics stopped, once it has: `None` while it is booting or driving.
    pub fn failed(&self) -> Option<String> {
        self.failed.lock().ok().and_then(|slot| slot.clone())
    }

    /// The line the physics says about itself, once a second.
    pub fn line(&self) -> String {
        self.line.lock().map(|line| line.clone()).unwrap_or_default()
    }

    /// Whether the boot finished and the pose is the physics' own.
    pub fn ready(&self) -> bool {
        self.ready.load(Ordering::Relaxed)
    }

    /// Seconds since the driver was asked for, for the line that says a boot is still going.
    pub fn waited(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Relaxed);
    }
}

/// The physics thread's end: the same four mailboxes, owned rather than shared.
struct Handles {
    inputs: Arc<Mutex<Inputs>>,
    pose: Arc<Mutex<Option<sim::Placed>>>,
    failed: Arc<Mutex<Option<String>>>,
    line: Arc<Mutex<String>>,
    ready: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
}

/// A line of the driving: logged where the app runs, nothing in the host's tests, which have no log.
fn say(text: &str) {
    #[cfg(target_os = "android")]
    crate::logging::info(text);
    #[cfg(not(target_os = "android"))]
    let _ = text;
}

/// Boots the physics, then answers a payload every [`PERIOD`] until asked to stop, publishing the car's pose after
/// each one and a line about the cost every second.
fn drive(
    install: &PathBuf,
    stage: &str,
    car: u32,
    tyre: Option<u32>,
    step: Option<f32>,
    handles: &Handles,
) -> Result<(), String> {
    use rbr_gameplay::markers::MarkerSettings;
    use rbr_gameplay::weather::{self, Draws, Preset, Season};
    use rbr_standalone::boot::{self, Race};
    use rbr_standalone::live::Live;
    use rbr_standalone::physics::physical;

    let data = Data::new(install, None);
    for line in crate::stage_files::world(&data, stage) {
        say(&format!("physics: {line}"));
    }

    let started = Instant::now();
    let stage_data = rbr_standalone::stage::stage_data(&data, stage, car)?;
    say(&format!("physics: the stage read in {} ms, map {}", started.elapsed().as_millis(), stage_data.number));

    let season = Season::load();
    let weather = weather::quick_race(&season, stage_data.number, Preset::Good, Draws { row: None, wear: 0 })?;
    let archive = data
        .resolve("Root/physics.rbz")
        .ok_or("physics.rbz: not found in the game folder; the boot reads NGP 7.4.778's")?;
    let surface = boot::surface(stage_data.number);
    // The game's own table picks the tyre by the retail map number, which an RSF or BTB install may not keep: the player
    // can overrule it, and the line says which it was, because a snow tyre on tarmac slides and looks like a bug.
    let tyre = tyre.unwrap_or_else(|| boot::default_tyre(surface));
    let chosen = if tyre == boot::default_tyre(surface) { "the game's own table" } else { "settings.txt" };
    let mut race = Race::quick_race(stage_data.number, car, tyre, weather, archive);
    // A touchscreen has no gear lever yet: the game shifts for the player, as the menu's automatic gears do.
    race.options.aids.auto_gears = true;
    say(&format!(
        "physics: booting {stage} (map {}, car {car}, {surface} on tyre {tyre} from {chosen}, automatic gears); our \
         own car drives it, and is drawn where the physics puts it from the first pose",
        stage_data.number
    ));

    // Upstream writes no step after the boot handover, so this branch runs at the image own step.
    if step.is_some() {
        say("physics: step is not set on this branch: the physics runs at the image own step");
    }
    let started = Instant::now();
    let mut live = Live::boot_physical(&data, stage, &race, &stage_data, MarkerSettings::default(), false)?;
    // Our own car on that stage: `rerbr-car-physics` and the tyre model, from the chosen car's spec core, so nothing
    // of NGP's DLL runs and nothing of it is needed.
    let chosen_car = physical::race_car(&race, None)?;
    let car = physical::build(&race, &chosen_car, ENGINE)?;
    let rest = physical::Rest::of(&chosen_car.spec, race.surface, race.ffb_sensitivity);
    live.set_physical_car(car, &chosen_car.spec, physical::aids(&race), rest);
    let boot_ms = started.elapsed().as_millis();
    // The step the run drives at: the image's own unless the player asked for another. The engine reads this number
    // afresh for every contact input, so writing it re-paces the steps that follow, and the clock is told the same
    // number so the report's "of real time" is measured against the step the run is actually taking.
    let mut period = PERIOD;
    let mut step_line = format!("the image's own {:.2} ms", live.step_clock().step * 1000.0);
    if step.is_some() && (live.step_clock().step * 1000.0 - 1.0).abs() > f32::EPSILON {
        period = f64::from(live.step_clock().step);
        step_line = format!("{:.2} ms from settings.txt", period * 1000.0);
    }
    live.pace(period);
    *handles.line.lock().expect("the line slot") = format!("physics: booted in {boot_ms} ms; driving");
    say(&format!(
        "physics: the game's physics booted in {boot_ms} ms; the step is {step_line}, so a payload stands for {:.1} ms \
         of game time",
        period * 1000.0
    ));
    handles.ready.store(true, Ordering::Relaxed);

    let mut due = Instant::now();
    let mut last_step = live.next_step();
    let mut frames = 0u64;
    let mut substeps = 0u32;
    let mut behind = 0u64;
    let mut spent = 0.0f64;
    let mut reported = Instant::now();
    let mut diverged = false;
    let mut recovering = false;
    while !handles.quit.load(Ordering::Relaxed) {
        let inputs = *handles.inputs.lock().expect("the inputs slot");
        let payload = payload(&inputs);
        // The restart is a press, not a state: the car goes back to the stage start once, however long the thumb stays.
        if inputs.recover && !recovering {
            recovering = true;
            live.restart();
            last_step = live.next_step();
            say("physics: the restart button: the car is back at the stage start");
        } else if !inputs.recover {
            recovering = false;
        }

        let step_started = Instant::now();
        live.answer(&payload)?;
        spent += step_started.elapsed().as_secs_f64();

        // What the car lived through, counted on the engine's own step counter. A restart puts that counter back to the
        // stage start's, so a step that went backwards is a restart and not a wrap: it adds nothing.
        let counted = live.next_step();
        if counted >= last_step {
            substeps += counted.wrapping_sub(last_step);
        }
        last_step = counted;
        let pose = live.physical_pose().ok_or("physics: the physical car is not in the run")?;
        let speed = (pose.velocity[0] * pose.velocity[0]
            + pose.velocity[1] * pose.velocity[1]
            + pose.velocity[2] * pose.velocity[2])
            .sqrt();
        if !diverged && (!speed.is_finite() || speed.abs() > 90.0) {
            diverged = true;
            say(&format!(
                "physics: the car's speed is {speed} m/s at step {}, which is a physics that has lost the plot: the \
                 step in use is {:.2} ms",
                counted,
                live.step_clock().step * 1000.0
            ));
        }
        *handles.pose.lock().expect("the pose slot") =
            Some(placed(pose.position, pose.orientation, pose.speed(), counted));

        frames += 1;
        due += Duration::from_secs_f64(period);
        let now = Instant::now();
        if due > now {
            std::thread::sleep(due - now);
        } else {
            // Nothing waits on a late payload: the game keeps real time and drops what it missed, as the viewer does.
            behind += 1;
            due = now;
        }

        if reported.elapsed() >= REPORT_EVERY {
            let seconds = reported.elapsed().as_secs_f64().max(1.0e-6);
            let per_frame = spent * 1000.0 / frames.max(1) as f64;
            // What the car lived through, over what the player lived through: below 1 the game is in slow motion. The
            // share of the clock spent inside the physics is a different number and can only ever reach 1, so it is
            // said as "busy" and never as real time.
            let game = f64::from(substeps) * f64::from(live.step_clock().step) / seconds;
            let busy = spent / seconds;
            // What the car is doing, not just where it is: a car held at 0 km/h with the throttle on is either bogged
            // (wheels spinning), wedged (nothing turning) or not being driven at all (engine idling), and the three
            // need different fixes. The gear is the game's own, so this also says whether the automatic box is shifting.
            let poll = rbr_physics::step::read::poll_state(live.runner());
            let wheels = rbr_physics::step::read::wheel_speeds(live.runner());
            let rpm = rbr_physics::step::read::hud_engine_speed(live.runner()) * 9.549_3;
            let line = format!(
                "physics: {} frames in {:.1} s, {substeps} substeps ({game:.2} of real time), {per_frame:.2} ms a frame \
                 of {:.1} ms (the thread {busy:.2} busy), {behind} behind, car {:.0} km/h at ({:.0}, {:.0}), gear {} \
                 {:.0} rpm, wheels {:.0} {:.0} {:.0} {:.0} km/h, throttle {:.2} brake {:.2}",
                frames,
                seconds,
                period * 1000.0,
                pose.speed() * 3.6,
                pose.position[0],
                pose.position[1],
                poll.gear_in_use,
                rpm,
                wheels[0] * 3.6,
                wheels[1] * 3.6,
                wheels[2] * 3.6,
                wheels[3] * 3.6,
                inputs.throttle,
                inputs.brake
            );
            *handles.line.lock().expect("the line slot") = line.clone();
            say(&line);
            frames = 0;
            substeps = 0;
            behind = 0;
            spent = 0.0;
            reported = Instant::now();
        }
    }
    say("physics: the driver was dropped, the thread stops");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(steering: f32, throttle: f32, brake: f32, handbrake: f32) -> Inputs {
        Inputs { steering, throttle, brake, handbrake, recover: false }
    }

    #[test]
    fn a_payload_carries_the_thumbs_as_the_game_reads_them() {
        let bytes = payload(&inputs(0.5, 0.25, 0.75, 1.0));
        let rbr_recording::input::Payload::Input(input) =
            rbr_recording::input::Payload::read(&bytes).expect("an input")
        else {
            panic!("not read back as an input payload");
        };
        assert_eq!(input.steering, 0.5);
        assert_eq!(input.throttle, 0.25);
        assert_eq!(input.brake, 0.75);
        assert_eq!(input.handbrake, 1.0, "a held handbrake is full");
        assert_eq!(input.frames, 1, "one payload stands for one period");
        assert_eq!(input.flags, 0, "no key is held");
    }

    #[test]
    fn nonsense_thumbs_are_neutral_not_nan() {
        let bytes = payload(&inputs(f32::NAN, f32::INFINITY, -3.0, 2.0));
        let rbr_recording::input::Payload::Input(input) =
            rbr_recording::input::Payload::read(&bytes).expect("an input")
        else {
            panic!("not read back as an input payload");
        };
        assert_eq!(input.steering, 0.0);
        assert_eq!(input.throttle, 0.0, "an infinity is nothing a thumb asks for");
        assert_eq!(input.brake, 0.0, "a negative brake is no brake");
        assert_eq!(input.handbrake, 1.0);
    }
}
