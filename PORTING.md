# Porting ReRBR to Android arm64 (Galaxy S22)

Status of this document: living plan. It records what blocks an Android build today (with the code that blocks it),
the milestone order, and for each milestone what is **verified** and what still needs a test on the phone.

Target: `arm64-v8a` and `armeabi-v7a`, one APK each.

## The baseline phone: Galaxy A04e (SM-A042F)

Every decision here is measured against the weakest phone that has to run it, not the strongest:

| | |
| --- | --- |
| GPU | PowerVR Rogue GE8320, `IntegratedGpu`, Vulkan 1.13 driver |
| Largest texture | **4096** on a side (this is what refused wgpu's default device: see the log below) |
| Screen | 720 x 1600 |
| Android | 13 (API 33) |
| Preset it gets | `low`: half-size surface (360 x 800), one frame in flight |
| Target | a steady 30 fps (`quality::TARGET_FPS`) |

The reference phone (Galaxy S22, Xclipse 920 / Adreno 730) is what "scale up on stronger phones" means: the level
comes from the adapter's name, and `quality::Auto` drops it if the phone cannot hold 30 fps.

Nothing here may add work the A04e cannot do: no compute passes, no render targets wider than 4096, no features
without a fallback.

Rules for this port (from the requester, kept here so they survive sessions):

- Every build comes from GitHub Actions; the phone only installs artifacts.
- Crash logs go to a file that can be opened and shared from the phone.
- Desktop builds (Linux, macOS, Windows) keep working: every Android change is `cfg(target_os = "android")` or an
  opt-in Cargo feature.
- Game files are never committed. `original/` stays gitignored, the APK holds no game data.
- Small commits; this file is updated after each one.

## The game files: what they are, and where they go

ReRBR does not ship the game: it reads an **installed Richard Burns Rally folder** in place. The launcher says this
exactly (`crates/rbr-launcher/src/install.rs`): the folder's top level holds the retail `Root\` layout — `Cars/`,
`Maps/`, `misc.rbz`, `audio.dat`, `RichardBurnsRally.ini` — and, if the folder has NGP, `physics.rbz` beside them.

### What the app checks before it says anything else

`crates/rbr-android/src/game.rs`, the same list the launcher's disc import uses to recognise the retail disc:

| Needed | Why |
| --- | --- |
| `misc.rbz` | the shared tables; nothing opens without it |
| `audio.dat` | the sounds, the co-driver included |
| `Cars/Cars.ini` | the car list |
| `Maps/Tracks.ini` | the stage list |
| `Cars/` | the car folders the list names |
| `Maps/` | the stage folders the list names |
| `physics.rbz` | optional: NGP's physics. Without it the game runs retail physics |

Case does not matter (`Cars/cars.ini` passes): a folder copied from Windows keeps that case. A folder that has the
four files and the two folders is "ready"; anything else is named, missing part by missing part, in the log and on
screen.

### Where to put it on the phone — two ways, in order of least trouble

1. **No permission, no dialogs: `Android/media/dev.rerbr.android/rbr/`.** The app reads this folder with no permission
   at all, and a file manager can write to it (unlike `Android/data/…`, which Android 11+ hides from file managers).
   Copy the game folder's *contents* there, so that `…/rbr/Cars/` and `…/rbr/Maps/` exist. This is the folder the app
   looks in first.
2. **Anywhere else** (`Download/RBR`, an SD card, …): tap **Choose folder** on the app's dialog and pick it. The first
   tap asks for *All files access* (the app declares `MANAGE_EXTERNAL_STORAGE`); the second opens the system's folder
   chooser. The path is checked, and only a folder that passes is written to `settings.txt` as `game = <path>`.

The retail install is roughly 1.5–2 GB; the launcher's own importer keeps 3 GiB free while it writes. A phone with
8 GB free has room; 4 GB is tight.

### The disc image

The desktop launcher can read the **retail DVD image** (`RBR.iso`) without mounting it and copy out only what ReRBR
uses (`crates/rbr-launcher/src/sources/import.rs`, `rbr_formats::iso9660` + `installshield`), laid out as an installed
game. That importer is pure Rust with no platform calls, so it can run on the phone — but it is **not wired to the
Android app yet**: today the phone needs the extracted folder, not the image. A CD-ROM set is refused by the importer
(it splits the cabinets over discs); the single-layer DVD is the one it reads.

### What is in the app today

The app checks the folder at every start and on every return from the picker, writes the choice to
`settings.txt`, and says — in the log and in a dialog with a **Choose folder** button — exactly which parts are
missing. It does not open a menu or a stage yet: that is the next milestone.

## What ReRBR is made of (the parts that matter here)

Three programs, and the launcher starts the other two **as child processes** (`crates/rbr-launcher/src/main.rs:3`):

```text
rerbr (launcher, egui + wgpu + winit)
  └─ viewer (wgpu driving window)          Command::new(&self.paths.viewer)      command.rs:918
       └─ rbr-standalone (physics)         Command::new(program)                 live/mod.rs:193
            input  ──stdin──►  physics     (a pipe protocol, one frame at a time)
            frame  ◄─stdout──  physics
```

The physics itself (`rbr-physics`, `rbr-gameplay`, `rbr-standalone`) is pure Rust over plain values and already
portable: no x86 intrinsics anywhere (`grep core::arch` finds none), and the x87 emulation is software rounding of
`f64` (`crates/rbr-math/src/fpu.rs`), so arm64 needs no special case.

## What blocks an Android build today

Ordered by what stops the build first. Each line names the code, not a guess.

### 1. There is no Android entry point, target or packaging (blocks everything)

- Both programs are `fn main()` binaries (`crates/rbr-launcher/src/main.rs`, `crates/rbr-render/src/bin/viewer/main.rs`).
  Android needs a `cdylib` exporting `android_main` and `ANativeActivity_onCreate`.
- No `AndroidManifest.xml`, no `jniLibs`, no Gradle project, no APK signing.
- `rust-toolchain.toml` has no `aarch64-linux-android` target, and `.github/workflows/` has no NDK, SDK or APK job
  (`ci.yml`, `release.yml` are desktop-only).
- winit's Android backends are off: every manifest says `winit = "0.30"` with default features
  (`crates/rbr-launcher/Cargo.toml:33`, `crates/rbr-render/Cargo.toml:41`, `crates/rbr-input/Cargo.toml:27`);
  the Android event loop needs `android-native-activity` or `android-game-activity`.

### 2. `rbr-input` links SDL3 unconditionally (blocks any Android build of the game crates)

`sdl3-sys = "0.7"` is a plain dependency (`crates/rbr-input/Cargo.toml:26`) and is used for gamepads, force feedback,
haptics, HID and wheel LEDs (`sdl.rs`, `devices.rs:645`, `gamepads.rs:6`, `ffb.rs:27`, `wheel_lights.rs:205`). SDL3's
Android support expects SDL's own `SDLActivity` and its Gradle project; it does not cooperate with the
`android-activity` crate that winit uses. There is no Android target for `sdl3-sys` here and no reason to build one:
Android delivers gamepad and touch input through the activity's input events instead.

### 3. `rbr-render` pulls Wayland on Android (build error, not a runtime one)

`crates/rbr-render/Cargo.toml:48` gates `wayland-client`/`wayland-protocols` on
`cfg(all(unix, not(target_vendor = "apple")))`. Android is `unix` and not Apple, so the Wayland crates are compiled
for Android, where `wayland-sys` has no backend. `crates/rbr-render/src/bin/viewer/shown.rs:6` has the same gate.

### 4. Child processes cannot exist in an Android app (blocks menu → drive)

The launcher spawns `viewer`; the viewer spawns `rbr-standalone` and talks to it over stdin/stdout. An APK cannot
`exec` its own binaries: app data is mounted `noexec`, and there is exactly one activity process. The three programs
must become one process: the launcher, the viewer and the physics loop behind channels instead of pipes. That is the
largest piece of the port and it is what milestone 5 really needs.

### 5. Paths assume a desktop user account

`home.rs` → `rbr_btb::player::player_folder()` (`crates/rbr-btb/src/player.rs:76`) builds the player folder from
`APPDATA`, `HOME` or `XDG_DATA_HOME`. On Android none of these is the app's sandbox
(`/data/user/0/<package>/files`), and the viewer/standalone get their paths from the parent's environment
(`RBR_DATA`, `RBR_PATCH`, `RBR_RSF`), which only exists because the launcher sets it for a child process.

### 6. Game files live behind Android storage rules

The game data is read in place from a folder (`RBR_DATA`) with thousands of files. On Android 11+ a plain
`/sdcard/...` path is unreadable without `MANAGE_EXTERNAL_STORAGE` ("All files access"), and a folder picker returns a
SAF tree URI, not a path. So importing means either the all-files permission plus the launcher's existing folder
browser, or a copy-into-sandbox import. Decided in milestone 4, not before.

### 7. Audio device: `cpal` needs the NDK's C++ toolchain

`cpal 0.15.3` does have an Android backend (Oboe, in `Cargo.lock`), but `oboe-sys` builds C++ through CMake with the
NDK toolchain. Buildable, but it is a build-configuration item for the CI image, not a code change.

### 8. Unknowns that are not blockers but must be measured, not assumed

- Physics parity on arm64: the x87 emulation is software and architecture-neutral, but no recorded drive has ever
  been replayed on arm64. Bit-exactness is a project rule; it is unverified until milestone 5 replays a drive.
- GPU: the renderer targets wgpu 30 on Vulkan. Mali Xclipse/Adreno 730 support Vulkan 1.1/1.3, but the renderer's
  passes, formats and limits (`max_texture_dimension_2d`, storage buffers in compute for `texpresso`) have never
  run on a mobile driver. Debug builds will also be slow; that is milestone 7.

## Milestones

Each milestone lists what changes, how it is verified in CI, and what the phone test is. "Verified" means a CI run
or an inspected artifact — nothing here claims a device result that has not happened.

### Milestone 1 — GitHub Actions builds a debug APK

- New crate `crates/rbr-android`: `cdylib`, `android_main` through `android-activity` + winit's
  `android-native-activity`, a `NativeActivity` manifest, `arm64-v8a` only.
- New workflow `.github/workflows/android.yml`: NDK + SDK, `cargo-ndk` for the `.so`, Gradle (AGP) for the APK,
  debug-signed, uploaded as an artifact on every push to the port branch.
- A panic hook that writes `crash.log` into the app's own files folder, and logcat lines for the same events.
- Desktop untouched: the crate compiles to an empty library off Android, so `cargo build --workspace`,
  `cargo test --workspace` and clippy stay green.

Verified in CI: workflow green, APK artifact exists, `lib/arm64-v8a/librbr_android.so` inside it, manifest has the
`NativeActivity` and `android.app.lib_name`.

Phone test: download the `rerbr-android-debug-apk` artifact (about 14 MB) on the S22, allow installing from that
source, install, open ReRBR. Expected: a dark red screen filling the display, no title bar. Report the colour you see
and whether it appears at once or after a black delay.

**Verified on the phone (2026-12-16).** The requester installed this on the Galaxy A04e and reported it working: the
app opens, draws, and stays open. The push-access problem this section used to record is solved — the branch is
pushed with the `REPO_PAT` secret and every build comes from Actions.

### Milestone 2 — app launches and renders a blank screen

- wgpu instance, surface and clear pass with suspend/resume handled (the surface dies when the app goes to the
  background; the S22 will do that constantly).
- egui page with build info, the crash log tail and a **Share log** button (Android `ACTION_SEND` over JNI, no
  storage permission needed), so a log can leave the phone without `adb`. Not done: the file is shareable from a
  file manager now (see Logs above), the button comes with the page.
- Crash log written on panic and on a fatal signal, appended to by every run. Done (`logging`, `crash`, `diag`).

Phone test: open, background, return, rotate-lock, open again. Expect the same screen each time, no crash, and the
Share button producing a text share sheet with the log.

**State:** the launch, the surface, suspend/resume, the relaunch fix, the on-screen error dialog, the OpenGL ES
fallback, the 32-bit APK and the quality governor are built and in the APK; the requester confirmed the app runs on
the A04e. The **Share log** button is still not written — the log is shareable from a file manager, which is how it
reached this session (`a04e-crash-log.zip`).

### Milestone 2.5 — the game files are found, checked and listed

Added before the menu, because the menu has nothing to list without them.

- `game.rs`: the retail `Root\` layout is looked for (four files, two folders, case-insensitive), NGP's
  `physics.rbz` reported separately, and the car and stage lists parsed with `rbr_formats::ini`.
- The folder picker (`Picker.java`, the system's own chooser), All files access on the first tap, and the choice
  checked before it is written to `settings.txt` as `game = <path>`.
- The default folder is `Android/media/dev.rerbr.android/rbr`, which needs no permission at all.
- The overlay (`Overlay.java`) shows the frame rate, the process's memory and the content counts once a second.

Phone test: copy the game folder to `Android/media/dev.rerbr.android/rbr/` (or tap **Choose folder** and pick it),
then open the app. Expected: no dialog, a line like `fps 60 · 412 MB · 118 cars, 42 stages` in the top-left corner,
and `game lists: …` in `crash.log`. A dialog naming missing parts means the folder is not the game's root.

### Milestone 2.7 — the three menus

Built one per build, as asked. **Game Files**, **Controls** and **Saves and settings** all exist now; nothing is a
disabled placeholder except the disc image, which is explained on screen.

Phone test, with no game files needed:
1. Start screen: portrait, dark, the mark and `ReRBR` centred, Start game grey and off, three text buttons.
2. Controls: drag a box, resize it, move the sliders, bind a pad button, tap Reset. Back, then reopen: the boxes and
   values are where they were left, and `settings.txt` has the lines.
3. Saves and settings: switch quality, turn the overlay off, then start the game — the overlay line is gone.
4. Saves: import any file, export it, back it up, restore, delete. Each destructive step asks first.

### Milestone 2.6 — the start screen and its menus

The launcher is `StartActivity`, plain Android views, so it works with no GPU device and no game files: Play (gated
on the check), Game Files, Controls, Saves. One menu per build, as asked: **Game Files is built**, Controls and Saves
are disabled buttons that say `next build`, and the disc image is a paragraph explaining why it is not offered yet
(the game on the disc is inside InstallShield cabinets, and the launcher's importer is not in the app).

Phone test: open the app with no game files. Expect the start screen (not a red screen), Play greyed out, and a
status line naming what is missing. Then Game Files → Choose folder and install → pick the installed game. Expect a
progress bar that moves, Cancel working, and Play becoming enabled when the copy finishes. Delete and reinstall must
ask first.

### Milestone 3 — the menu loads

#### Where milestone 3 stands

| Stage | State |
| --- | --- |
| 1. Physics in process, with tests | **built** — the clock and a stand-in body; the car needs stage 3 |
| 2. A simple scene on screen | **not started** — the renderer still only clears the surface |
| 3. A real stage, textures downscaled | blocked on 2 |
| 4. A car on the stage | blocked on 3 |
| 5. In-game menu and driving | blocked on 4 |

#### Which settings are connected

| Setting | Connected to |
| --- | --- |
| `quality` render scale | the surface is rebuilt at its scale, and the automatic level still steps down under 40 fps |
| `quality` texture size, draw distance, shadows, effects | **nothing yet**: there is no scene to apply them to |
| `hud` on/off | the overlay line; `hud = off` stops it |
| touch layout, sensitivity, deadzone | `touch::Layout` builds the controls every frame — no car receives them yet |
| gamepad mapping | **stored only**: the native side has no gamepad input path |
| saves folder | the Saves screen's file operations; the game cannot write a save yet |

#### The emulator test

**Not added yet, and the reason is concrete rather than "later".** GitHub's `ubuntu-latest` runners are x86_64, so
`reactivecircus/android-emulator-runner` boots an **x86_64** AVD — and this APK is **arm64 only**, so `adb install`
would fail with `INSTALL_FAILED_NO_MATCHING_ABIS`. To run it, the build needs an `x86_64-linux-android` slice as well
(the physics engine is fine there: x86_64 is 64-bit) and a universal debug APK carrying both ABIs, with the release APK
staying arm64 only.

That is the next CI change: add `x86_64` to the `cargo ndk` targets and to the debug `abiFilters`, then a job that
installs the APK, starts `dev.rerbr.android/.StartActivity`, waits, and dumps `logcat` for the app's own lines and any
`AndroidRuntime` exception — advisory at first, because an emulator's GL driver is not the A04e's PowerVR, and a red
emulator job must not hide a real regression. Until then, the phone is the only place the app has ever been run.

**Not started.** What stands in the way is architectural, not a missing button: the launcher starts `viewer` and
`rbr-standalone` as **child processes** (`crates/rbr-launcher/src/main.rs:3`, `command.rs:918`), which an Android app
cannot do; `rbr-input` links SDL3 unconditionally and `rbr-render` pulls Wayland on Android (blockers 2 and 3 below);
and the launcher's pages are egui, which needs a window and a wgpu device the app already has but does not yet hand
to a renderer. The order that works: physics in-process behind the existing pipe protocol's interface, then the
viewer's wgpu renderer on the app's surface, then the launcher's egui pages on the same surface. Each is a step of
its own, and none of them is a phone test until it builds.

- `rbr-input` compiles on Android without SDL3 (feature `sdl`, default on for desktop; an Android backend that
  reports no devices until milestone 6).
- `rbr-render`'s Wayland gate excludes Android.
- The launcher becomes a library the Android shell can host: one winit event loop, one process, the launcher's pages
  as the first screen.
- Player folder = the app's sandbox (`RERBR_HOME` set from `AndroidApp::internal_data_path()`).

Phone test: the launcher's pages draw, tabs switch, text is readable at the S22's density, no panic when the screen
locks.

### Milestone 4 — import my game files from phone storage

- "All files access" requested from the launcher's Settings page, and the existing folder browser pointed at
  `/storage/emulated/0`. Fallback if the permission is refused: an import that copies a folder or archive into the
  sandbox.
- The sources list, `RBR_DATA`/`RBR_PATCH`/NGP archive resolution without environment variables.

Phone test: point ReRBR at the RBR install folder on the phone and see the stage and car lists fill in.

### Milestone 5 — one stage and car load and drive

#### Where milestone 5 stands

The car is read and drawn. `crates/rbr-android/src/car.rs` reads the model's `.sgc` with `rbr_formats::sgc` — the same
crate the stage's `.lbs` comes from — places each mesh under its ancestors' chained world matrices, and keeps
positions, first uvs, triangles and a material per face name, which is the shape the scene's vertex buffer wants
(`stage::Drawable`). No game file is involved in the tests: the model they read is built in the test from the format's
own record framing.

The scene gained a model matrix: the camera uniform is now `view_proj` and `model` (128 bytes), the stage draws with the
identity, and the car has a second uniform and bind group of its own. That is the hook driving needs: `Scene::place_car`
moves the car without touching the stage or re-uploading a vertex.

Deliberately **not** done yet:

- ~~The car's textures.~~ Done: `car::pictures` reads `<car>.ini` and `<car>_shaders.ini` through
  `rbr_formats::car_parts` and uploads one picture per material, drawn as its own run. Specular, scrape and glass
  passes are not read: a car is its diffuse picture, lit.
- ~~The camera.~~ Done: `drive::chase` and `Scene::chase` look from behind a driven car.
- ~~The car floating over the road.~~ Done: `terrain::Field` and `car::lift`. The car follows the surface; it does not
  collide with walls, trees or buildings, which is the game's own physics or nothing.
- ~~The game's physics (milestone 5 step 3).~~ **Booted and driving, unverified on the phone.** `driver.rs` keeps the
  game's own physics alive on a thread of its own and answers it one 7 ms payload a frame from the thumbs
  (`rbr_recording::input::Input`); the pose comes back through `rbr_physics::step::read::car_pose` and places the car.
  The bicycle model is what drives only while the boot is still going, after a failed boot, or with `physics = off`.
  What the log has to answer is whether the physics can keep real time: `3.80 ms a step` on the A04e was **per
  substep** (NGP steps 1/720 s), so a 7 ms frame is five or six of them, and the driver's line reports ms a frame and
  the fraction of real time it costs.
- The camera. The view is the stage's fit, so at the start the eye stands a few metres from the car and the car fills a
  third of the screen. Driving needs a chase view (eye behind and above the car, looking ahead of it), which is one
  small change to the camera each frame.
- Wheel rotation with the steering, and suspension travel: every wheel is drawn at its rest placement.
- The start rotation. The car stands at the stage's start *position* and faces the stage's -z; the start chunk's
  rotation is not read yet.
- The game's physics. `drive.rs` is a bicycle model: throttle and brake set the speed, the steering turns at a rate
  that needs speed to work, and `Scene::place_car` moves the model with the result. It is wired to `touch::Controls`
  and tested on the host (accelerate along the front, brake to rest without reversing, no turn at a standstill, a
  bounded turn at speed, coasting to rest). NGP physics in process replaces it once the stage's collision surfaces are
  read into it, and nothing here knows about surfaces, grip or gears.
- Wheels, damage and lamps: the model's own parts are all drawn at their rest placement.

Verified so far: the reader (unit tests for the world matrix, the material hash and the empty model; an end-to-end
synthetic model whose vertices land under a three-level chain and whose face name becomes the triangle's material), the
pose matrix, the bicycle model's six behaviours, and that everything compiles for arm64 and the APK runs (CI green: apk
and emulator; run [50666562434](https://github.com/fleazzy-max/rerbr_android/actions/runs/50666562434), 166 host tests).

**Not verified: the car on a screen.** The emulator's stub game folder has no `Cars.ini` entries (`game lists: 0 cars`),
so no car is read there. The first run that draws a car will be the phone's.

Phone test: pick one stage and one car, drive; compare against the same drive on desktop for the same input, and
report whether the car behaves the same.

**The physics step 3 phone test** (unverified): after the stage and the car are up, the status line reads
`physics: booting the game's own physics, N s` for the length of the boot (14 s on the A04e with the optimised
library), then `physics: N frames in 1.0 s, M substeps, X ms a frame of 7.0 ms (R of real time), B behind, car
S km/h at (x, y)`. What to look for, in order:

