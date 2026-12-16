//! Touch controls: where the thumbs are, and what the car is asked to do.
//!
//! The screen is split by fractions of its own size, so the layout survives a rotation, a different phone or a
//! split-screen window without any per-device numbers. Every decision here is arithmetic on the touch points, which
//! is why it can be tested on the host: the app only feeds it winit's `Touch` events.

/// What the controls ask the car for.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Controls {
    /// -1 full left, 1 full right.
    pub steering: f32,
    /// 0 to 1.
    pub throttle: f32,
    /// 0 to 1.
    pub brake: f32,
    pub handbrake: bool,
}

/// Where a touch landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Steering,
    Throttle,
    Brake,
    Handbrake,
}

/// The steering strip's share of the width: the left hand.
const STEERING: f32 = 0.45;
/// The pedals' share of the width: the right hand.
const PEDALS: f32 = 0.55;
/// The middle of the strip asks for no steering.
const DEAD_ZONE: f32 = 0.08;
/// The handbrake's square, in the middle of the top edge.
const HANDBRAKE_WIDTH: f32 = 0.12;
const HANDBRAKE_HEIGHT: f32 = 0.2;

/// A touch that is down.
#[derive(Debug, Clone, Copy)]
struct Touch {
    id: u64,
    control: Control,
    /// Across the steering strip, 0 at its left edge and 1 at its right; unused for buttons.
    across: f32,
}

/// The touch screen as the app sees it.
#[derive(Debug, Default)]
pub struct TouchControls {
    width: f32,
    height: f32,
    touches: Vec<Touch>,
}

impl TouchControls {
    /// The layout for a screen this size.
    pub fn new(width: f32, height: f32) -> Self {
        Self { width, height, touches: Vec::new() }
    }

    /// The screen changed size; the touches that are down keep their place across the new screen.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.width = width;
        self.height = height;
    }

    /// A finger went down.
    pub fn start(&mut self, id: u64, x: f32, y: f32) {
        if let Some(control) = self.control_at(x, y) {
            let across = (x / (self.width * STEERING)).clamp(0.0, 1.0);
            self.touches.push(Touch { id, control, across });
        }
    }

    /// A finger moved. It keeps the control it went down on: sliding off the throttle must not press the brake, and a
    /// thumb that drifts off the strip must not stop steering.
    pub fn moved(&mut self, id: u64, x: f32, _y: f32) {
        let Some(touch) = self.touches.iter_mut().find(|touch| touch.id == id) else { return };
        if touch.control == Control::Steering {
            touch.across = (x / (self.width * STEERING)).clamp(0.0, 1.0);
        }
    }

    /// A finger lifted, or the system took it away.
    pub fn end(&mut self, id: u64) {
        self.touches.retain(|touch| touch.id != id);
    }

    /// What the car is asked for right now.
    pub fn controls(&self) -> Controls {
        let mut controls = Controls::default();
        for touch in &self.touches {
            match touch.control {
                Control::Steering => controls.steering = steer(touch.across),
                Control::Throttle => controls.throttle = 1.0,
                Control::Brake => controls.brake = 1.0,
                Control::Handbrake => controls.handbrake = true,
            }
        }
        controls
    }

    /// Which control a point belongs to, if any.
    fn control_at(&self, x: f32, y: f32) -> Option<Control> {
        let (width, height) = (self.width, self.height);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let (across, down) = (x / width, y / height);
        let middle = (1.0 - HANDBRAKE_WIDTH) / 2.0;
        if down <= HANDBRAKE_HEIGHT && (middle..middle + HANDBRAKE_WIDTH).contains(&across) {
            return Some(Control::Handbrake);
        }
        if across <= STEERING {
            return Some(Control::Steering);
        }
        if across >= PEDALS {
            return Some(if down < 0.5 { Control::Brake } else { Control::Throttle });
        }
        None
    }
}

