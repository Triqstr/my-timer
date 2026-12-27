use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

/// A date and time as shown on a wall clock here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalTime {
    pub year: i32,
    /// From 1 to 12.
    pub month: i32,
    pub day: i32,
    /// From 0 for Sunday to 6 for Saturday.
    pub weekday: usize,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// The current time, as time passed since the start of 1970 UTC.
pub fn unix_now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// Converts seconds since 1970 to local time.
pub fn local_time(unix: i64) -> LocalTime {
    // SAFETY: `tm` is plain data for which all zeros is valid, and both
    // pointers are valid for the whole call. `tzset` picks up a time zone that
    // changed while the app was open; nothing here changes the environment.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::tzset();
        let result = libc::localtime_r(&unix, &mut tm);
        assert!(!result.is_null(), "the local time could not be worked out");
        tm
    };
    LocalTime {
        year: tm.tm_year + 1900,
        month: tm.tm_mon + 1,
        day: tm.tm_mday,
        weekday: tm.tm_wday as usize,
        hour: tm.tm_hour as u8,
        minute: tm.tm_min as u8,
        second: tm.tm_sec as u8,
    }
}

/// Converts a local time to seconds since 1970. Days past the end of a month,
/// or before its start, carry over into the next or previous month.
pub fn unix_at(year: i32, month: i32, day: i32, hour: u8, minute: u8) -> i64 {
    // SAFETY: `tm` is plain data for which all zeros is valid, and it is valid
    // and writable for the whole call.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = year - 1900;
        tm.tm_mon = month - 1;
        tm.tm_mday = day;
        tm.tm_hour = hour.into();
        tm.tm_min = minute.into();
        // Lets the system decide whether daylight saving time applies.
        tm.tm_isdst = -1;
        libc::mktime(&mut tm)
    }
}

/// Shows a time of day as `7:05 AM`, or `07:05` on a 24-hour clock.
pub fn format_time_of_day(hour: u8, minute: u8, use_24_hours: bool) -> String {
    if use_24_hours {
        return format!("{hour:02}:{minute:02}");
    }
    let (hour, half) = to_12_hours(hour);
    format!("{hour}:{minute:02} {half}")
}

/// Shows a full clock as `7:05:09 AM`, or `07:05:09` on a 24-hour clock.
pub fn format_clock(time: LocalTime, use_24_hours: bool) -> String {
    let LocalTime {
        hour,
        minute,
        second,
        ..
    } = time;
    if use_24_hours {
        return format!("{hour:02}:{minute:02}:{second:02}");
    }
    let (hour, half) = to_12_hours(hour);
    format!("{hour}:{minute:02}:{second:02} {half}")
}

/// Shows a date as `Sunday, December 27`.
pub fn format_date(time: LocalTime) -> String {
    const DAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let month = MONTHS[time.month as usize - 1];
    format!("{}, {month} {}", DAYS[time.weekday], time.day)
}

fn to_12_hours(hour: u8) -> (u8, &'static str) {
    let half = if hour < 12 { "AM" } else { "PM" };
    match hour % 12 {
        0 => (12, half),
        hour => (hour, half),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_times_convert_both_ways() {
        let time = local_time(unix_at(2026, 12, 27, 16, 5) + 9);
        let expected = LocalTime {
            year: 2026,
            month: 12,
            day: 27,
            weekday: 0,
            hour: 16,
            minute: 5,
            second: 9,
        };
        assert_eq!(time, expected);
        assert_eq!(format_date(time), "Sunday, December 27");
        assert_eq!(format_clock(time, false), "4:05:09 PM");
        assert_eq!(format_clock(time, true), "16:05:09");
        // December 32 is January 1.
        let new_year = local_time(unix_at(2026, 12, 32, 0, 0));
        assert_eq!((new_year.year, new_year.month, new_year.day), (2027, 1, 1));
    }

    #[test]
    fn formats_times_of_day() {
        assert_eq!(format_time_of_day(0, 0, false), "12:00 AM");
        assert_eq!(format_time_of_day(7, 5, false), "7:05 AM");
        assert_eq!(format_time_of_day(12, 0, false), "12:00 PM");
        assert_eq!(format_time_of_day(23, 59, false), "11:59 PM");
        assert_eq!(format_time_of_day(7, 5, true), "07:05");
    }
}
