//! The physics clock, and the one body that moves until a stage is loaded.
//!
//! The game's physics runs at a fixed rate whatever the frame rate is: a frame that takes 33 ms must not change how
//! the car behaves compared with one that takes 16. `Clock` owns that arithmetic, so it can be tested on the host
//! without a phone, a GPU or a stage.
//!
//! The full car needs a stage and a car from the game's files (`rbr_physics::step::read::StageWorld`), which is the
//! next milestone; until then `Body` is a body falling onto a floor, stepped by the same clock, so the loop, the
//! timing and the rendering can all be seen working end to end.

/// The rate the game's physics runs at, in steps a second.
pub const HZ: u32 = 100;

/// How long one step covers, in seconds.
pub const STEP: f32 = 1.0 / HZ as f32;

/// The most time one frame may hand to the physics, in seconds.
///
/// A phone that was in the background, or a frame that stalled on a texture, must not replay a second of physics at
/// once: the car would teleport. The rest is dropped, which is what every game does with a stall.
pub const MAX_CATCH_UP: f32 = 0.25;

/// The fixed step, fed by whatever the frame rate happens to be.
#[derive(Debug, Clone)]
pub struct Clock {
    pending: f32,
    steps: u64,
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock {
    pub fn new() -> Self {
        Self { pending: 0.0, steps: 0 }
    }

    /// Adds `elapsed` seconds and says how many steps are due now.
    ///
    /// The time is clamped to [`MAX_CATCH_UP`] first, and a partial step is kept for the next frame, so the average
    /// rate is exactly [`HZ`] even when no frame is a whole multiple of a step.
    pub fn advance(&mut self, elapsed: f32) -> u32 {
        if !elapsed.is_finite() || elapsed < 0.0 {
            return 0;
        }
        self.pending = (self.pending + elapsed.min(MAX_CATCH_UP)).min(MAX_CATCH_UP);
        let steps = (self.pending / STEP).floor() as u32;
        self.pending -= steps as f32 * STEP;
        self.steps += u64::from(steps);
        steps
    }

    /// Steps taken since the start.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Seconds of physics that have been run.
    pub fn simulated(&self) -> f32 {
        self.steps as f32 * STEP
    }
}

/// A body that falls and bounces: what the renderer draws until a stage is loaded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    /// Height above the floor, in metres.
    pub height: f32,
    /// Upward speed, in metres a second.
    pub velocity: f32,
    /// The speed kept after hitting the floor: 0 is a dead stop, 1 never loses anything.
    pub bounce: f32,
}

impl Default for Body {
    fn default() -> Self {
        Self { height: 2.0, velocity: 0.0, bounce: 0.45 }
    }
}

impl Body {
    /// One step of gravity, and the floor.
    pub fn step(&mut self, dt: f32, gravity: f32) {
        self.velocity -= gravity * dt;
        self.height += self.velocity * dt;
        if self.height <= 0.0 {
            self.height = 0.0;
            self.velocity = -self.velocity * self.bounce;
            // Below this the bounce is not worth the frame it costs: the body rests.
            if self.velocity.abs() < 0.2 {
                self.velocity = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_sixty_frames_is_a_hundred_steps() {
        let mut clock = Clock::new();
        let mut steps = 0;
        for _ in 0..60 {
            steps += clock.advance(1.0 / 60.0);
        }
        assert!((99..=100).contains(&steps), "{steps} steps in a second");
        assert_eq!(clock.steps(), u64::from(steps));
        assert!((clock.simulated() - steps as f32 * STEP).abs() < 1e-3, "{}", clock.simulated());
    }

    #[test]
    fn a_stall_is_not_replayed() {
        let mut clock = Clock::new();
        let steps = clock.advance(5.0);
        assert_eq!(steps, (MAX_CATCH_UP / STEP).floor() as u32, "five seconds of stall is a quarter second of physics");
    }

    #[test]
    fn a_partial_step_is_kept_for_the_next_frame() {
        let mut clock = Clock::new();
        assert_eq!(clock.advance(STEP * 0.5), 0);
        assert_eq!(clock.advance(STEP * 0.5), 1, "two halves make one step");
    }

    #[test]
    fn nonsense_elapsed_time_does_nothing() {
        let mut clock = Clock::new();
        assert_eq!(clock.advance(f32::NAN), 0);
        assert_eq!(clock.advance(-1.0), 0);
        assert_eq!(clock.steps(), 0);
    }

    #[test]
    fn the_body_falls_and_comes_to_rest() {
        let mut body = Body { height: 2.0, velocity: 0.0, bounce: 0.3 };
        for _ in 0..(HZ * 10) {
            body.step(STEP, 9.81);
        }
        assert_eq!(body.height, 0.0, "it is on the floor after ten seconds");
        assert_eq!(body.velocity, 0.0, "and not still bouncing");
    }

    #[test]
    fn the_body_bounces_before_it_rests() {
        let mut body = Body::default();
        let mut bounced = false;
        for _ in 0..(HZ * 3 / 2) {
            let before = body.velocity;
            body.step(STEP, 9.81);
            if before < 0.0 && body.velocity > 0.0 {
                bounced = true;
            }
        }
        assert!(bounced, "the first landing sends it back up");
        assert!(body.height > 0.0, "and it is still above the floor");
    }
}
