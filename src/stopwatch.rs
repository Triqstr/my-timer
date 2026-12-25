use std::time::Duration;

/// Counts up from zero.
#[derive(Debug, Default)]
pub struct Stopwatch {
    /// Time counted before the last pause.
    counted: Duration,
    running_since: Option<Duration>,
}

impl Stopwatch {
    pub fn elapsed(&self, now: Duration) -> Duration {
        let running = self
            .running_since
            .map_or(Duration::ZERO, |since| now.saturating_sub(since));
        self.counted + running
    }

    pub fn is_running(&self) -> bool {
        self.running_since.is_some()
    }

    pub fn start(&mut self, now: Duration) {
        self.running_since.get_or_insert(now);
    }

    pub fn pause(&mut self, now: Duration) {
        self.counted = self.elapsed(now);
        self.running_since = None;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Shows a time as `0:05.3` or `1:00:05.3`.
pub fn format_elapsed(time: Duration) -> String {
    let total = time.as_secs();
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    let tenths = time.subsec_millis() / 100;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}.{tenths}")
    } else {
        format!("{minutes}:{seconds:02}.{tenths}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn counts_only_while_running() {
        let mut watch = Stopwatch::default();
        assert_eq!(watch.elapsed(secs(50)), Duration::ZERO);
        watch.start(secs(100));
        watch.start(secs(103));
        assert_eq!(watch.elapsed(secs(105)), secs(5));
        watch.pause(secs(110));
        assert_eq!(watch.elapsed(secs(500)), secs(10));
        watch.start(secs(500));
        assert_eq!(watch.elapsed(secs(502)), secs(12));
        watch.reset();
        assert!(!watch.is_running());
        assert_eq!(watch.elapsed(secs(600)), Duration::ZERO);
    }

    #[test]
    fn formats_elapsed_times() {
        assert_eq!(format_elapsed(Duration::ZERO), "0:00.0");
        assert_eq!(format_elapsed(Duration::from_millis(65_390)), "1:05.3");
        assert_eq!(format_elapsed(secs(3605)), "1:00:05.0");
    }
}
