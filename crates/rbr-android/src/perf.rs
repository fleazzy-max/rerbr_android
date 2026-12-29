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

    /// The window that just ended, if one ended: `fps 60.0 over 5.0 s, 300 frames, worst 41.2`.
    pub fn summary(&mut self, at: Instant) -> Option<Summary> {
        let started = self.started?;
        let elapsed = at.saturating_duration_since(started);
        if elapsed < WINDOW {
            return None;
        }
        let seconds = elapsed.as_secs_f64();
        let summary = Summary {
            fps: (f64::from(self.frames) / seconds) as f32,
            seconds,
            frames: self.frames,
            worst_fps: if self.worst.is_zero() { 0.0 } else { (1.0 / self.worst.as_secs_f64()) as f32 },
        };
        self.started = Some(at);
        self.frames = 0;
        self.worst = Duration::ZERO;
        Some(summary)
    }
}

/// The line the overlay shows: the frame rate and the memory, on one row.
///
/// `bytes` is the process's proportional set size; 0 means the phone did not say, and the figure is left out rather
/// than shown as a false zero.
pub fn hud_text(fps: f32, bytes: u64) -> String {
    if bytes == 0 {
        format!("fps {fps:.0}")
    } else {
        format!("fps {fps:.0} · {} MB", bytes / (1 << 20))
    }
}

/// One window's frame rate: what the log says, and what the quality governor reads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    pub fps: f32,
    pub seconds: f64,
    pub frames: u32,
    pub worst_fps: f32,
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "fps {:.1} over {:.1} s, {} frames, worst {:.1}", self.fps, self.seconds, self.frames, self.worst_fps)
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
    fn the_overlay_line_has_the_rate_and_the_memory() {
        assert_eq!(hud_text(29.7, 512 << 20), "fps 30 · 512 MB");
        assert_eq!(hud_text(60.0, 0), "fps 60", "no figure rather than a false zero");
    }

    #[test]
    fn reports_sixty_frames_a_second() {
        let (end, mut times) = frames(300, Duration::from_micros(16_667), Instant::now());
        let line = times.summary(end).expect("a window ended").to_string();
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
        let line = times.summary(start + Duration::from_secs(5)).expect("a window ended").to_string();
        assert!(line.contains("worst 5.0"), "{line}");
    }

    #[test]
    fn starts_a_new_window_after_a_summary() {
        let (end, mut times) = frames(300, Duration::from_micros(16_667), Instant::now());
        assert!(times.summary(end).is_some());
        assert_eq!(times.summary(end), None, "the new window has no time or frames yet");
        let line = times.summary(end + Duration::from_secs(5)).expect("the new window ended").to_string();
        assert!(line.contains("0 frames"), "{line}");
    }
}

/// The process's resident memory in MiB, from `/proc/self/status`, or 0 where that file is not there.
///
/// The phone's memory is the number a stage and a car are paid for out of, so every report line carries it.
pub fn rss_mib() -> u64 {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else { return 0 };
    let Some(line) = status.lines().find(|line| line.starts_with("VmRSS:")) else { return 0 };
    let kib: u64 = line.split_whitespace().nth(1).and_then(|value| value.parse().ok()).unwrap_or(0);
    kib / 1024
}
