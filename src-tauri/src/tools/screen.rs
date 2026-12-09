//! Ojos y manos (`backend/manos.py`): ve la pantalla y usa el mouse y el teclado.
//!
//! Mientras tiene el control, en Windows el puntero del sistema se cambia por una flecha naranja
//! y se desliza despacio hasta cada punto antes de hacer clic. Al soltar, el sistema recupera el
//! puntero de siempre. En macOS y Linux el puntero se mueve igual (sin cambiar su dibujo).
//! Capturas con `xcap`; mouse y teclado con `SendInput` (Windows) o `enigo` (macOS / Linux).

use super::{arg_str, StepFn};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static HELD: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static HOLD_UNTIL: Lazy<Mutex<Option<Instant>>> = Lazy::new(|| Mutex::new(None));
static LAST_SPOT: Lazy<Mutex<Option<(i32, i32)>>> = Lazy::new(|| Mutex::new(None));
static TAKE_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

/// Por qué se cortó una acción.
#[derive(Debug)]
enum Act {
    /// La persona pidió parar o movió el mouse.
    Stopped(String),
    /// Error normal de la acción.
    Fail(String),
}

type Step<T> = Result<T, Act>;

fn fail<T>(msg: impl Into<String>) -> Step<T> {
    Err(Act::Fail(msg.into()))
}

// ---------------------------------------------------------------- frases de parar / soltar

fn fold_accents(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'Á' | 'À' | 'Ä' | 'Â' | 'Ã' | 'Å' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            other => other,
        })
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect()
}

fn plano(texto: &str) -> String {
    static NON: Lazy<Regex> = Lazy::new(|| Regex::new(r"[^a-z0-9\s]").unwrap());
    static WS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
    let clean = fold_accents(texto).to_lowercase();
    let clean = NON.replace_all(&clean, " ");
    WS.replace_all(&clean, " ").trim().to_string()
}

static PARAR_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r"(",
        r"\b(?:suelta(?:me|r|lo)?|soltara)(?:\s+el|\s+la)?\s+(?:mouse|maus|raton|puntero|control)\b",
        r"|\bdeja de (?:mover|usar|tocar)(?:\s+el|\s+la)?\s+(?:mouse|maus|raton|puntero)\b",
        r"|\bdevuelve(?:me)?(?:\s+el|\s+la)?\s+(?:mouse|maus|raton|puntero|control)\b",
        r"|\b(?:detente|detenga|detenlo|detenerte|detener|detenga(?:te|lo)?)\b",
        r"|\b(?:parate|para ya|ya para|ya detente)\b",
        r"|\b(?:basta|alto|stop)\b",
        r"|\bno (?:sigas|continues|muevas)(?:\s+mas)?\b",
        r"|\bpar(?:a|ar|ate|es|en)(?:\s+el|\s+la)?\s+(?:mouse|maus|raton|puntero|control)\b",
        r")"
    ))
    .unwrap()
});

static PROMESA_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r"(",
        r"\b(?:ya )?(?:voy a|te )?(?:parar|paro|detengo|suelto|soltare)\b",
        r"|\bsuelto (?:el |la )?(?:mouse|maus|raton|puntero|control)\b",
        r"|\b(?:te )?devuelvo (?:el |la )?(?:mouse|maus|raton|puntero|control)\b",
        r"|\bdejo (?:el |la )?(?:mouse|maus|raton|puntero)\b",
        r")"
    ))
    .unwrap()
});

/// ¿La persona pidió soltar el mouse / parar?
pub fn quiere_parar(texto: &str) -> bool {
    let clean = plano(texto);
    !clean.is_empty() && PARAR_RE.is_match(&clean)
}

/// ¿El asistente dijo que va a soltar el mouse?
pub fn promete_soltar(texto: &str) -> bool {
    let clean = plano(texto);
    !clean.is_empty() && PROMESA_RE.is_match(&clean)
}

/// ¿Tiene el control del mouse ahora?
pub fn activo() -> bool {
    HELD.load(Ordering::SeqCst)
}

/// Devuelve el puntero normal y suelta los botones.
pub fn soltar() {
    let _guard = TAKE_LOCK.lock();
    if !HELD.load(Ordering::SeqCst) {
        return;
    }
    platform::release();
    HELD.store(false, Ordering::SeqCst);
}

/// Para lo que esté haciendo y suelta el mouse (no vuelve a tomarlo en 8 segundos).
pub fn parar() {
    *HOLD_UNTIL.lock() = Some(Instant::now() + Duration::from_secs(8));
    STOP.store(true, Ordering::SeqCst);
    soltar();
}

fn tomar() -> Step<()> {
    let _guard = TAKE_LOCK.lock();
    if HELD.load(Ordering::SeqCst) {
        return Ok(());
    }
    platform::take()?;
    HELD.store(true, Ordering::SeqCst);
    *LAST_SPOT.lock() = None;
    Ok(())
}

// ---------------------------------------------------------------- plataforma

