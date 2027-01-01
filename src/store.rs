//! Keeps timers and alarm settings in a file between runs.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, io};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub theme: ThemeChoice,
    pub alarm: AlarmSettings,
    pub timers: Vec<SavedTimer>,
    pub time_alarms: Vec<SavedAlarm>,
    pub use_24_hours: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlarmSettings {
    /// From 0 to 100.
    pub volume: u8,
    pub seconds: u64,
    /// Keep sounding until stopped, however long that takes.
    pub until_stopped: bool,
}

impl AlarmSettings {
    pub fn length(&self) -> Duration {
        if self.until_stopped {
            Duration::MAX
        } else {
            Duration::from_secs(self.seconds)
        }
    }
}

impl Default for AlarmSettings {
    fn default() -> Self {
        Self {
            volume: 70,
            seconds: 30,
            until_stopped: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTimer {
    pub name: String,
    pub seconds: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedAlarm {
    pub name: String,
    pub hour: u8,
    pub minute: u8,
    pub daily: bool,
    pub on: bool,
}

/// Usually `~/.local/share/wards-timer/timers.json`.
pub fn path() -> Option<PathBuf> {
    let data = match env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir,
        _ => PathBuf::from(env::var_os("HOME")?).join(".local/share"),
    };
    Some(data.join("wards-timer/timers.json"))
}

/// Where the app kept its file when it was called My Timer.
fn old_path(path: &Path) -> Option<PathBuf> {
    let data = path.parent()?.parent()?;
    Some(data.join("my-timer/timers.json"))
}

/// Like `load`, but uses the file from the app's old name until there is a new one.
pub fn load_or_old(path: &Path) -> Result<Saved, String> {
    match old_path(path) {
        Some(old) if !path.exists() && old.exists() => load(&old),
        _ => load(path),
    }
}

/// Returns what was saved, or the defaults if nothing has been saved yet.
///
/// A file that cannot be understood is renamed, so that the next save does not
/// destroy it.
pub fn load(path: &Path) -> Result<Saved, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Saved::default()),
        Err(error) => return Err(set_aside(path, &error.to_string())),
    };
    serde_json::from_str(&text).map_err(|error| set_aside(path, &error.to_string()))
}

fn set_aside(path: &Path, reason: &str) -> String {
    let aside = path.with_extension("json.unreadable");
    match fs::rename(path, &aside) {
        Ok(()) => format!(
            "Your saved timers could not be read ({reason}). The file was kept as {}.",
            aside.display()
        ),
        Err(_) => format!("Your saved timers could not be read ({reason})."),
    }
}

/// Writes a new file and then swaps it in, so a crash cannot leave half a file.
pub fn save(path: &Path, saved: &Saved) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("json.new");
    fs::write(&new, serde_json::to_string_pretty(saved)?)?;
    fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty folder that is deleted at the end of the test.
    struct TestFolder(PathBuf);

    impl TestFolder {
        fn new(name: &str) -> Self {
            let folder = env::temp_dir().join(format!("wards-timer-{}-{name}", std::process::id()));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn file(&self) -> PathBuf {
            self.0.join("data/timers.json")
        }
    }

    impl Drop for TestFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn nothing_saved_gives_the_defaults() {
        let folder = TestFolder::new("empty");
        assert_eq!(load(&folder.file()), Ok(Saved::default()));
    }

    #[test]
    fn saved_data_comes_back() {
        let folder = TestFolder::new("round-trip");
        let saved = Saved {
            theme: ThemeChoice::Light,
            alarm: AlarmSettings {
                volume: 35,
                seconds: 90,
                until_stopped: true,
            },
            timers: vec![SavedTimer {
                name: "Café \"rice\"".to_owned(),
                seconds: 600,
            }],
            time_alarms: vec![SavedAlarm {
                name: "Wake up".to_owned(),
                hour: 7,
                minute: 30,
                daily: true,
                on: true,
            }],
            use_24_hours: true,
        };
        save(&folder.file(), &Saved::default()).unwrap();
        save(&folder.file(), &saved).unwrap();
        assert_eq!(load(&folder.file()), Ok(saved));
    }

    #[test]
    fn files_from_before_themes_still_load() {
        let folder = TestFolder::new("older");
        save(&folder.file(), &Saved::default()).unwrap();
        let older = r#"{"alarm":{"volume":20,"seconds":3},"timers":[{"name":"Tea","seconds":2}]}"#;
        fs::write(folder.file(), older).unwrap();
        let loaded = load(&folder.file()).unwrap();
        assert_eq!(loaded.theme, ThemeChoice::System);
        assert_eq!(loaded.alarm.volume, 20);
        assert_eq!(loaded.alarm.length(), Duration::from_secs(3));
        assert_eq!(loaded.timers.len(), 1);
    }

    #[test]
    fn timers_from_the_old_name_are_used_until_there_is_a_new_file() {
        let folder = TestFolder::new("old-name");
        let new = folder.0.join("wards-timer/timers.json");
        let old = folder.0.join("my-timer/timers.json");
        let with_volume = |volume| {
            let mut saved = Saved::default();
            saved.alarm.volume = volume;
            saved
        };
        assert_eq!(load_or_old(&new), Ok(Saved::default()));
        save(&old, &with_volume(11)).unwrap();
        assert_eq!(load_or_old(&new), Ok(with_volume(11)));
        save(&new, &with_volume(22)).unwrap();
        assert_eq!(load_or_old(&new), Ok(with_volume(22)));
        assert_eq!(load(&old), Ok(with_volume(11)));
    }

    #[test]
    fn a_damaged_file_is_reported_and_kept() {
        let folder = TestFolder::new("damaged");
        save(&folder.file(), &Saved::default()).unwrap();
        fs::write(folder.file(), "{ not json").unwrap();
        assert!(load(&folder.file()).is_err());
        save(&folder.file(), &Saved::default()).unwrap();
        let aside = folder.file().with_extension("json.unreadable");
        assert_eq!(fs::read_to_string(aside).unwrap(), "{ not json");
    }
}
