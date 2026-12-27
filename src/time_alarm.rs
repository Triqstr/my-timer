//! Alarms that sound at a set time of day.

use std::time::Duration;

use crate::clock;
use crate::store::SavedAlarm;
use crate::timer::first_free_name;

#[derive(Debug)]
pub struct TimeAlarm {
    pub id: u64,
    pub name: String,
    /// From 0 to 23.
    pub hour: u8,
    pub minute: u8,
    /// Sounds every day, instead of once.
    pub daily: bool,
    pub on: bool,
    ringing_until: Duration,
}

impl TimeAlarm {
    pub fn is_ringing(&self, now: Duration) -> bool {
        now < self.ringing_until
    }

    pub fn stop(&mut self) {
        self.ringing_until = Duration::ZERO;
    }

    /// When the alarm's time last came round, in seconds since 1970.
    fn last_time(&self, unix_now: i64) -> i64 {
        let today = self.time_on_day(unix_now, 0);
        if today <= unix_now {
            today
        } else {
            self.time_on_day(unix_now, -1)
        }
    }

    /// When the alarm's time next comes round, in seconds since 1970.
    pub fn next_time(&self, unix_now: i64) -> i64 {
        let today = self.time_on_day(unix_now, 0);
        if today > unix_now {
            today
        } else {
            self.time_on_day(unix_now, 1)
        }
    }

    fn time_on_day(&self, unix_now: i64, days_later: i32) -> i64 {
        let today = clock::local_time(unix_now);
        let day = today.day + days_later;
        clock::unix_at(today.year, today.month, day, self.hour, self.minute)
    }
}

#[derive(Debug, Default)]
pub struct TimeAlarms {
    pub list: Vec<TimeAlarm>,
    last_id: u64,
    last_check: Option<i64>,
}

impl TimeAlarms {
    pub fn from_saved(saved: &[SavedAlarm]) -> Self {
        let mut alarms = Self::default();
        for alarm in saved {
            alarms.add(
                &alarm.name,
                alarm.hour.min(23),
                alarm.minute.min(59),
                alarm.daily,
            );
            alarms.list.last_mut().unwrap().on = alarm.on;
        }
        alarms
    }

    pub fn to_saved(&self) -> Vec<SavedAlarm> {
        self.list
            .iter()
            .map(|alarm| SavedAlarm {
                name: alarm.name.clone(),
                hour: alarm.hour,
                minute: alarm.minute,
                daily: alarm.daily,
                on: alarm.on,
            })
            .collect()
    }

    /// Adds an alarm that is switched on. A blank name becomes "Alarm 1",
    /// "Alarm 2" and so on.
    pub fn add(&mut self, name: &str, hour: u8, minute: u8, daily: bool) {
        self.last_id += 1;
        let name = match name.trim() {
            "" => first_free_name("Alarm", self.list.iter().map(|alarm| &*alarm.name)),
            name => name.to_owned(),
        };
        self.list.push(TimeAlarm {
            id: self.last_id,
            name,
            hour,
            minute,
            daily,
            on: true,
            ringing_until: Duration::ZERO,
        });
    }

    pub fn remove(&mut self, id: u64) {
        self.list.retain(|alarm| alarm.id != id);
    }

    /// Sounds every alarm whose time has come since the last check, for
    /// `length`. An alarm that came due while the computer was asleep sounds
    /// after it wakes. Returns whether any alarm started.
    pub fn ring_due(&mut self, unix_now: i64, now: Duration, length: Duration) -> bool {
        let last_check = self.last_check.replace(unix_now).unwrap_or(unix_now);
        let mut any = false;
        // Alarms are set to the minute, so once a second is often enough.
        if last_check < unix_now {
            for alarm in self.list.iter_mut().filter(|alarm| alarm.on) {
                if alarm.last_time(unix_now) > last_check {
                    alarm.ringing_until = now.saturating_add(length);
                    alarm.on = alarm.daily;
                    any = true;
                }
            }
        }
        any
    }

