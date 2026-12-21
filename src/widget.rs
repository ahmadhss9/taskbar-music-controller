use crate::{
    config::{CONFIG, Finish, wide},
    icons::{self, Glyph},
    media::Control,
    surface::{self, SAMPLES},
    taskbar::{self, SNAPSHOT},
    volume,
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

pub const COMPACT_WIDTH: i32 = 196;
pub const HEIGHT: i32 = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Source,
    Transport(Control),
    Timeline,
    Volume,
}

const CONTROLS: [Target; 4] = [
    Target::Transport(Control::Previous),
    Target::Transport(Control::PlayPause),
    Target::Transport(Control::Next),
    Target::Volume,
];

struct Layout {
    height: i32,
    divider: i32,
    controls_left: i32,
    controls_right: i32,
    row: i32,
    rail_y: i32,
    rail_left: i32,
    rail_right: i32,
}

impl Layout {
    fn new(width: i32, height: i32, details: bool, unit: i32) -> Self {
        let divider = height + unit;
        let left = if details {
            (width - height * 3).max(divider + 4 * unit)
        } else {
            divider + 3 * unit
        };
        let right = (width - (height / 9).max(2 * unit)).max(left + 4 * unit);
        let pad = ((right - left) / 9).max(2 * unit);
        Self {
            height,
            divider,
            controls_left: left,
            controls_right: right,
            row: height * 39 / 100,
            rail_y: height * 80 / 100,
            rail_left: left + pad,
            rail_right: right - pad,
        }
    }

    fn center(&self, index: usize) -> i32 {
        self.controls_left + (self.controls_right - self.controls_left) * (2 * index as i32 + 1) / 8
    }

    fn target(&self, x: i32, y: i32) -> Target {
        if x < self.controls_left {
            Target::Source
        } else if y >= (self.row + self.rail_y) / 2 + 2 {
            Target::Timeline
        } else {
            let index = ((x - self.controls_left) * 4 / (self.controls_right - self.controls_left))
                .clamp(0, 3) as usize;
            CONTROLS[index]
        }
    }

    fn fraction(&self, x: i32) -> f64 {
        let track_width = (self.rail_right - self.rail_left).max(1);
        f64::from((x - self.rail_left).clamp(0, track_width)) / f64::from(track_width)
    }
}

thread_local! {
    static HOVER: Cell<Option<Target>> = const { Cell::new(None) };
}

pub fn target(hwnd: HWND, point: POINT) -> Option<Target> {
    let r = taskbar::rect(hwnd)?;
    if point.x < r.left || point.x >= r.right || point.y < r.top || point.y >= r.bottom {
        return None;
    }
    let details = CONFIG.with_borrow(|c| c.track_details);
    Some(
        Layout::new(r.right - r.left, r.bottom - r.top, details, 1)
            .target(point.x - r.left, point.y - r.top),
    )
}