#[cfg(windows)]
mod platform {
    //! Windows: SendInput, SetCursorPos y SetSystemCursor (como la versión Python, por FFI).
    use super::{fail, Act, Step};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseInput {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        flags: u32,
        time: u32,
        extra: usize,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeybdInput {
        vk: u16,
        scan: u16,
        flags: u32,
        time: u32,
        extra: usize,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    union InputUnion {
        mi: MouseInput,
        ki: KeybdInput,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Input {
        kind: u32,
        u: InputUnion,
    }
    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_ppm: i32,
        y_ppm: i32,
        clr_used: u32,
        clr_important: u32,
    }
    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 1],
    }
    #[repr(C)]
    struct IconInfo {
        f_icon: i32,
        x_hotspot: u32,
        y_hotspot: u32,
        hbm_mask: isize,
        hbm_color: isize,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetCursorPos(x: i32, y: i32) -> i32;
        fn GetCursorPos(p: *mut Point) -> i32;
        fn WindowFromPoint(p: Point) -> isize;
        fn GetAncestor(h: isize, flags: u32) -> isize;
        fn IsIconic(h: isize) -> i32;
        fn ShowWindow(h: isize, cmd: i32) -> i32;
        fn GetForegroundWindow() -> isize;
        fn BringWindowToTop(h: isize) -> i32;
        fn SetForegroundWindow(h: isize) -> i32;
        fn GetWindowThreadProcessId(h: isize, pid: *mut u32) -> u32;
        fn AttachThreadInput(a: u32, b: u32, attach: i32) -> i32;
        fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
        fn SendInput(n: u32, inputs: *const Input, size: i32) -> u32;
        fn SetSystemCursor(cursor: isize, id: u32) -> i32;
        fn CopyIcon(icon: isize) -> isize;
        fn DestroyCursor(cursor: isize) -> i32;
        fn LoadCursorW(instance: isize, name: *const u16) -> isize;
        fn SetCursor(cursor: isize) -> isize;
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, win_ini: u32) -> i32;
        fn CreateIconIndirect(info: *const IconInfo) -> isize;
        fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateDIBSection(hdc: isize, info: *const BitmapInfo, usage: u32, bits: *mut *mut c_void, section: isize, offset: u32) -> isize;
        fn CreateBitmap(w: i32, h: i32, planes: u32, bits: u32, data: *const c_void) -> isize;
        fn DeleteObject(obj: isize) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    const SPI_SETCURSORS: u32 = 0x0057;
    const CURSOR_KINDS: [u32; 7] = [32512, 32513, 32649, 32515, 32646, 32514, 32650];
    const INPUT_MOUSE: u32 = 0;
    const INPUT_KEYBOARD: u32 = 1;
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
    const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
    const MOUSEEVENTF_WHEEL: u32 = 0x0800;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const KEYEVENTF_UNICODE: u32 = 0x0004;

    static FOCUSED: AtomicIsize = AtomicIsize::new(0);

    pub fn init() {
        // Coordenadas físicas en todos los monitores (como Python: per-monitor v2).
        unsafe {
            SetProcessDpiAwarenessContext(-4);
        }
    }

    fn send(items: &[Input]) -> Step<()> {
        let sent = unsafe { SendInput(items.len() as u32, items.as_ptr(), std::mem::size_of::<Input>() as i32) };
        if sent as usize != items.len() {
            return fail("Windows no aceptó la acción. Si la ventana es de administrador, no puedo tocarla.");
        }
        Ok(())
    }

    fn mouse(flags: u32, data: i32) -> Step<()> {
        send(&[Input { kind: INPUT_MOUSE, u: InputUnion { mi: MouseInput { dx: 0, dy: 0, mouse_data: data as u32, flags, time: 0, extra: 0 } } }])
    }

    fn key(vk: u16, up: bool) -> Step<()> {
        let flags = if up { KEYEVENTF_KEYUP } else { 0 };
        send(&[Input { kind: INPUT_KEYBOARD, u: InputUnion { ki: KeybdInput { vk, scan: 0, flags, time: 0, extra: 0 } } }])
    }

    pub fn cursor() -> Option<(i32, i32)> {
        let mut p = Point { x: 0, y: 0 };
        if unsafe { GetCursorPos(&mut p) } != 0 {
            Some((p.x, p.y))
        } else {
            None
        }
    }

    pub fn set_cursor(x: i32, y: i32) -> Step<()> {
        unsafe {
            SetCursorPos(x, y);
        }
        Ok(())
    }

    pub fn button(right: bool, down: bool) -> Step<()> {
        let flags = match (right, down) {
            (false, true) => MOUSEEVENTF_LEFTDOWN,
            (false, false) => MOUSEEVENTF_LEFTUP,
            (true, true) => MOUSEEVENTF_RIGHTDOWN,
            (true, false) => MOUSEEVENTF_RIGHTUP,
        };
        mouse(flags, 0)
    }

    /// `pasos` como en Windows: positivo sube, negativo baja.
    pub fn wheel(pasos: i32) -> Step<()> {
        mouse(MOUSEEVENTF_WHEEL, pasos * 120)
    }

    fn root_at(x: i32, y: i32) -> isize {
        unsafe {
            let h = WindowFromPoint(Point { x, y });
            if h == 0 {
                return 0;
            }
            let root = GetAncestor(h, 2);
            if root != 0 {
                root
            } else {
                h
            }
        }
    }

    /// Sin esto el clic mueve el mouse, pero las teclas siguen yendo a la ventana de antes.
    fn focus(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, 9);
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
            if GetForegroundWindow() == hwnd {
                return;
            }
            let current = GetCurrentThreadId();
            let target = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
            let foreground = GetForegroundWindow();
            let fore_thread = if foreground != 0 { GetWindowThreadProcessId(foreground, std::ptr::null_mut()) } else { 0 };
            let mut attached = Vec::new();
            for thread in [fore_thread, target] {
                if thread != 0 && thread != current && !attached.contains(&thread) && AttachThreadInput(current, thread, 1) != 0 {
                    attached.push(thread);
                }
            }
            ShowWindow(hwnd, 5);
            BringWindowToTop(hwnd);
            keybd_event(0, 0, 0, 0);
            SetForegroundWindow(hwnd);
            for thread in attached {
                AttachThreadInput(current, thread, 0);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }

