# Taskbar Music Controller

Taskbar Music is a native Rust widget for the Windows taskbar. It puts the source app and playback controls in a rounded widget with a seek bar beneath the buttons. It runs without a notification-area icon.

## Screenshots

| Solid | Borderless |
| --- | --- |
| ![Solid Taskbar Music widget with the player logo and seek bar](assets/screenshots/solid.png) | ![Borderless Taskbar Music controls displayed directly on the taskbar](assets/screenshots/borderless.png) |

### Color themes

| Midnight | Moss | Sand | Frost |
| --- | --- | --- | --- |
| ![Midnight theme](assets/screenshots/midnight.png) | ![Moss theme](assets/screenshots/moss.png) | ![Sand theme](assets/screenshots/sand.png) | ![Frost theme](assets/screenshots/frost.png) |

### Speaker levels

| High | Medium | Low | Paused or muted |
| --- | --- | --- | --- |
| ![Three sound waves at high volume](assets/screenshots/speaker-high.png) | ![Two sound waves at medium volume](assets/screenshots/speaker-medium.png) | ![One sound wave at low volume](assets/screenshots/speaker-low.png) | ![Speaker with no waves when paused or muted](assets/screenshots/speaker-paused.png) |

## Install

[Download the Windows installer](https://github.com/ahmadhss9/taskbar-music-controller/releases/latest) for 64-bit Windows 11 or Windows 10 version 1809 and later. Setup installs for your Windows account and starts the controller at sign-in by default. Uninstall from **Settings → Apps**.

The same release includes a portable ZIP. Extract it and run `TaskbarMusic.exe`.

## Controls

- Click the player logo on the left to see media apps that Windows can control. The music note opens the same menu when there is no session. Select an app to keep controlling it, or choose **Follow Windows** to switch automatically. If a selected app closes, the widget returns to automatic selection.
- Use the transport buttons to control the selected app. Click or drag the seek bar beneath Previous, Play/Pause, and Next to jump within a track. Seeking is available when the player provides a timeline and accepts position changes.
- Hover over the speaker icon and scroll the mouse wheel or pinch with two fingers on a compatible touchpad to change the Windows output volume. The percentage replaces the icon briefly as you adjust the volume. During playback, the speaker shows one wave at 1–33%, two at 34–66%, and three at 67–100%. The waves disappear when playback is paused or the output is muted.
- Change the theme from the right-click menu or Settings. Choose **Follow Windows**, **Dark**, **Light**, **Midnight**, **Moss**, **Sand**, or **Frost**. Pair any theme with **Solid**, **Glass**, **Translucent**, or **Borderless**. Use the theme accent or enter a custom color in Settings.
- Hover over the app logo for the track title and artist, or over the seek bar to see the timestamp under your pointer. You can turn off hover details in Settings.
- Drag the widget along a horizontal taskbar. Right-click for **Settings**, **Media apps**, **Reset placement**, and **Exit**.
- In **Settings**, adjust the theme, overall scale, width, opacity, or accent. Width changes the horizontal space without changing height. Enable the expanded layout for the title and artist. You can hide the widget while idle or turn off sign-in startup. **Taskbar Music Settings** is also available from Start.

The source picker uses Windows' system media sessions. Apps that play sound without publishing a media session do not appear in the picker. [Windows media controls](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssessionmanager)

## Build

Install Rust, Visual Studio Build Tools, and the Windows SDK. The installer also requires Inno Setup 6. Run these commands from the project folder.

```powershell
cargo build --locked --release
powershell -ExecutionPolicy Bypass -File ./installer/build.ps1
```

The packaging script writes the setup executable and portable app to `dist`. Preferences and placement live under `%LOCALAPPDATA%\TaskbarMusic`.
