//! Auto-reconnect for RTMP destinations: settings and the pure backoff
//! schedule. The supervisor itself lives in `OutputManager::poll`.

use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReconnectSettings {
    pub enabled: bool,
    /// Attempts before giving up. 0 = keep trying.
    pub max_retries: u32,
    /// First delay; doubles per attempt up to `max_delay_s`.
    pub base_delay_s: u32,
    pub max_delay_s: u32,
    /// Treat a stream whose bytes stop moving for this long as dropped.
    pub stall_timeout_s: u32,
}

impl Default for ReconnectSettings {
    fn default() -> Self {
        Self { enabled: true, max_retries: 20, base_delay_s: 2, max_delay_s: 60, stall_timeout_s: 15 }
    }
}

impl ReconnectSettings {
    pub fn sanitize(&mut self) {
        self.base_delay_s = self.base_delay_s.clamp(1, 60);
        self.max_delay_s = self.max_delay_s.clamp(self.base_delay_s, 600);
        self.stall_timeout_s = self.stall_timeout_s.clamp(5, 120);
    }
}

/// Exponential backoff: base, 2·base, 4·base … capped at max.
#[derive(Debug, Clone, PartialEq)]
pub struct Backoff {
    pub attempt: u32,
    pub base: Duration,
    pub max: Duration,
    /// 0 = unlimited.
    pub max_retries: u32,
}

impl Backoff {
    pub fn new(s: &ReconnectSettings) -> Self {
        Self {
            attempt: 0,
            base: Duration::from_secs(s.base_delay_s.max(1) as u64),
            max: Duration::from_secs(s.max_delay_s.max(s.base_delay_s).max(1) as u64),
            max_retries: s.max_retries,
        }
    }

    /// Delay before the next attempt, or None when retries are used up.
    /// Advances the attempt counter.
    pub fn next_delay(&mut self) -> Option<Duration> {
        if self.max_retries > 0 && self.attempt >= self.max_retries {
            return None;
        }
        let factor = 1u32.checked_shl(self.attempt.min(16)).unwrap_or(u32::MAX);
        let d = self.base.saturating_mul(factor).min(self.max);
        self.attempt += 1;
        Some(d)
    }

    /// A connection held long enough: start from the base delay again.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    /// "3/20" or "3" when unlimited.
    pub fn progress(&self) -> String {
        if self.max_retries == 0 {
            self.attempt.to_string()
        } else {
            format!("{}/{}", self.attempt, self.max_retries)
        }
    }
}

/// Bytes-stalled watchdog for one output.
#[derive(Debug, Clone, Default)]
pub struct StallWatch {
    last: Option<(u64, std::time::Instant)>,
}

impl StallWatch {
    /// Feed the byte counter; true once it has not moved for `timeout`.
    pub fn stalled(&mut self, bytes: u64, now: std::time::Instant, timeout: Duration) -> bool {
        match self.last {
            Some((b, t)) if b == bytes => now.duration_since(t) >= timeout,
            _ => {
                self.last = Some((bytes, now));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn backoff_doubles_and_caps() {
        let s = ReconnectSettings { enabled: true, max_retries: 6, base_delay_s: 2, max_delay_s: 20, stall_timeout_s: 15 };
        let mut b = Backoff::new(&s);
        let d: Vec<u64> = std::iter::from_fn(|| b.next_delay()).map(|d| d.as_secs()).collect();
        assert_eq!(d, vec![2, 4, 8, 16, 20, 20]);
        assert_eq!(b.progress(), "6/6");
        assert!(b.next_delay().is_none(), "retries used up");
        b.reset();
        assert_eq!(b.next_delay(), Some(Duration::from_secs(2)));
    }

    #[test]
    fn unlimited_backoff_never_overflows() {
        let s = ReconnectSettings { max_retries: 0, base_delay_s: 5, max_delay_s: 300, ..Default::default() };
        let mut b = Backoff::new(&s);
        for _ in 0..100 {
            assert!(b.next_delay().unwrap() <= Duration::from_secs(300));
        }
        assert_eq!(b.progress(), "100");
    }

    #[test]
    fn sanitize_orders_delays() {
        let mut s = ReconnectSettings { base_delay_s: 0, max_delay_s: 0, stall_timeout_s: 1, ..Default::default() };
        s.sanitize();
        assert_eq!((s.base_delay_s, s.max_delay_s, s.stall_timeout_s), (1, 1, 5));
    }

    #[test]
    fn stall_watch() {
        let mut w = StallWatch::default();
        let t0 = Instant::now();
        let to = Duration::from_secs(10);
        assert!(!w.stalled(100, t0, to));
        assert!(!w.stalled(100, t0 + Duration::from_secs(5), to));
        assert!(!w.stalled(200, t0 + Duration::from_secs(9), to), "moved");
        assert!(!w.stalled(200, t0 + Duration::from_secs(18), to));
        assert!(w.stalled(200, t0 + Duration::from_secs(19), to));
    }
}
