"""Descarga por rangos HTTP. La usan el oído y la voz local: 6 hilos y trozos de 8 MB."""

from __future__ import annotations

import threading
import time
import urllib.request
from collections.abc import Callable
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
from pathlib import Path


def read_range(url: str, start: int, end: int, cancelled: Callable[[], bool]) -> bytes:
    want = end - start + 1
    last_error: Exception | None = None
    for attempt in range(4):
        if cancelled():
            raise InterruptedError("cancel")
        headers = {"User-Agent": "Dino-Updater/1.0", "Range": f"bytes={start}-{end}"}
        request = urllib.request.Request(url, headers=headers)
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                status = int(getattr(response, "status", 0) or response.getcode() or 0)
                if status != 206:
                    raise RuntimeError(f"rango {status}")
                data = response.read()
                if len(data) != want:
                    raise RuntimeError("corto")
                return data
        except InterruptedError:
            raise
        except Exception as exc:
            last_error = exc
            time.sleep(0.4 * (attempt + 1))
    raise RuntimeError("red") from last_error


def pull_file(
    url: str,
    part: Path,
    expected: int,
    done_before: int,
    cancelled: Callable[[], bool],
    on_received: Callable[[int], None],
    *,
    margin: int = 4096,
) -> None:
    have = part.stat().st_size if part.is_file() else 0
    if have > expected:
        part.unlink(missing_ok=True)
        have = 0
    if have >= expected - margin:
        on_received(done_before + expected)
        return
    chunk = 8 * 1024 * 1024
    ranges: list[tuple[int, int]] = []
    pos = have
    while pos < expected:
        end = min(expected - 1, pos + chunk - 1)
        ranges.append((pos, end))
        pos = end + 1
    box: dict[str, object] = {"cursor": have, "extra": 0, "buf": {}}
    lock = threading.Lock()

    def job(item: tuple[int, int]) -> None:
        start, end = item
        data = read_range(url, start, end, cancelled)
        with lock:
            buf = box["buf"]
            assert isinstance(buf, dict)
            buf[start] = data
            box["extra"] = int(box["extra"]) + len(data)
            on_received(done_before + int(box["cursor"]) + int(box["extra"]))

    def flush_ready() -> None:
        with lock:
            buf = box["buf"]
            assert isinstance(buf, dict)
            cursor = int(box["cursor"])
            if cursor not in buf:
                on_received(done_before + cursor + int(box["extra"]))
                return
            with part.open("ab") as handle:
                while cursor in buf:
                    blob = buf.pop(cursor)
                    assert isinstance(blob, bytes)
                    handle.write(blob)
                    cursor += len(blob)
                    box["extra"] = int(box["extra"]) - len(blob)
                handle.flush()
            box["cursor"] = cursor
            on_received(done_before + cursor + int(box["extra"]))

    workers = 6
    with ThreadPoolExecutor(max_workers=workers) as pool:
        pending = iter(ranges)
        inflight: dict[object, tuple[int, int]] = {}

        def submit_next() -> bool:
            try:
                item = next(pending)
            except StopIteration:
                return False
            inflight[pool.submit(job, item)] = item
            return True

        for _ in range(workers):
            if not submit_next():
                break
        while inflight:
            if cancelled():
                pool.shutdown(wait=False, cancel_futures=True)
                raise InterruptedError("cancel")
            done, _ = wait(set(inflight), timeout=0.4, return_when=FIRST_COMPLETED)
            if not done:
                continue
            for fut in done:
                inflight.pop(fut, None)
                fut.result()
                submit_next()
            flush_ready()
    flush_ready()
    if int(box["cursor"]) < expected - margin:
        raise RuntimeError("incompleto")
