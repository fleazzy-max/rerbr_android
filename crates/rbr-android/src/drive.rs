//! Where the car is, and how the thumbs move it.
//!
//! This is a bicycle model, not the game's physics: the car speeds up under throttle, slows under the brake and the
//! handbrake, and turns at a rate that falls as it slows, so a standstill cannot spin. It exists so that the controls,
//! the pose matrix and the renderer are wired end to end and testable, and so the phone can be asked whether driving
//! feels like driving at all. NGP physics (in process, `rbr-physics`) replaces it once the stage's collision surfaces
//! are read into it.
//!
//! Everything is in stage space: metres, y up, the car's front along the model's -z, which [`crate::render::pose`]
//! turns into a matrix.

use crate::touch::Controls;

/// How hard the throttle pushes, metres per second squared.
pub const ACCELERATION: f32 = 4.0;
/// How hard the brake and the handbrake slow the car, metres per second squared.
pub const BRAKING: f32 = 8.0;
/// How much the car slows with no input at all, metres per second squared.
pub const COASTING: f32 = 1.0;
/// The fastest the car goes, metres per second.
pub const TOP_SPEED: f32 = 45.0;
/// The tightest a turn gets, radians a second, at a walking pace or below.
pub const MAX_TURN_RATE: f32 = 1.6;
/// The speed at which a turn is at its tightest: faster than this, a turn opens up, as a real car's does.
pub const TURN_SPEED: f32 = 6.0;

/// How far behind the car the chase eye sits, in metres.
pub const CHASE_BEHIND: f32 = 6.5;
/// How high above the car's own height the chase eye sits, in metres.
pub const CHASE_ABOVE: f32 = 2.4;
/// How far ahead of the car the chase view looks, in metres.
pub const CHASE_AHEAD: f32 = 8.0;
/// How high above the car's own height the chase view looks, in metres.
pub const CHASE_LOOK_UP: f32 = 1.0;

/// Where the chase view stands and what it looks at, from the car's place and heading.
///
/// Behind the car along its nose, above it, looking ahead of it: the view a driver of the game sees, and the one that
/// makes the road readable while driving. The car's own nose is [`Car::forward`], so turning the car turns the view.
pub fn chase(position: [f32; 3], yaw: f32) -> ([f32; 3], [f32; 3]) {
    let forward = Car::at(position, yaw).forward();
    let eye = [
        position[0] - forward[0] * CHASE_BEHIND,
        position[1] + CHASE_ABOVE,
        position[2] - forward[2] * CHASE_BEHIND,
    ];
    let target = [
        position[0] + forward[0] * CHASE_AHEAD,
        position[1] + CHASE_LOOK_UP,
        position[2] + forward[2] * CHASE_AHEAD,
    ];
    (eye, target)
}

/// Where the car stands and how fast it is going.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Car {
    pub position: [f32; 3],
    /// Radians about y: 0 faces the stage's -z, and a positive yaw turns towards +x.
    pub yaw: f32,
    /// Metres a second along the front.
    pub speed: f32,
}

impl Car {
    pub fn at(position: [f32; 3], yaw: f32) -> Car {
        Car { position, yaw, speed: 0.0 }
    }

    /// The direction the car's front points, in stage space.
    pub fn forward(&self) -> [f32; 3] {
        [self.yaw.sin(), 0.0, -self.yaw.cos()]
    }

