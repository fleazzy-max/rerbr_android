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
    /// The restart button is down: the physics puts the car back at the stage start, which is what a car on its roof or
    /// half a stage away from the road has no other way back from.
    pub recover: bool,
}

/// The touch layout, in fractions of the screen: the player moves and resizes these, and the game reads them.
///
/// Every number is a share of the screen, so a layout made on one phone lands on another in the same place relative
/// to the thumbs, and survives the rotation the game forces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// The steering strip's share of the width, from the left edge.
    pub steering: f32,
    /// How far from the middle of the strip asks for nothing.
    pub deadzone: f32,
    /// A multiplier on the travel: below 1 is gentler, above 1 reaches full lock sooner.
    pub sensitivity: f32,
    /// The pedals' and handbrake's boxes: x, y, width, height.
    pub throttle: [f32; 4],
    pub brake: [f32; 4],
    pub handbrake: [f32; 4],
    /// The restart box, in the gap between the steering strip and the pedals, under the handbrake: free screen today,
    /// and a deliberate tap rather than anywhere a thumb rests.
    pub recover: [f32; 4],
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            steering: 0.45,
            deadzone: 0.08,
            sensitivity: 1.0,
            brake: [0.55, 0.0, 0.45, 0.5],
            throttle: [0.55, 0.5, 0.45, 0.5],
            handbrake: [0.44, 0.0, 0.12, 0.2],
            recover: [0.45, 0.22, 0.10, 0.14],
        }
    }
}

impl Layout {
    /// The layout `settings.txt` asks for, on top of the default: a missing or unreadable line keeps its default.
    pub fn from_settings(text: &str) -> Self {
        let mut layout = Self::default();
        if let Some(value) = number(text, "steering_share") {
            layout.steering = value.clamp(0.15, 0.8);
        }
        if let Some(value) = number(text, "steering_deadzone") {
            layout.deadzone = value.clamp(0.0, 0.4);
        }
        if let Some(value) = number(text, "steering_sensitivity") {
            layout.sensitivity = value.clamp(0.25, 2.0);
        }
        layout.brake = rect(text, "brake", layout.brake);
        layout.throttle = rect(text, "throttle", layout.throttle);
        layout.handbrake = rect(text, "handbrake", layout.handbrake);
        layout.recover = rect(text, "recover", layout.recover);
        layout
    }

    /// What the log says about it: the numbers a report has to carry to be worth anything.
    pub fn line(&self) -> String {
        format!(
            "steering {:.2}, deadzone {:.2}, sensitivity {:.2}, brake {:?}, throttle {:?}, handbrake {:?}, recover \
             {:?}",
            self.steering, self.deadzone, self.sensitivity, self.brake, self.throttle, self.handbrake, self.recover
        )
    }
}

/// The number `key` holds, when it holds one.
fn number(text: &str, key: &str) -> Option<f32> {
    crate::settings::value(text, key)?.parse().ok()
}

/// A box from `key = x,y,w,h`, kept as it is when the line is missing or is not four numbers in 0..1.
fn rect(text: &str, key: &str, default: [f32; 4]) -> [f32; 4] {
    let Some(value) = crate::settings::value(text, key) else { return default };
    let parts: Vec<f32> = value.split(',').filter_map(|part| part.trim().parse().ok()).collect();
    if parts.len() != 4 || parts.iter().any(|part| !(0.0..=1.0).contains(part)) {
        return default;
    }
    [parts[0], parts[1], parts[2], parts[3]]
}

/// Whether `point` (across, down) is inside `box`.
fn inside(box_: [f32; 4], point: (f32, f32)) -> bool {
    (box_[0]..box_[0] + box_[2]).contains(&point.0) && (box_[1]..box_[1] + box_[3]).contains(&point.1)
}

/// Where a touch landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    Steering,
    Throttle,
    Brake,
    Handbrake,
    Recover,
}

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
    layout: Layout,
    touches: Vec<Touch>,
}

impl TouchControls {
    /// The player's layout for a screen this size.
    pub fn with_layout(width: f32, height: f32, layout: Layout) -> Self {
        Self { width, height, layout, touches: Vec::new() }
    }