    /// Enfoca la ventana que está bajo ese punto.
    pub fn look_at(x: i32, y: i32) {
        let found = root_at(x, y);
        if found == 0 {
            return;
        }
        FOCUSED.store(found, Ordering::SeqCst);
        focus(found);
    }

    /// Enfoca la última ventana tocada (o la que está bajo el puntero) antes de teclear.
    pub fn focus_for_keys() {
        let last = FOCUSED.load(Ordering::SeqCst);
        let target = if last != 0 {
            last
        } else {
            let (x, y) = cursor().unwrap_or((0, 0));
            root_at(x, y)
        };
        focus(target);
    }

    pub fn type_char(c: char) -> Step<()> {
        if c == '\n' {
            key(0x0D, false)?;
            return key(0x0D, true);
        }
        let mut buf = [0u16; 2];
        let units = c.encode_utf16(&mut buf);
        if units.len() != 1 {
            return Ok(());
        }
        let scan = units[0];
        // El navegador se traga la letra si la pulsación y la suelta van en el mismo envío.
        send(&[Input { kind: INPUT_KEYBOARD, u: InputUnion { ki: KeybdInput { vk: 0, scan, flags: KEYEVENTF_UNICODE, time: 0, extra: 0 } } }])?;
        send(&[Input {
            kind: INPUT_KEYBOARD,
            u: InputUnion { ki: KeybdInput { vk: 0, scan, flags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP, time: 0, extra: 0 } },
        }])
    }

