use std::time::Duration;

/// Time since the computer started, including time spent asleep.
///
/// `std::time::Instant` stops while a Linux computer is suspended, which would
/// make timers run late. The wall clock can jump when it is corrected. This
/// clock does neither.
pub fn now() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid, writable timespec for the whole call.
    let result = unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut time) };
    assert_eq!(result, 0, "the system clock could not be read");
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}
