//! ReRBR on Android: the app's entry point, its window and its surface.
//!
//! Android has no `main`: the system starts the activity, `android-activity`'s native-activity glue calls
//! [`android_main`], and winit runs the same event loop the desktop programs use. The screen the app draws is ours
//! (`app`); the log that survives a crash and can leave the phone is `logging`.
//!
//! The crate is Android only: off Android it compiles to nothing, so the workspace's desktop builds, tests and clippy
//! runs are untouched.

#[cfg(target_os = "android")]
mod app;
#[cfg(target_os = "android")]
mod logging;

#[cfg(target_os = "android")]
pub use app::android_main;