    fn vk(name: &str) -> Option<u16> {
        let v = match name {
            "enter" => 0x0D,
            "tab" => 0x09,
            "escape" | "esc" => 0x1B,
            "espacio" | "space" => 0x20,
            "retroceso" | "backspace" => 0x08,
            "suprimir" | "delete" => 0x2E,
            "inicio" | "home" => 0x24,
            "fin" | "end" => 0x23,
            "arriba" | "up" => 0x26,
            "abajo" | "down" => 0x28,
            "izquierda" | "left" => 0x25,
            "derecha" | "right" => 0x27,
            "repag" | "pageup" => 0x21,
            "avpag" | "pagedown" => 0x22,
            "ctrl" | "control" => 0x11,
            "alt" => 0x12,
            "shift" => 0x10,
            "win" | "cmd" | "command" | "meta" | "super" => 0x5B,
            _ => {
                let chars: Vec<char> = name.chars().collect();
                if chars.len() == 1 && chars[0].is_ascii_lowercase() {
                    chars[0].to_ascii_uppercase() as u16
                } else if chars.len() == 1 && chars[0].is_ascii_digit() {
                    chars[0] as u16
                } else if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=12).contains(n)) {
                    0x6F + n
                } else {
                    return None;
                }
            }
        };
        Some(v)
    }

    pub fn known_key(name: &str) -> bool {
        vk(name).is_some()
    }

    pub fn key_event(name: &str, up: bool) -> Step<()> {
        match vk(name) {
            Some(v) => key(v, up),
            None => fail(format!("No conozco la tecla «{name}».")),
        }
    }

    /// Flecha naranja de 32x32 con borde oscuro (mismo dibujo que la versión Python).
    fn orange_pixels() -> Vec<u8> {
        const ARROW: [(f32, f32); 7] = [(2.0, 2.0), (2.0, 26.0), (8.0, 20.0), (13.0, 29.0), (17.0, 27.0), (12.0, 18.0), (21.0, 18.0)];
        let inside = |px: f32, py: f32| {
            let mut c = false;
            let n = ARROW.len();
            for i in 0..n {
                let (xi, yi) = ARROW[i];
                let (xj, yj) = ARROW[(i + n - 1) % n];
                if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
                    c = !c;
                }
            }
            c
        };
        let near_edge = |px: f32, py: f32| {
            let n = ARROW.len();
            (0..n).any(|i| {
                let (ax, ay) = ARROW[i];
                let (bx, by) = ARROW[(i + 1) % n];
                let (dx, dy) = (bx - ax, by - ay);
                let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                let (cx, cy) = (ax + t * dx, ay + t * dy);
                ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() <= 0.6
            })
        };
        let mut raw = vec![0u8; 32 * 32 * 4];
        for y in 0..32 {
            for x in 0..32 {
                let (px, py) = (x as f32, y as f32);
                let color = if near_edge(px, py) {
                    Some((28u8, 16u8, 6u8))
                } else if inside(px + 0.5, py + 0.5) {
                    Some((255, 138, 42))
                } else {
                    None
                };
                if let Some((r, g, b)) = color {
                    let i = (y * 32 + x) * 4;
                    // BGRA premultiplicado (alfa 255).
                    raw[i] = b;
                    raw[i + 1] = g;
                    raw[i + 2] = r;
                    raw[i + 3] = 255;
                }
            }
        }
        raw
    }

    fn orange_cursor() -> Step<isize> {
        let raw = orange_pixels();
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                width: 32,
                height: -32,
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_ppm: 0,
                y_ppm: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };
        unsafe {
            let mut bits: *mut c_void = std::ptr::null_mut();
            let color = CreateDIBSection(0, &info, 0, &mut bits, 0, 0);
            if color == 0 || bits.is_null() {
                return fail("No pude dibujar el puntero.");
            }
            std::ptr::copy_nonoverlapping(raw.as_ptr(), bits as *mut u8, raw.len());
            let mask = CreateBitmap(32, 32, 1, 1, std::ptr::null());
            let icon = IconInfo { f_icon: 0, x_hotspot: 2, y_hotspot: 2, hbm_mask: mask, hbm_color: color };
            let cursor = CreateIconIndirect(&icon);
            DeleteObject(color);
            DeleteObject(mask);
            if cursor == 0 {
                return fail("No pude crear el puntero.");
            }
            Ok(cursor)
        }
    }

    pub fn take() -> Step<()> {
        let cursor = orange_cursor()?;
        let mut result: Step<()> = Ok(());
        unsafe {
            for kind in CURSOR_KINDS {
                let copy = CopyIcon(cursor);
                if copy == 0 || SetSystemCursor(copy, kind) == 0 {
                    result = Err(Act::Fail("No pude cambiar el puntero.".into()));
                    break;
                }
            }
            DestroyCursor(cursor);
        }
        if result.is_err() {
            restore_cursor();
        }
        FOCUSED.store(0, Ordering::SeqCst);
        result
    }

    fn restore_cursor() {
        unsafe {
            let mut restored = false;
            for _ in 0..2 {
                if SystemParametersInfoW(SPI_SETCURSORS, 0, std::ptr::null_mut(), 0) != 0 {
                    restored = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let arrow = LoadCursorW(0, 32512 as *const u16);
            if arrow != 0 {
                SetCursor(arrow);
            }
            if !restored {
                tracing::warn!("puntero: Windows no restauró el cursor");
            }
        }
    }

    pub fn release() {
        let _ = mouse(MOUSEEVENTF_LEFTUP, 0);
        let _ = mouse(MOUSEEVENTF_RIGHTUP, 0);
        restore_cursor();
    }
}

#[cfg(not(windows))]
mod platform {
    //! macOS / Linux: enigo. Se crea una conexión por acción (barato) para no compartir el
    //! objeto entre hilos.
    use super::{fail, Step};
    use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};

    fn hands() -> Step<Enigo> {
        Enigo::new(&Settings::default()).or_else(|e| {
            if cfg!(target_os = "macos") {
                fail(format!("No tengo permiso para usar el mouse y el teclado. Dale permiso de Accesibilidad a Dino en Ajustes del Sistema ({e})."))
            } else {
                fail(format!("No pude usar el mouse y el teclado: {e}"))
            }
        })
    }

    fn err<T>(r: enigo::InputResult<T>) -> Step<T> {
        r.or_else(|e| fail(format!("El sistema no aceptó la acción: {e}")))
    }

    pub fn init() {}

    pub fn cursor() -> Option<(i32, i32)> {
        hands().ok()?.location().ok()
    }

    pub fn set_cursor(x: i32, y: i32) -> Step<()> {
        err(hands()?.move_mouse(x, y, Coordinate::Abs))
    }

    pub fn button(right: bool, down: bool) -> Step<()> {
        let b = if right { Button::Right } else { Button::Left };
        err(hands()?.button(b, if down { Direction::Press } else { Direction::Release }))
    }

    /// `pasos` como en Windows: positivo sube, negativo baja.
    pub fn wheel(pasos: i32) -> Step<()> {
        err(hands()?.scroll(-pasos, Axis::Vertical))
    }

    pub fn look_at(_x: i32, _y: i32) {}

    pub fn focus_for_keys() {}

    pub fn type_char(c: char) -> Step<()> {
        let mut e = hands()?;
        if c == '\n' {
            return err(e.key(Key::Return, Direction::Click));
        }
        err(e.text(&c.to_string()))
    }

    fn key_of(name: &str) -> Option<Key> {
        let k = match name {
            "enter" => Key::Return,
            "tab" => Key::Tab,
            "escape" | "esc" => Key::Escape,
            "espacio" | "space" => Key::Space,
            "retroceso" | "backspace" => Key::Backspace,
            "suprimir" | "delete" => Key::Delete,
            "inicio" | "home" => Key::Home,
            "fin" | "end" => Key::End,
            "arriba" | "up" => Key::UpArrow,
            "abajo" | "down" => Key::DownArrow,
            "izquierda" | "left" => Key::LeftArrow,
            "derecha" | "right" => Key::RightArrow,
            "repag" | "pageup" => Key::PageUp,
            "avpag" | "pagedown" => Key::PageDown,
            "ctrl" | "control" => Key::Control,
            "alt" | "option" => Key::Alt,
            "shift" => Key::Shift,
            "win" | "cmd" | "command" | "meta" | "super" => Key::Meta,
            "f1" => Key::F1,
            "f2" => Key::F2,
            "f3" => Key::F3,
            "f4" => Key::F4,
            "f5" => Key::F5,
            "f6" => Key::F6,
            "f7" => Key::F7,
            "f8" => Key::F8,
            "f9" => Key::F9,
            "f10" => Key::F10,
            "f11" => Key::F11,
            "f12" => Key::F12,
            _ => {
                let chars: Vec<char> = name.chars().collect();
                if chars.len() == 1 && (chars[0].is_ascii_lowercase() || chars[0].is_ascii_digit()) {
                    Key::Unicode(chars[0])
                } else {
                    return None;
                }
            }
        };
        Some(k)
    }

    pub fn known_key(name: &str) -> bool {
        key_of(name).is_some()
    }

    pub fn key_event(name: &str, up: bool) -> Step<()> {
        match key_of(name) {
            Some(k) => err(hands()?.key(k, if up { Direction::Release } else { Direction::Press })),
            None => fail(format!("No conozco la tecla «{name}».")),
        }
    }

    pub fn take() -> Step<()> {
        // Comprueba el permiso ahora, antes de mirar la pantalla.
        hands().map(|_| ())
    }

    pub fn release() {
        if let Ok(mut e) = Enigo::new(&Settings::default()) {
            let _ = e.button(Button::Left, Direction::Release);
            let _ = e.button(Button::Right, Direction::Release);
        }
    }
}

