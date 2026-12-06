"""Ojos y manos de Atlas: ve la pantalla y usa el mouse y el teclado (macOS).

Mientras tiene el control, aparece una flecha naranja sobre el puntero y se desliza
despacio hasta cada punto antes de hacer clic. Al soltar, la flecha desaparece y
queda el puntero de siempre.

Necesita dos permisos de macOS para Dino, en Ajustes del Sistema > Privacidad y
seguridad: Accesibilidad (mover el mouse y escribir) y Grabación de pantalla (ver).
"""

from __future__ import annotations

import atexit
import io
import json
import math
import os
import random
import re
import subprocess
import tempfile
import threading
import time
import unicodedata
from typing import Callable

from PIL import Image, ImageDraw

try:  # pyobjc solo existe en macOS
    import Quartz
    from Quartz import (
        CGEventCreate,
        CGEventCreateKeyboardEvent,
        CGEventCreateMouseEvent,
        CGEventCreateScrollWheelEvent,
        CGEventGetLocation,
        CGEventKeyboardSetUnicodeString,
        CGEventPost,
        CGEventSetFlags,
        CGEventSetIntegerValueField,
        CGGetActiveDisplayList,
        CGDisplayBounds,
        CGWindowListCopyWindowInfo,
        kCGEventLeftMouseDown,
        kCGEventLeftMouseDragged,
        kCGEventLeftMouseUp,
        kCGEventMouseMoved,
        kCGEventRightMouseDown,
        kCGEventRightMouseUp,
        kCGHIDEventTap,
        kCGMouseButtonLeft,
        kCGMouseButtonRight,
        kCGMouseEventClickState,
        kCGNullWindowID,
        kCGScrollEventUnitLine,
        kCGWindowListExcludeDesktopElements,
        kCGWindowListOptionOnScreenOnly,
    )
except ImportError:  # pragma: no cover
    Quartz = None

MODIFIER_FLAGS = {
    "shift": 0x20000,
    "ctrl": 0x40000,
    "control": 0x40000,
    "alt": 0x80000,
    "option": 0x80000,
    "opcion": 0x80000,
    "cmd": 0x100000,
    "command": 0x100000,
    "comando": 0x100000,
    "win": 0x100000,
    "meta": 0x100000,
}

# Códigos de tecla virtuales de macOS (teclado ANSI).
VK = {
    "enter": 36,
    "return": 36,
    "tab": 48,
    "escape": 53,
    "esc": 53,
    "espacio": 49,
    "space": 49,
    "retroceso": 51,
    "backspace": 51,
    "suprimir": 117,
    "delete": 117,
    "inicio": 115,
    "home": 115,
    "fin": 119,
    "end": 119,
    "arriba": 126,
    "up": 126,
    "abajo": 125,
    "down": 125,
    "izquierda": 123,
    "left": 123,
    "derecha": 124,
    "right": 124,
    "repag": 116,
    "pageup": 116,
    "avpag": 121,
    "pagedown": 121,
}
VK.update(
    {
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9,
        "b": 11, "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "o": 31, "u": 32,
        "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, "n": 45, "m": 46,
        "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23, "9": 25, "7": 26, "8": 28, "0": 29,
    }
)
VK.update(
    {
        "f1": 122, "f2": 120, "f3": 99, "f4": 118, "f5": 96, "f6": 97,
        "f7": 98, "f8": 100, "f9": 101, "f10": 109, "f11": 103, "f12": 111,
    }
)
# Combinaciones que nunca se mandan: bloquear pantalla, cerrar sesión, salir, forzar salida.
# Se comparan con los modificadores ordenados alfabéticamente (alt, cmd, ctrl, shift).
BLOCKED_KEYS = {
    "cmd+q",
    "cmd+shift+q",
    "cmd+ctrl+q",
    "alt+cmd+esc",
    "alt+cmd+escape",
    "cmd+shift+backspace",
    "cmd+shift+retroceso",
}

_lock = threading.Lock()
_held = False
_stop = threading.Event()
_hold_until = 0.0
_last_spot: tuple[int, int] | None = None
_button_down = False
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


