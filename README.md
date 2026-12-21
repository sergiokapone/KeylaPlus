# KeylaPlus

Portable layout switcher for Windows (replacement for Keyla) with fixing of text typed in the wrong layout.

- EN / RU / UA on single taps of CapsLock, left/right Shift, Ctrl, Alt (configurable)
- Pause: convert the last typed word or the selected text across layouts (press repeatedly to cycle through all configured languages)
- Optional auto-fix and typo-fix on space using the Windows spell-check dictionaries, with configurable language priority order
- Per-app lists (tray menu or settings) for disabling automatic language switching and/or auto-fix; language keys and Pause keep working
- Tray icon shows the current layout (left-click switches layout, double-click opens settings, right-click menu includes pause/resume, quick auto-fix & current-app toggles, ini reload)
- Settings dialog + `KeylaPlus.ini` next to the exe

## Layout of the repo

| Folder | What |
|---|---|
| `rs\` | **current version**, Rust on plain Win32 (no .NET), about 3 MB of RAM. `rs\build.cmd` builds it and copies the exe to the working copy |
| `cs\` | previous C# version (`cs\build.cmd`, stock .NET Framework compiler); same ini / Exceptions.txt format |
| `KeylaPlus.ico` | icon shared by both |

The working copy that is actually used lives outside the repo: `D:\Programs\Utility\KeylaPlus\` (`KeylaPlus.exe`, `KeylaPlus.ini`, `Exceptions.txt`, log). Building never overwrites the settings.

## Rust version

- Build: `rs\build.cmd` (cargo, release profile). Exit the running KeylaPlus first, otherwise the exe is locked.
- Debug log: set `Debug=1` in `KeylaPlus.ini` (reload from the tray menu); decisions go to `KeylaPlus.log` next to the exe.
- Test run without keyboard hooks and with its own single-instance mutex: `KeylaPlus.exe --test [--open=settings|apps|exceptions]`.
- `--sim`: hooks also accept injected keys (for scripted tests with SendInput); never use it day to day.
- Unit tests: `cargo test --release` in `rs\`.
- Updates: tray menu - "Check for updates" downloads `KeylaPlus.exe` from the latest GitHub release and restarts (only on click, nothing is sent by itself). A release must contain an asset named exactly `KeylaPlus.exe` and a tag like `v1.0.1`.

License: [MIT](LICENSE).

## Keys and chords

- `EN=`, `RU=`, `UA=` in `KeylaPlus.ini`: a single key (`CapsLock`, `LShift`, `RShift`, `LCtrl`, `RCtrl`, `LAlt`, `RAlt` - a short tap) or a chord: `Ctrl+Space`, `Win+Space`, `Alt+1`, `Ctrl+Shift` (modifiers `Shift`, `Ctrl`, `Alt`, `Win`, left/right alike). Empty = unused.
- `Cycle=` (same syntax): one key/chord that switches to the next language in `LangOrder`. If no direct keys are set at all, all three languages take part in the cycle.
- A chord of modifiers only needs at least two of them (no `Win`), no other key or mouse click in between, and release within `TapMs`. A bare key is allowed only for `F1`-`F24`, `Pause`, `Scroll`.
- Windows has its own layout hotkeys (`Alt+Shift`, `Ctrl+Shift`, `Win+Space`): turn them off in Windows keyboard settings, otherwise both switch.
