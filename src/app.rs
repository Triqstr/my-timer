use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use eframe::egui::{
    self, Align, Button, CentralPanel, CollapsingHeader, Color32, DragValue, Frame, Layout, Margin,
    ProgressBar, RichText, ScrollArea, Slider, Stroke, TextEdit, Theme, ThemePreference, Ui,
    ViewportCommand, Visuals, WindowLevel,
};

use crate::alarm::{self, Shared};
use crate::clock::{self, LocalTime};
use crate::stopwatch::{Stopwatch, format_elapsed};
use crate::store::{self, Saved, ThemeChoice};
use crate::system_theme;
use crate::time_alarm::{TimeAlarm, TimeAlarms, format_wait};
use crate::timer::{State, Timer, Timers, format_time};

const REDRAW_EVERY: Duration = Duration::from_millis(100);
const SAVE_EVERY: Duration = Duration::from_secs(1);
const MAX_ALARM_SECONDS: u64 = 3600;
/// How long opening the window may wait to learn the system theme.
const THEME_WAIT: Duration = Duration::from_millis(300);
/// How often to take the focus back while something rings.
const REFOCUS_EVERY: Duration = Duration::from_millis(250);
const TEST_LENGTH: Duration = Duration::from_secs(2);

/// What the form at the top adds.
#[derive(Clone, Copy, PartialEq)]
enum Adding {
    Timer,
    Alarm,
}

