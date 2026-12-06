"""Arranque al iniciar sesión en el Mac.

La entrada es un LaunchAgent del usuario, com.softwcloud.dino. Si «inicio» está
apagado, solo se quita cuando apunta a esta copia. Si está encendido, se
reescribe cuando falta, cuando el programa ya no existe o cuando el comando
no es exactamente el de esta copia.
"""

from __future__ import annotations

import json
import plistlib
import sys
from pathlib import Path

RUN_NAME = "com.softwcloud.dino"
LAUNCH_AGENT = Path.home() / "Library" / "LaunchAgents" / f"{RUN_NAME}.plist"


def _root() -> Path:
    from backend.macos import app_root

    return app_root()


def _install_dir() -> Path:
    from backend.macos import placed_dir

    return placed_dir().resolve()


def startup_args() -> list[str]:
    root = _root()
    if getattr(sys, "frozen", False):
        return [str(Path(sys.executable).resolve()), "--inicio"]
    python = root / ".venv" / "bin" / "python3"
    if not python.exists():
        python = root / ".venv" / "bin" / "python"
    return [str(python), str(root / "desktop.py"), "--inicio"]


def startup_command() -> str:
    return " ".join(f'"{part}"' for part in startup_args())


def _inicio_enabled() -> bool:
    path = _install_dir() / "user" / "identidad.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, AttributeError):
        return False
    if not isinstance(data, dict):
        return False
    raw = data.get("inicio")
    if raw is None or str(raw).strip() == "":
        return False
    return str(raw).strip().lower() not in {"no", "false", "0"}


def _read_agent() -> dict | None:
    try:
        data = plistlib.loads(LAUNCH_AGENT.read_bytes())
    except (OSError, plistlib.InvalidFileException, ValueError):
        return None
    return data if isinstance(data, dict) else None


def _agent_args(data: dict | None) -> list[str]:
    if not data:
        return []
    raw = data.get("ProgramArguments")
    if not isinstance(raw, list):
        return []
    return [str(part) for part in raw]


def _same_file(left: Path, right: Path) -> bool:
    try:
        return left.exists() and right.exists() and left.resolve() == right.resolve()
    except OSError:
        return False


def _inside_install(path: Path) -> bool:
    try:
        path.resolve().relative_to(_install_dir())
    except (OSError, ValueError):
        return False
    return True


def _points_to_this_copy(data: dict | None) -> bool:
    args = _agent_args(data)
    if not args:
        return False
    saved = Path(args[0])
    ours = Path(startup_args()[0])
    if _same_file(saved, ours):
        return True
    return saved.exists() and _inside_install(saved)


def _command_exact(data: dict | None) -> bool:
    args = _agent_args(data)
    if not args:
        return False
    return " ".join(f'"{part}"' for part in args) == startup_command()


def _write_agent() -> None:
    LAUNCH_AGENT.parent.mkdir(parents=True, exist_ok=True)
    data = {
        "Label": RUN_NAME,
        "ProgramArguments": startup_args(),
        "RunAtLoad": True,
        "KeepAlive": False,
        "ProcessType": "Interactive",
        "WorkingDirectory": str(_root()),
    }
    LAUNCH_AGENT.write_bytes(plistlib.dumps(data))


def apply_startup(enabled: bool) -> None:
    """Deja el LaunchAgent igual que el interruptor de esta copia."""
    current = _read_agent()
    if not enabled:
        if _points_to_this_copy(current):
            LAUNCH_AGENT.unlink(missing_ok=True)
            print("inicio: quité el arranque de esta copia", flush=True)
        return
    saved = _agent_args(current)
    executable = Path(saved[0]) if saved else None
    needs_write = (
        current is None
        or not saved
        or executable is None
        or not executable.exists()
        or not _points_to_this_copy(current)
        or not _command_exact(current)
    )
    if not needs_write:
        return
    _write_agent()
    print("inicio: corregí la ruta para encender con el PC", flush=True)


def repair_startup() -> None:
    """Al abrir: si inicio está encendido, la ruta guardada tiene que ser esta copia."""
    try:
        apply_startup(_inicio_enabled())
    except Exception as exc:  # noqa: BLE001
        print(f"inicio: {exc}", flush=True)
