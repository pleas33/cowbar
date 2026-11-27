# cowbar

A waybar-style bar for Windows 11. It replaces the taskbar with a flat, themeable strip on every
monitor: open-program icons, now-playing controls, system stats, desktops, a launcher and script
modules.

> **Heads up:** while cowbar runs it hides the Windows taskbar. It puts it back when it exits,
> and a small watchdog process restores it even if cowbar is force-killed. If the taskbar is ever
> stuck hidden, turn off *Settings > Personalization > Taskbar > Taskbar behaviors >
> Automatically hide the taskbar* and restart Explorer (Task Manager > Windows Explorer > Restart).

## Features

- **One bar per monitor**, each sized for its own display scaling
- **Pinned apps** in their own strip at the left, XP quick-launch style. It is the same list as
  Windows' *Pin to taskbar*, so pinning anywhere in Windows pins on cowbar too; right-click a
  running app for *Pin to bar*, or a pin for *Unpin from bar*
- **Open programs** as icons that keep their place: click to focus (again to minimize),
  right-click for *Switch to / Pin to bar / Close window / End process*, hover for a live preview
- **Now playing** (Spotify, browsers, anything with Windows media controls) with prev / play / next,
  and an arrow to pick the audio output device; the `VOL` pill opens the same picker
- **Desktops**: `1 2 +` pills to switch, add and close virtual desktops
- **Show desktop** strip at the far top-right of the bar, like the one on the Windows taskbar
- **Right-click the bar** anywhere empty for Task Manager, the config and Quit
- **Launcher menu**: searchable apps (Start Menu shortcuts and Steam games) *and* Windows settings
  ("mouse", "bluetooth", "wallpaper" ...), pins, theme picker and power buttons
- **Hides behind full-screen apps** (games, F11 video), per monitor
- **Hot-reloading `config.toml`**: a bad config keeps the last good one and shows a red pill
- **Script modules**: show the output of any command as a pill
- **Themes**: catppuccin-mocha, catppuccin-latte, gruvbox, nord, tokyo-night, plus per-colour overrides
- **Hang report**: if the bar's UI ever stops responding for 5 seconds it writes
  `%APPDATA%\cowbar\hang-<time>.txt` with the call stack, so a freeze can be diagnosed

## Hotkeys

| Keys | Action |
|---|---|
| `Win` (tap) | open / close the cowbar menu |
| `Win+Space` | open / close the cowbar menu on the monitor the mouse is on |
| `Win+1` ... `Win+9` | focus the Nth app icon on the bar (again to minimize) |
| `Win+Ctrl+1` ... `Win+Ctrl+9` | go to desktop N |
| `Win+Ctrl+D` | new desktop (Windows' own shortcut; cowbar leaves it alone) |
| `Win+Ctrl+W` | close the desktop you are on (not desktop 1) |

With `block_start` on, the Windows key belongs to cowbar instead of the Windows Start menu.
In the menu, Enter launches the highlighted app; with nothing highlighted it just closes the menu.
Every one of these can be switched off in the config.

## Install

Run `cowbar-setup-<version>.exe`. It installs cowbar for every user, starts it at login, and
silently installs the Start Menu part of [Open-Shell](https://github.com/Open-Shell/Open-Shell-Menu),
configured to do nothing on its own. That is what keeps the Windows 11 Start menu from appearing,
which a program running outside Explorer can't fully do by itself. Uninstalling cowbar removes
Open-Shell again and puts the Windows taskbar back.

To build the installer: install [Inno Setup 6](https://jrsoftware.org/isinfo.php), put
`OpenShellSetup_4_4_198.exe` from Open-Shell's releases in `installer\vendor\`, run
`cargo build --release`, then `iscc installer\cowbar.iss`.

## Build

You need Rust and the Visual Studio Build Tools ("Desktop development with C++").

```
cargo build --release
```

Run `target\release\cowbar.exe`. On first run it asks whether to start with Windows.

Or skip the build: download `cowbar.exe` from the
[latest release](https://github.com/pleas33/cowbar/releases/latest).

## Configure

The first run creates `%APPDATA%\cowbar\config.toml`, fully commented. Right-click the
launcher button and choose *Edit config*. Save the file and the bar updates.

```toml
theme = "nord"

[bar]
hide_taskbar = true        # false: use Windows' own auto-hide instead
hide_in_fullscreen = true
all_monitors = true

[clock]
time_format = "%H:%M"

[custom.weather]
exec = "curl -s wttr.in?format=3"
interval = "10m"
on_click = "start https://wttr.in"
```

## Notes and known limits

- Windows 11 only. Developed on build 26300; the desktop switcher presses Windows' own shortcuts
  (`Win+Ctrl+D` / `Left` / `Right` / `F4`) because there is no public virtual-desktop API.
- The hotkeys use a low-level keyboard hook, which some anti-cheat software dislikes. Set
  `win_space = false` under `[launcher]`, `keys = false` under `[tasks]` and `[workspaces]` to turn
  them off.
- Changing the audio output uses the undocumented `IPolicyConfig` COM interface, the same one every
  audio-switcher tool uses. It could break in a future Windows update.
- *End process* kills the window's whole process. File Explorer windows get a normal close instead.
- Other taskbar or Start-menu replacements (StartAllBack and similar) can fight over the Win key
  and the taskbar. Test with them off first if the Win key misbehaves.
- Full-screen detection looks at the topmost window on each monitor. Exclusive-fullscreen games
  have not been tested.

## License

MIT, see [LICENSE](LICENSE).
