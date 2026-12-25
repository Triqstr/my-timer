use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{
    self, Align, Button, CentralPanel, Color32, DragValue, Frame, Layout, Margin, ProgressBar,
    RichText, ScrollArea, Stroke, TextEdit, Theme, Ui, Visuals,
};

use crate::alarm::{self, Shared};
use crate::clock;
use crate::timer::{State, Timer, format_time};

const REDRAW_EVERY: Duration = Duration::from_millis(100);

pub struct App {
    shared: Arc<Mutex<Shared>>,
    new_name: String,
    hours: u64,
    minutes: u64,
    seconds: u64,
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        alarm::spawn(shared.clone(), ctx.clone());
        ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            for font in style.text_styles.values_mut() {
                font.size *= 1.15;
            }
        });
        ctx.set_visuals_of(Theme::Dark, soft_dark());
        Self {
            shared,
            new_name: String::new(),
            hours: 0,
            minutes: 5,
            seconds: 0,
        }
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

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let shared = self.shared.clone();
        let mut shared = shared.lock().unwrap();
        let now = clock::now();

        CentralPanel::default().show(ui, |ui| {
            self.add_form(ui, &mut shared);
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

        if shared.timers.any_running() {
            ui.ctx().request_repaint_after(REDRAW_EVERY);
        }
    }
}

/// Draws one timer. Returns whether its Delete button was clicked.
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
            let can_reset = timer.state() != State::Ready;
            if ui.add_enabled(can_reset, Button::new("Reset")).clicked() {
                timer.reset();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                delete = ui.button("Delete").clicked();
            });
        });
    });
    delete
}