// ---------------------------------------------------------------- acciones

fn check() -> Step<()> {
    if STOP.load(Ordering::SeqCst) {
        return Err(Act::Stopped("Me pediste parar.".into()));
    }
    let last = *LAST_SPOT.lock();
    if let (Some((lx, ly)), Some((x, y))) = (last, platform::cursor()) {
        if (x - lx).abs() > 60 || (y - ly).abs() > 60 {
            return Err(Act::Stopped("Moviste el mouse, así que te devuelvo el control.".into()));
        }
    }
    Ok(())
}

fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn coin() -> f64 {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    if (n / 7) % 2 == 0 { 1.0 } else { -1.0 }
}

fn glide(x: i32, y: i32) -> Step<()> {
    check()?;
    let (sx, sy) = platform::cursor().unwrap_or((x, y));
    let (dx, dy) = ((x - sx) as f64, (y - sy) as f64);
    let distance = dx.hypot(dy);
    if distance < 2.0 {
        platform::set_cursor(x, y)?;
        *LAST_SPOT.lock() = Some((x, y));
        platform::look_at(x, y);
        return Ok(());
    }
    let duration = (0.25 + 0.14 * (1.0 + distance / 30.0).log2()).clamp(0.35, 1.1);
    let bend = coin() * (distance * 0.12).min(120.0);
    let (nx, ny) = (-dy / distance, dx / distance);
    let cx = sx as f64 + dx * 0.5 + nx * bend;
    let cy = sy as f64 + dy * 0.5 + ny * bend;
    let frames = ((duration * 90.0) as usize).max(12);
    let started = Instant::now();
    for frame in 1..=frames {
        if STOP.load(Ordering::SeqCst) {
            return Err(Act::Stopped("Me pediste parar.".into()));
        }
        let t = frame as f64 / frames as f64;
        let ease = t * t * (3.0 - 2.0 * t);
        let inv = 1.0 - ease;
        let px = inv * inv * sx as f64 + 2.0 * inv * ease * cx + ease * ease * x as f64;
        let py = inv * inv * sy as f64 + 2.0 * inv * ease * cy + ease * ease * y as f64;
        platform::set_cursor(px.round() as i32, py.round() as i32)?;
        let target = Duration::from_secs_f64(duration * t);
        let elapsed = started.elapsed();
        if target > elapsed {
            std::thread::sleep(target - elapsed);
        }
    }
    platform::set_cursor(x, y)?;
    sleep_ms(50);
    platform::look_at(x, y);
    if let Some(real) = platform::cursor() {
        if (real.0 - x).abs() > 3 || (real.1 - y).abs() > 3 {
            *LAST_SPOT.lock() = Some(real);
            return fail("El puntero no llega a ese punto de la pantalla.");
        }
    }
    *LAST_SPOT.lock() = Some((x, y));
    sleep_ms(120);
    Ok(())
}

type Frame = (i32, i32, u32, u32);

fn point(frame: Frame, x: &Value, y: &Value) -> Step<(i32, i32)> {
    let num = |v: &Value| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
    let (Some(px), Some(py)) = (num(x), num(y)) else { return fail("Faltan las coordenadas x,y.") };
    let (left, top, width, height) = frame;
    let px = px.clamp(0.0, 1000.0);
    let py = py.clamp(0.0, 1000.0);
    Ok((
        (left as f64 + px / 1000.0 * (width.saturating_sub(1)) as f64).round() as i32,
        (top as f64 + py / 1000.0 * (height.saturating_sub(1)) as f64).round() as i32,
    ))
}

fn click(right: bool) -> Step<()> {
    platform::button(right, true)?;
    sleep_ms(40);
    platform::button(right, false)
}

fn type_text(text: &str) -> Step<()> {
    platform::focus_for_keys();
    sleep_ms(50);
    for c in text.chars().take(600) {
        check()?;
        if (c as u32) > 0xFFFF {
            continue;
        }
        platform::type_char(c)?;
        sleep_ms(20);
    }
    Ok(())
}

#[cfg(windows)]
const BLOCKED_KEYS: &[&str] = &["win+l", "ctrl+alt+delete", "alt+f4"];
#[cfg(not(windows))]
const BLOCKED_KEYS: &[&str] = &["win+l", "ctrl+alt+delete", "alt+f4", "cmd+q", "ctrl+cmd+q", "cmd+ctrl+q", "super+l"];

fn tap(name: &str) -> Step<()> {
    platform::focus_for_keys();
    sleep_ms(40);
    let clean = name.trim().to_lowercase().replace(' ', "");
    if BLOCKED_KEYS.contains(&clean.as_str()) {
        return fail("Esa combinación no la uso.");
    }
    let parts: Vec<&str> = clean.split('+').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || parts.iter().any(|p| !platform::known_key(p)) {
        return fail(format!("No conozco la tecla «{name}»."));
    }
    for p in &parts {
        platform::key_event(p, false)?;
        sleep_ms(20);
    }
    for p in parts.iter().rev() {
        platform::key_event(p, true)?;
    }
    Ok(())
}

