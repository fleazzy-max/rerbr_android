//! The game's own physics (NGP) booted on the phone: what it costs, and whether it steps.
//!
//! The app drives with a bicycle model (`drive`), which has no suspension, no grip and no collision. The game's own
//! physics is the memory image `rbr-standalone`'s boot builds from the install: the desktop program boots it, steps it
//! and compares every step with a recording, and this is the same code called from the app. What it does here is
//! measure: how long the boot takes on the phone, how long a step takes, and where the car ends up. A boot that cannot
//! be built, or a step that panics, is a line in the log rather than a crash, because this runs on a thread of its own.

use std::path::Path;
use std::time::Instant;

use rbr_formats::data::Data;
use rbr_gameplay::weather::{self, Draws, Preset, Season};
use rbr_standalone::boot::Race;
use rbr_standalone::physics;

/// A line of the walk's report: logged where the app runs, nothing in the host's tests, which have no log.
fn say(text: &str) {
    #[cfg(target_os = "android")]
    crate::logging::info(text);
    #[cfg(not(target_os = "android"))]
    let _ = text;
}

/// The steps the probe runs: ten seconds of the game's own step.
const STEPS: u32 = 600;

/// Boots the game's physics for `stage` and `car`, steps it [`STEPS`] times, and says what it cost and where the car
/// ended up. `tyre` is the race's tyre: `0`-`2` tarmac, `3`-`5` gravel, `6` snow.
pub fn probe(install: &Path, stage: &str, car: u32, tyre: u32) -> Result<Vec<String>, String> {
    let data = Data::new(install, None);
    // Logged here rather than returned: a boot that fails must not take the stage's report with it.
    for line in stage_world(&data, stage) {
        say(&format!("physics: {line}"));
    }
    let mut lines = Vec::new();
    let started = Instant::now();
    let stage_data = rbr_standalone::stage::stage_data(&data, stage, car)?;
    let read_ms = started.elapsed().as_millis();

    let season = Season::load();
    let weather = weather::quick_race(&season, stage_data.number, Preset::Good, Draws { row: None, wear: 0 })?;
    let physics = data
        .resolve("Root/physics.rbz")
        .ok_or("physics.rbz: not found in the game folder; the boot reads NGP 7.4.778's")?;
    say(&format!("physics: NGP's archive is {}", physics.display()));
    let race = Race::quick_race(stage_data.number, car, tyre, weather, physics);

    let started = Instant::now();
    let (playback, _image) = physics::boot_playback(&data, &stage_data, stage, &race, false)?;
    let boot_ms = started.elapsed().as_millis();
    let start = rbr_physics::step::read::car_pose(&playback.runner).position;

    let started = Instant::now();
    for _ in 0..STEPS {
        playback.step(None, 1);
    }
    let step_ms = started.elapsed().as_secs_f64() * 1000.0 / f64::from(STEPS);
    let end = rbr_physics::step::read::car_pose(&playback.runner).position;

    let finite = |p: [f32; 3]| p.iter().all(|v| v.is_finite());
    lines.extend([
        format!(
            "the game's physics booted: map {} ({}), car {car}, tyre {tyre}; the stage read in {read_ms} ms, the boot \
             in {boot_ms} ms",
            stage_data.number, stage
        ),
        format!(
            "stepped {STEPS} times: {step_ms:.2} ms a step, so {:.1} steps a second on one thread; a 30 FPS frame has \
             33 ms",
            1000.0 / step_ms.max(0.001)
        ),
        format!(
            "the car sits at ({:.2}, {:.2}, {:.2}) and ended at ({:.2}, {:.2}, {:.2}){}",
            start[0],
            start[1],
            start[2],
            end[0],
            end[1],
            end[2],
            if finite(start) && finite(end) { "" } else { " - NOT FINITE, the boot did not settle" }
        ),
        format!("RSS after the boot and {STEPS} steps: {} MiB", crate::perf::rss_mib()),
    ]);
    Ok(lines)
}

/// What the stage's physics world is made of, read without booting it: the `.col` collision image, the `.mat` material
/// table and the `.trk` collision meshes with their placements — the trees, poles and walls that stop a car.
///
/// Log only: nothing here drives anything. A file that cannot be read is a line, not an error, so the boot still runs.
fn stage_world(data: &Data, stage: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let rss = crate::perf::rss_mib();
    for (extension, what) in [("col", "collision image"), ("mat", "material table"), ("trk", "collision meshes")] {
        let started = Instant::now();
        match rbr_formats::stage_files::read(data, stage, extension) {
            Ok(bytes) => lines.push(format!(
                "{what}: {stage}.{extension}, {} KiB read in {} ms",
                bytes.len() / 1024,
                started.elapsed().as_millis()
            )),
            Err(e) => lines.push(format!("{what}: {stage}.{extension}: {e}")),
        }
    }
    if let Ok(bytes) = rbr_formats::stage_files::read(data, stage, "mat") {
        match rbr_formats::mat::parse(&bytes) {
            Ok(mat) => lines.push(format!("material table: {} entries", mat.entries.len())),
            Err(e) => lines.push(format!("material table: {e:?}")),
        }
    }
    if let Ok(bytes) = rbr_formats::stage_files::read(data, stage, "trk") {
        match rbr_formats::trk::parse(&bytes) {
            Ok(trk) => {
                let mut meshes = 0;
                let mut placements = 0;
                let mut static_meshes = 0;
                let mut drive_line = 0;
                for chunk in &trk.chunks {
                    match &chunk.payload {
                        rbr_formats::trk::ChunkPayload::CollisionMeshes(data) => {
                            meshes += data.meshes.len();
                            static_meshes += data.meshes.iter().filter(|mesh| mesh.is_static()).count();
                            placements += data.meshes.iter().map(|mesh| mesh.objects.len()).sum::<usize>();
                        }
                        rbr_formats::trk::ChunkPayload::DriveLine(data) => drive_line += data.records.len(),
                        rbr_formats::trk::ChunkPayload::Opaque => {}
                    }
                }
                lines.push(format!(
                    "collision meshes: {meshes} ({static_meshes} static), {placements} placements, {drive_line} \
                     drive-line points"
                ));
            }
            Err(e) => lines.push(format!("collision meshes: {e:?}")),
        }
    }
    lines.push(format!("RSS after reading the stage's world: {} MiB (was {rss} MiB)", crate::perf::rss_mib()));
    lines
}

/// Boots and steps the game's physics on a thread of its own, with a panic or a failed boot as a line in the log.
///
/// The boot wants more stack than a thread's default, so this goes through the standalone's own guard. Nothing is
/// waited for: the app keeps drawing while the phone works out whether it can run the game's physics at all.
#[cfg(all(target_os = "android", target_arch = "aarch64"))]
pub fn start(install: std::path::PathBuf, stage: String, car: u32, tyre: u32) {
    let spawned = std::thread::Builder::new().name("ngp-probe".to_owned()).spawn(move || {
        crate::logging::info(&format!(
            "physics: booting the game's own physics for {stage} (car {car}, tyre {tyre}); the car is still driven by \
             the app's own model, this only measures the boot"
        ));
        match physics::run_guarded("the game's physics", move || probe(&install, &stage, car, tyre)) {
            Ok(lines) => {
                for line in lines {
                    crate::logging::info(&format!("physics: {line}"));
                }
            }
            Err(e) => crate::logging::error(&format!("physics: {e}")),
        }
    });
    if let Err(e) = spawned {
        crate::logging::error(&format!("physics: no thread for the probe: {e}"));
    }
}
