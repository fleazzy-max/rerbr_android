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

/// Where the physics says the car is, in the stage's axes (y up), in the shape the renderer already places cars in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// The physics body's origin, y up: the chassis, not the contact patch.
    pub position: [f32; 3],
    /// Radians about y, the app's convention: 0 faces the stage's -z, positive turns towards +x.
    pub yaw: f32,
    /// The body's up in the stage's axes: the surface it is standing on, roll and pitch included.
    pub up: [f32; 3],
    /// Metres a second, from the body's velocity.
    pub speed: f32,
    /// The physics step the pose was read after.
    pub step: u32,
}

// The pose maths below is the physics' own: only the arm64 build has a physics to hand poses over, and the host's
// tests run the maths without one, so most targets never call it.
#[cfg_attr(not(any(test, all(target_os = "android", target_arch = "aarch64"))), allow(dead_code))]
/// The physics body's pose in the stage's axes.
///
/// The physics works in a z-up frame (`[x, y, z]` with z up, as `notes/physics.md` has it) while the stage's geometry
/// is y-up, so the position's last two components swap and the orientation is conjugated by the same swap — exactly
/// what the desktop viewer's `physics_to_stage` does with the same pose, so the phone draws the car where the viewer
/// does.
pub fn placed(position: [f32; 3], orientation: [f32; 4], speed: f32, step: u32) -> Placed {
    let swap = |v: [f32; 3]| [v[0], v[2], v[1]];
    let rotation = quaternion_matrix(orientation);
    let axis = |column: [f32; 3]| swap(multiply(rotation, column));
    // The body's nose is its -y and its up is its +z: `rbr-render`'s `model_to_body` maps the car model's front (-z) to
    // the body's -y, and the y-z swap below undoes that mirror, so a body at rest faces the stage's -z. Reading +x here
    // drew every car a quarter turn to the right of where it was going, camera and all.
    let forward = axis([0.0, -1.0, 0.0]);
    let up = axis([0.0, 0.0, 1.0]);
    Placed {
        position: swap(position),
        yaw: forward[0].atan2(-forward[2]),
        up: if length(up) > 1.0e-6 { normalise(up) } else { [0.0, 1.0, 0.0] },
        speed: if speed.is_finite() { speed } else { 0.0 },
        step,
    }
}

/// The rotation matrix a quaternion `[x, y, z, w]` stands for, body to world on column vectors.
fn quaternion_matrix(q: [f32; 4]) -> [[f32; 3]; 3] {
    let [x, y, z, w] = normalise4(q);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

#[allow(clippy::neg_cmp_op_on_partial_ord)] // `!(x > 0.0)` is the NaN guard, and it reads as one
fn normalise4(q: [f32; 4]) -> [f32; 4] {
    let length = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if !(length > 0.0) || !length.is_finite() {
        return [0.0, 0.0, 0.0, 1.0];
    }
    [q[0] / length, q[1] / length, q[2] / length, q[3] / length]
}

fn multiply(m: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn normalise(v: [f32; 3]) -> [f32; 3] {
    let length = length(v);
    [v[0] / length, v[1] / length, v[2] / length]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_car_faces_the_stage_where_the_desktop_faces_it() {
        // The desktop's own composition, `physics_to_stage * physics_pose * model_to_body`, puts a car at rest with its
        // nose along the stage's -z, its up along +y and its right along +x. The phone has to agree, or the picture and
        // the car disagree about which way is forward.
        let place = placed([-1144.4, -1420.3, -26.9], [0.0, 0.0, 0.0, 1.0], 0.0, 0);
        assert_eq!(place.position, [-1144.4, -26.9, -1420.3], "the physics z is the stage's height");
        assert_eq!(place.up, [0.0, 1.0, 0.0]);
        assert!(place.yaw.abs() < 1.0e-6, "a car at rest faces -z: yaw {} rad", place.yaw);
    }

    #[test]
    fn a_quarter_turn_of_the_body_turns_the_drawn_car_a_quarter_turn() {
        // Half the angle, because a quaternion is half the rotation. A turn to the body's left about up takes the nose
        // from -y to -x, which is the stage's -x: a quarter turn of the drawn car to its left.
        let (sin, cos) = (-std::f32::consts::FRAC_PI_4).sin_cos();
        let place = placed([0.0; 3], [0.0, 0.0, sin, cos], 0.0, 0);
        assert!((place.yaw + std::f32::consts::FRAC_PI_2).abs() < 1.0e-5, "yaw {} rad", place.yaw);
        assert!((place.up[1] - 1.0).abs() < 1.0e-6, "a turn about up leaves up alone: {:?}", place.up);
    }

    #[test]
    fn a_rolled_body_lies_over_in_the_stage() {
        // A quarter turn about the body's own x: up swings to the body's y, which is the stage's z.
        let (sin, cos) = (std::f32::consts::FRAC_PI_4).sin_cos();
        let place = placed([0.0; 3], [sin, 0.0, 0.0, cos], 0.0, 0);
        assert!(place.up[1].abs() < 1.0e-5, "no up left: {:?}", place.up);
        assert!((place.up[2].abs() - 1.0).abs() < 1.0e-5, "it lies along the stage's z: {:?}", place.up);
    }

    #[test]
    fn a_broken_pose_is_a_level_car_rather_than_a_nan() {
        let place = placed([f32::NAN; 3], [f32::NAN; 4], f32::NAN, 7);
        assert_eq!(place.up, [0.0, 1.0, 0.0]);
        assert_eq!(place.speed, 0.0);
        assert_eq!(place.step, 7);
        assert!(place.yaw.is_finite(), "yaw {}", place.yaw);
    }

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
