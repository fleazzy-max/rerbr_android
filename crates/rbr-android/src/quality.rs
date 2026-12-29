//! How much work the screen is asked to do, and how a weaker phone is recognised before it complains.
//!
//! One setting, three levels, chosen in this order: what `settings.txt` says, then what the adapter looks like, then
//! `High`. The level only scales what the app draws today (the surface's size and how many frames may queue), but it
//! is the number the renderer will read at milestone 5, so it lives here where it can be tested without a GPU.

/// The levels, from the one a weak phone can hold to the one a flagship holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Low,
    Medium,
    High,
}

impl Quality {
    /// The name `settings.txt` and the log use.
    pub fn name(self) -> &'static str {
        match self {
            Quality::Low => "low",
            Quality::Medium => "medium",
            Quality::High => "high",
        }
    }

    /// The level with this name, if it is one.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Quality::Low),
            "medium" => Some(Quality::Medium),
            "high" => Some(Quality::High),
            _ => None,
        }
    }

    /// The share of the screen's pixels the app draws: a smaller surface is stretched by the compositor, which costs
    /// the GPU nothing and is the cheapest way to keep an old phone at a steady frame rate.
    pub fn render_scale(self) -> f32 {
        match self {
            Quality::Low => 0.5,
            Quality::Medium => 0.75,
            Quality::High => 1.0,
        }
    }

    /// How many frames may be queued before the app waits: fewer is less lag between thumb and screen.
    pub fn frames_in_flight(self) -> u32 {
        match self {
            Quality::Low => 1,
            Quality::Medium | Quality::High => 2,
        }
    }
}

/// The level for an adapter: `override_name` from `settings.txt` first, then what the adapter looks like.
///
/// `software` is a renderer that runs on the CPU (SwiftShader, llvmpipe), which is what an emulator or a phone with
/// no usable driver falls back to.
pub fn choose(adapter_name: &str, software: bool, override_name: Option<&str>) -> Quality {
    if let Some(chosen) = override_name.and_then(Quality::from_name) {
        return chosen;
    }
    if software {
        return Quality::Low;
    }
    /// GPUs from before 2016 that are still in phones people use.
    const WEAK: [&str; 7] =
        ["Mali-400", "Mali-T", "Adreno (TM) 3", "Adreno (TM) 4", "Adreno (TM) 5", "PowerVR", "Vivante"];
    if WEAK.iter().any(|weak| adapter_name.contains(weak)) {
        return Quality::Low;
    }
    Quality::High
}

/// The size the surface is drawn at: `width` and `height` scaled, keeping their shape, never zero.
pub fn scaled_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    let scaled = |value: u32| ((value as f32 * scale).round() as u32).max(1);
    (scaled(width), scaled(height))
}

/// The size fitted inside a GPU's largest texture: a surface or a render target may not be wider or taller than
/// `max_dimension`, and a phone that reports 4096 must not be handed a 8192-pixel target.
pub fn fit_within(width: u32, height: u32, max_dimension: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    if longest <= max_dimension {
        return (width.max(1), height.max(1));
    }
    let scale = max_dimension as f32 / longest as f32;
    scaled_size(width.max(1), height.max(1), scale)
}

/// The frame rate the low preset aims at on the baseline phone (Galaxy A04e, PowerVR GE8320).
pub const TARGET_FPS: f32 = 30.0;

/// How many windows in a row under the target before the level drops: one slow window is a hitch (the launcher
/// starting, a notification), two is the phone.
const SLOW_WINDOWS: u32 = 2;

impl Quality {
    /// The next level down, or `None` at the bottom.
    pub fn step_down(self) -> Option<Quality> {
        match self {
            Quality::High => Some(Quality::Medium),
            Quality::Medium => Some(Quality::Low),
            Quality::Low => None,
        }
    }
}

/// Drops the level when the phone cannot hold [`TARGET_FPS`], and never climbs back on its own: a level that was
/// too heavy once will be again, and stepping up and down every few seconds is worse to play than staying low.
#[derive(Debug, Default)]
pub struct Auto {
    slow: u32,
}

impl Auto {
    /// Adds one finished window's average frame rate; the level to switch to, when two windows in a row were under
    /// the target and there is a level left below.
    pub fn observe(&mut self, level: Quality, fps: f32) -> Option<Quality> {
        if fps >= TARGET_FPS {
            self.slow = 0;
            return None;
        }
        self.slow += 1;
        if self.slow < SLOW_WINDOWS {
            return None;
        }
        self.slow = 0;
        level.step_down()
    }
}