def _need_quartz() -> None:
    if Quartz is None:
        raise OSError("Falta pyobjc-framework-Quartz. Instálalo con: pip install pyobjc-framework-Quartz")


def permisos(pedir: bool = False) -> tuple[bool, bool]:
    """(accesibilidad, grabación de pantalla). Con pedir=True macOS muestra su aviso."""
    accesibilidad = True
    pantalla = True
    try:
        from ApplicationServices import AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt

        accesibilidad = bool(AXIsProcessTrusted())
        if not accesibilidad and pedir:
            AXIsProcessTrustedWithOptions({kAXTrustedCheckOptionPrompt: True})
    except Exception:
        pass
    try:
        from Quartz import CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess

        pantalla = bool(CGPreflightScreenCaptureAccess())
        if not pantalla and pedir:
            pantalla = bool(CGRequestScreenCaptureAccess())
    except Exception:
        pass
    return accesibilidad, pantalla


def _exigir_permisos() -> None:
    accesibilidad, pantalla = permisos(pedir=True)
    if not accesibilidad:
        raise OSError(
            "Dino necesita el permiso de Accesibilidad. Actívalo en Ajustes del Sistema > "
            "Privacidad y seguridad > Accesibilidad y vuelve a intentarlo."
        )
    if not pantalla:
        raise OSError(
            "Dino necesita el permiso de Grabación de pantalla. Actívalo en Ajustes del Sistema > "
            "Privacidad y seguridad > Grabación de pantalla y vuelve a abrir Dino."
        )


# ---------- puntero naranja (ventana transparente que sigue al mouse) ----------

_overlay = {"window": None, "height": 32}
_overlay_tick = 0.0


def _arrow_png() -> bytes:
    size = 32
    image = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    arrow = [(2, 2), (2, 26), (8, 20), (13, 29), (17, 27), (12, 18), (21, 18)]
    draw.polygon(arrow, fill=(255, 138, 42, 255))
    draw.line(arrow + [arrow[0]], fill=(28, 16, 6, 255), width=1)
    handle = io.BytesIO()
    image.save(handle, format="PNG")
    return handle.getvalue()


def _on_main(func) -> None:
    """AppKit solo se toca desde el hilo principal."""
    try:
        from PyObjCTools import AppHelper

        AppHelper.callAfter(func)
    except Exception:
        pass


def _overlay_show(x: int, y: int) -> None:
    def build() -> None:
        try:
            import AppKit
            from Foundation import NSData

            if _overlay["window"] is None:
                size = 32
                window = AppKit.NSWindow.alloc().initWithContentRect_styleMask_backing_defer_(
                    ((0, 0), (size, size)), AppKit.NSWindowStyleMaskBorderless, AppKit.NSBackingStoreBuffered, False
                )
                window.setOpaque_(False)
                window.setBackgroundColor_(AppKit.NSColor.clearColor())
                window.setHasShadow_(False)
                window.setIgnoresMouseEvents_(True)
                window.setLevel_(AppKit.NSScreenSaverWindowLevel)
                window.setCollectionBehavior_(
                    AppKit.NSWindowCollectionBehaviorCanJoinAllSpaces
                    | AppKit.NSWindowCollectionBehaviorStationary
                    | AppKit.NSWindowCollectionBehaviorFullScreenAuxiliary
                )
                data = _arrow_png()
                image = AppKit.NSImage.alloc().initWithData_(NSData.dataWithBytes_length_(data, len(data)))
                view = AppKit.NSImageView.alloc().initWithFrame_(((0, 0), (size, size)))
                view.setImage_(image)
                window.setContentView_(view)
                _overlay["window"] = window
                _overlay["height"] = size
            _overlay_place(x, y)
            _overlay["window"].orderFrontRegardless()
        except Exception as exc:  # noqa: BLE001
            print(f"puntero: no pude mostrar la flecha naranja: {exc}", flush=True)

    _on_main(build)


