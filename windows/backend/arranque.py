"""Arranque con Windows. Si la opción está prendida, la ruta del ejecutable tiene que existir."""

from __future__ import annotations

import json
import sys
from pathlib import Path

RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
RUN_NAME = "Luna"


def app_root() -> Path:
    if getattr(sys, "frozen", False):
        return Path(sys.executable).resolve().parent
    return Path(__file__).resolve().parents[1]


def startup_command() -> str:
    root = app_root()
    if getattr(sys, "frozen", False):
        return f'"{Path(sys.executable).resolve()}" --inicio'
    pythonw = root / ".venv" / "Scripts" / "pythonw.exe"
    if not pythonw.exists():
        pythonw = root / ".venv" / "Scripts" / "python.exe"
    return f'"{pythonw.resolve()}" "{(root / "desktop.py").resolve()}" --inicio'


def _exe_in(command: str) -> Path | None:
    text = str(command or "").strip()
    if not text:
        return None
    if text.startswith('"'):
        end = text.find('"', 1)
        if end > 1:
            return Path(text[1:end])
    part = text.split(" ", 1)[0]
    return Path(part) if part else None


def _same_file(left: Path | None, right: Path | None) -> bool:
    if left is None or right is None:
        return False
    try:
        return left.resolve() == right.resolve()
    except OSError:
        return False


def _saved_command() -> str:
    import winreg

    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_READ) as key:
            value, _kind = winreg.QueryValueEx(key, RUN_NAME)
    except OSError:
        return ""
    return str(value or "")


def _write_command(command: str) -> None:
    import winreg

    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
        winreg.SetValueEx(key, RUN_NAME, 0, winreg.REG_SZ, command)


def _delete_command() -> None:
    import winreg

    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
            winreg.DeleteValue(key, RUN_NAME)
    except OSError:
        pass


def _points_here(command: str) -> bool:
    saved = _exe_in(command)
    here = _exe_in(startup_command())
    if _same_file(saved, here):
        return True
    if saved is None:
        return False
    try:
        return saved.resolve().parent == app_root()
    except OSError:
        try:
            return saved.parent.resolve() == app_root()
        except OSError:
            return False


def _inicio_on() -> bool:
    path = app_root() / "user" / "identidad.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, AttributeError):
        return False
    if not isinstance(data, dict):
        return False
    return str(data.get("inicio") or "no").strip().lower() not in {"", "no", "false", "0"}


def apply_startup(enabled: bool) -> None:
    """Deja la entrada de Windows apuntando a este programa, o la quita si era de esta copia."""
    expected = startup_command()
    saved = _saved_command()
    if not enabled:
        if saved and _points_here(saved):
            _delete_command()
            print("inicio: quité el arranque de esta copia", flush=True)
        return
    target = _exe_in(expected)
    registered = _exe_in(saved)
    broken = (
        not saved
        or target is None
        or not target.is_file()
        or registered is None
        or not registered.is_file()
        or not _same_file(registered, target)
        or saved.strip() != expected
    )
    if not broken:
        return
    _write_command(expected)
    print("inicio: corregí la ruta para encender con el PC", flush=True)


def repair_startup() -> None:
    """Al abrir: si la opción está prendida, comprueba la ruta y la arregla si ya no sirve."""
    try:
        apply_startup(_inicio_on())
    except OSError as exc:
        print(f"inicio: {exc}", flush=True)
