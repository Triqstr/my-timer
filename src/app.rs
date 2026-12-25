use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use eframe::egui::{
    self, Align, Button, CentralPanel, CollapsingHeader, Color32, DragValue, Frame, Layout, Margin,
    ProgressBar, RichText, ScrollArea, Slider, Stroke, TextEdit, Theme, ThemePreference, Ui,
    Visuals,
};

use crate::alarm::{self, Shared};
use crate::clock;
use crate::stopwatch::{Stopwatch, format_elapsed};
use crate::store::{self, Saved, ThemeChoice};
use crate::system_theme;
use crate::timer::{State, Timer, Timers, format_time};

const REDRAW_EVERY: Duration = Duration::from_millis(100);
const SAVE_EVERY: Duration = Duration::from_secs(1);
const MAX_ALARM_SECONDS: u64 = 3600;
/// How long opening the window may wait to learn the system theme.
const THEME_WAIT: Duration = Duration::from_millis(300);
const TEST_LENGTH: Duration = Duration::from_secs(2);

pub struct App {
    shared: Arc<Mutex<Shared>>,
    new_name: String,
    hours: u64,
    minutes: u64,
    seconds: u64,
    stopwatch: Stopwatch,
    theme: ThemeChoice,
    was_focused: bool,
    /// What the file on disk holds.
    saved: Saved,
    last_save: Duration,
    storage_error: Option<String>,
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        let (saved, storage_error) = match store::path().map(|path| store::load(&path)) {
            Some(Ok(saved)) => (saved, None),
            Some(Err(error)) => (Saved::default(), Some(error)),
            None => (Saved::default(), None),
        };
        let mut settings = saved.alarm;
        settings.volume = settings.volume.min(100);
        settings.seconds = settings.seconds.clamp(1, MAX_ALARM_SECONDS);
        let shared = Arc::new(Mutex::new(Shared {
            timers: Timers::from_saved(&saved.timers),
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
            new_name: String::new(),
            hours: 0,
            minutes: 5,
            seconds: 0,
            stopwatch: Stopwatch::default(),
            theme: saved.theme,
            was_focused: true,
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
                ui.add(
                    DragValue::new(&mut shared.settings.seconds)
                        .range(1..=MAX_ALARM_SECONDS)
                        .speed(0.5)
                        .suffix(" sec"),
                )
                .on_hover_text("Click to type, or drag left and right");
                ui.weak("unless you stop it");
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
        let name = ui.add(
            TextEdit::singleline(&mut self.new_name)
                .hint_text("Timer name")
                .margin(Margin::symmetric(8, 6))
                .desired_width(f32::INFINITY),
        );
        let enter = name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            // Large numbers are allowed, so 90 minutes can be typed as it is.
            for (value, unit) in [
                (&mut self.hours, " h"),
                (&mut self.minutes, " min"),
                (&mut self.seconds, " sec"),
            ] {
                ui.add(DragValue::new(value).range(0..=999).speed(0.1).suffix(unit))
                    .on_hover_text("Click to type, or drag left and right");
            }
            let length = Duration::from_secs(self.hours * 3600 + self.minutes * 60 + self.seconds);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let add = ui
                    .add_enabled(!length.is_zero(), Button::new("Add timer"))
                    .on_disabled_hover_text("Set a time first");
                if (add.clicked() || enter) && !length.is_zero() {
                    shared.timers.add(&self.new_name, length);
                    self.new_name.clear();
                    name.request_focus();
                }
            });
        });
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
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let shared = self.shared.clone();
        let mut shared = shared.lock().unwrap();
        let now = clock::now();

        // The system theme may have been changed while another window was in use.
        let focused = ui.input(|i| i.focused);
        if focused && !self.was_focused {
            follow_system_theme(ui.ctx());
        }
        self.was_focused = focused;

        CentralPanel::default().show(ui, |ui| {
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

            if shared.timers.list.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.weak("No timers yet. Name one, set its time and add it.");
                });
            }
            let mut removed = None;
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for timer in &mut shared.timers.list {
                    ui.push_id(timer.id, |ui| {
                        if timer_card(ui, timer, now) {
                            removed = Some(timer.id);
                        }
                    });
                }
            });
            if let Some(id) = removed {
                shared.timers.remove(id);
            }
        });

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

/// Draws one timer. Returns whether it should be removed.
fn timer_card(ui: &mut Ui, timer: &mut Timer, now: Duration) -> bool {
    let ringing = timer.is_ringing(now);
    let mut frame = Frame::group(ui.style()).inner_margin(12);
    if ringing {
        // The thicker border takes one point from the margin, so nothing moves.
        frame = frame
            .inner_margin(11)
            .stroke(Stroke::new(2.0, ui.visuals().warn_fg_color));
    }
    let mut delete = false;
    frame.show(ui, |ui| {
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