pub fn seek_fraction(hwnd: HWND, screen_x: i32) -> Option<f64> {
    let r = taskbar::rect(hwnd)?;
    let details = CONFIG.with_borrow(|c| c.track_details);
    Some(Layout::new(r.right - r.left, r.bottom - r.top, details, 1).fraction(screen_x - r.left))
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

pub fn paint(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let mut r = RECT::default();
    unsafe {
        BeginPaint(hwnd, &mut paint);
        GetClientRect(hwnd, &mut r);
    }
    if r.right > 0 && r.bottom > 0 {
        let radius = (r.bottom * 22 / 100).max(4);
        let opacity = CONFIG.with_borrow(|c| {
            let preset = match c.finish {
                Finish::Solid => 100,
                Finish::Glass => 91,
                Finish::Translucent => 77,
            };
            (u16::from(c.opacity) * preset / 100).max(1) as u8
        });
        surface::present(
            hwnd,
            r.right,
            r.bottom,
            radius,
            opacity,
            |dc, width, height| {
                draw(dc, width, height, radius * SAMPLES, SAMPLES);
            },
        );
    }
    unsafe { EndPaint(hwnd, &paint) };
}

fn rgb(value: u32) -> u32 {
    ((value & 0xff) << 16) | (value & 0x00ff00) | ((value >> 16) & 0xff)
}

fn mix(base: u32, tint: u32, amount: u32) -> u32 {
    [0, 8, 16].into_iter().fold(0, |value, shift| {
        let a = (base >> shift) & 255;
        let b = (tint >> shift) & 255;
        value | (((a * (100 - amount) + b * amount) / 100) << shift)
    })
}

struct Palette {
    panel: u32,
    border: u32,
    text: u32,
    quiet: u32,
    disabled: u32,
    divider: u32,
    track: u32,
    hover: u32,
    badge: [u32; 2],
    play: u32,
    accent: u32,
}

impl Palette {
    fn new(light: bool, accent: u32) -> Self {
        if light {
            Self {
                panel: 0xF4F6FA,
                border: 0xD8E0EC,
                text: 0x26364C,
                quiet: 0x5D6D82,
                disabled: 0x8793A5,
                divider: 0xD9E1ED,
                track: 0xD5DDE9,
                hover: 0xE4EBF5,
                badge: [0xE2EAF8, 0xD5E4F9],
                play: mix(0xE3EBF7, accent, 24),
                accent: mix(0x1C4B7B, accent, 28),
            }
        } else {
            Self {
                panel: 0x222836,
                border: 0x40495D,
                text: 0xEEF3FB,
                quiet: 0xBCC7D8,
                disabled: 0x838D9F,
                divider: 0x3C465B,
                track: 0x505B70,
                hover: 0x38455C,
                badge: [0x304764, 0x3C4772],
                play: mix(0x354358, accent, 17),
                accent: mix(0xBCD4FB, accent, 62),
            }
        }
    }
}

fn draw(dc: HDC, width: i32, height: i32, radius: i32, unit: i32) {
    CONFIG.with_borrow(|cfg| {
        SNAPSHOT.with_borrow(|state| unsafe {
            let light = cfg.light();
            let p = Palette::new(light, cfg.accent);
            fill(
                dc,
                RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                },
                rgb(p.border),
            );
            let panel = match cfg.finish {
                Finish::Solid => [p.panel; 2],
                Finish::Glass => [
                    mix(
                        p.panel,
                        if light { 0xFFFFFF } else { 0x9BB0D6 },
                        if light { 74 } else { 17 },
                    ),
                    mix(
                        p.panel,
                        if light { 0xA7C0E9 } else { 0x141929 },
                        if light { 18 } else { 33 },
                    ),
                ],
                Finish::Translucent => {
                    [mix(p.panel, if light { 0xFFFFFF } else { 0x101725 }, 16); 2]
                }
            };
            gradient(
                dc,
                RECT {
                    left: unit,
                    top: unit,
                    right: width - unit,
                    bottom: height - unit,
                },
                ((radius - unit) * 2).max(1),
                panel,
                GRADIENT_FILL_RECT_V,
            );

            let layout = Layout::new(width, height, cfg.track_details, unit);
            let status = HOVER.get();
            let sx = height / 2 + unit / 2;
            let sy = height / 2;
            let radius = height * 34 / 100;
            let square = RECT {
                left: sx - radius,
                top: sy - radius,
                right: sx + radius,
                bottom: sy + radius,
            };
            let badge = if status == Some(Target::Source) {
                p.badge.map(|shade| mix(shade, p.accent, 19))
            } else {
                p.badge
            };
            gradient(dc, square, height * 30 / 100, badge, GRADIENT_FILL_RECT_V);
            if cfg.app_icon && state.icon.0 != 0 {
                let size = height * 50 / 100;
                DrawIconEx(
                    dc,
                    sx - size / 2,
                    sy - size / 2,
                    state.icon.0 as _,
                    size,
                    size,
                    0,
                    null_mut(),
                    DI_NORMAL,
                );
            } else {
                icons::draw(dc, Glyph::Music, sx, sy, height * 44 / 100, rgb(p.text));
            }
            if state.sources.len() > 1 {
                let x = square.right - 2 * unit;
                let y = square.bottom - 2 * unit;
                circle(dc, x, y, 3 * unit, rgb(p.panel));
                circle(dc, x, y, 2 * unit, rgb(p.accent));
            }
            fill(
                dc,
                RECT {
                    left: layout.divider,
                    right: layout.divider + unit,
                    top: height * 24 / 100,
                    bottom: height * 76 / 100,
                },
                rgb(p.divider),
            );

            let y = layout.row;
            for (index, &target) in CONTROLS.iter().enumerate() {
                let x = layout.center(index);
                let enabled = match target {
                    Target::Transport(action) => state.enabled(action),
                    _ => true,
                };
                let primary = target == Target::Transport(Control::PlayPause);
                let hot = status == Some(target) && enabled;
                if primary || hot {
                    let fill = if primary && hot {
                        mix(p.play, p.accent, 22)
                    } else if primary {
                        p.play
                    } else {
                        p.hover
                    };
                    circle(
                        dc,
                        x,
                        y,
                        height * if primary { 26 } else { 23 } / 100,
                        rgb(fill),
                    );
                }
                let ink = rgb(if enabled { p.text } else { p.disabled });
                let icon_size = height * if primary { 41 } else { 39 } / 100;
                let glyph = match target {
                    Target::Transport(Control::Previous) => Glyph::Previous,
                    Target::Transport(Control::Next) => Glyph::Next,
                    Target::Transport(Control::PlayPause) if state.playing => Glyph::Pause,
                    Target::Transport(Control::PlayPause) => Glyph::Play,
                    Target::Volume => {
                        if let Some(level) = volume::feedback() {
                            let size = (height * 29 / 100).clamp(6 * unit, 20 * unit);
                            let half = (layout.controls_right - layout.controls_left) / 8;
                            label(
                                dc,
                                &format!("{level}%"),
                                ink,
                                size,
                                FW_SEMIBOLD,
                                DT_CENTER,
                                RECT {
                                    left: x - half,
                                    top: y - size,
                                    right: x + half,
                                    bottom: y + size,
                                },
                            );
                            continue;
                        }
                        Glyph::Speaker
                    }
                    _ => continue,
                };
                icons::draw(dc, glyph, x, y, icon_size, ink);
            }

            let time = state.timeline.as_ref();
            let seekable = time.is_some_and(|time| time.seekable());
            let preview = taskbar::seek_preview();
            let active = seekable && (preview.is_some() || status == Some(Target::Timeline));
            let position = preview.or_else(|| time.map(|time| time.fraction()));
            timeline(dc, &layout, &p, position, seekable, active, unit);

            if cfg.track_details {
                let left = layout.divider + (height / 5).max(5 * unit);
                let right = layout.controls_left - 4 * unit;
                if right > left + 8 * unit {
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
                    let size =
                        (height * i32::from(cfg.text_size) / HEIGHT).clamp(8 * unit, 23 * unit);
                    let split = height >= 27 * unit && !byline.is_empty() && byline != title;
                    label(
                        dc,
                        title,
                        rgb(p.text),
                        size,
                        FW_SEMIBOLD,
                        DT_LEFT,
                        RECT {
                            left,
                            right,
                            top: if split { height / 2 - size - unit } else { 0 },
                            bottom: if split { height / 2 + unit } else { height },
                        },
                    );
                    if split {
                        label(
                            dc,
                            byline,
                            rgb(p.quiet),
                            (size - 2 * unit).max(8 * unit),
                            FW_NORMAL,
                            DT_LEFT,
                            RECT {
                                left,
                                right,
                                top: height / 2 + unit,
                                bottom: (height / 2 + size + 2 * unit).min(height),
                            },
                        );
                    }
                }
            }
        })
    });
}

