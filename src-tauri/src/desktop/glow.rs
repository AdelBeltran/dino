//! Luz de neón detrás de la isla, en una ventana en capas transparente de verdad (port de glow.py).
//! Late suave con el color de la mascota; parpadea en rojo (alerta) o ámbar (recordatorio).

use super::shell::{self, STATE};
use super::win32::{self, h};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, PeekMessageW, SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow,
    HWND_TOPMOST, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const MARGIN: i32 = 24;

fn color_of(name: &str) -> (u8, u8, u8) {
    match name {
        "dino" => (126, 214, 160),
        "panter" => (242, 193, 78),
        "atlas" => (255, 138, 42),
        "alerta" => (255, 42, 48),
        "recordatorio" => (255, 196, 36),
        _ => (180, 195, 244),
    }
}

/// Dónde va la luz: (x, y, w, h, color) en píxeles de pantalla, o nada si la isla no se ve.
fn spot() -> Option<(i32, i32, i32, i32, String)> {
    let (pill, color) = {
        let st = STATE.lock();
        if !st.away || st.drag.is_some() {
            return None;
        }
        let color = if !st.alerta.is_empty() {
            if st.alerta_tipo == "tarea" { "recordatorio".to_string() } else { "alerta".to_string() }
        } else if st.mascot.is_empty() {
            "luna".to_string()
        } else {
            st.mascot.clone()
        };
        (st.pill?, color)
    };
    let hwnd = super::windows::island_hwnd()?;
    if !win32::is_visible(hwnd) {
        return None;
    }
    let (wx, wy, _, _) = win32::rect(hwnd);
    let (left, top, width, height) = pill;
    Some((wx + left, wy + top, width, height, color))
}

/// Máscara de una píldora (rectángulo redondeado) agrandada `grow` px.
fn pill_mask(full_w: usize, full_h: usize, width: i32, height: i32, grow: i32) -> Vec<f32> {
    let (x0, y0) = ((MARGIN - grow) as f32, (MARGIN - grow) as f32);
    let (x1, y1) = ((MARGIN + width + grow - 1) as f32, (MARGIN + height + grow - 1) as f32);
    let r = ((height / 2 + grow) as f32).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
    let mut out = vec![0.0f32; full_w * full_h];
    for y in 0..full_h {
        let py = y as f32 + 0.5;
        if py < y0 || py > y1 + 1.0 {
            continue;
        }
        for x in 0..full_w {
            let px = x as f32 + 0.5;
            if px < x0 || px > x1 + 1.0 {
                continue;
            }
            let cx = px.clamp(x0 + r, x1 + 1.0 - r);
            let cy = py.clamp(y0 + r, y1 + 1.0 - r);
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            if d <= r {
                out[y * full_w + x] = 255.0;
            }
        }
    }
    out
}

fn gaussian_blur(data: &mut [f32], w: usize, h: usize, sigma: f32) {
    let radius = (sigma * 3.0).ceil() as isize;
    let kernel: Vec<f32> = (-radius..=radius).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = kernel.iter().sum();
    let kernel: Vec<f32> = kernel.iter().map(|k| k / sum).collect();
    let mut tmp = vec![0.0f32; data.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (k, weight) in kernel.iter().enumerate() {
                let sx = x as isize + k as isize - radius;
                if sx >= 0 && (sx as usize) < w {
                    acc += data[y * w + sx as usize] * weight;
                }
            }
            tmp[y * w + x] = acc;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (k, weight) in kernel.iter().enumerate() {
                let sy = y as isize + k as isize - radius;
                if sy >= 0 && (sy as usize) < h {
                    acc += tmp[sy as usize * w + x] * weight;
                }
            }
            data[y * w + x] = acc;
        }
    }
}

/// Píxeles BGRA premultiplicados del halo (tres capas difuminadas, como glow_pixels).
fn glow_pixels(width: i32, height: i32, color: (u8, u8, u8)) -> Vec<u8> {
    let (fw, fh) = ((width + MARGIN * 2) as usize, (height + MARGIN * 2) as usize);
    let mut near = pill_mask(fw, fh, width, height, 4);
    gaussian_blur(&mut near, fw, fh, 3.0);
    let mut mid = pill_mask(fw, fh, width, height, 7);
    gaussian_blur(&mut mid, fw, fh, 6.0);
    let mut far = pill_mask(fw, fh, width, height, 10);
    gaussian_blur(&mut far, fw, fh, 10.0);
    let mut out = Vec::with_capacity(fw * fh * 4);
    for i in 0..fw * fh {
        let a = near[i].max(mid[i]).max(far[i] * 0.55).clamp(0.0, 255.0);
        let mul = |c: u8| ((c as f32) * a / 255.0).round() as u8;
        out.extend_from_slice(&[mul(color.2), mul(color.1), mul(color.0), a.round() as u8]);
    }
    out
}