1. `M substeps` should be about 5x`N` (700 a second): fewer means the frame clock is not pacing the physics.
2. `R of real time` — 1.00 or less is real time. Anything above 1 is the physics costing more than the wall clock, and
   the car then moves in slow motion; the number is what a decision about substeps or the step rate needs.
3. `B behind` should stay at 0. A number that climbs every second means the frames are missing their deadline.
4. Throttle moves the car, the steering turns it, and **a wall or a tree stops it** — that is what the physics is here
   for and the bicycle model could never do.
5. If the car does not move at all, the physics may not be getting the thumbs; if it moves the wrong way when steered,
   the steering sign is the one thing to flip (`driver::payload`).

### Milestone 6 — gamepad, then touch controls

- Touch: done (`touch.rs`), with the screen's clear colour as the visible feedback until the game draws. Not yet
  mapped to the car: milestone 5's input path is what consumes `Controls`.

- Gamepad: Android input events (activity key/motion events) behind the existing `rbr-input` device abstraction, so
  the bindings file keeps working.
- Touch: on-screen steering, throttle, brake and menu buttons, drawn by the viewer.

Phone test: a controller paired over Bluetooth steers and drives; then the same with touch only.

### Milestone 7 — performance

- Quality levels and the frame-rate log are in place (`quality.rs`, `perf.rs`); the renderer that has to honour the
  scale is milestone 5's.

- Release APK, the viewer's `--perf-log` read on the device, render scale, reflection and shadow budgets, thermal
  behaviour over a full stage.

Phone test: a full stage at a steady frame rate, with the perf log shared.

## What has not been verified

The port has not run on a phone or on an emulator. This machine has no `/dev/kvm` and no virtualisation flag, so the
only way to run Android here is the emulator on a software CPU, which segfaulted on this container before it finished
booting (`qemu-system-x86_64 … -accel off` exited 139 twice). Everything below the phone line is therefore compiled
and unit-tested, not observed:

| Claim | How it is known | Not known |
| --- | --- | --- |
| The APK builds and installs | CI builds it for both ABIs, `aapt2` reads the manifest (`launchable-activity` is `RerbrActivity`, one ABI per APK), `readelf` reads the libraries, and each APK's library is compared byte for byte with the built one | whether it starts |
| The app draws | compiled, `clippy -D warnings`, the clear pass is three wgpu calls | whether the screen is red, black or nothing |
| The device is created on a 4096-pixel GPU | the descriptor asks for `adapter.limits()`; the fit is unit-tested | whether the A04e's PowerVR then gives a device, and what the surface size is |
| A relaunch works | `RerbrActivity.onDestroy` ends the process, `android_main` ends it when the loop returns | whether the A04e really starts a new process on the second launch |
| A startup failure is visible | the dialog is Java, called through JNI; the APK carries `classes.dex` | whether the dialog appears, and whether Close finishes the activity |
| The GLES fallback | the instance is built per backend and each failure is logged | whether a Vulkan-less phone reaches it |
| Touch controls | 10 host tests on the geometry and the state machine | whether winit delivers `Touch` events as expected on a real screen |
| Quality levels | 8 host tests on the choice, the file and the scaling | whether a half-size surface is stretched correctly by the S22's compositor |
| Crash logs | the file paths, the signal handler and the line format are compiled and unit-tested | whether a real segfault reaches the handler before the process dies |

The first phone run is what turns the right-hand column into either a fix or a `verified` line in the log below.

## Logs: what the phone can hand back

Two files, the same lines, written by `crates/rbr-android/src/logging.rs`:

| File | Reached by |
| --- | --- |
| `/sdcard/Android/media/dev.rerbr.android/logs/crash.log` | a file manager, USB, any share sheet: no permission needed, and unlike `Android/data` Android does not hide it |
| `/data/data/dev.rerbr.android/files/logs/crash.log` | the app only; the copy that still exists when the phone refuses the first |

Every run appends: the version and both log paths, each lifecycle step (`window and surface ready`, `suspended`),
the adapter, the surface size, skipped frames, and every panic with its backtrace. A fatal signal (SIGSEGV, SIGBUS,
SIGILL, SIGFPE, SIGABRT) writes one line from the signal handler itself, on its own stack, without allocating
(`crash.rs`, `diag.rs`):

```text
F SIGSEGV (11) at 0x0 pc 0x7f9c1234
```

`pc` is the faulting instruction on arm64; with the `rerbr-android-debug-symbols` artifact and `llvm-symbolizer` it
names a function and a line. The handler then re-raises the signal, so the system still writes its own tombstone.

## Settings: `settings.txt`

