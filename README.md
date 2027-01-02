# winaffin

**Window Capture Privacy Utility** — a minimal, native Rust Win32 GUI that excludes
selected windows from screen capture via `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`.
Hidden windows stay fully visible and usable on your own screen but turn into a blank
region for screen recorders, screen-sharing apps, and the `PrintScreen`/Snipping path.

Built directly on the Win32 API through [`windows-sys`](https://crates.io/crates/windows-sys) —
no UI framework, no runtime, no extra DLLs. The MSVC build links the CRT statically, so the
result is a single self-contained `.exe`.

## Features

- **Hide / unhide any top-level window** via `WDA_EXCLUDEFROMCAPTURE`. Affinity is set
  *cross-process* by injecting a tiny single-purpose machine-code wrapper that calls
  `SetWindowDisplayAffinity` in the target, so it works on windows owned by other processes.
- **x64 and WOW64 (x86) targets** — separate wrappers are generated for 64-bit and 32-bit
  target processes.
- **`LoadLibraryW("user32.dll")` fallback** — if the target has not loaded `user32.dll`,
  the wrapper loads it before resolving the call.
- **Classic console support** — windows of class `ConsoleWindowClass` are resolved to the
  owning `conhost.exe` so consoles can be hidden too.
- **Hide by process** — hide every visible window of a selected process at once.
- **Regex auto-hide rules** — match windows by title or process name; rules are persisted as
  pretty JSON at `%APPDATA%\winaffin\settings.json` and re-applied automatically. A Window rule
  can also unhide a window again once its title stops matching; windows you hid yourself are
  never unhidden by a rule. A settings file that cannot be read is kept as `settings.json.bad`.
- **Watchdog** — periodically re-applies affinity so windows stay hidden if they recreate or
  reset their capture state.
- **Global hotkey** (`Ctrl+Shift+H` by default) to hide / unhide the window you are currently using.
- **Hotkey feedback** — a small toast or a border around the window shows what the hotkey did. Both
  are themselves excluded from capture, and can be turned off.
- **Context menu** in the window list with Hide, Unhide and Hide Process. Right-clicking the
  Window or Process column also offers a new auto-hide rule for that title or process.
- **Settings window** to change or disable the hotkey, choose its feedback and pick the
  notification colors and the row highlight colors for the dark and the light theme.
- **System tray** — minimize to the notification area and restore from it.
- **Automatic Light/Dark theme sync** — follows the Windows app theme live
  (`WM_SETTINGCHANGE` / `SetWindowTheme`).
- **DPI-aware** — Per-Monitor-V2 awareness with a layout that scales to the window's DPI.
- **Row highlighting** — hidden windows are tinted: green for those hidden by this winaffin
  session and blue for those that were already hidden or hide themselves.
- **Filter box** to quickly narrow the window list by title or process.

## Requirements & limitations

- **Windows 10 version 2004 (build 19041) or newer, or Windows 11**, with the Desktop Window
  Manager (DWM) running. `WDA_EXCLUDEFROMCAPTURE` does not exist on older builds; winaffin
  refuses to run below build 19041.
- **Administrator rights are required to hide elevated windows.** A non-elevated winaffin
  cannot inject into a higher-integrity process; use the in-app **Run as Admin** action.
- **Windows on ARM64 is not supported**; winaffin refuses to run there.
- **This is not an anti-cheat / DRM bypass.** It does **not** defeat kernel-mode anti-cheat,
  PPL-protected processes, or hardware-overlay capture. It simply asks DWM to exclude a window
  from the normal capture path.
- Provided **WITHOUT ANY WARRANTY**; see the [License](#license).

## Build

### Windows (native, MSVC)

```bash
cargo build --release
```

A static-CRT MSVC build is configured in `.cargo/config.toml`
(`-C target-feature=+crt-static`), producing a single self-contained
`target\release\winaffin.exe`.

### Cross-compiling from Linux

Using [`cargo-xwin`](https://github.com/rust-cross/cargo-xwin) for the MSVC target
(matches the native static-CRT build). `llvm-rc` (part of LLVM) must be on `PATH` to embed the icon:

```bash
cargo xwin build --release --target x86_64-pc-windows-msvc
```

A GNU target also works for quick checks:

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

### Icon

`assets/winaffin.ico` is built from `assets/winaffin.aseprite`. After editing the drawing, run
`assets/make-icon.sh` (needs Aseprite and ImageMagick).

### Tests

```bash
cargo test
```

## Usage

1. Launch `winaffin.exe` (run elevated to manage elevated windows).
2. Select one or more windows in the list and click **Hide** (or **Hide Process**).
   Hidden windows show `Hidden` in the **Status** column.
3. **Unhide** restores normal capture for the selected windows, **Unhide All** for every window
   hidden since winaffin started. Windows that other programs hide themselves are left alone.
   Auto-hide rules skip a window you unhid until you press **Refresh**.
4. Use **Auto-Hide Rules** to add regex rules that hide matching windows automatically, and
   **Watchdog** to keep them hidden over time. Double-click a rule, or select it and click
   **Edit**, to change it.
5. Press `Ctrl+Shift+H` (change it in **Settings...**) to hide or unhide the active window.
   **Hide to Tray** sends winaffin to the tray; click its icon to bring it back.

## License

Licensed under the **GNU General Public License v3.0 (GPL-3.0-only)**.
See the [`LICENSE`](LICENSE) file for the full text.

This program is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, version 3. It is
distributed in the hope that it will be useful, but **WITHOUT ANY WARRANTY**; without even the
implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