/// 0 in the middle of the strip, -1 at its left edge, 1 at its right, nothing inside the dead zone.
fn steer(across: f32) -> f32 {
    let offset = across * 2.0 - 1.0;
    if offset.abs() <= DEAD_ZONE {
        return 0.0;
    }
    // Rescale so that the edge of the dead zone is still the start of the travel, not a jump.
    let travel = (offset.abs() - DEAD_ZONE) / (1.0 - DEAD_ZONE);
    travel.copysign(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone in landscape.
    fn screen() -> TouchControls {
        TouchControls::new(2000.0, 1000.0)
    }

    #[test]
    fn the_middle_of_the_strip_asks_for_nothing() {
        let mut touch = screen();
        touch.start(1, 450.0, 500.0);
        assert_eq!(touch.controls().steering, 0.0);
    }

    #[test]
    fn the_ends_of_the_strip_ask_for_full_lock() {
        let mut touch = screen();
        touch.start(1, 0.0, 500.0);
        assert_eq!(touch.controls().steering, -1.0);
        touch.end(1);
        touch.start(2, 900.0, 500.0);
        assert_eq!(touch.controls().steering, 1.0);
    }

    #[test]
    fn steering_follows_the_thumb_and_starts_from_zero() {
        let mut touch = screen();
        touch.start(1, 450.0, 500.0);
        touch.moved(1, 600.0, 500.0);
        let steering = touch.controls().steering;
        assert!((0.2..0.6).contains(&steering), "{steering}");
        touch.end(1);
        assert_eq!(touch.controls().steering, 0.0);
    }

    #[test]
    fn a_thumb_and_a_pedal_work_at_once() {
        let mut touch = screen();
        touch.start(1, 1500.0, 900.0);
        touch.start(2, 200.0, 500.0);
        let controls = touch.controls();
        assert_eq!(controls.throttle, 1.0);
        assert_eq!(controls.brake, 0.0);
        assert!(controls.steering < 0.0);
        touch.end(1);
        let controls = touch.controls();
        assert_eq!(controls.throttle, 0.0, "the throttle let go");
        assert!(controls.steering < 0.0, "the steering did not");
    }

    #[test]
    fn the_two_pedals_are_apart() {
        let mut touch = screen();
        touch.start(1, 1800.0, 100.0);
        assert_eq!(touch.controls().brake, 1.0);
        assert_eq!(touch.controls().throttle, 0.0);
        touch.end(1);
        touch.start(2, 1800.0, 900.0);
        assert_eq!(touch.controls().throttle, 1.0);
        assert_eq!(touch.controls().brake, 0.0);
    }

    #[test]
    fn the_handbrake_is_its_own_square() {
        let mut touch = screen();
        touch.start(1, 1000.0, 100.0);
        assert!(touch.controls().handbrake);
        assert_eq!(touch.controls().steering, 0.0, "the middle of the screen steers nothing");
    }

    #[test]
    fn the_gap_between_the_hands_does_nothing() {
        let mut touch = screen();
        touch.start(1, 1000.0, 600.0);
        assert_eq!(touch.controls(), Controls::default());
    }

    #[test]
    fn a_screen_that_is_not_measured_yet_ignores_touches() {
        let mut touch = TouchControls::new(0.0, 0.0);
        touch.start(1, 10.0, 10.0);
        assert_eq!(touch.controls(), Controls::default());
    }

    #[test]
    fn a_thumb_keeps_its_place_when_the_screen_changes_size() {
        let mut touch = screen();
        touch.start(1, 900.0, 500.0);
        assert_eq!(touch.controls().steering, 1.0);
        touch.resize(1000.0, 500.0);
        assert_eq!(touch.controls().steering, 1.0, "still at the right edge of a narrower strip");
    }

    #[test]
    fn a_finger_outside_the_steering_strip_does_not_steer() {
        let mut touch = screen();
        touch.start(1, 1200.0, 900.0);
        touch.moved(1, 0.0, 900.0);
        assert_eq!(touch.controls().steering, 0.0);
        assert_eq!(touch.controls().throttle, 1.0);
    }
}
