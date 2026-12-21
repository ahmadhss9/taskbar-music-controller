use crate::{
    config::{CONFIG, Theme, wide},
    media::{self, Request, Snapshot},
    settings, tooltip, volume, widget,
};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
    sync::mpsc::{Receiver, Sender},
};
use windows_sys::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT,
            WPARAM,
        },
        Graphics::Gdi::{
            GetDC, GetMonitorInfoW, GetPixel, InvalidateRect, MONITOR_DEFAULTTONULL,
            MONITORINFOEXW, MonitorFromWindow, ReleaseDC,
        },
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetProcessDpiAwarenessContext,
            },
            Input::{
                KeyboardAndMouse::{ReleaseCapture, SetCapture},
                Touch::{
                    CloseGestureInfoHandle, GESTURECONFIG, GESTUREINFO, GID_ZOOM, GetGestureInfo,
                    SetGestureConfig,
                },
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

const CONTROLLER_CLASS: *const u16 = w!("TaskbarMusic.Controller");
const WIDGET_CLASS: *const u16 = w!("TaskbarMusic.Widget");
const OPEN_SETTINGS: u32 = WM_APP + 2;
pub const APPLY: u32 = WM_APP + 3;
const VOLUME_FEEDBACK_TIMER: usize = 2;
const FIRST_THEME_COMMAND: usize = 10;
const GC_ZOOM: u32 = 1;

#[derive(Clone, Copy)]
struct Area {
    bar: HWND,
    screen: RECT,
    first: i32,
    last: i32,
    top: i32,
    width: i32,
    height: i32,
    device: [u16; 32],
    gap: Option<(i32, i32)>,
}

#[derive(Clone, Copy)]
struct Backdrop {
    bar: HWND,
    rect: RECT,
    rgb: Option<u32>,
}

#[derive(Clone, Copy)]
struct Press {
    start: POINT,
    grab: i32,
    target: Option<widget::Target>,
    moved: bool,
    seek: Option<Seek>,
}

#[derive(Clone, Copy)]
struct Seek {
    key: usize,
    revision: u64,
    fraction: f64,
}

thread_local! {
    static WIDGET: Cell<HWND> = const { Cell::new(null_mut()) };
    static CONTROLLER: Cell<HWND> = const { Cell::new(null_mut()) };
    static SHELL_CREATED: Cell<u32> = const { Cell::new(0) };
    static PRESS: Cell<Option<Press>> = const { Cell::new(None) };
    static PINCH_DISTANCE: Cell<Option<u64>> = const { Cell::new(None) };
    static BACKDROP: Cell<Option<Backdrop>> = const { Cell::new(None) };
    static MEDIA: RefCell<Option<(Sender<Request>, Receiver<Snapshot>)>> = const { RefCell::new(None) };
    pub static SNAPSHOT: RefCell<Snapshot> = RefCell::new(Snapshot::default());
}

pub fn run() {
    let command = std::env::args().nth(1);
    unsafe {
        let mutex = CreateMutexW(
            null_mut(),
            0,
            w!("TaskbarMusic.11623B75-80F3-44DE-8C66-8493448015D4"),
        );
        let duplicate = GetLastError() == ERROR_ALREADY_EXISTS;
        if mutex.is_null() {
            return;
        }
        let command = command.as_deref();
        if duplicate || command == Some("--exit") {
            let existing = FindWindowW(CONTROLLER_CLASS, null());
            if !existing.is_null() && command != Some("--startup") {
                let message = if command == Some("--exit") {
                    WM_CLOSE
                } else {
                    OPEN_SETTINGS
                };
                PostMessageW(existing, message, 0, 0);
            }
        } else {
            run_windows(command == Some("--settings"));
        }
        CloseHandle(mutex);
    }
}

unsafe fn run_windows(open_settings: bool) {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if !settings::register() {
            return;
        }
        let instance = GetModuleHandleW(null());
        let classes: [(*const u16, WNDPROC); 2] = [
            (CONTROLLER_CLASS, Some(controller)),
            (WIDGET_CLASS, Some(widget_proc)),
        ];
        for (name, proc) in classes {
            if RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpfnWndProc: proc,
                lpszClassName: name,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            }) == 0
            {
                return;
            }
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CONTROLLER_CLASS,
            w!("Taskbar Music"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        if open_settings {
            settings::open(hwnd);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if !settings::handle_keys(&msg) {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

unsafe extern "system" fn controller(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                CONTROLLER.set(hwnd);
                SHELL_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
                MEDIA.replace(Some(media::connect(hwnd as usize)));
                sync(None);
                if SetTimer(hwnd, 1, 1000, None) == 0 {
                    return -1;
                }
            }
            WM_TIMER => {
                sync(None);
                let (playing, timeline) =
                    SNAPSHOT.with_borrow(|state| (state.playing, state.timeline.is_some()));
                if playing && !WIDGET.get().is_null() && IsWindowVisible(WIDGET.get()) != 0 {
                    let waves_changed = volume::refresh();
                    if waves_changed || timeline {
                        repaint();
                    }
                }
            }
            WM_DISPLAYCHANGE => sync(None),
            m if m != 0 && m == SHELL_CREATED.get() => {
                BACKDROP.set(None);
                sync(None);
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED | APPLY => {
                BACKDROP.set(None);
                sync(None);
                repaint();
            }
            media::READY => {
                let was_playing = SNAPSHOT.with_borrow(|state| state.playing);
                MEDIA.with_borrow(|media| {
                    if let Some((_, inbox)) = media {
                        SNAPSHOT.with_borrow_mut(|state| {
                            for mut next in inbox.try_iter() {
                                if next.selected == state.selected {
                                    std::mem::swap(&mut state.icon, &mut next.icon);
                                }
                                *state = next;
                            }
                        });
                    }
                });

                if !was_playing && SNAPSHOT.with_borrow(|state| state.playing) {
                    volume::refresh();
                }
                sync(None);
                repaint();
            }
            OPEN_SETTINGS => settings::open(hwnd),
            WM_DESTROY => {
                let widget = WIDGET.get();
                if !widget.is_null() {
                    DestroyWindow(widget);
                }
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn repaint() {
    if !WIDGET.get().is_null() {
        unsafe { InvalidateRect(WIDGET.get(), null(), 0) };
    }
}

fn send(request: Request) {
    MEDIA.with_borrow(|media| {
        if let Some((outbox, _)) = media {
            let _ = outbox.send(request);
        }
    });
}

unsafe extern "system" fn widget_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                let config = GESTURECONFIG {
                    dwID: GID_ZOOM,
                    dwWant: GC_ZOOM,
                    dwBlock: 0,
                };
                SetGestureConfig(hwnd, 0, 1, &config, std::mem::size_of_val(&config) as u32);
            }
            WM_PAINT => widget::paint(hwnd),
            WM_MOUSEWHEEL | WM_POINTERWHEEL => {
                if widget::target(hwnd, message_point(lp)) == Some(widget::Target::Volume) {
                    let delta = ((wp >> 16) as i16) as f32;
                    adjust_volume(hwnd, delta / f32::from(WHEEL_DELTA as u16) * 2.0);
                } else {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
            }
            WM_GESTURE => {
                if !handle_pinch(hwnd, lp) {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
            }
            WM_TIMER if wp == tooltip::TIMER => {
                KillTimer(hwnd, tooltip::TIMER);
                if PRESS.get().is_none()
                    && let Some(point) = cursor()
                {
                    widget::show_tooltip(hwnd, point);
                }
            }
            WM_TIMER if wp == VOLUME_FEEDBACK_TIMER => {
                if volume::feedback().is_none() {
                    KillTimer(hwnd, VOLUME_FEEDBACK_TIMER);
                    volume::clear_feedback();
                    repaint();
                }
            }
            WM_ERASEBKGND => return 1,
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_DPICHANGED => {
                PostMessageW(CONTROLLER.get(), WM_DISPLAYCHANGE, 0, 0);
            }
            WM_LBUTTONDOWN => {
                tooltip::hide(hwnd);
                if let Some(bounds) = rect(hwnd) {
                    let local = message_point(lp);
                    let cursor = POINT {
                        x: bounds.left + local.x,
                        y: bounds.top + local.y,
                    };
                    let target = widget::target(hwnd, cursor);
                    let seek = (target == Some(widget::Target::Timeline))
                        .then(|| begin_seek(hwnd, cursor.x))
                        .flatten();
                    PRESS.set(Some(Press {
                        start: cursor,
                        grab: local.x,
                        target,
                        moved: false,
                        seek,
                    }));
                    SetCapture(hwnd);
                    if seek.is_some() {
                        repaint();
                    }
                }
            }
            WM_MOUSEMOVE => {
                if let Some(cursor) = cursor() {
                    if let Some(mut press) = PRESS.get() {
                        if press.target == Some(widget::Target::Timeline) {
                            if let (Some(seek), Some(fraction)) =
                                (press.seek.as_mut(), widget::seek_fraction(hwnd, cursor.x))
                            {
                                seek.fraction = fraction;
                                PRESS.set(Some(press));
                                repaint();
                            }
                        } else {
                            press.moved |=
                                (press.start.x - cursor.x).abs() >= GetSystemMetrics(SM_CXDRAG);
                            PRESS.set(Some(press));
                            if press.moved
                                && let Some(area) = area(GetWindow(hwnd, GW_OWNER))
                            {
                                place(hwnd, area, cursor.x - press.grab);
                            }
                        }
                    }
                    widget::hover(hwnd, widget::target(hwnd, cursor));
                    if PRESS.get().is_none() && tooltip::active() {
                        widget::show_tooltip(hwnd, cursor);
                    }
                }
            }
            WM_MOUSELEAVE => widget::hover(hwnd, None),
            WM_LBUTTONUP => {
                let press = PRESS.replace(None);
                ReleaseCapture();
                if let (Some(press), Some(cursor)) = (press, cursor()) {
                    if let Some(seek) = press.seek {
                        if let Some(fraction) = widget::seek_fraction(hwnd, cursor.x) {
                            send(Request::Seek(seek.key, seek.revision, fraction));
                        }
                        repaint();
                    } else if press.moved {
                        finish_drag(hwnd, press, cursor);
                    } else if press.target == widget::target(hwnd, cursor) {
                        match press.target {
                            Some(widget::Target::Transport(action)) => {
                                SNAPSHOT.with_borrow(|state| {
                                    if let Some(key) = state.selected
                                        && state.enabled(action)
                                    {
                                        send(Request::Control(key, action));
                                    }
                                });
                            }
                            Some(widget::Target::Source) => source_menu(hwnd),
                            _ => {}
                        }
                    }
                }
            }
            WM_CAPTURECHANGED => {
                if PRESS
                    .replace(None)
                    .is_some_and(|press| press.seek.is_some())
                {
                    repaint();
                }
            }
            WM_RBUTTONUP => {
                tooltip::hide(hwnd);
                context_menu(hwnd);
            }
            WM_NCDESTROY => {
                if WIDGET.get() == hwnd {
                    WIDGET.set(null_mut());
                    PINCH_DISTANCE.set(None);
                    volume::clear();
                    widget::hover(hwnd, None);
                    tooltip::destroy(hwnd);
                }
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        0
    }
}

fn message_point(value: LPARAM) -> POINT {
    POINT {
        x: i32::from(value as i16),
        y: i32::from((value >> 16) as i16),
    }
}

fn begin_seek(hwnd: HWND, x: i32) -> Option<Seek> {
    let fraction = widget::seek_fraction(hwnd, x)?;
    SNAPSHOT.with_borrow(|state| {
        if !state.timeline.as_ref()?.seekable() {
            return None;
        }
        Some(Seek {
            key: state.selected?,
            revision: state.revision,
            fraction,
        })
    })
}

pub fn seek_preview() -> Option<f64> {
    let seek = PRESS.get()?.seek?;
    SNAPSHOT.with_borrow(|state| {
        (state.selected == Some(seek.key) && state.revision == seek.revision)
            .then_some(seek.fraction)
    })
}

fn adjust_volume(hwnd: HWND, delta: f32) {
    if PRESS.get().is_none() && volume::adjust(delta) {
        tooltip::hide(hwnd);
        unsafe { SetTimer(hwnd, VOLUME_FEEDBACK_TIMER, volume::FEEDBACK_MS, None) };
        repaint();
    }
}

fn handle_pinch(hwnd: HWND, lp: LPARAM) -> bool {
    let handle = lp as _;
    let mut info = GESTUREINFO {
        cbSize: std::mem::size_of::<GESTUREINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetGestureInfo(handle, &mut info) == 0 || info.dwID != GID_ZOOM {
            return false;
        }
        let distance = info.ullArguments;
        if info.dwFlags & GF_BEGIN != 0 {
            let center = POINT {
                x: i32::from(info.ptsLocation.x),
                y: i32::from(info.ptsLocation.y),
            };
            let over_speaker = widget::target(hwnd, center) == Some(widget::Target::Volume);
            PINCH_DISTANCE.set((over_speaker && distance > 0).then_some(distance));
            if PINCH_DISTANCE.get().is_none() {
                return false;
            }
        }
        let Some(previous) = PINCH_DISTANCE.get() else {
            return false;
        };
        if distance > 0 {
            let change = ((distance as f32 / previous as f32).ln() * 48.0).clamp(-15.0, 15.0);
            adjust_volume(hwnd, change);
            PINCH_DISTANCE.set(Some(distance));
        }
        if info.dwFlags & GF_END != 0 {
            PINCH_DISTANCE.set(None);
        }
        CloseGestureInfoHandle(handle);
    }
    true
}

fn finish_drag(hwnd: HWND, press: Press, cursor: POINT) {
    let areas = areas();
    let target = areas
        .iter()
        .find(|a| {
            cursor.x >= a.screen.left
                && cursor.x < a.screen.right
                && cursor.y >= a.screen.top
                && cursor.y < a.screen.bottom
        })
        .or_else(|| {
            areas
                .iter()
                .find(|a| a.bar == unsafe { GetWindow(hwnd, GW_OWNER) })
        });
    if let Some(area) = target {
        let offset = snap(*area, cursor.x - press.grab) - area.first;
        let range = (area.last - area.first).max(1);
        let fraction = (i64::from(offset) * i64::from(u16::MAX) / i64::from(range)) as u16;
        CONFIG.with_borrow_mut(|c| {
            c.position = Some((device_name(area.device), fraction));
            let _ = c.save();
        });
        sync(Some(*area));
    }
}

fn device_name(device: [u16; 32]) -> String {
    String::from_utf16_lossy(&device)
        .trim_end_matches('\0')
        .to_owned()
}

fn source_menu(widget: HWND) {
    let (choices, selected, manual, ready) = SNAPSHOT.with_borrow(|state| {
        (
            state
                .sources
                .iter()
                .map(|source| (source.key, source.name.clone()))
                .collect::<Vec<_>>(),
            state.selected,
            state.manual,
            state.ready,
        )
    });
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        if choices.is_empty() {
            let label = if ready {
                w!("No controllable media apps")
            } else {
                w!("Connecting to Windows media")
            };
            AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, label);
        } else {
            AppendMenuW(
                menu,
                MF_STRING | if manual { 0 } else { MF_CHECKED },
                1,
                w!("Follow Windows"),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            for (index, (key, name)) in choices.iter().enumerate() {
                let duplicate = choices.iter().filter(|(_, other)| other == name).count() > 1;
                let text = if duplicate {
                    format!("{name} ({})", index + 1)
                } else {
                    name.clone()
                };
                let label = wide(text.replace('&', "&&"));
                AppendMenuW(
                    menu,
                    MF_STRING
                        | if Some(*key) == selected {
                            MF_CHECKED
                        } else {
                            0
                        },
                    index + 2,
                    label.as_ptr(),
                );
            }
        }
        let chosen = show_menu(menu, widget, true);
        if chosen == 1 {
            send(Request::Select(None));
        } else if chosen >= 2
            && let Some((key, _)) = choices.get(chosen as usize - 2)
        {
            send(Request::Select(Some(*key)));
        }
    }
}

fn context_menu(widget: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, 1, w!("Settings"));
        AppendMenuW(menu, MF_STRING, 2, w!("Media apps"));
        let themes = CreatePopupMenu();
        if !themes.is_null() {
            let selected = CONFIG.with_borrow(|c| c.theme);
            for (i, theme) in Theme::ALL.into_iter().enumerate() {
                let label = wide(theme.label());
                let flags = MF_STRING | if selected == theme { MF_CHECKED } else { 0 };
                AppendMenuW(themes, flags, FIRST_THEME_COMMAND + i, label.as_ptr());
            }
            if AppendMenuW(menu, MF_POPUP, themes as usize, w!("Theme")) == 0 {
                DestroyMenu(themes);
            }
        }
        AppendMenuW(menu, MF_STRING, 3, w!("Reset placement"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, 4, w!("Exit"));
        match show_menu(menu, widget, false) {
            1 => settings::open(CONTROLLER.get()),
            2 => source_menu(widget),
            3 => {
                CONFIG.with_borrow_mut(|c| {
                    c.position = None;
                    let _ = c.save();
                });
                sync(None);
            }
            4 => {
                PostMessageW(CONTROLLER.get(), WM_CLOSE, 0, 0);
            }
            id if id as usize >= FIRST_THEME_COMMAND => {
                if let Some(&theme) = Theme::ALL.get(id as usize - FIRST_THEME_COMMAND) {
                    let mut next = CONFIG.with_borrow(Clone::clone);
                    next.theme = theme;
                    if let Err(error) = next.save() {
                        let message = wide(format!("Could not save the theme. {error}"));
                        MessageBoxW(
                            CONTROLLER.get(),
                            message.as_ptr(),
                            w!("Taskbar Music"),
                            MB_OK | MB_ICONWARNING,
                        );
                    } else {
                        CONFIG.replace(next);
                        repaint();
                    }
                }
            }
            _ => {}
        }
    }
}

unsafe fn show_menu(menu: HMENU, widget: HWND, anchored: bool) -> i32 {
    unsafe {
        let owner = CONTROLLER.get();
        SetForegroundWindow(owner);
        let point = if anchored {
            rect(widget).map(|r| POINT {
                x: r.left,
                y: r.top,
            })
        } else {
            cursor()
        }
        .unwrap_or_default();
        let y_flag = if anchored { TPM_BOTTOMALIGN } else { 0 };
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | y_flag,
            point.x,
            point.y,
            0,
            owner,
            null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(menu);
        choice
    }
}

fn sync(preferred: Option<Area>) {
    if preferred.is_none() && PRESS.get().is_some_and(|press| press.moved) {
        return;
    }
    let saved = CONFIG.with_borrow(|c| c.position.clone());
    let mut available = areas();
    let chosen = preferred.or_else(|| {
        let index = saved
            .as_ref()
            .and_then(|(name, _)| {
                available
                    .iter()
                    .position(|a| device_name(a.device) == *name)
            })
            .unwrap_or(0);
        (index < available.len()).then(|| available.swap_remove(index))
    });
    let hidden =
        CONFIG.with_borrow(|c| c.hide_idle) && SNAPSHOT.with_borrow(|s| s.selected.is_none());

    unsafe {
        let mut hwnd = WIDGET.get();
        let Some(area) = chosen.filter(|_| !hidden) else {
            if !hwnd.is_null() {
                widget::hover(hwnd, None);
                tooltip::hide(hwnd);
                ShowWindow(hwnd, SW_HIDE);
            }
            return;
        };
        if hwnd.is_null() || IsWindow(hwnd) == 0 || GetWindow(hwnd, GW_OWNER) != area.bar {
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
            hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                WIDGET_CLASS,
                w!("Taskbar Music"),
                WS_POPUP,
                0,
                0,
                area.width,
                area.height,
                area.bar,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if hwnd.is_null() {
                return;
            }
            WIDGET.set(hwnd);
        }
        let fraction = saved
            .filter(|(name, _)| *name == device_name(area.device))
            .map_or(u16::MAX, |(_, fraction)| fraction);
        let x = area.first
            + (i64::from(area.last - area.first) * i64::from(fraction) / i64::from(u16::MAX))
                as i32;
        place(hwnd, area, x);
    }
}

fn snap(area: Area, x: i32) -> i32 {
    let x = x.clamp(area.first, area.last);
    if let Some((before, after)) = area.gap
        && x > before
        && x < after
    {
        if x - before <= after - x {
            before
        } else {
            after
        }
    } else {
        x
    }
}

pub fn background_color() -> Option<u32> {
    BACKDROP.get().and_then(|backdrop| backdrop.rgb)
}

fn update_backdrop(area: Area, x: i32) {
    let bounds = area.screen;
    if BACKDROP.get().is_some_and(|old| {
        old.bar == area.bar
            && old.rect.left == bounds.left
            && old.rect.right == bounds.right
            && old.rect.top == bounds.top
            && old.rect.bottom == bounds.bottom
    }) {
        return;
    }
    let mut colors = [0u32; 12];
    let mut count = 0;
    let height = bounds.bottom - bounds.top;
    unsafe {
        let screen = GetDC(null_mut());
        if !screen.is_null() {
            let offsets = [height / 5, height * 2 / 5, height * 3 / 4];
            for offset in offsets {
                for sample_x in [
                    x - offset,
                    x - height - offset,
                    x + area.width + offset,
                    x + area.width + height + offset,
                ] {
                    let point = POINT {
                        x: sample_x,
                        y: bounds.top + height / 6,
                    };
                    if point.x <= bounds.left || point.x >= bounds.right {
                        continue;
                    }
                    let hit = WindowFromPoint(point);
                    if hit != area.bar && GetAncestor(hit, GA_ROOT) != area.bar {
                        continue;
                    }
                    let bgr = GetPixel(screen, point.x, point.y);
                    if bgr != u32::MAX {
                        colors[count] =
                            ((bgr & 255) << 16) | (bgr & 0x00ff00) | ((bgr >> 16) & 255);
                        count += 1;
                    }
                }
            }
            ReleaseDC(null_mut(), screen);
        }
    }
    let rgb = if count >= 2 {
        colors[..count]
            .sort_unstable_by_key(|rgb| (rgb >> 16) * 3 + (rgb >> 8 & 255) * 6 + (rgb & 255));
        Some(colors[count / 2])
    } else {
        None
    };
    BACKDROP.set(Some(Backdrop {
        bar: area.bar,
        rect: bounds,
        rgb,
    }));
    repaint();
}

fn place(hwnd: HWND, area: Area, x: i32) {
    let x = snap(area, x);
    update_backdrop(area, x);
    unsafe {
        let existing = rect(hwnd);
        let same_size = existing
            .is_some_and(|r| r.right - r.left == area.width && r.bottom - r.top == area.height);
        let shown = IsWindowVisible(hwnd) != 0;
        if shown && same_size && existing.is_some_and(|r| r.left == x && r.top == area.top) {
            return;
        }
        SetWindowPos(
            hwnd,
            HWND_TOP,
            x,
            area.top,
            area.width,
            area.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        if !shown || !same_size {
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

fn areas() -> Vec<Area> {
    let mut result = Vec::new();
    unsafe {
        result.extend(area(FindWindowW(w!("Shell_TrayWnd"), null())));
        let mut bar = null_mut();
        loop {
            bar = FindWindowExW(null_mut(), bar, w!("Shell_SecondaryTrayWnd"), null());
            if bar.is_null() {
                break;
            }
            result.extend(area(bar));
        }
    }
    result
}

fn area(bar: HWND) -> Option<Area> {
    let screen = rect(bar)?;
    let bar_height = screen.bottom - screen.top;
    unsafe {
        if IsWindowVisible(bar) == 0 || screen.right - screen.left <= bar_height {
            return None;
        }
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of_val(&info) as u32;
        if GetMonitorInfoW(
            MonitorFromWindow(bar, MONITOR_DEFAULTTONULL),
            &mut info.monitorInfo,
        ) == 0
        {
            return None;
        }
        let monitor = info.monitorInfo.rcMonitor;
        let dpi = GetDpiForWindow(bar).max(96) as i32;
        let scale = |value: i32| (value * dpi + 48) / 96;
        let (width, percentage) = CONFIG.with_borrow(|c| (i32::from(c.width), i32::from(c.scale)));
        let width = scale(width) * percentage / 100;
        let height = (scale(widget::HEIGHT) * percentage / 100).min(bar_height - scale(6));
        let screen_y = screen.top.max(monitor.top);
        let visible = screen.bottom.min(monitor.bottom) - screen_y;
        if height < scale(15) || visible < height {
            return None;
        }
        let edge = [
            w!("TrayNotifyWnd"),
            w!("ClockButton"),
            w!("TrayClockWClass"),
        ]
        .into_iter()
        .filter_map(|class| rect(FindWindowExW(bar, null_mut(), class, null())))
        .filter(|r| r.left > screen.left && r.left < screen.right && r.right > r.left)
        .map(|r| r.left)
        .min()
        .or_else(|| crate::tray_bounds::tray_left(bar, screen))?
        .min(monitor.right);
        let spacing = scale(6);
        let mut first = screen.left.max(monitor.left) + spacing;
        let mut last = edge - spacing - width;
        let mut gap = None;
        let netspeed = FindWindowW(w!("NetSpeed.Widget"), null());
        if !netspeed.is_null()
            && IsWindowVisible(netspeed) != 0
            && let Some(bounds) = rect(netspeed)
            && bounds.right > screen.left
            && bounds.left < edge
            && bounds.bottom > screen.top
            && bounds.top < screen.bottom
        {
            let before = bounds.left - spacing - width;
            let after = bounds.right + spacing;
            if before < first {
                first = first.max(after);
            } else if after > last {
                last = last.min(before);
            } else {
                gap = Some((before, after));
            }
        }
        (last >= first).then_some(Area {
            bar,
            screen,
            first,
            last,
            width,
            height,
            device: info.szDevice,
            gap,
            top: (screen.top + (bar_height - height) / 2)
                .clamp(screen_y, screen_y + visible - height),
        })
    }
}

pub fn rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    (!hwnd.is_null() && unsafe { GetWindowRect(hwnd, &mut r) } != 0).then_some(r)
}

fn cursor() -> Option<POINT> {
    let mut p = POINT::default();
    (unsafe { GetCursorPos(&mut p) } != 0).then_some(p)
}
