#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_logo;
mod config;
mod icons;
mod media;
mod settings;
mod surface;
mod taskbar;
mod tooltip;
mod tray_bounds;
mod volume;
mod widget;

fn main() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
    taskbar::run();
    if initialized {
        unsafe { CoUninitialize() };
    }
}
