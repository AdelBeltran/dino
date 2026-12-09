//! Ayudas Win32 para la isla (región redondeada, mostrar sin activar, mover) y para el
//! detector de actividad del escritorio. Los HWND viajan como `isize` (son `Send`).

use tauri::WebviewWindow;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn, HGDIOBJ};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetCursorPos, GetWindowLongW, GetWindowRect, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsWindowVisible, SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

pub fn h(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

pub fn hwnd_of(window: &WebviewWindow) -> Option<isize> {
    window.hwnd().ok().map(|hwnd| hwnd.0 as isize).filter(|v| *v != 0)
}

/// Fuera de la barra de tareas y de Alt+Tab, y sin robar el foco (`hide_from_taskbar`).
pub fn tool_window(hwnd: isize) {
    unsafe {
        let style = GetWindowLongW(h(hwnd), GWL_EXSTYLE) as u32;
        let new = (style | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) & !WS_EX_APPWINDOW.0;
        if new != style {
            SetWindowLongW(h(hwnd), GWL_EXSTYLE, new as i32);
        }
    }
}

pub fn show_no_activate(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(h(hwnd), SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(h(hwnd), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

pub fn hide(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(h(hwnd), SW_HIDE);
    }
}

pub fn is_visible(hwnd: isize) -> bool {
    unsafe { IsWindowVisible(h(hwnd)).as_bool() }
}

/// (izquierda, arriba, derecha, abajo) en píxeles físicos.
pub fn rect(hwnd: isize) -> (i32, i32, i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h(hwnd), &mut r);
    }
    (r.left, r.top, r.right, r.bottom)
}

pub fn place(hwnd: isize, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(h(hwnd), None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub fn resize(hwnd: isize, w: i32, height: i32) {
    unsafe {
        let _ = SetWindowPos(h(hwnd), None, 0, 0, w, height, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Región redondeada: sólo la píldora es ventana; lo demás deja pasar los clics.
pub fn shape(hwnd: isize, left: i32, top: i32, right: i32, bottom: i32, radius: i32) {
    unsafe {
        let region = CreateRoundRectRgn(left, top, right + 1, bottom + 1, radius, radius);
        if region.is_invalid() {
            return;
        }
        if SetWindowRgn(h(hwnd), Some(region), true) == 0 {
            let _ = DeleteObject(HGDIOBJ(region.0));
        }
    }
}

const BROWSERS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "opera_gx.exe",
    "vivaldi.exe",
    "arc.exe",
];

#[derive(Default)]
struct Found {
    browsers: Vec<isize>,
    copies: Vec<isize>,
}

unsafe extern "system" fn each_window(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    let found = &mut *(lparam.0 as *mut Found);
    if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) <= 0 {
        return true.into();
    }
    let mut class = [0u16; 128];
    let n = GetClassNameW(hwnd, &mut class);
    if n > 0 && String::from_utf16_lossy(&class[..n as usize]) == "OperationStatusWindow" {
        found.copies.push(hwnd.0 as isize);
        return true.into();
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return true.into();
    }
    if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            let exe = path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
            if BROWSERS.contains(&exe.as_str()) {
                found.browsers.push(hwnd.0 as isize);
            }
        }
        let _ = CloseHandle(process);
    }
    true.into()
}

/// Ventanas de navegador y diálogos de copia del Explorador visibles ahora (`desktop_activity_windows`).
pub fn activity_windows() -> (Vec<isize>, Vec<isize>) {
    let mut found = Found::default();
    unsafe {
        let _ = EnumWindows(Some(each_window), LPARAM(&mut found as *mut Found as isize));
    }
    (found.browsers, found.copies)
}