unsafe fn timeline(
    dc: HDC,
    layout: &Layout,
    p: &Palette,
    fraction: Option<f64>,
    seekable: bool,
    active: bool,
    unit: i32,
) {
    let left = layout.rail_left;
    let right = layout.rail_right;
    let y = layout.rail_y;
    let thickness = (layout.height / 19).max(unit) + i32::from(active) * unit;
    let top = y - thickness / 2;
    let bottom = top + thickness;
    let base = if fraction.is_some() {
        p.track
    } else {
        mix(p.track, p.panel, 35)
    };
    unsafe {
        rounded(
            dc,
            RECT {
                left,
                top,
                right,
                bottom,
            },
            thickness,
            rgb(base),
        );
        if let Some(fraction) = fraction {
            let x = left + (f64::from(right - left) * fraction).round() as i32;
            let color = rgb(if seekable { p.accent } else { p.quiet });
            if x > left {
                rounded(
                    dc,
                    RECT {
                        left,
                        top,
                        right: x,
                        bottom,
                    },
                    thickness,
                    color,
                );
            }
            if seekable {
                let radius = (layout.height / 14).max(2 * unit) + i32::from(active) * unit;
                circle(dc, x, y, radius, color);
            }
        }
    }
}

unsafe fn fill(dc: HDC, bounds: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &bounds, brush);
        DeleteObject(brush);
    }
}

