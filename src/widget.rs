use crate::{
    config::{CONFIG, wide},
    media::Control,
    taskbar::{self, SNAPSHOT},
};
use std::{
    cell::Cell,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::*,
        UI::{
            Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent},
            WindowsAndMessaging::*,
        },
    },
    w,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Source,
    Transport(Control),
    Volume,
}

const TARGETS: [Target; 5] = [
    Target::Source,
    Target::Transport(Control::Previous),
    Target::Transport(Control::PlayPause),
    Target::Transport(Control::Next),
    Target::Volume,
];

thread_local! {
    static HOVER: Cell<Option<Target>> = const { Cell::new(None) };
    static SHAPE: Cell<(usize, i32, i32, u8)> = const { Cell::new((0, 0, 0, 0)) };
}

fn centers(width: i32, height: i32, details: bool) -> [i32; 5] {
    let half = height * 49 / 100;
    let step = if details {
        (height * 85 / 100).min(width / 5)
    } else {
        (width - 2 * half) / 4
    };
    [
        half,
        width - half - step * 3,
        width - half - step * 2,
        width - half - step,
        width - half,
    ]
}

pub fn target(hwnd: HWND, point: POINT) -> Option<Target> {
    let bounds = taskbar::rect(hwnd)?;
    if point.x < bounds.left
        || point.x >= bounds.right
        || point.y < bounds.top
        || point.y >= bounds.bottom
    {
        return None;
    }
    let details = CONFIG.with_borrow(|c| c.track_details);
    let centers = centers(
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
        details,
    );
    centers
        .windows(2)
        .position(|p| point.x - bounds.left < (p[0] + p[1]) / 2)
        .map_or(Some(Target::Volume), |index| Some(TARGETS[index]))
}

pub fn hover(hwnd: HWND, next: Option<Target>) {
    if HOVER.replace(next) != next {
        unsafe {
            if next.is_some() {
                let mut event = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut event);
            }
            InvalidateRect(hwnd, null(), 0);
        }
    }
}

pub fn shape(hwnd: HWND, width: i32, height: i32, opacity: u8) {
    let settings = (hwnd as usize, width, height, opacity);
    let last = SHAPE.replace(settings);
    unsafe {
        if (last.0, last.1, last.2) != (settings.0, width, height) {
            let region =
                CreateRoundRectRgn(0, 0, width, height, height * 68 / 100, height * 68 / 100);
            if !region.is_null() && SetWindowRgn(hwnd, region, 1) == 0 {
                DeleteObject(region);
            }
        }
        if last.0 != settings.0 || last.3 != opacity {
            SetLayeredWindowAttributes(hwnd, 0, (u16::from(opacity) * 255 / 100) as u8, LWA_ALPHA);
        }
    }
}

pub fn paint(hwnd: HWND) {
    unsafe {
        let mut paint = PAINTSTRUCT::default();
        let window_dc = BeginPaint(hwnd, &mut paint);
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r);
        let (width, height) = (r.right, r.bottom);
        if width > 0 && height > 0 {
            let buffer = CreateCompatibleDC(window_dc);
            let bitmap = CreateCompatibleBitmap(window_dc, width, height);
            if !buffer.is_null() && !bitmap.is_null() {
                let old = SelectObject(buffer, bitmap);
                draw(buffer, width, height);
                BitBlt(window_dc, 0, 0, width, height, buffer, 0, 0, SRCCOPY);
                SelectObject(buffer, old);
            } else {
                draw(window_dc, width, height);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !buffer.is_null() {
                DeleteDC(buffer);
            }
        }
        EndPaint(hwnd, &paint);
    }
}

fn color(rgb: u32) -> u32 {
    ((rgb & 0xff) << 16) | (rgb & 0x00ff00) | ((rgb >> 16) & 0xff)
}