pub struct App {
    shared: Arc<Mutex<Shared>>,
    adding: Adding,
    new_name: String,
    hours: u64,
    minutes: u64,
    seconds: u64,
    /// The time in the form for a new alarm.
    alarm_hour: u8,
    alarm_minute: u8,
    use_24_hours: bool,
    stopwatch: Stopwatch,
    theme: ThemeChoice,
    was_focused: bool,
    /// How many timers and alarms were ringing when last drawn.
    ringing: usize,
    /// Whether the window is being held above all others.
    held_in_front: bool,
    /// What the file on disk holds.
    saved: Saved,
    last_save: Duration,
    storage_error: Option<String>,
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        let (saved, storage_error) = match store::path().map(|path| store::load_or_old(&path)) {
            Some(Ok(saved)) => (saved, None),
            Some(Err(error)) => (Saved::default(), Some(error)),
            None => (Saved::default(), None),
        };
        let mut settings = saved.alarm;
        settings.volume = settings.volume.min(100);
        settings.seconds = settings.seconds.clamp(1, MAX_ALARM_SECONDS);
        let shared = Arc::new(Mutex::new(Shared {
            timers: Timers::from_saved(&saved.timers),
            time_alarms: TimeAlarms::from_saved(&saved.time_alarms),
            settings,
            ..Default::default()
        }));
        alarm::spawn(shared.clone(), ctx.clone());
        ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            // Rows start as tall as a button, so their labels line up.
            style.spacing.interact_size.y = 30.0;
            for font in style.text_styles.values_mut() {
                font.size *= 1.15;
            }
        });
        ctx.set_visuals_of(Theme::Dark, soft_dark());
        ctx.set_visuals_of(Theme::Light, soft_light());
        ctx.set_theme(theme_preference(saved.theme));
        // Waiting briefly avoids opening in one theme and flipping to another.
        let _ = follow_system_theme(ctx).recv_timeout(THEME_WAIT);
        Self {
            shared,
            adding: Adding::Timer,
            new_name: String::new(),
            hours: 0,
            minutes: 5,
            seconds: 0,
            alarm_hour: 7,
            alarm_minute: 0,
            use_24_hours: saved.use_24_hours,
            stopwatch: Stopwatch::default(),
            theme: saved.theme,
            was_focused: true,
            ringing: 0,
            held_in_front: false,
            saved,
            last_save: Duration::ZERO,
            storage_error,
        }
    }

    fn settings(&mut self, ui: &mut Ui, shared: &mut Shared, now: Duration) {
        ui.collapsing("Settings", |ui| {
            ui.horizontal(|ui| {
                ui.label("Alarm volume");
                ui.add(Slider::new(&mut shared.settings.volume, 0..=100).suffix("%"));
                if ui.button("Test").clicked() {
                    shared.test_until = now + TEST_LENGTH;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Alarm sounds for");
                let endless = shared.settings.until_stopped;
                ui.add_enabled(
                    !endless,
                    DragValue::new(&mut shared.settings.seconds)
                        .range(1..=MAX_ALARM_SECONDS)
                        .speed(0.5)
                        .suffix(" sec"),
                )
                .on_hover_text("Click to type, or drag left and right");
                ui.checkbox(&mut shared.settings.until_stopped, "Until I stop it");
            });
            ui.horizontal(|ui| {
                ui.label("Theme");
                for (choice, name) in [
                    (ThemeChoice::System, "System"),
                    (ThemeChoice::Light, "Light"),
                    (ThemeChoice::Dark, "Dark"),
                ] {
                    if ui.selectable_value(&mut self.theme, choice, name).clicked() {
                        ui.ctx().set_theme(theme_preference(choice));
                        follow_system_theme(ui.ctx());
                    }
                }
            });
            ui.checkbox(&mut self.use_24_hours, "24-hour clock");
        });
    }

    fn stopwatch(&mut self, ui: &mut Ui, now: Duration) {
        let watch = &mut self.stopwatch;
        let elapsed = watch.elapsed(now);
        let used = !elapsed.is_zero() || watch.is_running();
        // The time stays in view when the section is closed.
        let title = if used {
            format!("Stopwatch  {}", format_elapsed(elapsed))
        } else {
            "Stopwatch".to_owned()
        };
        CollapsingHeader::new(title)
            .id_salt("stopwatch")
            .show(ui, |ui| {
                ui.label(RichText::new(format_elapsed(elapsed)).size(38.0).strong());
                ui.horizontal(|ui| {
                    if watch.is_running() {
                        if ui.button("Pause").clicked() {
                            watch.pause(now);
                        }
                    } else if ui.button(if used { "Resume" } else { "Start" }).clicked() {
                        watch.start(now);
                    }
                    if ui.add_enabled(used, Button::new("Reset")).clicked() {
                        watch.reset();
                    }
                });
            });
    }

    /// Writes the timers and settings to disk if they have changed.
    fn save(&mut self, shared: &Shared) {
        let current = Saved {
            theme: self.theme,
            alarm: shared.settings,
            timers: shared.timers.to_saved(),
            time_alarms: shared.time_alarms.to_saved(),
            use_24_hours: self.use_24_hours,
        };
        if current == self.saved {
            return;
        }
        let result = match store::path() {
            Some(path) => store::save(&path, &current).map_err(|error| error.to_string()),
            None => Err("your home folder is not known".to_owned()),
        };
        self.storage_error = result
            .err()
            .map(|error| format!("Your timers could not be saved: {error}"));
        self.saved = current;
    }

    fn add_form(&mut self, ui: &mut Ui, shared: &mut Shared) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.adding, Adding::Timer, "New timer");
            ui.selectable_value(&mut self.adding, Adding::Alarm, "New alarm");
        });
        let hint = match self.adding {
            Adding::Timer => "Timer name",
            Adding::Alarm => "Alarm name",
        };
        let name = ui.add(
            TextEdit::singleline(&mut self.new_name)
                .hint_text(hint)
                .margin(Margin::symmetric(8, 6))
                .desired_width(f32::INFINITY),
        );
        let enter = name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let mut added = false;
        ui.horizontal(|ui| match self.adding {
            Adding::Timer => {
                // Large numbers are allowed, so 90 minutes can be typed as it is.
                for (value, unit) in [
                    (&mut self.hours, " h"),
                    (&mut self.minutes, " min"),
                    (&mut self.seconds, " sec"),
                ] {
                    ui.add(DragValue::new(value).range(0..=999).speed(0.1).suffix(unit))
                        .on_hover_text("Click to type, or drag left and right");
                }
                let length =
                    Duration::from_secs(self.hours * 3600 + self.minutes * 60 + self.seconds);
                if add_button(ui, "Add timer", !length.is_zero(), enter) {
                    shared.timers.add(&self.new_name, length);
                    added = true;
                }
            }
            Adding::Alarm => {
                time_picker(
                    ui,
                    &mut self.alarm_hour,
                    &mut self.alarm_minute,
                    self.use_24_hours,
                );
                if add_button(ui, "Add alarm", true, enter) {
                    let (hour, minute) = (self.alarm_hour, self.alarm_minute);
                    shared.time_alarms.add(&self.new_name, hour, minute, false);
                    added = true;
                }
            }
        });
        if added {
            self.new_name.clear();
            name.request_focus();
        }
    }
}

