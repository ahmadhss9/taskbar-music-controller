use crate::{config::wide, taskbar};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
};
use windows::Win32::{
    Media::Audio::{
        Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
        eRender,
    },
    System::Com::{CLSCTX_ALL, CoCreateInstance},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{
            COLOR_BTNFACE, DEFAULT_GUI_FONT, GetMonitorInfoW, GetStockObject,
            MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        System::{LibraryLoader::GetModuleHandleW, SystemServices::SS_RIGHT},
        UI::{
            Controls::{
                ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, TBM_SETPOS,
                TBM_SETRANGEMAX,
            },
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::*,
        },
    },
    w,
};

const CLASS: *const u16 = w!("TaskbarMusic.Volume");
const MUTE: usize = 102;
const TBM_GETPOS: u32 = WM_USER;

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static SLIDER: Cell<HWND> = const { Cell::new(null_mut()) };
    static LEVEL: Cell<HWND> = const { Cell::new(null_mut()) };
    static ENDPOINT: RefCell<Option<IAudioEndpointVolume>> = const { RefCell::new(None) };
}

pub fn register() -> bool {
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        });
        RegisterClassW(&WNDCLASSW {
            hInstance: GetModuleHandleW(null()),
            lpfnWndProc: Some(proc),
            lpszClassName: CLASS,
            hbrBackground: (COLOR_BTNFACE + 1) as _,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        }) != 0
    }
}

pub fn handle_keys(message: &MSG) -> bool {
    let hwnd = WINDOW.get();
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        if message.message == WM_KEYDOWN
            && message.wParam == 27
            && (message.hwnd == hwnd || IsChild(hwnd, message.hwnd) != 0)
        {
            DestroyWindow(hwnd);
            true
        } else {
            IsDialogMessageW(hwnd, message) != 0
        }
    }
}

pub fn open(owner: HWND, widget: HWND) {
    unsafe {
        if !WINDOW.get().is_null() {
            DestroyWindow(WINDOW.get());
            return;
        }
        let Some(anchor) = taskbar::rect(widget) else {
            return;
        };
        let endpoint =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .and_then(|enumerator| enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia))
                .and_then(|device| device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None));
        let Ok(endpoint) = endpoint else {
            MessageBoxW(
                owner,
                w!("Windows has no available audio output."),
                w!("Taskbar Music"),
                MB_OK | MB_ICONINFORMATION,
            );
            return;
        };
        ENDPOINT.replace(Some(endpoint));
        let dpi = GetDpiForWindow(widget).max(96) as i32;
        let scale = |x| x * dpi / 96;
        let width = scale(280);
        let height = scale(86);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut x = anchor.right - width;
        let mut y = anchor.top - height - scale(6);
        if GetMonitorInfoW(
            MonitorFromWindow(widget, MONITOR_DEFAULTTONEAREST),
            &mut info,
        ) != 0
        {
            let work = info.rcWork;
            x = x.clamp(work.left, (work.right - width).max(work.left));
            if y < work.top {
                y = anchor.bottom + scale(6);
            }
            y = y.clamp(work.top, (work.bottom - height).max(work.top));
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_CONTROLPARENT,
            CLASS,
            w!("Output volume"),
            WS_POPUP | WS_BORDER,
            x,
            y,
            width,
            height,
            owner,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            ENDPOINT.replace(None);
            return;
        }
        WINDOW.set(hwnd);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(SLIDER.get());
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                let s = |v| v * dpi / 96;
                let add = |class, caption, style, x, y, width, height, id: usize| {
                    let control = CreateWindowExW(
                        0,
                        class,
                        caption,
                        WS_CHILD | WS_VISIBLE | style,
                        s(x),
                        s(y),
                        s(width),
                        s(height),
                        hwnd,
                        id as _,
                        GetModuleHandleW(null()),
                        null(),
                    );
                    SendMessageW(
                        control,
                        WM_SETFONT,
                        GetStockObject(DEFAULT_GUI_FONT) as _,
                        1,
                    );
                    control
                };
                add(w!("STATIC"), w!("Output volume"), 0, 13, 10, 148, 20, 0);
                LEVEL.set(add(w!("STATIC"), w!(""), SS_RIGHT, 215, 10, 48, 20, 0));
                SLIDER.set(add(
                    w!("msctls_trackbar32"),
                    w!("Output volume"),
                    WS_TABSTOP | 0x10,
                    8,
                    36,
                    185,
                    28,
                    101,
                ));
                add(
                    w!("BUTTON"),
                    w!("Mute"),
                    WS_TABSTOP | BS_PUSHBUTTON as u32,
                    199,
                    35,
                    65,
                    27,
                    MUTE,
                );
                if SLIDER.get().is_null() {
                    return -1;
                }
                SendMessageW(SLIDER.get(), TBM_SETRANGEMAX, 1, 100);
                refresh(hwnd);
            }
            WM_HSCROLL if lp as HWND == SLIDER.get() => {
                let level = SendMessageW(SLIDER.get(), TBM_GETPOS, 0, 0) as f32 / 100.0;
                ENDPOINT.with_borrow(|device| {
                    if let Some(endpoint) = device {
                        let _ = endpoint.SetMasterVolumeLevelScalar(level, null());
                        if level > 0.0 && endpoint.GetMute().is_ok_and(|muted| muted.as_bool()) {
                            let _ = endpoint.SetMute(false, null());
                        }
                    }
                });
                refresh(hwnd);
            }
            WM_COMMAND if wp & 0xffff == MUTE => {
                ENDPOINT.with_borrow(|device| {
                    if let Some(endpoint) = device
                        && let Ok(muted) = endpoint.GetMute()
                    {
                        let _ = endpoint.SetMute(!muted.as_bool(), null());
                    }
                });
                refresh(hwnd);
            }
            WM_ACTIVATE if wp & 0xffff == WA_INACTIVE as usize => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            WM_DESTROY => {
                WINDOW.set(null_mut());
                SLIDER.set(null_mut());
                LEVEL.set(null_mut());
                ENDPOINT.replace(None);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn refresh(hwnd: HWND) {
    let Some((level, muted)) = ENDPOINT.with_borrow(|device| {
        let endpoint = device.as_ref()?;
        Some(unsafe {
            (
                endpoint.GetMasterVolumeLevelScalar().ok()?,
                endpoint.GetMute().ok()?,
            )
        })
    }) else {
        return;
    };
    let percent = (level * 100.0).round() as i32;
    unsafe {
        SendMessageW(SLIDER.get(), TBM_SETPOS, 1, percent as isize);
        SetWindowTextW(LEVEL.get(), wide(format!("{percent}%")).as_ptr());
        SetWindowTextW(
            GetDlgItem(hwnd, MUTE as i32),
            if muted.as_bool() {
                w!("Unmute")
            } else {
                w!("Mute")
            },
        );
    }
}
