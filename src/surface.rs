use std::{
    ptr::{null, null_mut},
    slice,
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, SIZE},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
};

pub const SAMPLES: i32 = 3;

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u32,
}

impl Dib {
    fn new(width: i32, height: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut pixels = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Self {
                dc,
                bitmap,
                previous,
                pixels: pixels.cast(),
            })
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

pub fn present(
    hwnd: HWND,
    width: i32,
    height: i32,
    radius: i32,
    opacity: u8,
    draw: impl FnOnce(HDC, i32, i32),
) {
    let (hi_width, hi_height) = (width * SAMPLES, height * SAMPLES);
    let Some(high) = Dib::new(hi_width, hi_height) else {
        return;
    };
    let Some(output) = Dib::new(width, height) else {
        return;
    };
    draw(high.dc, hi_width, hi_height);
    unsafe {
        GdiFlush();
        let source = slice::from_raw_parts(high.pixels, (hi_width * hi_height) as usize);
        let target = slice::from_raw_parts_mut(output.pixels, (width * height) as usize);
        downsample(source, target, width, height, radius);
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let origin = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: (u16::from(opacity) * 255 / 100) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        UpdateLayeredWindow(
            hwnd,
            null_mut(),
            null(),
            &size,
            output.dc,
            &origin,
            0,
            &blend,
            ULW_ALPHA,
        );
    }
}

fn downsample(source: &[u32], target: &mut [u32], width: i32, height: i32, radius: i32) {
    let stride = width * SAMPLES;
    let samples = (SAMPLES * SAMPLES) as u32;
    // Double the supersampled coordinates to test each subpixel at its center.
    let radius = radius.min(width / 2).min(height / 2) * SAMPLES * 2;
    let right = stride * 2 - radius;
    let bottom = height * SAMPLES * 2 - radius;
    for (index, out) in target.iter_mut().enumerate() {
        let x = index as i32 % width;
        let y = index as i32 / width;
        let (mut red, mut green, mut blue, mut coverage) = (0, 0, 0, 0);
        for sy in y * SAMPLES..(y + 1) * SAMPLES {
            let dy = (radius - sy * 2 - 1).max(sy * 2 + 1 - bottom).max(0);
            for sx in x * SAMPLES..(x + 1) * SAMPLES {
                let dx = (radius - sx * 2 - 1).max(sx * 2 + 1 - right).max(0);
                if dx * dx + dy * dy <= radius * radius {
                    let rgb = source[(sy * stride + sx) as usize];
                    red += (rgb >> 16) & 255;
                    green += (rgb >> 8) & 255;
                    blue += rgb & 255;
                    coverage += 255;
                }
            }
        }
        *out = (coverage / samples) << 24
            | (red / samples) << 16
            | (green / samples) << 8
            | (blue / samples);
    }
}
