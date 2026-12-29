//! The standalone program's library face: the boot, the stage reading and the step, so a host that cannot start the
//! binary as a child (the Android app) boots the game's physics with the same code rather than a copy of it.

pub mod args;
pub mod autopilot;
pub mod boot;
pub mod car_spec;
pub mod car_tests;
pub mod colliders;
pub mod events_out;
pub mod fingerprint;
pub mod handles;
pub mod headless;
pub mod live;
pub mod ngp_ffb;
pub mod physics;
pub mod profile;
pub mod race;
pub mod rally;
pub mod replay_trace;
pub mod saves;
pub mod stage;
pub mod tyre_probe;

// The boot reads the stage data by this name at the root, where the binary use put it.
pub use stage::StageData;