    /// The layout in use, for a test to read back.
    #[cfg(test)]
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// The screen changed size; the touches that are down keep their place across the new screen.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.width = width;
        self.height = height;
    }

    /// A finger went down.
    pub fn start(&mut self, id: u64, x: f32, y: f32) {
        if let Some(control) = self.control_at(x, y) {
            let across = (x / (self.width * self.layout.steering)).clamp(0.0, 1.0);
            self.touches.push(Touch { id, control, across });
        }
    }

    /// A finger moved. It keeps the control it went down on: sliding off the throttle must not press the brake, and a
    /// thumb that drifts off the strip must not stop steering.
    pub fn moved(&mut self, id: u64, x: f32, _y: f32) {
        let Some(touch) = self.touches.iter_mut().find(|touch| touch.id == id) else { return };
        if touch.control == Control::Steering {
            touch.across = (x / (self.width * self.layout.steering)).clamp(0.0, 1.0);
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
                Control::Steering => {
                    controls.steering = steer(touch.across, self.layout.deadzone, self.layout.sensitivity);
                }
                Control::Throttle => controls.throttle = 1.0,
                Control::Brake => controls.brake = 1.0,
                Control::Handbrake => controls.handbrake = true,
                Control::Recover => controls.recover = true,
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
        let point = (x / width, y / height);
        // The restart is checked before the strip: it sits in the gap beside it, and a thumb reaching there means it.
        if inside(self.layout.recover, point) {
            return Some(Control::Recover);
        }
        // The handbrake is checked first: it sits over the brake's top corner.
        if inside(self.layout.handbrake, point) {
            return Some(Control::Handbrake);
        }
        if inside(self.layout.brake, point) {
            return Some(Control::Brake);
        }
        if inside(self.layout.throttle, point) {
            return Some(Control::Throttle);
        }
        if point.0 <= self.layout.steering {
            return Some(Control::Steering);
        }
        None
    }
}

/// 0 in the middle of the strip, -1 at its left edge, 1 at its right, nothing inside the dead zone.
///
/// The travel is rescaled so the edge of the dead zone is the start of it rather than a jump, then multiplied by the
/// player's sensitivity and clamped: a gentle setting reaches full lock only at the edge, a quick one well before it.
fn steer(across: f32, deadzone: f32, sensitivity: f32) -> f32 {
    let offset = across * 2.0 - 1.0;
    if offset.abs() <= deadzone {
        return 0.0;
    }
    let travel = (offset.abs() - deadzone) / (1.0 - deadzone);
    (travel * sensitivity).clamp(0.0, 1.0).copysign(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone in landscape.
    fn screen() -> TouchControls {
        TouchControls::with_layout(2000.0, 1000.0, Layout::default())
    }

    #[test]
    fn the_layout_is_said_in_the_log() {
        let touch = TouchControls::with_layout(2000.0, 1000.0, Layout::default());
        assert!(touch.layout().line().contains("sensitivity 1.00"), "{}", touch.layout().line());
    }

    #[test]
    fn the_settings_move_and_resize_the_buttons() {
        let layout = Layout::from_settings("throttle = 0.1,0.1,0.2,0.2\nsteering_share = 0.3");
        let mut touch = TouchControls::with_layout(1000.0, 1000.0, layout);
        touch.start(1, 150.0, 150.0);
        assert_eq!(touch.controls().throttle, 1.0, "inside the moved throttle");
        touch.end(1);
        touch.start(2, 900.0, 900.0);
        assert_eq!(touch.controls().throttle, 0.0, "where the throttle used to be is nothing now");
    }

    #[test]
    fn the_restart_is_its_own_box_and_not_steering() {
        let mut touch = screen();
        // The default box is 0.45..0.55 across and 0.22..0.36 down: the gap the strip and the pedals leave.
        touch.start(1, 1000.0, 280.0);
        let asked = touch.controls();
        assert!(asked.recover, "the restart box is a restart");
        assert_eq!(asked.steering, 0.0, "and not a steering thumb");
        touch.end(1);
        assert!(!touch.controls().recover, "released is not restarted");
        // Just outside it, in the strip, is steering as before.
        touch.start(2, 800.0, 280.0);
        assert!(!touch.controls().recover);
        assert!(touch.controls().steering > 0.0);
    }

    #[test]
    fn sensitivity_reaches_full_lock_sooner() {
        let quick = Layout { sensitivity: 2.0, ..Layout::default() };
        let mut touch = TouchControls::with_layout(2000.0, 1000.0, quick);
        touch.start(1, 780.0, 500.0);
        assert_eq!(touch.controls().steering, 1.0, "most of the way across is full lock at 2.0");
        touch.end(1);
        let mut gentle = TouchControls::with_layout(2000.0, 1000.0, Layout { sensitivity: 0.5, ..Layout::default() });
        gentle.start(1, 780.0, 500.0);
        assert!(gentle.controls().steering < 0.75, "the same place is gentler at 0.5");
    }

    #[test]
    fn a_wide_deadzone_asks_for_nothing_further_out() {
        let wide = Layout { deadzone: 0.3, ..Layout::default() };
        let mut touch = TouchControls::with_layout(2000.0, 1000.0, wide);
        touch.start(1, 500.0, 500.0);
        assert_eq!(touch.controls().steering, 0.0);
        assert_eq!(Layout::default().deadzone, 0.08, "a bad line keeps the default");
    }

    #[test]
    fn a_broken_rectangle_line_keeps_the_default() {
        assert_eq!(Layout::from_settings("throttle = 0.5,0.5"), Layout::default());
        assert_eq!(Layout::from_settings("throttle = 2,0,1,1"), Layout::default());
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
        let mut touch = TouchControls::with_layout(0.0, 0.0, Layout::default());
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