def _overlay_place(x: int, y: int) -> None:
    import AppKit

    window = _overlay["window"]
    if window is None:
        return
    main_height = AppKit.NSScreen.screens()[0].frame().size.height
    # Quartz cuenta desde arriba; AppKit desde abajo. La punta de la flecha va en el puntero.
    window.setFrameOrigin_((x - 2, main_height - y - _overlay["height"] + 2))


def _overlay_move(x: int, y: int) -> None:
    global _overlay_tick
    now = time.perf_counter()
    if now - _overlay_tick < 0.012:
        return
    _overlay_tick = now

    def move() -> None:
        try:
            _overlay_place(x, y)
        except Exception:
            pass

    _on_main(move)


def _overlay_hide() -> None:
    def hide() -> None:
        try:
            if _overlay["window"] is not None:
                _overlay["window"].orderOut_(None)
        except Exception:
            pass

    _on_main(hide)


# ---------- entrada: mouse y teclado ----------

def _cursor() -> tuple[int, int]:
    point = CGEventGetLocation(CGEventCreate(None))
    return int(round(point.x)), int(round(point.y))


def _post(event) -> None:
    if event is None:
        raise OSError("macOS no aceptó la acción. Revisa el permiso de Accesibilidad de Dino.")
    CGEventPost(kCGHIDEventTap, event)


def _move(x: int, y: int) -> None:
    kind = kCGEventLeftMouseDragged if _button_down else kCGEventMouseMoved
    _post(CGEventCreateMouseEvent(None, kind, (x, y), kCGMouseButtonLeft))
    _overlay_move(x, y)


def _press(button: str, down: bool, clicks: int = 1) -> None:
    global _button_down
    x, y = _cursor()
    if button == "right":
        kind = kCGEventRightMouseDown if down else kCGEventRightMouseUp
        which = kCGMouseButtonRight
    else:
        kind = kCGEventLeftMouseDown if down else kCGEventLeftMouseUp
        which = kCGMouseButtonLeft
        _button_down = down
    event = CGEventCreateMouseEvent(None, kind, (x, y), which)
    if event is not None:
        CGEventSetIntegerValueField(event, kCGMouseEventClickState, clicks)
    _post(event)


def _click(button: str = "left", clicks: int = 1) -> None:
    _press(button, True, clicks)
    time.sleep(0.04)
    _press(button, False, clicks)


def _wheel(lines: int) -> None:
    _post(CGEventCreateScrollWheelEvent(None, kCGScrollEventUnitLine, 1, int(lines)))


def _key(code: int, down: bool, flags: int = 0) -> None:
    event = CGEventCreateKeyboardEvent(None, code, down)
    if event is not None and flags:
        CGEventSetFlags(event, flags)
    _post(event)


def _type_char(char: str) -> None:
    for down in (True, False):
        event = CGEventCreateKeyboardEvent(None, 0, down)
        if event is None:
            raise OSError("macOS no aceptó la acción. Revisa el permiso de Accesibilidad de Dino.")
        CGEventKeyboardSetUnicodeString(event, len(char), char)
        _post(event)


def tomar() -> None:
    global _held, _last_spot
    with _lock:
        if _held:
            return
        _need_quartz()
        _exigir_permisos()
        x, y = _cursor()
        _overlay_show(x, y)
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


_ISLA = re.compile(
    r"("
    r"\b(?:vete|ve|andas|anda|pasate|ponte|metete|escondete|quitate|muevete|regresa|vuelve|largate|retirate|apartate|fueras|fuera|vayas|vaya|vayase)\b.{0,40}\bisla\b"
    r"|\b(?:a|para|hacia) la isla\b"
    r")"
)


def quiere_parar(texto: str) -> bool:
    clean = _plano(texto)
    return bool(clean and _PARAR.search(clean))


def quiere_isla(texto: str) -> bool:
    clean = _plano(texto)
    return bool(clean and _ISLA.search(clean))


def ir_a_la_isla() -> bool:
    return _a_la_isla()