fn as_text(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn actuar(step: &Value, frame: Frame) -> Step<String> {
    let action = arg_str(step, "accion").trim().to_lowercase();
    let null = Value::Null;
    let g = |k: &str| step.get(k).unwrap_or(&null);
    match action.as_str() {
        "clic" | "doble" | "derecho" | "mover" => {
            let (x, y) = point(frame, g("x"), g("y"))?;
            glide(x, y)?;
            match action.as_str() {
                "clic" => click(false)?,
                "doble" => {
                    click(false)?;
                    sleep_ms(90);
                    click(false)?;
                }
                "derecho" => click(true)?,
                _ => {}
            }
            Ok(format!("{action} en {},{}", as_text(g("x")), as_text(g("y"))))
        }
        "arrastrar" => {
            let (x, y) = point(frame, g("x"), g("y"))?;
            let (x2, y2) = point(frame, g("x2"), g("y2"))?;
            glide(x, y)?;
            platform::button(false, true)?;
            sleep_ms(80);
            let moved = glide(x2, y2);
            let up = platform::button(false, false);
            moved?;
            up?;
            Ok("arrastré".into())
        }
        "rueda" => {
            if !g("x").is_null() && !g("y").is_null() {
                let (x, y) = point(frame, g("x"), g("y"))?;
                glide(x, y)?;
            }
            let pasos = super::arg_int(step, "pasos", -3) as i32;
            platform::wheel(pasos)?;
            Ok(format!("rueda {pasos}"))
        }
        "escribir" => {
            let text = arg_str(step, "texto");
            if text.is_empty() {
                return fail("Falta el texto.");
            }
            type_text(&text)?;
            Ok(format!("escribí «{}»", text.chars().take(60).collect::<String>()))
        }
        "tecla" => {
            tap(&arg_str(step, "tecla"))?;
            Ok(format!("tecla {}", as_text(g("tecla"))))
        }
        "esperar" => {
            for _ in 0..6 {
                check()?;
                sleep_ms(200);
            }
            Ok("esperé".into())
        }
        _ => fail(format!("No conozco la acción «{action}».")),
    }
}

// ---------------------------------------------------------------- pantalla

fn own_titles() -> Vec<String> {
    let mut titles: Vec<String> = ["Luna", "Dino", "Panter", "Atlas", "Nova", "Luna isla"].iter().map(|s| s.to_string()).collect();
    if let Some(name) = crate::settings::read_identity().get("nombre").and_then(|v| v.as_str()) {
        titles.push(name.to_string());
        titles.push(format!("{name} isla"));
    }
    titles
}

/// Monitor de la ventana de arriba que no es nuestra; si no, el del puntero; si no, el principal.
fn pick_monitor() -> Step<xcap::Monitor> {
    let titles = own_titles();
    let me = std::process::id();
    if let Ok(windows) = xcap::Window::all() {
        for w in windows {
            if w.pid().ok() == Some(me) || w.is_minimized().unwrap_or(true) {
                continue;
            }
            let title = w.title().unwrap_or_default();
            if title.is_empty() || title == "Program Manager" || titles.contains(&title) {
                continue;
            }
            if w.width().unwrap_or(0) < 50 || w.height().unwrap_or(0) < 50 {
                continue;
            }
            if let Ok(m) = w.current_monitor() {
                return Ok(m);
            }
        }
    }
    if let Some((x, y)) = platform::cursor() {
        if let Ok(m) = xcap::Monitor::from_point(x, y) {
            return Ok(m);
        }
    }
    let all = xcap::Monitor::all().or_else(|e| fail(format!("No pude ver la pantalla: {e}")))?;
    let primary = all.iter().position(|m| m.is_primary().unwrap_or(false)).unwrap_or(0);
    all.into_iter().nth(primary).map(Ok).unwrap_or_else(|| fail("No encontré ninguna pantalla."))
}

/// Captura la pantalla de trabajo en JPEG (máx. 1600 px) y su marco en coordenadas del sistema.
fn foto() -> Step<(Vec<u8>, Frame)> {
    let monitor = pick_monitor()?;
    let frame: Frame = (
        monitor.x().unwrap_or(0),
        monitor.y().unwrap_or(0),
        monitor.width().unwrap_or(0),
        monitor.height().unwrap_or(0),
    );
    let shot = monitor.capture_image().or_else(|e| {
        if cfg!(target_os = "macos") {
            fail(format!("No pude ver la pantalla. Dale permiso de Grabación de pantalla a Dino en Ajustes del Sistema ({e})."))
        } else {
            fail(format!("No pude ver la pantalla: {e}"))
        }
    })?;
    let frame = if frame.2 == 0 || frame.3 == 0 { (frame.0, frame.1, shot.width(), shot.height()) } else { frame };
    let img = image::DynamicImage::ImageRgba8(shot);
    let img = if img.width() > 1600 || img.height() > 1600 { img.resize(1600, 1600, image::imageops::FilterType::Triangle) } else { img };
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 70)
        .encode_image(&rgb)
        .or_else(|e| fail(format!("No pude guardar la captura: {e}")))?;
    Ok((out, frame))
}

#[cfg(windows)]
const STEP_PROMPT_HEAD: &str = "Eres las manos de un asistente en un PC con Windows.";
#[cfg(target_os = "macos")]
const STEP_PROMPT_HEAD: &str = "Eres las manos de un asistente en un Mac.";
#[cfg(all(not(windows), not(target_os = "macos")))]
const STEP_PROMPT_HEAD: &str = "Eres las manos de un asistente en un PC con Linux.";

