# KeylaPlus

Portable layout switcher for Windows (replacement for Keyla) with fixing of text typed in the wrong layout.

- EN / RU / UA on single taps of CapsLock, left/right Shift, Ctrl, Alt (configurable)
- Pause: convert the last typed word or the selected text across layouts (press repeatedly to cycle through all configured languages)
- Optional auto-fix and typo-fix on space using the Windows spell-check dictionaries, with configurable language priority order
- Per-app lists (tray menu or settings) for disabling automatic language switching and/or auto-fix; language keys and Pause keep working
- Tray icon shows the current layout (left-click switches layout, double-click opens settings, right-click menu includes pause/resume, quick auto-fix & current-app toggles, ini reload)
- Settings dialog + `KeylaPlus.ini` next to the exe

Build: run `build.cmd` (uses the stock .NET Framework compiler, nothing to install).
