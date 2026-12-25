# My Timer

A small Linux desktop app that runs several named countdown timers in one window
and sounds an alarm when one finishes.

## Build and run

You need Rust 1.95 or newer and a few system packages:

    sudo apt install build-essential pkg-config libasound2-dev libxkbcommon-x11-0

Then, from this folder:

    cargo run --release

Run the tests with:

    cargo test

## Your saved timers

Timers and alarm settings are saved in `~/.local/share/my-timer/timers.json`.
Delete that file while the app is closed to start fresh.

## Where things are

- `src/main.rs` opens the window.
- `src/app.rs` draws the window and handles the buttons.
- `src/timer.rs` holds the timer logic and its tests.
- `src/alarm.rs` watches for finished timers and plays the alarm.
- `src/store.rs` saves timers and alarm settings between runs.
- `src/clock.rs` reads the system clock that the timers count against.
