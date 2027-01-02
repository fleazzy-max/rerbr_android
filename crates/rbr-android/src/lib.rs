//! ReRBR on Android: the app's entry point, its window and its surface.
//!
//! Android has no `main`: the system starts the activity, `android-activity`'s native-activity glue calls
//! [`android_main`], and winit runs the same event loop the desktop programs use. The screen the app draws is ours
//! (`app`); what a crash leaves behind is `logging`, `crash` and the line builder in `diag`; where a phone can read
//! it is `paths`. How fast it draws is `perf`, what the thumbs
//! ask for is `touch`, and how much it asks of the phone is `quality`. Whether a folder holds the game is `game`.
//!
//! The crate is Android only: off Android it compiles to nothing but the two modules the host tests cover, so the
//! workspace's desktop builds, tests and clippy runs are untouched.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

#[cfg(any(target_os = "android", test))]
mod car;
#[cfg(any(target_os = "android", test))]
mod content;
#[cfg(any(target_os = "android", test))]
mod diag;
#[cfg(any(target_os = "android", test))]
mod drive;
#[cfg(any(target_os = "android", test))]
mod game;
#[cfg(any(target_os = "android", test))]
mod paths;
#[cfg(any(target_os = "android", test))]
mod perf;
#[cfg(any(target_os = "android", test))]
mod quality;
// The game's physics boots from `rbr-standalone`, which builds for arm64 only (see the crate's `Cargo.toml`); the
// host's tests still compile this module, which is what keeps it honest.
#[cfg(any(test, all(target_os = "android", target_arch = "aarch64")))]
mod driver;
#[cfg(any(target_os = "android", test))]
mod render;
#[cfg(any(target_os = "android", test))]
mod settings;
#[cfg(any(target_os = "android", test))]
mod sim;
#[cfg(any(target_os = "android", test))]
mod stage;
#[cfg(any(test, all(target_os = "android", target_arch = "aarch64")))]
mod stage_files;
#[cfg(any(target_os = "android", test))]
mod terrain;
#[cfg(any(target_os = "android", test))]
mod text;
#[cfg(any(target_os = "android", test))]
mod textures;
#[cfg(any(target_os = "android", test))]
mod touch;
#[cfg(target_os = "android")]
mod ui;

#[cfg(target_os = "android")]
mod app;
#[cfg(target_os = "android")]
mod bridge;
#[cfg(target_os = "android")]
mod crash;
#[cfg(target_os = "android")]
mod loader;
#[cfg(target_os = "android")]
mod logging;

#[cfg(target_os = "android")]
pub use app::android_main;

/// The C++ personality routine the ISPC object of `rbr-image` names and no Android library defines. The kernel
/// throws nothing, so it is never entered: the definition only satisfies the linker.
#[cfg(all(target_os = "android", target_arch = "aarch64"))]
#[no_mangle]
pub extern "C" fn __gxx_personality_v0() {}
