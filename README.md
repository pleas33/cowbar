# moo

A waybar-style bar for Windows 11. It replaces the taskbar with a flat, themeable strip
with open-program icons, now-playing controls, system stats, a launcher and script modules.

> **Heads up:** moo sets the Windows taskbar to auto-hide while it runs and puts the
> original setting back when it exits. A small watchdog process restores it even if moo
> is force-killed. If the taskbar is ever stuck hidden, turn off
> *Settings > Personalization > Taskbar > Taskbar behaviors > Automatically hide the taskbar*.

## Features

- Open programs as icons: click to focus, right-click for *Switch to / Close window / End process*,
  hover for a live window preview
- Now playing (Spotify, browsers, anything with Windows media controls) with prev / play / next
- Clock, CPU, RAM and volume modules
- Launcher menu: searchable app list (Start Menu shortcuts and Steam games), theme picker, power buttons
- `Win+Space` opens the launcher
- Hot-reloading `config.toml`; a bad config keeps the last good one and shows a red pill
- Script modules: show the output of any command as a pill
- Themes: catppuccin-mocha, catppuccin-latte, gruvbox, nord, tokyo-night

## Build

You need Rust and the Visual Studio Build Tools ("Desktop development with C++").

```
cargo build --release
```

Run `target\release\moo.exe`. To start it at login, put a shortcut to it in `shell:startup`.

## Configure

The first run creates `%APPDATA%\moo\config.toml`, fully commented. Right-click the
launcher button and choose *Edit config*. Save the file and the bar updates.

```toml
theme = "nord"

[clock]
time_format = "%H:%M"

[custom.weather]
exec = "curl -s wttr.in?format=3"
interval = "10m"
on_click = "start https://wttr.in"
```

## Notes

- Windows 11 only, primary monitor only for now.
- `Win+Space` uses a low-level keyboard hook, which some anti-cheat software dislikes.
  Set `win_space = false` under `[launcher]` to turn it off.
- *End process* kills the window's whole process. File Explorer windows get a normal close instead.