#[cfg(target_os = "macos")]
const KEY_EXAMPLES: &str = "enter, tab, escape, cmd+a, cmd+l, cmd+tab";
#[cfg(not(target_os = "macos"))]
const KEY_EXAMPLES: &str = "enter, tab, escape, ctrl+a, ctrl+l, alt+tab";
#[cfg(target_os = "macos")]
const SELECT_ALL: &str = "cmd+a";
#[cfg(not(target_os = "macos"))]
const SELECT_ALL: &str = "ctrl+a";

fn step_prompt(tarea: &str, hecho: &str) -> String {
    format!(
        "{STEP_PROMPT_HEAD} Ves la pantalla en la imagen y controlas el mouse y el teclado.
Tarea de la persona: {tarea}

Lo que ya hiciste:
{hecho}

Mira la imagen con cuidado y decide la siguiente acción. Responde solo un objeto JSON con estas claves:
\"veo\": una frase de lo que ves y dónde está el objetivo.
\"accion\": una de clic, doble, derecho, mover, arrastrar, rueda, escribir, tecla, esperar, listo, no_puedo.
\"x\", \"y\": coordenadas del centro del objetivo, normalizadas de 0 a 1000 sobre la imagen. 0,0 es la esquina de arriba a la izquierda y 1000,1000 la de abajo a la derecha.
\"x2\", \"y2\": destino al arrastrar, en la misma escala.
\"pasos\": para la rueda, negativo baja y positivo sube.
\"texto\": lo que vas a escribir.
\"tecla\": tecla o combinación, por ejemplo {KEY_EXAMPLES}.
\"resumen\": cuando la acción es listo o no_puedo, una frase para la persona.

Reglas:
Una sola acción por respuesta.
Para cambiar el texto de un campo: clic en el campo, después tecla {SELECT_ALL}, después escribir. escribir manda las teclas a la ventana del último clic. Si en la imagen siguiente el texto no aparece, haz clic otra vez en el campo y vuelve a escribir.
Usa listo solo cuando en la imagen se vea que la tarea quedó hecha.
Si el objetivo no está en la imagen, usa no_puedo y explica qué falta. No hagas clics a ciegas.
No envíes, no pagues, no borres y no cierres sin guardar si la tarea no lo pide con esas palabras.
No escribas contraseñas."
    )
}

