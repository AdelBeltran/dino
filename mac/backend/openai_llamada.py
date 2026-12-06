"""Llamada de ChatGPT por la API Realtime. Un solo modelo: gpt-realtime-2.1."""

from __future__ import annotations

import asyncio
import base64
import json

import numpy as np


def _pcm_24k(pcm: bytes) -> bytes:
    samples = np.frombuffer(pcm[: len(pcm) // 2 * 2], dtype=np.int16).astype(np.float32)
    if samples.size == 0:
        return b""
    count = max(1, int(round(samples.size * 24000 / 16000)))
    grid = np.linspace(0, samples.size - 1, count)
    out = np.interp(grid, np.arange(samples.size), samples)
    return np.clip(out, -32768, 32767).astype(np.int16).tobytes()


def camera_realtime_item(jpeg: bytes) -> dict:
    encoded = base64.b64encode(jpeg).decode("ascii")
    return {
        "type": "conversation.item.create",
        "item": {
            "type": "message",
            "role": "user",
            "content": [
                {
                    "type": "input_image",
                    "image_url": f"data:image/jpeg;base64,{encoded}",
                    "detail": "high",
                },
                {
                    "type": "input_text",
                    "text": "Esto es lo que ve la cámara ahora. Sigue encendida.",
                },
            ],
        },
    }


def _realtime_tools() -> list[dict]:
    from backend.server import CAMERA_TOOL, HANGUP_TOOL, OPENAI_TOOLS, SCREEN_TOOL

    tools: list[dict] = []
    for item in OPENAI_TOOLS:
        function = item.get("function") if isinstance(item, dict) else None
        if not isinstance(function, dict):
            continue
        name = str(function.get("name") or "")
        if name in {SCREEN_TOOL, CAMERA_TOOL}:
            pass
        tools.append(
            {
                "type": "function",
                "name": name,
                "description": str(function.get("description") or ""),
                "parameters": function.get("parameters") or {"type": "object", "properties": {}},
            }
        )
    tools.append(
        {
            "type": "function",
            "name": HANGUP_TOOL,
            "description": "Cuelga esta llamada después de despedirte en una frase corta.",
            "parameters": {
                "type": "object",
                "properties": {"explanation": {"type": "string"}},
                "required": ["explanation"],
            },
        }
    )
    return tools


async def openai_live_call(socket, chat_id: str, keys: dict) -> None:
    import websockets

    from backend.server import (
        CAMERA_TOOL,
        HANGUP_TOOL,
        as_dict,
        camera_action,
        cam_prepare,
        execute_tool,
        live_instructions,
        save_live_turn,
        stop_jobs,
        take_jpeg,
        tool_preview,
    )

    model = keys.get("modeloLlamadaOpenai") or "gpt-realtime-2.1"
    voice = keys.get("vozOpenai") or "marin"
    instructions = await asyncio.to_thread(live_instructions, chat_id, False)
    url = f"wss://api.openai.com/v1/realtime?model={model}"
    headers = {"Authorization": f"Bearer {keys['openai']}"}
    where = {"cwd": ""}
    heard: set[str] = set()
    said = {"text": ""}
    history_bits: list[str] = []

    async with websockets.connect(url, additional_headers=headers, max_size=8_000_000) as remote:
        await remote.send(json.dumps({
            "type": "session.update",
            "session": {
                "type": "realtime",
                "model": model,
                "instructions": instructions,
                "output_modalities": ["audio"],
                "audio": {
                    "input": {
                        "format": {"type": "audio/pcm", "rate": 24000},
                        "transcription": {"model": "gpt-4o-mini-transcribe"},
                        "turn_detection": {
                            "type": "server_vad",
                            "interrupt_response": True,
                            "create_response": True,
                        },
                    },
                    "output": {
                        "format": {"type": "audio/pcm", "rate": 24000},
                        "voice": voice,
                    },
                },
                "tools": _realtime_tools(),
                "tool_choice": "auto",
            },
        }))
        async def wait_ready() -> str:
            deadline = asyncio.get_running_loop().time() + 20
            while True:
                left = deadline - asyncio.get_running_loop().time()
                if left <= 0:
                    return "tiempo"
                raw = await asyncio.wait_for(remote.recv(), left)
                try:
                    event = json.loads(raw)
                except json.JSONDecodeError:
                    continue
                kind = str(event.get("type") or "")
                if kind == "error":
                    message = str((event.get("error") or {}).get("message") or "No pude conectar la llamada.")
                    print(f"llamada chatgpt: {message}", flush=True)
                    return message
                if kind == "session.updated":
                    return ""

        async def cancel_response() -> None:
            try:
                await remote.send(json.dumps({"type": "response.cancel"}))
            except Exception as exc:  # noqa: BLE001
                print(f"llamada cancelar: {exc}", flush=True)

        cut = {"on": False}

        async def pump_client() -> None:
            while True:
                incoming = await socket.receive()
                if incoming["type"] == "websocket.disconnect":
                    return
                raw = incoming.get("bytes")
                if raw:
                    audio = _pcm_24k(raw)
                    if audio:
                        await remote.send(json.dumps({
                            "type": "input_audio_buffer.append",
                            "audio": base64.b64encode(audio).decode("ascii"),
                        }))
                    continue
                text = incoming.get("text") or ""
                if not text:
                    continue
                try:
                    body = json.loads(text)
                except json.JSONDecodeError:
                    continue
                kind = str(body.get("tipo") or "")
                if kind == "colgar":
                    return
                if kind in {"interrumpir", "corte", "callar"}:
                    cut["on"] = True
                    await cancel_response()
                    if kind != "interrumpir":
                        try:
                            await socket.send_json({"tipo": "corte"})
                        except Exception:
                            pass

        async def run_tool(name: str, call_id: str, args: dict) -> None:
            from backend.server import HOME, session_cwd

            if name == HANGUP_TOOL:
                try:
                    await socket.send_json({"tipo": "despedir"})
                except Exception:
                    pass
                await remote.send(json.dumps({
                    "type": "conversation.item.create",
                    "item": {
                        "type": "function_call_output",
                        "call_id": call_id,
                        "output": json.dumps({"ok": True, "seguimiento": "La llamada se está cerrando. No digas nada más."}),
                    },
                }))
                return
            cwd = where["cwd"] or session_cwd.get(chat_id or "llamada", HOME)
            if name == CAMERA_TOOL:
                args["_token"] = cam_prepare()
                await socket.send_json({"tipo": "camara", "id": args["_token"], "accion": camera_action(args)})
            preview, explanation, preview_cwd = tool_preview(name, args, cwd)
            tool_id = call_id or name
            await socket.send_json({"tipo": "tool", "id": tool_id, "command": preview, "explanation": explanation, "cwd": preview_cwd})
            try:
                _payload, where["cwd"], ui = await asyncio.to_thread(
                    execute_tool, name, args, cwd, chat_id or "llamada", None
                )
            except Exception as exc:  # noqa: BLE001
                ui = {"ok": False, "exit_code": 1, "stdout": "", "stderr": str(exc), "cwd": cwd}
            await socket.send_json({
                "tipo": "tool_result",
                "id": tool_id,
                "stdout": str(ui.get("stdout") or ""),
                "stderr": str(ui.get("stderr") or ""),
                "exit_code": int(ui.get("exit_code") or 0),
            })
            jpeg = take_jpeg(ui) if name == CAMERA_TOOL else b""
            note = str(ui.get("stdout") or ui.get("stderr") or "")
            if jpeg:
                note = "La foto está en el mensaje siguiente. Describe solo eso, sin inventar. La cámara sigue encendida."
            await remote.send(json.dumps({
                "type": "conversation.item.create",
                "item": {"type": "function_call_output", "call_id": call_id, "output": note[:6000] or "Listo."},
            }))
            if jpeg:
                await remote.send(json.dumps(camera_realtime_item(jpeg)))
            await remote.send(json.dumps({"type": "response.create"}))

        client = asyncio.create_task(pump_client())
        ready = asyncio.create_task(wait_ready())
        finished, _pending = await asyncio.wait({client, ready}, return_when=asyncio.FIRST_COMPLETED)
        if client in finished:
            ready.cancel()
            return
        failure = ready.exception()
        if failure is not None:
            raise failure
        if ready.result():
            client.cancel()
            try:
                await socket.send_json({"tipo": "error", "texto": "No pude conectar la llamada."})
            except Exception:
                pass
            return
        await socket.send_json({"tipo": "listo", "espera": False})

        try:
            while True:
                incoming = asyncio.create_task(remote.recv())
                done, _pending = await asyncio.wait({client, incoming}, return_when=asyncio.FIRST_COMPLETED)
                if incoming not in done:
                    incoming.cancel()
                    return
                raw = incoming.result()
                try:
                    event = json.loads(raw)
                except json.JSONDecodeError:
                    continue
                kind = str(event.get("type") or "")
                if kind == "response.created":
                    cut["on"] = False
                if kind in {"response.output_audio.delta", "response.audio.delta"}:
                    if cut["on"]:
                        continue
                    chunk = event.get("delta") or ""
                    if isinstance(chunk, str) and chunk:
                        try:
                            await socket.send_bytes(base64.b64decode(chunk))
                        except Exception:
                            return
                elif kind in {"response.output_audio_transcript.delta", "response.audio_transcript.delta"}:
                    piece = str(event.get("delta") or "")
                    if not piece:
                        continue
                    if said["text"] and piece.startswith(said["text"]):
                        said["text"] = piece
                    elif said["text"] and said["text"].endswith(piece):
                        continue
                    else:
                        said["text"] += piece
                    await socket.send_json({"tipo": "modelo", "texto": said["text"], "final": False})
                elif kind in {"response.output_audio_transcript.done", "response.audio_transcript.done"}:
                    final = str(event.get("transcript") or said["text"] or "").strip()
                    if final and final != said["text"]:
                        said["text"] = final
                        await socket.send_json({"tipo": "modelo", "texto": final, "final": True})
                    elif final:
                        await socket.send_json({"tipo": "modelo", "texto": final, "final": True})
                    if final and (not history_bits or history_bits[-1] != final):
                        history_bits.append(final)
                    said["text"] = ""
                elif kind == "conversation.item.input_audio_transcription.completed":
                    item_id = str(event.get("item_id") or "")
                    text = str(event.get("transcript") or "").strip()
                    if not text or item_id in heard:
                        continue
                    if item_id:
                        heard.add(item_id)
                    await socket.send_json({"tipo": "usuario", "texto": text, "final": True})
                    try:
                        import backend.manos as manos

                        if manos.quiere_isla(text):
                            await asyncio.to_thread(manos.ir_a_la_isla)
                    except Exception:
                        pass
                elif kind == "response.function_call_arguments.done":
                    name = str(event.get("name") or "")
                    call_id = str(event.get("call_id") or "")
                    try:
                        args = json.loads(event.get("arguments") or "{}")
                    except json.JSONDecodeError:
                        args = {}
                    asyncio.create_task(run_tool(name, call_id, as_dict(args)))
                elif kind == "error":
                    message = str((event.get("error") or {}).get("message") or event.get("message") or "")
                    if "cancel" in message.lower():
                        continue
                    print(f"llamada chatgpt: {message}", flush=True)
                elif kind == "response.done":
                    await socket.send_json({"tipo": "reposo"})
        finally:
            client.cancel()
            reply = " ".join(history_bits).strip()
            if chat_id and reply:
                await asyncio.to_thread(save_live_turn, chat_id, [], reply)
            stop_jobs(chat_id or "llamada")
            try:
                await remote.close()
            except Exception:
                pass
