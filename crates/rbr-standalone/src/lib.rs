//! The standalone program's library half: everything the desktop binary runs, callable by another crate.
//!
//! The binary (`main.rs`) is the entry point, the argument parsing and the global allocator; the modules are here so a
//! second front end (the Android app) can boot the same physics image from the same code rather than a copy of it.

#![allow(clippy::too_many_lines, clippy::module_name_repetitions)]

pub mod args;
pub mod autopilot;
pub mod boot;
pub mod car_spec;
pub mod car_tests;
pub mod events_out;
pub mod handles;
pub mod headless;
pub mod live;
pub mod physics;
pub mod profile;
pub mod race;
pub mod rally;
pub mod replay_trace;
pub mod saves;
pub mod stage;
pub mod tyre_probe;
