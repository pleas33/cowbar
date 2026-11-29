# cowbar: Microsoft Store listing

Copy these into Partner Center → your app → Store listings → English.

## Product name
cowbar

## Short description (max 270 characters)
A waybar-style bar for Windows 11. Replaces the taskbar with a clean, themeable bar: app launcher,
open apps, tray, virtual desktops, media controls, network, CPU/RAM and volume. Dozens of themes
built in, or make your own.

## Description
cowbar swaps the Windows 11 taskbar for a slim, fully themeable bar inspired by waybar on Linux.

What's on the bar
• App launcher: Win+Space opens a searchable menu of your apps
• Open apps, with Win+1..9 to jump straight to one
• Tray icons in a tidy drop-down box
• Virtual desktops: switch, create and close them from the bar or the keyboard
• A media player per monitor: song, play/pause, skip, and the audio output picker
• Network pill with Wi-Fi signal and live ping; it turns yellow when the line is shaky and red when it drops
• CPU, RAM, volume and battery pills
• Its own themed pop-up for the volume and media keys
• Custom pills from your own scripts

Themes
Every theme in the gallery comes built in: right-click the bar → Themes... Make your own with a
live preview, set colors, corner radius, borders and animation speed, and share it with a copy.

Browse and download themes: https://pleas33.github.io/cowbar/
Source code, docs and the full keyboard shortcut list: https://github.com/pleas33/cowbar
Share a theme or report a bug: https://github.com/pleas33/cowbar/issues

cowbar is free. If you like it, you can support it with a donation: https://github.com/sponsors/pleas33

## What's new in this version
First release on the Microsoft Store.

## Keywords (up to 7)
taskbar, waybar, status bar, themes, launcher, virtual desktops, customization

## Website / Support contact
Website: https://github.com/pleas33/cowbar
Support: https://github.com/pleas33/cowbar/issues
Privacy policy: https://pleas33.github.io/cowbar/privacy.html (needs to exist before you submit)

## Restricted capability justification (runFullTrust)
cowbar is a desktop app that replaces the Windows taskbar. It needs full trust to register itself
as an app bar, read the open windows and tray icons, control virtual desktops, and listen for
its global keyboard shortcuts (Win+Space, Win+1..9).

## Restricted capability justification (unvirtualizedResources)
cowbar can make Windows match its color theme: when the user turns this on (bar.match_windows,
on by default, off with one setting), it sets the Windows accent color and light/dark mode in the
user's personalization settings, and puts the user's own settings back when it's turned off.
These writes must reach the real HKCU registry, not a per-package copy, or they have no effect.
cowbar also keeps its settings in %APPDATA%\cowbar, shared with the version from its website.

## Pricing
Free (Partner Center → Pricing and availability → Base price: Free; no trial).
