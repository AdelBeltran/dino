"""Ojos y manos de Atlas: ve la pantalla y usa el mouse y el teclado.

Mientras tiene el control, el puntero del sistema se cambia por una flecha naranja
y se desliza despacio hasta cada punto antes de hacer clic. Al soltar, Windows
recupera el puntero de siempre.
"""

from __future__ import annotations

import atexit
import ctypes
import io
import json
import math
import random
import re
import threading
import time
import unicodedata
from ctypes import wintypes
from typing import Callable

from PIL import Image, ImageDraw

# Copias propias para no cambiar los argtypes que usan glow.py y desktop.py.
user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)

try:
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
except Exception:
    pass

ULONG_PTR = ctypes.c_ulonglong if ctypes.sizeof(ctypes.c_void_p) == 8 else ctypes.c_ulong
user32.SetCursorPos.argtypes = [ctypes.c_int, ctypes.c_int]
user32.SetCursorPos.restype = wintypes.BOOL
user32.GetCursorPos.argtypes = [ctypes.POINTER(wintypes.POINT)]
user32.SetSystemCursor.argtypes = [wintypes.HANDLE, wintypes.DWORD]
user32.SetSystemCursor.restype = wintypes.BOOL
user32.CopyIcon.argtypes = [wintypes.HANDLE]
user32.CopyIcon.restype = wintypes.HANDLE
user32.DestroyCursor.argtypes = [wintypes.HANDLE]
user32.LoadCursorW.argtypes = [wintypes.HINSTANCE, ctypes.c_void_p]
user32.LoadCursorW.restype = wintypes.HANDLE
user32.SetCursor.argtypes = [wintypes.HANDLE]
user32.SetCursor.restype = wintypes.HANDLE
user32.SystemParametersInfoW.argtypes = [wintypes.UINT, wintypes.UINT, ctypes.c_void_p, wintypes.UINT]
user32.SystemParametersInfoW.restype = wintypes.BOOL
user32.MonitorFromWindow.argtypes = [wintypes.HWND, wintypes.DWORD]
user32.MonitorFromWindow.restype = wintypes.HANDLE
user32.MonitorFromPoint.argtypes = [wintypes.POINT, wintypes.DWORD]
user32.MonitorFromPoint.restype = wintypes.HANDLE
user32.IsIconic.argtypes = [wintypes.HWND]
user32.GetClipCursor.argtypes = [ctypes.POINTER(wintypes.RECT)]
user32.WindowFromPoint.argtypes = [wintypes.POINT]
user32.WindowFromPoint.restype = wintypes.HWND
user32.GetAncestor.argtypes = [wintypes.HWND, wintypes.UINT]
user32.GetAncestor.restype = wintypes.HWND
user32.SetForegroundWindow.argtypes = [wintypes.HWND]
user32.SetForegroundWindow.restype = wintypes.BOOL
user32.GetForegroundWindow.restype = wintypes.HWND
user32.BringWindowToTop.argtypes = [wintypes.HWND]
user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
user32.ShowWindow.restype = wintypes.BOOL
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user32.GetWindowThreadProcessId.restype = wintypes.DWORD
user32.AttachThreadInput.argtypes = [wintypes.DWORD, wintypes.DWORD, wintypes.BOOL]
user32.AttachThreadInput.restype = wintypes.BOOL
user32.keybd_event.argtypes = [wintypes.BYTE, wintypes.BYTE, wintypes.DWORD, ctypes.c_ulonglong]
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
kernel32.GetCurrentThreadId.restype = wintypes.DWORD

SPI_SETCURSORS = 0x0057
CURSOR_KINDS = (32512, 32513, 32649, 32515, 32646, 32514, 32650)
MONITOR_DEFAULTTONEAREST = 2

MOUSEEVENTF_LEFTDOWN = 0x0002
MOUSEEVENTF_LEFTUP = 0x0004
MOUSEEVENTF_RIGHTDOWN = 0x0008
MOUSEEVENTF_RIGHTUP = 0x0010
MOUSEEVENTF_WHEEL = 0x0800
KEYEVENTF_KEYUP = 0x0002
KEYEVENTF_UNICODE = 0x0004
INPUT_MOUSE = 0
INPUT_KEYBOARD = 1