    /// One fixed step: the thumbs in, the new place and speed out.
    pub fn step(&mut self, dt: f32, controls: &Controls) {
        let slowing = if controls.handbrake { 1.0 } else { controls.brake };
        let push = ACCELERATION * controls.throttle.clamp(0.0, 1.0);
        let pull = BRAKING * slowing.clamp(0.0, 1.0) + if push > 0.0 { 0.0 } else { COASTING };
        let before = self.speed;
        self.speed = (self.speed + (push - pull) * dt).clamp(0.0, TOP_SPEED);
        // The average of the two speeds is how far the car actually went, whatever the step size.
        let travelled = (before + self.speed) / 2.0 * dt;
        // A turn needs speed to happen, and gets tighter as the car slows to TURN_SPEED.
        let grip = (self.speed / TURN_SPEED).clamp(0.0, 1.0);
        self.yaw += controls.steering.clamp(-1.0, 1.0) * MAX_TURN_RATE * grip * dt;
        let forward = self.forward();
        self.position[0] += forward[0] * travelled;
        self.position[2] += forward[2] * travelled;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn throttle(amount: f32) -> Controls {
        Controls { throttle: amount, ..Controls::default() }
    }

    fn steer(amount: f32, throttle_amount: f32) -> Controls {
        Controls { steering: amount, throttle: throttle_amount, ..Controls::default() }
    }

    #[test]
    fn the_throttle_moves_the_car_along_its_front() {
        let mut car = Car::at([0.0, 0.0, 0.0], 0.0);
        for _ in 0..100 {
            car.step(1.0 / 100.0, &throttle(1.0));
        }
        assert!(car.speed > 2.0, "a second of full throttle is a few metres a second: {}", car.speed);
        assert!(car.position[2] < -1.0, "the front is -z at yaw 0, so the car moved that way: {}", car.position[2]);
        assert!(car.position[0].abs() < 0.001, "and straight: {}", car.position[0]);
    }

    #[test]
    fn the_brake_stops_the_car_and_never_reverses_it() {
        let mut car = Car::at([0.0, 0.0, 0.0], 0.0);
        for _ in 0..100 {
            car.step(1.0 / 100.0, &throttle(1.0));
        }
        let moving = car.speed;
        let mut brake = Controls::default();
        brake.brake = 1.0;
        for _ in 0..200 {
            car.step(1.0 / 100.0, &brake);
        }
        assert!(moving > 0.0);
        assert_eq!(car.speed, 0.0, "the brake brings it to rest and holds it there");
    }

    #[test]
    fn a_standstill_cannot_turn() {
        let mut car = Car::at([0.0, 0.0, 0.0], 0.0);
        for _ in 0..50 {
            car.step(1.0 / 100.0, &steer(1.0, 0.0));
        }
        assert_eq!(car.yaw, 0.0, "with no speed there is nothing for the steering to turn");
    }

    #[test]
    fn steering_at_speed_turns_the_car_and_the_turn_is_bounded() {
        let mut car = Car::at([0.0, 0.0, 0.0], 0.0);
        for _ in 0..200 {
            car.step(1.0 / 100.0, &steer(1.0, 1.0));
        }
        assert!(car.yaw > 0.1, "a full lock at speed turns the car: {}", car.yaw);
        // One second of full lock can never exceed MAX_TURN_RATE, whatever the frame rate.
        assert!(car.yaw <= MAX_TURN_RATE * 2.0 + 0.001, "the turn stays bounded: {}", car.yaw);
        assert!(car.position[0] > 0.0, "a right turn curves towards +x: {}", car.position[0]);
    }

    #[test]
    fn the_handbrake_slows_the_car_like_the_brake() {
        let mut hand = Car::at([0.0, 0.0, 0.0], 0.0);
        hand.speed = 10.0;
        let mut controls = Controls::default();
        controls.handbrake = true;
        for _ in 0..50 {
            hand.step(1.0 / 100.0, &controls);
        }
        assert!(hand.speed < 10.0 - BRAKING * 0.4, "half a second of handbrake is most of BRAKING: {}", hand.speed);
    }

    #[test]
    fn a_coasting_car_comes_to_rest() {
        let mut car = Car::at([0.0, 0.0, 0.0], 0.0);
        car.speed = 5.0;
        for _ in 0..1000 {
            car.step(1.0 / 100.0, &Controls::default());
        }
        assert_eq!(car.speed, 0.0, "no input, no speed");
    }

    #[test]
    fn the_chase_view_sits_behind_and_above_and_looks_ahead() {
        let (eye, target) = chase([10.0, 1.0, 20.0], 0.0);
        // Yaw 0 faces -z, so behind is +z and ahead is -z.
        assert!(eye[2] > 20.0, "the eye is behind the car: {}", eye[2]);
        assert!((eye[0] - 10.0).abs() < 0.001, "and straight behind it: {}", eye[0]);
        assert!(eye[1] > 1.0, "the eye is above the car: {}", eye[1]);
        assert!(target[2] < 20.0, "the view looks ahead of the car: {}", target[2]);
        // A quarter turn to the right moves the eye to the car's left and the target to its right.
        let (eye, target) = chase([0.0, 0.0, 0.0], std::f32::consts::FRAC_PI_2);
        assert!(eye[0] < 0.0, "the eye follows the turn: {}", eye[0]);
        assert!(target[0] > 0.0, "and so does the target: {}", target[0]);
    }

    #[test]
    fn the_front_follows_the_yaw() {
        let mut car = Car::at([0.0, 0.0, 0.0], 0.0);
        assert!((car.forward()[2] + 1.0).abs() < 0.001, "yaw 0 faces -z");
        car.yaw = std::f32::consts::FRAC_PI_2;
        let forward = car.forward();
        assert!(forward[0] > 0.999 && forward[2].abs() < 0.001, "a quarter turn faces +x: {forward:?}");
    }
}