    pub fn any_ringing(&self, now: Duration) -> bool {
        self.list.iter().any(|alarm| alarm.is_ringing(now))
    }
}

/// Shows the wait until an alarm, such as `in 8 h 5 min`.
pub fn format_wait(seconds: i64) -> String {
    let minutes = (seconds + 59) / 60;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("in {minutes} min"),
        (hours, 0) => format!("in {hours} h"),
        (hours, minutes) => format!("in {hours} h {minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LENGTH: Duration = Duration::from_secs(30);
    const NOW: Duration = Duration::from_secs(1000);

    /// A time on December `day`, 2026.
    fn at(day: i32, hour: u8, minute: u8) -> i64 {
        clock::unix_at(2026, 12, day, hour, minute)
    }

    fn one_alarm(daily: bool, checked_at: i64) -> TimeAlarms {
        let mut alarms = TimeAlarms::default();
        alarms.add("Wake up", 7, 0, daily);
        assert!(!alarms.ring_due(checked_at, NOW, LENGTH));
        alarms
    }

    #[test]
    fn a_single_alarm_sounds_once_and_switches_off() {
        let mut alarms = one_alarm(false, at(27, 6, 0));
        assert!(!alarms.ring_due(at(27, 7, 0) - 1, NOW, LENGTH));
        assert!(alarms.ring_due(at(27, 7, 0), NOW, LENGTH));
        assert!(alarms.any_ringing(NOW));
        assert!(!alarms.any_ringing(NOW + LENGTH));
        assert!(!alarms.list[0].on);
        assert!(!alarms.ring_due(at(27, 7, 0) + 1, NOW, LENGTH));
        assert!(!alarms.ring_due(at(28, 7, 0), NOW, LENGTH));
    }

    #[test]
    fn a_daily_alarm_sounds_again_the_next_day() {
        let mut alarms = one_alarm(true, at(27, 6, 0));
        assert!(alarms.ring_due(at(27, 7, 0), NOW, LENGTH));
        alarms.list[0].stop();
        assert!(!alarms.any_ringing(NOW));
        assert!(!alarms.ring_due(at(27, 23, 0), NOW, LENGTH));
        assert!(alarms.ring_due(at(28, 7, 0), NOW, LENGTH));
    }

    #[test]
    fn a_time_already_past_today_waits_for_tomorrow() {
        let mut alarms = one_alarm(false, at(27, 7, 0) + 20);
        assert_eq!(alarms.list[0].next_time(at(27, 7, 0) + 20), at(28, 7, 0));
        assert!(!alarms.ring_due(at(27, 7, 1), NOW, LENGTH));
        assert!(alarms.ring_due(at(28, 7, 0), NOW, LENGTH));
    }

    #[test]
    fn an_alarm_missed_while_asleep_sounds_on_waking() {
        // From December 31 to January 1, so that the month changes too.
        let mut alarms = one_alarm(false, at(31, 23, 0));
        assert!(alarms.ring_due(at(32, 7, 45), NOW, LENGTH));
    }

    #[test]
    fn an_alarm_that_is_off_stays_quiet() {
        let mut alarms = one_alarm(true, at(27, 6, 0));
        alarms.list[0].on = false;
        assert!(!alarms.ring_due(at(27, 7, 0), NOW, LENGTH));
        alarms.list[0].on = true;
        assert!(!alarms.ring_due(at(27, 7, 0) + 1, NOW, LENGTH));
    }

    #[test]
    fn saved_alarms_come_back() {
        let mut alarms = one_alarm(true, at(27, 6, 0));
        alarms.add("", 23, 59, false);
        alarms.list[1].on = false;
        assert_eq!(alarms.list[1].name, "Alarm 1");
        let saved = alarms.to_saved();
        assert_eq!(TimeAlarms::from_saved(&saved).to_saved(), saved);
    }

    #[test]
    fn formats_waits() {
        assert_eq!(format_wait(1), "in 1 min");
        assert_eq!(format_wait(3600), "in 1 h");
        assert_eq!(format_wait(8 * 3600 + 299), "in 8 h 5 min");
    }
}