/// egui's dark theme is close to black. This one is a medium slate gray.
fn soft_dark() -> Visuals {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(58, 62, 70);
    visuals.window_fill = visuals.panel_fill;
    visuals.extreme_bg_color = Color32::from_rgb(42, 45, 52);
    visuals.weak_text_color = Some(Color32::from_rgb(178, 183, 192));

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_stroke.color = Color32::from_rgb(92, 98, 109);
    widgets.noninteractive.fg_stroke.color = Color32::from_rgb(225, 228, 233);
    for (widget, fill) in [
        (&mut widgets.inactive, Color32::from_rgb(82, 88, 99)),
        (&mut widgets.hovered, Color32::from_rgb(97, 104, 116)),
        (&mut widgets.active, Color32::from_rgb(110, 118, 131)),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.fg_stroke.color = Color32::from_rgb(240, 242, 245);
    }
    visuals.selection.bg_fill = Color32::from_rgb(45, 125, 175);
    visuals
}

/// egui's light theme, with slightly stronger borders and small text.
fn soft_light() -> Visuals {
    let mut visuals = Visuals::light();
    visuals.weak_text_color = Some(Color32::from_rgb(95, 100, 110));
    visuals.widgets.noninteractive.bg_stroke.color = Color32::from_rgb(190, 194, 200);
    visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(40, 43, 48);
    visuals.widgets.inactive.fg_stroke.color = Color32::from_rgb(40, 43, 48);
    visuals.selection.bg_fill = Color32::from_rgb(120, 185, 230);
    visuals
}

impl eframe::App for App {
    /// Holds the window in front, with the focus, for as long as something is
    /// ringing. Unlike `ui`, this also runs while the window is minimized.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let ringing = self.shared.lock().unwrap().any_ringing(clock::now());
        if ringing != self.held_in_front {
            self.held_in_front = ringing;
            let level = if ringing {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            };
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
        }
        if ringing {
            if ctx.input(|i| i.viewport().focused) != Some(true) {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            ctx.request_repaint_after(REFOCUS_EVERY);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let shared = self.shared.clone();
        let mut shared = shared.lock().unwrap();
        let now = clock::now();
        let unix_now = clock::unix_now();
        let unix_seconds = unix_now.as_secs() as i64;
        let local_time = clock::local_time(unix_seconds);

        // The system theme may have been changed while another window was in use.
        let focused = ui.input(|i| i.focused);
        if focused && !self.was_focused {
            follow_system_theme(ui.ctx());
        }
        self.was_focused = focused;

        CentralPanel::default().show(ui, |ui| {
            clock_face(ui, local_time, self.use_24_hours);
            self.add_form(ui, &mut shared);
            self.settings(ui, &mut shared, now);
            self.stopwatch(ui, now);
            if let Some(error) = &self.storage_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if let Some(error) = &shared.sound_error {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("The alarm sound could not be played: {error}"),
                );
            }
            ui.separator();

            if shared.timers.list.is_empty() && shared.time_alarms.list.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.weak("No timers or alarms yet. Name one, set its time and add it.");
                });
            }
            let timers_ringing = shared.timers.list.iter().filter(|t| t.is_ringing(now));
            let alarms_ringing = shared.time_alarms.list.iter().filter(|a| a.is_ringing(now));
            let ringing = timers_ringing.count() + alarms_ringing.count();
            // Bring the Stop alarm button into view when something starts to ring.
            let scroll_to_ringing = ringing > self.ringing;
            self.ringing = ringing;

