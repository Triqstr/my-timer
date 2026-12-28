use std::f32::consts::TAU;
use std::num::NonZero;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use eframe::egui::{self, ViewportCommand, ViewportId};
use rodio::buffer::SamplesBuffer;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};

use crate::clock;
use crate::store::AlarmSettings;
use crate::time_alarm::TimeAlarms;
use crate::timer::Timers;

const CHECK_EVERY: Duration = Duration::from_millis(50);
const SAMPLE_RATE: u32 = 44_100;

/// What the window and the alarm thread both use.
#[derive(Default)]
pub struct Shared {
    pub timers: Timers,
    pub time_alarms: TimeAlarms,
    pub settings: AlarmSettings,
    /// The alarm also sounds until this time, so its volume can be tried out.
    pub test_until: Duration,
    /// Why the last alarm could not be heard, if it could not.
    pub sound_error: Option<String>,
}

/// A sounding alarm. Dropping it stops the sound.
struct Alarm {
    player: Player,
    _sink: MixerDeviceSink,
}

/// Finishes timers, starts alarms that are due and plays the sound on its own thread, because a minimized
/// window may not be redrawn.
pub fn spawn(shared: Arc<Mutex<Shared>>, ctx: egui::Context) {
    thread::spawn(move || {
        // `Some` while an alarm is due. The inner value is `None` if the sound
        // device could not be opened.
        let mut alarm: Option<Option<Alarm>> = None;
        loop {
            let now = clock::now();
            let unix_now = clock::unix_now().as_secs() as i64;
            let (went_off, ringing, volume) = {
                let mut shared = shared.lock().unwrap();
                let length = shared.settings.length();
                let finished = shared.timers.finish_due(now, length);
                let started = shared.time_alarms.ring_due(unix_now, now, length);
                (
                    finished || started,
                    shared.timers.any_ringing(now)
                        || shared.time_alarms.any_ringing(now)
                        || now < shared.test_until,
                    loudness(shared.settings.volume),
                )
            };
            if ringing && alarm.is_none() {
                let (playing, error) = match play(volume) {
                    Ok(playing) => (Some(playing), None),
                    Err(error) => (None, Some(error.to_string())),
                };
                shared.lock().unwrap().sound_error = error;
                alarm = Some(playing);
                ctx.request_repaint();
            } else if !ringing && alarm.is_some() {
                alarm = None;
                ctx.request_repaint();
            }
            if let Some(Some(alarm)) = &alarm {
                alarm.player.set_volume(volume);
            }
            if went_off {
                bring_to_front(&ctx);
            }
            thread::sleep(CHECK_EVERY);
        }
    });
}

/// Raises the window above the others and gives it the keyboard, even if it was
/// minimized.
fn bring_to_front(ctx: &egui::Context) {
    for command in [ViewportCommand::Minimized(false), ViewportCommand::Focus] {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, command);
    }
    ctx.request_repaint_of(ViewportId::ROOT);
}

/// Turns a volume of 0 to 100 into a gain. Squaring it makes the steps sound
/// more even to the ear.
fn loudness(volume: u8) -> f32 {
    (f32::from(volume) / 100.0).powi(2)
}

fn play(volume: f32) -> Result<Alarm, rodio::DeviceSinkError> {
    let mut sink = DeviceSinkBuilder::open_default_sink()?;
    sink.log_on_drop(false);
    let sound = SamplesBuffer::new(
        NonZero::new(1).unwrap(),
        NonZero::new(SAMPLE_RATE).unwrap(),
        one_second_of_alarm(),
    );
    let player = Player::connect_new(sink.mixer());
    player.set_volume(volume);
    player.append(sound.repeat_infinite());
    Ok(Alarm {
        player,
        _sink: sink,
    })
}

/// Three short beeps, then a rest.
fn one_second_of_alarm() -> Vec<f32> {
    const BEEP: f32 = 0.12;
    const GAP: f32 = 0.08;
    const FADE: f32 = 0.008;
    (0..SAMPLE_RATE)
        .map(|i| {
            let time = i as f32 / SAMPLE_RATE as f32;
            let in_beep = time % (BEEP + GAP);
            if time >= 3.0 * (BEEP + GAP) || in_beep >= BEEP {
                return 0.0;
            }
            // Fading each beep in and out avoids clicks.
            let fade = (in_beep.min(BEEP - in_beep) / FADE).min(1.0);
            let tone = 0.75 * (TAU * 880.0 * time).sin() + 0.25 * (TAU * 1760.0 * time).sin();
            tone * fade
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alarm_is_audible_and_does_not_clip() {
        let samples = one_second_of_alarm();
        let peak = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        assert!(peak > 0.3 && peak <= 1.0, "peak was {peak}");
        assert_eq!(samples.last(), Some(&0.0));
    }

    #[test]
    fn volume_runs_from_silent_to_full() {
        assert_eq!(loudness(0), 0.0);
        assert!(loudness(30) < loudness(70));
        assert_eq!(loudness(100), 1.0);
    }
}