struct Glow {
    hwnd: isize,
    shown: bool,
    size: (i32, i32),
    color: String,
    box_: (i32, i32, i32, i32),
    dc: Option<HDC>,
    bitmap: Option<HBITMAP>,
    old: Option<HGDIOBJ>,
}

impl Glow {
    fn create() -> Option<Self> {
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        let hwnd = unsafe { CreateWindowExW(ex, w!("Static"), w!("Luna brillo"), WS_POPUP, 0, 0, 1, 1, None, None, None, None) }.ok()?;
        Some(Self {
            hwnd: hwnd.0 as isize,
            shown: false,
            size: (0, 0),
            color: String::new(),
            box_: (0, 0, 0, 0),
            dc: None,
            bitmap: None,
            old: None,
        })
    }

    fn release(&mut self) {
        unsafe {
            if let Some(dc) = self.dc.take() {
                if let Some(old) = self.old.take() {
                    SelectObject(dc, old);
                }
                if let Some(bmp) = self.bitmap.take() {
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                }
                let _ = DeleteDC(dc);
            }
        }
        self.bitmap = None;
        self.old = None;
    }

    fn paint(&mut self, width: i32, height: i32, color: &str) -> bool {
        if (width, height) == self.size && color == self.color && self.dc.is_some() {
            return true;
        }
        self.release();
        let (fw, fh) = (width + MARGIN * 2, height + MARGIN * 2);
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let mut info = BITMAPINFO::default();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: fw,
                biHeight: -fh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            ReleaseDC(None, screen);
            let Ok(bitmap) = bitmap else {
                let _ = DeleteDC(dc);
                return false;
            };
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                let _ = DeleteDC(dc);
                return false;
            }
            let data = glow_pixels(width, height, color_of(color));
            std::ptr::copy_nonoverlapping(data.as_ptr(), bits as *mut u8, data.len());
            self.old = Some(SelectObject(dc, HGDIOBJ(bitmap.0)));
            self.dc = Some(dc);
            self.bitmap = Some(bitmap);
        }
        self.size = (width, height);
        self.color = color.to_string();
        true
    }

    fn hide(&mut self) {
        if self.shown {
            unsafe {
                let _ = ShowWindow(h(self.hwnd), SW_HIDE);
            }
            self.shown = false;
        }
    }

    fn tick(&mut self, seconds: f32) {
        let Some((x, y, width, height, color)) = spot() else {
            self.hide();
            return;
        };
        if width < 4 || height < 4 || !self.paint(width, height, &color) {
            return;
        }
        let (fw, fh) = (width + MARGIN * 2, height + MARGIN * 2);
        let (left, top) = (x - MARGIN, y - MARGIN);
        let tau = std::f32::consts::TAU;
        let pulse = if color == "alerta" || color == "recordatorio" {
            if (seconds * tau * 2.4).sin() >= 0.0 { 1.0 } else { 0.08 }
        } else {
            0.8 + 0.2 * (0.5 + 0.5 * (seconds * tau / 1.7).sin())
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (255.0 * pulse) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // Justo debajo de la isla en el orden Z.
        let after = super::windows::island_hwnd().map(h).unwrap_or(HWND_TOPMOST);
        let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        if fw < self.box_.2 || fh < self.box_.3 {
            flags |= SWP_NOCOPYBITS;
        }
        unsafe {
            let _ = SetWindowPos(h(self.hwnd), Some(after), left, top, fw, fh, flags);
            let point = POINT { x: left, y: top };
            let size = SIZE { cx: fw, cy: fh };
            let source = POINT { x: 0, y: 0 };
            let _ = UpdateLayeredWindow(
                h(self.hwnd),
                None,
                Some(&point),
                Some(&size),
                self.dc,
                Some(&source),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
        self.box_ = (left, top, fw, fh);
        self.shown = true;
    }
}

pub fn spawn() {
    std::thread::Builder::new()
        .name("dino-brillo".into())
        .spawn(|| {
            let Some(mut glow) = Glow::create() else {
                tracing::warn!("no pude crear la luz de la isla");
                return;
            };
            let started = Instant::now();
            let mut msg = MSG::default();
            while !shell::quitting() {
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                glow.tick(started.elapsed().as_secs_f32());
                std::thread::sleep(Duration::from_millis(33));
            }
            glow.hide();
            glow.release();
        })
        .ok();
}
