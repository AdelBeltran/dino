"""Luz de neón detrás de la isla, en una ventana transparente de verdad."""

from __future__ import annotations

import ctypes
import math
import threading
import time
import traceback
from ctypes import wintypes
from typing import Callable

MARGIN = 24
COLORS = {
    "luna": (180, 195, 244),
    "dino": (126, 214, 160),
    "panter": (242, 193, 78),
    "atlas": (255, 138, 42),
    "alerta": (255, 42, 48),
    "recordatorio": (255, 196, 36),
}

# Copias propias: otros módulos cambian los argtypes de ctypes.windll.gdi32 compartido.
user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

LRESULT = ctypes.c_ssize_t
WNDPROC = ctypes.WINFUNCTYPE(LRESULT, wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)
user32.DefWindowProcW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.DefWindowProcW.restype = LRESULT
user32.CreateWindowExW.restype = wintypes.HWND
user32.CreateWindowExW.argtypes = [
    wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD,
    ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
    wintypes.HWND, wintypes.HMENU, wintypes.HINSTANCE, wintypes.LPVOID,
]
user32.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wintypes.UINT]
user32.GetDC.restype = wintypes.HDC
user32.GetDC.argtypes = [wintypes.HWND]
user32.ReleaseDC.argtypes = [wintypes.HWND, wintypes.HDC]
gdi32.CreateCompatibleDC.restype = wintypes.HDC
gdi32.CreateCompatibleDC.argtypes = [wintypes.HDC]
gdi32.SelectObject.restype = wintypes.HGDIOBJ
gdi32.SelectObject.argtypes = [wintypes.HDC, wintypes.HGDIOBJ]
gdi32.DeleteObject.argtypes = [wintypes.HGDIOBJ]
gdi32.DeleteDC.argtypes = [wintypes.HDC]
gdi32.CreateDIBSection.restype = wintypes.HBITMAP
gdi32.CreateDIBSection.argtypes = [wintypes.HDC, ctypes.c_void_p, wintypes.UINT, ctypes.POINTER(ctypes.c_void_p), wintypes.HANDLE, wintypes.DWORD]
user32.UpdateLayeredWindow.argtypes = [
    wintypes.HWND, wintypes.HDC, ctypes.c_void_p, ctypes.c_void_p,
    wintypes.HDC, ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD,
]
user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
user32.FindWindowW.restype = wintypes.HWND


class WNDCLASSW(ctypes.Structure):
    _fields_ = [
        ("style", wintypes.UINT),
        ("lpfnWndProc", WNDPROC),
        ("cbClsExtra", ctypes.c_int),
        ("cbWndExtra", ctypes.c_int),
        ("hInstance", wintypes.HINSTANCE),
        ("hIcon", wintypes.HICON),
        ("hCursor", wintypes.HANDLE),
        ("hbrBackground", wintypes.HBRUSH),
        ("lpszMenuName", wintypes.LPCWSTR),
        ("lpszClassName", wintypes.LPCWSTR),
    ]


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [
        ("biSize", wintypes.DWORD),
        ("biWidth", wintypes.LONG),
        ("biHeight", wintypes.LONG),
        ("biPlanes", wintypes.WORD),
        ("biBitCount", wintypes.WORD),
        ("biCompression", wintypes.DWORD),
        ("biSizeImage", wintypes.DWORD),
        ("biXPelsPerMeter", wintypes.LONG),
        ("biYPelsPerMeter", wintypes.LONG),
        ("biClrUsed", wintypes.DWORD),
        ("biClrImportant", wintypes.DWORD),
    ]


class BLENDFUNCTION(ctypes.Structure):
    _fields_ = [
        ("BlendOp", ctypes.c_ubyte),
        ("BlendFlags", ctypes.c_ubyte),
        ("SourceConstantAlpha", ctypes.c_ubyte),
        ("AlphaFormat", ctypes.c_ubyte),
    ]


@WNDPROC
def _wndproc(hwnd, msg, wparam, lparam):
    return user32.DefWindowProcW(hwnd, msg, wparam, lparam)


def glow_pixels(width: int, height: int, color: tuple[int, int, int]) -> bytes:
    from PIL import Image, ImageChops, ImageDraw, ImageFilter

    full_w, full_h = width + MARGIN * 2, height + MARGIN * 2
    def pill(grow: int) -> Image.Image:
        shape = Image.new("L", (full_w, full_h), 0)
        ImageDraw.Draw(shape).rounded_rectangle(
            (MARGIN - grow, MARGIN - grow, MARGIN + width + grow - 1, MARGIN + height + grow - 1),
            radius=height // 2 + grow,
            fill=255,
        )
        return shape

    near = pill(4).filter(ImageFilter.GaussianBlur(3))
    mid = pill(7).filter(ImageFilter.GaussianBlur(6))
    far = pill(10).filter(ImageFilter.GaussianBlur(10)).point(lambda value: int(value * 0.55))
    alpha = ImageChops.lighter(ImageChops.lighter(near, mid), far)
    tint = [Image.new("L", (full_w, full_h), channel) for channel in color]
    red, green, blue = (ImageChops.multiply(channel, alpha) for channel in tint)
    return Image.merge("RGBA", (blue, green, red, alpha)).tobytes()


