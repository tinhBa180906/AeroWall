//! Lightweight rolling frame-time and delivered-FPS telemetry tracker (`FEAT-1.1.0`).
//!
//! Stores a fixed-size ring buffer of frame intervals in milliseconds with zero per-frame
//! heap allocations, computing `delivered_fps`, `frame_ms_avg`, `frame_ms_p95`, and
//! `frame_ms_p99` for runtime diagnostics and benchmark verification.

use std::time::Instant;

const RING_CAPACITY: usize = 300;

/// Summary statistics computed over the active frame-time window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameTimeSummary {
    /// Total frames recorded in the window.
    pub sample_count: usize,
    /// Delivered frames per second (`1000.0 / frame_ms_avg`).
    pub delivered_fps: f64,
    /// Mean inter-frame interval in milliseconds.
    pub frame_ms_avg: f64,
    /// 95th-percentile inter-frame interval in milliseconds.
    pub frame_ms_p95: f64,
    /// 99th-percentile inter-frame interval in milliseconds.
    pub frame_ms_p99: f64,
}

/// Zero-allocation rolling ring buffer of frame-to-frame intervals.
#[derive(Debug)]
pub struct FrameTimeTracker {
    samples_ms: [f64; RING_CAPACITY],
    write_idx: usize,
    filled: usize,
    last_present: Option<Instant>,
    smoothed_dt_secs: f32,
}

impl Default for FrameTimeTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameTimeTracker {
    /// Creates an empty tracker with a 300-frame rolling window (~5 s at 60 FPS).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            samples_ms: [0.0; RING_CAPACITY],
            write_idx: 0,
            filled: 0,
            last_present: None,
            smoothed_dt_secs: 1.0 / 60.0,
        }
    }

    /// Resets the last-present timestamp (call when resuming from `Paused` so the paused
    /// duration is never recorded as a giant frame spike).
    pub fn reset_gap(&mut self) {
        self.last_present = None;
    }

    /// Records a completed frame at `now` and returns a gently smoothed, clamped delta time
    /// in seconds (`[0.001, 0.05]`) so particle & cloud motion stays silk-smooth.
    pub fn record_frame(&mut self, now: Instant) -> f32 {
        let Some(prev) = self.last_present.replace(now) else {
            return self.smoothed_dt_secs;
        };

        let raw_secs = now.saturating_duration_since(prev).as_secs_f64();
        let raw_ms = raw_secs * 1000.0;

        // Ignore huge resume gaps (> 500 ms) from pause/wake transitions in rolling stats.
        if raw_ms > 0.0 && raw_ms <= 500.0 {
            self.samples_ms[self.write_idx] = raw_ms;
            self.write_idx = (self.write_idx + 1) % RING_CAPACITY;
            if self.filled < RING_CAPACITY {
                self.filled += 1;
            }
        }

        #[allow(clippy::cast_possible_truncation)]
        let clamped_dt = (raw_secs as f32).clamp(0.001, 0.05);
        // Gentle exponential smoothing (0.25 alpha) prevents visual velocity jerks after a hiccup.
        self.smoothed_dt_secs = self.smoothed_dt_secs * 0.75 + clamped_dt * 0.25;
        self.smoothed_dt_secs
    }

    /// Computes summary metrics across all recorded samples in the ring buffer.
    #[must_use]
    pub fn summary(&self) -> Option<FrameTimeSummary> {
        if self.filled == 0 {
            return None;
        }
        let mut sorted = Vec::with_capacity(self.filled);
        sorted.extend_from_slice(&self.samples_ms[..self.filled]);
        sorted.sort_by(f64::total_cmp);

        #[allow(clippy::cast_precision_loss)]
        let avg = sorted.iter().sum::<f64>() / (self.filled as f64);
        let p95 = percentile(&sorted, 0.95);
        let p99 = percentile(&sorted, 0.99);
        let delivered_fps = if avg > 0.0 { 1000.0 / avg } else { 0.0 };

        Some(FrameTimeSummary {
            sample_count: self.filled,
            delivered_fps,
            frame_ms_avg: avg,
            frame_ms_p95: p95,
            frame_ms_p99: p99,
        })
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let idx = ((sorted.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}