/// The level `settings.txt` asks for, from a line `quality = low`; `None` when the file says nothing usable.
pub fn parse_settings(text: &str) -> Option<Quality> {
    crate::settings::value(text, "quality").and_then(Quality::from_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for quality in [Quality::Low, Quality::Medium, Quality::High] {
            assert_eq!(Quality::from_name(quality.name()), Some(quality));
        }
        assert_eq!(Quality::from_name(" LOW "), Some(Quality::Low));
        assert_eq!(Quality::from_name("ultra"), None);
    }

    #[test]
    fn a_software_renderer_is_low() {
        assert_eq!(choose("llvmpipe (LLVM 15.0.7, 256 bits)", true, None), Quality::Low);
    }

    #[test]
    fn an_old_gpu_is_low_and_a_flagship_is_high() {
        assert_eq!(choose("Mali-T760", false, None), Quality::Low);
        assert_eq!(choose("Adreno (TM) 505", false, None), Quality::Low);
        assert_eq!(choose("Adreno (TM) 730", false, None), Quality::High);
        assert_eq!(choose("Mali-G78", false, None), Quality::High);
    }

    #[test]
    fn the_file_wins_over_the_adapter() {
        assert_eq!(choose("Adreno (TM) 730", false, Some("low")), Quality::Low);
        assert_eq!(choose("Mali-T760", false, Some("high")), Quality::High);
        assert_eq!(choose("Mali-T760", false, Some("nonsense")), Quality::Low, "the adapter still decides");
    }

    #[test]
    fn the_settings_file_is_read_by_key() {
        assert_eq!(parse_settings("quality = low\n"), Some(Quality::Low));
        assert_eq!(parse_settings("Quality=Medium"), Some(Quality::Medium));
        assert_eq!(parse_settings("quality = high\nother = 3"), Some(Quality::High));
        assert_eq!(parse_settings("other = 3"), None);
        assert_eq!(parse_settings("quality = ultra"), None);
        assert_eq!(parse_settings(""), None);
    }

    #[test]
    fn a_lower_level_draws_fewer_pixels_and_queues_fewer_frames() {
        assert!(Quality::Low.render_scale() < Quality::Medium.render_scale());
        assert!(Quality::Medium.render_scale() < Quality::High.render_scale());
        assert_eq!(Quality::Low.frames_in_flight(), 1);
        assert_eq!(Quality::High.frames_in_flight(), 2);
    }

    #[test]
    fn a_scaled_surface_keeps_its_shape() {
        assert_eq!(scaled_size(2000, 1000, 0.5), (1000, 500));
        assert_eq!(scaled_size(2000, 1000, 0.75), (1500, 750));
        assert_eq!(scaled_size(2000, 1000, 1.0), (2000, 1000));
        assert_eq!(scaled_size(2340, 1080, 0.5), (1170, 540));
    }

    #[test]
    fn the_level_drops_only_after_two_slow_windows() {
        let mut auto = Auto::default();
        assert_eq!(auto.observe(Quality::High, 20.0), None, "one slow window is a hitch");
        assert_eq!(auto.observe(Quality::High, 20.0), Some(Quality::Medium));
        assert_eq!(auto.observe(Quality::Medium, 20.0), None, "the count starts again");
        assert_eq!(auto.observe(Quality::Medium, 20.0), Some(Quality::Low));
    }

    #[test]
    fn the_level_never_drops_below_low() {
        let mut auto = Auto::default();
        for _ in 0..6 {
            assert_eq!(auto.observe(Quality::Low, 12.0), None);
        }
    }

    #[test]
    fn a_fast_window_clears_the_count() {
        let mut auto = Auto::default();
        assert_eq!(auto.observe(Quality::High, 20.0), None);
        assert_eq!(auto.observe(Quality::High, 45.0), None, "the phone recovered");
        assert_eq!(auto.observe(Quality::High, 20.0), None, "so this is the first slow one again");
        assert_eq!(auto.observe(Quality::High, 20.0), Some(Quality::Medium));
    }

    #[test]
    fn the_target_is_thirty_frames_a_second() {
        let mut auto = Auto::default();
        assert_eq!(auto.observe(Quality::High, TARGET_FPS), None, "at the target is not under it");
        assert_eq!(auto.observe(Quality::High, TARGET_FPS - 0.1), None);
        assert_eq!(auto.observe(Quality::High, TARGET_FPS - 0.1), Some(Quality::Medium));
    }

    #[test]
    fn a_size_fits_the_gpus_largest_texture() {
        assert_eq!(fit_within(2340, 1080, 4096), (2340, 1080), "already inside");
        assert_eq!(fit_within(8192, 4096, 4096), (4096, 2048), "halved on the long side");
        assert_eq!(fit_within(4096, 8192, 4096), (2048, 4096), "portrait too");
        assert_eq!(fit_within(10000, 100, 4096), (4096, 41), "both sides follow");
        assert_eq!(fit_within(0, 0, 4096), (1, 1), "never empty");
    }

    #[test]
    fn a_scaled_surface_is_never_empty() {
        assert_eq!(scaled_size(1, 1, 0.5), (1, 1));
        assert_eq!(scaled_size(0, 0, 0.5), (1, 1));
    }
}
