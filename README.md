# Taskbar Music Controller

Taskbar Music is a native Rust widget for the Windows taskbar. It puts the source app, previous track, play/pause, next track, and output volume in one rounded row. It runs without a notification-area icon.

## Install

Run `TaskbarMusic-Setup-0.1.0-x64.exe` on 64-bit Windows 11 or Windows 10 version 1809 and later. Setup installs for your Windows account and starts the controller at sign-in by default. Uninstall from **Settings → Apps**.

## Controls

- Click the source icon to see media apps that Windows can control. Select an app to keep controlling it, or choose **Follow Windows** to switch automatically. If a selected app closes, the widget returns to automatic selection.
- Use the transport buttons to control the selected app. Available buttons depend on the app. The speaker button opens a volume slider and mute for the default Windows playback device.
- Drag the widget along a horizontal taskbar. Right-click for **Settings**, **Media apps**, **Reset placement**, and **Exit**.
- In **Settings**, adjust the theme, size, opacity, accent, or source icon. Enable the expanded layout for the title and artist. You can hide the widget while idle or turn off sign-in startup. **Taskbar Music Settings** is also available from Start.

The source picker uses Windows' system media sessions. Apps that play sound without publishing a media session do not appear in the picker. [Windows media controls](https://learn.microsoft.com/en-us/uwp/api/windows.media.control.globalsystemmediatransportcontrolssessionmanager)

## Build

Install Rust, Visual Studio Build Tools, and the Windows SDK. The installer also requires Inno Setup 6. Run these commands from the project folder.

```powershell
cargo build --locked --release
powershell -ExecutionPolicy Bypass -File ./installer/build.ps1
```

The packaging script writes the setup executable and portable app to `dist`. Preferences and placement live under `%LOCALAPPDATA%\TaskbarMusic`.