def promete_soltar(texto: str) -> bool:
    clean = _plano(texto)
    return bool(clean and _PROMESA.search(clean))


def activo() -> bool:
    return _held


def soltar() -> None:
    global _held, _button_down
    with _lock:
        if not _held:
            return
        if Quartz is not None:
            try:
                _button_down = False
                _press("left", False)
                _press("right", False)
            except OSError:
                pass
        _overlay_hide()
        _held = False


atexit.register(soltar)


def parar() -> None:
    global _hold_until
    _hold_until = time.time() + 8
    _stop.set()
    soltar()


def _check() -> None:
    if _stop.is_set():
        raise Stopped("Me pediste parar.")
    if _last_spot is not None:
        x, y = _cursor()
        if abs(x - _last_spot[0]) > 60 or abs(y - _last_spot[1]) > 60:
            raise Stopped("Moviste el mouse, así que te devuelvo el control.")


def _glide(x: int, y: int) -> None:
    global _last_spot
    _check()
    sx, sy = _cursor()
    dx, dy = x - sx, y - sy
    distance = math.hypot(dx, dy)
    if distance < 2:
        _move(x, y)
        _last_spot = (x, y)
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
        _move(int(round(px)), int(round(py)))
        wait = started + duration * t - time.perf_counter()
        if wait > 0:
            time.sleep(wait)
    _move(x, y)
    time.sleep(0.05)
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


# ---------- pantalla ----------

def _displays() -> list[tuple[int, int, int, int]]:
    status, ids, _count = CGGetActiveDisplayList(16, None, None)
    found: list[tuple[int, int, int, int]] = []
    for display in ids or []:
        bounds = CGDisplayBounds(display)
        found.append(
            (int(bounds.origin.x), int(bounds.origin.y), int(bounds.size.width), int(bounds.size.height))
        )
    return found


def _display_at(x: float, y: float) -> tuple[int, int, int, int] | None:
    for left, top, width, height in _displays():
        if left <= x < left + width and top <= y < top + height:
            return left, top, width, height
    return None


def _monitor() -> tuple[int, int, int, int]:
    """Pantalla de la ventana más al frente que no sea de Dino; si no hay, la del puntero."""
    titles = _own_titles()
    me = os.getpid()
    options = kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements
    for info in CGWindowListCopyWindowInfo(options, kCGNullWindowID) or []:
        if int(info.get("kCGWindowLayer", 1)) != 0:
            continue
        if int(info.get("kCGWindowOwnerPID", 0)) == me:
            continue
        name = str(info.get("kCGWindowName") or "")
        owner = str(info.get("kCGWindowOwnerName") or "")
        if name in titles or owner in titles or owner in {"Dock", "Window Server"}:
            continue
        bounds = info.get("kCGWindowBounds") or {}
        width = float(bounds.get("Width", 0))
        height = float(bounds.get("Height", 0))
        if width < 80 or height < 80:
            continue
        frame = _display_at(float(bounds.get("X", 0)) + width / 2, float(bounds.get("Y", 0)) + height / 2)
        if frame:
            return frame
    x, y = _cursor()
    frame = _display_at(x, y)
    if frame:
        return frame
    displays = _displays()
    return displays[0] if displays else (0, 0, 1440, 900)


def foto() -> tuple[bytes, tuple[int, int, int, int]]:
    left, top, width, height = _monitor()
    path = os.path.join(tempfile.gettempdir(), f"dino-pantalla-{os.getpid()}.png")
    try:
        # -x sin sonido, -R recorte en puntos de pantalla (la Retina se resuelve sola).
        done = subprocess.run(
            ["/usr/sbin/screencapture", "-x", "-t", "png", "-R", f"{left},{top},{width},{height}", path],
            capture_output=True,
            timeout=20,
            check=False,
        )
        if done.returncode != 0 or not os.path.isfile(path) or os.path.getsize(path) == 0:
            raise OSError(
                "No pude ver la pantalla. Activa Grabación de pantalla para Dino en Ajustes del Sistema > "
                "Privacidad y seguridad."
            )
        shot = Image.open(path)
        shot.load()
    finally:
        try:
            os.remove(path)
        except OSError:
            pass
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


