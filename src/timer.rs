use std::time::Duration;

use crate::store::SavedTimer;

/// Longest time a timer can be set to: 999 hours, 999 minutes and 999 seconds.
const MAX_SECONDS: u64 = 999 * 3600 + 999 * 60 + 999;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Ready,
    Running { ends_at: Duration },
    Paused { left: Duration },
    Finished { alarm_until: Duration },
}

#[derive(Debug)]
pub struct Timer {
    pub id: u64,
    pub name: String,
    length: Duration,
    state: State,
}

impl Timer {
    pub fn state(&self) -> State {
        self.state
    }

    pub fn length(&self) -> Duration {
        self.length
    }

    pub fn remaining(&self, now: Duration) -> Duration {
        match self.state {
            State::Ready => self.length,
            State::Running { ends_at } => ends_at.saturating_sub(now),
            State::Paused { left } => left,
            State::Finished { .. } => Duration::ZERO,
        }
    }

    /// Starts a ready timer or resumes a paused one.
    pub fn start(&mut self, now: Duration) {
        if matches!(self.state, State::Ready | State::Paused { .. }) {
            self.state = State::Running {
                ends_at: now + self.remaining(now),
            };
        }
    }

    pub fn pause(&mut self, now: Duration) {
        if matches!(self.state, State::Running { .. }) {
            self.state = State::Paused {
                left: self.remaining(now),
            };
        }
    }

    /// Goes back to the full length, not running. Also stops the alarm.
    pub fn reset(&mut self) {
        self.state = State::Ready;
    }

    pub fn stop_alarm(&mut self) {
        if let State::Finished { alarm_until } = &mut self.state {
            *alarm_until = Duration::ZERO;
        }
    }

    pub fn is_ringing(&self, now: Duration) -> bool {
        matches!(self.state, State::Finished { alarm_until } if now < alarm_until)
    }
}

#[derive(Debug, Default)]
pub struct Timers {
    pub list: Vec<Timer>,
    last_id: u64,
}

impl Timers {
    /// Brings back saved timers, all ready to start.
    pub fn from_saved(saved: &[SavedTimer]) -> Self {
        let mut timers = Self::default();
        for timer in saved {
            let seconds = timer.seconds.clamp(1, MAX_SECONDS);
            timers.add(&timer.name, Duration::from_secs(seconds));
        }
        timers
    }

    pub fn to_saved(&self) -> Vec<SavedTimer> {
        self.list
            .iter()
            .map(|timer| SavedTimer {
                name: timer.name.clone(),
                seconds: timer.length.as_secs(),
            })
            .collect()
    }

    /// Adds a timer that is ready to start. A blank name becomes "Timer 1",
    /// "Timer 2" and so on, using the first number that is free.
    pub fn add(&mut self, name: &str, length: Duration) {
        self.last_id += 1;
        let name = match name.trim() {
            "" => first_free_name("Timer", self.list.iter().map(|timer| &*timer.name)),
            name => name.to_owned(),
        };
        self.list.push(Timer {
            id: self.last_id,
            name,
            length,
            state: State::Ready,
        });
    }

    pub fn remove(&mut self, id: u64) {
        self.list.retain(|timer| timer.id != id);
    }

    /// Finishes every running timer whose time is up, and sounds its alarm for
    /// `alarm_length`. Returns whether any finished.
    pub fn finish_due(&mut self, now: Duration, alarm_length: Duration) -> bool {
        let mut any = false;
        for timer in &mut self.list {
            if matches!(timer.state, State::Running { ends_at } if ends_at <= now) {
                // Counted from now, so a timer that ran out while the computer
                // was asleep still sounds its alarm after waking.
                timer.state = State::Finished {
                    alarm_until: now.saturating_add(alarm_length),
                };
                any = true;
            }
        }
        any
    }

    pub fn any_ringing(&self, now: Duration) -> bool {
        self.list.iter().any(|timer| timer.is_ringing(now))
    }

    pub fn any_running(&self) -> bool {
        self.list
            .iter()
            .any(|timer| matches!(timer.state, State::Running { .. }))
    }
}

/// Numbers a kind of thing with the first number that is not taken, such as
/// "Timer 2".
pub fn first_free_name<'a>(kind: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    (1..)
        .map(|number| format!("{kind} {number}"))
        .find(|name| taken.clone().all(|other| other != name))
        .unwrap()
}