            let mut removed_timer = None;
            let mut removed_alarm = None;
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for timer in &mut shared.timers.list {
                    let card = ui.push_id(("timer", timer.id), |ui| {
                        if timer_card(ui, timer, now) {
                            removed_timer = Some(timer.id);
                        }
                    });
                    if scroll_to_ringing && timer.is_ringing(now) {
                        card.response.scroll_to_me(None);
                    }
                }
                for alarm in &mut shared.time_alarms.list {
                    let card = ui.push_id(("alarm", alarm.id), |ui| {
                        if alarm_card(ui, alarm, now, unix_seconds, self.use_24_hours) {
                            removed_alarm = Some(alarm.id);
                        }
                    });
                    if scroll_to_ringing && alarm.is_ringing(now) {
                        card.response.scroll_to_me(None);
                    }
                }
            });
            if let Some(id) = removed_timer {
                shared.timers.remove(id);
            }
            if let Some(id) = removed_alarm {
                shared.time_alarms.remove(id);
            }
        });

        // Redraw when the clock's second changes.
        let into_second = Duration::from_nanos(unix_now.subsec_nanos().into());
        ui.ctx()
            .request_repaint_after(Duration::from_secs(1) - into_second);

        // Saving at most once a second avoids a write for every key press.
        if now.saturating_sub(self.last_save) >= SAVE_EVERY {
            self.save(&shared);
            self.last_save = now;
        } else {
            ui.ctx().request_repaint_after(SAVE_EVERY);
        }
        if shared.timers.any_running() || self.stopwatch.is_running() {
            ui.ctx().request_repaint_after(REDRAW_EVERY);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let shared = self.shared.clone();
        self.save(&shared.lock().unwrap());
    }
}

fn theme_preference(choice: ThemeChoice) -> ThemePreference {
    match choice {
        ThemeChoice::System => ThemePreference::System,
        ThemeChoice::Light => ThemePreference::Light,
        ThemeChoice::Dark => ThemePreference::Dark,
    }
}

/// Looks up the system theme on another thread and applies it. The receiver
/// hears back once that is done.
fn follow_system_theme(ctx: &egui::Context) -> mpsc::Receiver<()> {
    let (done, receiver) = mpsc::channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        if let Some(theme) = system_theme::detect() {
            ctx.options_mut(|options| options.fallback_theme = theme);
            ctx.request_repaint();
        }
        let _ = done.send(());
    });
    receiver
}

/// Draws the form's button at the right. Returns whether to add, either because
/// it was clicked or because Enter was pressed in the name box.
fn add_button(ui: &mut Ui, text: &str, enabled: bool, enter: bool) -> bool {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let button = ui
            .add_enabled(enabled, Button::new(text))
            .on_disabled_hover_text("Set a time first");
        button.clicked() || (enter && enabled)
    })
    .inner
}

fn clock_face(ui: &mut Ui, time: LocalTime, use_24_hours: bool) {
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let text = clock::format_clock(time, use_24_hours);
        ui.label(RichText::new(text).size(46.0).strong());
        ui.weak(clock::format_date(time));
    });
    ui.add_space(4.0);
}

/// Lets the user pick a time of day.
fn time_picker(ui: &mut Ui, hour: &mut u8, minute: &mut u8, use_24_hours: bool) {
    let hint = "Click to type, or drag left and right";
    if use_24_hours {
        ui.add(DragValue::new(hour).range(0..=23).speed(0.1))
            .on_hover_text(hint);
    } else {
        let mut hour_shown = (*hour + 11) % 12 + 1;
        let picked = ui
            .add(DragValue::new(&mut hour_shown).range(1..=12).speed(0.1))
            .on_hover_text(hint);
        if picked.changed() {
            *hour = *hour / 12 * 12 + hour_shown % 12;
        }
    }
    ui.label(":");
    ui.add(
        DragValue::new(minute)
            .range(0..=59)
            .speed(0.2)
            .custom_formatter(|minute, _| format!("{minute:02}")),
    )
    .on_hover_text(hint);
    if !use_24_hours {
        for (half, name) in [(0, "AM"), (1, "PM")] {
            if ui.selectable_label(*hour / 12 == half, name).clicked() {
                *hour = *hour % 12 + half * 12;
            }
        }
    }
}

