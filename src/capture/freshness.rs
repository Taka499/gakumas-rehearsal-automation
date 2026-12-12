//! The rule that decides whether a capture request may use the newest frame the
//! persistent capture session has delivered (`docs/EXECPLAN_SINGLE_CAPTURE_SESSION.md`
//! D2). Pure, so it is unit-tested without a game window; the I/O loop in
//! `screenshot.rs` asks it what to do after each short sleep.
//!
//! Times are in 100-nanosecond units on the `QueryPerformanceCounter` clock — the
//! clock of `Direct3D11CaptureFrame::SystemRelativeTime`.

use std::time::Duration;

/// What a waiting capture request should do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    /// The newest frame was delivered at or after the request: use it.
    Use,
    /// No suitable frame yet: sleep briefly and ask again.
    Wait,
    /// Frames exist but none newer arrived within the limit. Windows delivers a
    /// frame only when the window's content changes, so the newest frame still
    /// shows the window as it is: use it.
    UseUnchanged,
    /// No frame at all arrived within the timeout (e.g. the window is minimized).
    TimedOut,
}

/// Decides what a request made at `request_time` does, given the timestamp of the
/// newest delivered frame (`None` if none has arrived since the session started)
/// and how long it has waited so far.
pub fn freshness(
    request_time: i64,
    newest_frame_time: Option<i64>,
    waited: Duration,
    limit: Duration,
    timeout: Duration,
) -> Freshness {
    match newest_frame_time {
        Some(t) if t >= request_time => Freshness::Use,
        Some(_) if waited >= limit => Freshness::UseUnchanged,
        Some(_) => Freshness::Wait,
        None if waited >= timeout => Freshness::TimedOut,
        None => Freshness::Wait,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_millis(100);
    const TIMEOUT: Duration = Duration::from_secs(5);

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn frame_at_or_after_the_request_is_used_at_once() {
        assert_eq!(freshness(1_000, Some(1_000), ms(0), LIMIT, TIMEOUT), Freshness::Use);
        assert_eq!(freshness(1_000, Some(1_001), ms(0), LIMIT, TIMEOUT), Freshness::Use);
    }

    #[test]
    fn older_frame_waits_until_the_limit_then_is_used_as_unchanged() {
        assert_eq!(freshness(1_000, Some(999), ms(0), LIMIT, TIMEOUT), Freshness::Wait);
        assert_eq!(freshness(1_000, Some(999), ms(99), LIMIT, TIMEOUT), Freshness::Wait);
        assert_eq!(freshness(1_000, Some(999), ms(100), LIMIT, TIMEOUT), Freshness::UseUnchanged);
    }

    #[test]
    fn no_frame_waits_until_the_timeout_not_the_limit() {
        assert_eq!(freshness(1_000, None, ms(100), LIMIT, TIMEOUT), Freshness::Wait);
        assert_eq!(freshness(1_000, None, ms(4_999), LIMIT, TIMEOUT), Freshness::Wait);
        assert_eq!(freshness(1_000, None, ms(5_000), LIMIT, TIMEOUT), Freshness::TimedOut);
    }
}
