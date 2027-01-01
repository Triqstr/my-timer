# Ward's Timer

A small Linux desktop app that runs several named countdown timers in one window
and sounds an alarm when one finishes. It also has
a digital clock, alarms that sound at a set time of day, and a stopwatch.

## Build and run

You need Rust 1.95 or newer and a few system packages:

    sudo apt install build-essential pkg-config libasound2-dev libxkbcommon-x11-0

Then, from this folder:

    cargo run --release

Run the tests with:

    cargo test

## Build the .deb package

Install the packaging tool once:

    cargo install cargo-deb --locked

Then, from this folder:

    cargo deb --locked

The package appears in `target/debian`.

## Your saved timers

Timers, alarms and settings are saved in `~/.local/share/wards-timer/timers.json`.
Delete that file while the app is closed to start fresh.

This app used to be called My Timer. If the file above does not exist yet, timers
saved under the old name, in `~/.local/share/my-timer/timers.json`, are loaded
instead. The old file is left where it is.

## Where things are

- `src/main.rs` opens the window.
- `src/app.rs` draws the window and handles the buttons.
- `src/timer.rs` holds the timer logic and its tests.
- `src/alarm.rs` watches for timers and alarms that are due and plays the sound.
- `src/stopwatch.rs` holds the stopwatch logic.
- `src/system_theme.rs` finds out whether the desktop uses a light or dark theme.
- `src/store.rs` saves timers and settings between runs.
- `assets` holds the icon and the app menu entry.
- `src/time_alarm.rs` holds the alarms that sound at a set time of day.
- `src/clock.rs` reads the system clock and works out local time.

## License

Ward's Timer is released under the [MIT License](LICENSE).
