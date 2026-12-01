# cowbar

A waybar-style bar for Windows 11. It replaces the taskbar with a flat, themeable strip on every
monitor: open-program icons, now-playing controls, system stats, desktops, a launcher and script
modules.

> **Heads up:** while cowbar runs it hides the Windows taskbar. It puts it back when it exits,
> and a small watchdog process restores it even if cowbar is force-killed. The watchdog also starts
> cowbar again if it crashes, and `%APPDATA%\cowbar\exit-log.txt` says why it closed. If the taskbar is ever
> stuck hidden, turn off *Settings > Personalization > Taskbar > Taskbar behaviors >
> Automatically hide the taskbar* and restart Explorer (Task Manager > Windows Explorer > Restart).

## Features

- **One bar per monitor**, each sized for its own display scaling
- **Pinned apps** in their own strip at the left, XP quick-launch style. It is the same list as
  Windows' *Pin to taskbar*, so pinning anywhere in Windows pins on cowbar too; right-click a
  running app for *Pin to bar*, or a pin for *Unpin from bar*
- **Open programs** as icons that keep their place: click to focus (again to minimize),
  right-click for *Switch to / New tab / New window / Pin to bar / Close window / End process*
  (New tab and New window only where the app supports them), hover for a live preview
- **Calendar and reminders**: click the date for a month calendar. Add reminders (once, daily,
  weekly, monthly, yearly); they pop up under the bar on time with *dismiss* and *snooze*, and
  wait while a full-screen game is in front. Kept in `%APPDATA%\cowbar\reminders.toml`
- **Your phone's calendar**: put a Google or iCloud calendar link in `[calendar] links` and its
  events show in the calendar (Google: calendar settings → *Secret address in iCal format*;
  iPhone: Calendar → (i) → *Public Calendar* → *Share Link*)
- **Settings window**: right-click the bar → *Settings...* for every option with an explanation,
  search, resets, **profiles** (save and switch whole setups, export / import them) and an update check
- **Clock styles**: click the time to cycle 12 h, 12 h + seconds, 24 h, 24 h + seconds
- **CPU styles**: click the CPU pill to cycle percent, speed and a mini graph
- **Attention highlight**: apps that flash for attention (a new message) are highlighted until opened
- **Theme the app icons (beta)** or **letters instead of icons**; pinned apps show their name on hover
- **No Windows Start menu**: a Win tap opens cowbar's menu instead, and every Win shortcut
  (Win+E, Win+Shift+S, ...) still works. Nothing else to install
- **Now playing** (Spotify, browsers, anything with Windows media controls) with prev / play / next,
  and an arrow to pick the audio output device; the `VOL` pill opens the same picker
- **Tray icons** in a drop-down box on the bar. cowbar hosts the notification area itself, so icons
  appear and change instantly; Explorer keeps a copy, so nothing is lost if cowbar exits
- **Network pill**: link type, Wi-Fi signal and live ping; yellow when unstable, red when the
  connection drops. Click it for loss, traffic, a ping graph and a log of recent drops
- **Battery pill** on machines with a battery
- **Volume mixer**: click the volume pill for the main volume plus a slider and mute for every
  app playing sound (Spotify, your game, Discord, ...)
- **Volume keys control the music**: the volume keys (or knob) change only the app that's
  playing, so your game keeps its volume; nothing playing = Windows volume
  (`[volume] keys_media_only = false` turns it off)
- **Windows matches your theme**: other apps' title bars, the accent color and dark/light mode
  follow the cowbar theme (`[bar] match_windows = false` puts your own colors back)
- **Volume and media key pop-up**: cowbar's own, themed, instead of Windows' (`[osd]` in the config)
- **Updates itself**: an update pill appears when a new version is out; click it and cowbar
  downloads the setup, installs it and restarts (`[update] check = false` turns it off)
- **A media player per monitor**: the main monitor follows Windows' current media, other monitors
  show a different app that's playing (click a title to switch that monitor's player)
- **Desktops**: `1 2 +` pills to switch, add and close virtual desktops
- **Show desktop** strip at the far top-right of the bar, like the one on the Windows taskbar
- **Right-click the bar** anywhere for Themes, Task Manager, the config and Quit
- **Launcher menu**: searchable apps (Start Menu shortcuts and Steam games) *and* Windows settings
  ("mouse", "bluetooth", "wallpaper" ...), pins and power buttons
- **Hides behind full-screen apps** (games, F11 video), per monitor
- **Hot-reloading `config.toml`**: a bad config keeps the last good one and shows a red pill
- **Script modules**: show the output of any command as a pill
- **Themes**: right-click the bar → *Themes...* to pick one (hover previews it on the bar), make
  your own with a live-preview editor, and share them as `.cowtheme` files. Stock: catppuccin-mocha,
  catppuccin-latte, gruvbox, nord, tokyo-night. More in the [theme gallery](https://pleas33.github.io/cowbar/)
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

Run `cowbar-setup-<version>.exe`. It installs cowbar for every user and starts it at login.
Nothing else is installed: cowbar keeps the Windows 11 Start menu away by itself. (Versions up to
2.3.3 bundled Open-Shell for that; upgrading removes that copy.) Uninstalling cowbar puts the
Windows taskbar back.

To build the installer: install [Inno Setup 6](https://jrsoftware.org/isinfo.php), run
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
match_windows = true       # title bars, accent color and dark/light mode follow the theme
all_monitors = true

[clock]
time_format = "%H:%M"

[custom.weather]
exec = "curl -s wttr.in?format=3"
interval = "10m"
on_click = "start https://wttr.in"
```

## Themes

Right-click anywhere on the bar and choose *Themes...*:

- **Built in**: every theme from the [gallery](https://pleas33.github.io/cowbar/) ships with cowbar.
- **Use one**: click it. Hovering a theme previews it on the bar first.
- **Make one**: *+ new* (starts from your current colors) or *edit* on any theme. Pick each of the
  12 colors with the picker or type a hex code; the bar shows your changes as you go.
- **Share one**: *save* writes a `.cowtheme` file, *copy* puts it on the clipboard as text.
- **Install one**: double-click a `.cowtheme` file, drop it on the bar or the Themes panel, or use
  *import*. `cowbar.exe --install-theme file.cowtheme` does the same from a script.

Your themes are plain TOML in `%APPDATA%\cowbar\themes`; `theme = "<file name>"` in the config
selects one. A theme file can set `based_on = "nord"` and list only the colors it changes.

```toml
name = "dusk"
author = "you"

[colors]
base     = "#1a1b26"
accent   = "#ff9e64"
# ... base, surface0, surface1, text, subtext, accent, pink, red, yellow, green, teal, lavender
```

### Theme gallery

[pleas33.github.io/cowbar](https://pleas33.github.io/cowbar/) lists every theme in this repo's
`themes/` folder. To add yours, open a
[Share a theme](https://github.com/pleas33/cowbar/issues/new?template=theme.yml) issue and paste
the theme. Once a maintainer labels it `theme-approved`, the `themes` workflow validates it,
commits it to `themes/` and republishes the site.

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