/// Shows a time as `5:00` or `1:05:00`. Part seconds round up, so a timer only
/// shows `0:00` once it has finished.
pub fn format_time(time: Duration) -> String {
    let total = time.as_secs() + u64::from(time.subsec_nanos() > 0);
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALARM_LENGTH: Duration = Duration::from_secs(30);

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn one_timer(length: u64) -> Timers {
        let mut timers = Timers::default();
        timers.add("Tea", secs(length));
        timers
    }

    #[test]
    fn counts_down_only_while_running() {
        let mut timers = one_timer(60);
        let timer = &mut timers.list[0];
        assert_eq!(timer.remaining(secs(100)), secs(60));
        timer.start(secs(100));
        assert_eq!(timer.remaining(secs(110)), secs(50));
        timer.pause(secs(110));
        assert_eq!(timer.remaining(secs(500)), secs(50));
        timer.start(secs(500));
        assert_eq!(timer.remaining(secs(520)), secs(30));
    }

    #[test]
    fn starting_twice_does_not_add_time() {
        let mut timers = one_timer(60);
        timers.list[0].start(secs(0));
        timers.list[0].start(secs(20));
        assert_eq!(timers.list[0].remaining(secs(20)), secs(40));
    }

    #[test]
    fn rings_when_time_is_up_then_goes_quiet() {
        let mut timers = one_timer(60);
        timers.list[0].start(secs(0));
        assert!(!timers.finish_due(secs(59), ALARM_LENGTH));
        assert!(!timers.any_ringing(secs(59)));
        assert!(timers.finish_due(secs(60), ALARM_LENGTH));
        assert!(timers.any_ringing(secs(60)));
        assert!(!timers.finish_due(secs(61), ALARM_LENGTH));
        assert!(!timers.any_ringing(secs(60) + ALARM_LENGTH));
        assert_eq!(timers.list[0].remaining(secs(61)), Duration::ZERO);
    }

    #[test]
    fn rings_in_full_after_the_computer_was_asleep() {
        let mut timers = one_timer(60);
        timers.list[0].start(secs(0));
        timers.finish_due(secs(5000), ALARM_LENGTH);
        assert!(timers.any_ringing(secs(5001)));
    }

    #[test]
    fn an_endless_alarm_rings_until_it_is_stopped() {
        let mut timers = one_timer(10);
        timers.list[0].start(secs(0));
        timers.finish_due(secs(10), Duration::MAX);
        assert!(timers.any_ringing(secs(10 * 365 * 24 * 3600)));
        timers.list[0].stop_alarm();
        assert!(!timers.any_ringing(secs(11)));
    }

    #[test]
    fn stopping_one_alarm_leaves_the_other_ringing() {
        let mut timers = one_timer(10);
        timers.add("Eggs", secs(10));
        for timer in &mut timers.list {
            timer.start(secs(0));
        }
        timers.finish_due(secs(10), ALARM_LENGTH);
        timers.list[0].stop_alarm();
        assert!(!timers.list[0].is_ringing(secs(11)));
        assert!(timers.any_ringing(secs(11)));
        timers.list[1].stop_alarm();
        assert!(!timers.any_ringing(secs(11)));
    }

    #[test]
    fn reset_restores_the_full_length_and_stops_the_alarm() {
        let mut timers = one_timer(10);
        timers.list[0].start(secs(0));
        timers.finish_due(secs(10), ALARM_LENGTH);
        timers.list[0].reset();
        assert!(!timers.any_ringing(secs(10)));
        assert_eq!(timers.list[0].remaining(secs(10)), secs(10));
        timers.list[0].start(secs(20));
        assert!(timers.finish_due(secs(30), ALARM_LENGTH));
    }

    #[test]
    fn timers_run_and_are_removed_independently() {
        let mut timers = one_timer(10);
        timers.add("Eggs", secs(20));
        timers.list[1].start(secs(0));
        timers.finish_due(secs(15), ALARM_LENGTH);
        assert_eq!(timers.list[0].state(), State::Ready);
        let first = timers.list[0].id;
        timers.remove(first);
        assert_eq!(timers.list.len(), 1);
        assert_eq!(timers.list[0].name, "Eggs");
        assert!(timers.any_running());
    }

    #[test]
    fn blank_names_are_filled_in() {
        let mut timers = one_timer(10);
        timers.add("  ", secs(10));
        timers.add(" Rice ", secs(10));
        timers.add("", secs(10));
        assert_eq!(timers.list[1].name, "Timer 1");
        assert_eq!(timers.list[2].name, "Rice");
        assert_eq!(timers.list[3].name, "Timer 2");
        timers.remove(timers.list[1].id);
        timers.add("", secs(10));
        assert_eq!(timers.list[3].name, "Timer 1");
    }

    #[test]
    fn saved_timers_come_back_ready_to_start() {
        let mut timers = one_timer(60);
        timers.add("Eggs", secs(20));
        timers.list[0].start(secs(0));
        let saved = timers.to_saved();
        let restored = Timers::from_saved(&saved);
        assert_eq!(restored.to_saved(), saved);
        assert!(!restored.any_running());
        assert_eq!(restored.list[0].remaining(secs(5)), secs(60));
    }

    #[test]
    fn impossible_saved_lengths_are_corrected() {
        let saved = [0, u64::MAX].map(|seconds| SavedTimer {
            name: "Odd".to_owned(),
            seconds,
        });
        let mut timers = Timers::from_saved(&saved);
        assert_eq!(timers.list[0].length(), secs(1));
        timers.list[1].start(secs(1000));
        assert!(timers.any_running());
    }

    #[test]
    fn formats_times() {
        assert_eq!(format_time(Duration::ZERO), "0:00");
        assert_eq!(format_time(Duration::from_millis(100)), "0:01");
        assert_eq!(format_time(secs(300)), "5:00");
        assert_eq!(format_time(secs(3900)), "1:05:00");
    }
}