fn parse_step(text: &str) -> Step<Value> {
    static OBJ: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)\{.*\}").unwrap());
    let Some(m) = OBJ.find(text) else { return fail("La respuesta no traía la acción.") };
    match serde_json::from_str::<Value>(m.as_str()) {
        Ok(v @ Value::Object(_)) => Ok(v),
        Ok(_) => fail("La respuesta no traía la acción."),
        Err(e) => fail(format!("La respuesta no traía la acción: {e}")),
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Step<T> + Send + 'static) -> Step<T> {
    tokio::task::spawn_blocking(f).await.unwrap_or_else(|e| fail(format!("{e}")))
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

async fn steps(tarea: &str, max_steps: usize, done: &mut Vec<String>, tell: &(dyn Fn(&str) + Send + Sync)) -> Step<Value> {
    crate::events::emit(crate::events::DesktopEvent::TuckAway);
    tokio::time::sleep(Duration::from_millis(250)).await;
    blocking(|| {
        platform::init();
        tomar()
    })
    .await?;
    tell("Tomo el mouse y miro la pantalla.");
    for _ in 0..max_steps {
        blocking(check).await?;
        let (image, frame) = blocking(foto).await?;
        let start = done.len().saturating_sub(10);
        let hecho = if done.is_empty() { "Nada todavía.".to_string() } else { done[start..].join("\n") };
        let prompt = step_prompt(tarea, &hecho);
        let answer = super::vision::ask_image(&prompt, "image/jpeg", &image, true).await.map_err(|e| Act::Fail(e.to_string()))?;
        let step = parse_step(&answer)?;
        blocking(check).await?;
        let action = arg_str(&step, "accion").trim().to_lowercase();
        if action == "listo" {
            let r = arg_str(&step, "resumen");
            return Ok(json!({"ok": true, "resumen": if r.is_empty() { "Listo.".into() } else { r }, "pasos": done.clone()}));
        }
        if action == "no_puedo" {
            let r = { let r = arg_str(&step, "resumen"); if r.is_empty() { arg_str(&step, "veo") } else { r } };
            return Ok(json!({"ok": false, "resumen": if r.is_empty() { "No pude.".into() } else { r }, "pasos": done.clone()}));
        }
        let s = step.clone();
        let note = match blocking(move || actuar(&s, frame)).await {
            Ok(n) => n,
            Err(Act::Stopped(m)) => return Err(Act::Stopped(m)),
            Err(Act::Fail(e)) => format!("falló {action}: {e}"),
        };
        let veo = arg_str(&step, "veo");
        done.push(format!("- {note}. Veía: {}", veo.chars().take(160).collect::<String>()));
        let visto = veo.trim();
        tell(&if visto.is_empty() { note } else { format!("{visto}. {note}") });
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok(json!({"ok": false, "resumen": "Llegué al límite de pasos sin terminar.", "pasos": done.clone()}))
}

/// Hace una tarea en la pantalla. Devuelve `{"ok","resumen","pasos"}`.
pub async fn hacer(tarea: &str, max_steps: usize, on_step: Option<StepFn>) -> Value {
    let tarea = tarea.trim();
    if tarea.is_empty() {
        return json!({"ok": false, "resumen": "No me dijiste qué hacer en la pantalla."});
    }
    let held_back = HOLD_UNTIL.lock().map(|t| Instant::now() < t).unwrap_or(false);
    if quiere_parar(tarea) || held_back {
        parar();
        return json!({"ok": false, "resumen": "Solté el mouse porque me pediste parar.", "pasos": []});
    }
    STOP.store(false, Ordering::SeqCst);
    let tell = |text: &str| {
        let clean = squash(text);
        if clean.is_empty() {
            return;
        }
        if let Some(cb) = &on_step {
            cb(Value::String(clean.chars().take(180).collect()));
        }
    };
    let mut done = Vec::new();
    let result = steps(tarea, max_steps, &mut done, &tell).await;
    let _ = tokio::task::spawn_blocking(soltar).await;
    match result {
        Ok(v) => v,
        Err(Act::Stopped(m)) => json!({"ok": false, "resumen": m, "pasos": done}),
        Err(Act::Fail(e)) => json!({"ok": false, "resumen": format!("No pude usar la pantalla: {e}")}),
    }
}

// ---------------------------------------------------------------- páginas web

static PAGE_URL: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(?i)https?://[^\s)\]>"']+"#).unwrap());

fn trim_url(url: &str) -> &str {
    url.trim_end_matches(['.', ',', ')', ';'])
}

/// Abre un enlace en el navegador de la persona.
pub async fn open_page(url: &str) -> Value {
    let url = trim_url(url.trim());
    let valid = PAGE_URL.find(url).map(|m| m.start() == 0 && m.end() == url.len()).unwrap_or(false);
    if !valid {
        return json!({"ok": false, "resumen": "Ese enlace no es válido.", "pasos": []});
    }
    #[cfg(windows)]
    let command = format!("Start-Process '{}'", url.replace('\'', "''"));
    #[cfg(target_os = "macos")]
    let command = format!("open '{}'", url.replace('\'', "'\\''"));
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let command = format!("nohup xdg-open '{}' >/dev/null 2>&1 &", url.replace('\'', "'\\''"));
    let home = crate::paths::home().to_string_lossy().into_owned();
    let result = super::shell::run_shell(&command, &home, "abrir-pagina").await;
    if result["ok"] == Value::Bool(true) {
        return json!({"ok": true, "resumen": "Abrí la página en el navegador.", "pasos": []});
    }
    let detail = result["stderr"].as_str().unwrap_or("").trim().to_string();
    json!({"ok": false, "resumen": if detail.is_empty() { "No pude abrir la página.".into() } else { detail }, "pasos": []})
}

/// Si la tarea solo pide abrir un enlace, ese enlace.
pub fn page_to_open(task: &str) -> String {
    static WANTS: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)abr|enlace|p[aá]gina|navegador|\bweb\b").unwrap());
    let Some(first) = PAGE_URL.find(task) else { return String::new() };
    if !WANTS.is_match(task) {
        return String::new();
    }
    trim_url(first.as_str()).to_string()
}

/// `controlar_pantalla`: devuelve (payload para el modelo, ui).
pub async fn screen_result(args: &Value, on_step: Option<StepFn>) -> (Value, Value) {
    let task = arg_str(args, "tarea").trim().to_string();
    let explanation = {
        let e = arg_str(args, "explanation").trim().to_string();
        if e.is_empty() { "Tomando el control de la pantalla".to_string() } else { e }
    };
    let direct = page_to_open(&task);
    let found = if !direct.is_empty() { open_page(&direct).await } else { hacer(&task, 15, on_step).await };
    let ok = found["ok"] == Value::Bool(true);
    let pasos: Vec<String> = found["pasos"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
    tracing::info!("pantalla ok={ok} pasos={}", pasos.len());
    let summary = found["resumen"].as_str().unwrap_or("").to_string();
    let steps = pasos.join("\n");
    let stdout = if steps.is_empty() { summary.clone() } else { format!("{summary}\n\n{steps}") };
    let ui = json!({
        "ok": ok,
        "exit_code": if ok { 0 } else { 1 },
        "stdout": stdout.trim(),
        "stderr": if ok { String::new() } else { summary.clone() },
        "cwd": "",
        "command": task,
        "explanation": explanation,
    });
    (json!({"ok": ok, "resumen": summary, "pasos": pasos}), ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases() {
        assert!(quiere_parar("¡Suelta el ratón!"));
        assert!(quiere_parar("detente"));
        assert!(quiere_parar("Ya, basta."));
        assert!(!quiere_parar("abre el navegador"));
        assert!(promete_soltar("Listo, te devuelvo el mouse."));
        assert!(!promete_soltar("Voy a abrir la página."));
    }

    #[test]
    fn pages() {
        assert_eq!(page_to_open("abre https://ejemplo.com/x."), "https://ejemplo.com/x");
        assert_eq!(page_to_open("haz clic en https://ejemplo.com"), "");
        assert_eq!(page_to_open("escribe hola"), "");
    }

    #[test]
    fn points_and_parse() {
        let p = point((100, 0, 1001, 501), &json!(500), &json!("1000")).unwrap();
        assert_eq!(p, (600, 500));
        let v = parse_step("```json\n{\"accion\": \"listo\"}\n```").unwrap();
        assert_eq!(v["accion"], "listo");
        assert!(parse_step("nada").is_err());
    }
}
