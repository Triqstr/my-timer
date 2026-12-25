//! Finds out whether the desktop is set to a light or a dark theme.
//!
//! The window library cannot tell on Linux, and desktops store the choice in
//! different places, so this asks each place in turn.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

use eframe::egui::Theme;
use zbus::zvariant::Value;

/// `None` if the desktop does not say. Can be slow, so call it on its own
/// thread.
pub fn detect() -> Option<Theme> {
    let desktop = env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_lowercase();
    from_portal()
        .or_else(|| from_desktop(&desktop))
        .or_else(|| from_gtk_settings(&read_config("gtk-3.0/settings.ini")?))
}

/// The setting shared by newer desktops, such as KDE Plasma and GNOME.
fn from_portal() -> Option<Theme> {
    let reply = zbus::blocking::Connection::session()
        .ok()?
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "Read",
            &("org.freedesktop.appearance", "color-scheme"),
        )
        .ok()?;
    let body = reply.body();
    from_color_scheme(&body.deserialize::<Value>().ok()?)
}

fn from_color_scheme(value: &Value) -> Option<Theme> {
    match value {
        Value::Value(inner) => from_color_scheme(inner),
        Value::U32(1) => Some(Theme::Dark),
        Value::U32(2) => Some(Theme::Light),
        _ => None,
    }
}

fn from_desktop(desktop: &str) -> Option<Theme> {
    if desktop.contains("xfce") {
        let name = output_of("xfconf-query", &["-c", "xsettings", "-p", "/Net/ThemeName"])?;
        from_theme_name(&name)
    } else if desktop.contains("mate") {
        let name = output_of("gsettings", &["get", "org.mate.interface", "gtk-theme"])?;
        from_theme_name(&name)
    } else if desktop.contains("lxqt") {
        from_lxqt_settings(&read_config("lxqt/lxqt.conf")?)
    } else {
        None
    }
}

fn from_theme_name(name: &str) -> Option<Theme> {
    let name = name.trim().trim_matches(['\'', '"']).to_lowercase();
    if name.is_empty() {
        None
    } else if name.contains("dark") {
        Some(Theme::Dark)
    } else {
        Some(Theme::Light)
    }
}

/// Goes by the window color if one is set, and otherwise by the theme's name.
fn from_lxqt_settings(text: &str) -> Option<Theme> {
    from_color(setting(text, "window_color").unwrap_or_default())
        .or_else(|| from_theme_name(setting(text, "theme")?))
}

fn from_color(color: &str) -> Option<Theme> {
    let digits = color.trim_matches('"').strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    let rgb = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = rgb.to_be_bytes().map(u32::from);
    let brightness = (299 * red + 587 * green + 114 * blue) / 1000;
    Some(if brightness < 128 {
        Theme::Dark
    } else {
        Theme::Light
    })
}

fn from_gtk_settings(text: &str) -> Option<Theme> {
    match setting(text, "gtk-application-prefer-dark-theme") {
        Some("1" | "true") => Some(Theme::Dark),
        _ => from_theme_name(setting(text, "gtk-theme-name")?),
    }
}

/// Finds `key=value` in a settings file.
fn setting<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, value)| value.trim())
}

fn read_config(file: &str) -> Option<String> {
    let folder = match env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(folder) if folder.is_absolute() => folder,
        _ => PathBuf::from(env::var_os("HOME")?).join(".config"),
    };
    fs::read_to_string(folder.join(file)).ok()
}

fn output_of(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_shared_setting() {
        let nested = |number: u32| Value::Value(Box::new(Value::U32(number)));
        assert_eq!(from_color_scheme(&nested(1)), Some(Theme::Dark));
        assert_eq!(from_color_scheme(&nested(2)), Some(Theme::Light));
        assert_eq!(from_color_scheme(&nested(0)), None);
    }

    #[test]
    fn reads_theme_names() {
        assert_eq!(from_theme_name("'Arc-Dark'\n"), Some(Theme::Dark));
        assert_eq!(from_theme_name("Greybird"), Some(Theme::Light));
        assert_eq!(from_theme_name("''"), None);
    }

    #[test]
    fn reads_lxqt_settings() {
        let dark = "[General]\ntheme=ambiance\n[Palette]\nwindow_color=#31363b\n";
        assert_eq!(from_lxqt_settings(dark), Some(Theme::Dark));
        let light = "[Palette]\nwindow_color=\"#efefef\"\n";
        assert_eq!(from_lxqt_settings(light), Some(Theme::Light));
        assert_eq!(
            from_lxqt_settings("[General]\ntheme=KDE-Plasma-dark\n"),
            Some(Theme::Dark)
        );
        assert_eq!(from_lxqt_settings("[General]\n"), None);
    }

    #[test]
    fn reads_gtk_settings() {
        let by_name = "[Settings]\ngtk-theme-name=Adwaita\n";
        assert_eq!(from_gtk_settings(by_name), Some(Theme::Light));
        let preferred = "gtk-theme-name=Adwaita\ngtk-application-prefer-dark-theme=1\n";
        assert_eq!(from_gtk_settings(preferred), Some(Theme::Dark));
    }
}