VK = {
    "enter": 0x0D,
    "tab": 0x09,
    "escape": 0x1B,
    "esc": 0x1B,
    "espacio": 0x20,
    "space": 0x20,
    "retroceso": 0x08,
    "backspace": 0x08,
    "suprimir": 0x2E,
    "delete": 0x2E,
    "inicio": 0x24,
    "home": 0x24,
    "fin": 0x23,
    "end": 0x23,
    "arriba": 0x26,
    "up": 0x26,
    "abajo": 0x28,
    "down": 0x28,
    "izquierda": 0x25,
    "left": 0x25,
    "derecha": 0x27,
    "right": 0x27,
    "repag": 0x21,
    "pageup": 0x21,
    "avpag": 0x22,
    "pagedown": 0x22,
    "ctrl": 0x11,
    "control": 0x11,
    "alt": 0x12,
    "shift": 0x10,
    "win": 0x5B,
}
VK.update({chr(code).lower(): code for code in range(0x41, 0x5B)})
VK.update({str(digit): 0x30 + digit for digit in range(10)})
VK.update({f"f{index}": 0x6F + index for index in range(1, 13)})
BLOCKED_KEYS = {"win+l", "ctrl+alt+delete", "alt+f4"}


class MOUSEINPUT(ctypes.Structure):
    _fields_ = (
        ("dx", wintypes.LONG),
        ("dy", wintypes.LONG),
        ("mouseData", wintypes.DWORD),
        ("dwFlags", wintypes.DWORD),
        ("time", wintypes.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    )


class KEYBDINPUT(ctypes.Structure):
    _fields_ = (
        ("wVk", wintypes.WORD),
        ("wScan", wintypes.WORD),
        ("dwFlags", wintypes.DWORD),
        ("time", wintypes.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    )


class HARDWAREINPUT(ctypes.Structure):
    _fields_ = (
        ("uMsg", wintypes.DWORD),
        ("wParamL", wintypes.WORD),
        ("wParamH", wintypes.WORD),
    )


class INPUT(ctypes.Structure):
    class _U(ctypes.Union):
        _fields_ = (("mi", MOUSEINPUT), ("ki", KEYBDINPUT), ("hi", HARDWAREINPUT))

    _anonymous_ = ("u",)
    _fields_ = (("type", wintypes.DWORD), ("u", _U))


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = (
        ("biSize", wintypes.DWORD),
        ("biWidth", ctypes.c_long),
        ("biHeight", ctypes.c_long),
        ("biPlanes", wintypes.WORD),
        ("biBitCount", wintypes.WORD),
        ("biCompression", wintypes.DWORD),
        ("biSizeImage", wintypes.DWORD),
        ("biXPelsPerMeter", ctypes.c_long),
        ("biYPelsPerMeter", ctypes.c_long),
        ("biClrUsed", wintypes.DWORD),
        ("biClrImportant", wintypes.DWORD),
    )


class BITMAPINFO(ctypes.Structure):
    _fields_ = (("bmiHeader", BITMAPINFOHEADER), ("bmiColors", wintypes.DWORD * 1))


class ICONINFO(ctypes.Structure):
    _fields_ = (
        ("fIcon", wintypes.BOOL),
        ("xHotspot", wintypes.DWORD),
        ("yHotspot", wintypes.DWORD),
        ("hbmMask", wintypes.HBITMAP),
        ("hbmColor", wintypes.HBITMAP),
    )


class MONITORINFO(ctypes.Structure):
    _fields_ = (
        ("cbSize", wintypes.DWORD),
        ("rcMonitor", wintypes.RECT),
        ("rcWork", wintypes.RECT),
        ("dwFlags", wintypes.DWORD),
    )


user32.SendInput.argtypes = [wintypes.UINT, ctypes.POINTER(INPUT), ctypes.c_int]
user32.SendInput.restype = wintypes.UINT
user32.GetMonitorInfoW.argtypes = [wintypes.HANDLE, ctypes.POINTER(MONITORINFO)]
gdi32.CreateDIBSection.argtypes = [
    wintypes.HDC,
    ctypes.POINTER(BITMAPINFO),
    wintypes.UINT,
    ctypes.POINTER(ctypes.c_void_p),
    wintypes.HANDLE,
    wintypes.DWORD,
]
gdi32.CreateDIBSection.restype = wintypes.HBITMAP
gdi32.CreateBitmap.argtypes = [ctypes.c_int, ctypes.c_int, wintypes.UINT, wintypes.UINT, ctypes.c_void_p]
gdi32.CreateBitmap.restype = wintypes.HBITMAP
gdi32.DeleteObject.argtypes = [wintypes.HGDIOBJ]
user32.CreateIconIndirect.argtypes = [ctypes.POINTER(ICONINFO)]
user32.CreateIconIndirect.restype = wintypes.HANDLE

_lock = threading.Lock()
_held = False
_stop = threading.Event()
_hold_until = 0.0
_last_spot: tuple[int, int] | None = None
_focused: int | None = None
_OWN = {"Luna", "Dino", "Panter", "Atlas", "Nova", "Luna isla"}


class Stopped(Exception):
    pass


def _own_titles() -> set[str]:
    titles = set(_OWN)
    try:
        import backend.server as server

        titles.add(server.read_name())
    except Exception:
        pass
    return titles


def _send(*items: INPUT) -> None:
    batch = (INPUT * len(items))(*items)
    sent = user32.SendInput(len(items), batch, ctypes.sizeof(INPUT))
    if sent != len(items):
        raise OSError("Windows no aceptó la acción. Si la ventana es de administrador, no puedo tocarla.")


def _mouse(flags: int, data: int = 0) -> None:
    item = INPUT(type=INPUT_MOUSE)
    item.mi.dwFlags = flags
    item.mi.mouseData = ctypes.c_uint32(data).value
    _send(item)


def _key(vk: int, up: bool = False) -> None:
    item = INPUT(type=INPUT_KEYBOARD)
    item.ki.wVk = vk
    item.ki.dwFlags = KEYEVENTF_KEYUP if up else 0
    _send(item)


def _raiz(x: int, y: int):
    hwnd = user32.WindowFromPoint(wintypes.POINT(int(x), int(y)))
    if not hwnd:
        return None
    root = user32.GetAncestor(hwnd, 2)
    return root or hwnd


def _enfocar(hwnd) -> None:
    """Sin esto el clic mueve el mouse, pero las teclas siguen yendo a la ventana de antes."""
    if not hwnd:
        return
    if user32.IsIconic(hwnd):
        user32.ShowWindow(hwnd, 9)
        time.sleep(0.12)
    if user32.GetForegroundWindow() == hwnd:
        return
    current = kernel32.GetCurrentThreadId()
    target = user32.GetWindowThreadProcessId(hwnd, None)
    foreground = user32.GetForegroundWindow()
    fore_thread = user32.GetWindowThreadProcessId(foreground, None) if foreground else 0
    attached: list[int] = []
    for thread in (fore_thread, target):
        if thread and thread != current and thread not in attached and user32.AttachThreadInput(current, thread, True):
            attached.append(thread)
    user32.ShowWindow(hwnd, 5)
    user32.BringWindowToTop(hwnd)
    user32.keybd_event(0, 0, 0, 0)
    user32.SetForegroundWindow(hwnd)
    for thread in attached:
        user32.AttachThreadInput(current, thread, False)
    time.sleep(0.06)


def _orange_cursor() -> wintypes.HANDLE:
    size = 32
    image = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    arrow = [(2, 2), (2, 26), (8, 20), (13, 29), (17, 27), (12, 18), (21, 18)]
    draw.polygon(arrow, fill=(255, 138, 42, 255))
    draw.line(arrow + [arrow[0]], fill=(28, 16, 6, 255), width=1)
    raw = bytearray(image.tobytes("raw", "BGRA"))
    for index in range(0, len(raw), 4):
        alpha = raw[index + 3]
        raw[index] = raw[index] * alpha // 255
        raw[index + 1] = raw[index + 1] * alpha // 255
        raw[index + 2] = raw[index + 2] * alpha // 255
    info = BITMAPINFO()
    info.bmiHeader.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    info.bmiHeader.biWidth = size
    info.bmiHeader.biHeight = -size
    info.bmiHeader.biPlanes = 1
    info.bmiHeader.biBitCount = 32
    bits = ctypes.c_void_p()
    color = gdi32.CreateDIBSection(None, ctypes.byref(info), 0, ctypes.byref(bits), None, 0)
    if not color or not bits:
        raise OSError("No pude dibujar el puntero.")
    ctypes.memmove(bits, bytes(raw), len(raw))
    mask = gdi32.CreateBitmap(size, size, 1, 1, None)
    icon = ICONINFO(False, 2, 2, mask, color)
    cursor = user32.CreateIconIndirect(ctypes.byref(icon))
    gdi32.DeleteObject(color)
    gdi32.DeleteObject(mask)
    if not cursor:
        raise OSError("No pude crear el puntero.")
    return cursor


def tomar() -> None:
    global _held, _last_spot
    with _lock:
        if _held:
            return
        cursor = _orange_cursor()
        changed = False
        try:
            for kind in CURSOR_KINDS:
                copy = user32.CopyIcon(cursor)
                if not copy or not user32.SetSystemCursor(copy, kind):
                    raise OSError("No pude cambiar el puntero.")
                changed = True
        finally:
            user32.DestroyCursor(cursor)
            if changed:
                _held = True
                _last_spot = None


def _plano(texto: str) -> str:
    clean = unicodedata.normalize("NFD", texto or "")
    clean = "".join(ch for ch in clean if unicodedata.category(ch) != "Mn")
    clean = re.sub(r"[^a-z0-9\s]", " ", clean.lower())
    return re.sub(r"\s+", " ", clean).strip()


_PARAR = re.compile(
    r"("
    r"\b(?:suelta(?:me|r|lo)?|soltara)(?:\s+el|\s+la)?\s+(?:mouse|maus|raton|puntero|control)\b"
    r"|\bdeja de (?:mover|usar|tocar)(?:\s+el|\s+la)?\s+(?:mouse|maus|raton|puntero)\b"
    r"|\bdevuelve(?:me)?(?:\s+el|\s+la)?\s+(?:mouse|maus|raton|puntero|control)\b"
    r"|\b(?:detente|detenga|detenlo|detenerte|detener|detenga(?:te|lo)?)\b"
    r"|\b(?:parate|para ya|ya para|ya detente)\b"
    r"|\b(?:basta|alto|stop)\b"
    r"|\bno (?:sigas|continues|muevas)(?:\s+mas)?\b"
    r"|\bpar(?:a|ar|ate|es|en)(?:\s+el|\s+la)?\s+(?:mouse|maus|raton|puntero|control)\b"
    r")"
)
_PROMESA = re.compile(
    r"("
    r"\b(?:ya )?(?:voy a|te )?(?:parar|paro|detengo|suelto|soltare)\b"
    r"|\bsuelto (?:el |la )?(?:mouse|maus|raton|puntero|control)\b"
    r"|\b(?:te )?devuelvo (?:el |la )?(?:mouse|maus|raton|puntero|control)\b"
    r"|\bdejo (?:el |la )?(?:mouse|maus|raton|puntero)\b"
    r")"
)


def quiere_parar(texto: str) -> bool:
    clean = _plano(texto)
    return bool(clean and _PARAR.search(clean))


def promete_soltar(texto: str) -> bool:
    clean = _plano(texto)
    return bool(clean and _PROMESA.search(clean))


def activo() -> bool:
    return _held


def soltar() -> None:
    global _held
    with _lock:
        if not _held:
            return
        try:
            _mouse(MOUSEEVENTF_LEFTUP)
            _mouse(MOUSEEVENTF_RIGHTUP)
        except OSError:
            pass
        restored = False
        for _attempt in range(2):
            if user32.SystemParametersInfoW(SPI_SETCURSORS, 0, None, 0):
                restored = True
                break
            time.sleep(0.05)
        arrow = user32.LoadCursorW(None, 32512)
        if arrow:
            user32.SetCursor(arrow)
        _held = False
        if not restored:
            print("puntero: Windows no restauró el cursor", flush=True)


atexit.register(soltar)


def parar() -> None:
    global _hold_until
    _hold_until = time.time() + 8
    _stop.set()
    soltar()


def _cursor() -> tuple[int, int]:
    point = wintypes.POINT()
    user32.GetCursorPos(ctypes.byref(point))
    return point.x, point.y


def _check() -> None:
    if _stop.is_set():
        raise Stopped("Me pediste parar.")
    if _last_spot is not None:
        x, y = _cursor()
        if abs(x - _last_spot[0]) > 60 or abs(y - _last_spot[1]) > 60:
            raise Stopped("Moviste el mouse, así que te devuelvo el control.")


def _mirar(x: int, y: int) -> None:
    global _focused
    found = _raiz(x, y)
    if not found:
        return
    _focused = found
    _enfocar(found)


def _glide(x: int, y: int) -> None:
    global _last_spot
    _check()
    sx, sy = _cursor()
    dx, dy = x - sx, y - sy
    distance = math.hypot(dx, dy)
    if distance < 2:
        user32.SetCursorPos(x, y)
        _last_spot = (x, y)
        _mirar(x, y)
        return
    duration = min(1.1, max(0.35, 0.25 + 0.14 * math.log2(1 + distance / 30)))
    bend = random.choice((-1, 1)) * min(120.0, distance * 0.12)
    nx, ny = -dy / distance, dx / distance
    cx = sx + dx * 0.5 + nx * bend
    cy = sy + dy * 0.5 + ny * bend
    frames = max(12, int(duration * 90))
    started = time.perf_counter()
    for frame in range(1, frames + 1):
        if _stop.is_set():
            raise Stopped("Me pediste parar.")
        t = frame / frames
        ease = t * t * (3 - 2 * t)
        inv = 1 - ease
        px = inv * inv * sx + 2 * inv * ease * cx + ease * ease * x
        py = inv * inv * sy + 2 * inv * ease * cy + ease * ease * y
        user32.SetCursorPos(int(round(px)), int(round(py)))
        wait = started + duration * t - time.perf_counter()
        if wait > 0:
            time.sleep(wait)
    user32.SetCursorPos(x, y)
    time.sleep(0.05)
    _mirar(x, y)
    real = _cursor()
    if abs(real[0] - x) > 3 or abs(real[1] - y) > 3:
        _last_spot = real
        raise OSError("El puntero no llega a ese punto de la pantalla.")
    _last_spot = (x, y)
    time.sleep(0.12)


def _a_la_isla() -> bool:
    try:
        import backend.server as server

        return bool(server.tuck_away())
    except Exception:
        return False


def _rect(handle) -> tuple[int, int, int, int] | None:
    info = MONITORINFO()
    info.cbSize = ctypes.sizeof(MONITORINFO)
    if not handle or not user32.GetMonitorInfoW(handle, ctypes.byref(info)):
        return None
    rect = info.rcMonitor
    return rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top


def _reachable(frame: tuple[int, int, int, int] | None) -> bool:
    if frame is None:
        return False
    clip = wintypes.RECT()
    if not user32.GetClipCursor(ctypes.byref(clip)):
        return True
    left, top, width, height = frame
    cx, cy = left + width // 2, top + height // 2
    return clip.left <= cx < clip.right and clip.top <= cy < clip.bottom


def _monitor() -> tuple[int, int, int, int]:
    titles = _own_titles()
    chosen: list[tuple[int, int, int, int]] = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def visit(hwnd, _lparam):
        if not user32.IsWindowVisible(hwnd) or user32.IsIconic(hwnd):
            return True
        length = user32.GetWindowTextLengthW(hwnd)
        if length <= 0:
            return True
        buffer = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(hwnd, buffer, length + 1)
        if buffer.value in titles or buffer.value == "Program Manager":
            return True
        frame = _rect(user32.MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))
        if _reachable(frame):
            chosen.append(frame)
            return False
        return True

    user32.EnumWindows(visit, 0)
    if chosen:
        return chosen[0]
    x, y = _cursor()
    frame = _rect(user32.MonitorFromPoint(wintypes.POINT(x, y), MONITOR_DEFAULTTONEAREST))
    if _reachable(frame):
        return frame
    return 0, 0, user32.GetSystemMetrics(0), user32.GetSystemMetrics(1)


def foto() -> tuple[bytes, tuple[int, int, int, int]]:
    from PIL import ImageGrab

    left, top, width, height = _monitor()
    shot = ImageGrab.grab(bbox=(left, top, left + width, top + height), all_screens=True)
    shot.thumbnail((1600, 1600))
    handle = io.BytesIO()
    shot.convert("RGB").save(handle, format="JPEG", quality=70)
    return handle.getvalue(), (left, top, width, height)


def _point(frame: tuple[int, int, int, int], x: object, y: object) -> tuple[int, int]:
    left, top, width, height = frame
    try:
        px = min(1000.0, max(0.0, float(x)))
        py = min(1000.0, max(0.0, float(y)))
    except (TypeError, ValueError):
        raise ValueError("Faltan las coordenadas x,y.") from None
    return int(round(left + px / 1000 * (width - 1))), int(round(top + py / 1000 * (height - 1)))


def _click(down: int, up: int) -> None:
    _mouse(down)
    time.sleep(0.04)
    _mouse(up)


def _type(text: str) -> None:
    x, y = _cursor()
    _enfocar(_focused or _raiz(x, y))
    time.sleep(0.05)
    for char in text[:600]:
        _check()
        if ord(char) > 0xFFFF:
            continue
        if char == "\n":
            _key(0x0D)
            _key(0x0D, up=True)
        else:
            down = INPUT(type=INPUT_KEYBOARD)
            down.ki.wScan = ord(char)
            down.ki.dwFlags = KEYEVENTF_UNICODE
            up = INPUT(type=INPUT_KEYBOARD)
            up.ki.wScan = ord(char)
            up.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
            # El navegador se traga la letra si la pulsación y la suelta van en el mismo envío.
            _send(down)
            _send(up)
        time.sleep(0.02)


def _tap(name: str) -> None:
    x, y = _cursor()
    _enfocar(_focused or _raiz(x, y))
    time.sleep(0.04)
    clean = name.strip().lower().replace(" ", "")
    if clean in BLOCKED_KEYS:
        raise ValueError("Esa combinación no la uso.")
    parts = [part for part in clean.split("+") if part]
    if not parts or any(part not in VK for part in parts):
        raise ValueError(f"No conozco la tecla «{name}».")
    for part in parts:
        _key(VK[part])
        time.sleep(0.02)
    for part in reversed(parts):
        _key(VK[part], up=True)


def actuar(step: dict, frame: tuple[int, int, int, int]) -> str:
    action = str(step.get("accion") or "").strip().lower()
    if action in {"clic", "doble", "derecho", "mover"}:
        x, y = _point(frame, step.get("x"), step.get("y"))
        _glide(x, y)
        if action == "clic":
            _click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
        elif action == "doble":
            _click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
            time.sleep(0.09)
            _click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
        elif action == "derecho":
            _click(MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
        return f"{action} en {step.get('x')},{step.get('y')}"
    if action == "arrastrar":
        x, y = _point(frame, step.get("x"), step.get("y"))
        x2, y2 = _point(frame, step.get("x2"), step.get("y2"))
        _glide(x, y)
        _mouse(MOUSEEVENTF_LEFTDOWN)
        time.sleep(0.08)
        _glide(x2, y2)
        _mouse(MOUSEEVENTF_LEFTUP)
        return "arrastré"
    if action == "rueda":
        if step.get("x") is not None and step.get("y") is not None:
            _glide(*_point(frame, step.get("x"), step.get("y")))
        pasos = int(step.get("pasos") or -3)
        _mouse(MOUSEEVENTF_WHEEL, pasos * 120)
        return f"rueda {pasos}"
    if action == "escribir":
        text = str(step.get("texto") or "")
        if not text:
            raise ValueError("Falta el texto.")
        _type(text)
        return f"escribí «{text[:60]}»"
    if action == "tecla":
        _tap(str(step.get("tecla") or ""))
        return f"tecla {step.get('tecla')}"
    if action == "esperar":
        for _ in range(6):
            _check()
            time.sleep(0.2)
        return "esperé"
    raise ValueError(f"No conozco la acción «{action}».")


STEP_PROMPT = """Eres las manos de un asistente en un PC con Windows. Ves la pantalla en la imagen y controlas el mouse y el teclado.
Tarea de la persona: {tarea}

Lo que ya hiciste:
{hecho}

Mira la imagen con cuidado y decide la siguiente acción. Responde solo un objeto JSON con estas claves:
"veo": una frase de lo que ves y dónde está el objetivo.
"accion": una de clic, doble, derecho, mover, arrastrar, rueda, escribir, tecla, esperar, listo, no_puedo.
"x", "y": coordenadas del centro del objetivo, normalizadas de 0 a 1000 sobre la imagen. 0,0 es la esquina de arriba a la izquierda y 1000,1000 la de abajo a la derecha.
"x2", "y2": destino al arrastrar, en la misma escala.
"pasos": para la rueda, negativo baja y positivo sube.
"texto": lo que vas a escribir.
"tecla": tecla o combinación, por ejemplo enter, tab, escape, ctrl+a, ctrl+l, alt+tab.
"resumen": cuando la acción es listo o no_puedo, una frase para la persona.

Reglas:
Una sola acción por respuesta.
Para cambiar el texto de un campo: clic en el campo, después tecla ctrl+a, después escribir. escribir manda las teclas a la ventana del último clic. Si en la imagen siguiente el texto no aparece, haz clic otra vez en el campo y vuelve a escribir.
Usa listo solo cuando en la imagen se vea que la tarea quedó hecha.
Si el objetivo no está en la imagen, usa no_puedo y explica qué falta. No hagas clics a ciegas.
No envíes, no pagues, no borres y no cierres sin guardar si la tarea no lo pide con esas palabras.
No escribas contraseñas."""


def _parse(text: str) -> dict:
    match = re.search(r"\{.*\}", text or "", re.S)
    if not match:
        raise ValueError("La respuesta no traía la acción.")
    data = json.loads(match.group(0))
    if not isinstance(data, dict):
        raise ValueError("La respuesta no traía la acción.")
    return data


def hacer(
    tarea: str,
    ask: Callable[[str, bytes], str],
    max_steps: int = 15,
    on_step: Callable[[str], None] | None = None,
) -> dict:
    tarea = tarea.strip()
    if not tarea:
        return {"ok": False, "resumen": "No me dijiste qué hacer en la pantalla."}
    if quiere_parar(tarea) or time.time() < _hold_until:
        parar()
        return {"ok": False, "resumen": "Solté el mouse porque me pediste parar.", "pasos": []}
    _stop.clear()
    done: list[str] = []

    def tell(text: str) -> None:
        clean = " ".join(str(text or "").split())
        if not clean or on_step is None:
            return
        try:
            on_step(clean[:180])
        except Exception:
            pass

    try:
        if _a_la_isla():
            time.sleep(0.25)
        tomar()
        tell("Tomo el mouse y miro la pantalla.")
        for _ in range(max_steps):
            _check()
            image, frame = foto()
            prompt = STEP_PROMPT.format(tarea=tarea, hecho="\n".join(done[-10:]) or "Nada todavía.")
            step = _parse(ask(prompt, image))
            _check()
            action = str(step.get("accion") or "").strip().lower()
            if action == "listo":
                return {"ok": True, "resumen": str(step.get("resumen") or "Listo."), "pasos": done}
            if action == "no_puedo":
                return {"ok": False, "resumen": str(step.get("resumen") or step.get("veo") or "No pude."), "pasos": done}
            try:
                note = actuar(step, frame)
            except Stopped:
                raise
            except Exception as exc:
                note = f"falló {action}: {exc}"
            done.append(f"- {note}. Veía: {str(step.get('veo') or '')[:160]}")
            visto = str(step.get("veo") or "").strip()
            tell(f"{visto}. {note}" if visto else note)
            time.sleep(0.5)
        return {"ok": False, "resumen": "Llegué al límite de pasos sin terminar.", "pasos": done}
    except Stopped as exc:
        return {"ok": False, "resumen": str(exc), "pasos": done}
    finally:
        soltar()
