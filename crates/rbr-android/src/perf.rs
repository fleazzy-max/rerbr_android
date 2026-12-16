//! How fast the app draws, summarised into the log every few seconds.
//!
//! A phone has no profiler the requester can run, so the frame rate has to come back in the log: one line per
//! window with the average, the frame count and the worst frame, which is what a stutter looks like from outside.

use std::time::{Duration, Instant};

/// How much time a summary line covers.
const WINDOW: Duration = Duration::from_secs(5);

/// The frames since the last summary.
#[derive(Debug, Default)]
pub struct FrameTimes {
    started: Option<Instant>,
    frames: u32,
    worst: Duration,
}

impl FrameTimes {
    /// Adds one drawn frame, `frame` long, seen at `at`.
    pub fn record(&mut self, at: Instant, frame: Duration) {
        self.started.get_or_insert(at);
        self.frames += 1;
        self.worst = self.worst.max(frame);
    }

    /// The line for the window that just ended, if one ended: `fps 60.0 over 5.0 s, 300 frames, worst 41.2`.
    pub fn summary(&mut self, at: Instant) -> Option<String> {
        let started = self.started?;
        let elapsed = at.saturating_duration_since(started);
        if elapsed < WINDOW {
            return None;
        }
        let seconds = elapsed.as_secs_f64();
        let fps = f64::from(self.frames) / seconds;
        let worst = if self.worst.is_zero() { 0.0 } else { 1.0 / self.worst.as_secs_f64() };
        let line = format!("fps {fps:.1} over {seconds:.1} s, {} frames, worst {worst:.1}", self.frames);
        self.started = Some(at);
        self.frames = 0;
        self.worst = Duration::ZERO;
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(count: u32, each: Duration, from: Instant) -> (Instant, FrameTimes) {
        let mut times = FrameTimes::default();
        let mut at = from;
        for _ in 0..count {
            times.record(at, each);
            at += each;
        }
        (at, times)
    }

    #[test]
    fn reports_sixty_frames_a_second() {
        let (end, mut times) = frames(300, Duration::from_micros(16_667), Instant::now());
        let line = times.summary(end).expect("a window ended");
        assert!(line.starts_with("fps 60.0 over 5.0 s, 300 frames"), "{line}");
        assert!(line.contains("worst 60.0"), "{line}");
    }

    #[test]
    fn stays_quiet_until_the_window_ends() {
        let (end, mut times) = frames(10, Duration::from_millis(16), Instant::now());
        assert_eq!(times.summary(end), None);
    }

    #[test]
    fn names_the_worst_frame() {
        let start = Instant::now();
        let mut times = FrameTimes::default();
        times.record(start, Duration::from_millis(16));
        times.record(start + Duration::from_millis(16), Duration::from_millis(200));
        let line = times.summary(start + Duration::from_secs(5)).expect("a window ended");
        assert!(line.contains("worst 5.0"), "{line}");
    }

    #[test]
    fn starts_a_new_window_after_a_summary() {
        let (end, mut times) = frames(300, Duration::from_micros(16_667), Instant::now());
        assert!(times.summary(end).is_some());
        assert_eq!(times.summary(end), None, "the new window has no time or frames yet");
        let line = times.summary(end + Duration::from_secs(5)).expect("the new window ended");
        assert!(line.contains("0 frames"), "{line}");
    }
}