fn card_frame(ui: &Ui, ringing: bool) -> Frame {
    let frame = Frame::group(ui.style());
    if ringing {
        // The thicker border takes one point from the margin, so nothing moves.
        frame
            .inner_margin(11)
            .stroke(Stroke::new(2.0, ui.visuals().warn_fg_color))
    } else {
        frame.inner_margin(12)
    }
}

/// Draws one set-time alarm. Returns whether it should be removed.
fn alarm_card(
    ui: &mut Ui,
    alarm: &mut TimeAlarm,
    now: Duration,
    unix_now: i64,
    use_24_hours: bool,
) -> bool {
    let ringing = alarm.is_ringing(now);
    let mut delete = false;
    card_frame(ui, ringing).show(ui, |ui| {
        ui.add(
            TextEdit::singleline(&mut alarm.name)
                .hint_text("Alarm name")
                .frame(Frame::NONE)
                .desired_width(f32::INFINITY),
        )
        .on_hover_text("Click to rename");
        ui.horizontal(|ui| {
            let time = clock::format_time_of_day(alarm.hour, alarm.minute, use_24_hours);
            ui.label(RichText::new(time).size(38.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ringing {
                    ui.colored_label(ui.visuals().warn_fg_color, "Time's up");
                } else if alarm.on {
                    ui.weak(format_wait(alarm.next_time(unix_now) - unix_now));
                } else {
                    ui.weak("Off");
                }
            });
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut alarm.on, "On");
            ui.checkbox(&mut alarm.daily, "Every day");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                delete = ui.button("Delete").clicked();
                // On this side nothing moves under the mouse when it goes away,
                // so a double-click cannot switch the alarm off by accident.
                if ringing && ui.button("Stop alarm").clicked() {
                    alarm.stop();
                }
            });
        });
    });
    delete
}

/// Draws one timer. Returns whether it should be removed.
fn timer_card(ui: &mut Ui, timer: &mut Timer, now: Duration) -> bool {
    let ringing = timer.is_ringing(now);
    let mut delete = false;
    card_frame(ui, ringing).show(ui, |ui| {
        ui.add(
            TextEdit::singleline(&mut timer.name)
                .hint_text("Timer name")
                .frame(Frame::NONE)
                .desired_width(f32::INFINITY),
        )
        .on_hover_text("Click to rename");

        let remaining = timer.remaining(now);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format_time(remaining)).size(38.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let status = match timer.state() {
                    State::Ready => "Ready".to_owned(),
                    State::Running { .. } => format!("of {}", format_time(timer.length())),
                    State::Paused { .. } => "Paused".to_owned(),
                    State::Finished { .. } => "Time's up".to_owned(),
                };
                if ringing {
                    ui.colored_label(ui.visuals().warn_fg_color, status);
                } else {
                    ui.weak(status);
                }
            });
        });
        ui.add(
            ProgressBar::new(remaining.as_secs_f32() / timer.length().as_secs_f32())
                .desired_height(6.0),
        );

        ui.horizontal(|ui| {
            match timer.state() {
                State::Ready => {
                    if ui.button("Start").clicked() {
                        timer.start(now);
                    }
                }
                State::Running { .. } => {
                    if ui.button("Pause").clicked() {
                        timer.pause(now);
                    }
                }
                State::Paused { .. } => {
                    if ui.button("Resume").clicked() {
                        timer.start(now);
                    }
                }
                State::Finished { .. } => {
                    if ringing && ui.button("Stop alarm").clicked() {
                        timer.stop_alarm();
                    }
                }
            }
            let finished = matches!(timer.state(), State::Finished { .. });
            let reset = if finished {
                ui.button("Keep")
                    .on_hover_text("Keep this timer, ready to use again")
            } else {
                ui.add_enabled(timer.state() != State::Ready, Button::new("Reset"))
            };
            if reset.clicked() {
                timer.reset();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let text = if finished { "Discard" } else { "Delete" };
                delete = ui.button(text).clicked();
            });
        });
    });
    delete
}