fn draw(dc: HDC, width: i32, height: i32) {
    CONFIG.with_borrow(|cfg| {
        SNAPSHOT.with_borrow(|state| unsafe {
            let light = cfg.light();
            let (base, border, text, quiet, disabled, hover_color, badge) = if light {
                (
                    0xF7F9FB, 0xD3D9E0, 0x202932, 0x566575, 0x919DA9, 0xE1E8EF, 0xE5ECF3,
                )
            } else {
                (
                    0x20272F, 0x3D4955, 0xF4F7FA, 0xADC0D0, 0x7C8B99, 0x384653, 0x2C3843,
                )
            };
            let accent = color(cfg.accent);
            let play_text =
                if (cfg.accent >> 16 & 255) * 3 + (cfg.accent >> 8 & 255) * 6 + (cfg.accent & 255)
                    >= 1280
                {
                    color(0x12261D)
                } else {
                    color(0xFFFFFF)
                };
            let background = CreateSolidBrush(color(border));
            FillRect(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
                background,
            );
            DeleteObject(background);
            pill(
                dc,
                1,
                1,
                width - 1,
                height - 1,
                height * 68 / 100,
                color(base),
            );

            let positions = centers(width, height, cfg.track_details);
            let y = height / 2;
            let radius = (height * 36 / 100).max(4);
            let status = HOVER.get();
            for (index, &target) in TARGETS.iter().enumerate() {
                let x = positions[index];
                let enabled = match target {
                    Target::Transport(action) => state.enabled(action),
                    _ => true,
                };
                let primary = target == Target::Transport(Control::PlayPause);
                let hot = status == Some(target) && enabled;
                if primary || hot || target == Target::Source {
                    let fill = if primary && enabled {
                        accent
                    } else if hot {
                        color(hover_color)
                    } else {
                        color(badge)
                    };
                    let size = radius + i32::from(primary && hot);
                    pill(
                        dc,
                        x - size,
                        y - size,
                        x + size + 1,
                        y + size + 1,
                        size * 2,
                        fill,
                    );
                }
                let ink = if !enabled {
                    color(disabled)
                } else if primary {
                    play_text
                } else {
                    color(text)
                };
                let unit = (height / 7).max(2);
                match target {
                    Target::Source => {
                        if cfg.app_icon && state.icon.0 != 0 {
                            let size = (height * 46 / 100).max(8);
                            DrawIconEx(
                                dc,
                                x - size / 2,
                                y - size / 2,
                                state.icon.0 as _,
                                size,
                                size,
                                0,
                                null_mut(),
                                DI_NORMAL,
                            );
                        } else {
                            lines(
                                dc,
                                color(quiet),
                                &[
                                    POINT {
                                        x: x - unit,
                                        y: y + unit,
                                    },
                                    POINT {
                                        x: x - unit,
                                        y: y - unit,
                                    },
                                    POINT {
                                        x: x + unit,
                                        y: y - unit * 3 / 2,
                                    },
                                    POINT {
                                        x: x + unit,
                                        y: y + unit / 2,
                                    },
                                ],
                            );
                            pill(
                                dc,
                                x - unit * 2,
                                y + unit / 2,
                                x - unit + 1,
                                y + unit + 2,
                                unit,
                                color(quiet),
                            );
                            pill(dc, x, y, x + unit + 1, y + unit / 2 + 2, unit, color(quiet));
                        }
                        if state.sources.len() > 1 {
                            pill(
                                dc,
                                x + radius - 4,
                                y + radius - 4,
                                x + radius + 2,
                                y + radius + 2,
                                6,
                                accent,
                            );
                        }
                    }
                    Target::Transport(Control::PlayPause) if state.playing => {
                        for edge in [x - unit, x + unit / 3] {
                            pill(
                                dc,
                                edge,
                                y - unit,
                                edge + (unit * 2 / 3).max(1),
                                y + unit + 1,
                                1,
                                ink,
                            );
                        }
                    }
                    Target::Transport(action) => {
                        let direction = if action == Control::Previous { -1 } else { 1 };
                        let shift = if primary { unit / 3 } else { 0 };
                        polygon(
                            dc,
                            ink,
                            &[
                                POINT {
                                    x: x + shift - direction * unit,
                                    y: y - unit,
                                },
                                POINT {
                                    x: x + shift + direction * unit,
                                    y,
                                },
                                POINT {
                                    x: x + shift - direction * unit,
                                    y: y + unit,
                                },
                            ],
                        );
                        if !primary {
                            let edge = x + direction * (unit + 2);
                            pill(dc, edge - 1, y - unit, edge + 1, y + unit + 1, 1, ink);
                        }
                    }
                    Target::Volume => {
                        polygon(
                            dc,
                            ink,
                            &[
                                POINT {
                                    x: x - unit - 2,
                                    y: y - unit / 2,
                                },
                                POINT {
                                    x: x - unit,
                                    y: y - unit / 2,
                                },
                                POINT { x, y: y - unit },
                                POINT { x, y: y + unit },
                                POINT {
                                    x: x - unit,
                                    y: y + unit / 2,
                                },
                                POINT {
                                    x: x - unit - 2,
                                    y: y + unit / 2,
                                },
                            ],
                        );
                        lines(
                            dc,
                            ink,
                            &[
                                POINT {
                                    x: x + 2,
                                    y: y - unit,
                                },
                                POINT {
                                    x: x + unit,
                                    y: y - unit / 2,
                                },
                                POINT {
                                    x: x + unit,
                                    y: y + unit / 2,
                                },
                                POINT {
                                    x: x + 2,
                                    y: y + unit,
                                },
                            ],
                        );
                    }
                }
            }
            if cfg.track_details {
                let left = positions[0] + radius + 6;
                let right = positions[1] - radius - 4;
                if right > left {
                    let title = if !state.track.title.is_empty() {
                        &state.track.title
                    } else if state.selected.is_some() {
                        &state.name
                    } else if state.ready {
                        "Nothing playing"
                    } else {
                        "Connecting…"
                    };
                    let byline = if state.track.artist.is_empty() {
                        &state.name
                    } else {
                        &state.track.artist
                    };
                    let size = (height * i32::from(cfg.text_size) / 34).clamp(8, 23);
                    let split = height >= 27 && !byline.is_empty() && byline != title;
                    label(
                        dc,
                        title,
                        color(text),
                        size,
                        FW_SEMIBOLD,
                        RECT {
                            left,
                            right,
                            top: if split { y - size - 1 } else { 0 },
                            bottom: if split { y + 1 } else { height },
                        },
                    );
                    if split {
                        label(
                            dc,
                            byline,
                            color(quiet),
                            (size - 2).max(8),
                            FW_NORMAL,
                            RECT {
                                left,
                                right,
                                top: y + 1,
                                bottom: (y + size + 2).min(height),
                            },
                        );
                    }
                }
            }
        })
    });
}

unsafe fn pill(dc: HDC, left: i32, top: i32, right: i32, bottom: i32, round: i32, fill: u32) {
    unsafe {
        let brush = CreateSolidBrush(fill);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        RoundRect(dc, left, top, right, bottom, round, round);
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

unsafe fn polygon(dc: HDC, fill: u32, points: &[POINT]) {
    unsafe {
        let brush = CreateSolidBrush(fill);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        Polygon(dc, points.as_ptr(), points.len() as i32);
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

unsafe fn lines(dc: HDC, ink: u32, points: &[POINT]) {
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, ink);
        let old = SelectObject(dc, pen);
        Polyline(dc, points.as_ptr(), points.len() as i32);
        SelectObject(dc, old);
        DeleteObject(pen);
    }
}

unsafe fn label(dc: HDC, text: &str, ink: u32, size: i32, weight: u32, mut bounds: RECT) {
    unsafe {
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, ink);
        let mut text = wide(text);
        DrawTextW(
            dc,
            text.as_mut_ptr(),
            -1,
            &mut bounds,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        DeleteObject(font);
    }
}