class Glow:
    def __init__(self, target: Callable[[], tuple[int, int, int, int, str] | None]) -> None:
        self.target = target
        self.hwnd = 0
        self.shown = False
        self.size = (0, 0)
        self.box = (0, 0, 0, 0)
        self.color = ""
        self.dc = None
        self.bitmap = None
        self.old = None
        threading.Thread(target=self.run, daemon=True).start()

    def run(self) -> None:
        try:
            self.create()
            started = time.monotonic()
            message = wintypes.MSG()
            while True:
                while user32.PeekMessageW(ctypes.byref(message), 0, 0, 0, 1):
                    user32.TranslateMessage(ctypes.byref(message))
                    user32.DispatchMessageW(ctypes.byref(message))
                try:
                    self.tick(time.monotonic() - started)
                except Exception:
                    traceback.print_exc()
                    self.release()
                    self.size = (0, 0)
                    self.color = ""
                    time.sleep(1)
                time.sleep(0.033)
        except Exception:
            traceback.print_exc()

    def create(self) -> None:
        instance = kernel32.GetModuleHandleW(None)
        klass = WNDCLASSW()
        klass.lpfnWndProc = _wndproc
        klass.hInstance = instance
        klass.lpszClassName = "LunaGlow"
        user32.RegisterClassW(ctypes.byref(klass))
        ex_style = 0x00080000 | 0x00000020 | 0x00000080 | 0x08000000 | 0x00000008
        self.hwnd = user32.CreateWindowExW(ex_style, "LunaGlow", "Luna brillo", 0x80000000, 0, 0, 1, 1, None, None, instance, None)

    def paint(self, width: int, height: int, color: str) -> None:
        if (width, height) == self.size and color == self.color and self.dc:
            return
        self.release()
        full_w, full_h = width + MARGIN * 2, height + MARGIN * 2
        screen = user32.GetDC(None)
        self.dc = gdi32.CreateCompatibleDC(screen)
        header = BITMAPINFOHEADER()
        header.biSize = ctypes.sizeof(BITMAPINFOHEADER)
        header.biWidth = full_w
        header.biHeight = -full_h
        header.biPlanes = 1
        header.biBitCount = 32
        bits = ctypes.c_void_p()
        self.bitmap = gdi32.CreateDIBSection(screen, ctypes.byref(header), 0, ctypes.byref(bits), None, 0)
        user32.ReleaseDC(None, screen)
        data = glow_pixels(width, height, COLORS.get(color, COLORS["luna"]))
        ctypes.memmove(bits, data, len(data))
        self.old = gdi32.SelectObject(self.dc, self.bitmap)
        self.size = (width, height)
        self.color = color

    def release(self) -> None:
        if self.dc:
            gdi32.SelectObject(self.dc, self.old)
            gdi32.DeleteObject(self.bitmap)
            gdi32.DeleteDC(self.dc)
        self.dc = self.bitmap = self.old = None

    def tick(self, seconds: float) -> None:
        spot = self.target()
        if not spot:
            if self.shown:
                user32.ShowWindow(self.hwnd, 0)
                self.shown = False
            return
        x, y, width, height, color = spot
        if width < 4 or height < 4:
            return
        self.paint(width, height, color)
        full_w, full_h = width + MARGIN * 2, height + MARGIN * 2
        left, top = x - MARGIN, y - MARGIN
        point = wintypes.POINT(left, top)
        size = wintypes.SIZE(full_w, full_h)
        source = wintypes.POINT(0, 0)
        if color in {"alerta", "recordatorio"}:
            pulse = 1.0 if math.sin(seconds * math.tau * 2.4) >= 0 else 0.08
        else:
            pulse = 0.8 + 0.2 * (0.5 + 0.5 * math.sin(seconds * math.tau / 1.7))
        blend = BLENDFUNCTION(0, 0, int(255 * pulse), 1)
        island = user32.FindWindowW(None, "Luna isla")
        # UpdateLayeredWindow deja el tamaño anterior cuando la isla se encoge.
        flags = 0x0010 | 0x0040
        if full_w < self.box[2] or full_h < self.box[3]:
            flags |= 0x0100
        user32.SetWindowPos(self.hwnd, island or wintypes.HWND(-1), left, top, full_w, full_h, flags)
        self.box = (left, top, full_w, full_h)
        user32.UpdateLayeredWindow(
            self.hwnd, None, ctypes.byref(point), ctypes.byref(size), self.dc, ctypes.byref(source), 0, ctypes.byref(blend), 2
        )
        self.shown = True
