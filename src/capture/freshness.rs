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
    /// Frames exist but none at or after the request arrived within the limit.
    /// The newest frame may predate a change, so it is never used: the caller
    /// opens a new session, whose frames all postdate the request.
    Stale,
    /// No frame at all arrived within the timeout (e.g. the window is minimized).
    TimedOut,
}

/// Takes frame times, oldest first, from `next` until one is at or after
/// `request_time`, and returns that one and the time of the newest taken. Older
/// ones are dropped. Taking all that are there before [`freshness`] judges the
/// wait keeps an old frame from hiding a fresh one queued behind it.
pub fn take_fresh<F, E>(
    request_time: i64,
    mut next: impl FnMut() -> Result<Option<(i64, F)>, E>,
) -> Result<(Option<F>, Option<i64>), E> {
    let mut newest = None;
    while let Some((time, frame)) = next()? {
        newest = Some(time);
        if time >= request_time {
            return Ok((Some(frame), newest));
        }
    }
    Ok((None, newest))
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
        Some(_) if waited >= limit => Freshness::Stale,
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
    fn older_frame_waits_until_the_limit_then_is_stale() {
        assert_eq!(freshness(1_000, Some(999), ms(0), LIMIT, TIMEOUT), Freshness::Wait);
        assert_eq!(freshness(1_000, Some(999), ms(99), LIMIT, TIMEOUT), Freshness::Wait);
        assert_eq!(freshness(1_000, Some(999), ms(100), LIMIT, TIMEOUT), Freshness::Stale);
    }

    #[test]
    fn a_fresh_frame_behind_old_ones_is_taken_and_later_ones_left() {
        let mut queue = vec![(998, 'a'), (999, 'b'), (1_000, 'c'), (1_001, 'd')].into_iter();
        assert_eq!(take_fresh(1_000, || Ok::<_, ()>(queue.next())), Ok((Some('c'), Some(1_000))));
        assert_eq!(queue.next(), Some((1_001, 'd')));
        assert_eq!(take_fresh(2_000, || Ok::<_, ()>(None::<(i64, char)>)), Ok((None, None)));
    }

    #[test]
    fn no_frame_waits_until_the_timeout_not_the_limit() {
        assert_eq!(freshness(1_000, None, ms(100), LIMIT, TIMEOUT), Freshness::Wait);
        assert_eq!(freshness(1_000, None, ms(4_999), LIMIT, TIMEOUT), Freshness::Wait);
        assert_eq!(freshness(1_000, None, ms(5_000), LIMIT, TIMEOUT), Freshness::TimedOut);
    }
}
