"""Tareas con recordatorio, guardadas en user/tareas.json.

Cada tarea tiene una hora y una forma de repetirse: una vez, todos los días,
algunos días de la semana, algunos días del mes o una expresión cron de cinco
campos. El reloj se despierta al empezar cada minuto; cuando llega la hora avisa
enseguida y, si la tarea lo pide, abre un programa, corre un comando o le pide a la IA
que lea lo escrito y lo ejecute. El resultado se anuncia aparte cuando termina.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import threading
import time
import uuid
from datetime import date, datetime, timedelta
from pathlib import Path
from typing import Callable

REPEATS = {"una", "diario", "semana", "mes", "cron"}
ACTIONS = {"ninguna", "programa", "cmd", "ia"}
_ai_runner: Callable[[str], str] | None = None
WEEKDAYS_ES = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"]
LATE_LIMIT = timedelta(hours=12)

_lock = threading.RLock()
_path: Path | None = None
_on_due: Callable[[list[dict]], None] | None = None
_on_result: Callable[[dict, str], None] | None = None
_started = False


def set_ai_runner(runner: Callable[[str], str]) -> None:
    """La registra el servidor: ejecuta con la IA el texto de una tarea."""
    global _ai_runner
    _ai_runner = runner


def setup(
    user_dir: Path,
    on_due: Callable[[list[dict]], None],
    on_result: Callable[[dict, str], None] | None = None,
) -> None:
    global _path, _on_due, _on_result
    _path = user_dir / "tareas.json"
    _on_due = on_due
    _on_result = on_result


def _now() -> datetime:
    return datetime.now().replace(second=0, microsecond=0)


def _read() -> list[dict]:
    if _path is None:
        return []
    try:
        data = json.loads(_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, ValueError):
        return []
    items = data.get("tareas") if isinstance(data, dict) else data
    return [item for item in items or [] if isinstance(item, dict) and item.get("id")]


def _write(items: list[dict]) -> None:
    if _path is None:
        return
    _path.parent.mkdir(parents=True, exist_ok=True)
    tmp = _path.with_suffix(".tmp")
    tmp.write_text(json.dumps({"tareas": items}, ensure_ascii=False, indent=2), encoding="utf-8")
    os.replace(tmp, _path)


# ---------- cron ----------

def _field(spec: str, low: int, high: int) -> set[int]:
    values: set[int] = set()
    for part in spec.split(","):
        part = part.strip()
        if not part:
            raise ValueError("campo vacío")
        step = 1
        if "/" in part:
            part, raw_step = part.split("/", 1)
            step = int(raw_step)
            if step < 1:
                raise ValueError("paso inválido")
        if part in {"*", "?"}:
            start, end = low, high
        elif "-" in part:
            a, b = part.split("-", 1)
            start, end = int(a), int(b)
        else:
            start = int(part)
            end = high if step > 1 else start
        if start < low or end > high or start > end:
            raise ValueError(f"{part} está fuera de {low}-{high}")
        values.update(range(start, end + 1, step))
    return values


def parse_cron(expr: str) -> tuple[set[int], set[int], set[int], set[int], set[int], bool, bool]:
    fields = (expr or "").split()
    if len(fields) != 5:
        raise ValueError("La expresión cron lleva 5 campos: minuto hora día-del-mes mes día-de-la-semana.")
    minutes = _field(fields[0], 0, 59)
    hours = _field(fields[1], 0, 23)
    doms = _field(fields[2], 1, 31)
    months = _field(fields[3], 1, 12)
    dows = {0 if value == 7 else value for value in _field(fields[4], 0, 7)}
    return minutes, hours, doms, months, dows, fields[2] in {"*", "?"}, fields[4] in {"*", "?"}


def _cron_next(expr: str, after: datetime) -> datetime | None:
    minutes, hours, doms, months, dows, any_dom, any_dow = parse_cron(expr)
    day = after.date()
    for _ in range(0, 4 * 366):
        cron_dow = (day.weekday() + 1) % 7
        if any_dom and any_dow:
            day_ok = True
        elif any_dom:
            day_ok = cron_dow in dows
        elif any_dow:
            day_ok = day.day in doms
        else:
            day_ok = day.day in doms or cron_dow in dows
        if day.month in months and day_ok:
            for hour in sorted(hours):
                for minute in sorted(minutes):
                    moment = datetime(day.year, day.month, day.day, hour, minute)
                    if moment > after:
                        return moment
        day += timedelta(days=1)
    return None


# ---------- horario ----------

def _hour(task: dict) -> tuple[int, int]:
    match = re.fullmatch(r"(\d{1,2}):(\d{2})", str(task.get("hora") or "").strip())
    if not match:
        return 9, 0
    return min(23, int(match.group(1))), min(59, int(match.group(2)))


def _start(task: dict) -> date:
    try:
        return date.fromisoformat(str(task.get("fecha") or ""))
    except ValueError:
        return date.today()


def next_run(task: dict, after: datetime) -> datetime | None:
    if not task.get("activa", True) or task.get("hecha"):
        return None
    repeat = task.get("repetir") or "una"
    if repeat == "cron":
        try:
            found = _cron_next(str(task.get("cron") or ""), after)
        except ValueError:
            return None
        start = datetime.combine(_start(task), datetime.min.time()) if task.get("fecha") else None
        while found and start and found < start:
            found = _cron_next(str(task.get("cron") or ""), found)
        return found
    hour, minute = _hour(task)
    start = _start(task)
    if repeat == "una":
        moment = datetime(start.year, start.month, start.day, hour, minute)
        return moment if moment > after else None
    weekdays = {int(item) for item in task.get("dias") or [] if str(item).isdigit() and 1 <= int(item) <= 7}
    monthdays = {int(item) for item in task.get("diasMes") or [] if str(item).isdigit() and 1 <= int(item) <= 31}
    day = max(start, after.date())
    for _ in range(0, 2 * 366):
        if repeat == "diario":
            ok = True
        elif repeat == "semana":
            ok = (day.weekday() + 1) in weekdays
        else:
            ok = day.day in monthdays
        if ok:
            moment = datetime(day.year, day.month, day.day, hour, minute)
            if moment > after:
                return moment
        day += timedelta(days=1)
    return None


def describe(task: dict) -> str:
    repeat = task.get("repetir") or "una"
    hour = str(task.get("hora") or "09:00")
    if repeat == "una":
        return f"el {task.get('fecha')} a las {hour}"
    if repeat == "diario":
        return f"todos los días a las {hour}"
    if repeat == "semana":
        names = [WEEKDAYS_ES[int(day) - 1] for day in sorted(task.get("dias") or []) if 1 <= int(day) <= 7]
        return f"cada {', '.join(names) or 'semana'} a las {hour}"
    if repeat == "mes":
        days = ", ".join(str(day) for day in sorted(task.get("diasMes") or []))
        return f"los días {days or '?'} de cada mes a las {hour}"
    return f"cron «{task.get('cron')}»"


def _clean(task: dict, data: dict) -> dict:
    out = dict(task)
    for key in ("titulo", "nota", "fecha", "hora", "cron"):
        if key in data and data[key] is not None:
            out[key] = str(data[key]).strip()
    if "repetir" in data and data["repetir"] in REPEATS:
        out["repetir"] = data["repetir"]
    if "dias" in data and isinstance(data["dias"], list):
        out["dias"] = sorted({int(item) for item in data["dias"] if str(item).isdigit() and 1 <= int(item) <= 7})
    if "diasMes" in data and isinstance(data["diasMes"], list):
        out["diasMes"] = sorted({int(item) for item in data["diasMes"] if str(item).isdigit() and 1 <= int(item) <= 31})
    if isinstance(data.get("accion"), dict):
        kind = str(data["accion"].get("tipo") or "ninguna")
        out["accion"] = {
            "tipo": kind if kind in ACTIONS else "ninguna",
            "valor": str(data["accion"].get("valor") or "").strip(),
        }
    for key in ("activa", "hecha"):
        if key in data and data[key] is not None:
            out[key] = bool(data[key])
    out["titulo"] = (out.get("titulo") or "").strip()[:160]
    out["nota"] = (out.get("nota") or "")[:4000]
    out.setdefault("repetir", "una")
    out.setdefault("dias", [])
    out.setdefault("diasMes", [])
    out.setdefault("cron", "")
    out.setdefault("accion", {"tipo": "ninguna", "valor": ""})
    out.setdefault("activa", True)
    out.setdefault("hecha", False)
    if not re.fullmatch(r"\d{1,2}:\d{2}", str(out.get("hora") or "")):
        out["hora"] = "09:00"
    else:
        hour, minute = _hour(out)
        out["hora"] = f"{hour:02d}:{minute:02d}"
    try:
        date.fromisoformat(str(out.get("fecha") or ""))
    except ValueError:
        out["fecha"] = date.today().isoformat()
    return out


def _problem(task: dict) -> str:
    if not task.get("titulo"):
        return "Falta el título de la tarea."
    repeat = task.get("repetir")
    if repeat == "semana" and not task.get("dias"):
        return "Elige al menos un día de la semana."
    if repeat == "mes" and not task.get("diasMes"):
        return "Elige al menos un día del mes."
    if repeat == "cron":
        try:
            parse_cron(str(task.get("cron") or ""))
        except ValueError as exc:
            return f"La expresión cron no sirve: {exc}"
    action = task.get("accion") or {}
    if action.get("tipo") in {"programa", "cmd"} and not action.get("valor"):
        return "La acción está vacía. Escribe el programa o el comando."
    if action.get("tipo") == "ia" and not (action.get("valor") or task.get("nota") or task.get("titulo")):
        return "Escribe qué debe leer y ejecutar la IA."
    return ""


def _stamp(task: dict) -> dict:
    nxt = next_run(task, _now())
    task["proxima"] = nxt.isoformat(timespec="minutes") if nxt else ""
    task["cuando"] = describe(task)
    return task


# ---------- API ----------

def list_tasks() -> list[dict]:
    with _lock:
        items = [_stamp(dict(item)) for item in _read()]
    items.sort(key=lambda item: (bool(item.get("hecha")), item.get("proxima") or "9999", item.get("creada") or ""))
    return items


def create(data: dict) -> dict:
    with _lock:
        task = _clean(
            {
                "id": uuid.uuid4().hex[:12],
                "creada": datetime.now().isoformat(timespec="seconds"),
                "desde": _now().isoformat(timespec="minutes"),
            },
            data,
        )
        problem = _problem(task)
        if problem:
            raise ValueError(problem)
        _stamp(task)
        items = _read()
        items.append(task)
        _write(items)
        return task


def update(task_id: str, data: dict) -> dict:
    with _lock:
        items = _read()
        for index, item in enumerate(items):
            if item.get("id") == task_id:
                task = _clean(item, data)
                problem = _problem(task)
                if problem:
                    raise ValueError(problem)
                if any(key in data for key in ("fecha", "hora", "repetir", "dias", "diasMes", "cron", "activa", "hecha")):
                    task["desde"] = _now().isoformat(timespec="minutes")
                _stamp(task)
                items[index] = task
                _write(items)
                return task
    raise KeyError(task_id)


def delete(task_id: str) -> bool:
    with _lock:
        items = _read()
        kept = [item for item in items if item.get("id") != task_id]
        if len(kept) == len(items):
            return False
        _write(kept)
        return True


def find(text: str) -> dict | None:
    needle = (text or "").strip().strip("[]").strip().lower()
    if not needle:
        return None
    items = _read()
    for item in items:
        if item.get("id") == needle:
            return item
    exact = [item for item in items if str(item.get("titulo") or "").strip().lower() == needle]
    if len(exact) == 1:
        return exact[0]
    matches = [item for item in items if needle in str(item.get("titulo") or "").lower()]
    return matches[0] if len(matches) == 1 else None


# ---------- reloj ----------

def ai_order(task: dict) -> str:
    """Lo que la IA tiene que leer: el texto de la acción, y si falta, el título y la nota."""
    action = task.get("accion") or {}
    lines = []
    title = str(task.get("titulo") or "").strip()
    note = str(task.get("nota") or "").strip()
    order = str(action.get("valor") or "").strip()
    if title:
        lines.append(f"Título: {title}")
    if note:
        lines.append(f"Nota: {note}")
    if order:
        lines.append(f"Instrucción: {order}")
    return "\n".join(lines)


def run_action(task: dict) -> str:
    action = task.get("accion") or {}
    kind = action.get("tipo")
    value = str(action.get("valor") or "").strip()
    if kind == "ia":
        order = ai_order(task)
        if not order:
            return "No hay nada escrito para que la IA lo ejecute."
        if _ai_runner is None:
            return "La IA no está lista para ejecutar esta tarea."
        try:
            return (_ai_runner(order) or "La IA terminó sin decir qué hizo.").strip()[:800]
        except Exception as exc:  # noqa: BLE001
            return f"La IA no pudo ejecutarla: {exc}"[:800]
    if kind not in {"programa", "cmd"} or not value:
        return ""
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    try:
        if kind == "programa":
            target = value.strip('"')
            if os.path.exists(target):
                os.startfile(target)  # noqa: S606
            else:
                subprocess.Popen(["cmd.exe", "/c", "start", "", value], creationflags=flags)
            return f"Abrí {value}"
        done = subprocess.run(
            ["cmd.exe", "/c", value],
            capture_output=True,
            text=True,
            timeout=300,
            creationflags=flags,
            encoding="utf-8",
            errors="replace",
        )
        output = (done.stdout or "") + (done.stderr or "")
        return f"Código {done.returncode}. {output.strip()[:600]}"
    except subprocess.TimeoutExpired:
        return "El comando tardó más de 5 minutos y lo detuve."
    except OSError as exc:
        return f"No pude ejecutar la acción: {exc}"


def tick() -> list[dict]:
    now = _now()
    fired: list[dict] = []
    with _lock:
        items = _read()
        changed = False
        for item in items:
            if not item.get("activa", True) or item.get("hecha"):
                continue
            marks = []
            for key in ("ultimaVez", "desde", "creada"):
                try:
                    marks.append(datetime.fromisoformat(str(item.get(key) or "")))
                except ValueError:
                    continue
            since = max(marks) if marks else now - timedelta(minutes=1)
            due = next_run(item, since.replace(second=0, microsecond=0))
            if not due or due > now:
                continue
            item["ultimaVez"] = now.isoformat(timespec="minutes")
            changed = True
            if now - due > LATE_LIMIT:
                continue
            fired.append(dict(item, atrasada=(now - due) > timedelta(minutes=2)))
        if changed:
            _write(items)
    return fired


def _finish(task: dict) -> None:
    """Corre la acción después de avisar, para no hacer esperar el aviso."""
    try:
        result = run_action(task)
    except Exception as exc:  # noqa: BLE001
        result = f"No pude ejecutar la acción: {exc}"
    if not result:
        return
    with _lock:
        items = _read()
        for item in items:
            if item.get("id") == task["id"]:
                item["ultimoResultado"] = result[:800]
        _write(items)
    kind = (task.get("accion") or {}).get("tipo")
    if kind in {"ia", "cmd"} and _on_result:
        try:
            _on_result(task, result)
        except Exception as exc:  # noqa: BLE001
            print(f"tareas resultado: {exc}", flush=True)


def _loop() -> None:
    while True:
        try:
            fired = tick()
            if fired and _on_due:
                _on_due(fired)
            for task in fired:
                if (task.get("accion") or {}).get("tipo") in {"programa", "cmd", "ia"}:
                    threading.Thread(target=_finish, args=(task,), daemon=True, name="tarea-accion").start()
        except Exception as exc:  # noqa: BLE001
            print(f"tareas: {exc}", flush=True)
        now = datetime.now()
        time.sleep(min(10.0, 60.05 - now.second - now.microsecond / 1_000_000))


def start() -> None:
    global _started
    if _started:
        return
    _started = True
    threading.Thread(target=_loop, daemon=True, name="tareas").start()


# ---------- herramienta de la IA ----------

def _short(task: dict) -> str:
    state = "hecha" if task.get("hecha") else ("pausada" if not task.get("activa", True) else "pendiente")
    action = task.get("accion") or {}
    extra = ""
    if action.get("tipo") == "programa":
        extra = f", abre {action.get('valor')}"
    elif action.get("tipo") == "cmd":
        extra = f", corre el comando {action.get('valor')}"
    elif action.get("tipo") == "ia":
        extra = ", la ejecuta la IA"
    note = f" Nota: {task['nota']}" if task.get("nota") else ""
    nxt = f" Próximo aviso: {task['proxima']}." if task.get("proxima") else ""
    kind = "tarea" if action.get("tipo") in {"programa", "cmd", "ia"} else "recordatorio"
    return f"[{task['id']}] {kind}: {task['titulo']} ({state}, {task.get('cuando')}{extra}).{nxt}{note}"


def tool(args: dict) -> dict:
    action = str(args.get("accion") or "listar").strip().lower()
    now = datetime.now()
    header = f"Ahora es {WEEKDAYS_ES[now.weekday()]} {now.strftime('%Y-%m-%d %H:%M')}."
    try:
        if action == "listar":
            items = list_tasks()
            pending = [item for item in items if not item.get("hecha")]
            if args.get("todas"):
                pending = items
            body = "\n".join(_short(item) for item in pending) or "No hay tareas pendientes."
            return {"ok": True, "texto": f"{header}\n{body}", "total": len(pending)}
        data: dict = {}
        for key in ("titulo", "nota", "fecha", "hora", "repetir", "cron"):
            if args.get(key) not in (None, ""):
                data[key] = args[key]
        if isinstance(args.get("dias"), list):
            data["dias"] = args["dias"]
        if isinstance(args.get("diasMes"), list):
            data["diasMes"] = args["diasMes"]
        if args.get("accionTipo"):
            data["accion"] = {"tipo": args.get("accionTipo"), "valor": args.get("accionValor") or ""}
        if args.get("activa") is not None:
            data["activa"] = bool(args["activa"])
        if action == "crear":
            task = _stamp(create(data))
            return {"ok": True, "texto": f"{header}\nCreé {_short(task)}", "id": task["id"]}
        target = find(str(args.get("id") or "")) or find(str(args.get("buscar") or ""))
        if target is None:
            return {"ok": False, "texto": f"{header}\nNo encontré una sola tarea con eso. Llama listar y usa el id."}
        if action == "editar":
            task = update(target["id"], data)
            return {"ok": True, "texto": f"{header}\nActualicé: {_short(task)}"}
        if action == "completar":
            task = update(target["id"], {"hecha": True})
            return {"ok": True, "texto": f"Marqué como hecha: {task['titulo']}."}
        if action == "reabrir":
            task = update(target["id"], {"hecha": False, "activa": True})
            return {"ok": True, "texto": f"La volví a dejar pendiente: {_short(_stamp(task))}"}
        if action == "borrar":
            delete(target["id"])
            return {"ok": True, "texto": f"Borré {_short(_stamp(target))}"}
    except ValueError as exc:
        return {"ok": False, "texto": str(exc)}
    except KeyError:
        return {"ok": False, "texto": "Esa tarea ya no existe."}
    return {"ok": False, "texto": "Acción desconocida. Usa listar, crear, editar, completar, reabrir o borrar."}