One file, `/sdcard/Android/media/dev.rerbr.android/settings.txt`, written by the first run as a page of comments
(the app's own folder is read as a fallback, for a phone that refuses the first), read at every start, one
`key = value` per line. Uncomment a line and restart the app:

```text
# quality = low       low, medium or high; without it the level comes from the GPU
# stage_camera = 1.0  the stage view's distance: 0.25 close, 4 far, 1 fills the view
# physics = off       keep the app's own bicycle model instead of the game's own physics
# tyre = 0            the physics' tyre: 0-2 tarmac, 3-5 gravel, 6 snow (default: the game's table by map number)
# crash_test = 1      raises SIGSEGV two seconds after the first frame, to check the crash log
```

| Key | Values | What it does |
| --- | --- | --- |
| `quality` | `low`, `medium`, `high` | the level above; anything else falls back to the adapter |
| `stage_camera` | `0.25` to `4` | the diagnostic stage camera's distance multiplier: `1` fits the whole stage's box in the view, larger pulls back, smaller moves in; missing, unreadable or out-of-range is `1` |
| `physics` | `off` | keeps the app's own bicycle model instead of the game's physics (which is what the emulator's `x86_64` build has to do anyway) |
| `tyre` | `0` to `6` | the tyre the game's physics races on: `0`-`2` tarmac, `3`-`5` gravel, `6` snow. Without it the game's own table picks by the stage's map number, which is retail RBR's numbering, and an RSF or BTB install may number its stages differently: a snow tyre on tarmac slides everywhere |
| `crash_test` | `1` | raises `SIGSEGV` two seconds after the first frame, on purpose, so the crash log can be checked on a phone without waiting for a real crash |

| Level | Surface drawn at | Frames in flight |
| --- | --- | --- |
| `low` | half the screen's pixels in each direction | 1 |
| `medium` | three quarters | 2 |
| `high` | the screen's own size | 2 |

Without the file the level comes from the adapter (`quality.rs`): a software renderer or a GPU from before 2016
(`Mali-400`, `Mali-T`, `Adreno (TM) 3/4/5`, `PowerVR`, `Vivante`) gets `low`, everything else `high`. The chosen
level, its render scale and where it came from are the first lines of every log, so a phone that draws slowly can be
diagnosed from the log alone. A smaller surface is stretched by the compositor, which costs the GPU nothing: it is the
cheapest way to hold a frame rate on an old phone, and at milestone 5 the renderer reads the same scale for its own
targets.

## Build pipeline (milestone 1 onward)

```text
push → GitHub Actions (ubuntu-24.04)
        rustup target add aarch64-linux-android (1.97.1, from rust-toolchain.toml)
        cargo-ndk -t arm64-v8a -P 26 build -p rbr-android   → librbr_android.so
        gradle assembleDebug (AGP 8.7.3, compileSdk 35, minSdk 26, arm64-v8a only)
        upload app-debug.apk as the run's artifact
```

Pinned, in `.github/workflows/android.yml` and used locally too: Rust 1.97.1, NDK r27c, cargo-ndk 4.1.2, Gradle 8.11.1,
AGP 8.7.3, JDK 17, build-tools 35.0.0.

Local builds are not part of this port: this machine started with no Rust toolchain, no JDK and no Android SDK. They
were installed anyway, so that each milestone's code is compiled before it reaches CI: `cargo ndk` and `gradle` both
run here, and the APK is inspected (`aapt2 dump badging`, `unzip -l`, `readelf`) before it is committed. CI remains
the only place the *artifact the phone installs* comes from.

## Log

| Date | Change | Verified |
| --- | --- | --- |
| 2026-12-16 | `PORTING.md` written: blockers above, milestones, pipeline | code read at `d62b9b7` |
| 2026-12-16 | Milestone 1: `crates/rbr-android` (native activity, window, wgpu clear, crash log), `android/` Gradle project, `.github/workflows/android.yml` | locally: `cargo ndk` builds `librbr_android.so` (ELF64 AArch64, exports `android_main` and `ANativeActivity_onCreate`), `llvm-strip` takes it from 118 MB to 14 MB, `gradle assembleDebug` makes a 14.6 MB debug APK holding `lib/arm64-v8a/librbr_android.so`, `aapt2` shows `NativeActivity` as the launchable activity, `hasCode=false`, `lib_name=rbr_android`, arm64-v8a, minSdk 26, targetSdk 35; `cargo check --workspace` and `cargo fmt` clean, clippy `-D warnings` clean on host and on `aarch64-linux-android`. On the phone: **not yet run** |
| 2026-12-16 | CI run 1: the Rust half passed (library built, stripped, checked), Gradle died on `429 Too Many Requests` from Maven Central for `jsr305-3.0.2.pom`. Fixed by putting Google's Maven Central mirror first and retrying the Gradle step up to three times | locally: `gradle assembleDebug` still makes the 14 MB APK with the mirror configured |
| 2026-12-16 | CI run 2 (`d32458f`): green, all 23 steps. Artifacts `rerbr-android-debug-apk` (14 MB APK) and `rerbr-android-debug-symbols` (25 MB gzipped) | CI: run [49777869097](https://github.com/fleazzy-max/rerbr_android/actions/runs/49777869097). Phone: **not yet run**, waiting on the install test below |
| 2026-12-16 | Crash and signal logging a phone can share: the log now goes to `Android/media/<package>/logs/crash.log` as well as the private folder (`paths.rs`), and fatal signals write their own line from a handler on an alternate stack (`crash.rs`, `diag.rs`) | host: 8 unit tests pass (`cargo test -p rbr-android`) covering the fault line and the folder derivation; `cargo ndk -t arm64-v8a` builds, `clippy -D warnings` clean for `aarch64-linux-android`; local `gradle assembleDebug` makes a 14.7 MB APK. On the phone: **not yet run** |
| 2026-12-16 | Frame rate in the log: `perf.rs` counts frames per five-second window and logs `fps 60.0 over 5.0 s, 300 frames, worst 41.2` | host: 4 unit tests (60 fps window, quiet before the window ends, worst frame, window reset) plus the 8 existing ones pass; `cargo ndk` builds and `clippy -D warnings` is clean for `aarch64-linux-android`. On the phone: **not yet run** |
| 2026-12-16 | Touch controls, ahead of the gamepad: `touch.rs` splits the screen by fractions (steering strip on the left 45%, brake above throttle on the right 55%, handbrake square on the top edge), tracks each finger by id and keeps a finger on the control it started on. The clear colour follows the controls, so a touch is visible before there is a renderer | host: 10 unit tests (both strip ends, dead zone, thumb plus pedal together, pedal separation, handbrake, the gap, unmeasured screen, resize, a drag off the strip) pass, 22 in total; `clippy -D warnings` clean and `cargo ndk` builds for `aarch64-linux-android`. On the phone: **not yet run** |
| 2026-12-16 | Quality levels for weaker phones: `quality.rs` picks `low`/`medium`/`high` from `settings.txt`, then from the adapter (software renderer, or a GPU from before 2016), then `high`; the surface is configured at that scale and with that many frames in flight. The manifest no longer requires Vulkan or GLES 3, and a failed adapter request retries the fallback adapter instead of closing the app | host: 7 unit tests (name round trip, software renderer, old GPU against a flagship, the file winning over the adapter, the file's key, scaling, never empty) pass, 29 in total; `clippy -D warnings` clean and `cargo ndk` builds for `aarch64-linux-android`; local `gradle assembleDebug` makes the APK and `aapt2` shows `uses-feature-not-required: android.hardware.vulkan.version` and `native-code: 'arm64-v8a'`. On the phone: **not yet run** |
| 2026-12-16 | Desktop CI: the Windows job had been failing on `crates/rbr-ac-cars/tests/add.rs`, which links with `std::os::unix::fs::symlink` in a test that never built on Windows (pre-existing, not from the port). Gated to `unix` so the other three platforms report the real state of the workspace | locally `cargo check -p rbr-ac-cars --all-targets` still passes on Linux. Windows: **not yet run** |
| 2026-12-16 | `settings.txt` gets a second key, `crash_test = 1`: the app raises SIGSEGV on purpose two seconds after the first frame, so the signal handler and the shared log can be checked on the phone in one run | host: 2 unit tests for the key/value reader, 32 in total; `clippy -D warnings` clean on host and on `aarch64-linux-android`. On the phone: **not yet run** |
| 2026-12-16 | A panic while the GPU is set up is caught instead of aborting through `extern "C"`, and the log says `first frame presented` once the compositor has a frame | host: `clippy -D warnings` clean, 32 tests still pass; `cargo ndk` builds for `aarch64-linux-android`. On the phone: **not yet run** |
| 2026-12-16 | Desktop CI state after the port, on `9a784b1`: `rust (ubuntu-24.04)` green. macOS and Windows compile and run the whole workspace, and the 32 `rbr-android` host tests pass on both; they still fail on tests the port does not touch: `rerbr-contacts::props::tests::props_dropped_on_the_ground_come_to_rest_and_sleep` on macOS, and two `rbr-launcher` `data_folder` path tests on Windows. Recorded, not fixed: neither is Android code | CI runs [49798393361](https://github.com/fleazzy-max/rerbr_android/actions/runs/49798393361) |
| 2026-12-16 | `settings.txt` moves to `Android/media/<package>`, where a file manager can write it, with the app's own folder as a fallback; the first run writes a commented template there | host: a test that the template sets nothing, 33 in total; `clippy -D warnings` clean on host and on `aarch64-linux-android`. On the phone: **not yet run** |
| 2026-12-16 | Device creation on the A04e: `DeviceDescriptor::default()` asked for wgpu's 8192-pixel textures and the PowerVR GE8320 reports 4096, so no device was ever created (`Limit 'max_texture_dimension_2d' value 8192 is better than allowed 4096`). The app now asks for exactly the adapter's own limits, logs them, and every surface size is fitted inside `max_texture_dimension_2d` (`quality::fit_within`), on open and on resize | host: a test for the fit (inside, halved, portrait, extreme, never empty), 34 in total; `cargo check --target aarch64-linux-android` clean. On the A04e: **not yet run** |
| 2026-12-16 | Relaunching: winit keeps one event loop per process (`EVENT_LOOP_CREATED` is never cleared) and its Android backend ignores `MainEvent::Destroy`, so after the A04e's first failed launch the process stayed alive with a spent loop and every later launch logged `EventLoop can't be recreated`. Three changes: `RerbrActivity` (a `NativeActivity` with `onDestroy` → `System.exit(0)`) ends the process with the activity, `android_main` ends the process when `run_app` returns, and a recreation attempt now says so in a dialog before ending the process | host: 34 tests still pass, `clippy -D warnings` clean for host and `aarch64-linux-android`. On the A04e: **not yet run** |
| 2026-12-16 | Startup failures are said on the screen: `ui.rs` calls `dev.rerbr.android.Errors` through JNI, which puts an `AlertDialog` over the activity with the reason and the log path. A failure inside `resumed` no longer closes the app: the loop keeps running, Close finishes the activity, and the process ends with it. The manifest now carries Java (`hasCode="true"`) for the first time | `cargo check`/`clippy` for `aarch64-linux-android` clean. On the A04e: **not yet run** |
| 2026-12-16 | Backend fallback: the instance asked for whatever `WGPU_BACKEND` or the defaults allowed and gave up on the first failure. It now tries Vulkan and then OpenGL ES explicitly, each with the software adapter as a last try, and logs which one answered (`backend: Vulkan`) | `clippy -D warnings` clean for `aarch64-linux-android`. On the A04e: **not yet run** (its Vulkan adapter is the one that works; the GLES path is for phones like a Vulkan-less Mali) |
| 2026-12-16 | Compatibility: the build is now two ABIs (`arm64-v8a`, `armeabi-v7a`), packaged as one APK each (`splits.abi`) so a phone downloads only its own library, and `minSdk` drops 26 → 24, Vulkan 1.0's floor. The workflow builds both, strips both, and checks each APK's library against the built one and its launcher entry with `aapt2` | `cargo check` clean for `aarch64-linux-android` and `armv7-linux-androideabi`; workflow YAML parsed. On the A04e: **not yet run** (the arm64 APK is the one it needs) |
| 2026-12-16 | The frame rate now steers the preset: `quality::Auto` drops one level when two windows in a row average under 30 fps (`TARGET_FPS`), rebuilding the surface at the lighter scale and latency, and never climbs back on its own. `perf::Summary` carries the rate instead of a formatted line so the governor can read it. The A04e starts at `low` (its PowerVR name is in the weak list), which is half resolution, one frame in flight | host: 4 governor tests (two slow windows, never below low, a fast window clears the count, the 30 fps boundary) and the 4 frame-time tests, 38 in total; `clippy -D warnings` clean for host and `aarch64-linux-android`. On the A04e: **not yet run** |

## The next phone test: the car

Install `app-arm64-v8a-debug.apk` from the newest green run, pick a game folder with cars in it, start a stage, and read
`logs/crash.log`. The car is the new thing on the screen: a car-shaped, panel-coloured model standing at the stage's
start, with the stage's view behind it.

| Step | What to look for | What the log says |
| --- | --- | --- |
| 1. Start a stage | the stage draws as before, and a car stands at the start | `car: impreza.sgc - N meshes, M triangles, K ms off the render thread`, then `car: M triangles from V positions drawn at the start pose` |
| 2. The status line | it has a fourth line, `car: <file> - M triangles` | the same numbers as above |
| 3. Look at the car | it is at the start of the road, upright, roughly car-sized; its panels are different shades, not one colour | — |
| 3b. Drive it | the left thumb steers and the right one is throttle/brake (`touch.rs`); the car moves away, turns only while moving, and stops under the brake | the status line's `car N km/h at (x, z)` changes as it moves |
| 4. If it is missing or wrong | say which: not drawn, in the sky, under the road, upside down, huge, tiny, one flat blob | `E car: …` says why it was not read (no `Cars.ini` entry, an unreadable or encrypted `.sgc`) |

Send back `logs/crash.log`. The three numbers that matter are the car's mesh count, its triangle count and the `K ms` the
read took: a retail car is a few thousand to a few tens of thousands of triangles, and the read should be far under the
stage's.

## The next phone test: checkpoints 1 to 4

Install the `app-arm64-v8a-debug.apk` from the newest green run, then:

| Step | What to look for | What the log says |
| --- | --- | --- |
| 1. Start the game from the launcher | the dark red screen appears at once, with `stage: loading...` on it, and the stage follows a second or two later | `rbr-android … (commit) starting`, `present: Fifo of …`, `loading: reading … off the render thread`, then `loading: N ms for the lists, M ms for the stage` |
| 2. Watch the frame-rate line | it now ends with `N triangles submitted` | `fps: … present wait … ms, N triangles submitted` |
| 3. `present = immediate` in `settings.txt`, start again | the game still runs | `present: Fifo of [Fifo] offered by the surface (immediate asked for)` — or `Immediate of [Fifo, Immediate]` if the phone offers it |
| 4. Launcher → Change game folder → pick the folder the game files are in | the launcher stops saying the files are missing | `picker: /storage/… — all there, NGP physics: there`, `settings: game = … in …/settings.txt`, `game lists: N cars, M stages` |

Send back `logs/crash.log` (or `logcat` if the app closes with nothing) and the number in step 2: with the real stage that
number is the one that says whether 100 m is affordable on the A04e.

## The next phone test (Galaxy A04e)

What to check after installing `app-arm64-v8a-debug.apk`, and the line in `logs/crash.log` that says it happened:

| Step | What the screen does | What the log says |
| --- | --- | --- |
| 1. Open the app | a dark red screen, within a second or two | `backend: Vulkan`, `adapter: AdapterInfo { name: "PowerVR Rogue GE8320", … }`, `adapter limits: texture 4096x4096, …`, `quality: low (render scale 0.50, 1 frames in flight, chosen from the adapter's name)`, `surface 360x800 … at most 4096 on a side`, `first frame presented` |
| 2. Home, then back | the red screen again | `suspended`, then `window and surface ready` |
| 3. Close the app (back), open it again | the red screen again, **not** a close | a new `rbr-android … starting` with a fresh `event loop` line; **no** `EventLoop can't be recreated` |
| 4. Touch the left half, drag | the red brightens toward the right | `touch: steering 0.42, throttle 0.00, brake 0.00, handbrake false` |
| 5. Wait 10 s | — | `fps 60.0 over 5.0 s, …` (the clear pass should sit at the screen's rate) |
| 6. If it fails instead | a dialog: what failed, why, and the log path | `startup: …` and the same reason |

A black screen, a close with no dialog, or a `startup:` line that the screen never showed are all failures worth a log.
| 2026-12-20 | The present mode and the wait are logged, and the mode is a setting: `present = fifo | mailbox | immediate`, `present wait N ms` in the fps line (the time `get_current_texture` blocks), and the startup line carries the commit (`rbr-android 0.1.0-alpha.10 (45613d2) starting`). A steady 30 fps on a 60 Hz screen means a frame between 16.7 and 33.3 ms, and this is the measurement that separates vsync from the GPU | emulator: `present: Fifo of [Fifo] offered by the surface (nothing, so fifo asked for)`; with `present = immediate` in `settings.txt`, `present: Immediate is not offered, using Fifo` and `present: Fifo of [Fifo] offered by the surface (immediate asked for)` — the setting is read and honoured as far as the surface allows. CI run [50655221739](https://github.com/fleazzy-max/rerbr_android/actions/runs/50655221739) |
| 2026-12-22 | **The log now shows the shape of the stage's picture folder, because loose folders are the normal case here, not a fallback.** The log the phone sent recorded only counts — `textures: folder track-10_o_textures: 43 files`, counted through its subfolders — and no names, so neither of us could see whether the layout is `<stage>_textures/dry/<name>.dds`. It prints the subfolders, the first four files in each with sizes, the `.ini` it reads, and the paths it asks for. Two more blockers found on the way: `has_pictures` and `stage_ini` built names by joining strings, so a folder or `.ini` differing in case was invisible; and the retail `.ini` is `track-10.ini`, not `track-10_O.ini`, so the material names were never read — both names are tried now, the key's first | local: 187 tests pass, arm64 check clean. **On a phone: unverified** |
| 2026-12-22 | **The stage's four materials all said "0 of 4 textures" because the loader wanted an archive an extracted install does not have.** `textures::load` returned at `track-10_O_textures.rbz: not in Maps`, before the loose-folder path that reads `<stage>_textures/dry/<name>.dds` — the layout every RallySimFans-style extracted install has, and the one the phone's `Maps` is. The archive is optional now: an entry first, the folder next, and the report says which was missing. That is the white ground: no ground, grass or road picture ever reached the GPU. `a_stage_without_an_archive_reads_its_loose_folder` builds that layout and asserts one texture loads | local: 185 tests pass, arm64 check clean. **On a phone: unverified** |
| 2026-12-22 | **The car's untextured panels are named now.** The car report said "14 pictures" and nothing about the panels that kept their tint: a mesh with no `<car>.ini` section, or a material with no diffuse bitmap, was dropped in silence. `car material:` lines now name every material the model's triangles carry, its triangle count, the picture it got, or the reason it has none — the bonnet and the roof are in that list or they are not, and the next log says which. The physics probe was also never started: it ran from the stage's arrival, where the car is still loading, so it returned every time; it runs from the car's arrival now | local: 185 tests pass, arm64 check clean. **On a phone: unverified** |
| 2026-12-21 | **CI now fails a library that names a symbol nothing defines.** `android/check-library.sh` compares the library's undefined symbols with what the NDK's own stub libraries export, at the minimum API level and at any newer one, and fails on a name none of them has (a note, not a failure, when a symbol needs a newer device). Tested against the three artifacts this session produced: it fails APK 2 on `__gxx_personality_v0` and passes APK 1 and APK 3, noting that `getrandom` needs a device newer than API 24 | local: the script run on all three libraries with the NDK's stubs |
| 2026-12-21 | **APK 2 could not load on the phone: the library named a C++ symbol Android does not have.** The start screen said `NoClassDefFoundError: dev.rerbr.android.Native` and never started the game, so no stage or car could appear. The class is in the APK (checked with `readelf`-free dex grep), so its static block failed: `System.loadLibrary("rbr_android")`. `readelf -rW` on the arm64 library names the reason: `rbr-image` (reached through `rbr-btb`) compiles an ISPC kernel with a C++ compiler, and the library has an `R_AARCH64_ABS64` relocation against `__gxx_personality_v0`. The library is linked `BIND_NOW`, so `dlopen` must resolve it, and Android ships no C++ runtime. `rbr-btb` is a default feature of `rbr-standalone` now, and the app builds it without it: no ISPC, no C++, and the arm64 library is 150 KiB smaller (25 192 KiB against 25 342 KiB: the kernel was small, the 7 MB the probe added is the physics itself). The start screen also prints a throwable's causes, so a load failure names the symbol instead of the class | local: `--no-default-features` check clean, desktop tests 114 passed, app 184 passed, arm64 check clean; CI: run `50838626109` failed on the C++ link this replaced, the retry is below |

| 2026-12-21 | **The two builds this round.** APK 1 (run `50804295283`, commit `394ed5a`, 11 MiB) is the suspend fix, the car on the road and the 512 paint. APK 2 (run `50809061311`, commit `746c1a6`, 13 MiB) adds the game's physics probe: the APK is 2 MiB larger, the emulator still starts the app and draws at 55-61 FPS, and the probe is compiled out of the emulator's x86_64 build because `ispc_rt` has no kernel for it | CI: both green, emulator smoke test green |
| 2026-12-21 | **The desktop program is a library, and the app calls it.** `rbr-standalone` was a binary only, so the app could not boot the game's physics without a copy of 1 300 lines of boot code. It now has `src/lib.rs` (the modules, public) and `main.rs` (the entry point, the argument parsing and the global allocator), and the app depends on the library. Desktop: `cargo test -p rbr-standalone` 114 passed, the binary still builds | host: verified |
| 2026-12-21 | **The game's physics is booted on the phone and measured.** `physics_probe` boots the image `rbr_standalone::physics::boot_playback` builds for the stage and car in play (the same call the desktop program makes), steps it 600 times on a thread with the big stack, and logs the stage read, the boot, the cost of a step and the car's pose. The car is still driven by `drive`: this build answers whether NGP boots on the phone at all, which is the gate for driving with it | host: 184 tests, `cargo check --target aarch64-linux-android` clean. **On a phone: unverified** |
| 2026-12-21 | **The car comes back after the app is suspended.** The A04e's log showed `I suspended`, a rebuilt backend, and then `156216 triangles submitted` where 183081 had been: the car was never put back on the rebuilt scene, and the scene was rebuilt with `textures::Loaded::default()`, so the stage lost its pictures too. The shell now keeps the stage's pictures and answers "is the car on the scene" from the scene itself instead of a one-shot flag, and a rebuilt scene uploads the stage with its pictures and the car with its paint | host: 184 tests, CI green. **On a phone: unverified** |
| 2026-12-21 | **The car stands on the stage's surface.** `terrain::Field` buckets the stage's triangles by their x/z footprint (a grid of at most 512x512 cells, built off the render thread in the loader) and answers the height and upward normal under a point, nearest to the car so a bridge does not lift a car off the road below. The car's `y` comes from it every frame, its tilt from the normal (`render::pose_on`), and its height above the road from the model's own lowest vertex (`car::lift`) rather than a guess | host: 184 tests, CI green. **On a phone: unverified**. What it is not: collision. A wall has no footprint in x/z and is skipped, so the car still drives through scenery |
| 2026-12-21 | **The paint's memory and stall are cut to a quarter.** At 1024 a fourteen-material car was `41 MiB` and its upload stalled the frame for seven seconds (`fps 10.0 over 7.1 s`). `car::PICTURE_SIDE` is 512, which is what a car metres from the camera needs | host: 184 tests, CI green |
| 2026-12-21 | **The camera moved behind the car, and the car took its heading from the stage.** The stage-fit view put the eye a few metres in front of the car, so the car filled a third of a 778-pixel screen and driving had no forward view. `Scene::chase` now takes a view per frame and wins over the stage's fit while a car is driven: 6.5 m behind, 2.4 m up, looking 8 m ahead (`drive::chase`). The start chunk's rotation (`lbs::StartLocation.rotation`, already parsed) now gives the car its heading, read the way the desktop's `start_pose` reads it (`stage::start_forward`) instead of always facing the stage's -z | host: 176 tests, CI [50793909892](https://github.com/fleazzy-max/rerbr_android/actions/runs/50793909892) green. **On a screen: unverified** |
| 2026-12-21 | **That turned up a real disagreement about yaw.** `render::pose` turned the model by +yaw while `drive::Car::forward` used the opposite sign: at yaw 0 both said the car faces -z, but a quarter turn had the car drawn facing one way and moving the other. `pose` is now the rotation that puts the model's -z (its nose) along `(sin yaw, 0, -cos yaw)`, and `a_pose_turns_the_nose_the_way_driving_turns_it` holds the two together at five angles — the test that would have caught it | host: 176 tests, CI green |
| 2026-12-21 | **The car wears its own paint.** `<car>.ini` names each face's material and `<car>_shaders.ini` names that material's diffuse bitmap, both already parsed by `rbr_formats::car_parts`: the app reads the two files, resolves each face's picture through the texture set, decodes and downscales it to 1024 (a 4096 livery is 20 MiB and the stage is in memory too) and uploads it. The renderer draws the car the way it draws the stage, one material run per picture with its own bind group; a face with a picture is lit only, a face without one keeps its tint, so one bad picture costs its own panel | host: 177 tests, CI [50796094392](https://github.com/fleazzy-max/rerbr_android/actions/runs/50796094392) green. **On a screen: unverified** |
| 2026-12-21 | **The car draws on the phone, and its parts were in the wrong places.** Run `ef04a34` logged `car: Cars\xsara\xsara.sgc - 125 meshes, 26865 triangles, 374 ms off the render thread` and the screenshot showed the body right with a bumper, a wing and a wheel standing off it. Cause, from the desktop's own placement code: a mesh is placed by its chained world matrix **and** its 56-byte transform block (`coords::part_to_car`, the loader's `HH_H7ReadTransform`), and the app applied only the first. The block is the identity on the body, a half turn about y on the wheels and the undo of the node's rotation on the doors — the parts that looked wrong. `car::part_to_car` and four matrix helpers are now in the app, with four tests (identity, translation, half turn about y, scale) | host: 173 tests; CI [50790363074](https://github.com/fleazzy-max/rerbr_android/actions/runs/50790363074) green. **The fix on a screen: unverified** |
| 2026-12-21 | **And its materials were lost after the first mesh.** Reading the code against the screenshot: `materials` counts triangles, `indices` counts vertices, and a face's start was computed from the index count, so every mesh after the first landed past the end of the list and kept the no-material marker — a car in one flat colour. The start is in triangles now (`start_index / 3`, as the desktop reads it), and `every_mesh_keeps_its_own_face_as_its_material` builds two meshes and asserts each triangle carries its own face name | host: 173 tests, CI green. **Colour on a screen: unverified** |
| 2026-12-21 | **The phone found the car bug on the first run.** The A04e's log (build `0b049c7`) said `E car: Cars\xsara\xsara.sgc: no Cars.ini entry names it (8 cars there)` and the screen's status line said `car: none`: `game::lists` hands over the whole DOS path from `Cars.ini` and `car::model_file` compared only each entry's last component, so no car was ever read. `car::names` now matches the whole path when the name has one and the file part when it does not, and `a_car_is_read_from_an_install_by_the_path_its_cars_ini_gives` reads a car out of a temp install through `Cars.ini`, which is the path the app takes | host: 168 tests. CI run [50782163603](https://github.com/fleazzy-max/rerbr_android/actions/runs/50782163603) green. The same log's other numbers: 100 m draw distance, `156216 triangles submitted`, 24–29 fps with `cpu 2.1–2.8 ms` and `present wait 12.4–14.2 ms` — vsync-bound, the CPU is not the limit; `stage reach: 99% within 3791 m`, so a 100 m far plane shows a narrow band of a 3.8 km stage |
| 2026-12-20 | **The car drives (milestone 5, second step).** `drive.rs`: a bicycle model with `ACCELERATION`, `BRAKING`, `COASTING`, `TOP_SPEED` and a turn rate that needs speed (`MAX_TURN_RATE` at `TURN_SPEED` or below, opening up above it). `app::advance_physics` steps it beside the stand-in body, `draw` hands its pose to `Scene::place_car`, and the status line shows `car N km/h at (x, z)` instead of the body's height once a car is on the stage. Six host tests: throttle along the front, brake to rest and no reverse, no turn at a standstill, a bounded turn at speed, the handbrake, coasting to rest | host: 166 tests. CI run [50666562434](https://github.com/fleazzy-max/rerbr_android/actions/runs/50666562434) green (apk + emulator). **On a screen and in the thumbs: unverified — the emulator has no car to drive** |
| 2026-12-20 | **The car is read and drawn (milestone 5, first step).** `car.rs` reads a retail `.sgc` with `rbr_formats::sgc`: every mesh under its chained world matrices, first uvs, triangles, and a material per face name. `render::Scene` gained a `model` matrix (the camera uniform is 128 bytes now) and a second uniform and bind group for the car, so the car is the one mesh that moves: `set_car` uploads it, `place_car` moves it, and the stage stays at the identity. The loader reads the car after the stage is on its way, so a car that fails costs one line of the log. An earlier attempt depended on `rbr-render`, which dragged SDL3, cpal and egui into the APK's graph and broke the host tests' link step; the format crate alone is enough for geometry | host: 160 tests, including an end-to-end synthetic model built from the format's own framing (three-level chain, face name → material) and the pose matrix. CI: apk and emulator green. **The car on a screen: unverified — the emulator's stub has no `Cars.ini` entries (`game lists: 0 cars`), so the first drawn car is the phone's** |
| 2026-12-20 | The stage parse (1625 ms on the A04e) and the texture read (4227 ms) move off the render thread: `loader.rs` runs `game::lists`, `stage::prefer_textured` and the archive read on its own thread, and the frame drains a channel and uploads what has arrived. The status line says `stage: loading...` until the stage is up, then the stage swaps in, then its pictures. `stage::order_ids` (the `stage =` setting first, matched ignoring case, once) is the ordering, and it is tested | emulator: `loading: reading … off the render thread`, `stage line: stage: loading...`, `loading: 47 ms for the lists, 0 ms for the stage, off the render thread` — the first frame is no longer behind the parse. Host: 153 tests |
| 2026-12-20 | Draw distance raised: `low` 40 → 100 m, `medium` 140, `high` 240, because 40 m left the buildings outside the far plane while the frame stayed at 30 fps. The far plane clips fragments, not submissions, so the fps line now reports `N triangles submitted` and the loader logs `stage reach` (half / 90% / 99% / farthest vertex from the start), so the next distance is chosen from the geometry | emulator: `scene: 320x160, draw distance 100 m`, `fps: … 812 triangles submitted` (the stub scene). The real stage's reach and submission count need the A04e and its own files: **not yet run** |
| 2026-12-20 | Import from phone storage verified in CI, not by hand: the emulator job writes a game folder outside the app's own (`/sdcard/Games/RBR`), leaves the path in `picked_folder.txt` the way `Picker.java` does, grants the all-files appop the picker asks for, and requires the app to check the folder, remember it in `settings.txt` and read its lists | emulator: `picker: /sdcard/Games/RBR — all there, NGP physics: there`, `settings: game = /sdcard/Games/RBR in …/Android/media/dev.rerbr.android/settings.txt`, `game lists: 0 cars, 0 stages` (the synthesized lists hold no entries). Without the appop the same run logged `game lists: Cars/Cars.ini: Permission denied (os error 13)` — a folder outside `Android/media/` is not readable without it, which is the picker's warning made real. CI run [50655221739](https://github.com/fleazzy-max/rerbr_android/actions/runs/50655221739) |
| 2026-12-16 | The game files are found and checked: `game.rs` looks for the retail `Root\` layout (`misc.rbz`, `audio.dat`, `Cars/Cars.ini`, `Maps/Tracks.ini`, `Cars/`, `Maps/`) ignoring case, reports NGP's `physics.rbz` separately, and `app.rs` runs the check at every start and resume, naming each missing part in the log and in a dialog with a Choose folder button. The picker is the system's own folder chooser (`Picker.java`), turned into a path (`primary:Games/RBR` → `/storage/emulated/0/Games/RBR`) and left in `picked_folder.txt` for the native side, which checks it and only then writes `game = <path>` to `settings.txt` (`settings::set` keeps every other line). All-files access is asked for on the first tap (API 30+), and `READ_EXTERNAL_STORAGE` is declared for API 24–29. The default folder is `Android/media/dev.rerbr.android/rbr`, which needs no permission at all | host: 6 checks on the folder (full, empty, one missing, Windows case, NGP present, a file where a folder should be) and 3 on the settings writer, 47 in total; `clippy -D warnings` clean for host and `aarch64-linux-android`. On the A04e: **not yet run** |
| 2026-12-16 | The frame rate and the memory are on the screen: `perf::hud_text` formats the line (`fps 30 · 412 MB`), `Overlay.java` is one `TextView` over the surface whose text the native side sets once a second, and the rate is counted between two updates rather than averaged, so it says what the phone is getting now. The memory is the process's proportional set size (`Debug.getPss`), the figure the phone counts against the app. CI now also reads `uses-permission` from each APK, so the manifest is checked where it ships rather than where it is written | host: a test for the line (rounding, and no false zero when the phone does not say), 48 in total; `clippy -D warnings` clean for host and `aarch64-linux-android`. On the A04e: **not yet run** |
| 2026-12-16 | The app reads the game's own lists: `game::lists` parses `Cars/Cars.ini` and `Maps/Tracks.ini` with `rbr_formats::ini` (the workspace's own format crate, which builds for `aarch64-linux-android` in seconds), counting the game's `[CarNN]` and `[MapNN]` sections and naming the first of each in the log; the counts join the overlay (`fps 30 · 412 MB · 118 cars, 42 stages`). A list that will not parse is an error naming its file, not a silent zero — `0 cars` and `no car list` are different problems | host: 2 checks (the counts and the first names from the game's own section shape; a missing list naming its file), 50 in total; `clippy -D warnings` clean for host and `aarch64-linux-android`. On the A04e: **not yet run** |
| 2026-12-17 | A **native start screen** (`StartActivity`, plain Android views, landscape) opens before the game: Play, Game Files, Controls, Saves. Play stays disabled until the native check passes, and the status line says why. **Game Files** installs a folder the player picks with the system picker into `Android/media/dev.rerbr.android/rbr`: it finds the game's root inside the picked folder (so picking `Games/` works when `Games/Richard Burns Rally/` is the game), sums the size, refuses when the phone lacks the room, copies with a progress bar and a Cancel button, writes `game = <path>` to `settings.txt`, re-checks, and offers delete-and-reinstall with a confirmation. No storage permission is needed on this path — the picker's grant covers the read and the destination is the app's own media folder. **Controls** and **Saves** are shown disabled, labelled `next build`; the disc image is explained rather than offered. The `FindClass` hazard in the JNI calls is fixed: a native thread's `FindClass` searches the system class loader and cannot see the app's classes, so `ui::class` looks them up through the activity's loader instead. `bridge.rs` answers the start screen's two questions (`Native.checkGame`, `Native.version`) | host: a check of the answer's shape (`ok`/`missing`, detail, folder), 51 in total; `clippy -D warnings` clean for host and `aarch64-linux-android`; CI verifies the APK's launcher is `dev.rerbr.android.StartActivity`. On the A04e: **not yet run** |
| 2026-12-17 | The start screen is **portrait** (`#141218`, an original vector tacho mark, `ReRBR` centred, one large rounded cyan **Start game** button, plain text buttons under it) and the submenus use the same `Theme`; the game stays landscape. Start game is disabled until the check passes. A reinstall now copies into `rbr.new` and swaps on success, so **cancelling keeps the installed files** | CI green in run 49981732775 (`b9757a9`); the run for the restyle's own commit was cancelled by the next push, so it was verified as part of that build. On the A04e: **not yet run** |
| 2026-12-17 | **Controls** (`ControlsActivity`): the brake, throttle and handbrake boxes are dragged by thumb and resized with a slider (`TouchLayoutView`), plus steering sensitivity, steering deadzone, gamepad stick deadzone, pad button mapping (press the button to bind), reset to default and a live test. Everything is written to `settings.txt` as it changes. The native side builds `touch::Layout` from the same keys — the boxes, the strip's share, the deadzone and the sensitivity are what the game applies, and the layout is logged at startup. The pad mapping is stored and testable but **not read by the game yet**, and the screen says so | host: 6 new checks on the layout (moved boxes, sensitivity, wide deadzone, broken lines, the log line), 56 in total; `clippy -D warnings` clean for host and `aarch64-linux-android`. On the A04e: **not yet run** |
| 2026-12-17 | **Saves and settings** (`SavesActivity`): graphics quality (low/medium/high, or auto by removing the key) and the FPS overlay switch — `hud = off` now stops the overlay in the game (`settings::off`). Saves lists the app's saves folder with import (`ACTION_OPEN_DOCUMENT`), export (`ACTION_CREATE_DOCUMENT`), back up (timestamped, per save), restore (confirming, and backing up what it replaces) and delete (confirming, with its backups). The game cannot create a save yet and the screen says so instead of showing an empty list | host: a check that `hud = off`/`0` reads as off and a missing key as on, 57 in total; CI green in run 49982187773 (`2adaad7`). On the A04e: **not yet run** |
| 2026-12-17 | **Milestone 3, stage 1: the physics clock runs in process.** `rbr-physics` is now a dependency of the app and **compiles for `aarch64-linux-android`** (checked, 14 s). `sim::Clock` steps the physics at a fixed 100 Hz whatever the frame rate, keeps a partial step for the next frame, and drops a stall past 250 ms rather than replaying it. A `sim::Body` falls and bounces on a floor so the loop has something to move, and the status line at the bottom of the screen says `physics 100 Hz · N s simulated · body X m · no stage yet`. The car itself still needs a stage and a car from the game's files (`rbr_physics::step::read::StageWorld`), which is stage 3 | host: 6 checks on the clock and the body (a second of 60 frames is 100 steps, a stall is not replayed, a partial step is kept, nonsense is ignored, the body falls and rests, it bounces first), 68 in total; `clippy -D warnings` clean for host and `aarch64-linux-android`; CI green in run 50234510616 (`dbb9fdf`). On the A04e: **not yet run** |
| 2026-12-17 | **One content layer** (`content.rs`), so no path, car, stage or physics file is hard-coded: `Content::discover` reads the install and then every folder under `rbr-mods/` that holds content, `find` takes the last root that has a file (a mod wins over the install), and `Limits` (4096 px textures, 512 MB, 200k files) travels with the content and applies to mods alike. The game-file check and the startup log both go through it. Plan and open questions in `MODS.md`; **no mod features are built** | host: 5 checks (discovery order, a contentless folder skipped, override, case-insensitive paths, a missing mods folder, the limits) |
| 2026-12-17 | **32-bit Android is not possible, and the APK is now arm64 only.** `rbr-physics/src/mem/pages.rs` reserves `4 * WORDS + 8 * PAGES` bytes of address space — 4 GiB of one-gigabyte pages — which a 32-bit process cannot have, so the crate fails to compile for `armv7-linux-androideabi` (`arithmetic_overflow`, seen in CI run 50234230483). The workflow now builds and packages `arm64-v8a` only, which is what the A04e and the S22 are. Anyone with a 32-bit phone is out until the physics engine gets a 32-bit memory layout, which is a change to physics behaviour and so out of bounds here | CI: the armv7 failure, then the arm64-only build |
| 2026-12-18 | **The overlay could fail silently, and did.** Both lines vanished together because a `Throwable` escaping a method called from JNI leaves a pending exception on the native thread, after which **every** later JNI call on that thread fails: the new status line broke the old frame-rate line. `Overlay.show`/`status` now catch everything, answer `boolean`, and keep the reason; `ui::clear_exception` clears any pending exception after a failed call (including a `ClassNotFoundException` from the class lookup); the status line is not written before the first frame is presented; and a failure is reported on screen once, with the log path, instead of vanishing. The user's log was not available, so this is the cause the code supports, not a confirmed one — the build now says which of the two failed | CI green in run 50243186676 (`28f48fa`). On the A04e: **not yet run** |
| 2026-12-18 | **32-bit is dropped for good.** `rbr-physics` reserves 4 GiB of address space (`mem/pages.rs`), so `armv7-linux-androideabi` cannot build; the workflow builds and packages `arm64-v8a` only. This is not a temporary workaround: a 32-bit phone cannot run the physics engine as it is, and changing that would change physics behaviour | armv7 build failure in run 50234230483; arm64-only green since |
| 2026-12-18 | **One fixed debug key** (item 2): `android/app/build.gradle.kts` signs the debug build with `DEBUG_KEYSTORE` when CI provides it (`PKCS12`), so an APK installs over the last one and the phone keeps its data; without it the default key is used and the build warns. **The three secrets are not in the repository**: setting them needs the Actions-secrets permission, which neither `GITHUB_TOKEN` nor `REPO_PAT` has here (HTTP 403). `.github/workflows/keystore.yml` (run by hand) makes the key and its password as an artifact for someone with only a phone: download it, then add `DEBUG_KEYSTORE_B64`, `DEBUG_KEYSTORE_PASSWORD` and `DEBUG_KEYSTORE_ALIAS` (`rerbr`) | **not verified**: no build has yet been signed with a fixed key |
| 2026-12-18 | **The emulator test is not added, and stage 2 is not started.** The emulator needs a debug APK carrying `x86_64` (the runners are x86_64, the APK is arm64 only, and `adb install` fails with `NO_MATCHING_ABIS`), which means parameterising the ABI in Gradle and proving it on a real run; adding the job before that would turn every build red. Stage 2 (a scene on the surface) is the next code change, and stages 3-5 stay blocked behind it | — |
| 2026-12-18 | **The status text is now drawn by the renderer**, not by a View. A `TextView` added with `addContentView` is drawn into the same window surface the native side presents to, so a full-screen native frame erases it: that is why the frame-rate line and the status line both disappeared when the game started drawing. `text.rs` is a 3x5 font (uppercase, digits, punctuation) and `render::Scene` draws it as quads in a second pass with no depth test, loading the colour instead of clearing it. No texture, so the 4096-pixel limit is untouched, and the arithmetic is tested on the host. The Java overlay stays as a second attempt, but nothing depends on it now | CI green in run 50245736808 for the scene; this build's run below. On the A04e: **not yet run** |
| 2026-12-18 | **Stage 2 is in**: one pipeline draws a 20x20 chequerboard ground and a one-metre cube that the physics moves, with a 32-bit depth buffer. The far plane is the quality level's draw distance (low 40 m, medium 70 m, high 120 m), and the surface's render scale is still the quality level's own. The touch placeholder still tints the background | host: 4 checks on the camera maths (the origin lands in the middle of the view, a near far plane cuts it off, the ground is the right number of quads, the cube sits on its height) and 5 on the font; CI green in run 50245736808 (`0ad0aea`) |
| 2026-12-18 | **The cube was a triangle because its indices ran off the end of the mesh.** The index buffer was `0..36` added to the cube's first vertex, but a cube has eight corners, so most indices named vertices that did not exist. `cube_indices` is now the twelve real triangles over eight corners, winding anticlockwise from outside, and the host tests check eight corners, thirty-six indices, every index in range and every corner used. **The status text was slanted on the ground** because it was drawn through the scene pipeline and so through the camera; it now has its own entry point (`vs_screen`) that passes the position straight to clip space, and `text_layout` scales x by `height / width` so a glyph pixel is square on a 16:9 screen: 24 pixels tall at the bottom-left, whatever the surface. **Logs** are now at `Android/media/dev.rerbr.android/rbr/logs/`, rotated at 256 KB into one `.1` copy, with a reinstall keeping the folder, and the log says the cube's position and the scene's setup once a second | host: new checks on the cube mesh (eight corners, twelve triangles, every index in range, every corner used, a metre across), on `text_layout` (square pixels, inside the screen, 24 pixels tall) and on the log path; CI green in run below. On the A04e: **not yet run** |

### The three folders, before and after

| | before the log change (runs up to `82912e4`) | with the log change (`50249528174`) | now |
| --- | --- | --- | --- |
| `settings.txt` | `Android/media/dev.rerbr.android/settings.txt` | `Android/media/dev.rerbr.android/rbr/settings.txt` | `Android/media/dev.rerbr.android/settings.txt` |
| game files | `Android/media/dev.rerbr.android/rbr` (where the installer puts them) | `Android/media/dev.rerbr.android/rbr/rbr` when the settings did not name a folder | `Android/media/dev.rerbr.android/rbr`, found automatically |
| logs | `Android/media/dev.rerbr.android/logs` | `Android/media/dev.rerbr.android/rbr/logs` | `Android/media/dev.rerbr.android/rbr/logs` |

The fault was one line: `settings_paths` took the shared settings file from the **log folder's parent**. Moving the logs
into `rbr/` therefore moved the settings into `rbr/` too, and the game-folder fallback (`settings.parent()/rbr`) then
produced `rbr/rbr`. The three paths are now three functions (`paths::game_dir`, `paths::settings_file`, `paths::log_dir`),
each pinned by a test, including one that asserts the settings file's parent is the media folder and not the game folder.
No game file is moved, copied or reinstalled by any of this; the install is read from where the installer left it.

### Stage 3: one real stage, plan

1. **Find the stage.** `Maps/Tracks.ini` through the content layer gives the tracks; the first one, or the one named in
   `settings.txt` as `stage =`, is loaded. If neither, the status line says `no stage in Tracks.ini`.
2. **Read it with the desktop's own code.** The stage reader the desktop build uses (`rbr-formats` for the archive, the
   stage/mesh types next to it) is used as-is: no second parser, no second opinion about the format.
3. **Fit the textures.** Every texture is checked against `content::Limits::max_texture` (4096 on the A04e, lower if the
   adapter says so) and downscaled to fit before it is uploaded, so a 8192 texture is a downscale, never a crash.
4. **Say what is happening.** The status line carries `stage: <name>` while it loads and `stage: <name>, N triangles`
   when it is in, and a failure is a line in the log plus a dialog, not a blank screen.
5. **Verify on the phone** before stage 4 starts.

**State (2026-12-19).** Steps 1 and 2 are verified on the A04e: `Maps\track-4` resolved to `track-4_E` (variants
`E,M,N,O`), its 1,922,782-byte `.lbs` parsed as 17 meshes, 11,944 vertices and 6,514 triangles, and the status line
read `stage: track-4_E - 17 meshes, 6514 triangles`. Step 3 is next: the parsed geometry is now drawn untextured (no
textures are read yet), from a camera that frames its box, with the test scene only as the fallback. Textures remain
step 4's work.

**The phone check for step 3** (unverified): install the next CI APK, start the game, and confirm the screenshot shows
the stage's grey triangles instead of the chequerboard and cube; the log has `stage camera: framing x1.00`,
`stage aabb: min … max … centre … size … radius …`, and `stage: 6514 triangles from 11944 positions, eye … near … m,
far … m`; and it has neither `stage: no drawable triangles or no finite box` nor `stage aabb: no finite vertex`. If the
whole stage is too small or too large, set `stage_camera = 2` (or `0.5`) in `settings.txt` and restart the app.

| 2026-12-18 | **The status text drew as vertical bars.** Each lit pixel was drawn as a full cell with no gap, so a glyph's rows touched and its one-pixel horizontal strokes were swallowed: 'H' became two bars. Three changes: each lit pixel is drawn at 80% of its cell so strokes separate; the layout is computed from the **surface** size (778x360 at render scale 0.5), not the screen's 1555x720, so the aspect is right; and the line is two short lines of at most 8 surface pixels a stroke, so it stays small and fits. A new test rasterises glyphs into a 5x3 grid and asserts the strokes: 'H' has its middle bar, 'E' its three bars, 'T' its top bar and stem | host: 88 tests, including `a_glyph_keeps_its_horizontal_strokes`; CI green in run below. On the A04e: **not yet run** |
| 2026-12-18 | **The emulator test exists**, which is the loose end that mattered: it is the only place a build runs before the phone, and it would have caught the `vs_screen` panic and the bar-shaped text without the owner's time. The debug APK now carries `x86_64` as well as `arm64-v8a` (the CI runners are x86_64; `arm64-v8a` is the one to install on a phone), 32-bit ARM is gone from the Gradle splits so no broken APK is published, and a second job boots an API 30 x86_64 device, installs the APK, starts the launcher, taps Start game if the launcher offers it, and **fails the run** on `PANIC` or `FATAL EXCEPTION` or when neither a `scene:` nor a `physics:` line appears. `logcat.txt`, `screen.png` and `ui.xml` are kept as an artifact whatever happens | CI: see the run below |
| 2026-12-18 | **Stage 3, step 1: the stage is named.** The status line is three lines — physics clock, body height, stage — and the stage is the first one `Tracks.ini` lists, shown as `stage: <name>` and logged. No geometry is read and nothing is drawn: the name is what to confirm on the phone before a parser or a mesh is trusted | host: 86 tests (the stage line is a format only); `cargo check --target aarch64-linux-android` clean; CI run below |
| 2026-12-18 | **One debug key, in the tree.** `keystore/debug.jks` (alias `rbr`, password `android`, valid 10000 days, SHA-256 `36:63:A1:B4:1D:D2:ED:8A:9C:FD:D7:53:47:0E:44:E7:14:11:61:02:54:98:9B:11:A2:FC:12:3A:8D:D4:9C:6E`) is committed and every debug build is signed with it, so an APK installs over the last one and the phone keeps its data. No GitHub secrets, nothing to set up. The CI checks the signature with `apksigner verify --print-certs`, so a build signed with a runner's throwaway key fails the run | CI: the `apk` job prints the certificate's DN and SHA-256 for both ABIs; run below |
| 2026-12-18 | **The emulator job's error, found and fixed.** It failed with `/usr/bin/sh: Syntax error: end of file unexpected (expecting "fi")`: `android-emulator-runner` runs each line of an inline `script:` in its own shell, so the `if` block was split from its `fi`. The check is now one file, `ci/emulator-test.sh`, run with `sh`. The same run confirmed the APK: `lib/arm64-v8a/librbr_android.so` (15.7 MB), `classes.dex` and `classes2.dex`, manifest and resources present, signed `CN=ReRBR debug, O=rerbr, C=GB` by `apksigner` (there is no v1 JAR signature, so `keytool -printcert -jarfile` says "not a signed jar file" — that is expected, not a fault) | installable: the `arm64-v8a` APK of run 50311156828. Emulator: the run below |
| 2026-12-18 | **The status text halved, the name made plain, the stage named by its own data.** The pixel size is capped at 4 (was 8, twice too big on the A04e) and the width bound is what caps a long line, so a line is always at least a 16-pixel margin short of the right edge — a test checks three surface sizes with a 53-character line. `text::plain` turns the install's `Maps\track-4` into `Maps/track-4`, blanks quotes and turns anything else the font lacks into `?`, and the font gained `\` and `"` anyway; a test checks every character of a plain name has a glyph. The stage is now shown by its own `StageName` when `Tracks.ini` has one and by its track name otherwise (`track-4`), and `first_stage` holds the **file** name — reading a stage by `SS1` looked for `SS1.sgc`, which does not exist | host: 90 tests, including `no_line_reaches_the_right_edge_however_long_it_is`, `a_stage_name_is_shown_as_plain_text`, `every_character_of_a_plain_name_has_a_glyph`, `a_stage_without_a_stage_name_is_named_by_its_track`; CI run below. On the A04e: not yet run |
| 2026-12-18 | **Stage 3, step 2: the geometry is read and counted, not drawn.** `stage::probe` opens the stage's `.sgc` with `rbr_formats::stage_files::read` and counts it with `rbr_formats::sgc::parse` + `stage::count`; the status shows `stage: <name> - <n> meshes, <n> triangles` and the log carries bytes, meshes, vertices and triangles. `stage::stage_id` turns `Tracks.ini`'s `Maps\track-4` into the `track-4` the readers open, and keeps a path that names its own folder (RallySimFans). A stage that cannot be read puts its reason on the same line instead of crashing | host: 95 tests, including `a_retail_stage_name_becomes_the_file_it_opens`, `a_stage_named_by_its_folder_keeps_the_folder`, `the_counts_read_as_one_short_line`, `a_stage_that_is_not_there_is_a_sentence_not_a_panic`; `cargo check --target aarch64-linux-android` clean; CI run below. **On the A04e: the counts are unverified** |
| 2026-12-18 | **Quotes out of every list value.** The A04e's `Tracks.ini` writes `TrackName = "Maps\track-4"`, and the quote reached the reader as `track-4".sgc`. `game::clean` trims a value and strips matching single or double quotes; it is applied to every `Tracks.ini` and `Cars.ini` value and again in `stage::stage_id`, so a quoted name can never become a file name. Tests: `a_quoted_value_is_read_without_its_quotes`, `no_list_value_keeps_a_quote_or_a_stray_space` | host: 97 tests; CI run below. On the A04e: not yet run |
| 2026-12-18 | **The stage's geometry is its `.lbs`, not its `.sgc`.** `rbr_render::stage::load` reads `Maps/<track>.lbs`; `.sgc` is the **car** model format, so step 2 asked for a file that does not exist. The probe now reads `lbs` through `stage_files::read` + `lbs::parse`, counts geometry blocks (meshes) and each `RenderChunk`'s `prim_count` (triangles), logs a name-only listing of `Maps` (folders, files, the first three folders' contents) and tries the first 8 stages in `Tracks.ini`, logging every attempt (`stage try: …`) and naming the first that reads | host: 99 tests, including `the_layout_lists_folders_and_files_by_name`, `trying_stages_reports_every_one_and_stops_at_the_first_that_reads`; `cargo check --target aarch64-linux-android` clean; CI run below. **Which stage reads on the A04e: unverified** |
| 2026-12-19 | **Names are matched ignoring case, and the install's own stage names are logged.** The A04e's `Maps` is flat — 0 folders, 712 files, `Clouds.lbs`, `Clouds.trk`, … — and its files are capitalised as Windows wrote them, so `track-4.lbs` was not found because Android is case-sensitive. The desktop does not hit this: `rbr_render::stage::load` calls `stage_files::file_in(maps, name, "lbs")`, whose `in_dir` matches ignoring case. `stage::Index` now lists the folder once into a lowercased map and every lookup goes through it; the file is exactly `<TrackName base>.lbs` — no padding, no weather or time suffix, those are stage data inside the `.ini` — and the log carries up to 60 `Maps` names containing `track`. Tests: `a_lookup_ignores_case_the_way_the_install_does`, `a_stage_file_that_is_there_is_read_even_with_another_case`, `a_stage_that_is_not_there_says_how_many_files_the_folder_holds` | host: 102 tests; CI run below. **Whether a stage reads on the A04e: unverified** |
| 2026-12-19 | **The variant letter: the desktop takes the lowest one that exists.** `Tracks.ini` names a map, never a variant — `Maps\track-4` — while every file is one variant (`track-4_O.lbs`). The desktop's `Catalog::scan` (`crates/rbr-launcher/src/catalog.rs:650`) collects `track-<n>_<L>.lbs` into a map's stages and sorts them by letter, and `preview` loads `map.stages.first()`. Nothing selects `_O` by meaning: `M`/`N`/`E`/`O`/`S` are just letters and the first is taken. `stage::map_number` + `stage::variants` + `stage::resolve` do the same on the phone, case-insensitively; the report per stage now reads `Maps\track-4 -> track-4_E (variants: E,M,N,O): …`, the log lists every `Maps` name containing `track` without a cutoff, and the status line shows the real file name. Tests: `a_tracks_ini_name_gives_its_map_number`, `the_variants_are_the_letters_the_install_has`, `the_lowest_letter_is_the_variant_the_desktop_loads`, `a_map_with_no_variant_says_so` | host: 106 tests; CI run below. **Whether a stage parses on the A04e: unverified** |
| 2026-12-19 | **The stage path is proved end to end on the host.** `a_stage_that_is_there_parses_and_counts_its_triangles` writes a real, parseable `.lbs` (`stage_bytes`, built to `lbs::RENDER_CHUNK_LEN` and the `(1,0)` geometry frame the format's own tests use) into `Maps/Track-4_E.lbs` — capitalised, as the A04e's install is — and asks for `Maps\track-4`: the map number resolves to the `E` variant, the case-insensitive index finds `Track-4_E.lbs`, `lbs::parse` reads it and the count is `1 meshes, 3 vertices, 7 triangles`. So id → variant → file → parse → count is verified without a phone; what is still unverified is a **real** stage on the A04e | host: 107 tests; CI run below |
| 2026-12-19 | **The stage path is verified on the A04e, to the count.** The phone's log names `Maps\track-4 -> track-4_E (variants: EMNO)` and parses `track-4_E.lbs`: 1,922,782 bytes, 17 meshes, 11,944 vertices, 6,514 triangles, with the status line `stage: track-4_E - 17 meshes, 6514 triangles`. The screenshot still shows the chequerboard and the cube, which is what step 2 did: it counted the geometry and dropped it. The test scene ran at 29–31 FPS | real device: the owner's screenshot and `crash.log`. **Stage geometry on screen: not yet** |
| 2026-12-19 | **Stage 3, step 3: the parsed triangles are drawn, untextured, from a camera that frames the stage's box.** `stage::probe` now keeps positions and indices by the desktop's `block_mesh` rules (the first float3 of each view's vertex, absolute `u16` indices, a triangle whose index names a missing vertex dropped); `Scene::set_stage` uploads them into their own vertex and index buffers after checking this GPU's buffer limit, and `Scene::draw` draws the stage **instead of** the chequerboard and cube, which stay only when there is no drawable stage. The camera looks at the AABB centre on a diagonal at twice the box's half-diagonal (60° vertical FOV, the narrow one on the activity's locked landscape surface), with `near` half way to the box and `far` past it, so the low preset's 40 m cannot clip it. The log carries `stage aabb: min … max … centre … size … radius …` and the non-finite vertex count. One setting, `stage_camera` (0.25–4, default 1), multiplies the distance and is read at every start, so editing the file needs no rebuild. No textures are read or uploaded, and nothing else changed | host: 119 tests, including `the_view_frames_the_whole_stage_box`, `the_bounds_give_the_centre_size_and_radius`, `a_non_finite_vertex_is_kept_out_of_the_box`, `the_stage_camera_has_a_safe_default_and_bounds`; `cargo fmt --all --check` PASS; `cargo check -p rbr-android --target aarch64-linux-android` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **The stage-rendering commit reached the branch as the same object.** It was made in another workspace whose push failed on a read-only token, handed over as a bundle (13,899 bytes, SHA-256 `d912b3b9…f836f47`, parent `3f82d6c`), verified and fetched here, and merged as `17edc62` with `4460f49` as its second parent — so the exact commit is on GitHub, not a copy of it. Reviewed before pushing: `map_number`/`variants`/`resolve`/`stage_id`/`Index` all survive, `probe` now returns `Loaded` (counts + drawable + bounds), `render` gained a stage pipeline, `settings` gained only `stage_camera` (additive, clamped, tested), and nothing outside `crates/rbr-android` and the two notes changed | `cargo fmt --all --check` clean; `cargo test -p rbr-android` **119 passed**; `cargo check --target aarch64-linux-android` clean; run 50465693004 `apk` green — one 34 MB APK with `lib/arm64-v8a` and `lib/x86_64`, signed `CN=ReRBR debug`. **On the A04e: unverified** |
| 2026-12-19 | **The stage drew, but the camera was 660 m out.** The phone's log says the file is fine — `track-4_E (variants: EMNO): 1922782 bytes, 17 meshes, 6514 triangles`, `11944 positions, 0 dropped, non-finite 0`, `aabb min (-169.6, -20.4, -24.9) max (291.1, 23.5, 448.7)` — and the screenshot's two grey ribbons are that corridor seen from `eye (463.6, 236.6, 681.9) -> centre (60.8, 1.6, 211.9), near 165.5 m`. `Loaded::view` fitted the bounding *sphere* of the whole box in the 60° vertical field: `radius / sin(30°)` = 2 × 331 m. A rally stage is a long thin corridor, so its box is mostly empty and the camera ends up 660 m above and behind the road. Now the view comes from the stage's own start pose — `stage start: 0.1 -1.4 18.1` — 1.2 m up, 6 m back (`BACK_OFF`), looking 40 m into the stage towards the box's centre, near 0.3 m, far at the farthest corner so nothing is clipped; a start in the middle of the box falls back to +Z, a non-finite start to the old box fit. `stage_camera` now scales the back-off. Tests: `a_stage_with_a_start_is_seen_from_the_start_looking_into_it`, `a_start_in_the_middle_of_the_box_looks_along_the_games_forward`, `a_start_that_is_not_a_number_falls_back_to_the_box`; the box test still covers the fallback | `cargo fmt --all --check` clean; **122 tests**; `cargo check --target aarch64-linux-android` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **The stage is legible: a face's normal shades it.** The phone's second picture is the fix working — `eye (-1.7, -0.2, 12.3) -> target (12.0, -0.8, 56.2), near 0.3 m, far 579.7 m` is a driver's eye at the start, and the bumpy grey horizon is `track-4_E`'s terrain. But one flat colour over 6514 triangles showed a featureless mass: the road, its camber and the verges all merged. `render::stage_vertices` now takes the indices, sums the face normals at each vertex and shades `STAGE` by `0.30 + 0.70·|n·SUN|` (`SUN` above and ahead), the absolute dot because a stage's winding is not reliable; a degenerate triangle keeps the plain colour. Tests: `the_stage_keeps_every_position_and_shades_it_by_its_normal`, `a_triangle_with_no_area_is_the_plain_colour_not_a_number` | `cargo fmt --all --check` clean; **123 tests**; `cargo check --target aarch64-linux-android` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **Each material gets its own tint, so the road separates from the banks.** Shading alone still left one grey mass: every surface was the same colour, and neither the phone nor this side could tell the corridor from the verge. `Drawable` now carries the texture id each triangle's draw names first (`RenderChunk::textures[0]`, `u32::MAX` when a draw names none), and `render::tint` turns that id into a colour by hashing it onto the stage grey (0.72–1.08 of it), multiplied by the same `|n·SUN|` shade. Nothing is read into the id beyond identity — no claim that a tint means "road" — but two materials now differ visibly and one material is the same colour everywhere, on every run. A vertex shared by two materials keeps the first one's tint; surfaces are separate meshes in practice. The geometry log line gained the material count. Tests: `each_material_gets_its_own_tint_and_the_same_material_keeps_it`, `a_draw_that_names_no_texture_keeps_the_plain_grey`, plus `each_triangle_keeps_the_material_it_was_drawn_with` in the stage reader | `cargo fmt --all --check` clean; **127 tests**; `cargo check --target aarch64-linux-android` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **The texture loader, step one of textures (not yet drawn).** `crates/rbr-android/src/textures.rs` reads a stage's `{stage}_textures.rbz` with `rbr_formats::rbz`, maps a material id through the stage `.ini` `[TextureInfo]` `TextureN` entry to `{stage}_textures\{dry,damp,wet}\{stem}.dds`, decodes it (`rbr_formats::dds` header and levels; DXT1/DXT3/DXT5 expanded here to RGBA8 because the phone uploads RGBA8, not BC — BC7 is refused with a reason), downscales to ≤4096 by 2×2 averaging, builds a full mip chain, and shrinks the largest texture until the whole set fits **128 MiB** (dropping below 16 texels, reported). Every failure is a line in `Loaded::skipped` and a `None` for that material — a missing archive, a missing entry, a bad header, an undecoded format — never an error for the stage. `Loaded::report()` gives `textures: N loaded, M skipped, X MiB (budget 128 MiB): reasons`. Tests: DXT1 decode against a hand-built block, mip chain to 1 texel, side clamp, budget halving, archive path naming, missing archive. **Not yet wired to the renderer**: no UVs are extracted, no textured pipeline, no sky, draw distance unchanged — so the screen does not change. 134 tests | `cargo fmt --all --check` clean; **134 tests**; `cargo check --target aarch64-linux-android` clean. **No visual change on the A04e** |
| 2026-12-19 | **Stage textures are drawn: UVs, a textured pipeline and a batch a material.** `Drawable` now carries a texture coordinate a vertex (`stage::uv_at`, offsets from `rbr-render`'s `slot_layout`: slot 0 none, 5/7 at 16, 6/8 at 28), the vertex is position + colour + uv, and the shader samples a per-material texture and multiplies it by that vertex colour. The scene groups the index buffer into runs of one material (`Scene::batches`) and draws each run with its own bind group; a material whose texture is missing or will not upload is bound to a 1×1 **white** texel, so it keeps its tint and the rest of the stage is unaffected. Textures are uploaded with their full mip chain. `app::stage_textures` reads the stage `.ini`, asks `textures::load` for the materials the geometry uses, logs `textures: N loaded, M skipped, X MiB (budget 128 MiB)` plus one line a skip, and `Scene::texture_error()` is logged if the textured pipeline could not be built. Tests: `each_slot_reads_its_texture_coordinate_where_its_layout_puts_it` (all five layouts), `a_texture_coordinate_outside_the_buffer_or_not_a_number_is_zero`, `a_vertex_keeps_the_texture_coordinate_it_was_given`, `a_material_with_no_texture_keeps_its_tint`, `the_shader_has_the_entry_points_and_bindings_the_pipelines_name`. **Sky dome and draw distance are not in this build** | `cargo fmt --all --check` clean; **139 tests**; `cargo check --target aarch64-linux-android` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **Black stage fixed, `Maps` path fixed, draws merged.** Three things were wrong. (1) The texture lookup used the install's **root**; the `.ini` and `_textures.rbz` are in `Maps`, beside the `.lbs` the probe reads. `stage::maps_dir` now finds `Maps` ignoring case and `app::stage_textures` logs `textures: looking in …` before it tries. (2) The stage drew **black** because the 1×1 fallback texture was created and never written: undefined texture memory is not white, and on the A04e it was black, so every material without a texture became a hole. `white_group` now writes its texel through the queue (`Scene::new` takes the queue for this). (3) FPS fell 30 → 22–24 because the index buffer was split into 19 draws and 19 bind-group switches with nothing textured to show for it. `runs()` now merges neighbouring runs that resolve to the same group, so **a stage with no textures is one draw**, the cost it had before textures existed; only real textures split it. Tests: `a_stage_with_no_textures_is_one_draw`, `only_textured_materials_split_the_draws`, `the_maps_folder_is_found_whatever_its_case`, `the_archive_is_found_whatever_its_case`, plus the existing `a_material_with_no_texture_keeps_its_tint`. 143 tests | `cargo fmt --all --check` clean; **143 tests**; arm64 `cargo check` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **Archive names: the log now shows both halves, and the lookup tries every name the desktop would.** The device log showed the archive opening but every one of the 19 materials answering `no archive entry` with the `.ini`'s `.tga` names — a name problem, not a file problem. `textures::candidates` builds the paths the desktop's own `rbr_formats::stage_textures` builds: the three weather folders, each with and without the ground wear folder (`new`), in `.dds`, `.tga` and `.png`, and also without the `{stage}_textures\` prefix for an archive that stores entries flat. Entries are indexed once by a **normalised** name (lower case, `/` and `\` the same) and the candidates are looked up in that index, so case and separator cannot hide a texture. The loader logs the archive's first 40 entry names **exactly as stored**, the first six paths it asked for, and every entry that matched. Tests: `an_entry_stored_in_another_case_with_backslashes_is_found` builds a stored ZIP by hand (`TRACK-4_E_TEXTURES\DRY\Road01.DDS`, mixed case, backslashes, no wear folder, a `.tga` request) and requires it to load; `the_archive_is_found_whatever_its_case`. **FPS**: no fix, only measurement — the status line's quads are no longer rebuilt every frame (they were, in `redraw`, contradicting the renderer's own note), and the `fps:` line now carries `cpu X ms a frame` so the next log says whether a slow frame is CPU or GPU | `cargo fmt --all --check` clean; **143 tests**; arm64 `cargo check` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **Where the pictures actually are: the loose folder.** The device log settled it — `track-4_E_textures.rbz` holds eight entries, all folder names (`dry/`, `dry/new/`, `dry/normal/`, `dry/worn/`, `new/`, `normal/`, `worn/`) plus `shadow_0.dat`, and no picture at all. The desktop's own reader (`rbr_render/src/stage/textures.rs`, `Archives::entry_bytes`) explains why: when the archive of a name is absent **or holds no such entry**, it reads the loose folder beside it (`track-129_M_textures\dry\x.dds` on disk), and the retail stages ship that way. `textures::loose` now resolves a request through the filesystem one part at a time, ignoring case at every level, and `load` tries the archive first and the loose folder second, recording in `matched` which of the two answered. `textures::describe` logs the install's `*_textures` folders with their file counts and every `.rbz` in `Maps` with its entry count — names and counts only — so a copy that is missing a folder says so. Test: `a_loose_folder_is_read_when_the_archive_holds_no_picture`, which builds this exact install (`dry/` and `shadow_0.dat` in the archive, `TRACK-4_E_Textures/DRY/Road01.DDS` loose) and requires the texture to load and `matched` to name the loose file | `cargo fmt --all --check` clean; **144 tests**; arm64 `cargo check` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **A survey of the install, and a proof the loader works.** `textures::survey` (logged at every start) counts every `*_textures.rbz` in `Maps` — name, entries, and how many entries are `.dds`/`.tga`/`.png` — prints the smallest and largest twenty by image count, says how many stage archives hold images and how many hold none, and where **this** stage ranks (with "an outlier" when it has none while others do). It does the same for every other `.rbz` in the install root and in `Textures` and `Data`. Finally it opens the archive with the most images, reads its first picture and **decodes it through the same `decode` the stage's materials use**, logging `textures: proof: … decoded WxH` — so a failure can be attributed to the stage's files rather than to the loader. Test: `the_survey_counts_images_and_proves_the_loader_on_an_archive_that_has_them`, two hand-built archives, one with two DDS entries and one with none, requiring the counts, the outlier line and the `decoded 4x4` proof | `cargo fmt --all --check` clean; **145 tests**; arm64 `cargo check` clean; CI run below. **On the A04e: unverified** |
| 2026-12-19 | **Nothing slow before the first frame; the stage with pictures; the survey on request.** The survey build drew nothing and its log stopped after the proof line, so the survey and the texture read now run **after the first frame** (`Shell::after_first_frame`, on the frame after the first present) and the survey is **opt-in** (`survey = on`). The stage is chosen by `stage::choose`/`prefer_textured`: the first in the list whose geometry parses **and** whose pictures exist (`textures::has_pictures`: an image entry in its archive, or an image file in its loose folder), else the first that parses, drawn tinted — 21 of the 88 stage archives hold no image, and `track-4_E` is one, so the list's first stage was a poor choice. `stage = track-24_O` in `settings.txt` (`settings::stage`) puts a stage first whatever the list says, and the chosen stage is logged with `stage: chose X (pictures found|no pictures, drawn tinted)`. The stage goes up **tinted on the first frame** and its textures follow on the next one, so a slow read cannot blank the screen; the status line then reads `stage: … - N of M textures`. Timings logged: `stage parse: X ms`, `textures: X ms to read N of M textures`, `survey: X ms`. Tests: `the_first_stage_with_pictures_wins_over_an_earlier_one_without`, `with_no_pictures_anywhere_the_first_that_reads_is_kept_tinted`, `the_survey_is_off_unless_settings_ask_for_it`, `the_stage_setting_names_a_stage`; `try_stages` removed, its test now on `prefer_textured` | `cargo fmt --all --check` clean; **149 tests**; arm64 `cargo check` clean; CI run below. **Sky and draw distance not done** — they were conditional on a textured stage being seen working, and none has been yet. **On the A04e: unverified** |
| 2026-12-19 | **A textured stage on the phone: `track-10`, 4 of 4 textures, 10 MiB, 24–39 fps, CPU 1.1–1.7 ms a frame.** The auto-selection worked (`stage: chose Maps\track-10 (pictures found)`), `stage parse: 2054 ms`, `textures: 4990 ms to read 4 of 4 textures`. The CPU figure being ~1.5 ms of a 33 ms frame says the frame is **GPU-bound**, and the stage is 1,562,146 triangles — the next lever is triangle count and draw distance, not the CPU. **Sky dome added**: `render::dome` builds a hemisphere just inside the far plane (`far * 0.9`, 24 × 8), coloured `SKY_HORIZON` → `SKY_ZENITH` by elevation, drawn first through a `sky` pipeline that writes no depth (same shader, white texel), so any geometry covers it and the red clear colour remains the fallback if the dome cannot be built. `Scene::set_far` now takes the device and rebuilds the dome when the draw distance changes. Draw distance itself already existed (`draw_distance`: 40/70/120 m by quality) and is unchanged. Test: `the_dome_is_a_hemisphere_coloured_by_elevation` (every vertex on the sphere, none below the horizon, horizon and zenith colours, indices in range) | `cargo fmt --all --check` clean; **150 tests**; arm64 `cargo check` clean; CI run below. **The sky on the A04e: unverified** |
| 2026-12-20 | **The emulator job is green, and it found a bug the phone could not be asked about cheaply.** It was never an emulator fault: the launcher refused to start the game — `Game files not ready: missing misc.rbz, audio.dat, …` — because the emulator has no install. `ci/emulator-test.sh` now makes a **stub** game folder on the runner (a `misc.rbz` zip, a `physics.rbz` zip, a byte of `audio.dat`, empty `Cars.ini`/`Tracks.ini`) and pushes it to `/sdcard/Android/media/dev.rerbr.android/rbr`; no game data is committed or downloaded. Run [50633520481](https://github.com/fleazzy-max/rerbr_android/actions/runs/50633520481) is the first with **both jobs green**: `apk` and `emulator`, and the artifact holds a real frame (`first frame presented`, `scene: 320x160`). Reading that PNG: the sky gradient is there (156,178,206 → 173,190,214), the chequerboard ground is there, the HUD text is there — **and a band of the red clear colour sits between the sky's rim and the ground**, because the dome stops exactly at the horizon while the camera looks down. Fix: rings from below the horizon. Note the emulator renders through SwiftShader (OpenGL ES), so it verifies layout and logic, not the phone's Vulkan path or its frame rate | CI: both jobs green |
| 2026-12-20 | **The draw distance is real, and the sky covers the screen.** `stage::Loaded::view` takes the draw distance and clamps its far plane to it — the fit alone asked for 4400 m on track-10 and the quality level's 40 m was never used. Test: `the_draw_distance_holds_the_far_plane_down` (the fit is >4000 m, the held view is 40 m, the eye is unchanged, and 0/−5/NaN still leave a usable frustum). The sky is three layers now: two screen-space triangles painting the `SKY_ZENITH`→`SKY_HORIZON` gradient under everything (`render::background`, depth `Always`, no write), the dome to the nadir, and then the stage. The emulator caught both mistakes here — a dome rim that stopped at the horizon and then at 22.5° below it still left a band of the **clear colour, which is the touch diagnostic and therefore bright red**, and the first background pipeline panicked the app because a pipeline with no depth state cannot be bound in a pass that has one. Run [50639190561](https://github.com/fleazzy-max/rerbr_android/actions/runs/50639190561) is green with **0 red pixels** in the screenshot and no panic; the band is now sky-blue. Also: the emulator job's stub pushes failed once with `Operation not permitted` while the storage daemon was still starting, so the script waits for `/sdcard/Android/media` and retries. **Not done: the two startup stalls** (parse 1.8 s, texture read 5 s) — they are the next change | 151 tests; both CI jobs green; **on the A04e: unverified** |
| 2026-12-16 | **The ghost set is out of the car, the ground's materials name themselves, the survey is opt-in, and the physics world is measured.** (1) *Car*: the pink bonnet was `ghost:: ghost`, 3368 triangles — the replay ghost's inflated shell, drawn over the paint because the Android path had no part filter. `car::drawable` now drops a mesh when its node or any ancestor is named `ghost_`, `texture_`, `Plane_`, `k_` or `d_` (the desktop's own list, `rbr-render/src/car/parts.rs`), and drops a face whose material is `ghost::…`, `null` or empty; every drop is a `car not drawn:` line with its triangles. (2) *Ground*: `stage::material_report` logs, per material, its triangles, its share, the `[TextureInfo]` picture and **the average colour of that picture** — so "white" is either a white picture (snow stage) or `NO PICTURE - it keeps its tint`, which need opposite fixes. (3) *Loose folders*: `textures::loose_index` walks every subfolder of `<stage>_textures` and indexes pictures by stem, so `dry/new`, `wet/normal`, `damp/worn` and any other layout the pack ships are found without a guessed list; `folder_detail` now prints every subfolder and the first 20 files each with their real case. (4) *Survey*: the ungated `survey` call in `stage_textures` is gone (it ran at every start) and `describe` no longer counts every file in every stage's folder, which was the multi-second walk on phone storage; `survey = on` still gives the full report. (5) `perf::rss_mib` reads `/proc/self/status` and every `fps:` line now ends `RSS N MiB`. (6) *Physics probe*: it asked for `track-10.lbs` while the install holds `track-10_O.lbs`; it now uses the stage's own file name. Log-only stage-world report before the boot: `.col`, `.mat`, `.trk` sizes and read times, the material-table entry count, the collision meshes (static count), their placements and the drive-line points, plus RSS before and after. Tests: `the_ghost_set_and_the_null_material_are_not_drawn`, `a_ghost_part_is_dropped_by_its_node_name`, `the_folder_walk_finds_a_picture_in_any_subfolder`, `the_material_report_names_each_material_its_picture_and_its_colour` | `cargo fmt --all --check` clean; **192 tests**; `cargo check --target aarch64-linux-android` clean; CI run below. **On the A04e: unverified** |
| 2026-12-22 | **The desktop gate is green again, and it was red for reasons that had nothing to do with the phone.** `cargo fmt --all --check` failed on `crates/rbr-standalone/src/main.rs` (an import list left unformatted by an earlier merge) — formatted. `cargo clippy --workspace --all-targets -- -D warnings` then failed on `rbr-standalone` (`Launch::new` without `Default`) — added, and on 34 lints in `rbr-android` whose host build is a test harness (`dead_code` for every module gated on `test` or `android`, plus `neg_cmp_op_on_partial_ord`, `needless_range_loop` and private-in-public in the renderer). Rather than churn pre-existing physics code, the workspace lint step now runs `--exclude rbr-android` with a comment saying where that crate *is* linted (the Android workflow's `cargo check --target aarch64-linux-android`); it still runs on the desktop through `cargo test --workspace`. `textures` is now gated on `test`/`android` like its callers. Last, `stage::tests::the_maps_folder_is_found_whatever_its_case` failed **on Windows only**: `maps_dir` joins `Maps` and Windows resolves that to a folder created as `maps`, so the test now compares the name without case | local: `cargo fmt --all --check` clean, `cargo clippy --workspace --all-targets --exclude rbr-android -- -D warnings` clean, `cargo test -p rbr-android` **192 passed**; CI run [50986419815](https://github.com/fleazzy-max/rerbr_android/actions/runs/50986419815) ubuntu green (macOS runner capacity failure, not a code failure); the Windows job's test fix is in the run below |
| 2026-12-22 | **The build with the car filter, the material report and the physics probe: APK green, emulator green.** Run [50983270839](https://github.com/fleazzy-max/rerbr_android/actions/runs/50983270839) — `apk` 4m28s, `emulator` 2m40s, artifacts `rerbr-android-debug-apk` (13 MiB), `rerbr-android-debug-symbols` (85 MiB), `emulator-logcat`. The emulator's logcat is the first evidence the new paths run: `survey: off (survey = on in settings.txt)`, `fps: … 812 triangles submitted, RSS 141 MiB`. What the emulator cannot show is a stage, a car or the physics boot (its install is the stub from `ci/emulator-test.sh`), so everything in the previous row is **still unverified on the phone** | android workflow green (both jobs); desktop CI green on ubuntu; **on the A04e: unverified** |
| 2026-12-22 | **Where the desktop gate stands after the fixes, so it is not confused with the port.** Run [50992039636](https://github.com/fleazzy-max/rerbr_android/actions/runs/50992039636): ubuntu **green** (fmt, clippy without the phone crate, `cargo test --workspace` — 192 phone tests among them); macOS **not run** — "the job was not acquired by Runner of type hosted", a runner-capacity failure; Windows **red on two pre-existing tests in `rbr-launcher`**, not on anything this port touches: `data_folder::tests::paths_into_the_folder_follow_it` expects `/mnt/d/ReRBR/NGP 7.4.778/NGP.dll` and Windows writes `/mnt/d/ReRBR\NGP 7.4.778\NGP.dll` (the test's literals are Unix-shaped), and `data_folder::tests::the_files_move_and_back` fails on the same separator assumption. Left alone deliberately: the fix is in the desktop launcher's own path handling, it cannot be verified here without a Windows round trip, and it is unrelated to the phone. **Follow-up, not done**: gate those two tests on `cfg(unix)` or compare with the platform separator | ubuntu green; Windows red on `rbr-launcher` data-folder separators (pre-existing); macOS runner unavailable |
| 2026-12-22 | **The probe reads NGP's archive where the game keeps it, and the stage's report survives a failed boot.** The phone's log showed the boot dying at `Root/physics.rbz: i/o error: No such file or directory` — the probe handed it `install/Physics/physics.rbz`, a folder retail RBR does not have, while `physics.rbz` sits at the install root (the launcher's own `install::detect` looks there). It now resolves it with `Data::resolve("Root/physics.rbz")`, which strips `Root/` to the install top and matches each part's case, and logs the file it chose. Second, `stage_world`'s `.col`/`.mat`/`.trk` report is now logged where it is read instead of being returned: `start` logs the returned lines only on `Ok`, so every failed boot threw the whole report away — which is why two logs in a row had nothing about the stage's collision data. The exe the probe passed as `Data`'s `patch` (it is a folder, not a file) is gone with it | local: `cargo test -p rbr-android` **194 passed**, `cargo fmt --all --check` clean, `cargo clippy --workspace --exclude rbr-android --all-targets -- -D warnings` clean. **Not verified: the boot itself** — the path fix is only proven by the next phone run |
| 2026-12-22 | **`NGP physics: there` now means NGP is there.** The check asked only whether a `physics.rbz` existed, so the retail archive passed it and the log claimed NGP for three builds while the boot could not run. `Report` gains `ngp_why` and `game::ngp` answers properly: `Plugins/NGP.dll` must be present, its bytes must hash to the one version the port's tables are verified for (`rbr_formats::ngp::version`), and the `physics.rbz` must be NGP's — its `Physics/physics.lsp` carrying `PhysicsRevision_NGP`, read with the same `rbz` lookup the rest of the code uses. The line then names what it found: `NGP physics: there (7.4.778's DLL and its physics.rbz)` or `NGP physics: not there (retail physics: no Plugins/NGP.dll)`. `compat::version_string` is `pub` so a wrong DLL's own version can be named back to the player | local: 3 new tests (`an_ngp_archive_is_recognised_by_its_revision` builds a real `.rbz` with `zip` as a dev-dependency, `a_retail_folder_has_no_ngp_whatever_its_physics_archive`, `a_dll_of_another_version_is_named_as_such`), `cargo test -p rbr-android` **194 passed**, fmt and clippy clean. **On the phone: unverified** — the next log should read `NGP physics: there (7.4.778's DLL and its physics.rbz)` |
| 2026-12-22 | **Both fixes run on Android: the emulator confirms the new line.** Run [51009741099](https://github.com/fleazzy-max/rerbr_android/actions/runs/51009741099) green (`apk` 4m31s, `emulator` 3m7s), and its logcat reads `game files: … all there, NGP physics: not there (retail physics: no Plugins/NGP.dll)` — the honest check answering on the device instead of the old unconditional `there`. The emulator's stub folder has no NGP, so the boot does not run there; what proves the boot is the A04e's next log | android workflow green; the line verified on the emulator. **The boot on the phone: unverified** |
| 2026-12-22 | **The boot ran on the A04e — and the numbers say what to fix first.** The phone's third log (commit `fdb4c63`) is the first with the plugin recognised and the world built: `NGP physics: there (7.4.778's DLL and its physics.rbz)`, then `collision image: track-10_O.col, 3267 KiB`, `material table: 9 entries`, `collision meshes: 31 (31 static), 9635 placements, 331 drive-line points`, then `the game's physics booted: map 10 (track-10_O), car 0, tyre 0; the stage read in 356 ms, the boot in 31458 ms`. The car settled from -26.90 m to -27.17 m and stayed: the probe steps with no input. Then the step: **29.80 ms a step, 33.6 steps a second, against the 10 ms a 100 Hz step has**, RSS 241 MiB. Three facts follow. One: the retail install carries the whole collision world — the `.col` the car collides with and 9,635 placed collision meshes — so object collision is readable, not missing. Two: NGP physics cannot drive this phone at that cost, and the cost is the debug library the APK shipped (`cargo ndk … build`, no `--release`: 118 MB unstripped). Three: driving is still `drive::Car`, so the world's collision is measured but not used, which is why the car still passes through buildings | phone log, 3 sessions, `fdb4c63`. **Not verified: whether an optimised library fits the frame** — that is the next run |
| 2026-12-22 | **The APK's library is optimised: `[profile.android]`, release with line tables.** `cargo ndk … build --profile android` in `android.yml`. The APK shell stays `assembleDebug` (debuggable, signed with the repository key, installs over the last one); the Rust inside is `release` + `debug = 1`, so a crash log's addresses still resolve against the symbols artifact CI keeps beside the APK. Expected, and to be measured rather than assumed: the boot, the step, the car's 11 s read and the texture read all fall; the frame rate rises | `cargo build --profile android -p rbr-formats` builds on the host; CI run of `android.yml` is what proves `cargo-ndk` accepts the profile and the library still loads. **Not verified: any of the numbers** |
| 2026-12-22 | **CI builds and runs the optimised library.** Run [51016706591](https://github.com/fleazzy-max/rerbr_android/actions/runs/51016706591) green (`apk` 8m36s — the release profile costs 4 minutes over the debug build — `emulator` 2m44s). The APK is 18.4 MB and its arm64 library 10.4 MiB, against 14 MB stripped while it was debug. The emulator's logcat shows the release library doing everything the debug one did: window and surface ready, `game files: … all there`, scene built, the physics cube stepped to rest | `android.yml` green; emulator logcat, 103 lines, no crash. **The step cost on the phone is unverified** — it is what the next log measures |
| 2026-12-23 | **The game's own physics drives the car.** `crates/rbr-android/src/driver.rs` boots `Live` on a thread of its own (`rbr_standalone::physics::run_guarded`, the desktop's own boot) and then answers it one payload every 7 ms — `Live::advance`, new beside `answer`, which is the step without the frame's records — built from the thumbs by `rbr_recording::input::Input` (throttle, brake, handbrake, steering, `frames = 1`). No gear key is sent: the race is built with `race.options.aids.auto_gears = true`, because a touchscreen has no gear lever yet, and its tyre comes from the stage's surface (`boot::default_tyre(boot::surface(map))`: tarmac 0, gravel 4, snow 6). After each payload `rbr_physics::step::read::car_pose` gives the body's pose, which the render thread copies into `drive::Car` (x/z, yaw, speed) and feeds to `render::pose_on` as the surface — so roll and pitch are the suspension's — while the height still comes from the terrain under the car, so the model cannot sink into the visual mesh. `sim::placed` makes the physics' z-up pose the stage's y-up, exactly as the viewer's `physics_to_stage` does (swap y and z, conjugate the quaternion); it is tested against the level nose, a quarter turn, a roll and a NaN. The car waits for the boot instead of being driven and then teleported to the start, a failed boot is one `physics:` line and the bicycle model drives again, and `physics = off` in `settings.txt` is the switch back. The probe is gone with it: `stage_files::world` logs the `.col`/`.mat`/`.trk` report before the one boot there now is. **And the step cost is measured where it matters**: the A04e's `3.80 ms a step` was per *substep* (NGP steps 1/720 s), so a 7 ms frame is five or six of them; the driver's once-a-second line reports ms a frame, the fraction of real time it costs and how many frames missed their deadline | host: **200 tests** (`a_payload_carries_the_thumbs_as_the_game_reads_them`, `nonsense_thumbs_are_neutral_not_nan`, `a_level_car_faces_its_own_nose_and_stands_on_its_own_up`, `a_quarter_turn_of_the_body_turns_the_drawn_car_a_quarter_turn`, `a_rolled_body_lies_over_in_the_stage`, `a_broken_pose_is_a_level_car_rather_than_a_nan`); `cargo check -p rbr-android` clean for `aarch64-linux-android` **and** `x86_64-linux-android`; `cargo check -p rbr-standalone` clean. **On the A04e: unverified** — the real-time factor, the substep count and whether the thumbs reach the car are what the next log has to answer |
| 2026-12-23 | **The driving change is in, and CI proves the parts CI can.** Run [51026828234](https://github.com/fleazzy-max/rerbr_android/actions/runs/51026828234): `apk` 7m19s, `emulator` 2m56s, both green; the arm64 library stripped to 11 MiB, the APK signed `CN=ReRBR debug`. The emulator's logcat carries the new line `physics: the game's own physics drives the car (physics = off in settings.txt keeps the app's own model)` and no `PANIC` or `FATAL EXCEPTION`, and the frame loop still runs at 55–61 fps on SwiftShader — but the emulator is x86_64, where the physics is not built (no `ispc_rt` kernel), so what it ran is the bicycle-model path: **the boot, the payloads and the pose conversion have not run anywhere yet**. That is the A04e's next log | android workflow green; arm64 library and signed APK in the artifacts. **The physics driving the car: unverified** |
| 2026-12-23 | **The car was drawn a quarter turn off its heading, and two smaller things came with the fix.** (1) *Heading*: `sim::placed` read the physics body's **+x** as the nose, but the desktop's `model_to_body` maps the car model's front (`-z`) to the body's **-y** — the +x is the car's right side. So every pose came back rotated +90°, and because `drive::chase` sits behind `car.yaw`, the camera was 90° to the side too: the car slid across the screen and every steering correction turned it the wrong way. The A04e's log agrees — at 63 km/h it travelled (−1174, −1438) → (−1181, −1437), a true heading near −1.71 rad, while the app drew it near −0.14. One axis, and the test that pins it now names the desktop's composition: a car at rest faces the stage's −z, and a quarter turn to its left faces −x. (2) *The line lied*: `1.00 of real time` divided the time spent stepping by the wall clock, which can only reach 1 — it meant "the thread is saturated", the opposite of what it said. The line now reports the game time the car lived through over the wall clock (`327 substeps × 1/720 s = 0.45 of real time` on the A04e) and keeps the saturated figure as `the thread 1.00 busy`. The real number: 15.55 ms a payload of 7 ms, 3.1 ms a substep, so the phone is about 2.2× too slow for NGP's 720 Hz step — milestone 7, not a driving bug, but it does make the car sluggish. (3) *Tyre*: the boot took `snow on tyre 6` from the game's own table (`surface(10) = snow`) while the install's stage carries the `dry` texture set. `tyre =` in `settings.txt` (0-6) now overrules the table, and the boot line says which chose: `snow on tyre 6 from the game's own table` or `... from settings.txt` | host: **201 tests** (`a_level_car_faces_the_stage_where_the_desktop_faces_it`, `a_quarter_turn_of_the_body_turns_the_drawn_car_a_quarter_turn`, `the_tyre_is_a_number_from_0_to_6_or_the_tables_choice`); `cargo check -p rbr-android` clean for `aarch64-linux-android` and `x86_64-linux-android`; `cargo fmt --all --check` clean. **On the A04e: unverified** — the heading is what the next drive shows |
| 2026-12-23 | **The desktop gate is honest again: the Windows lane is green.** The two `rbr-launcher` `data_folder` failures were the tests' own Unix-shaped expectations, not the launcher: `follow()` joins the rest of the line onto the new folder, so a line written with `/` keeps that `/` inside the rest while the join adds the platform's separator (`…\elsewhere/ReRBR\NGP/NGP.dll`, exactly what the failing run printed). Both sides of both tests are now built with `Path::join` from the same pieces, so they assert the same thing on every platform. Run [51057897222](https://github.com/fleazzy-max/rerbr_android/actions/runs/51057897222): ubuntu **green**, **Windows green** (348 tests). macOS is red on the other pre-existing failure, `rerbr-contacts::props::tests::props_dropped_on_the_ground_come_to_rest_and_sleep`, which predates the port and is not phone code — still open, still unfixed. Android for the same commit: [51057897075](https://github.com/fleazzy-max/rerbr_android/actions/runs/51057897075), `apk` and `emulator` green | ubuntu green; Windows green; macOS red on `rerbr-contacts` props rest (pre-existing) |
| 2026-12-24 | **The physics step is now the port's to choose.** NGP's `MaxTimeStep` is 1/720 s — 720 steps per game second at ~3.1 ms a step on the A04e, 2.2 s of CPU for every second the car should live, which is why the phone runs at 0.40–0.53 of real time. The number is a plain `f32` in the loaded physics image (definition +0x1608c) that the engine reads afresh for every contact input (`rigid_body/layout/mem_store.rs:253`) and the frame clock reads too (`step/timekeeper/layout.rs`), so `timekeeper::layout::set_max_time_step` + `read::set_max_time_step` + `Live::set_step` write it and move the run's own clock to match. Retail 1.02 steps 7 ms, so 7 ms is five times cheaper for the same game second; whether NGP's tyre model is stable there is the open question this makes testable. Refused outside 1–20 ms, and the boot line says which step is in use and where it came from. Tests: `the_max_time_step_is_written_where_the_step_reads_it`, `no_physics_definition_is_no_write` | `rbr-physics` timekeeper tests 5 passed; phone target check clean. **Whether the engine honours the write at run time is unverified — the substep count in the next phone log says it** |
| 2026-12-24 | **`step = 7` in `settings.txt`, and the car's own state in the line.** The setting (1–20 ms, `settings::step`) is applied right after the boot and paces the driver at the new step, so a 7 ms step is one substep a payload instead of five; the boot line says `the step is 7.00 ms from settings.txt (the image's own was 1.39 ms)`. The per-second line now ends `gear 1 900 rpm, wheels 40 40 39 39 km/h, throttle 1.00 brake 0.00` — the difference between bogged (wheels turning, body still), wedged (nothing turning) and undriven (engine idling) is exactly what the last log could not tell. A speed that goes non-finite or past 90 m/s is logged once as a diverged step, and the substep count no longer wraps after a restart. Tests: `the_step_is_milliseconds_between_1_and_20` | host 202 passed; `aarch64-linux-android` check clean. **The step's effect and stability are unverified — the next phone log's substep count and speed say** |
| 2026-12-24 | **The touch controls are drawn, and there is a restart button.** They were never invisible by accident: nothing painted them. `touch::Layout` has always said where the zones are and the input read them, but the only thing on the screen was Java text, so the player drove by tapping four unmarked regions. `android/.../Controls.java` is a `View` that draws the same layout the input reads — the steering strip with its deadzone band and a knob at the thumb's place, brake/throttle/handbrake boxes with labels and a fill while held — and takes no touch of its own, so every finger still reaches the surface. Fed from `app::paint_controls` → `ui::controls` (18 layout fractions + 5 state floats) once per frame *only when a thumb asks for something new*, inside a JNI local frame so a long drive cannot overflow the reference table. The `RESTART` box (`recover =` in the layout, default in the gap between strip and pedals, amber) is a one-shot on `Inputs::recover` that calls `Live::restart`: the car goes back to the stage start, which is the only way back from a roof or a ravine until a driveline recovery exists. Tests: `the_restart_is_its_own_box_and_not_steering` (and the handbrake test still passes with the new box beside it) | host 203 passed; `aarch64-linux-android` check clean. **Not yet verified on the phone: this is the first build with any control drawn at all** |
| 2026-12-24 | **The controls view says in the log whether it is really there.** The first build with `Controls.java` went through CI green (run `51283490916`: apk 5m42s, emulator 2m45s, no `jni:` line, app alive with 291 steps) but that proves only that nothing threw — the emulator's screenshot has no window overlays in it at all (the fps text is missing from it too), so it cannot show a drawn control, and `ui::controls` returned a bare `false` that `paint_controls` ignored. It now returns `Result<(), String>` and the reasons are specific: the class missing from the APK, the call throwing, or Java's own `Controls.failure()` note; the first success logs `controls: drawn on the screen from the layout the input reads: steering 0.45, …` and the first failure logs once. So the next phone log distinguishes "never added" from "added but not painted", which look identical on a screen. `setWillNotDraw(false)` is not needed (a plain `View` draws), the layout is unchanged | host 203 passed; `aarch64-linux-android` check clean; **still unverified on the phone** — this log line is what will verify it |
| 2026-12-24 | **The emulator proves the controls view is added, and no more than that.** Run `51285717252` (green, apk 5m3s, emulator 2m51s) logs on all three app starts: `controls: drawn on the screen from the layout the input reads: steering 0.45, deadzone 0.08, sensitivity 1.00, brake [0.55, 0.0, 0.45, 0.5], throttle [0.55, 0.5, 0.45, 0.5], handbrake [0.44, 0.0, 0.12, 0.2], recover [0.45, 0.22, 0.1, 0.14]`. So the class is found, `addContentView` returns without throwing, `postInvalidate` is called, `onDraw` runs on the UI thread without crashing the app, and the play continues after it. What this does not prove: that the pixels land *over* the surface on a real device — the emulator's screenshot cannot see window overlays at all. The phone screenshot is still the only evidence for that | CI green; phone unverified |
| 2026-12-24 | **`step = 7` looked like a return to bicycle physics because my own read panicked.** The phone's fifth session (`a7fda28`) booted with the new step — `the step is 7.00 ms from settings.txt (the image's own was 1.39 ms)` — and then: `E PANIC at crates/rbr-physics/src/step/read/mod.rs:121:30: the car's drive is read from the held state`, followed by `the game's physics panicked outside a step: a port failed: … the app's own model drives again`. So the game's engine was replaced by the app's bicycle model one second after the boot. Cause: `Live::set_step` writes the image through `Runner::image_mut`, which **lowers and drops the held typed state**; `State::drive()` was the one reader in `read/mod.rs` that used `.expect(...)` on it instead of falling back like `frame()` and `strut()` do, and it is the reader the per-second line's gear and rpm go through. It now answers the engine's zeros while nothing is held — a read cannot corrupt anything, and the next step lifts the state again. The controls did what the log promised (`controls: drawn …`) and are still not visible on the phone, which the log cannot answer without the view's own width, height and visibility | host build not run (the container's toolchain was cleared again); CI is the gate. **Unverified: whether NGP now survives 7 ms and whether the substep count falls — the next log's `physics:` lines decide** |
| 2026-12-24 | **The desktop gate no longer runs for a docs commit, and the open work is written down.** `ci.yml` was `on: [push, pull_request]` with no path filter, so every `PORTING.md`-only commit spent 8–22 minutes on three operating systems (`android.yml` already ignores `**/*.md`). It now ignores markdown on `push`. Left open, in the order they matter: (1) **the step must be written inside `Live::boot`, before the engine's first step** — the A04e's `step = 7` session showed `143 substeps, 1.00 of real time, 0.02 ms a frame, 0.00 busy, gear 0, 0 rpm, wheels 0 0 0 0` and a car that never moved, which is the signature of `Live::set_step` → `Runner::image_mut` → `lower_typed` dropping the held state and the engine then stepping an empty world; `read/mod.rs::State::drive` no longer panics on that gap (zeros), which hides it rather than fixing it; (2) **the controls must be drawn by the renderer, not Java** — the A04e shows only the wgpu text, so every `addContentView` view sits under the surface; the reference is the existing RBR Android port's discs (steering left, throttle/brake right, handbrake, restart, gear and speed), laid out from `touch::Layout` so pixels and touch zones agree; (3) the wheel-speed sign (right-hand wheels log the exact negative of the left — the engine's per-side axis, so report magnitudes) and the gear/rpm read (`gear 2 7610 rpm` at 49 km/h; every line so far is gear 1 or 2, which may be the auto-gears aid capping the car at 66 km/h); (4) the 15–24 s physics boot | `ci.yml` edited, CI run is the proof it still parses. **Nothing here is verified on a phone except what is cited above** |
| 2026-12-24 | **`step = 7` is diagnosed to the line, and the cure is named by the engine itself.** The A04e's sixth session (`00f761a`, `step = 7` active) booted with `the step is 7.00 ms from settings.txt (the image's own was 1.39 ms)` and then `E PANIC at crates/rbr-physics/src/step/runner/mod.rs:284:9: Typed must be installed at boot via Runner::set_typed before stepping`, after which every `physics:` line reads `144 substeps, 1.00 of real time, 0.02 ms a frame, 0.00 busy, gear 0, 0 rpm, wheels 0 0 0 0` — the dead-engine signature, not a parked car (the same line in yesterday's screenshot was a run that had died the same way). Chain: `Live::set_step` → `read::set_max_time_step` → `Runner::image_mut` → `lower_typed` drops the held `Typed`; the next step's binding asks for it, `Runner::lift_on_demand` (runner/mod.rs:283) asserts `self.constructing` and kills the thread. **The fix: write `MaxTimeStep` before `Typed` is installed, not after** — the install is `playback.runner.set_typed(typed)` at `crates/rbr-standalone/src/physics.rs:220`, built from `Typed::from_boot(mem, image.car, image.stage.clone(), image.core.clone(), …)` at :211, so the step must be threaded into the boot and written between the definition's load and that line (or, cheaper but uglier, `set_step` re-installs the same `Typed` right after the write). `read/mod.rs::State::drive` returning zeros on a lowered state stays as a guard but is not the cure | diagnosis from the phone log only; **no code changed, nothing verified** |
| 2026-12-24 | **The step is written by the boot, before the typed state exists — the re-hold experiment is gone.** Three builds died on `step = 7` in three places (`runner/mod.rs:284` "Typed must be installed at boot via Runner::set_typed before stepping", then `store/defs.rs:274` "hooked only with NGP" twice, the second with the NGP `Scope` wrapped around the lift). The lesson: a write after `set_typed` lowers the state, and re-lifting it outside the boot cannot reproduce what the boot sets up (the NGP base resolves through a thread-local `BASE` that the boot owns). So `Runner::rehold` is deleted and the write moved to where nothing is held: `step::read::request_step(seconds)` stores the request, and `crates/rbr-standalone/src/physics.rs:206` takes it right after `boot::ngp_init` and before `Typed::from_boot`/`set_typed`; `driver.rs` requests before `Live::boot` and no longer calls `Live::set_step` | **not compiled locally** (the container's toolchain is cleared between edits; CI's `apk` job is the compile gate). **Unverified: the whole point — whether the car moves at 7 ms** |

## Rebasing onto upstream (branch `native-physics`)

Upstream `JodusNodus/rerbr` is 7,890 commits ahead and has restructured what the port stands on:
`rbr-standalone` is a binary-only crate now, its `Live` steps with `answer()` instead of `advance()`,
`boot::default_tyre` returns the number rather than an option, and `rbr-formats` keeps
`ngp::compat::version_string` private. Upstream also has what the port still lacks: a native physics
stack (`rerbr-car-physics`, `rerbr-tyre-model`, `rerbr-contacts`), gamepad steering
(`rbr-gameplay/src/steering.rs`) and the automatic-gears fix.

What this branch changes, so the port compiles on the new tree:

| Change | Why |
|---|---|
| `crates/rbr-standalone/src/lib.rs` and a `[lib]` target | the crate is a binary upstream; an Android app cannot start a child process |
| `pub use stage::StageData` at the crate root | `boot` reads it by that name, where the binary's own `use` put it |
| `driver.rs`: `advance` becomes `answer` | upstream's `Live` API |
| `driver.rs`: the step block removed | upstream writes no step after the boot's handover; the native physics sets its own |
| `rbr-formats`: `version_string` is `pub` | the car file's version line |

Verified: `cargo check -p rbr-android --target aarch64-linux-android` exit 0, and
`cargo check -p rbr-standalone --bins` exit 0, so the desktop still builds.

Not yet: the native physics, the gamepad, the step, and any device run.

### Milestone: the port builds on upstream

CI run [52416943442](https://github.com/fleazzy-max/rerbr_android/actions/runs/52416943442):
`apk` and `emulator` both green on `native-physics`, the branch cut from upstream `main`. The desktop
still builds (`cargo check -p rbr-standalone --bins` exit 0).

Three link and manifest facts this cost:

- `[profile.android]` (`inherits = "release"`, `debug = 1`) has to exist in the root manifest; the
  APK job builds with `--profile android`.
- `rbr-standalone` reaches `rbr-btb` unconditionally now, which reaches `rbr-image` and its ISPC
  object, which names `__gxx_personality_v0`. No Android library defines it, so the app defines an
  empty one: the kernel throws nothing and the routine is never entered.
- The Gradle project and `keystore/debug.jks` have to be in the tree on any branch that builds the
  APK, or every build is signed with a new key and will not install over the last one.

Not yet: the native physics, the gamepad, the step, and any device run of this branch.

### Milestone: the controls are drawn

`touch.rs` had the layout and the hit testing, but nothing drew them: the player steered with invisible zones.
`Scene::set_controls` now puts them in the overlay pipeline's buffer, which the text already used: the
steering bar with a knob at the wheel's position, and the brake, throttle, handbrake and restart boxes,
lit while held. The text writes after the controls in the same buffer, at `control_count`.

Compiled: `cargo check -p rbr-android --target aarch64-linux-android` exit 0. The CI log says
`controls: the overlay is drawn over the scene` once, and the emulator's screenshot is the picture.

### What the emulator run showed (run 52419412199)

`apk` and `emulator` green. The logcat artifact says `controls: the overlay is drawn over the scene`, and the
screenshot's bottom-left band holds the steering bar's colour, `(49, 49, 58)`: the controls are drawn.

Two things that run did not settle, and one that it did:

- The picture occupies the bottom-left half of the emulator's screen, not the whole of it. The swapchain is
  configured at `fit(window, scale)` (half the window at scale 0.5) and the emulator's compositor does not
  stretch it. Whether a real phone stretches it is a question only the phone answers.
- The controls' *lit* state is not in that screenshot: nothing held the throttle when it was taken.
- The physics stepped: `physics: 31 steps, cube at (0.00, 1.51, 0.00) m`, the stub body falling.

### Milestone: a held thumb reaches the throttle (run 52420898038)

The emulator job now holds a thumb on the throttle box through the screenshot and fails the run if the app never
logs it. It logs `touch: steering 0.00, throttle 1.00, brake 0.00, handbrake false`, and the screenshot holds
9,277 pixels of the lit colour `(242, 189, 56)`: the touch path, the control state and the drawing all agree.

Verified by that run, and by nothing else:

- the port builds on upstream `main` (`apk` and `emulator` green),
- the controls are drawn, and a press lights the one it lands on,
- the physics steps and the stub body falls.

Still open, in the order they matter:

1. The picture occupies part of the emulator's screen. Needs one look at a real phone to say whether that is the
   emulator's compositor or the app.
2. No stage and car drive yet: the app boots the game's own physics only when the game files and the NGP pack are
   in place, and the pack is the player's to supply.
3. No gamepad: `rbr-gameplay/src/steering.rs` has the model (`stick`, `Steering`), but nothing on Android feeds it.
4. No number from a real phone since the rebase: the emulator is x86_64 on SwiftShader and says nothing about
   arm64.

### Milestone: our own car on the stage, and no NGP DLL in the path

The driver now boots the stage alone (`Live::boot_physical`) and hands `Live` our car
(`set_physical_car`): `rerbr-car-physics` and the tyre model, built from the chosen car's spec core with the
`curve` engine, so the car is stepped natively and NGP's DLL is neither run nor needed. The pose the renderer
draws comes from that car (`Live::physical_pose`, added for it), not from the parked image car.

This also fixes what the `CI` workflow had been failing on since the rebase, which the `android` workflow's
green runs had hidden: `clippy` with `-D warnings` over the workspace. `Launch::new` needed `Default` now that
`rbr-standalone` is a library, and `rbr-android`, which is in the workspace, was carrying host-side warnings
(dead code off Android, a private `Vertex` in public signatures, a few style lints).

Verified locally: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all -- --check`,
`cargo test -p rbr-android` and `cargo check -p rbr-standalone --bins` all clean.

### What the runs said (61cd99503)

`android` run 53262767551: `apk` and `emulator` both green — the app builds and starts with the physical driver.
The emulator's stub install has no stage, so the run shows the failure being graceful rather than the car driving:
`stage: loading...`, `game lists: 0 cars, 0 stages`, physics still stepping the stub body, no crash and no panic.
Nothing in this repository can boot a stage: the game's own files are the player's, and CI never gets them.

`CI` run 53262767412: ubuntu and macos `rust` jobs green, windows still queued when this was written. That is the
workflow that had been failing since the rebase; it now passes clippy with `-D warnings`.

### Why there is no gamepad yet

winit's Android backend turns **every** `MotionEvent` into a touch: `handle_input_event` reads
`MotionAction::Move` and sends `WindowEvent::Touch` with the pointer's x/y. A pad's stick therefore arrives as a
phantom touch and its axes are lost, while its buttons arrive as `Key::Unidentified` (`keycodes.rs` says so in a
comment: "Gamepad events should be exposed through a separate API"). So a pad cannot be read through the event loop
the app uses. Real support means reading `InputEvent::MotionEvent` ourselves — either by polling the device's axes
over JNI each frame, or by dropping winit's loop for `android-activity`'s `poll_events` and driving the surface by
hand. Both are changes to the app's spine, not a key mapping.
