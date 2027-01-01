mod alarm;
mod app;
mod clock;
mod stopwatch;
mod store;
mod system_theme;
mod time_alarm;
mod timer;

use eframe::egui::ViewportBuilder;

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/wards-timer.png"))
        .expect("the built-in icon is a valid PNG");
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_app_id("wards-timer")
            .with_icon(icon)
            .with_inner_size([440.0, 700.0])
            .with_min_inner_size([360.0, 300.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Ward's Timer",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx)))),
    )
}