def _type(text: str) -> None:
    for char in text[:600]:
        _check()
        if ord(char) > 0xFFFF:
            continue
        if char == "\n":
            _key(VK["enter"], True)
            _key(VK["enter"], False)
        else:
            _type_char(char)
        time.sleep(0.025)


def _tap(name: str) -> None:
    clean = name.strip().lower().replace(" ", "")
    parts = [part for part in clean.split("+") if part]
    if not parts:
        raise ValueError(f"No conozco la tecla «{name}».")
    mods = [part for part in parts if part in MODIFIER_FLAGS]
    keys = [part for part in parts if part not in MODIFIER_FLAGS]
    if len(keys) != 1 or keys[0] not in VK:
        raise ValueError(f"No conozco la tecla «{name}».")
    names = {
        "cmd": "cmd", "command": "cmd", "comando": "cmd", "win": "cmd", "meta": "cmd",
        "alt": "alt", "option": "alt", "opcion": "alt",
        "ctrl": "ctrl", "control": "ctrl",
        "shift": "shift",
    }
    canon_mods = {names[part] for part in mods}
    # En el Mac los atajos son con comando: ctrl+a de Windows equivale a cmd+a.
    if "ctrl" in canon_mods and "cmd" not in canon_mods and len(keys[0]) == 1:
        canon_mods = (canon_mods - {"ctrl"}) | {"cmd"}
    canon = "+".join(sorted(canon_mods) + [keys[0]])
    if canon in BLOCKED_KEYS:
        raise ValueError("Esa combinación no la uso.")
    flags = 0
    for part in canon_mods:
        flags |= MODIFIER_FLAGS[part]
    _key(VK[keys[0]], True, flags)
    time.sleep(0.02)
    _key(VK[keys[0]], False, flags)


def actuar(step: dict, frame: tuple[int, int, int, int]) -> str:
    action = str(step.get("accion") or "").strip().lower()
    if action in {"clic", "doble", "derecho", "mover"}:
        x, y = _point(frame, step.get("x"), step.get("y"))
        _glide(x, y)
        if action == "clic":
            _click("left", 1)
        elif action == "doble":
            _click("left", 1)
            time.sleep(0.09)
            _click("left", 2)
        elif action == "derecho":
            _click("right", 1)
        return f"{action} en {step.get('x')},{step.get('y')}"
    if action == "arrastrar":
        x, y = _point(frame, step.get("x"), step.get("y"))
        x2, y2 = _point(frame, step.get("x2"), step.get("y2"))
        _glide(x, y)
        _press("left", True)
        time.sleep(0.08)
        _glide(x2, y2)
        _press("left", False)
        return "arrastré"
    if action == "rueda":
        if step.get("x") is not None and step.get("y") is not None:
            _glide(*_point(frame, step.get("x"), step.get("y")))
        pasos = int(step.get("pasos") or -3)
        _wheel(pasos * 3)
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


STEP_PROMPT = """Eres las manos de un asistente en un Mac. Ves la pantalla en la imagen y controlas el mouse y el teclado.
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
"tecla": tecla o combinación de Mac, por ejemplo enter, tab, escape, cmd+a, cmd+l, cmd+tab, cmd+c, cmd+v.
"resumen": cuando la acción es listo o no_puedo, una frase para la persona.

Reglas:
Una sola acción por respuesta.
Para cambiar el texto de un campo: clic en el campo, después tecla cmd+a, después escribir.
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
    if quiere_isla(tarea) and not re.search(r"\b(?:clic|escribe|abrir|abre|busca|mouse|teclado)\b", _plano(tarea)):
        moved = _a_la_isla()
        return {
            "ok": moved,
            "resumen": "Ya estoy en la isla." if moved else "La isla está apagada.",
            "pasos": [],
        }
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
        try:
            tomar()
        except OSError as exc:
            return {"ok": False, "resumen": str(exc), "pasos": done}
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
