//! System timezone offset and wall-clock jump detector (`EC-04` / `WM_TIMECHANGE`).

use std::time::Instant;

use chrono::{Local, Offset};

/// Minimum wall-clock drift vs monotonic elapsed time (in seconds) treated as a system clock jump.
pub const CLOCK_JUMP_THRESHOLD_SECS: i64 = 60;

/// Detected system time or timezone shift event (`EC-04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockShiftEvent {
    /// Local Windows timezone offset changed (e.g. DST transition or manual timezone change).
    TimezoneOffsetChanged {
        /// Previous local UTC offset in seconds.
        old_offset_secs: i32,
        /// New local UTC offset in seconds.
        new_offset_secs: i32,
    },
    /// Wall-clock UTC timestamp jumped significantly relative to monotonic elapsed time.
    WallClockJumped {
        /// Signed drift in seconds (`actual_utc_delta - monotonic_delta`).
        drift_secs: i64,
    },
}

/// Pure, unit-testable detector for timezone offset changes and sudden system clock jumps (`EC-04`).
#[derive(Debug, Clone)]
pub struct ClockShiftDetector {
    offset_secs: i32,
    utc_unix_secs: i64,
    monotonic: Instant,
}

impl ClockShiftDetector {
    /// Captures the current local timezone offset, UTC timestamp, and monotonic clock.
    #[must_use]
    pub fn now() -> Self {
        let local = Local::now();
        Self::with_initial(
            local.offset().fix().local_minus_utc(),
            local.timestamp(),
            Instant::now(),
        )
    }

    /// Initializes the detector with explicit baseline timestamps (for deterministic unit tests).
    #[must_use]
    pub const fn with_initial(offset_secs: i32, utc_unix_secs: i64, now_mono: Instant) -> Self {
        Self {
            offset_secs,
            utc_unix_secs,
            monotonic: now_mono,
        }
    }

    /// Evaluates the current local system time against the previous observation.
    pub fn check_now(&mut self) -> Option<ClockShiftEvent> {
        let local = Local::now();
        self.check_at(
            local.offset().fix().local_minus_utc(),
            local.timestamp(),
            Instant::now(),
        )
    }

    /// Pure deterministic evaluation against explicit `(offset, utc_unix_secs, now_mono)`.
    pub fn check_at(
        &mut self,
        current_offset_secs: i32,
        current_utc_unix_secs: i64,
        now_mono: Instant,
    ) -> Option<ClockShiftEvent> {
        let old_offset = self.offset_secs;
        let prev_utc = self.utc_unix_secs;
        let prev_mono = self.monotonic;

        self.offset_secs = current_offset_secs;
        self.utc_unix_secs = current_utc_unix_secs;
        self.monotonic = now_mono;

        if current_offset_secs != old_offset {
            return Some(ClockShiftEvent::TimezoneOffsetChanged {
                old_offset_secs: old_offset,
                new_offset_secs: current_offset_secs,
            });
        }

        #[allow(clippy::cast_possible_wrap)]
        let monotonic_delta = now_mono.saturating_duration_since(prev_mono).as_secs() as i64;
        let wall_delta = current_utc_unix_secs.saturating_sub(prev_utc);
        let drift_secs = wall_delta.saturating_sub(monotonic_delta);

        if drift_secs.abs() > CLOCK_JUMP_THRESHOLD_SECS {
            return Some(ClockShiftEvent::WallClockJumped { drift_secs });
        }

        None
    }
}