unsafe fn gradient(dc: HDC, bounds: RECT, round: i32, shades: [u32; 2], direction: GRADIENT_FILL) {
    unsafe {
        if shades[0] == shades[1] {
            rounded(dc, bounds, round, rgb(shades[0]));
            return;
        }
        let region = CreateRoundRectRgn(
            bounds.left,
            bounds.top,
            bounds.right,
            bounds.bottom,
            round,
            round,
        );
        if region.is_null() {
            return;
        }
        let saved = SaveDC(dc);
        if saved != 0 {
            ExtSelectClipRgn(dc, region, RGN_AND);
            let vertex = |x, y, shade: u32| TRIVERTEX {
                x,
                y,
                Red: ((shade >> 16) & 255) as u16 * 256,
                Green: ((shade >> 8) & 255) as u16 * 256,
                Blue: (shade & 255) as u16 * 256,
                Alpha: 0,
            };
            let vertices = [
                vertex(bounds.left, bounds.top, shades[0]),
                vertex(bounds.right, bounds.bottom, shades[1]),
            ];
            let mesh = GRADIENT_RECT {
                UpperLeft: 0,
                LowerRight: 1,
            };
            GdiGradientFill(
                dc,
                vertices.as_ptr(),
                2,
                (&mesh as *const GRADIENT_RECT).cast(),
                1,
                direction,
            );
            RestoreDC(dc, saved);
        }
        DeleteObject(region);
    }
}

unsafe fn circle(dc: HDC, x: i32, y: i32, radius: i32, color: u32) {
    unsafe {
        rounded(
            dc,
            RECT {
                left: x - radius,
                top: y - radius,
                right: x + radius,
                bottom: y + radius,
            },
            radius * 2,
            color,
        );
    }
}

unsafe fn rounded(dc: HDC, bounds: RECT, round: i32, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        RoundRect(
            dc,
            bounds.left,
            bounds.top,
            bounds.right,
            bounds.bottom,
            round,
            round,
        );
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

unsafe fn label(
    dc: HDC,
    text: &str,
    ink: u32,
    size: i32,
    weight: u32,
    alignment: u32,
    mut bounds: RECT,
) {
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
            ANTIALIASED_QUALITY as u32,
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
            alignment | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        DeleteObject(font);
    }
}
