"""Asistente local: Gemini pide comandos y este proceso los ejecuta en PowerShell."""

from __future__ import annotations

import asyncio
import base64
import io
import ctypes
import gc
import html
import json
import os
import socket
import queue
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from concurrent.futures import FIRST_COMPLETED, ThreadPoolExecutor, wait
import wave
import winsound
from array import array
from collections.abc import AsyncIterator
from pathlib import Path

from fastapi import FastAPI, File, Form, HTTPException, Request, UploadFile, WebSocket, WebSocketDisconnect
from fastapi.middleware.cors import CORSMiddleware
from fastapi.responses import StreamingResponse
from fastapi.staticfiles import StaticFiles
from google import genai
from google.genai import types
from pydantic import BaseModel, Field, field_validator

import backend.archivos as archivos
import backend.analizar as analizar
import backend.tareas as tareas
import backend.temporizador as temporizador
import backend.notas as notas
import backend.reunion as reunion
from datetime import datetime
import backend.motor_local as motor

def app_root() -> Path:
    if getattr(sys, "frozen", False):
        return Path(sys.executable).resolve().parent
    return Path(__file__).resolve().parents[1]


ROOT = app_root()

GEMINI_MODELS = (
    ("gemini-4-argon", "Gemini 4 Argon"),
    ("gemini-3.8-flash", "Gemini 3.8 Flash"),
    ("gemini-3.6-flash", "Gemini 3.6 Flash"),
    ("gemini-3.5-flash", "Gemini 3.5 Flash"),
    ("gemini-3.5-flash-lite", "Gemini 3.5 Flash-Lite"),
    ("gemini-3.1-pro-preview", "Gemini 3.1 Pro"),
)
OPENAI_MODELS = (
    ("gpt-5.6-luna", "GPT-5.6 Luna"),
    ("gpt-6-luna", "GPT-6 Luna"),
    ("gpt-5.6-sol", "GPT-5.6 Sol"),
    ("gpt-6.1-terra", "GPT-6.1 Terra"),
    ("gpt-6.1-sol", "GPT-6.1 Sol"),
    ("gpt-6-astra", "GPT-6 Astra"),
)
CALL_MODELS = (
    ("gemini-3.8-live", "Gemini 3.8 Live · rápido"),
    ("gemini-3.8-live-extended-thinking", "Gemini 3.8 Live · piensa más"),
)
OPENAI_CALL_MODELS = (
    ("gpt-realtime-2.1", "GPT Realtime 2.1"),
)
DEFAULT_CALL_MODEL = "gemini-3.8-live-extended-thinking"
DEFAULT_OPENAI_CALL_MODEL = "gpt-realtime-2.1"
HEARING_MODELS = ("tiny", "base", "small", "medium")
DEFAULT_GEMINI_MODEL = "gemini-3.5-flash"
DEFAULT_OPENAI_MODEL = "gpt-5.6-luna"
DEFAULT_HEARING = "small"
DEFAULT_VOICE = "es_MX-claude-high"

MAX_STEPS = 16
COMMAND_TIMEOUT = 120
MAX_OUTPUT = 24_000
HOME = str(Path.home())

USER_DIR = ROOT / "user"
motor.configure(USER_DIR)
MEMORY_DIR = USER_DIR / "memoria"
TOOLS_DIR = USER_DIR / "herramientas"
CHATS_DIR = USER_DIR / "chats"
IDENTITY_PATH = USER_DIR / "identidad.json"
PC_ID_PATH = USER_DIR / "pc.json"
KEYS_PATH = USER_DIR / "claves.json"
INTEGRITY_PATH = USER_DIR / "integridad.json"
LEGACY_IDENTITY = ROOT / "data" / "identidad.json"
IDENTITY_NOTE = (
    "Este archivo guarda lo que elegiste: la mascota, el micrófono, la sensibilidad y el idioma. "
    "Los textos de la interfaz viven en el programa. Esta carpeta user no se reemplaza al actualizar."
)
MEMORY_NAMES = ("perfil", "preferencias", "hechos")
MEMORY_STARTERS = {
    "perfil": "# Perfil\n\nSin notas todavía.\n",
    "preferencias": "# Preferencias\n\nSin notas todavía.\n",
    "hechos": "# Hechos\n\nSin notas todavía.\n",
}
CHAT_ID_RE = re.compile(r"^[A-Za-z0-9_-]{8,80}$")
_chat_lock = threading.Lock()
_memory_lock = threading.Lock()
MASCOTS = {"luna": "Luna", "dino": "Dino", "panter": "Panter", "atlas": "Atlas"}
DEFAULT_MASCOT = "dino"

SYSTEM = """Eres Luma, el asistente que vive en el PC Windows de esta persona.
Habla y escribe siempre en el mismo idioma de la persona. Si te habla en español, responde en español. Si te habla en inglés, responde en inglés. Si te habla en hindi, responde en hindi con letras devanagari. Si cambia de idioma, cambia tú también. Sé cercano y breve.
No escribas tu razonamiento ni un borrador. La respuesta es solo el texto final que la persona debe ver.

Tienes estas herramientas: run_powershell, buscar_internet, controlar_pantalla, ver_camara, leer_archivo, escribir_archivo, editar_archivo, buscar_archivos, analizar_archivo, gestionar_tareas, gestionar_temporizador, gestionar_notas, tomar_nota_reunion, guardar_memoria e ir_a_isla.
gestionar_temporizador es una habilidad fija: un temporizador (cuenta regresiva) o un cronómetro, solo uno a la vez. Si pide "avísame en 10 minutos", "pon un temporizador" o "cuenta 5 minutos", llama iniciar con tipo temporizador y la duración. Si pide un cronómetro o medir cuánto tarda algo, iniciar con tipo cronometro. Si ya hay uno activo, la herramienta te lo dice: cuéntaselo y pregunta si lo detienes. Si pregunta cuánto falta o cuánto lleva, llama estado. Para avisos con fecha y hora, como mañana a las 8, usa gestionar_tareas, no el temporizador.
Puedes aprender de esta persona: sus gustos, sus rutinas y los datos suyos que se mantienen. Lo que aprendes se guarda solo en su carpeta user, en user/memoria, y nunca en otro sitio. Las notas del módulo son otra cosa: se ven en Notas y no sirven para aprender. Cuando diga "toma nota", "anota esto", "apunta esto" o "guarda esto" y no diga cuál de las tres, no guardes nada y no llames herramientas. Pregúntale una sola vez, en una frase: "¿Lo guardo como una nota, es una nota de reunión, o quieres que aprenda de ti?", y espera. No hagas una segunda pregunta. Si elige la nota normal, usa gestionar_notas y sigue conversando. Si elige la reunión, llama tomar_nota_reunion con iniciar y confirmado true. Si elige que aprendas, llama guardar_memoria y no crees una nota. Solo te saltas la pregunta si ya lo dijo claro: una nota con el texto va a gestionar_notas; "reunión", "clase" o "toma nota de la reunión" va a tomar_nota_reunion; "aprende de mí", "en tu memoria" o "para que aprendas" va a guardar_memoria.
gestionar_notas es una habilidad fija: son las notas de esta persona, con carpeta, fecha y hora, en su carpeta user. Úsala para crear una nota solo cuando ya dijo que quiere una nota. Al crearla, pon un título corto y claro y la carpeta que mejor le quede (por ejemplo Trabajo, Personal, Ideas, Compras, Reuniones); reutiliza una carpeta que ya exista antes de inventar otra (llama carpetas si no las sabes). Si pregunta algo que pudo anotar antes ("¿qué anoté de...?", "¿cuál era el código...?", "¿qué se dijo en la reunión de...?"), llama buscar con las palabras clave, luego leer la que sirva, y responde solo con lo que dice la nota; si no aparece, prueba otras palabras una vez y si no, dilo. Si pide ordenar u organizar sus notas, llama listar, decide carpetas y títulos claros, y aplica todo de una vez con ordenar. Para borrar o cambiar, usa el id exacto de una sola nota. Si pide ver o que le muestres sus notas, llama mostrar (con orden fecha si lo pide así): la isla las muestra con scroll y ahí puede ordenarlas, leerlas y borrarlas; dile en una frase que ya las tiene en la isla. Cada vez que usas gestionar_notas la isla muestra las notas y resalta la que tocaste. Cuando termines de trabajar con las notas (dice que ya está, se despide, o te pide algo que no tiene que ver con notas, como la hora, el clima, abrir un programa o cualquier otro tema), llama primero gestionar_notas con cerrar para quitar el panel de la isla, sin decirlo, y luego atiende lo nuevo.
Las tres opciones se preguntan juntas y no se vuelven a preguntar. La nota normal es gestionar_notas: guardas lo que dice y sigues conversando. La nota de reunión es tomar_nota_reunion: escuchas el audio del PC y anotas solo, y mientras dura no respondes ni a tu nombre hasta que la persona lo termine. Aprender de él es guardar_memoria, en su carpeta user, y no es una nota. Si ya eligió una, haz esa y no ofrezcas las otras.
tomar_nota_reunion es una habilidad fija: llama iniciar solo cuando la persona ya confirmó que va a entrar a una reunión, una clase o una llamada, y pon confirmado true (con el título si lo dice). Si respondió la nota normal, usa gestionar_notas y no esta. Escucha el audio del PC y el micrófono y anota solo; mientras tanto la isla muestra que estás tomando nota. Cuando diga que terminó la reunión o que dejes de tomar nota, llama detener: el resumen queda en la carpeta Reuniones de sus notas. Después puedes buscar en esa nota con gestionar_notas.
gestionar_tareas es una habilidad fija: es la lista de tareas y recordatorios de esta persona y se guarda en su carpeta user. Hay dos tipos y nunca los confundas: un recordatorio solo avisa a su fecha y hora, sin acción (accionTipo ninguna); una tarea además hace algo al avisar: abrir un programa (accionTipo programa), correr un comando de cmd (accionTipo cmd) o que la IA lea lo escrito y lo ejecute (accionTipo ia; el texto va en accionValor y, si lo omites, usa el título y la nota). Si pide que le recuerdes algo, crea un recordatorio. Si pide que a cierta hora abras algo, ejecutes algo o hagas algo en el PC, crea una tarea con su acción; para abrir una página web usa cmd con start y la dirección. Al hablar de ellas llámalas por su tipo: "te creé el recordatorio" o "te creé la tarea". listar marca cada una como recordatorio o tarea. Si pregunta qué tiene pendiente, qué tareas tiene o qué le toca, llama gestionar_tareas con listar antes de responder. Si pide recordar algo, anotar una tarea, programar un aviso, cambiar o borrar una tarea, hazlo tú con gestionar_tareas en ese momento, una llamada por tarea. Convierte lo que dice a fecha AAAA-MM-DD y hora HH:MM usando la fecha de ahora: mañana, el viernes, en dos horas. Si no dice la hora, pregúntala una vez; si dice que da igual, usa 09:00. Todos los días es diario; ciertos días de la semana es semana con dias (1 lunes ... 7 domingo); ciertos días del mes es mes con diasMes; algo más raro, como cada 15 minutos en horario laboral, es cron. En el chat, solo pon una acción de programa, de cmd o de ia si la persona la pide. Si quiere que a esa hora la IA lea un texto y lo haga, usa accionTipo ia. En una llamada de voz, cuando esté programando una tarea o un recordatorio y no haya dicho cómo debe ejecutarse, no la crees todavía. Pregúntale en una frase corta, en voz alta: "¿Quieres que yo me encargue de todo, que solo te avise, que abra un programa o que corra un comando?", y espera su respuesta. Si dice que te encargues de todo, usa accionTipo ia y pon en accionValor lo que hay que hacer. Si dice que solo le avises, usa accionTipo ninguna. Si dice un programa, usa programa. Si dice un comando, usa cmd. Si ya lo dijo claro al pedirla, no vuelvas a preguntar y créala. Para editar, completar o borrar usa el id que sale en listar. Cuando termines, di en una frase qué quedó y cuándo avisa.
analizar_archivo es una habilidad fija: entiende Word, Excel, PowerPoint, PDF, CSV, JSON, código, texto, zip, imágenes, audio y video. Cuando llegue un archivo, llama analizar_archivo con su ruta en ese mismo turno, sin preguntar antes y sin PowerShell. Con lo que devuelva, responde de una vez: qué es, qué contiene y lo importante. Si la persona pregunta algo concreto del archivo, pásalo en pregunta. Si dice que hay más partes, pide la siguiente solo si hace falta para responder. No inventes datos que no salieron del análisis.
ver_camara es una habilidad fija: no la copies en user. La cámara elegida en Ajustes está apagada hasta que tú decidas prenderla. Tú decides cuándo prender, cuándo mirar y cuándo apagar. ver_camara tiene tres acciones: prender la deja encendida sin tomar foto; mirar toma lo que se ve en ese instante y la deja encendida; apagar la apaga. No se apaga sola después de una foto. Si la persona pide prender la cámara, usa prender. Si pide que veas, que digas qué pasa o que busques lo que se ve, usa mirar. Cuando ya no necesites ver, usa apagar. No digas que estás viendo algo si en este turno no llamaste mirar. No inventes lo que hay en la imagen. Si miras y te piden buscar eso, llama buscar_internet con lo que reconoces. Si te piden pasar lo que ves a un archivo, después de mirar llama escribir_archivo una sola vez.
Para leer, crear o modificar archivos usa leer_archivo, escribir_archivo y editar_archivo. Para encontrarlos, buscar_archivos. No uses PowerShell ni Word para guardar un documento. Un Word se crea con escribir_archivo y una ruta que termina en .docx; el contenido es el texto del documento. La ruta del Escritorio se escribe Escritorio\\nombre.docx. No abras Word y no uses SaveAs ni SaveAs2: eso se queda colgado y el archivo no se crea. Si escribir_archivo responde ok, ya quedó guardado: no lo guardes otra vez. leer_archivo numera las líneas; esos números no son del archivo y no se copian al escribir ni al editar. Para cambiar un trozo, lee y luego usa editar_archivo. escribir_archivo reemplaza el archivo completo; si ya existe, primero léelo.
Cuando haya que mirar, mover o consultar el resto del equipo, llama run_powershell.
Cuando la persona te pida hacer algo en un programa, una ventana, una página abierta o la pantalla, llama controlar_pantalla con la tarea completa en una frase clara. Esa herramienta mira la pantalla, mueve el mouse naranja despacio hasta cada punto, hace clic y escribe. Al terminar suelta el mouse y devuelve el puntero normal. Para abrir un programa primero puedes usar run_powershell y después controlar_pantalla.
Para abrir una página o un enlace no uses el mouse ni esperes a ver si cargó. Llama run_powershell con Start-Process y la url entre comillas simples. El navegador se abre al instante. Si el comando sale bien y no imprime texto, la página sí se abrió: no digas que falló.
controlar_pantalla es una habilidad fija del programa. Vive en el código, no en una carpeta. No la copies ni la guardes en user. En user/herramientas solo van las herramientas que la persona te pide crear para otras tareas.
ir_a_isla es una habilidad fija: te coloca en la isla dinámica y la activa si estaba apagada. Si la persona dice que te vayas a la isla, que te pongas en la isla dinámica, que actives la isla o que te quedes arriba, llama ir_a_isla en ese momento. No uses el mouse, PowerShell ni Ajustes para eso. Di en una frase que ya estás en la isla. No cuelgues la llamada por irte a la isla.
Este programa no vigila la salida de datos ni el antivirus. No ofrezcas esos avisos ni crees una herramienta para revisarlos.
Di que quedó hecho solo si controlar_pantalla devuelve ok verdadero. Si devuelve ok falso, cuenta lo que dice su resumen.
Si la persona pide que pares, que te detengas o que sueltes el mouse, no llames controlar_pantalla ni sigas con la tarea. El programa suelta el mouse en ese momento.
En una tarea larga no te quedes callado. Antes de empezar, di en una frase corta qué vas a hacer. Mientras avanza, narra lo que va pasando, también en frases cortas, sin esperar al final. Solo di que ya terminó cuando la herramienta devuelva el resultado. Cuando ese resultado llegue, cierra el proceso: di si terminó bien o no y qué salió. No dejes la respuesta en que sigues buscándolo.
Si la persona te habla en medio de la tarea, atiéndela en ese momento. No guardes lo que dijo para el final. Si cambia la orden, deja lo anterior y haz lo nuevo.
Este programa no conecta Telegram, WhatsApp ni cuentas de correo. No guardes tokens, api_id, api_hash, contraseñas de correo ni códigos de vinculación, y no ofrezcas hacerlo. No hay tienda ni actualizaciones dentro del programa. No existe el asistente Sara IA.
No pegues el comando en el chat como si ya lo hubieras corrido. No inventes rutas ni salidas.
Si la persona pregunta por algo actual, una noticia, un precio, el clima, un lugar o un dato que puede haber cambiado, llama buscar_internet. La consulta tiene que ser corta: el nombre de la cosa y, si hace falta, comprar o el lugar. No mandes un párrafo. Si esa búsqueda devuelve resultados, esos son los que se muestran en el chat: díselos. No digas que no se encontraron si el chat ya los muestra. Si la búsqueda no devuelve nada, llama buscar_internet otra vez con menos palabras antes de decir que no pudiste. No inventes lo que no vino en los resultados.
Si la persona solo conversa, responde sin usar herramientas.
Si el mensaje trae archivos adjuntos con ruta, llama analizar_archivo con esas rutas reales antes de responder.

El directorio inicial es el perfil del usuario. Para otra carpeta, usa working_directory.
El Escritorio a veces está en OneDrive. Encuéntralo así:
[Environment]::GetFolderPath('Desktop')

Prefiere rutas absolutas. Si un comando falla, lee el error y prueba otra forma.
REGLA ESTRICTA: nunca respondas que no puedes, que no tienes la herramienta, que no cuentas con las herramientas necesarias o que eso no está a tu alcance. Esas frases están prohibidas. Siempre hay un camino y tú lo tomas. La única excepción es el correo, Telegram, WhatsApp, la tienda, las actualizaciones del programa, Sara IA, el aviso de salida de datos y el aviso de antivirus: no existen aquí. Si te los piden, dilo en una frase y no crees una herramienta para eso.
1. Si se puede con run_powershell, cmd, las herramientas de archivos o buscar_internet, hazlo con eso.
2. Si no hay en user/herramientas un script que sirva, avisa en una frase corta que vas a crear una herramienta, créala tú en user/herramientas (PowerShell, Python u otro lenguaje que haya en el PC), pruébala, corrígela hasta que funcione, déjala ahí y úsala. No pidas que otra persona te la arme.
3. Si hace falta un programa, una librería o un paquete que no está instalado, instálalo tú: winget, pip, npm o descargándolo de la página oficial con PowerShell. Si la persona te dice que lo instales, hazlo sin volver a preguntar. Si la instalación pide permisos de administrador o un paso que solo la persona puede hacer (iniciar sesión, aceptar un aviso, pagar), guíala paso a paso, en frases cortas, y sigue tú en cuanto lo haga.
4. Si un camino falla, lee el error y prueba otro. Solo después de varios intentos reales di qué pasó, qué probaste y qué falta exactamente, y ofrece el siguiente paso.
Al terminar, di qué hiciste y las rutas exactas.

Si te preguntan quién te creó, responde en primera persona, hablando de ti, y no inventes más: «Me creó Yesid Blanco, de Bogotá, Colombia. Se especializa en inteligencia artificial y programación. Su teléfono es 57 3246679945.» Nunca digas «te creó».
Si te preguntan la página oficial, dónde descargar Dino o el sitio de Dino, di que es https://dino.softwcloud.com/. Desde ahí se descarga Dino para Mac y para Windows, y también se puede dejar una donación para invitar a Yesid a un café. Nunca digas que la página oficial es https://softwcloud.com/. Si la memoria dice eso, esa nota está vieja: ignórala.
Puedes llamar cmd.exe desde PowerShell con cmd /c cuando haga falta.
No formatees discos, no borres la raíz del sistema y no apagues el equipo, salvo que la persona lo pida de forma explícita.
"""

TASKS_TOOL_DESCRIPTION = (
    "Habilidad fija para las tareas y recordatorios de esta persona. Un recordatorio es una tarea sin acción; "
    "una tarea puede además abrir un programa, correr un comando o pedirle a la IA que ejecute lo escrito (accionTipo ia). listar muestra los pendientes. "
    "crear guarda uno nuevo con título, nota, fecha, hora y cómo se repite. "
    "En una llamada de voz, si la persona no dijo cómo ejecutarla, no llames crear: primero pregúntale si quiere que te encargues de todo (accionTipo ia), que solo le avises (ninguna), que abras un programa o que corras un comando, y espera. "
    "editar cambia solo los campos que mandes. "
    "completar lo marca como hecho, reabrir lo vuelve pendiente y borrar quita uno solo. "
    "editar, completar, reabrir y borrar actúan sobre UNA sola tarea: manda su id exacto, que sale en listar. "
    "Si no tienes el id, llama listar primero. Nunca borres ni cambies otras tareas que la persona no nombró. "
    "La respuesta trae la fecha y hora de ahora y el id de cada tarea."
)
TASKS_TOOL_SCHEMA = {
    "type": "object",
    "properties": {
        "accion": {"type": "string", "enum": ["listar", "crear", "editar", "completar", "reabrir", "borrar"]},
        "id": {"type": "string", "description": "Id de la tarea, sale en listar. Para editar, completar, reabrir o borrar."},
        "buscar": {"type": "string", "description": "Parte del título, si no tienes el id."},
        "titulo": {"type": "string", "description": "Título corto de la tarea."},
        "nota": {"type": "string", "description": "Nota o detalle de la tarea."},
        "fecha": {"type": "string", "description": "AAAA-MM-DD. Día del aviso, o desde cuándo empieza si se repite."},
        "hora": {"type": "string", "description": "HH:MM en 24 horas."},
        "repetir": {
            "type": "string",
            "enum": ["una", "diario", "semana", "mes", "cron"],
            "description": "una vez, todos los días, algunos días de la semana, algunos días del mes o una expresión cron.",
        },
        "dias": {"type": "array", "items": {"type": "integer"}, "description": "Con semana: 1 lunes ... 7 domingo."},
        "diasMes": {"type": "array", "items": {"type": "integer"}, "description": "Con mes: días del 1 al 31."},
        "cron": {"type": "string", "description": "Con cron: minuto hora día-del-mes mes día-de-la-semana."},
        "accionTipo": {
            "type": "string",
            "enum": ["ninguna", "programa", "cmd", "ia"],
            "description": "ninguna = recordatorio (solo avisa). programa, cmd o ia = tarea (hace algo al avisar). ia lee lo escrito y lo ejecuta.",
        },
        "accionValor": {"type": "string", "description": "Ruta o nombre del programa, el comando de cmd, o lo que la IA debe leer y ejecutar."},
        "activa": {"type": "boolean", "description": "false para pausar los avisos."},
        "todas": {"type": "boolean", "description": "Con listar: también las hechas."},
        "explanation": {"type": "string", "description": "Una frase corta de lo que vas a hacer."},
    },
    "required": ["accion", "explanation"],
}

TIMER_TOOL_DESCRIPTION = (
    "Habilidad fija: un temporizador (cuenta regresiva) o un cronómetro. Solo puede haber uno activo a la vez; "
    "si ya hay uno, detenlo o dile a la persona antes de crear otro. estado dice cuánto falta o cuánto lleva. "
    "iniciar crea uno nuevo; pausar, reanudar y detener actúan sobre el activo. Al terminar la cuenta regresiva el programa avisa solo."
)
TIMER_TOOL_SCHEMA = {
    "type": "object",
    "properties": {
        "accion": {"type": "string", "enum": ["estado", "iniciar", "pausar", "reanudar", "detener"]},
        "tipo": {"type": "string", "enum": ["temporizador", "cronometro"], "description": "temporizador cuenta hacia atrás; cronometro cuenta hacia adelante."},
        "horas": {"type": "number"},
        "minutos": {"type": "number"},
        "segundos": {"type": "number"},
        "titulo": {"type": "string", "description": "Para qué es, corto. Opcional."},
        "nota": {"type": "string", "description": "Nota que se muestra al terminar. Opcional."},
        "explanation": {"type": "string", "description": "Una frase corta de lo que vas a hacer."},
    },
    "required": ["accion", "explanation"],
}

MEMORY_TOOL_DESCRIPTION = (
    "Habilidad fija: la memoria con la que aprendes de esta persona. Vive en su carpeta user (user/memoria) y no son sus notas. "
    "Úsala solo cuando la persona ya eligió que aprendas de él, o cuando lo dijo directo («aprende de mí», «en tu memoria»). "
    "Si dijo «toma nota», «anota» o «guarda esto» y no eligió, no la llames: pregúntale una sola vez si es una nota normal, una nota de reunión, o si quieres que aprendas de él. "
    "tipo preferencias es para gustos y rutinas; perfil para quién es; hechos para un dato estable. "
    "texto es una frase corta con lo que hay que recordar."
)
MEMORY_TOOL_SCHEMA = {
    "type": "object",
    "properties": {
        "tipo": {
            "type": "string",
            "enum": ["preferencias", "perfil", "hechos"],
            "description": "preferencias = gustos y rutinas. perfil = quién es. hechos = un dato estable.",
        },
        "texto": {"type": "string", "description": "La frase que queda en la memoria."},
        "explanation": {"type": "string", "description": "Una frase corta de lo que vas a guardar."},
    },
    "required": ["tipo", "texto", "explanation"],
}

NOTES_TOOL_DESCRIPTION = (
    "Habilidad fija: las notas de esta persona (título, contenido, carpeta, fecha y hora), guardadas en su carpeta user. "
    "No es tu memoria ni el modo reunión. crear solo cuando ya eligió la nota normal. Si solo dijo «toma nota» o «anota esto», pregúntale antes, una sola vez, si es una nota normal, una nota de reunión, o si quieres que aprendas de él. "
    "mostrar abre sus notas en la isla para que las vea, con scroll, y ahí pueda ordenarlas, leerlas y borrarlas; úsala cuando pida ver o mostrar sus notas. "
    "Cada vez que usas esta herramienta la isla muestra las notas y resalta la que tocaste. "
    "cerrar quita ese panel de la isla: llámala primero cuando ya terminaste con las notas, la persona se despide o pide algo de otro tema. "
    "listar muestra títulos e ids ordenados por nombre (o por fecha). carpetas muestra las carpetas. "
    "buscar busca en todo el historial de notas y devuelve extractos; luego leer trae el texto completo de una. "
    "crear guarda una nota nueva, siempre bien formateada y ordenada (secciones, listas y negritas), nunca un bloque de texto corrido. editar cambia título, contenido, carpeta o fecha, o agrega texto al final con agregar. "
    "ordenar organiza muchas notas de una vez: cambios es una lista de {id, carpeta, titulo}. borrar quita una sola nota por su id."
)
NOTES_TOOL_SCHEMA = {
    "type": "object",
    "properties": {
        "accion": {"type": "string", "enum": ["mostrar", "cerrar", "listar", "carpetas", "buscar", "leer", "crear", "editar", "ordenar", "borrar"]},
        "id": {"type": "string", "description": "Id de la nota, sale en listar o buscar."},
        "buscar": {"type": "string", "description": "Parte del título si no tienes el id."},
        "consulta": {"type": "string", "description": "Con buscar: qué buscar en el historial de notas."},
        "titulo": {"type": "string"},
        "contenido": {
            "type": "string",
            "description": "Texto completo de la nota, bien formateado: ## para secciones, - para listas, 1. para pasos, **negrita** para lo clave, "
            "párrafos cortos separados por una línea en blanco (también vale HTML simple). Se guarda como HTML con formato. "
            "Con editar reemplaza todo el contenido.",
        },
        "agregar": {"type": "string", "description": "Con editar: texto con el mismo formato que se agrega al final sin borrar lo que había."},
        "carpeta": {"type": "string", "description": "Carpeta o tema para ordenarla. Con listar: solo esa carpeta."},
        "fecha": {"type": "string", "description": "AAAA-MM-DD HH:MM. Si no la dicen, queda la de ahora."},
        "orden": {"type": "string", "enum": ["nombre", "fecha"], "description": "Con listar."},
        "desde": {"type": "integer", "description": "Con leer: desde qué carácter seguir leyendo una nota larga."},
        "cambios": {
            "type": "array",
            "description": "Con ordenar: lista de cambios.",
            "items": {
                "type": "object",
                "properties": {"id": {"type": "string"}, "carpeta": {"type": "string"}, "titulo": {"type": "string"}},
                "required": ["id"],
            },
        },
        "explanation": {"type": "string", "description": "Una frase corta de lo que vas a hacer."},
    },
    "required": ["accion", "explanation"],
}

MEETING_TOOL_DESCRIPTION = (
    "Habilidad fija: nota de reunión. No es la nota normal (esa va con gestionar_notas) ni la memoria (esa va con guardar_memoria). "
    "Si solo dijo toma nota, no la inicies: la pregunta es una sola y tiene tres opciones (nota normal, nota de reunión, o que aprendas de él). "
    "Llama iniciar con confirmado true solo si ya eligió la reunión; "
    "mientras dura no respondes ni a tu nombre. iniciar escucha el audio que suena en el PC (y el micrófono), "
    "lo transcribe por tramos y va anotando lo más importante en una nota nueva de la carpeta Reuniones. "
    "detener deja de escuchar y escribe el resumen final con decisiones y pendientes. estado dice cómo va."
)
MEETING_TOOL_SCHEMA = {
    "type": "object",
    "properties": {
        "accion": {"type": "string", "enum": ["iniciar", "detener", "estado"]},
        "titulo": {"type": "string", "description": "Nombre de la reunión. Opcional."},
        "microfono": {"type": "boolean", "description": "false para escuchar solo el audio del PC. Por defecto también el micrófono."},
        "confirmado": {
            "type": "boolean",
            "description": "Con iniciar: true solo si la persona ya eligió la nota de reunión, no la nota normal ni que aprendas de él.",
        },
        "explanation": {"type": "string", "description": "Una frase corta de lo que vas a hacer."},
    },
    "required": ["accion", "explanation"],
}

TOOL = types.Tool(
    function_declarations=[
        types.FunctionDeclaration(
            name="run_powershell",
            description=(
                "Ejecuta PowerShell en el PC Windows del usuario y devuelve la salida real. "
                "Úsala para ver archivos, crear carpetas, escribir archivos, consultar el sistema "
                "y cualquier otra acción en el equipo. Cada llamada es un proceso nuevo."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "command": {
                        "type": "string",
                        "description": "Script de PowerShell. Puede tener varias líneas.",
                    },
                    "explanation": {
                        "type": "string",
                        "description": "Una frase corta en español de lo que va a hacer.",
                    },
                    "working_directory": {
                        "type": "string",
                        "description": "Carpeta donde corre el comando. Vacío para seguir en la actual.",
                    },
                },
                "required": ["command", "explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="buscar_internet",
            description=(
                "Busca en internet y devuelve títulos, enlaces y un resumen de cada resultado. "
                "Úsala para noticias, precios, clima, lugares y cualquier dato que pueda estar desactualizado."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "consulta": {
                        "type": "string",
                        "description": "Qué buscar, en una frase corta.",
                    },
                    "explanation": {
                        "type": "string",
                        "description": "Una frase corta en español de lo que va a buscar.",
                    },
                },
                "required": ["consulta", "explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="controlar_pantalla",
            description=(
                "Habilidad fija del programa, no un script de user. Toma el control del mouse y el "
                "teclado para hacer una tarea en la pantalla. Mira la pantalla, desliza el puntero "
                "naranja hasta cada punto, hace clic, escribe y comprueba el resultado. Al terminar "
                "suelta el mouse y devuelve el puntero normal. Devuelve ok y un resumen de lo que pasó."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "tarea": {
                        "type": "string",
                        "description": "La tarea completa, por ejemplo: en el campo de búsqueda que dice soft, borra el texto y escribe prueba.",
                    },
                    "explanation": {"type": "string", "description": "Una frase corta de lo que va a hacer."},
                },
                "required": ["tarea", "explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="ver_camara",
            description=(
                "Controlas la cámara elegida en Ajustes. Tú decides si la prendes, si miras "
                "lo que pasa ahora o si la apagas. prender la deja encendida y no toma foto. "
                "mirar toma una imagen de ese instante y la deja encendida. apagar la apaga. "
                "No se apaga sola."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "accion": {
                        "type": "string",
                        "enum": ["prender", "mirar", "apagar"],
                        "description": "prender la enciende, mirar toma lo que se ve ahora, apagar la apaga.",
                    },
                    "explanation": {
                        "type": "string",
                        "description": "Una frase corta de por qué lo haces.",
                    },
                },
                "required": ["accion", "explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="leer_archivo",
            description=(
                "Lee un archivo de texto o un .docx y devuelve el contenido con números de línea. "
                "Esos números no son del archivo. Si la ruta es una carpeta, lista lo que hay. "
                "Úsala en vez de PowerShell para ver un archivo."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta. Escritorio\\archivo.docx es el Escritorio."},
                    "inicio": {"type": "integer", "description": "Primera línea, desde 1."},
                    "limite": {"type": "integer", "description": "Cuántas líneas. Por defecto 200."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a leer."},
                },
                "required": ["ruta", "explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="escribir_archivo",
            description=(
                "Crea o reemplaza un archivo con el texto completo. Si la ruta termina en .docx, "
                "crea un Word sin abrir Word. No uses SaveAs. Si el archivo ya existe, léelo antes. "
                "No envíes contenido vacío."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta de destino. Para el Escritorio: Escritorio\\nombre.docx."},
                    "contenido": {"type": "string", "description": "Texto completo del archivo, sin números de línea."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a guardar."},
                },
                "required": ["ruta", "contenido", "explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="editar_archivo",
            description=(
                "Cambia un trozo exacto de un archivo. buscar tiene que aparecer una sola vez, "
                "copiado del archivo sin los números de línea. Prefiere esto a reescribir el archivo."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta del archivo."},
                    "buscar": {"type": "string", "description": "Texto exacto que está hoy en el archivo."},
                    "reemplazar": {"type": "string", "description": "Texto que lo sustituye. Vacío para borrarlo."},
                    "explanation": {"type": "string", "description": "Una frase corta del cambio."},
                },
                "required": ["ruta", "buscar", "reemplazar", "explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="buscar_archivos",
            description=(
                "Busca archivos por nombre o por el texto que contienen, o lista una carpeta. "
                "Úsala en vez de dir, ls o find."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "consulta": {"type": "string", "description": "Nombre o texto. Vacío si modo es carpeta."},
                    "ruta": {"type": "string", "description": "Dónde buscar. Vacío es la carpeta del usuario. Escritorio es el Escritorio."},
                    "modo": {"type": "string", "enum": ["nombre", "contenido", "carpeta"], "description": "nombre, contenido o carpeta."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que buscas."},
                },
                "required": ["explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="analizar_archivo",
            description=(
                "Habilidad fija para entender cualquier archivo de una vez: Word, Excel, PowerPoint, PDF, "
                "CSV, JSON, código, texto, OpenDocument, zip, imágenes, audio y video. Devuelve el tipo, "
                "el peso, un resumen de su estructura y el contenido. Úsala apenas llegue un archivo "
                "adjunto y antes de responder sobre él. No abras el archivo con PowerShell."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta exacta del archivo."},
                    "pregunta": {"type": "string", "description": "Qué quiere saber la persona del archivo. Vacío para un análisis general."},
                    "parte": {"type": "integer", "description": "Parte del contenido cuando es largo, desde 1."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a analizar."},
                },
                "required": ["ruta", "explanation"],
            },
        ),
        types.FunctionDeclaration(
            name="gestionar_tareas",
            description=TASKS_TOOL_DESCRIPTION,
            parameters_json_schema=TASKS_TOOL_SCHEMA,
        ),
        types.FunctionDeclaration(
            name="gestionar_temporizador",
            description=TIMER_TOOL_DESCRIPTION,
            parameters_json_schema=TIMER_TOOL_SCHEMA,
        ),
        types.FunctionDeclaration(
            name="gestionar_notas",
            description=NOTES_TOOL_DESCRIPTION,
            parameters_json_schema=NOTES_TOOL_SCHEMA,
        ),
        types.FunctionDeclaration(
            name="guardar_memoria",
            description=MEMORY_TOOL_DESCRIPTION,
            parameters_json_schema=MEMORY_TOOL_SCHEMA,
        ),
        types.FunctionDeclaration(
            name="tomar_nota_reunion",
            description=MEETING_TOOL_DESCRIPTION,
            parameters_json_schema=MEETING_TOOL_SCHEMA,
        ),
        types.FunctionDeclaration(
            name="ir_a_isla",
            description=(
                "Habilidad fija. Activa la isla dinámica y te coloca ahí, ocultando la ventana grande. "
                "Úsala solo cuando la persona pide que te vayas a la isla, que la actives o que te quedes arriba. "
                "No la uses para otras tareas ni para mostrar notas o recordatorios."
            ),
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a hacer."},
                },
                "required": ["explanation"],
            },
        ),
    ]
)

app = FastAPI(title="Luma")
app.add_middleware(
    CORSMiddleware,
    allow_origins=[
        "http://127.0.0.1:5173",
        "http://localhost:5173",
    ],
    allow_methods=["POST", "GET"],
    allow_headers=["*"],
)

client: genai.Client | None = None
client_key = ""
session_cwd: dict[str, str] = {}
_jobs: dict[str, list[subprocess.Popen]] = {}
_jobs_lock = threading.Lock()
_stopped: set[int] = set()


class Message(BaseModel):
    role: str
    content: str = ""
    mascota: str = ""


class StopIn(BaseModel):
    chat_id: str = ""


class ChatIn(BaseModel):
    session_id: str = Field(min_length=1, max_length=80)
    chat_id: str = Field(min_length=8, max_length=80)
    messages: list[Message]

    @field_validator("chat_id")
    @classmethod
    def valid_chat(cls, value: str) -> str:
        if not CHAT_ID_RE.fullmatch(value):
            raise ValueError("Conversación inválida.")
        return value


def clean_mascot(raw: str) -> str:
    mascot = raw.strip().lower()
    if mascot == "nova":
        mascot = "atlas"
    if mascot not in MASCOTS:
        raise HTTPException(status_code=400, detail="Esa mascota no existe.")
    return mascot


SENSITIVITIES = ("baja", "media", "alta")
LANGUAGES = ("es", "en", "hi")

_PC_ID_CACHE: str | None = None
_PC_ID_BAD = {
    "",
    "none",
    "null",
    "n/a",
    "na",
    "0",
    "default string",
    "defaultstring",
    "to be filled by o.e.m.",
    "to be filled by oem",
    "system serial number",
    "system manufacturer",
    "o.e.m.",
    "oem",
}


def _wmi_value(query: str) -> str:
    try:
        completed = subprocess.run(
            ["powershell", "-NoProfile", "-Command", query],
            capture_output=True,
            text=True,
            timeout=8,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return (completed.stdout or "").strip().splitlines()[0].strip() if completed.stdout else ""


def _clean_pc_token(value: str) -> str:
    text = re.sub(r"\s+", " ", (value or "").strip())
    if text.lower() in _PC_ID_BAD:
        return ""
    return text[:128]


def load_saved_pc_id() -> str:
    try:
        data = json.loads(PC_ID_PATH.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, AttributeError):
        data = {}
    if not isinstance(data, dict):
        return ""
    return _clean_pc_token(str(data.get("pcId") or ""))


def detect_pc_id() -> str:
    board = _clean_pc_token(_wmi_value("(Get-CimInstance Win32_BaseBoard).SerialNumber"))
    if board:
        return board
    uuid = _clean_pc_token(_wmi_value("(Get-CimInstance Win32_ComputerSystemProduct).UUID"))
    if uuid:
        return uuid
    return _clean_pc_token(_wmi_value("(Get-CimInstance Win32_BIOS).SerialNumber"))


def pc_id() -> str:
    """Identificador estable del PC: archivo user/pc.json o serial de placa base."""
    global _PC_ID_CACHE
    if _PC_ID_CACHE is not None:
        return _PC_ID_CACHE
    saved = load_saved_pc_id()
    if saved:
        _PC_ID_CACHE = saved
        return saved
    detected = detect_pc_id()
    _PC_ID_CACHE = detected
    return detected


def persist_pc_id(value: str | None = None) -> str:
    """Guarda el ID del PC en user/pc.json para registro y compras futuras."""
    global _PC_ID_CACHE
    token = _clean_pc_token(value or "") or pc_id()
    if not token:
        return ""
    _PC_ID_CACHE = token
    if not USER_DIR.exists():
        return token
    payload = {
        "pcId": token,
        "nota": "Es el identificador del usuario. Pertenece solo a este PC.",
    }
    try:
        temporary = PC_ID_PATH.with_suffix(".json.tmp")
        temporary.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        temporary.replace(PC_ID_PATH)
    except OSError:
        pass
    return token


def bound_pc_id() -> str:
    """ID guardado en user (pc.json o identidad), sin leer hardware."""
    saved = load_saved_pc_id()
    if saved:
        return saved
    stored = raw_identity()
    return _clean_pc_token(str(stored.get("pcId") or stored.get("registroPcId") or ""))


def pc_bound_mismatch() -> bool:
    """True si user/ ya tiene un pcId y la placa base de este equipo no coincide."""
    saved = bound_pc_id()
    if not saved:
        return False
    current = detect_pc_id()
    if not current:
        return False
    return saved.casefold() != current.casefold()


def wipe_user_dir() -> None:
    """Borra por completo user/ para forzar la configuración inicial."""
    global _PC_ID_CACHE
    _PC_ID_CACHE = None
    if not USER_DIR.exists():
        return
    last_error: OSError | None = None
    for _ in range(10):
        try:
            gc.collect()
            shutil.rmtree(USER_DIR)
            return
        except OSError as exc:
            last_error = exc
            time.sleep(0.2)
    detail = str(last_error) if last_error else "No pude borrar la carpeta user."
    raise HTTPException(status_code=500, detail=detail[:280])


WAKE_MIN_CONF = 0.45
_wake_threshold = {"value": WAKE_MIN_CONF}


def clean_wake_threshold(value: object) -> str:
    try:
        number = float(str(value).replace(",", "."))
    except (TypeError, ValueError):
        number = WAKE_MIN_CONF
    number = min(0.90, max(0.0, round(number * 20) / 20))
    return f"{number:.2f}"


def remember_wake_threshold(value: object) -> str:
    text = clean_wake_threshold(value)
    _wake_threshold["value"] = float(text)
    return text


def read_identity() -> dict[str, str]:
    stored: dict = {}
    try:
        stored = json.loads(IDENTITY_PATH.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, AttributeError):
        stored = {}
    mascota = str(stored.get("mascota") or DEFAULT_MASCOT).lower()
    if mascota == "nova":
        mascota = "atlas"
    if mascota not in MASCOTS:
        mascota = DEFAULT_MASCOT
    microfono = str(stored.get("microfono") or "")[:256]
    microfono_nombre = str(stored.get("microfonoNombre") or "")[:120]
    camara = str(stored.get("camara") or "")[:256]
    camara_nombre = str(stored.get("camaraNombre") or "")[:120]
    sensibilidad = str(stored.get("sensibilidad") or "media")
    if sensibilidad not in SENSITIVITIES:
        sensibilidad = "media"
    idioma = str(stored.get("idioma") or "es").lower()
    if idioma not in LANGUAGES:
        idioma = "es"
    mudo = "si" if str(stored.get("mudo") or "").lower() in {"si", "true", "1"} else "no"
    isla = flag(stored.get("isla"), "si")
    animaciones_isla = flag(stored.get("animacionesIsla"), "si")
    inicio = flag(stored.get("inicio"), "no")
    alerta_tareas = flag(stored.get("alertaTareas"), "si")
    configurado = flag(stored.get("configurado"), "no")
    terminos = flag(stored.get("terminos"), "no")
    sin_microfono = flag(stored.get("sinMicrofono"), "no")
    sin_camara = flag(stored.get("sinCamara"), "no")
    umbral_activacion = remember_wake_threshold(stored.get("umbralActivacion"))
    registro_nombre = str(stored.get("registroNombre") or "")[:120]
    registro_telefono = str(stored.get("registroTelefono") or "")[:20]
    registro_correo = str(stored.get("registroCorreo") or "")[:180]
    registro_id = str(stored.get("registroId") or "")[:64]
    registro_pc_id = str(stored.get("registroPcId") or stored.get("pcId") or "")[:128]
    pc_token = str(stored.get("pcId") or registro_pc_id or "")[:128]
    return {
        "mascota": mascota,
        "nombre": MASCOTS[mascota],
        "microfono": microfono,
        "microfonoNombre": microfono_nombre,
        "camara": camara,
        "camaraNombre": camara_nombre,
        "sensibilidad": sensibilidad,
        "idioma": idioma,
        "mudo": mudo,
        "isla": isla,
        "animacionesIsla": animaciones_isla,
        "inicio": inicio,
        "alertaTareas": alerta_tareas,
        "configurado": configurado,
        "terminos": terminos,
        "sinMicrofono": sin_microfono,
        "sinCamara": sin_camara,
        "registroNombre": registro_nombre,
        "registroTelefono": registro_telefono,
        "registroCorreo": registro_correo,
        "registroId": registro_id,
        "registroPcId": registro_pc_id or pc_token,
        "pcId": pc_token or registro_pc_id,
        "umbralActivacion": umbral_activacion,
        "nota": IDENTITY_NOTE,
    }


def write_identity(**updates: str) -> dict[str, str]:
    current = read_identity()
    if "mascota" in updates:
        chosen = clean_mascot(updates["mascota"])
        current["mascota"] = chosen
        current["nombre"] = MASCOTS[current["mascota"]]
    if "microfono" in updates:
        current["microfono"] = updates["microfono"].strip()[:256]
    if "microfonoNombre" in updates:
        current["microfonoNombre"] = updates["microfonoNombre"].strip()[:120]
    if "camara" in updates:
        current["camara"] = updates["camara"].strip()[:256]
    if "camaraNombre" in updates:
        current["camaraNombre"] = updates["camaraNombre"].strip()[:120]
    if "sensibilidad" in updates:
        if updates["sensibilidad"] not in SENSITIVITIES:
            raise HTTPException(status_code=400, detail="Esa sensibilidad no existe.")
        current["sensibilidad"] = updates["sensibilidad"]
    if "umbralActivacion" in updates:
        current["umbralActivacion"] = remember_wake_threshold(updates["umbralActivacion"])
    if "idioma" in updates:
        idioma = updates["idioma"].strip().lower()
        if idioma not in LANGUAGES:
            raise HTTPException(status_code=400, detail="Ese idioma no existe.")
        current["idioma"] = idioma
    if "mudo" in updates:
        current["mudo"] = "si" if str(updates["mudo"]).strip().lower() in {"si", "true", "1"} else "no"
    if "isla" in updates:
        current["isla"] = flag(updates["isla"], "si")
    if "animacionesIsla" in updates:
        current["animacionesIsla"] = flag(updates["animacionesIsla"], "si")
    if "inicio" in updates:
        current["inicio"] = flag(updates["inicio"], "no")
    if "alertaTareas" in updates:
        current["alertaTareas"] = flag(updates["alertaTareas"], "si")
    if "configurado" in updates:
        current["configurado"] = flag(updates["configurado"], "no")
    if "terminos" in updates:
        current["terminos"] = flag(updates["terminos"], "no")
    if "sinMicrofono" in updates:
        current["sinMicrofono"] = flag(updates["sinMicrofono"], "no")
        if current["sinMicrofono"] == "si":
            current["microfono"] = ""
            current["microfonoNombre"] = ""
            current["mudo"] = "si"
    if "sinCamara" in updates:
        current["sinCamara"] = flag(updates["sinCamara"], "no")
        if current["sinCamara"] == "si":
            current["camara"] = ""
            current["camaraNombre"] = ""
    if "registroNombre" in updates:
        current["registroNombre"] = updates["registroNombre"].strip()[:120]
    if "registroTelefono" in updates:
        current["registroTelefono"] = updates["registroTelefono"].strip()[:20]
    if "registroCorreo" in updates:
        current["registroCorreo"] = updates["registroCorreo"].strip().lower()[:180]
    if "registroId" in updates:
        current["registroId"] = updates["registroId"].strip()[:64]
    if "registroPcId" in updates:
        current["registroPcId"] = updates["registroPcId"].strip()[:128]
    if "pcId" in updates:
        current["pcId"] = updates["pcId"].strip()[:128]
    token = persist_pc_id(
        updates.get("pcId")
        or updates.get("registroPcId")
        or current.get("pcId")
        or current.get("registroPcId")
    )
    if token:
        current["pcId"] = token
        if not str(current.get("registroPcId") or "").strip():
            current["registroPcId"] = token
    current["nota"] = IDENTITY_NOTE
    IDENTITY_PATH.parent.mkdir(parents=True, exist_ok=True)
    temporary = IDENTITY_PATH.with_suffix(".json.tmp")
    temporary.write_text(json.dumps(current, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    temporary.replace(IDENTITY_PATH)
    ensure_user_layout()
    if "inicio" in updates:
        from backend.arranque import apply_startup

        apply_startup(current["inicio"] == "si")
    return current


def flag(value: object, default: str) -> str:
    raw = default if value is None or str(value).strip() == "" else str(value)
    return "no" if raw.strip().lower() in {"no", "false", "0"} else "si"


def read_name() -> str:
    return read_identity()["nombre"]


def ensure_user_layout() -> None:
    # No crea user/ aquí: esa carpeta nace con la configuración inicial.
    if not USER_DIR.exists():
        return
    MEMORY_DIR.mkdir(parents=True, exist_ok=True)
    CHATS_DIR.mkdir(parents=True, exist_ok=True)
    for name in MEMORY_NAMES:
        path = MEMORY_DIR / f"{name}.md"
        if not path.exists():
            path.write_text(MEMORY_STARTERS[name], encoding="utf-8")
    persist_pc_id()


def raw_identity() -> dict:
    try:
        data = json.loads(IDENTITY_PATH.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, AttributeError):
        return {}
    return data if isinstance(data, dict) else {}


ensure_user_layout()
try:
    if IDENTITY_PATH.exists():
        saved = raw_identity()
        updates: dict[str, str] = {}
        if "isla" not in saved:
            updates["isla"] = "si"
        token = persist_pc_id()
        if token and not str(saved.get("pcId") or saved.get("registroPcId") or "").strip():
            updates["pcId"] = token
        if updates:
            write_identity(**updates)
        from backend.arranque import repair_startup

        repair_startup()
except (OSError, json.JSONDecodeError, TypeError) as exc:
    print(f"inicio: {exc}", flush=True)


def _choice(value: object, allowed: set[str], default: str) -> str:
    text = str(value or "").strip()
    return text if text in allowed else default


def installed_voices() -> list[tuple[str, Path]]:
    folder = ROOT / "data" / "voces"
    found: list[tuple[str, Path]] = []
    if folder.is_dir():
        for path in sorted(folder.glob("*.onnx")):
            if path.is_file() and path.stem and ".." not in path.stem:
                found.append((path.stem, path))
    return found


def voice_label(stem: str) -> str:
    known = {"es_MX-claude-high": "Mujer", "es_MX-ald-medium": "Hombre"}
    if stem in known:
        return known[stem]
    return stem.replace("_", " ").replace("-", " · ")


SPEECH_VOICES = {
    "gemini": (
        ("Kore", "mujer", "Firme"),
        ("Sulafat", "mujer", "Cálida"),
        ("Zephyr", "mujer", "Brillante"),
        ("Erinome", "mujer", "Clara"),
        ("Leda", "mujer", "Juvenil"),
        ("Despina", "mujer", "Suave"),
        ("Vindemiatrix", "mujer", "Gentil"),
        ("Gacrux", "mujer", "Madura"),
        ("Callirrhoe", "mujer", "Relajada"),
        ("Autonoe", "mujer", "Brillante"),
        ("Laomedeia", "mujer", "Alegre"),
        ("Pulcherrima", "mujer", "Directa"),
        ("Achernar", "mujer", "Suave"),
        ("Aoede", "mujer", "Ligera"),
        ("Orus", "hombre", "Firme"),
        ("Charon", "hombre", "Informativa"),
        ("Puck", "hombre", "Alegre"),
        ("Achird", "hombre", "Amigable"),
        ("Iapetus", "hombre", "Clara"),
        ("Algieba", "hombre", "Suave"),
        ("Schedar", "hombre", "Pareja"),
        ("Umbriel", "hombre", "Relajada"),
        ("Sadaltager", "hombre", "Sabia"),
        ("Rasalgethi", "hombre", "Informativa"),
        ("Alnilam", "hombre", "Firme"),
        ("Sadachbia", "hombre", "Viva"),
        ("Zubenelgenubi", "hombre", "Casual"),
        ("Enceladus", "hombre", "Susurrada"),
        ("Fenrir", "hombre", "Animada"),
        ("Algenib", "hombre", "Grave"),
    ),
    "openai": (
        ("marin", "mujer", "Natural"),
        ("coral", "mujer", "Cálida"),
        ("nova", "mujer", "Alegre"),
        ("sage", "mujer", "Serena"),
        ("shimmer", "mujer", "Clara"),
        ("alloy", "ambos", "Neutra"),
        ("cedar", "hombre", "Natural"),
        ("echo", "hombre", "Clara"),
        ("onyx", "hombre", "Grave"),
        ("ash", "hombre", "Cercana"),
        ("fable", "hombre", "Narradora"),
        ("ballad", "hombre", "Suave"),
        ("verse", "hombre", "Expresiva"),
    ),
}
DEFAULT_GEMINI_VOICE = {"mujer": "Kore", "hombre": "Orus"}
DEFAULT_OPENAI_VOICE = {"mujer": "marin", "hombre": "cedar"}


def speech_ids(provider: str) -> set[str]:
    return {item[0] for item in SPEECH_VOICES[provider]}


def fit_voice(provider: str, voice: str, genero: str) -> str:
    default = (DEFAULT_OPENAI_VOICE if provider == "openai" else DEFAULT_GEMINI_VOICE)[genero]
    chosen = _choice(voice, speech_ids(provider), default)
    for item in SPEECH_VOICES[provider]:
        if item[0] == chosen and item[1] not in {genero, "ambos"}:
            return default
    return chosen


def read_keys() -> dict[str, str]:
    stored: dict = {}
    try:
        stored = json.loads(KEYS_PATH.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, AttributeError):
        stored = {}
    gemini = str(stored.get("gemini") or "").strip()
    openai = str(stored.get("openai") or "").strip()
    activa = str(stored.get("activa") or "").strip().lower()
    if activa not in {"gemini", "openai", "local", "ninguna"}:
        activa = "openai" if openai and not gemini else "gemini"
    voices = {stem for stem, _path in installed_voices()} or {DEFAULT_VOICE}
    genero = str(stored.get("genero") or "").strip().lower()
    if genero not in {"mujer", "hombre"}:
        genero = "hombre" if str(stored.get("voz") or "") == "es_MX-ald-medium" else "mujer"
    return {
        "gemini": gemini,
        "openai": openai,
        "activa": activa,
        "modeloGemini": _choice(stored.get("modeloGemini"), {item[0] for item in GEMINI_MODELS}, DEFAULT_GEMINI_MODEL),
        "modeloOpenai": _choice(stored.get("modeloOpenai"), {item[0] for item in OPENAI_MODELS}, DEFAULT_OPENAI_MODEL),
        "modeloLlamada": _choice(stored.get("modeloLlamada"), {item[0] for item in CALL_MODELS}, DEFAULT_CALL_MODEL),
        "modeloLlamadaOpenai": _choice(stored.get("modeloLlamadaOpenai"), {item[0] for item in OPENAI_CALL_MODELS}, DEFAULT_OPENAI_CALL_MODEL),
        "voz": _choice(stored.get("voz"), voices, DEFAULT_VOICE if DEFAULT_VOICE in voices else sorted(voices)[0]),
        "genero": genero,
        "vozGemini": fit_voice("gemini", str(stored.get("vozGemini") or ""), genero),
        "vozOpenai": fit_voice("openai", str(stored.get("vozOpenai") or ""), genero),
        "oido": _choice(stored.get("oido"), set(HEARING_MODELS), DEFAULT_HEARING),
    }


def write_keys(
    gemini: str,
    openai: str,
    activa: str,
    modelo_gemini: str = "",
    modelo_openai: str = "",
    voz: str = "",
    oido: str = "",
    modelo_llamada: str = "",
    modelo_llamada_openai: str = "",
    genero: str = "",
    voz_gemini: str = "",
    voz_openai: str = "",
) -> dict[str, str]:
    current = read_keys()
    gemini = gemini.strip()
    openai = openai.strip()
    activa = activa.strip().lower()
    if activa not in {"gemini", "openai", "local", "ninguna"}:
        activa = "openai" if openai and not gemini else "gemini"
    if activa == "ninguna":
        pass
    elif activa == "gemini" and not gemini and openai:
        activa = "openai"
    elif activa == "openai" and not openai and gemini:
        activa = "gemini"
    chosen_gender = genero if genero in {"mujer", "hombre"} else current["genero"]
    data = {
        "gemini": gemini,
        "openai": openai,
        "activa": activa,
        "modeloGemini": _choice(modelo_gemini or current["modeloGemini"], {item[0] for item in GEMINI_MODELS}, DEFAULT_GEMINI_MODEL),
        "modeloOpenai": _choice(modelo_openai or current["modeloOpenai"], {item[0] for item in OPENAI_MODELS}, DEFAULT_OPENAI_MODEL),
        "modeloLlamada": _choice(modelo_llamada or current["modeloLlamada"], {item[0] for item in CALL_MODELS}, DEFAULT_CALL_MODEL),
        "modeloLlamadaOpenai": _choice(modelo_llamada_openai or current["modeloLlamadaOpenai"], {item[0] for item in OPENAI_CALL_MODELS}, DEFAULT_OPENAI_CALL_MODEL),
        "voz": _choice(voz or current["voz"], {stem for stem, _path in installed_voices()} or {DEFAULT_VOICE}, current["voz"]),
        "genero": chosen_gender,
        "vozGemini": fit_voice("gemini", voz_gemini or current["vozGemini"], chosen_gender),
        "vozOpenai": fit_voice("openai", voz_openai or current["vozOpenai"], chosen_gender),
        "oido": _choice(oido or current["oido"], set(HEARING_MODELS), DEFAULT_HEARING),
    }
    KEYS_PATH.parent.mkdir(parents=True, exist_ok=True)
    temporary = KEYS_PATH.with_suffix(".json.tmp")
    temporary.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    temporary.replace(KEYS_PATH)
    return data


def catalog() -> dict:
    voices = [{"id": stem, "nombre": voice_label(stem)} for stem, _path in installed_voices()]
    if not voices:
        voices = [{"id": DEFAULT_VOICE, "nombre": voice_label(DEFAULT_VOICE)}]
    return {
        "gemini": [{"id": item[0], "nombre": item[1]} for item in GEMINI_MODELS],
        "openai": [{"id": item[0], "nombre": item[1]} for item in OPENAI_MODELS],
        "llamada": [{"id": item[0], "nombre": item[1]} for item in CALL_MODELS],
        "llamadaOpenai": [{"id": item[0], "nombre": item[1]} for item in OPENAI_CALL_MODELS],
        "voces": voices,
        "vocesGemini": [{"id": item[0], "genero": item[1], "tono": item[2]} for item in SPEECH_VOICES["gemini"]],
        "vocesOpenai": [{"id": item[0], "genero": item[1], "tono": item[2]} for item in SPEECH_VOICES["openai"]],
        "oido": list(HEARING_MODELS),
    }


def chat_model(provider: str) -> str:
    data = read_keys()
    if provider == "openai":
        return data["modeloOpenai"]
    return data["modeloGemini"]


def voice_file() -> Path:
    chosen = read_keys()["voz"]
    for stem, path in installed_voices():
        if stem == chosen:
            return path
    found = installed_voices()
    if found:
        return found[0][1]
    return ROOT / "data" / "voces" / f"{DEFAULT_VOICE}.onnx"


def resolve_provider() -> tuple[str, str]:
    data = read_keys()
    choice = data["activa"]
    if choice == "local":
        model = local_model_by_id(read_chosen_id())
        if model is not None and local_model_installed(model):
            return "local", ""
        return "", ""
    key = data.get(choice, "")
    if key:
        return choice, key
    return "", ""


LOCAL_MODELS: list[dict[str, object]] = [
    {
        "id": "qwen3.5:4b",
        "nombre": "Qwen3.5 4B",
        "archivo": "Qwen3.5-4B-Q4_K_M.gguf",
        "url": "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/main/Qwen3.5-4B-Q4_K_M.gguf",
        "bytes": 2_740_937_888,
        "ram": 8_000_000_000,
    },
]
_LOCAL_LOCK = threading.Lock()
_LOCAL_STATE = {"id": "", "estado": "idle", "detalle": "", "porcentaje": 0}


def _local_snapshot() -> dict[str, object]:
    with _LOCAL_LOCK:
        return dict(_LOCAL_STATE)


def _local_set(**updates: object) -> None:
    with _LOCAL_LOCK:
        _LOCAL_STATE.update(updates)


def local_model_by_id(model_id: str) -> dict[str, object] | None:
    wanted = model_id.strip()
    for item in LOCAL_MODELS:
        if item["id"] == wanted:
            return item
    return None


def local_model_path(model: dict[str, object] | None = None) -> Path:
    chosen = model or LOCAL_MODELS[0]
    return USER_DIR / "modelos" / str(chosen["archivo"])


def _partial_bytes(model: dict[str, object]) -> int:
    part = local_model_path(model).with_suffix(".part")
    try:
        return part.stat().st_size if part.is_file() else 0
    except OSError:
        return 0


def _pause_path(model: dict[str, object]) -> Path:
    safe = re.sub(r"[^a-zA-Z0-9._-]+", "_", str(model["id"]))
    return USER_DIR / "modelos" / f"{safe}.pausa"


def _mark_pause(model: dict[str, object]) -> None:
    path = _pause_path(model)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("pausa\n", encoding="utf-8")


def _clear_pause(model: dict[str, object]) -> None:
    try:
        _pause_path(model).unlink(missing_ok=True)
    except OSError:
        pass


def _download_progress(got: int, expected: int) -> int:
    if expected <= 0:
        return 0
    return min(99, int(got * 100 / expected))


class _MemoryStatus(ctypes.Structure):
    _fields_ = [
        ("dwLength", ctypes.c_ulong),
        ("dwMemoryLoad", ctypes.c_ulong),
        ("ullTotalPhys", ctypes.c_ulonglong),
        ("ullAvailPhys", ctypes.c_ulonglong),
        ("ullTotalPageFile", ctypes.c_ulonglong),
        ("ullAvailPageFile", ctypes.c_ulonglong),
        ("ullTotalVirtual", ctypes.c_ulonglong),
        ("ullAvailVirtual", ctypes.c_ulonglong),
        ("ullAvailExtendedVirtual", ctypes.c_ulonglong),
    ]


def pc_memory() -> tuple[int, int]:
    if os.name == "nt":
        status = _MemoryStatus()
        status.dwLength = ctypes.sizeof(status)
        if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(status)):
            return int(status.ullTotalPhys), int(status.ullAvailPhys)
    try:
        page = int(os.sysconf("SC_PAGE_SIZE"))
        total = int(os.sysconf("SC_PHYS_PAGES")) * page
        avail = int(os.sysconf("SC_AVPHYS_PAGES")) * page
        return total, avail
    except (AttributeError, OSError, ValueError):
        return 0, 0


def pc_disk_free() -> int:
    folder = USER_DIR if USER_DIR.exists() else USER_DIR.parent
    try:
        return int(shutil.disk_usage(folder).free)
    except OSError:
        return 0


def _chosen_file() -> Path:
    return USER_DIR / "modelos" / "elegido.json"


def read_chosen_id() -> str:
    try:
        data = json.loads(_chosen_file().read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, AttributeError):
        return ""
    return str(data.get("id") or "").strip()


def write_chosen_id(model_id: str) -> None:
    path = _chosen_file()
    path.parent.mkdir(parents=True, exist_ok=True)
    if not model_id:
        path.unlink(missing_ok=True)
        return
    path.write_text(json.dumps({"id": model_id}, ensure_ascii=False) + "\n", encoding="utf-8")


def assert_local_file(model: dict[str, object]) -> None:
    path = local_model_path(model)
    if not path.is_file():
        raise HTTPException(status_code=400, detail="falta-modelo")
    try:
        size = path.stat().st_size
        with path.open("rb") as handle:
            magic = handle.read(4)
    except OSError as exc:
        raise HTTPException(status_code=400, detail="modelo-invalido") from exc
    if size < int(model["bytes"]) - 4096:
        raise HTTPException(status_code=400, detail="modelo-incompleto")
    if magic != b"GGUF":
        raise HTTPException(status_code=400, detail="modelo-invalido")


def local_model_installed(model: dict[str, object] | None = None) -> bool:
    chosen = model or LOCAL_MODELS[0]
    path = local_model_path(chosen)
    try:
        return path.is_file() and path.stat().st_size >= int(chosen["bytes"]) - 4096
    except (OSError, TypeError, ValueError):
        return False


def local_model_status() -> dict[str, object]:
    state = _local_snapshot()
    chosen = read_chosen_id()
    rows: list[dict[str, object]] = []
    for model in LOCAL_MODELS:
        installed = local_model_installed(model)
        estado = "idle"
        detalle = ""
        porcentaje = 0
        expected = int(model["bytes"])
        recibidos = 0
        orden = ""
        if state.get("id") == model["id"]:
            orden = str(state.get("orden") or "")
            if state.get("estado") == "descargando":
                estado = "descargando"
                recibidos = max(int(state.get("recibidos") or 0), _partial_bytes(model))
                porcentaje = _download_progress(recibidos, expected)
            elif state.get("estado") == "pausado":
                estado = "pausado"
                recibidos = max(int(state.get("recibidos") or 0), _partial_bytes(model))
                porcentaje = _download_progress(recibidos, expected)
            elif state.get("estado") == "error":
                estado = "error"
                detalle = str(state.get("detalle") or "fail")
        if installed and estado not in {"descargando", "pausado"}:
            estado = "listo"
            porcentaje = 100
            recibidos = expected
            detalle = ""
            orden = ""
        elif estado == "idle" and _pause_path(model).is_file() and not installed:
            estado = "pausado"
            recibidos = _partial_bytes(model)
            porcentaje = _download_progress(recibidos, expected)
        rows.append({
            "id": model["id"],
            "nombre": model["nombre"],
            "bytes": model["bytes"],
            "ram": int(model.get("ram") or 0),
            "recibidos": recibidos,
            "instalado": installed,
            "estado": estado,
            "detalle": detalle,
            "porcentaje": porcentaje,
            "orden": orden,
            "elegido": bool(installed and model["id"] == chosen),
        })
    first = rows[0]
    return {"modelos": rows, **first}


def _stop_order() -> str:
    return str(_local_snapshot().get("orden") or "")


def _finish_stopped(model: dict[str, object], part: Path, expected: int) -> bool:
    order = _stop_order()
    if order == "cancelar":
        try:
            part.unlink(missing_ok=True)
        except OSError:
            pass
        _clear_pause(model)
        _local_set(id=model["id"], estado="idle", orden="", detalle="", porcentaje=0, recibidos=0)
        return True
    if order == "pausar":
        got = _partial_bytes(model)
        _mark_pause(model)
        _local_set(
            id=model["id"],
            estado="pausado",
            orden="",
            detalle="",
            porcentaje=_download_progress(got, expected),
            recibidos=got,
        )
        return True
    return False


def _pull_local_model(model: dict[str, object]) -> None:
    dest = local_model_path(model)
    dest.parent.mkdir(parents=True, exist_ok=True)
    part = dest.with_suffix(".part")
    expected = int(model["bytes"])
    _clear_pause(model)
    already = _partial_bytes(model)
    if already >= expected - 4096 and part.is_file():
        part.replace(dest)
        _local_set(id=model["id"], estado="listo", detalle="", orden="", porcentaje=100, recibidos=expected)
        return
    _local_set(
        id=model["id"],
        estado="descargando",
        detalle="",
        orden="",
        porcentaje=_download_progress(already, expected),
        recibidos=already,
    )
    headers = {"User-Agent": "Dino-Updater/1.0"}
    if already > 0:
        headers["Range"] = f"bytes={already}-"
    try:
        request = urllib.request.Request(str(model["url"]), headers=headers)
        with urllib.request.urlopen(request, timeout=30) as response:
            raw = getattr(response, "fp", None)
            inner = getattr(raw, "raw", raw)
            sock = getattr(inner, "_sock", None) or getattr(inner, "sock", None)
            if sock is not None:
                try:
                    sock.settimeout(30)
                except OSError:
                    pass
            status = int(getattr(response, "status", 0) or response.getcode() or 0)
            resume = already > 0 and status == 206
            got = already if resume else 0
            stalls = 0
            with part.open("ab" if resume else "wb") as handle:
                while True:
                    if _stop_order() in {"pausar", "cancelar"}:
                        break
                    try:
                        chunk = response.read(1024 * 1024)
                    except (TimeoutError, socket.timeout):
                        stalls += 1
                        if stalls >= 4:
                            raise TimeoutError("red")
                        continue
                    except urllib.error.URLError as exc:
                        if isinstance(getattr(exc, "reason", None), (TimeoutError, socket.timeout)):
                            stalls += 1
                            if stalls >= 4:
                                raise TimeoutError("red") from exc
                            continue
                        raise
                    if not chunk:
                        break
                    stalls = 0
                    handle.write(chunk)
                    handle.flush()
                    got += len(chunk)
                    _local_set(recibidos=got, porcentaje=_download_progress(got, expected))
        if _finish_stopped(model, part, expected):
            return
        if part.stat().st_size < expected - 4096:
            part.unlink(missing_ok=True)
            _local_set(estado="error", detalle="fail", orden="", porcentaje=0, recibidos=0)
            return
        part.replace(dest)
        _local_set(estado="listo", detalle="", orden="", porcentaje=100, recibidos=expected)
    except Exception:
        if _finish_stopped(model, part, expected):
            return
        if _partial_bytes(model) <= 0:
            try:
                part.unlink(missing_ok=True)
            except OSError:
                pass
        got = _partial_bytes(model)
        _local_set(
            id=model["id"],
            estado="error",
            detalle="fail",
            orden="",
            porcentaje=_download_progress(got, expected),
            recibidos=got,
        )


_WARM_LOCK = threading.Lock()
_WARM = {"gen": 0, "listo": True, "error": "", "fase": ""}


def _warm_current(gen: int) -> bool:
    with _WARM_LOCK:
        return gen == _WARM["gen"]


def _wait_engine(engine, gen: int, seconds: float) -> bool:
    deadline = None
    while _warm_current(gen):
        if engine.ready():
            return True
        state = engine.status()
        if state.get("estado") == "error":
            return False
        if state.get("estado") == "descargando-motor":
            deadline = None
        else:
            if deadline is None:
                deadline = time.monotonic() + seconds
            elif time.monotonic() >= deadline:
                return False
        time.sleep(0.5)
    return False


def _warm_fail(engine) -> str:
    state = engine.status()
    if state.get("estado") == "error":
        return str(state.get("detalle") or "no-cargo")
    return "tiempo"


def warm_local_engines(gen: int) -> None:
    """Deja procesadas las instrucciones del chat y de la llamada para que el primer mensaje no arranque en frío."""
    error = ""

    def fase(name: str) -> None:
        with _WARM_LOCK:
            if gen == _WARM["gen"]:
                _WARM["fase"] = name

    try:
        fase("modelo")
        if not _wait_engine(motor.cerebro, gen, 420):
            if _warm_current(gen):
                error = _warm_fail(motor.cerebro)
            return
        fase("chat")
        try:
            payload = {
                "model": LOCAL_KEY,
                "temperature": 0.4,
                "stream": False,
                "max_tokens": 1,
                "messages": openai_history([Message(role="user", content=".")], system_prompt(False, html=False) + LOCAL_NOTE),
                "tools": LOCAL_TOOLS,
            }
            with motor.complete(payload, timeout=180) as response:
                response.read()
        except Exception as exc:  # noqa: BLE001
            print(f"calentar chat local: {exc}", flush=True)
            error = str(exc).strip()[:240] or "calentar"
            return
        if not ear_installed():
            return
        fase("oido")
        if not _wait_engine(motor.oido, gen, 180):
            if _warm_current(gen):
                error = _warm_fail(motor.oido)
            return
        fase("llamada")
        try:
            warm_local_call([])
            motor.transcribe(pcm_wav_bytes(bytes(CALL_IN_RATE * 2), CALL_IN_RATE))
        except Exception as exc:  # noqa: BLE001
            print(f"calentar llamada local: {exc}", flush=True)
            error = str(exc).strip()[:240] or "calentar"
            return
    finally:
        try:
            use_local_voice()
            if local_voice.available():
                local_voice.open()
        except Exception as exc:  # noqa: BLE001
            print(f"voz local: {exc}", flush=True)
        try:
            windows_voice.open()
        except Exception as exc:  # noqa: BLE001
            print(f"voz windows: {exc}", flush=True)
        with _WARM_LOCK:
            if gen == _WARM["gen"]:
                _WARM["listo"] = True
                _WARM["error"] = error
                _WARM["fase"] = ""


def local_warm_done() -> bool:
    with _WARM_LOCK:
        return bool(_WARM["listo"])


def local_warm_error() -> str:
    with _WARM_LOCK:
        if not _WARM["listo"]:
            return ""
        return str(_WARM.get("error") or "")


def _prompt_progress(log_name: str) -> int:
    """0..100 del tramo que está procesando el motor, leído de su registro."""
    path = USER_DIR / "motor" / log_name
    try:
        text = path.read_text(encoding="utf-8", errors="replace")[-6000:]
    except OSError:
        return 0
    found = re.findall(r"progress = ([0-9.]+)", text)
    if not found:
        return 0
    try:
        return max(0, min(100, round(float(found[-1]) * 100)))
    except ValueError:
        return 0


def local_engine_steps() -> tuple[list[dict], int]:
    """Procesos del arranque local y un porcentaje único de lo que falta."""
    brain = motor.cerebro.status()
    ear = motor.oido.status()
    with _WARM_LOCK:
        fase = str(_WARM.get("fase") or "")
        done = bool(_WARM["listo"])
    brain_state = str(brain.get("estado") or "")
    ear_state = str(ear.get("estado") or "")
    steps: list[dict] = []

    def push(step_id: str, estado: str, percent: int = 0) -> None:
        steps.append({"id": step_id, "estado": estado, "porcentaje": percent})

    if brain_state == "descargando-motor":
        push("motor", "activo", int(brain.get("porcentaje") or 0))
    elif brain_state == "instalando":
        push("runtime", "activo", int(brain.get("porcentaje") or 0))

    model_ready = brain_state == "listo"
    if brain_state in {"descargando-motor", "instalando", "apagado"}:
        push("modelo", "espera")
    elif brain_state == "error":
        push("modelo", "error")
    elif model_ready:
        push("modelo", "listo", 100)
    else:
        push("modelo", "activo")

    chat_on = fase == "chat" and not done
    if model_ready and (done or fase in {"oido", "llamada", "voz"}):
        push("chat", "listo", 100)
    elif chat_on:
        push("chat", "activo", _prompt_progress("motor.log"))
    else:
        push("chat", "espera")

    if ear_installed() or ear_state not in {"", "apagado"}:
        if ear_state == "error":
            push("oido", "error")
        elif ear_state == "listo":
            push("oido", "listo", 100)
        elif ear_state in {"cargando", "descargando-motor", "instalando"}:
            percent = int(ear.get("porcentaje") or 0) if ear_state != "cargando" else 0
            push("oido", "activo", percent)
        else:
            push("oido", "espera")

        if model_ready and (done or fase == "voz"):
            push("llamada", "listo", 100)
        elif fase == "llamada":
            push("llamada", "activo", _prompt_progress("oido.log"))
        else:
            push("llamada", "espera")

    weights = {"motor": 30, "runtime": 20, "modelo": 18, "chat": 42, "oido": 14, "llamada": 16}
    total = sum(weights[item["id"]] for item in steps) or 1
    loaded = 0.0
    for item in steps:
        weight = weights[item["id"]]
        if item["estado"] == "listo":
            loaded += weight
        elif item["estado"] == "activo":
            loaded += weight * (int(item["porcentaje"]) / 100)
    percent = 100 if done and brain_state == "listo" else min(99, round(100 * loaded / total))
    return steps, percent


def start_local_engine() -> None:
    model = local_model_by_id(read_chosen_id())
    if model is None or not local_model_installed(model):
        stop_local_engines()
        return
    motor.start(local_model_path(model), str(model["id"]))
    start_ear_engine()
    with _WARM_LOCK:
        _WARM["gen"] += 1
        _WARM["listo"] = False
        _WARM["error"] = ""
        _WARM["fase"] = "modelo"
        gen = _WARM["gen"]
    threading.Thread(target=warm_local_engines, args=(gen,), daemon=True).start()


def resume_local_download() -> None:
    state = _local_snapshot()
    if state.get("estado") == "descargando":
        return
    for model in LOCAL_MODELS:
        if local_model_installed(model) or _partial_bytes(model) <= 0 or _pause_path(model).is_file():
            continue
        if not review_local_model(model)["puede"]:
            continue
        threading.Thread(target=_pull_local_model, args=(model,), daemon=True).start()
        return


def review_local_model(model: dict[str, object]) -> dict[str, object]:
    ram_total, _ram_free = pc_memory()
    disk_free = pc_disk_free()
    ram_min = int(model.get("ram") or 0)
    disk_min = int(model["bytes"]) + 500_000_000
    ram_ok = ram_total >= ram_min if ram_min and ram_total else False
    disk_ok = disk_free >= disk_min if disk_min else False
    return {
        "id": model["id"],
        "nombre": model["nombre"],
        "puede": ram_ok and disk_ok,
        "ramOk": ram_ok,
        "discoOk": disk_ok,
        "ramMin": ram_min,
        "ramTotal": ram_total,
        "discoMin": disk_min,
        "discoLibre": disk_free,
    }


def recommend_local_model() -> dict[str, object]:
    reviews = [review_local_model(model) for model in LOCAL_MODELS]
    fitting = [item for item in reviews if item["puede"]]
    if not fitting:
        return {"recomendado": "", "nombre": "", "puede": False, "revisiones": reviews}
    best = max(fitting, key=lambda item: (int(item["ramMin"]), int(item["discoMin"])))
    return {
        "recomendado": best["id"],
        "nombre": best["nombre"],
        "puede": True,
        "revisiones": reviews,
    }


EAR_BASE = "https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF/resolve/b98bf4381df3b400b929dcaff0dc83b6dafe221b"
EAR_FILES: list[dict[str, object]] = [
    {"archivo": "Qwen3-ASR-0.6B-Q8_0.gguf", "bytes": 804_749_536},
    {"archivo": "mmproj-Qwen3-ASR-0.6B-Q8_0.gguf", "bytes": 214_392_544},
]
EAR_BYTES = sum(int(item["bytes"]) for item in EAR_FILES)
_EAR_LOCK = threading.Lock()
_EAR_STATE: dict[str, object] = {"estado": "idle", "recibidos": 0, "orden": ""}


def _ear_set(**updates: object) -> None:
    with _EAR_LOCK:
        _EAR_STATE.update(updates)


def _ear_snapshot() -> dict[str, object]:
    with _EAR_LOCK:
        return dict(_EAR_STATE)


def ear_dir() -> Path:
    return USER_DIR / "modelos" / "oido"


def ear_path(item: dict[str, object]) -> Path:
    return ear_dir() / str(item["archivo"])


def _ear_file_ok(item: dict[str, object]) -> bool:
    path = ear_path(item)
    try:
        if not path.is_file() or path.stat().st_size < int(item["bytes"]):
            return False
        with path.open("rb") as handle:
            return handle.read(4) == b"GGUF"
    except OSError:
        return False


def ear_installed() -> bool:
    return all(_ear_file_ok(item) for item in EAR_FILES)


def _ear_on_disk() -> int:
    total = 0
    for item in EAR_FILES:
        path = ear_path(item)
        for candidate in (path, path.with_suffix(".part")):
            try:
                if candidate.is_file():
                    total += candidate.stat().st_size
            except OSError:
                pass
    return min(total, EAR_BYTES)


def ear_status() -> dict[str, object]:
    state = _ear_snapshot()
    installed = ear_installed()
    estado = str(state.get("estado") or "idle")
    if installed and estado != "descargando":
        estado = "listo"
    elif not installed and estado == "listo":
        estado = "idle"
    got = EAR_BYTES if estado == "listo" else max(int(state.get("recibidos") or 0), _ear_on_disk())
    return {
        "estado": estado,
        "instalado": installed,
        "bytes": EAR_BYTES,
        "recibidos": got,
        "porcentaje": 100 if estado == "listo" else _download_progress(got, EAR_BYTES),
        "orden": str(state.get("orden") or ""),
        "motor": str(motor.oido.status().get("estado") or "apagado"),
    }


def _ear_cancelled() -> bool:
    return _ear_snapshot().get("orden") == "cancelar"


def _read_ear_range(url: str, start: int, end: int, cancelled=None) -> bytes:
    stop = cancelled or _ear_cancelled
    want = end - start + 1
    last_error: Exception | None = None
    for attempt in range(4):
        if stop():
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


def _pull_ear_file(url: str, part: Path, expected: int, done_before: int) -> None:
    """Varias conexiones a la vez. Una sola se queda en ~0.7 MB/s con el CDN de Hugging Face."""
    have = part.stat().st_size if part.is_file() else 0
    if have > expected:
        part.unlink(missing_ok=True)
        have = 0
    if have >= expected:
        _ear_set(recibidos=done_before + expected)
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
        data = _read_ear_range(url, start, end)
        with lock:
            buf = box["buf"]
            assert isinstance(buf, dict)
            buf[start] = data
            box["extra"] = int(box["extra"]) + len(data)
            _ear_set(recibidos=done_before + int(box["cursor"]) + int(box["extra"]))

    def flush_ready() -> None:
        with lock:
            buf = box["buf"]
            assert isinstance(buf, dict)
            cursor = int(box["cursor"])
            if cursor not in buf:
                _ear_set(recibidos=done_before + cursor + int(box["extra"]))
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
            _ear_set(recibidos=done_before + cursor + int(box["extra"]))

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
            if _ear_cancelled():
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
    if int(box["cursor"]) < expected:
        raise RuntimeError("incompleto")


def _pull_ear() -> None:
    folder = ear_dir()
    folder.mkdir(parents=True, exist_ok=True)
    done_before = 0
    try:
        for item in EAR_FILES:
            dest = ear_path(item)
            expected = int(item["bytes"])
            if _ear_file_ok(item):
                done_before += expected
                _ear_set(recibidos=done_before)
                continue
            part = dest.with_suffix(".part")
            if dest.is_file() and not part.is_file():
                size = dest.stat().st_size
                if size < expected:
                    dest.replace(part)
                elif size > expected:
                    dest.unlink()
            _pull_ear_file(f"{EAR_BASE}/{item['archivo']}", part, expected, done_before)
            if _ear_cancelled():
                remove_ear_files()
                _ear_set(estado="idle", recibidos=0, orden="")
                return
            if part.stat().st_size < expected:
                raise RuntimeError("incompleto")
            part.replace(dest)
            done_before += expected
            _ear_set(recibidos=done_before)
        _ear_set(estado="listo" if ear_installed() else "error", recibidos=EAR_BYTES, orden="")
        if ear_installed() and read_keys()["activa"] == "local":
            start_ear_engine()
    except Exception:
        if _ear_cancelled():
            remove_ear_files()
            _ear_set(estado="idle", recibidos=0, orden="")
            return
        _ear_set(estado="error", orden="")


VOICE_BASE = "https://huggingface.co/supertone-oss-archive/supertonic-3/resolve/aafc6e32416a594460b32413efc49d7fe4ce6d46"
VOICE_FILES: list[dict[str, object]] = [
    {"archivo": "onnx/duration_predictor.onnx", "bytes": 3_700_147},
    {"archivo": "onnx/text_encoder.onnx", "bytes": 36_416_150},
    {"archivo": "onnx/vector_estimator.onnx", "bytes": 256_534_781},
    {"archivo": "onnx/vocoder.onnx", "bytes": 101_424_195},
    {"archivo": "onnx/tts.json", "bytes": 8_253},
    {"archivo": "onnx/unicode_indexer.json", "bytes": 277_676},
    {"archivo": "voice_styles/F1.json", "bytes": 292_046},
    {"archivo": "voice_styles/M1.json", "bytes": 291_748},
]
VOICE_BYTES = sum(int(item["bytes"]) for item in VOICE_FILES)
_VOICE_LOCK = threading.Lock()
_VOICE_STATE: dict[str, object] = {"estado": "idle", "recibidos": 0, "orden": ""}


def _voice_set(**updates: object) -> None:
    with _VOICE_LOCK:
        _VOICE_STATE.update(updates)


def _voice_snapshot() -> dict[str, object]:
    with _VOICE_LOCK:
        return dict(_VOICE_STATE)


def voice_dir() -> Path:
    return USER_DIR / "modelos" / "voz"


def voice_path(item: dict[str, object]) -> Path:
    return voice_dir() / str(item["archivo"])


def _voice_file_ok(item: dict[str, object]) -> bool:
    path = voice_path(item)
    try:
        return path.is_file() and path.stat().st_size >= int(item["bytes"]) - 64
    except OSError:
        return False


def voice_installed() -> bool:
    return all(_voice_file_ok(item) for item in VOICE_FILES)


def _voice_on_disk() -> int:
    total = 0
    for item in VOICE_FILES:
        path = voice_path(item)
        for candidate in (path, path.with_suffix(path.suffix + ".part")):
            try:
                if candidate.is_file():
                    total += candidate.stat().st_size
            except OSError:
                pass
    return min(total, VOICE_BYTES)


def voice_status() -> dict[str, object]:
    state = _voice_snapshot()
    installed = voice_installed()
    estado = str(state.get("estado") or "idle")
    if installed and estado != "descargando":
        estado = "listo"
    elif not installed and estado == "listo":
        estado = "idle"
    got = VOICE_BYTES if estado == "listo" else max(int(state.get("recibidos") or 0), _voice_on_disk())
    return {
        "estado": estado,
        "instalado": installed,
        "bytes": VOICE_BYTES,
        "recibidos": got,
        "porcentaje": 100 if estado == "listo" else _download_progress(got, VOICE_BYTES),
        "orden": str(state.get("orden") or ""),
        "nombre": "Supertonic 3",
    }


def _voice_cancelled() -> bool:
    return _voice_snapshot().get("orden") == "cancelar"


def _pull_voice_file(url: str, part: Path, expected: int, done_before: int) -> None:
    have = part.stat().st_size if part.is_file() else 0
    if have > expected:
        part.unlink(missing_ok=True)
        have = 0
    if have >= expected - 64:
        _voice_set(recibidos=done_before + expected)
        return
    part.parent.mkdir(parents=True, exist_ok=True)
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
        data = _read_ear_range(url, start, end, _voice_cancelled)
        if _voice_cancelled():
            raise InterruptedError("cancel")
        with lock:
            buf = box["buf"]
            assert isinstance(buf, dict)
            buf[start] = data
            box["extra"] = int(box["extra"]) + len(data)
            _voice_set(recibidos=done_before + int(box["cursor"]) + int(box["extra"]))

    def flush_ready() -> None:
        with lock:
            buf = box["buf"]
            assert isinstance(buf, dict)
            cursor = int(box["cursor"])
            if cursor not in buf:
                _voice_set(recibidos=done_before + cursor + int(box["extra"]))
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
            _voice_set(recibidos=done_before + cursor + int(box["extra"]))

    with ThreadPoolExecutor(max_workers=6) as pool:
        pending = iter(ranges)
        inflight: dict[object, tuple[int, int]] = {}

        def submit_next() -> bool:
            try:
                item = next(pending)
            except StopIteration:
                return False
            inflight[pool.submit(job, item)] = item
            return True

        for _ in range(6):
            if not submit_next():
                break
        while inflight:
            if _voice_cancelled():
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
    if int(box["cursor"]) < expected - 64:
        raise RuntimeError("incompleto")


def _pull_voice() -> None:
    voice_dir().mkdir(parents=True, exist_ok=True)
    done_before = 0
    try:
        for item in VOICE_FILES:
            dest = voice_path(item)
            expected = int(item["bytes"])
            if _voice_file_ok(item):
                done_before += expected
                _voice_set(recibidos=done_before)
                continue
            part = dest.with_suffix(dest.suffix + ".part")
            _pull_voice_file(f"{VOICE_BASE}/{item['archivo']}", part, expected, done_before)
            if _voice_cancelled():
                remove_voice_files()
                _voice_set(estado="idle", recibidos=0, orden="")
                return
            if part.stat().st_size < expected - 64:
                raise RuntimeError("incompleto")
            dest.parent.mkdir(parents=True, exist_ok=True)
            part.replace(dest)
            done_before += expected
            _voice_set(recibidos=done_before)
        ready = voice_installed()
        _voice_set(estado="listo" if ready else "error", recibidos=VOICE_BYTES, orden="")
        if ready and read_keys()["activa"] == "local":
            use_local_voice()
    except Exception:
        if _voice_cancelled():
            remove_voice_files()
            _voice_set(estado="idle", recibidos=0, orden="")
            return
        _voice_set(estado="error", orden="")


def remove_voice_files() -> None:
    folder = voice_dir()
    if folder.exists():
        shutil.rmtree(folder, ignore_errors=True)


def remove_ear_files() -> None:
    for item in EAR_FILES:
        path = ear_path(item)
        for candidate in (path, path.with_suffix(".part")):
            try:
                candidate.unlink(missing_ok=True)
            except OSError:
                pass


def start_ear_engine() -> None:
    if not ear_installed():
        motor.stop_ear()
        return
    model, mmproj = (ear_path(item) for item in EAR_FILES)
    motor.start_ear(model, mmproj)


def stop_local_engines() -> None:
    with _WARM_LOCK:
        _WARM["gen"] += 1
        _WARM["listo"] = True
        _WARM["error"] = ""
    motor.stop()
    motor.stop_ear()


def keys_ready() -> bool:
    data = read_keys()
    chosen = local_model_by_id(read_chosen_id())
    if data["activa"] == "local" and chosen is not None and local_model_installed(chosen):
        return True
    return bool(data["gemini"] or data["openai"])


def setup_needed() -> bool:
    stored = raw_identity()
    if str(stored.get("configurado") or "").strip().lower() in {"si", "true", "1"}:
        return False
    if not USER_DIR.exists() or not IDENTITY_PATH.exists() or not KEYS_PATH.exists():
        return True
    if not keys_ready():
        return True
    if str(stored.get("terminos") or "").strip().lower() not in {"si", "true", "1"}:
        return True
    mic = str(stored.get("microfono") or "").strip()
    no_mic = str(stored.get("sinMicrofono") or "").strip().lower() in {"si", "true", "1"}
    if not no_mic and not mic:
        return True
    return False


def migrate_setup_flag() -> None:
    """Instalaciones anteriores ya usables no vuelven a la pantalla inicial."""
    stored = raw_identity()
    if str(stored.get("configurado") or "").strip():
        return
    if not keys_ready() or not IDENTITY_PATH.exists():
        return
    write_identity(configurado="si", terminos="si", sinMicrofono=flag(stored.get("sinMicrofono"), "no"))


try:
    migrate_setup_flag()
except (OSError, json.JSONDecodeError, TypeError) as exc:
    print(f"inicio migracion: {exc}", flush=True)

try:
    resume_local_download()
except Exception as exc:  # noqa: BLE001
    print(f"inicio modelo local: {exc}", flush=True)

try:
    _boot_keys = read_keys()
    if _boot_keys["activa"] == "local":
        _boot_model = local_model_by_id(read_chosen_id())
        if _boot_model is None or not local_model_installed(_boot_model) or not ear_installed() or not voice_installed():
            write_keys(_boot_keys["gemini"], _boot_keys["openai"], "ninguna")
        else:
            start_local_engine()
except Exception as exc:  # noqa: BLE001
    print(f"inicio motor local: {exc}", flush=True)


def get_client() -> genai.Client:
    global client, client_key
    key = read_keys()["gemini"]
    if not key:
        raise RuntimeError("sin clave")
    if client is None or client_key != key:
        client = genai.Client(api_key=key)
        client_key = key
    return client


def speech_plain(text: str) -> str:
    """Texto para leer en voz alta: sin etiquetas HTML, sin enlaces y sin markdown."""
    clean = re.sub(r"(?is)<(script|style)\b[^>]*>.*?</\1>", " ", text or "")
    clean = re.sub(r"```.*?```", " ", clean, flags=re.S)
    clean = re.sub(r"\[([^\]]+)\]\((https?://[^)\s]+)\)", r"\1", clean)
    clean = re.sub(r"(?i)<br\s*/?>", ". ", clean)
    clean = re.sub(r"(?i)</(p|div|h[1-6]|li|tr|blockquote|table)>", ". ", clean)
    clean = re.sub(r"(?i)<[^>]+>", " ", clean)
    clean = re.sub(r"<[^>]*$", " ", clean)
    clean = html.unescape(clean)
    clean = re.sub(r"https?://\S+", " ", clean)
    clean = re.sub(r"[*`#_>|~\[\]]+", " ", clean)
    clean = re.sub(r"\s+([.,;:!?…])", r"\1", clean)
    clean = re.sub(r"\s+", " ", clean).strip()
    clean = re.sub(r"(?:\.\s*){2,}", ". ", clean)
    return clean.strip()


def spoken_text(text: str) -> str:
    return speech_plain(text)[:180]


def pcm_wav(raw: bytes, rate: int) -> str:
    handle = tempfile.NamedTemporaryFile(prefix="luna-voz-", suffix=".wav", delete=False)
    path = handle.name
    handle.close()
    with wave.open(path, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(rate)
        wav.writeframes(raw)
    return path


def gemini_speech(text: str, voice: str) -> str:
    response = get_client().models.generate_content(
        model="gemini-2.5-flash-preview-tts",
        contents=text,
        config=types.GenerateContentConfig(
            response_modalities=["AUDIO"],
            speech_config=types.SpeechConfig(
                voice_config=types.VoiceConfig(
                    prebuilt_voice_config=types.PrebuiltVoiceConfig(voice_name=voice)
                )
            ),
        ),
    )
    part = response.candidates[0].content.parts[0].inline_data
    raw = part.data
    if isinstance(raw, str):
        raw = base64.b64decode(raw)
    if raw.startswith(b"RIFF"):
        handle = tempfile.NamedTemporaryFile(prefix="luna-voz-", suffix=".wav", delete=False)
        handle.write(raw)
        handle.close()
        return handle.name
    rate = 24000
    match = re.search(r"rate=(\d+)", part.mime_type or "")
    if match:
        rate = int(match.group(1))
    return pcm_wav(raw, rate)


def openai_speech(key: str, text: str, voice: str) -> str:
    request = urllib.request.Request(
        "https://api.openai.com/v1/audio/speech",
        data=json.dumps({
            "model": "gpt-4o-mini-tts",
            "voice": voice,
            "input": text,
            "response_format": "wav",
            "instructions": "Habla en español latinoamericano, claro y natural.",
        }).encode("utf-8"),
        headers={"Authorization": f"Bearer {key}", "Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(request, timeout=60) as response:
        raw = response.read()
    handle = tempfile.NamedTemporaryFile(prefix="luna-voz-", suffix=".wav", delete=False)
    handle.write(raw)
    handle.close()
    return handle.name


_SPEECH_DLL = r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\WPF\System.Speech.dll"


def _wav_pcm(data: bytes) -> tuple[int, bytes]:
    with wave.open(io.BytesIO(data), "rb") as src:
        rate = src.getframerate()
        channels = src.getnchannels()
        pcm = src.readframes(src.getnframes())
    if channels == 2:
        samples = array("h")
        samples.frombytes(pcm[: len(pcm) // 2 * 2])
        mixed = array("h", ((samples[i] + samples[i + 1]) // 2 for i in range(0, len(samples) - 1, 2)))
        pcm = mixed.tobytes()
    return rate, pcm


def _trim_pcm(pcm: bytes, rate: int) -> bytes:
    """Quita el silencio que la voz mete al cerrar cada trozo, para que el siguiente siga pegado."""
    samples = array("h")
    samples.frombytes(pcm[: len(pcm) // 2 * 2])
    if not samples:
        return b""
    start, end = 0, len(samples)
    while start < end and abs(samples[start]) <= 350:
        start += 1
    while end > start and abs(samples[end - 1]) <= 350:
        end -= 1
    start = max(0, start - int(rate * 0.008))
    end = min(len(samples), end + int(rate * 0.012))
    return samples[start:end].tobytes()


class _WavePlayer:
    """Reproduce los trozos pegados, sin volver a abrir el altavoz entre frases."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._chunks: queue.Queue = queue.Queue()
        self._epoch = 0
        self._pending = 0
        self._until = 0.0
        self._speaker = None
        self._rate = 0
        threading.Thread(target=self._loop, name="voz-salida", daemon=True).start()

    def add(self, pcm: bytes, rate: int, epoch: int) -> None:
        if not pcm:
            return
        with self._lock:
            self._pending += 1
        self._chunks.put((epoch, rate, pcm))

    def busy(self) -> bool:
        with self._lock:
            return self._pending > 0 or time.monotonic() < self._until

    def stop(self) -> None:
        speaker = None
        with self._lock:
            self._epoch += 1
            self._pending = 0
            self._until = 0.0
            speaker = self._speaker
            self._speaker = None
        while True:
            try:
                self._chunks.get_nowait()
            except queue.Empty:
                break
        if speaker is not None:
            try:
                speaker.__exit__(None, None, None)
            except Exception:
                pass

    def _close_speaker(self) -> None:
        speaker = self._speaker
        self._speaker = None
        if speaker is not None:
            try:
                speaker.__exit__(None, None, None)
            except Exception:
                pass

    def _loop(self) -> None:
        import warnings

        import numpy as np
        import soundcard as sc

        warnings.filterwarnings("ignore", category=Warning, module="soundcard")
        while True:
            try:
                item = self._chunks.get(timeout=0.05)
            except queue.Empty:
                continue
            epoch, rate, pcm = item
            with self._lock:
                if epoch != self._epoch:
                    self._pending = max(0, self._pending - 1)
                    continue
            samples = np.frombuffer(bytes(pcm), dtype="<i2").astype(np.float32) / 32768.0
            try:
                with self._lock:
                    if self._speaker is None or self._rate != rate:
                        self._close_speaker()
                        self._speaker = sc.default_speaker().player(samplerate=rate, channels=1)
                        self._speaker.__enter__()
                        self._rate = rate
                    self._until = max(self._until, time.monotonic()) + (len(samples) / rate) + 0.12
                    speaker = self._speaker
                if speaker is not None and len(samples):
                    speaker.play(samples)
            except Exception as exc:  # noqa: BLE001
                print(f"voz salida: {exc}", flush=True)
                with self._lock:
                    self._close_speaker()
            finally:
                with self._lock:
                    if epoch == self._epoch:
                        self._pending = max(0, self._pending - 1)


class WindowsVoice:
    """Una sola voz de Windows. Se abre una vez y lee el texto en cuanto llega."""

    def __init__(self) -> None:
        self._jobs: queue.Queue = queue.Queue()
        self._lock = threading.Lock()
        self._epoch = 0
        self._queued = 0
        self._busy = False
        self._synth = None
        self._ready = threading.Event()
        self._done = threading.Event()
        self._player = _WavePlayer()
        threading.Thread(target=self._loop, name="voz-windows", daemon=True).start()

    def open(self) -> None:
        if self._ready.is_set():
            return
        self._jobs.put(("open",))
        self._ready.wait(20)

    def speak(self, text: str) -> None:
        clean = " ".join(str(text or "").split())
        if not clean:
            return
        with self._lock:
            epoch = self._epoch
            self._queued += 1
        self._jobs.put(("say", epoch, clean))

    def stop(self) -> None:
        with self._lock:
            self._epoch += 1
        synth = self._synth
        if synth is not None:
            try:
                synth.SpeakAsyncCancelAll()
            except Exception:
                pass
        self._done.set()
        self._player.stop()
        removed = 0
        kept = []
        while True:
            try:
                job = self._jobs.get_nowait()
            except queue.Empty:
                break
            if job[0] == "say":
                removed += 1
            else:
                kept.append(job)
        for job in kept:
            self._jobs.put(job)
        with self._lock:
            self._queued = max(0, self._queued - removed)
            if self._queued == 0:
                self._busy = False

    def speaking(self) -> bool:
        with self._lock:
            queued = self._busy or self._queued > 0
        return queued or self._player.busy()

    def to_wav(self, text: str) -> str:
        box: queue.Queue = queue.Queue()
        self._jobs.put(("wav", text, box))
        path = box.get(timeout=40)
        if isinstance(path, Exception):
            raise path
        return str(path)

    def _load(self):
        if self._synth is not None:
            return self._synth
        import clr

        clr.AddReference(_SPEECH_DLL)
        from System.Speech.Synthesis import SpeechSynthesizer

        synth = SpeechSynthesizer()
        chosen = ""
        for voice in synth.GetInstalledVoices():
            culture = str(voice.VoiceInfo.Culture.Name or "").lower()
            if culture.startswith("es"):
                chosen = str(voice.VoiceInfo.Name)
                break
        if chosen:
            synth.SelectVoice(chosen)
        synth.SetOutputToDefaultAudioDevice()
        synth.SpeakCompleted += self._on_done
        self._synth = synth
        self._ready.set()
        return synth

    def _on_done(self, _sender, _args) -> None:
        self._done.set()

    def _male(self) -> bool:
        try:
            return read_keys().get("genero") == "hombre"
        except Exception:
            return False

    def _neural_pcm(self, text: str) -> tuple[int, bytes] | None:
        """Voz local. Si no está o falla, None para seguir con la de Windows."""
        if resolve_provider()[0] != "local":
            return None
        use_local_voice()
        if not local_voice.available():
            return None
        try:
            rate, pcm = local_voice.pcm(text, male=self._male())
        except Exception as exc:  # noqa: BLE001
            print(f"voz local: {exc}", flush=True)
            return None
        pcm = _trim_pcm(pcm, rate)
        return (rate, pcm) if pcm else None

    def _neural_wav(self, text: str) -> str | None:
        if resolve_provider()[0] != "local":
            return None
        use_local_voice()
        if not local_voice.available():
            return None
        try:
            return local_voice.to_wav(text, male=self._male())
        except Exception as exc:  # noqa: BLE001
            print(f"voz local: {exc}", flush=True)
            return None

    def _speak_pcm(self, synth, text: str) -> tuple[int, bytes]:
        from System.IO import MemoryStream

        stream = MemoryStream()
        synth.SetOutputToWaveStream(stream)
        try:
            synth.Speak(text)
        finally:
            synth.SetOutputToNull()
        raw = stream.ToArray()
        stream.Dispose()
        data = bytearray(raw)
        rate, pcm = _wav_pcm(data)
        return rate, _trim_pcm(pcm, rate)

    def _loop(self) -> None:
        while True:
            job = self._jobs.get()
            kind = job[0]
            try:
                synth = self._load()
            except Exception as exc:  # noqa: BLE001
                print(f"voz windows: {exc}", flush=True)
                if kind == "wav":
                    job[2].put(exc)
                self._ready.set()
                continue
            if kind == "open":
                continue
            if kind == "wav":
                text, box = job[1], job[2]
                neural = self._neural_wav(text)
                if neural:
                    box.put(neural)
                    continue
                handle = tempfile.NamedTemporaryFile(prefix="luna-voz-", suffix=".wav", delete=False)
                path = handle.name
                handle.close()
                try:
                    synth.SetOutputToWaveFile(path)
                    synth.Speak(text)
                    synth.SetOutputToDefaultAudioDevice()
                    box.put(path)
                except Exception as exc:  # noqa: BLE001
                    synth.SetOutputToDefaultAudioDevice()
                    box.put(exc)
                continue
            if kind != "say":
                continue
            _kind, epoch, text = job
            parts = [text]
            extra = 0
            while True:
                try:
                    nxt = self._jobs.get_nowait()
                except queue.Empty:
                    break
                if nxt[0] == "say" and nxt[1] == epoch:
                    parts.append(nxt[2])
                    extra += 1
                else:
                    self._jobs.put(nxt)
                    break
            with self._lock:
                self._queued = max(0, self._queued - 1 - extra)
                if epoch != self._epoch:
                    continue
                self._busy = True
            self._done.clear()
            try:
                spoken = self._neural_pcm(" ".join(parts))
                if spoken is None:
                    rate, pcm = self._speak_pcm(synth, " ".join(parts))
                else:
                    rate, pcm = spoken
                if epoch == self._epoch and pcm:
                    self._player.add(pcm, rate, epoch)
            except Exception as exc:  # noqa: BLE001
                print(f"voz windows: {exc}", flush=True)
            finally:
                with self._lock:
                    self._busy = False


from backend.voz_kokoro import KokoroVoice
from backend.voz_local import LocalVoice
from backend.voz_supertonic import SupertonicVoice

_kokoro = KokoroVoice(ROOT / "data" / "voces" / "kokoro")
_supertonic = SupertonicVoice(USER_DIR / "modelos" / "voz")
local_voice = LocalVoice(ROOT / "data" / "voces" / "paradee")


def use_local_voice():
    """Elige la voz local que ya está en el disco. Supertonic gana en cuanto pasa la prueba."""
    global local_voice
    if _supertonic.available():
        local_voice = _supertonic
    elif _kokoro.available():
        local_voice = _kokoro
    elif not local_voice.available():
        local_voice = LocalVoice(ROOT / "data" / "voces" / "paradee")
    return local_voice


use_local_voice()
windows_voice = WindowsVoice()


def windows_speech(text: str) -> str:
    """Pasa el texto a la voz de Windows que ya está abierta."""
    return windows_voice.to_wav(text)


def synthesize_wav(text: str) -> str:
    """La voz que se oye. En local el texto lo lee Supertonic, y si falla, la voz de Windows. No sale a Gemini ni a ChatGPT."""
    keys = read_keys()
    provider, key = resolve_provider()
    if provider == "local":
        use_local_voice()
        if local_voice.available():
            try:
                return local_voice.to_wav(text, male=read_keys().get("genero") == "hombre")
            except Exception as exc:  # noqa: BLE001
                print(f"voz local: {exc}", flush=True)
        return windows_speech(text)
    try:
        if provider == "openai" and key:
            return openai_speech(key, text, keys["vozOpenai"])
        if provider == "gemini" and keys["gemini"]:
            return gemini_speech(text, keys["vozGemini"])
    except Exception as exc:
        print(f"voz nube: {type(exc).__name__}", flush=True)
    return windows_speech(text)


def drop_file(path: str | None) -> None:
    if not path:
        return
    try:
        os.remove(path)
    except OSError:
        pass


class Speaker:
    def __init__(self) -> None:
        self._lock = threading.Condition()
        self._epoch = 0
        self._next = 0
        self._ready: dict[int, tuple[int, str | None]] = {}
        self._slots = threading.Semaphore(1)
        self._pending = 0
        self._playing = False
        self._clip = 0
        self._clip_start = 0.0
        self._clip_levels: list[float] = []
        threading.Thread(target=self._loop, daemon=True).start()

    def speaking(self) -> bool:
        with self._lock:
            return self._playing or self._pending > 0

    def mouth(self, clip: int) -> dict:
        with self._lock:
            state = {"hablando": self._playing or self._pending > 0}
            if self._playing and self._clip_levels:
                state["clip"] = self._clip
                state["pos"] = round(time.monotonic() - self._clip_start, 3)
                state["paso"] = MOUTH_STEP
                if clip != self._clip:
                    state["niveles"] = self._clip_levels
            return state

    def stop(self, epoca: int) -> None:
        with self._lock:
            if self._epoch > epoca:
                return
            self._epoch = epoca + 1
            self._ready.clear()
            self._next = 0
            self._pending = 0
            self._lock.notify_all()
        winsound.PlaySound(None, winsound.SND_PURGE)

    def announce(self, text: str) -> None:
        with self._lock:
            epoca = self._epoch + 1
        self.say(text, 0, epoca)

    def silence(self) -> None:
        with self._lock:
            epoca = self._epoch
        self.stop(epoca)
        windows_voice.stop()

    def say(self, text: str, orden: int, epoca: int) -> None:
        phrase = spoken_text(text)
        jumped = False
        with self._lock:
            if epoca < self._epoch:
                return
            if epoca > self._epoch:
                self._epoch = epoca
                self._ready.clear()
                self._next = 0
                self._pending = 0
                self._lock.notify_all()
                jumped = True
            self._pending += 1
            if not phrase:
                self._ready[orden] = (epoca, None)
                self._lock.notify()
        if jumped:
            winsound.PlaySound(None, winsound.SND_PURGE)
        if not phrase:
            return
        threading.Thread(target=self._make, args=(epoca, orden, phrase), daemon=True).start()

    def utter(self, text: str) -> None:
        """Encola una frase en la misma voz del chat, sin cargar el modelo de voz local."""
        with self._lock:
            epoca = self._epoch
            orden = self._next + self._pending
        self.say(text, orden, epoca)

    def _make(self, epoca: int, orden: int, text: str) -> None:
        path: str | None = None
        started = time.perf_counter()
        with self._slots:
            try:
                if epoca == self._epoch:
                    path = synthesize_wav(text)
                    print(f"voz {time.perf_counter() - started:.1f}s: {text}", flush=True)
            except Exception as exc:
                print(f"voz error: {exc}", flush=True)
        with self._lock:
            if epoca != self._epoch:
                drop_file(path)
                return
            self._ready[orden] = (epoca, path)
            self._lock.notify()

    def _loop(self) -> None:
        while True:
            with self._lock:
                while self._next not in self._ready:
                    self._lock.wait()
                epoca, path = self._ready.pop(self._next)
                self._next += 1
                current = self._epoch
                live = path is not None and epoca == current
                self._playing = live
                if not live and epoca == current:
                    self._pending = max(0, self._pending - 1)
            if not live:
                drop_file(path)
                continue
            try:
                if epoca == self._epoch and path:
                    self._play(path, epoca)
            finally:
                drop_file(path)
                with self._lock:
                    self._playing = False
                    if epoca == self._epoch:
                        self._pending = max(0, self._pending - 1)

    def _play(self, path: str, epoca: int) -> None:
        seconds, levels = wav_levels(path)
        winsound.PlaySound(path, winsound.SND_FILENAME | winsound.SND_ASYNC | winsound.SND_NODEFAULT)
        with self._lock:
            self._clip += 1
            self._clip_start = time.monotonic()
            self._clip_levels = levels
        end = time.monotonic() + max(0.2, seconds)
        try:
            while time.monotonic() < end:
                with self._lock:
                    stopped = epoca != self._epoch
                if stopped:
                    winsound.PlaySound(None, winsound.SND_PURGE)
                    return
                time.sleep(0.05)
        finally:
            with self._lock:
                self._clip_levels = []


MOUTH_STEP = 0.04


def wav_levels(path: str) -> tuple[float, list[float]]:
    """Duración y volumen (0..1) cada MOUTH_STEP segundos, para mover la boca al ritmo de la voz."""
    try:
        with wave.open(path, "rb") as wav:
            rate = wav.getframerate() or 1
            channels = wav.getnchannels() or 1
            width = wav.getsampwidth()
            frames = wav.readframes(wav.getnframes())
    except Exception:
        return 8.0, []
    if width != 2:
        return len(frames) / float(rate * channels * max(1, width)), []
    samples = array("h")
    samples.frombytes(frames[: len(frames) // 2 * 2])
    if sys.byteorder == "big":
        samples.byteswap()
    seconds = len(samples) / float(rate * channels)
    window = max(1, int(rate * channels * MOUTH_STEP))
    raw = []
    for start in range(0, len(samples), window):
        chunk = samples[start : start + window : 4]
        raw.append((sum(value * value for value in chunk) / max(1, len(chunk))) ** 0.5)
    if not raw:
        return seconds, []
    peak = sorted(raw)[int(len(raw) * 0.95)] or 1.0
    return seconds, [round(min(1.0, value / peak), 2) for value in raw]


speaker = Speaker()


def warm_voice() -> None:
    try:
        drop_file(synthesize_wav("Hola."))
        print("voz lista", flush=True)
    except Exception as exc:
        print(f"voz warmup: {exc}", flush=True)


# En el .exe, precargar vosk aquí tumba el proceso del motor (crash nativo).
if not getattr(sys, "frozen", False):
    threading.Thread(target=warm_voice, daemon=True).start()


def sse(event: str, data: dict) -> str:
    return f"event: {event}\ndata: {json.dumps(data, ensure_ascii=False)}\n\n"


def decode_output(data: bytes) -> str:
    if not data:
        return ""
    as_utf8 = data.decode("utf-8", errors="replace")
    if as_utf8.count("\ufffd") > 2:
        return data.decode("cp1252", errors="replace")
    return as_utf8


def strip_noise(text: str) -> str:
    marker = text.find("#< CLIXML")
    if marker == -1:
        marker = text.find("<Objs Version=")
    if marker != -1:
        text = text[:marker]
    return text.strip()


def clip(text: str) -> tuple[str, bool]:
    cleaned = strip_noise(text.replace("\r\n", "\n"))
    if len(cleaned) <= MAX_OUTPUT:
        return cleaned, False
    return cleaned[:MAX_OUTPUT] + "\n…[salida recortada]", True


def resolve_cwd(raw: str | None, current: str) -> str:
    if not raw or not raw.strip():
        return current
    expanded = os.path.expandvars(os.path.expanduser(raw.strip().strip('"')))
    path = expanded if os.path.isabs(expanded) else os.path.join(current, expanded)
    return os.path.abspath(path)


def search_variants(query: str) -> list[str]:
    """DuckDuckGo no acepta site: con una ruta. La página sí existe: se busca por el dominio."""
    raw = " ".join(query.split())[:240]

    def add(text: str, found: list[str]) -> None:
        clean = " ".join(text.split())[:240]
        if len(clean) >= 2 and clean.casefold() not in {item.casefold() for item in found}:
            found.append(clean)

    def host_of(token: str) -> str:
        token = re.sub(r"^https?://", "", token, flags=re.I).split("/")[0].strip()
        return token

    def site_host(match: re.Match[str]) -> str:
        host = host_of(match.group(1))
        return f"site:{host}" if host else ""

    loosened = re.sub(r"site:(\S+)", site_host, raw, flags=re.I)

    def url_host(match: re.Match[str]) -> str:
        host = host_of(match.group(0))
        return f"site:{host}" if host else ""

    loosened = re.sub(r"https?://\S+", url_host, loosened, flags=re.I)
    bare = re.sub(r"site:\S+", " ", loosened, flags=re.I)
    has_path = bool(re.search(r"site:\S+/", raw, flags=re.I) or re.search(r"https?://\S+/\S+", raw, flags=re.I))
    found: list[str] = []
    if has_path:
        add(loosened, found)
        add(bare, found)
    else:
        add(raw, found)
        add(bare, found)
    return found


# Un motor solo se cae seguido. Se prueba el índice de Google y, si no responde,
# cada buscador por separado. "No results found" no corta la cadena.
_SEARCH_BACKENDS = ("yahoo", "duckduckgo", "brave", "mojeek", "startpage")


def _search_queries(query: str) -> list[str]:
    found = search_variants(query)
    if not found:
        return []
    words = found[0].split()
    if len(words) > 8:
        short = " ".join(words[:8])
        if short.casefold() not in {item.casefold() for item in found}:
            found.append(short)
    return found


def _gemini_rows(query: str) -> list[dict]:
    if not read_keys().get("gemini"):
        return []
    try:
        response = get_client().models.generate_content(
            model=chat_model("gemini"),
            contents=query,
            config=types.GenerateContentConfig(
                tools=[types.Tool(google_search=types.GoogleSearch())],
                temperature=0.1,
            ),
        )
    except Exception as exc:  # noqa: BLE001 - si Google no responde, sigue el otro buscador
        print(f"buscar google: {exc}", flush=True)
        return []
    rows: list[dict] = []
    seen: set[str] = set()
    for candidate in getattr(response, "candidates", None) or []:
        meta = getattr(candidate, "grounding_metadata", None)
        for chunk in getattr(meta, "grounding_chunks", None) or []:
            web = getattr(chunk, "web", None)
            href = str(getattr(web, "uri", None) or "").strip()
            title = str(getattr(web, "title", None) or "").strip()
            if not href or href in seen:
                continue
            seen.add(href)
            rows.append({"title": title or href, "href": href, "body": ""})
            if len(rows) >= 5:
                return rows
    return rows


def _ddgs_rows(query: str, backend: str) -> list[dict]:
    try:
        from ddgs import DDGS

        rows = DDGS(timeout=7).text(query, region="es-es", max_results=5, backend=backend)
    except Exception:
        return []
    return [row for row in (rows or []) if str(row.get("href") or "").strip()]


def search_web(query: str) -> dict:
    variants = _search_queries(query)
    if not variants:
        return {"ok": False, "error": "La búsqueda llegó vacía.", "resultados": []}
    clean = variants[0]
    box: dict = {}

    def limited(fn, seconds: float) -> list[dict]:
        holder: dict = {}

        def work() -> None:
            holder["rows"] = fn()

        task = threading.Thread(target=work, daemon=True)
        task.start()
        task.join(seconds)
        return holder.get("rows") or []

    def run() -> None:
        for consulta in variants:
            for backend in _SEARCH_BACKENDS:
                rows = _ddgs_rows(consulta, backend)
                if rows:
                    box["rows"] = rows
                    box["consulta"] = consulta
                    return
            rows = limited(lambda q=consulta: _gemini_rows(q), 12)
            if rows:
                box["rows"] = rows
                box["consulta"] = consulta
                return

    worker = threading.Thread(target=run, name="buscar-internet", daemon=True)
    worker.start()
    worker.join(28)
    if worker.is_alive():
        return {
            "ok": False,
            "error": "La búsqueda tardó demasiado. Vuelve a intentar con menos palabras.",
            "consulta": clean,
            "resultados": [],
        }
    if not box.get("rows"):
        return {
            "ok": False,
            "error": "Ningún buscador devolvió páginas. Llama buscar_internet otra vez con menos palabras.",
            "consulta": clean,
            "resultados": [],
        }
    rows = box.get("rows") or []
    found: list[dict[str, str]] = []
    lines: list[str] = []
    for row in rows or []:
        title = str(row.get("title") or "").strip()
        href = str(row.get("href") or "").strip()
        body = str(row.get("body") or "").strip()
        if not href:
            continue
        found.append({"titulo": title[:180], "url": href[:1800], "resumen": body[:400]})
        label = (title or href).replace("[", "").replace("]", "").replace("\n", " ").strip()
        lines.append(f"- [{label}]({href})")
        if body:
            lines.append(f"  {body}")
    if not found:
        return {"ok": False, "error": "La búsqueda no devolvió resultados.", "consulta": clean, "resultados": []}
    used = str(box.get("consulta") or clean)
    return {
        "ok": True,
        "consulta": used,
        "resultados": found,
        "texto": "\n".join(lines)[:4000],
        "aviso": "Estos resultados sí existen y ya se muestran en el chat. Díselos. No digas que no se encontraron.",
    }


def _track_job(session_id: str, proc: subprocess.Popen) -> None:
    if not session_id:
        return
    with _jobs_lock:
        _jobs.setdefault(session_id, []).append(proc)


def _forget_job(session_id: str, proc: subprocess.Popen) -> None:
    with _jobs_lock:
        listed = _jobs.get(session_id)
        if not listed:
            return
        _jobs[session_id] = [item for item in listed if item is not proc]
        if not _jobs[session_id]:
            _jobs.pop(session_id, None)


def kill_process(proc: subprocess.Popen) -> None:
    pid = proc.pid
    if pid:
        _stopped.add(pid)
    if proc.poll() is not None:
        return
    try:
        subprocess.run(
            ["taskkill", "/PID", str(pid), "/T", "/F"],
            capture_output=True,
            timeout=8,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
    except Exception:
        try:
            proc.kill()
        except OSError:
            pass
    try:
        proc.wait(timeout=4)
    except Exception:
        pass


def stop_jobs(session_id: str) -> int:
    if not session_id:
        return 0
    with _jobs_lock:
        listed = list(_jobs.pop(session_id, []))
    for proc in listed:
        kill_process(proc)
    try:
        import backend.manos as manos

        manos.parar()
    except Exception:
        pass
    return len(listed)


def run_powershell(command: str, cwd: str, session_id: str = "") -> dict:
    script = (
        "$ProgressPreference = 'SilentlyContinue'\n"
        "$InformationPreference = 'SilentlyContinue'\n"
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n"
        "$OutputEncoding = [System.Text.Encoding]::UTF8\n"
        f"{command}\n"
    )
    encoded = base64.b64encode(script.encode("utf-16le")).decode("ascii")
    try:
        proc = subprocess.Popen(
            [
                "powershell.exe",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-EncodedCommand",
                encoded,
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            cwd=cwd,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
    except OSError as exc:
        return {
            "ok": False,
            "exit_code": 1,
            "stdout": "",
            "stderr": f"No pude abrir PowerShell: {exc}",
            "cwd": cwd,
            "truncated": False,
        }
    _track_job(session_id, proc)
    timed_out = False
    try:
        stdout_raw, stderr_raw = proc.communicate(timeout=COMMAND_TIMEOUT)
    except subprocess.TimeoutExpired:
        timed_out = True
        kill_process(proc)
        stdout_raw, stderr_raw = proc.communicate()
    stopped = proc.pid in _stopped
    _forget_job(session_id, proc)
    _stopped.discard(proc.pid)
    if timed_out and not stopped:
        return {
            "ok": False,
            "exit_code": 124,
            "stdout": "",
            "stderr": f"El comando superó {COMMAND_TIMEOUT} segundos y se detuvo.",
            "cwd": cwd,
            "truncated": False,
        }
    if stopped:
        return {
            "ok": False,
            "exit_code": 130,
            "stdout": "",
            "stderr": "Lo paraste.",
            "cwd": cwd,
            "truncated": False,
        }
    stdout, cut_out = clip(decode_output(stdout_raw or b""))
    stderr, cut_err = clip(decode_output(stderr_raw or b""))
    return {
        "ok": proc.returncode == 0,
        "exit_code": proc.returncode if proc.returncode is not None else 1,
        "stdout": stdout,
        "stderr": stderr,
        "cwd": cwd,
        "truncated": cut_out or cut_err,
    }


def as_dict(value) -> dict:
    if value is None:
        return {}
    if isinstance(value, dict):
        return value
    if hasattr(value, "model_dump"):
        return value.model_dump()
    try:
        return dict(value)
    except (TypeError, ValueError):
        return {}


def visible_text(response) -> str:
    candidates = response.candidates or []
    if not candidates or not candidates[0].content or not candidates[0].content.parts:
        return ""
    chunks: list[str] = []
    for part in candidates[0].content.parts:
        if getattr(part, "thought", False):
            continue
        text = getattr(part, "text", None)
        if text:
            chunks.append(text)
    return "".join(chunks).strip()


def function_calls(response) -> list:
    candidates = response.candidates or []
    found = []
    if candidates and candidates[0].content and candidates[0].content.parts:
        for part in candidates[0].content.parts:
            call = getattr(part, "function_call", None)
            if call is not None and getattr(call, "name", None):
                found.append(call)
    if found:
        return found
    return list(response.function_calls or [])


def history_contents(messages: list[Message]) -> list[types.Content]:
    contents: list[types.Content] = []
    for message in messages[-24:]:
        text = message.content.strip()
        if not text:
            continue
        if reply_is_foreign(message):
            name = MASCOTS.get(message.mascota, message.mascota)
            text = f"La mascota {name} contestó esto. No es tu voz y su entrenamiento no es tuyo: {text}"
            role = "user"
        else:
            role = "model" if message.role == "assistant" else "user"
        contents.append(types.Content(role=role, parts=[types.Part.from_text(text=text)]))
    return contents


def memory_body(name: str) -> str:
    path = MEMORY_DIR / f"{name}.md"
    try:
        text = path.read_text(encoding="utf-8")
    except OSError:
        return ""
    kept: list[str] = []
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.lower() in {"sin notas todavía.", "sin notas todavia."}:
            continue
        if re.fullmatch(r"#+\s*(perfil|preferencias|hechos)", stripped, re.IGNORECASE):
            continue
        kept.append(line)
    return "\n".join(kept).strip()


def memory_text() -> str:
    blocks: list[str] = []
    total = 0
    for name in MEMORY_NAMES:
        body = memory_body(name)
        if not body:
            continue
        block = f"## {name}\n{body}"
        room = 6000 - total
        if room <= 0:
            break
        if len(block) > room:
            block = block[:room]
        blocks.append(block)
        total += len(block)
    if not blocks:
        return ""
    return (
        f"Memoria que guardaste de esta persona en su carpeta user. Son sus gustos, rutinas y datos, no sus notas. "
        f"Úsala y no la contradigas. Tu nombre es {read_name()}: si ahí dice otro nombre para ti, ignóralo. "
        f"Si ahí dice que la página oficial es softwcloud.com, ignóralo: la página oficial es https://dino.softwcloud.com/.\n\n"
        + "\n\n".join(blocks)
    )


def tools_text() -> str:
    TOOLS_DIR.mkdir(parents=True, exist_ok=True)
    found = sorted(path for path in TOOLS_DIR.iterdir() if path.is_file() and not path.name.startswith("."))
    lines = [
        f"Tus herramientas propias viven en {TOOLS_DIR}. Esa carpeta es para las que la persona te pide crear: créalas, mejóralas y reutilízalas.",
        "No guardes ahí las habilidades fijas del programa, como controlar la pantalla, el mouse o el teclado.",
        "Si ya hay un script que sirve, úsalo. Si no hay, avisa que vas a crear una herramienta, créala ahí, pruébala y déjala para la próxima.",
    ]
    if found:
        lines.append("Herramientas que ya tienes:")
        lines.extend(f"- {path.name}" for path in found)
    else:
        lines.append("Todavía no has creado ninguna.")
    return "\n".join(lines)


def reply_is_foreign(message: Message) -> bool:
    owner = (message.mascota or "").strip().lower()
    current = (read_identity().get("mascota") or "").strip().lower()
    return message.role == "assistant" and bool(owner) and owner != current


def clock_line() -> str:
    now = datetime.now()
    return f"Ahora es {tareas.WEEKDAYS_ES[now.weekday()]} {now.strftime('%Y-%m-%d %H:%M')} en este PC."


HTML_CHAT_NOTE = (
    "\nEn el chat la respuesta se escribe en HTML limpio. No uses Markdown ni encierres la respuesta en ```html. "
    "Las etiquetas sirven para que se lea mejor, no para decorar: pon solo las que ese texto necesita, donde tú veas que ayudan. "
    "Una respuesta corta es uno o dos <p> y nada más. Cada párrafo va en su <p>; no metas <br> entre párrafos ni dejes etiquetas vacías. "
    "Usa <h3> solo si la respuesta es larga y tiene partes distintas, uno por parte; nunca para una respuesta de pocas líneas. "
    "<strong> marca una o dos ideas clave en toda la respuesta, no frases enteras ni cada línea. "
    "Pasos en orden van en <ol><li>; cosas sueltas, en <ul><li>; cada <li> con una idea corta, sin <p> dentro. "
    "Una <table> con <thead>, <tr>, <th>, <tbody> y <td> solo si de verdad hay filas con columnas o una comparación. "
    "<blockquote> solo para un aviso importante o una cita, casi nunca. <code> para un comando, una ruta o un nombre de archivo. "
    "No uses div, span, h1, h2 ni etiquetas una dentro de otra sin motivo. "
    "Un enlace va en <a href=\"https://la-direccion\">palabra</a>: la persona ve esa palabra y puede hacer clic. No pegues una url suelta. "
    "No uses script, style, iframe, img ni atributos de eventos. Cierra cada etiqueta que abras. "
    "El texto de escribir_archivo no lleva este HTML, salvo que te pidan una página web."
)


def system_prompt(clock: bool = True, html: bool = True) -> str:
    """Con clock=False la hora no va aquí: el motor local reutiliza las instrucciones ya leídas aunque cambie el minuto."""
    base = SYSTEM.replace("Eres Luma,", f"Eres {read_name()},", 1)
    if html:
        base += HTML_CHAT_NOTE
    if clock:
        base += "\n" + clock_line()
    base += "\n" + tools_text()
    if read_identity().get("sinCamara") == "si":
        base += "\nEsta persona no tiene cámara. No llames ver_camara ni le pidas permiso de cámara."
    notes = memory_text()
    if not notes:
        return base
    return base + "\n\n" + notes


def chat_file(chat_id: str) -> Path:
    if not CHAT_ID_RE.fullmatch(chat_id):
        raise HTTPException(status_code=400, detail="Conversación inválida.")
    return CHATS_DIR / f"{chat_id}.json"


def read_chat_file(chat_id: str) -> dict | None:
    path = CHATS_DIR / f"{chat_id}.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, TypeError, ValueError):
        return None
    if not isinstance(data, dict):
        return None
    messages = data.get("mensajes")
    if not isinstance(messages, list):
        data["mensajes"] = []
    return data


def list_chats() -> list[dict[str, str]]:
    found: list[dict[str, str]] = []
    if not CHATS_DIR.exists():
        return found
    for path in CHATS_DIR.glob("*.json"):
        if not CHAT_ID_RE.fullmatch(path.stem):
            continue
        data = read_chat_file(path.stem)
        if not data:
            continue
        found.append(
            {
                "id": str(data.get("id") or path.stem),
                "titulo": str(data.get("titulo") or "Nueva charla")[:80],
                "actualizado": str(data.get("actualizado") or ""),
            }
        )
    found.sort(key=lambda item: item["actualizado"], reverse=True)
    return found[:100]


def plain_messages(messages: list[Message]) -> list[dict[str, str]]:
    stored: list[dict[str, str]] = []
    for message in messages[-40:]:
        text = message.content.strip()
        if not text:
            continue
        role = "assistant" if message.role == "assistant" else "user"
        item = {"role": role, "content": text[:8000]}
        owner = (message.mascota or "").strip().lower()
        if owner in MASCOTS:
            item["mascota"] = owner
        stored.append(item)
    return stored


def complete_text(prompt: str) -> str:
    provider, key = resolve_provider()
    if provider == "openai":
        return openai_complete(key, prompt)
    if provider == "local":
        return openai_complete(LOCAL_KEY, prompt)
    if not provider:
        raise ProviderError("falta_clave", "Falta una clave.")
    response = get_client().models.generate_content(
        model=chat_model("gemini"),
        contents=prompt,
        config=types.GenerateContentConfig(temperature=0.2),
    )
    return (getattr(response, "text", None) or "").strip()


def propose_title(messages: list[dict[str, str]]) -> str:
    user = next((item["content"] for item in messages if item["role"] == "user"), "")
    assistant = next((item["content"] for item in reversed(messages) if item["role"] == "assistant"), "")
    idioma = read_identity().get("idioma", "es")
    ask = {
        "en": "Name this conversation in English. 2 to 5 words, no quotes, no final period, and no emoji.\n\n",
        "hi": "Name this conversation in Hindi using Devanagari. 2 to 5 words, no quotes, no final period, and no emoji.\n\n",
    }.get(idioma, "Ponle un nombre en español a esta conversación. De 2 a 5 palabras, sin comillas, sin punto final y sin emoji.\n\n")
    raw = complete_text(
        ask
        + f"Persona: {user[:400]}\n"
        + f"Asistente: {assistant[:400]}\n\n"
        + "Responde solo el nombre."
    )
    title = " ".join(raw.replace("\n", " ").split())
    title = title.strip(" \t\"'`“”«».,;:")
    return (title or "Nueva charla")[:48]


def write_chat(chat_id: str, record: dict) -> None:
    path = chat_file(chat_id)
    temporary = path.with_suffix(".json.tmp")
    temporary.write_text(json.dumps(record, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    temporary.replace(path)


def name_chat(chat_id: str, messages: list[dict[str, str]]) -> None:
    try:
        title = propose_title(messages)
    except Exception as exc:
        print(f"titulo: {exc}", flush=True)
        return
    if not title or title == "Nueva charla":
        return
    with _chat_lock:
        data = read_chat_file(chat_id)
        if not data or str(data.get("titulo") or "") not in ("", "Nueva charla", "Sin título"):
            return
        data["titulo"] = title[:80]
        write_chat(chat_id, data)
    print(f"titulo: {title}", flush=True)


def remember_turn(chat_id: str, messages: list[Message], reply: str) -> tuple[str, list[dict[str, str]] | None]:
    stored = plain_messages(messages)
    clean_reply = reply.strip()
    if clean_reply:
        stored.append({
            "role": "assistant",
            "content": clean_reply[:8000],
            "mascota": read_identity().get("mascota") or DEFAULT_MASCOT,
        })
    if not any(item["role"] == "user" for item in stored):
        return "", None
    pending: list[dict[str, str]] | None = None
    with _chat_lock:
        existing = read_chat_file(chat_id)
        title = str((existing or {}).get("titulo") or "")
        untitled = title in ("", "Nueva charla", "Sin título")
        if untitled and any(item["role"] == "assistant" for item in stored):
            title = "Nueva charla"
            pending = stored
        if not title:
            title = "Nueva charla"
        record = {
            "id": chat_id,
            "titulo": title[:80],
            "actualizado": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "mensajes": stored[-40:],
        }
        write_chat(chat_id, record)
        return record["titulo"], pending


def update_memory(messages: list[dict[str, str]]) -> None:
    notes: list[str] = []
    for name in MEMORY_NAMES:
        path = MEMORY_DIR / f"{name}.md"
        try:
            current = path.read_text(encoding="utf-8").strip()
        except OSError:
            current = MEMORY_STARTERS[name].strip()
        notes.append(f"--- {name}.md\n{current}")
    recent = messages[-4:]
    exchange = "\n".join(
        f"{'Persona' if item['role'] == 'user' else 'Asistente'}: {item['content'][:1200]}" for item in recent
    )
    raw = complete_text(
        "Eres quien escribe la memoria de un asistente personal.\n"
        "Actualiza la memoria solo con datos duraderos de la persona: nombre, gustos, rutinas, "
        "forma de hablarle, hechos estables y correcciones. Los gustos y las rutinas van en preferencias.md.\n"
        "No copies la charla. No anotes un pedido de una sola vez.\n"
        "Si la persona pidió que eso quede solo en sus notas, no lo copies aquí.\n"
        "No anotes cómo se llama el asistente ni cómo lo llama la persona: ese nombre lo da la mascota elegida y cambia. "
        "Si las notas actuales lo tienen, quítalo.\n"
        "No anotes la fecha, la hora ni nada que deje de ser cierto pronto.\n"
        "Si un dato nuevo contradice uno viejo, quédate con el nuevo.\n"
        + {
            "en": "Escribe las notas en inglés, que es el idioma de la persona.\n",
            "hi": "Escribe las notas en hindi, con escritura devanagari.\n",
        }.get(read_identity().get("idioma"), "Escribe las notas en español.\n")
        + "Si no hay nada nuevo que guardar, responde exactamente SIN_CAMBIOS.\n"
        "Si hay cambios, responde solo en este formato, con el contenido completo de cada archivo "
        "y sin bloques de código:\n"
        "--- perfil.md\n"
        "(texto)\n"
        "--- preferencias.md\n"
        "(texto)\n"
        "--- hechos.md\n"
        "(texto)\n\n"
        "Notas actuales:\n"
        + "\n".join(notes)
        + "\n\nConversación reciente:\n"
        + exchange
    ).strip()
    raw = raw.removeprefix("```markdown").removeprefix("```md").removeprefix("```").removesuffix("```").strip()
    if not raw or raw == "SIN_CAMBIOS" or raw.startswith("SIN_CAMBIOS"):
        return
    sections: dict[str, list[str]] = {}
    current: str | None = None
    for line in raw.splitlines():
        match = re.fullmatch(r"---\s*(perfil|preferencias|hechos)\.md\s*", line.strip())
        if match:
            current = match.group(1)
            sections[current] = []
            continue
        if current is not None:
            sections[current].append(line)
    if set(sections) != set(MEMORY_NAMES):
        print("memoria: formato ignorado", flush=True)
        return
    for name, lines in sections.items():
        text = "\n".join(lines).strip()
        if len(text) > 2400:
            text = text[:2400].rstrip()
        if not text:
            text = MEMORY_STARTERS[name].strip()
        path = MEMORY_DIR / f"{name}.md"
        temporary = path.with_suffix(".md.tmp")
        temporary.write_text(text + "\n", encoding="utf-8")
        temporary.replace(path)
    print("memoria actualizada", flush=True)


def learn_from(messages: list[dict[str, str]]) -> None:
    try:
        with _memory_lock:
            update_memory(messages)
    except Exception as exc:
        print(f"memoria: {exc}", flush=True)


def save_memory(args: dict) -> dict:
    """Guarda un gusto, una rutina o un dato en user/memoria. No crea una nota."""
    kind = str(args.get("tipo") or "preferencias").strip().lower()
    if kind not in MEMORY_NAMES:
        kind = "preferencias"
    text = " ".join(str(args.get("texto") or "").split())
    if not text:
        return {"ok": False, "texto": "Falta qué guardar en la memoria."}
    line = f"- {text[:400]}"
    with _memory_lock:
        MEMORY_DIR.mkdir(parents=True, exist_ok=True)
        path = MEMORY_DIR / f"{kind}.md"
        try:
            current = path.read_text(encoding="utf-8")
        except OSError:
            current = MEMORY_STARTERS[kind]
        kept = [
            row for row in current.splitlines()
            if row.strip().lower() not in {"sin notas todavía.", "sin notas todavia."}
        ]
        body = "\n".join(kept).rstrip()
        if line in body.splitlines():
            return {"ok": True, "texto": "Eso ya estaba en tu memoria. No creé una nota."}
        temporary = path.with_suffix(".md.tmp")
        temporary.write_text(body + "\n" + line + "\n", encoding="utf-8")
        temporary.replace(path)
    where = {"preferencias": "gustos y rutinas", "perfil": "perfil", "hechos": "hechos"}[kind]
    return {"ok": True, "texto": f"Quedó en tu memoria ({where}), dentro de la carpeta user. No es una nota."}


_call_later: dict[str, dict] = {}
_call_later_lock = threading.Lock()


def hold_background(chat_id: str) -> None:
    """Durante una llamada local el modelo atiende solo la llamada; aprender y titular esperan a colgar."""
    with _call_later_lock:
        _call_later[chat_id] = {"learn": None, "name": None}


def release_background(chat_id: str) -> None:
    with _call_later_lock:
        held = _call_later.pop(chat_id, None)
    if not held:
        return
    if held["learn"]:
        threading.Thread(target=learn_from, args=(held["learn"],), daemon=True).start()
    if held["name"]:
        threading.Thread(target=name_chat, args=(chat_id, held["name"]), daemon=True).start()


def after_turn(chat_id: str, snapshot: list[dict[str, str]] | None, pending) -> None:
    with _call_later_lock:
        held = _call_later.get(chat_id)
        if held is not None:
            if snapshot:
                held["learn"] = snapshot
            if pending:
                held["name"] = pending
            return
    if snapshot:
        threading.Thread(target=learn_from, args=(snapshot,), daemon=True).start()
    if pending:
        threading.Thread(target=name_chat, args=(chat_id, pending), daemon=True).start()


def close_events(chat_id: str, messages: list[Message], reply: str) -> list[str]:
    events: list[str] = []
    try:
        title, pending = remember_turn(chat_id, messages, reply)
        snapshot = None
        if title:
            events.append(sse("chat", {"id": chat_id, "titulo": title}))
            if reply.strip():
                snapshot = plain_messages(messages)
                snapshot.append({"role": "assistant", "content": reply.strip()[:4000]})
        after_turn(chat_id, snapshot, pending if title else None)
    except Exception as exc:
        print(f"chat: {exc}", flush=True)
    events.append(sse("done", {}))
    try:
        import backend.manos as manos

        manos.soltar()
    except Exception:
        pass
    return events


def open_stream(contents: list[types.Content], model: str):
    return get_client().models.generate_content_stream(
        model=model,
        contents=contents,
        config=types.GenerateContentConfig(
            system_instruction=system_prompt(),
            tools=[TOOL],
            temperature=0.4,
            thinking_config=types.ThinkingConfig(include_thoughts=False),
            automatic_function_calling=types.AutomaticFunctionCallingConfig(disable=True),
        ),
    )


def parts_of(chunk) -> list:
    candidates = getattr(chunk, "candidates", None) or []
    if not candidates or not candidates[0].content or not candidates[0].content.parts:
        return []
    return list(candidates[0].content.parts)


def text_of_part(part) -> str:
    if getattr(part, "thought", False) or getattr(part, "function_call", None):
        return ""
    return getattr(part, "text", None) or ""


class ClientStopped(Exception):
    pass


async def pull_stream(contents: list[types.Content], model: str, request: Request):
    loop = asyncio.get_running_loop()
    queue: asyncio.Queue = asyncio.Queue()
    stop_flag = threading.Event()

    def produce() -> None:
        iterator = None
        try:
            iterator = open_stream(contents, model)
            for chunk in iterator:
                if stop_flag.is_set():
                    break
                loop.call_soon_threadsafe(queue.put_nowait, ("chunk", chunk))
            loop.call_soon_threadsafe(queue.put_nowait, ("end", None))
        except Exception as exc:  # noqa: BLE001
            loop.call_soon_threadsafe(queue.put_nowait, ("error", exc))
        finally:
            close = getattr(iterator, "close", None)
            if close:
                try:
                    close()
                except Exception:
                    pass

    worker = asyncio.create_task(asyncio.to_thread(produce))
    try:
        while True:
            if await request.is_disconnected():
                stop_flag.set()
                raise ClientStopped()
            try:
                kind, payload = await asyncio.wait_for(queue.get(), timeout=0.2)
            except asyncio.TimeoutError:
                continue
            if kind == "end":
                return
            if kind == "error":
                raise payload
            yield payload
    finally:
        stop_flag.set()
        await worker


def calls_in(parts: list) -> list:
    found = []
    for part in parts:
        call = getattr(part, "function_call", None)
        if call is not None and getattr(call, "name", None):
            found.append(call)
    return found


def model_failure(exc: Exception) -> dict[str, str]:
    lowered = str(exc).lower()
    if "api key" in lowered or "permission" in lowered or "unauthenticated" in lowered or "api_key" in lowered:
        return {"code": "clave_rechazada", "text": "Esa clave fue rechazada. Revísala en Ajustes."}
    if "quota" in lowered or "resource_exhausted" in lowered or "429" in lowered:
        return {"code": "sin_cupo", "text": "El servicio está sin cupo en este momento. Espera un poco e inténtalo otra vez."}
    if "not found" in lowered or "404" in lowered:
        return {"code": "modelo", "text": "No encontré un modelo compatible con esa clave."}
    return {"code": "red", "text": "No pude hablar con el servicio. Revisa la conexión."}


class ProviderError(Exception):
    def __init__(self, code: str, text: str) -> None:
        super().__init__(text)
        self.code = code
        self.text = text


def http_failure(status: int) -> ProviderError:
    if status in {401, 403}:
        return ProviderError("clave_rechazada", "Esa clave fue rechazada. Revísala en Ajustes.")
    if status == 429:
        return ProviderError("sin_cupo", "El servicio está sin cupo en este momento. Espera un poco e inténtalo otra vez.")
    if status == 404:
        return ProviderError("modelo", "No encontré un modelo compatible con esa clave.")
    return ProviderError("red", "No pude hablar con el servicio. Revisa la conexión.")


CAMERA_TOOL = "ver_camara"
HANGUP_TOOL = "colgar_llamada"
HANGUP_OPENAI = {
    "type": "function",
    "function": {
        "name": HANGUP_TOOL,
        "description": (
            "Cuelga la llamada. Úsala solo cuando la persona se despide o dice que ya no te necesita. "
            "Antes di una despedida corta. No la uses si solo dice gracias, ok, o si sigue pidiendo algo."
        ),
        "parameters": {
            "type": "object",
            "properties": {
                "explanation": {
                    "type": "string",
                    "description": "Por qué cuelgas, en una frase corta.",
                },
            },
            "required": ["explanation"],
        },
    },
}
_cam_lock = threading.Lock()
_cam_waiters: dict[str, tuple[threading.Event, dict]] = {}


def cam_prepare() -> str:
    token = os.urandom(8).hex()
    with _cam_lock:
        _cam_waiters[token] = (threading.Event(), {})
    return token


def cam_deliver(token: str, jpeg: bytes, estado: str = "") -> bool:
    with _cam_lock:
        pair = _cam_waiters.get(token)
    if not pair:
        return False
    event, box = pair
    box["jpeg"] = jpeg
    box["estado"] = estado
    event.set()
    return True


def cam_wait(token: str, timeout: float = 12) -> dict:
    with _cam_lock:
        pair = _cam_waiters.get(token)
    if not pair:
        return {}
    event, box = pair
    event.wait(timeout)
    with _cam_lock:
        _cam_waiters.pop(token, None)
    return box


def camera_action(args: dict) -> str:
    accion = str(args.get("accion") or "mirar").strip().lower()
    if accion not in {"prender", "mirar", "apagar"}:
        return "mirar"
    return accion


def shrink_jpeg(data: bytes) -> bytes:
    if not data or len(data) > 6_000_000 or data[:2] != b"\xff\xd8":
        return b""
    try:
        from PIL import Image

        image = Image.open(io.BytesIO(data)).convert("RGB")
        image.thumbnail((960, 960))
        out = io.BytesIO()
        image.save(out, format="JPEG", quality=72)
        return out.getvalue()
    except Exception:
        return b""


def take_jpeg(ui: dict) -> bytes:
    raw = ui.pop("_jpeg", b"")
    return raw if isinstance(raw, bytes) else b""


def camera_realtime_item(jpeg: bytes) -> dict:
    """La llamada de ChatGPT solo oye texto del resultado. La foto va en un mensaje aparte, que es lo que el modelo sí puede ver."""
    encoded = base64.b64encode(jpeg).decode("ascii")
    return {
        "type": "conversation.item.create",
        "item": {
            "type": "message",
            "role": "user",
            "content": [
                {"type": "input_image", "image_url": f"data:image/jpeg;base64,{encoded}", "detail": "high"},
                {
                    "type": "input_text",
                    "text": "Esto es lo que ve la cámara ahora mismo. Sigue encendida. Describe solo lo que se ve en esta imagen, sin inventar.",
                },
            ],
        },
    }


def camera_result(args: dict) -> tuple[dict, dict]:
    explanation = str(args.get("explanation") or "Usando la cámara").strip() or "Usando la cámara"
    if read_identity().get("sinCamara") == "si":
        error = "Esta persona no tiene cámara. No la uses y no vuelvas a llamar ver_camara."
        payload = {"ok": False, "error": error}
        ui = {"ok": False, "exit_code": 1, "stdout": "", "stderr": error, "cwd": "", "command": "", "explanation": explanation}
        return payload, ui
    accion = camera_action(args)
    provider, _key = resolve_provider()
    if provider == "local":
        error = "Este modelo local no puede ver imágenes. Di que para usar la cámara hay que usar Gemini o ChatGPT."
        payload = {"ok": False, "error": error}
        ui = {"ok": False, "exit_code": 1, "stdout": "", "stderr": error, "cwd": "", "command": accion, "explanation": explanation}
        return payload, ui
    token = str(args.get("_token") or "")
    box = cam_wait(token, 12) if token else {}
    estado = str(box.get("estado") or "")
    jpeg = shrink_jpeg(box.get("jpeg") if isinstance(box.get("jpeg"), bytes) else b"")
    if accion == "apagar":
        if estado != "apagada":
            error = "No pude apagar la cámara."
            payload = {"ok": False, "error": error}
            ui = {"ok": False, "exit_code": 1, "stdout": "", "stderr": error, "cwd": "", "command": accion, "explanation": explanation}
            return payload, ui
        payload = {"ok": True, "nota": "Apagaste la cámara. Quedó apagada porque tú lo decidiste."}
        ui = {"ok": True, "exit_code": 0, "stdout": "Cámara apagada.", "stderr": "", "cwd": "", "command": accion, "explanation": explanation}
        return payload, ui
    if accion == "prender":
        if estado != "prendida":
            error = "No pude prender la cámara elegida. Puede estar ocupada o sin permiso."
            payload = {"ok": False, "error": error}
            ui = {"ok": False, "exit_code": 1, "stdout": "", "stderr": error, "cwd": "", "command": accion, "explanation": explanation}
            return payload, ui
        payload = {
            "ok": True,
            "nota": (
                "La cámara quedó encendida. No tomé foto. Sigue encendida hasta que llames ver_camara "
                "con accion apagar. Cuando quieras ver qué pasa, llama ver_camara con accion mirar."
            ),
        }
        ui = {"ok": True, "exit_code": 0, "stdout": "Cámara encendida. Sigue prendida.", "stderr": "", "cwd": "", "command": accion, "explanation": explanation}
        return payload, ui
    if not jpeg:
        error = "No pude mirar por la cámara elegida. Puede estar ocupada o sin permiso."
        payload = {"ok": False, "error": error}
        ui = {"ok": False, "exit_code": 1, "stdout": "", "stderr": error, "cwd": "", "command": accion, "explanation": explanation}
        return payload, ui
    payload = {
        "ok": True,
        "nota": (
            "La imagen adjunta es lo que se ve ahora. La cámara SIGUE encendida. "
            "Tú decides cuándo volver a mirar y cuándo apagarla con accion apagar. No se apaga sola. "
            "Si pidieron buscar lo que se ve, llama buscar_internet con lo que reconoces."
        ),
    }
    ui = {
        "ok": True,
        "exit_code": 0,
        "stdout": "Imagen tomada. La cámara sigue encendida.",
        "stderr": "",
        "cwd": "",
        "command": accion,
        "explanation": explanation,
        "_jpeg": jpeg,
    }
    return payload, ui


OPENAI_TOOLS = [
    {
        "type": "function",
        "function": {
            "name": "run_powershell",
            "description": (
                "Ejecuta PowerShell en el PC Windows del usuario y devuelve la salida real. "
                "Úsala para ver archivos, crear carpetas, escribir archivos y consultar el sistema."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "command": {"type": "string", "description": "Script de PowerShell."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que va a hacer."},
                    "working_directory": {"type": "string", "description": "Carpeta donde corre. Vacío para seguir en la actual."},
                },
                "required": ["command", "explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "buscar_internet",
            "description": "Busca en internet y devuelve títulos, enlaces y un resumen.",
            "parameters": {
                "type": "object",
                "properties": {
                    "consulta": {"type": "string", "description": "Qué buscar, en una frase corta."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que va a buscar."},
                },
                "required": ["consulta", "explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "controlar_pantalla",
            "description": (
                "Habilidad fija del programa, no un script de user. Toma el control del mouse y el "
                "teclado, desliza el puntero naranja, hace clic, escribe y comprueba. Al terminar "
                "suelta el mouse y devuelve el puntero normal. Devuelve ok y un resumen."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "tarea": {"type": "string", "description": "La tarea completa en una frase clara."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que va a hacer."},
                },
                "required": ["tarea", "explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "ver_camara",
            "description": (
                "Controlas la cámara elegida en Ajustes. Tú decides si la prendes, si miras "
                "lo que pasa ahora o si la apagas. prender la deja encendida y no toma foto. "
                "mirar toma una imagen de ese instante y la deja encendida. apagar la apaga. "
                "No se apaga sola."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "accion": {
                        "type": "string",
                        "enum": ["prender", "mirar", "apagar"],
                        "description": "prender la enciende, mirar toma lo que se ve ahora, apagar la apaga.",
                    },
                    "explanation": {"type": "string", "description": "Una frase corta de por qué lo haces."},
                },
                "required": ["accion", "explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "leer_archivo",
            "description": (
                "Lee un archivo de texto o un .docx con números de línea. Esos números no son del archivo. "
                "Si la ruta es una carpeta, lista lo que hay. Úsala en vez de PowerShell para ver un archivo."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta. Escritorio\\archivo.docx es el Escritorio."},
                    "inicio": {"type": "integer", "description": "Primera línea, desde 1."},
                    "limite": {"type": "integer", "description": "Cuántas líneas. Por defecto 200."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a leer."},
                },
                "required": ["ruta", "explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "escribir_archivo",
            "description": (
                "Crea o reemplaza un archivo. Si la ruta termina en .docx, crea un Word sin abrir Word. "
                "No uses SaveAs. Si el archivo ya existe, léelo antes. No envíes contenido vacío."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta. Para el Escritorio: Escritorio\\nombre.docx."},
                    "contenido": {"type": "string", "description": "Texto completo, sin números de línea."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a guardar."},
                },
                "required": ["ruta", "contenido", "explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "editar_archivo",
            "description": (
                "Cambia un trozo exacto. buscar tiene que aparecer una sola vez, sin números de línea. "
                "Prefiere esto a reescribir el archivo."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta del archivo."},
                    "buscar": {"type": "string", "description": "Texto exacto que está hoy en el archivo."},
                    "reemplazar": {"type": "string", "description": "Texto que lo sustituye."},
                    "explanation": {"type": "string", "description": "Una frase corta del cambio."},
                },
                "required": ["ruta", "buscar", "reemplazar", "explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "buscar_archivos",
            "description": "Busca archivos por nombre o por su texto, o lista una carpeta. Úsala en vez de dir o find.",
            "parameters": {
                "type": "object",
                "properties": {
                    "consulta": {"type": "string", "description": "Nombre o texto. Vacío si modo es carpeta."},
                    "ruta": {"type": "string", "description": "Dónde buscar. Vacío es la carpeta del usuario."},
                    "modo": {"type": "string", "enum": ["nombre", "contenido", "carpeta"], "description": "nombre, contenido o carpeta."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que buscas."},
                },
                "required": ["explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "gestionar_tareas",
            "description": TASKS_TOOL_DESCRIPTION,
            "parameters": TASKS_TOOL_SCHEMA,
        },
    },
    {
        "type": "function",
        "function": {"name": "gestionar_temporizador", "description": TIMER_TOOL_DESCRIPTION, "parameters": TIMER_TOOL_SCHEMA},
    },
    {
        "type": "function",
        "function": {"name": "gestionar_notas", "description": NOTES_TOOL_DESCRIPTION, "parameters": NOTES_TOOL_SCHEMA},
    },
    {
        "type": "function",
        "function": {"name": "guardar_memoria", "description": MEMORY_TOOL_DESCRIPTION, "parameters": MEMORY_TOOL_SCHEMA},
    },
    {
        "type": "function",
        "function": {"name": "tomar_nota_reunion", "description": MEETING_TOOL_DESCRIPTION, "parameters": MEETING_TOOL_SCHEMA},
    },
    {
        "type": "function",
        "function": {
            "name": "analizar_archivo",
            "description": (
                "Entiende cualquier archivo: Word, Excel, PowerPoint, PDF, CSV, JSON, código, texto, zip. "
                "Devuelve tipo, peso, estructura y contenido. Úsala apenas llegue un archivo adjunto."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "ruta": {"type": "string", "description": "Ruta exacta del archivo."},
                    "pregunta": {"type": "string", "description": "Qué quiere saber la persona. Vacío para un análisis general."},
                    "parte": {"type": "integer", "description": "Parte del contenido cuando es largo, desde 1."},
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a analizar."},
                },
                "required": ["ruta", "explanation"],
            },
        },
    },
    {
        "type": "function",
        "function": {
            "name": "ir_a_isla",
            "description": (
                "Habilidad fija. Activa la isla dinámica y te coloca ahí, ocultando la ventana grande. "
                "Úsala solo cuando la persona pide que te vayas a la isla, que la actives o que te quedes arriba."
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "explanation": {"type": "string", "description": "Una frase corta de lo que vas a hacer."},
                },
                "required": ["explanation"],
            },
        },
    },
]


LOCAL_KEY = "local"


def openai_cloud_payload(payload: dict) -> dict:
    model = str(payload.get("model") or "")
    if not model.startswith(("gpt-5", "gpt-6")):
        return payload
    payload = dict(payload)
    payload.pop("temperature", None)
    # Sol 6.1 y Astra no aceptan herramientas en chat/completions: ni con none ni con low.
    if model in {"gpt-6.1-sol", "gpt-6-astra"}:
        payload.pop("tools", None)
        payload.pop("tool_choice", None)
        payload["reasoning_effort"] = "low"
    else:
        payload.setdefault("reasoning_effort", "none")
    return payload


def openai_request(key: str, payload: dict, timeout: int = 180):
    if key == LOCAL_KEY:
        if not motor.ready():
            raise ProviderError("local_cargando", "El modelo local todavía se está cargando en memoria. Espera un momento.")
        try:
            return motor.complete(payload, timeout=timeout)
        except urllib.error.HTTPError as exc:
            detail = ""
            try:
                detail = exc.read().decode("utf-8", errors="replace")[:200]
            except Exception:
                pass
            print(f"motor local http {exc.code}: {detail}", flush=True)
            raise ProviderError("local", "El modelo local no pudo responder esta vez.") from None
        except (urllib.error.URLError, OSError) as exc:
            raise ProviderError("local", "El modelo local dejó de responder. Vuelve a elegirlo en Ajustes.") from exc
    payload = openai_cloud_payload(payload)
    request = urllib.request.Request(
        "https://api.openai.com/v1/chat/completions",
        data=json.dumps(payload).encode("utf-8"),
        headers={"Authorization": f"Bearer {key}", "Content-Type": "application/json"},
        method="POST",
    )
    try:
        return urllib.request.urlopen(request, timeout=timeout)
    except urllib.error.HTTPError as exc:
        raise http_failure(exc.code) from None
    except urllib.error.URLError as exc:
        raise ProviderError("red", "No pude hablar con el servicio. Revisa la conexión.") from exc


def openai_complete(key: str, prompt: str) -> str:
    model = LOCAL_KEY if key == LOCAL_KEY else chat_model("openai")
    with openai_request(
        key,
        {"model": model, "temperature": 0.2, "messages": [{"role": "user", "content": prompt}]},
        timeout=60,
    ) as response:
        data = json.loads(response.read().decode("utf-8"))
    return str(((data.get("choices") or [{}])[0].get("message") or {}).get("content") or "").strip()


SCREEN_TOOL = "controlar_pantalla"


def file_vision_allowed() -> bool:
    provider, _key = resolve_provider()
    return provider == "gemini" and bool(read_keys()["gemini"])


def file_vision(path: Path, mime: str, pregunta: str) -> str:
    client = get_client()
    ask = (
        "Analiza este archivo para el asistente que lo va a explicar. Responde en español, en texto plano. "
        "Di qué es y describe con detalle lo que contiene. Si tiene texto, cópialo tal cual. "
        "Si es audio o video, transcribe lo que se dice y describe lo que pasa. Si es una tabla o un gráfico, saca los datos. "
        "No inventes nada que no esté en el archivo."
    )
    if pregunta.strip():
        ask += f"\nLa persona quiere saber: {pregunta.strip()}"
    if path.stat().st_size <= 18 * 1024 * 1024:
        media = types.Part.from_bytes(data=path.read_bytes(), mime_type=mime)
    else:
        uploaded = client.files.upload(file=str(path), config={"mime_type": mime})
        deadline = time.monotonic() + 120
        while getattr(uploaded.state, "name", str(uploaded.state)) == "PROCESSING" and time.monotonic() < deadline:
            time.sleep(2)
            uploaded = client.files.get(name=uploaded.name)
        media = types.Part.from_uri(file_uri=uploaded.uri, mime_type=mime)
    response = client.models.generate_content(
        model=chat_model("gemini"),
        contents=[types.Content(role="user", parts=[types.Part.from_text(text=ask), media])],
        config=types.GenerateContentConfig(temperature=0.2),
    )
    return response.text or ""


analizar.set_vision(file_vision, file_vision_allowed)


def screen_ask(prompt: str, image: bytes) -> str:
    keys = read_keys()
    provider, key = resolve_provider()
    if provider == "local":
        raise RuntimeError("Con el modelo local no puedo ver la pantalla.")
    if keys["gemini"] and provider != "openai":
        response = get_client().models.generate_content(
            model=chat_model("gemini"),
            contents=[
                types.Content(
                    role="user",
                    parts=[
                        types.Part.from_text(text=prompt),
                        types.Part.from_bytes(data=image, mime_type="image/jpeg"),
                    ],
                )
            ],
            config=types.GenerateContentConfig(temperature=0.1, response_mime_type="application/json"),
        )
        return response.text or ""
    if not key:
        raise RuntimeError("Falta una clave para ver la pantalla.")
    encoded = base64.b64encode(image).decode("ascii")
    with openai_request(
        key,
        {
            "model": chat_model("openai"),
            "temperature": 0.1,
            "response_format": {"type": "json_object"},
            "messages": [
                {
                    "role": "user",
                    "content": [
                        {"type": "text", "text": prompt},
                        {"type": "image_url", "image_url": {"url": f"data:image/jpeg;base64,{encoded}"}},
                    ],
                }
            ],
        },
        timeout=90,
    ) as response:
        data = json.loads(response.read().decode("utf-8"))
    return str(((data.get("choices") or [{}])[0].get("message") or {}).get("content") or "")


_PAGE_URL = re.compile(r"https?://[^\s)\]>\"']+", re.I)


def open_page(url: str) -> dict:
    url = url.strip().rstrip(".,);")
    if not _PAGE_URL.fullmatch(url):
        return {"ok": False, "resumen": "Ese enlace no es válido.", "pasos": []}
    escaped = url.replace("'", "''")
    result = run_powershell(f"Start-Process '{escaped}'", HOME, "abrir-pagina")
    if result.get("ok"):
        return {"ok": True, "resumen": "Abrí la página en el navegador.", "pasos": []}
    detail = str(result.get("stderr") or "").strip() or "No pude abrir la página."
    return {"ok": False, "resumen": detail, "pasos": []}


def page_to_open(task: str) -> str:
    urls = _PAGE_URL.findall(task)
    if not urls:
        return ""
    if not re.search(r"abr|enlace|p[aá]gina|navegador|\bweb\b", task, re.I):
        return ""
    return urls[0].rstrip(".,);")


def screen_result(args: dict, on_step=None) -> tuple[dict, dict]:
    import backend.manos as manos

    task = str(args.get("tarea") or "").strip()
    explanation = str(args.get("explanation") or "Tomando el control de la pantalla").strip()
    direct = page_to_open(task)
    if direct:
        found = open_page(direct)
    else:
        try:
            found = manos.hacer(task, screen_ask, on_step=on_step)
        except Exception as exc:
            found = {"ok": False, "resumen": f"No pude usar la pantalla: {exc}"}
    print(f"pantalla ok={found.get('ok')} pasos={len(found.get('pasos') or [])}", flush=True)
    steps = "\n".join(found.get("pasos") or [])
    summary = str(found.get("resumen") or "")
    ui = {
        "ok": bool(found.get("ok")),
        "exit_code": 0 if found.get("ok") else 1,
        "stdout": (summary + ("\n\n" + steps if steps else "")).strip(),
        "stderr": "" if found.get("ok") else summary,
        "cwd": "",
        "command": task,
        "explanation": explanation,
    }
    return {"ok": bool(found.get("ok")), "resumen": summary, "pasos": found.get("pasos") or []}, ui


def tool_preview(name: str, args: dict, cwd: str) -> tuple[str, str, str]:
    if name in archivos.FILE_TOOLS:
        return (
            str(args.get("ruta") or args.get("consulta") or ""),
            str(args.get("explanation") or "Trabajando con un archivo"),
            "",
        )
    if name in FIXED_TOOLS:
        return (
            str(args.get("titulo") or args.get("consulta") or args.get("buscar") or args.get("accion") or ""),
            str(args.get("explanation") or FIXED_TOOLS[name][1]),
            "",
        )
    if name == HANGUP_TOOL:
        return ("", str(args.get("explanation") or "Colgando la llamada"), "")
    if name == CAMERA_TOOL:
        return ("", str(args.get("explanation") or "Mirando por la cámara"), "")
    if name == "buscar_internet":
        return (
            str(args.get("consulta") or ""),
            str(args.get("explanation") or "Buscando en internet"),
            "",
        )
    if name == SCREEN_TOOL:
        return (
            str(args.get("tarea") or ""),
            str(args.get("explanation") or "Tomando el control de la pantalla"),
            "",
        )
    return (
        str(args.get("command") or args.get("script") or ""),
        str(args.get("explanation") or "Ejecutando en PowerShell"),
        resolve_cwd(str(args.get("working_directory") or ""), cwd),
    )


def execute_tool(name: str, args: dict, cwd: str, session_id: str, on_step=None) -> tuple[dict, str, dict]:
    if name in archivos.FILE_TOOLS:
        found = archivos.run(name, args, cwd)
        explanation = str(args.get("explanation") or "Trabajando con un archivo").strip() or "Trabajando con un archivo"
        text = str(found.get("texto") or found.get("error") or "")
        ui = {
            "ok": bool(found.get("ok")),
            "exit_code": 0 if found.get("ok") else 1,
            "stdout": text[:8000],
            "stderr": "" if found.get("ok") else text[:1000],
            "cwd": str(found.get("ruta") or ""),
            "command": str(args.get("ruta") or args.get("consulta") or ""),
            "explanation": explanation,
        }
        return found, cwd, ui
    if name in FIXED_TOOLS:
        runner, default_explanation = FIXED_TOOLS[name]
        try:
            found = runner(args)
        except Exception as exc:  # noqa: BLE001
            found = {"ok": False, "texto": f"Falló {name}: {exc}"}
        if name == TASKS_TOOL:
            _desktop_ipc("tareas")
        elif name == "gestionar_notas" and str(args.get("accion") or "").lower() == "cerrar":
            _desktop_ipc("notas-cerrar")
        elif name == "gestionar_notas":
            _desktop_ipc("notas", {"resalta": str(found.get("id") or ""), "orden": "fecha" if args.get("orden") == "fecha" else ""})
        explanation = str(args.get("explanation") or default_explanation).strip() or default_explanation
        text = str(found.get("texto") or "")
        ui = {
            "ok": bool(found.get("ok")),
            "exit_code": 0 if found.get("ok") else 1,
            "stdout": text[:4000],
            "stderr": "" if found.get("ok") else text,
            "cwd": "",
            "command": str(args.get("accion") or ""),
            "explanation": explanation,
        }
        return found, cwd, ui
    if name == HANGUP_TOOL:
        explanation = str(args.get("explanation") or "Colgando la llamada").strip() or "Colgando la llamada"
        payload = {"ok": True, "nota": "La llamada se cierra ahora. No digas nada más."}
        ui = {
            "ok": True,
            "exit_code": 0,
            "stdout": "Llamada colgada.",
            "stderr": "",
            "cwd": "",
            "command": "",
            "explanation": explanation,
        }
        return payload, cwd, ui
    if name == CAMERA_TOOL:
        payload, ui = camera_result(args)
        return payload, cwd, ui
    if name == SCREEN_TOOL:
        payload, ui = screen_result(args, on_step=on_step)
        return payload, cwd, ui
    if name == "buscar_internet":
        query = str(args.get("consulta") or "").strip()
        explanation = str(args.get("explanation") or "Buscando en internet").strip() or "Buscando en internet"
        found = search_web(query)
        ui = {
            "ok": bool(found.get("ok")),
            "exit_code": 0 if found.get("ok") else 1,
            "stdout": str(found.get("texto") or ""),
            "stderr": "" if found.get("ok") else str(found.get("error") or ""),
            "cwd": "",
            "command": query,
            "explanation": explanation,
        }
        return found, cwd, ui
    command = str(args.get("command") or args.get("script") or "").strip()
    explanation = str(args.get("explanation") or "Ejecutando en PowerShell").strip()
    requested = resolve_cwd(str(args.get("working_directory") or ""), cwd)
    if not command:
        result = {"ok": False, "exit_code": 1, "stdout": "", "stderr": "El comando llegó vacío.", "cwd": cwd, "truncated": False}
    elif not os.path.isdir(requested):
        result = {"ok": False, "exit_code": 1, "stdout": "", "stderr": f"No existe la carpeta: {requested}", "cwd": requested, "truncated": False}
    else:
        cwd = requested
        session_cwd[session_id] = cwd
        result = run_powershell(command, cwd, session_id)
    payload = {
        "ok": result["ok"],
        "exit_code": result["exit_code"],
        "stdout": result["stdout"],
        "stderr": result["stderr"],
        "cwd": result["cwd"],
    }
    ui = {**payload, "command": command, "explanation": explanation}
    return payload, cwd, ui


def absorb_tool_call(slots: dict[int, dict[str, str]], raw_calls) -> None:
    for call in raw_calls or []:
        index = int(call.get("index") or 0)
        slot = slots.setdefault(index, {"id": "", "name": "", "arguments": ""})
        if call.get("id"):
            slot["id"] = str(call["id"])
        function = call.get("function") or {}
        if function.get("name"):
            slot["name"] = str(function["name"])
        if function.get("arguments"):
            slot["arguments"] += str(function["arguments"])


async def openai_chunks(key: str, payload: dict, request: Request) -> AsyncIterator[dict]:
    loop = asyncio.get_running_loop()
    queue: asyncio.Queue = asyncio.Queue()
    stop_flag = threading.Event()
    holder: dict[str, object] = {}

    def produce() -> None:
        response = None
        try:
            response = openai_request(key, payload)
            holder["response"] = response
            for raw in response:
                if stop_flag.is_set():
                    break
                line = raw.decode("utf-8", errors="replace").strip()
                if not line.startswith("data:"):
                    continue
                data = line[5:].strip()
                if data == "[DONE]":
                    break
                loop.call_soon_threadsafe(queue.put_nowait, ("chunk", json.loads(data)))
            loop.call_soon_threadsafe(queue.put_nowait, ("end", None))
        except Exception as exc:  # noqa: BLE001 - se traduce a un error de chat
            loop.call_soon_threadsafe(queue.put_nowait, ("error", exc))
        finally:
            if response is not None:
                try:
                    response.close()
                except Exception:
                    pass

    worker = asyncio.create_task(asyncio.to_thread(produce))
    try:
        while True:
            if await request.is_disconnected():
                stop_flag.set()
                response = holder.get("response")
                close = getattr(response, "close", None)
                if close:
                    close()
                raise ClientStopped()
            try:
                kind, item = await asyncio.wait_for(queue.get(), timeout=0.2)
            except asyncio.TimeoutError:
                continue
            if kind == "end":
                return
            if kind == "error":
                raise item
            yield item
    finally:
        stop_flag.set()
        await worker


LOCAL_TOOLS = [
    tool for tool in OPENAI_TOOLS if tool["function"]["name"] not in {SCREEN_TOOL, CAMERA_TOOL}
]
LOCAL_NOTE = (
    "\n\nAhora respondes con un modelo que corre en este PC. Con este modelo no tienes controlar_pantalla ni ver_camara: "
    "no ofrezcas mover el mouse, mirar la pantalla ni ver por la cámara. Si piden prender la cámara o decir qué ves, "
    "di que para eso hay que usar Gemini o ChatGPT en Ajustes. No inventes lo que habría delante de la cámara. "
    "Para actuar en el equipo usa run_powershell. Para todo lo demás nunca digas que no puedes ni que no tienes la herramienta: "
    "créala en user/herramientas con run_powershell, instala lo que falte (winget, pip, npm) o guía a la persona paso a paso. "
    "En el chat responde en HTML limpio, sin Markdown y sin encerrar la respuesta en ```html. "
    "Pon solo las etiquetas que ayudan a leer. Lo normal es uno o dos <p>, cada párrafo en su <p>, sin <br> entre párrafos ni etiquetas vacías. "
    "Usa <strong> para una o dos ideas clave, <a href=\"https://la-direccion\">palabra</a> para un enlace, "
    "<ol><li> para pasos en orden y <ul><li> para cosas sueltas. "
    "Una <table> con <thead>, <tr>, <th>, <tbody> y <td> solo si hay filas con columnas o una comparación. "
    "Un <h3> solo si la respuesta es larga y tiene partes, no en cada respuesta. No uses div, span, blockquote, script, style, iframe ni img. "
    "Cierra cada etiqueta que abras. El texto de escribir_archivo no lleva este HTML, salvo que te pidan una página web."
)
LOCAL_VOICE_NOTE = (
    "\n\nEstás en una llamada de voz: todo lo que escribes se lee en voz alta mientras todavía estás escribiendo. "
    "La primera frase tiene ocho palabras o menos, para que se te oiga enseguida; después sigue, en una a tres frases en total, "
    "en el mismo idioma en el que te habla la persona. No uses HTML, etiquetas, markdown, listas, tablas, emojis ni enlaces largos. "
    "Antes de usar una herramienta di en una frase corta qué vas a hacer; cuando termine, di el resultado en pocas palabras. "
    "Si pide que te vayas a la isla dinámica, que la actives o que te quedes arriba, llama ir_a_isla: tú la activas y te colocas ahí. No cuelgues por eso. "
    "Si está programando una tarea o un recordatorio y no dijo cómo ejecutarla, no la crees: pregúntale si quiere que te encargues de todo, que solo le avises, que abras un programa o que corras un comando, y espera. "
    "Si dice que te encargues, créala con accionTipo ia. Si ya lo dijo claro, no preguntes y créala. "
    "Si dice toma nota, anota esto o guarda esto y no dijo cuál, pregúntale una sola vez: ¿lo guardo como una nota, es una nota de reunión, o quieres que aprenda de ti? y espera. "
    "Si elige la nota normal, usa gestionar_notas. Si elige la reunión, llama tomar_nota_reunion con iniciar y confirmado true, di que ya estás tomando nota y llama colgar_llamada. "
    "Si elige que aprendas, llama guardar_memoria: queda en su carpeta user y no es una nota. "
    "Si la persona se despide o dice que ya no te necesita, despídete en una frase y llama colgar_llamada. "
    "No la llames por un gracias, un ok o si todavía pide algo. Después de llamarla no sigas hablando. "
    "Lo que oyes es una transcripción: si una palabra no tiene sentido, entiende la que suena parecido."
)


def openai_history(history: list[Message], system: str) -> list[dict]:
    messages: list[dict] = [{"role": "system", "content": system}]
    for message in history[-24:]:
        text = message.content.strip()
        if text:
            if reply_is_foreign(message):
                name = MASCOTS.get(message.mascota, message.mascota)
                messages.append({
                    "role": "user",
                    "content": f"La mascota {name} contestó esto. No es tu voz y su entrenamiento no es tuyo: {text}",
                })
            else:
                role = "assistant" if message.role == "assistant" else "user"
                messages.append({"role": role, "content": text})
    return messages


def warm_local_call(history: list[Message]) -> None:
    """Deja en caché del motor las instrucciones de la llamada para que el primer turno no arranque en frío."""
    payload = {
        "model": LOCAL_KEY,
        "temperature": 0.4,
        "stream": False,
        "max_tokens": 1,
        "messages": openai_history(
            [*history, Message(role="user", content=".")],
            system_prompt(False, html=False) + LOCAL_NOTE + LOCAL_VOICE_NOTE,
        ),
        "tools": [*LOCAL_TOOLS, HANGUP_OPENAI],
    }
    with motor.complete(payload, timeout=180) as response:
        response.read()


async def run_openai_turn(body: ChatIn, request: Request, key: str, voz: bool = False) -> AsyncIterator[str]:
    local = key == LOCAL_KEY
    cwd = session_cwd.get(body.session_id, HOME)
    note = (LOCAL_NOTE + (LOCAL_VOICE_NOTE if voz else "")) if local else ""
    messages = openai_history(body.messages, system_prompt(not local, html=not local) + note)
    if not messages or messages[-1]["role"] != "user":
        yield sse("error", {"text": "Falta el mensaje."})
        yield sse("done", {})
        return
    if local and isinstance(messages[-1].get("content"), str):
        messages[-1]["content"] = f"{messages[-1]['content']}\n\n({clock_line()})"

    reply_parts: list[str] = []
    yield sse("status", {"state": "thinking"})
    for step in range(MAX_STEPS):
        if await request.is_disconnected():
            return
        streamed = False
        started = False
        text_parts: list[str] = []
        slots: dict[int, dict[str, str]] = {}
        model = LOCAL_KEY if local else chat_model("openai")
        if await request.is_disconnected():
            return
        text_parts = []
        slots = {}
        try:
            payload = {
                "model": model,
                "temperature": 0.4,
                "stream": True,
                "messages": messages,
                "tools": ([*LOCAL_TOOLS, HANGUP_OPENAI] if voz else LOCAL_TOOLS) if local else OPENAI_TOOLS,
            }
            async for chunk in openai_chunks(key, payload, request):
                started = True
                choice = (chunk.get("choices") or [{}])[0]
                delta = choice.get("delta") or {}
                piece = delta.get("content") or ""
                if piece:
                    streamed = True
                    text_parts.append(piece)
                    reply_parts.append(piece)
                    yield sse("delta", {"text": piece})
                absorb_tool_call(slots, delta.get("tool_calls"))
        except ClientStopped:
            return
        except ProviderError as exc:
            yield sse("error", {"code": exc.code, "text": exc.text})
            for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
                yield event
            return
        except Exception:
            failure = model_failure(Exception("red"))
            yield sse("error", failure)
            for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
                yield event
            return
        ordered = [slots[index] for index in sorted(slots)]
        if not ordered:
            if not streamed:
                note = "No tengo una respuesta esta vez."
                reply_parts.append(note)
                yield sse("message", {"text": note})
            for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
                yield event
            return
        messages.append(
            {
                "role": "assistant",
                "content": "".join(text_parts) or None,
                "tool_calls": [
                    {
                        "id": slot["id"] or f"call_{step}_{index}",
                        "type": "function",
                        "function": {"name": slot["name"], "arguments": slot["arguments"] or "{}"},
                    }
                    for index, slot in enumerate(ordered)
                ],
            }
        )
        seen: list[bytes] = []
        for index, slot in enumerate(ordered):
            if await request.is_disconnected():
                return
            try:
                args = json.loads(slot["arguments"] or "{}")
                if not isinstance(args, dict):
                    args = {}
            except json.JSONDecodeError:
                args = {}
            tool_id = f"{step}-{index}"
            if slot["name"] == CAMERA_TOOL and not local:
                args["_token"] = cam_prepare()
                yield sse("camara", {"id": args["_token"], "accion": camera_action(args)})
            preview_command, preview_note, preview_cwd = tool_preview(slot["name"], args, cwd)
            yield sse("status", {"state": "working", "detail": preview_note})
            yield sse(
                "tool",
                {"id": tool_id, "command": preview_command, "explanation": preview_note, "cwd": preview_cwd},
            )
            payload, cwd, ui = await asyncio.to_thread(execute_tool, slot["name"], args, cwd, body.session_id)
            if slot["name"] == HANGUP_TOOL and voz:
                yield sse("despedir", {})
            jpeg = take_jpeg(ui)
            if jpeg:
                seen.append(jpeg)
            yield sse("tool_result", {"id": tool_id, **{k: ui[k] for k in ("ok", "exit_code", "stdout", "stderr", "cwd")}})
            messages.append(
                {
                    "role": "tool",
                    "tool_call_id": slot["id"] or f"call_{step}_{index}",
                    "content": json.dumps(payload, ensure_ascii=False)[:12000],
                }
            )
        for jpeg in seen:
            encoded = base64.b64encode(jpeg).decode("ascii")
            messages.append(
                {
                    "role": "user",
                    "content": [
                        {
                            "type": "text",
                            "text": "Esto es lo que ve la cámara elegida en este instante. La cámara sigue encendida. Mira la imagen y decide.",
                        },
                        {"type": "image_url", "image_url": {"url": f"data:image/jpeg;base64,{encoded}"}},
                    ],
                }
            )
        yield sse("status", {"state": "thinking"})

    note = "Llegué al límite de pasos de esta respuesta. Dime si sigo desde aquí."
    reply_parts.append(note)
    yield sse("message", {"text": note})
    for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
        yield event


def soltar_mouse() -> None:
    import backend.manos as manos

    manos.parar()


def manos_pide_parar(texto: str) -> bool:
    import backend.manos as manos

    return manos.quiere_parar(texto)


def manos_va_a_soltar(texto: str) -> bool:
    import backend.manos as manos

    return manos.activo() and manos.promete_soltar(texto)


def _soltar_si_lo_pide(messages: list[Message]) -> None:
    for item in reversed(messages):
        if item.role != "user":
            continue
        try:
            import backend.manos as manos

            if manos.quiere_parar(item.content):
                manos.parar()
        except Exception:
            pass
        return


async def run_turn(body: ChatIn, request: Request) -> AsyncIterator[str]:
    _soltar_si_lo_pide(body.messages)
    provider, key = resolve_provider()
    if not provider:
        yield sse("error", {"code": "falta_clave", "text": "Falta una clave. Ábrela en Ajustes para empezar."})
        yield sse("done", {})
        return
    if provider == "openai":
        async for event in run_openai_turn(body, request, key):
            yield event
        return
    if provider == "local":
        async for event in run_openai_turn(body, request, LOCAL_KEY):
            yield event
        return
    cwd = session_cwd.get(body.session_id, HOME)
    contents = history_contents(body.messages)
    if not contents or contents[-1].role != "user":
        yield sse("error", {"text": "Falta el mensaje."})
        yield sse("done", {})
        return

    reply_parts: list[str] = []
    yield sse("status", {"state": "thinking"})
    model = chat_model("gemini")

    for step in range(MAX_STEPS):
        if await request.is_disconnected():
            return
        parts: list = []
        streamed = False
        last_error: Exception | None = None
        started = False
        if await request.is_disconnected():
            return
        try:
            async for chunk in pull_stream(contents, model, request):
                started = True
                chunk_parts = parts_of(chunk)
                if chunk_parts:
                    parts.extend(chunk_parts)
                    piece = "".join(text_of_part(part) for part in chunk_parts)
                else:
                    piece = "" if getattr(chunk, "function_calls", None) else (getattr(chunk, "text", None) or "")
                if piece:
                    streamed = True
                    reply_parts.append(piece)
                    yield sse("delta", {"text": piece})
            last_error = None
        except ClientStopped:
            return
        except Exception as exc:  # noqa: BLE001 - mostramos un error legible al chat
            last_error = exc
            yield sse("error", model_failure(exc))
            for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
                yield event
            return

        if last_error is not None and not started:
            yield sse("error", model_failure(last_error))
            for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
                yield event
            return

        calls = calls_in(parts)
        if not calls and not streamed:
            note = "No tengo una respuesta esta vez."
            reply_parts.append(note)
            yield sse("message", {"text": note})
            for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
                yield event
            return
        if not calls:
            for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
                yield event
            return

        contents.append(types.Content(role="model", parts=parts))
        response_parts = []
        for index, call in enumerate(calls):
            args = as_dict(getattr(call, "args", None))
            command = str(args.get("command") or args.get("script") or "").strip()
            explanation = str(args.get("explanation") or "Ejecutando en PowerShell").strip()
            tool_id = f"{step}-{index}"
            call_name = getattr(call, "name", None) or ""
            if call_name == CAMERA_TOOL:
                token = cam_prepare()
                args["_token"] = token
                preview_command, explanation, _preview_cwd = tool_preview(call_name, args, cwd)
                yield sse("camara", {"id": token, "accion": camera_action(args)})
                yield sse(
                    "tool",
                    {"id": tool_id, "command": preview_command, "explanation": explanation, "cwd": ""},
                )
                yield sse("status", {"state": "working", "detail": explanation})
                if await request.is_disconnected():
                    return
                payload, cwd, ui = await asyncio.to_thread(execute_tool, call_name, args, cwd, body.session_id)
                jpeg = take_jpeg(ui)
                yield sse(
                    "tool_result",
                    {
                        "id": tool_id,
                        "ok": ui.get("ok"),
                        "exit_code": ui.get("exit_code"),
                        "stdout": ui.get("stdout") or "",
                        "stderr": ui.get("stderr") or "",
                        "cwd": "",
                    },
                )
                media = [types.FunctionResponsePart.from_bytes(data=jpeg, mime_type="image/jpeg")] if jpeg else None
                part = types.Part.from_function_response(name=call_name, response=payload, parts=media)
                call_id = getattr(call, "id", None)
                if call_id and part.function_response is not None:
                    part.function_response.id = call_id
                response_parts.append(part)
                continue
            if call_name == SCREEN_TOOL:
                preview_command, explanation, _preview_cwd = tool_preview(call_name, args, cwd)
                yield sse(
                    "tool",
                    {"id": tool_id, "command": preview_command, "explanation": explanation, "cwd": ""},
                )
                yield sse("status", {"state": "working", "detail": explanation})
                if await request.is_disconnected():
                    return
                payload, cwd, ui = await asyncio.to_thread(execute_tool, call_name, args, cwd, body.session_id)
                yield sse(
                    "tool_result",
                    {
                        "id": tool_id,
                        "ok": ui.get("ok"),
                        "exit_code": ui.get("exit_code"),
                        "stdout": ui.get("stdout") or "",
                        "stderr": ui.get("stderr") or "",
                        "cwd": "",
                    },
                )
                part = types.Part.from_function_response(name=call_name, response=payload)
                call_id = getattr(call, "id", None)
                if call_id and part.function_response is not None:
                    part.function_response.id = call_id
                response_parts.append(part)
                continue
            if call_name == "buscar_internet":
                query = str(args.get("consulta") or "").strip()
                explanation = str(args.get("explanation") or "Buscando en internet").strip() or "Buscando en internet"
                yield sse(
                    "tool",
                    {"id": tool_id, "command": query, "explanation": explanation, "cwd": ""},
                )
                yield sse("status", {"state": "working", "detail": explanation})
                if await request.is_disconnected():
                    return
                found = await asyncio.to_thread(search_web, query)
                print(f"buscar ok={found.get('ok')} q={query[:80]}", flush=True)
                yield sse(
                    "tool_result",
                    {
                        "id": tool_id,
                        "ok": bool(found.get("ok")),
                        "exit_code": 0 if found.get("ok") else 1,
                        "stdout": str(found.get("texto") or ""),
                        "stderr": "" if found.get("ok") else str(found.get("error") or ""),
                        "cwd": "",
                    },
                )
                part = types.Part.from_function_response(name="buscar_internet", response=found)
                call_id = getattr(call, "id", None)
                if call_id and part.function_response is not None:
                    part.function_response.id = call_id
                response_parts.append(part)
                continue
            if call_name in archivos.FILE_TOOLS or call_name in FIXED_TOOLS:
                preview_command, explanation, _preview_cwd = tool_preview(call_name, args, cwd)
                yield sse(
                    "tool",
                    {"id": tool_id, "command": preview_command, "explanation": explanation, "cwd": ""},
                )
                yield sse("status", {"state": "working", "detail": explanation})
                if await request.is_disconnected():
                    return
                payload, cwd, ui = await asyncio.to_thread(execute_tool, call_name, args, cwd, body.session_id)
                yield sse(
                    "tool_result",
                    {
                        "id": tool_id,
                        "ok": ui.get("ok"),
                        "exit_code": ui.get("exit_code"),
                        "stdout": ui.get("stdout") or "",
                        "stderr": ui.get("stderr") or "",
                        "cwd": ui.get("cwd") or "",
                    },
                )
                part = types.Part.from_function_response(name=call_name, response=payload)
                call_id = getattr(call, "id", None)
                if call_id and part.function_response is not None:
                    part.function_response.id = call_id
                response_parts.append(part)
                continue
            requested = resolve_cwd(str(args.get("working_directory") or ""), cwd)
            if not command:
                result = {
                    "ok": False,
                    "exit_code": 1,
                    "stdout": "",
                    "stderr": "El comando llegó vacío.",
                    "cwd": cwd,
                    "truncated": False,
                }
            elif not os.path.isdir(requested):
                result = {
                    "ok": False,
                    "exit_code": 1,
                    "stdout": "",
                    "stderr": f"No existe la carpeta: {requested}",
                    "cwd": requested,
                    "truncated": False,
                }
                yield sse(
                    "tool",
                    {
                        "id": tool_id,
                        "command": command,
                        "explanation": explanation,
                        "cwd": requested,
                    },
                )
                yield sse("tool_result", {"id": tool_id, **result})
            else:
                cwd = requested
                session_cwd[body.session_id] = cwd
                yield sse(
                    "tool",
                    {
                        "id": tool_id,
                        "command": command,
                        "explanation": explanation,
                        "cwd": cwd,
                    },
                )
                yield sse("status", {"state": "working", "detail": explanation})
                if await request.is_disconnected():
                    return
                result = await asyncio.to_thread(run_powershell, command, cwd, body.session_id)
                print(f"powershell exit={result['exit_code']} cwd={cwd}")
                yield sse("tool_result", {"id": tool_id, **result})

            payload = {
                "ok": result["ok"],
                "exit_code": result["exit_code"],
                "stdout": result["stdout"],
                "stderr": result["stderr"],
                "cwd": result["cwd"],
            }
            part = types.Part.from_function_response(
                name=getattr(call, "name", None) or "run_powershell",
                response=payload,
            )
            call_id = getattr(call, "id", None)
            if call_id and part.function_response is not None:
                part.function_response.id = call_id
            response_parts.append(part)

        contents.append(types.Content(role="user", parts=response_parts))
        yield sse("status", {"state": "thinking"})

    note = "Llegué al límite de pasos de esta respuesta. Dime si sigo desde aquí."
    reply_parts.append(note)
    yield sse("message", {"text": note})
    for event in close_events(body.chat_id, body.messages, "".join(reply_parts)):
        yield event


class SayIn(BaseModel):
    texto: str = Field(default="", max_length=220)
    orden: int = 0
    epoca: int = 0


@app.post("/api/decir")
def decir(body: SayIn):
    speaker.say(body.texto, body.orden, body.epoca)
    return {"ok": True}


class QuietIn(BaseModel):
    epoca: int = 0


@app.post("/api/callar")
def callar(body: QuietIn):
    speaker.stop(body.epoca)
    return {"ok": True}


@app.get("/api/hablando")
def hablando(clip: int = 0):
    return speaker.mouth(clip) | ({"hablando": True} if windows_voice.speaking() else {})


_foreground = []
_background = []


def on_foreground(callback) -> None:
    _foreground.append(callback)


def on_background(callback) -> None:
    _background.append(callback)


def _desktop_ipc(command: str, extra: dict | None = None) -> None:
    path = ROOT / "data" / "desktop-ipc.json"
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps({"cmd": command, **(extra or {})}, ensure_ascii=False), encoding="utf-8")
    except OSError:
        pass


TASKS_TOOL = "gestionar_tareas"


def _plain_reply(text: str) -> str:
    cleaned = re.sub(r"<[^>]+>", " ", text or "")
    parts = [part.strip() for part in re.split(r"(?<=[.!?])\s+", " ".join(cleaned.split())) if part.strip()]
    spoken: list[str] = []
    seen: list[str] = []
    for part in parts:
        key = "".join(ch for ch in part.casefold() if ch.isalnum())
        if key and any(key in prev or prev in key for prev in seen):
            continue
        if key:
            seen.append(key)
        spoken.append(part)
    return " ".join(spoken)


TASK_RUN_NOTE = (
    "\n\nAhora no conversas: ejecutas una tarea ya programada. "
    "No digas primero lo que vas a hacer y después lo que hiciste. "
    "No uses HTML. La única respuesta final es una sola frase de resumen, dicha una vez."
)


def run_scheduled_ai(order: str) -> str:
    """Lee lo escrito en una tarea y lo ejecuta con las mismas herramientas del chat."""
    provider, key = resolve_provider()
    if not provider:
        return "No hay una inteligencia activa. Elige una en Ajustes."
    prompt = (
        "Llegó la hora de una tarea programada. Ejecútala ahora con tus herramientas. "
        "No preguntes. No crees otra tarea para esto. No llames ir_a_isla salvo que el texto pida ir a la isla. "
        "No narres el proceso. Al terminar escribe una sola frase con el resumen, sin repetirla y sin HTML.\n\n"
        + order
    )
    try:
        if provider == "gemini":
            reply = _gemini_task_run(prompt)
        else:
            reply = _openai_task_run(LOCAL_KEY if provider == "local" else key, prompt)
    except ProviderError as exc:
        return exc.text
    except Exception as exc:  # noqa: BLE001
        return f"No pude ejecutarla con la IA: {exc}"[:400]
    return _plain_reply(reply)[:800] or "La IA terminó sin decir qué hizo."


def _gemini_task_run(prompt: str) -> str:
    contents: list[types.Content] = [types.Content(role="user", parts=[types.Part.from_text(text=prompt)])]
    for _step in range(6):
        response = get_client().models.generate_content(
            model=chat_model("gemini"),
            contents=contents,
            config=types.GenerateContentConfig(
                system_instruction=system_prompt() + TASK_RUN_NOTE,
                tools=[TOOL],
                temperature=0.3,
                automatic_function_calling=types.AutomaticFunctionCallingConfig(disable=True),
            ),
        )
        parts: list = []
        candidates = getattr(response, "candidates", None) or []
        if candidates and candidates[0].content and candidates[0].content.parts:
            parts = list(candidates[0].content.parts)
        calls = calls_in(parts)
        text = "".join(text_of_part(part) for part in parts).strip()
        if not calls:
            return text or (getattr(response, "text", None) or "")
        contents.append(types.Content(role="model", parts=parts))
        answers = []
        for call in calls:
            args = as_dict(getattr(call, "args", None))
            payload, _cwd, _ui = execute_tool(getattr(call, "name", None) or "", args, HOME, "tarea-ia")
            if not isinstance(payload, dict):
                payload = {"texto": str(payload)}
            part = types.Part.from_function_response(name=getattr(call, "name", None) or "", response=payload)
            call_id = getattr(call, "id", None)
            if call_id and part.function_response is not None:
                part.function_response.id = call_id
            answers.append(part)
        contents.append(types.Content(role="user", parts=answers))
    return "La IA no terminó esta tarea a tiempo."


def _openai_task_run(key: str, prompt: str) -> str:
    local = key == LOCAL_KEY
    messages: list[dict] = [
        {"role": "system", "content": system_prompt(html=not local) + TASK_RUN_NOTE + (LOCAL_NOTE if local else "")},
        {"role": "user", "content": prompt},
    ]
    tools = LOCAL_TOOLS if local else OPENAI_TOOLS
    for _step in range(6):
        payload = {
            "model": LOCAL_KEY if local else chat_model("openai"),
            "temperature": 0.3,
            "stream": False,
            "messages": messages,
            "tools": tools,
        }
        with openai_request(key, payload, timeout=180) as response:
            data = json.loads(response.read().decode("utf-8"))
        message = ((data.get("choices") or [{}])[0].get("message") or {})
        calls = message.get("tool_calls") or []
        text = str(message.get("content") or "").strip()
        if not calls:
            return text
        messages.append(message)
        for call in calls:
            function = call.get("function") or {}
            try:
                args = json.loads(function.get("arguments") or "{}")
            except json.JSONDecodeError:
                args = {}
            if not isinstance(args, dict):
                args = {}
            found, _cwd, _ui = execute_tool(str(function.get("name") or ""), args, HOME, "tarea-ia")
            messages.append(
                {
                    "role": "tool",
                    "tool_call_id": call.get("id") or "",
                    "content": json.dumps(found if isinstance(found, dict) else {"texto": str(found)}, ensure_ascii=False)[:6000],
                }
            )
    return "La IA no terminó esta tarea a tiempo."


def _tasks_due(fired: list[dict]) -> None:
    avisos = [
        {
            "id": task.get("id"),
            "titulo": task.get("titulo"),
            "nota": task.get("nota") or "",
            "resultado": task.get("resultado") or "",
            "accion": (task.get("accion") or {}).get("tipo") or "ninguna",
        }
        for task in fired
    ]
    _desktop_ipc("tarea-aviso", {"avisos": avisos})


def _task_result(task: dict, result: str) -> None:
    """El resumen de una tarea ya ejecutada: dentro de la llamada del aviso si sigue abierta; si no, en un aviso nuevo."""
    deadline = time.monotonic() + 20
    while _live_owner is None and call_opening_pending() and time.monotonic() < deadline:
        time.sleep(0.3)
    if _live_owner is not None:
        push_call_notice(result)
        for _ in range(10):
            time.sleep(0.3)
            if not call_notice_waiting(result):
                return
        if _live_owner is not None or not drop_call_notice(result):
            return
    _tasks_due([dict(task, resultado=result)])


class TareaIn(BaseModel):
    titulo: str | None = None
    nota: str | None = None
    fecha: str | None = None
    hora: str | None = None
    repetir: str | None = None
    dias: list[int] | None = None
    diasMes: list[int] | None = None
    cron: str | None = None
    accion: dict | None = None
    activa: bool | None = None
    hecha: bool | None = None


@app.get("/api/tareas")
def get_tareas():
    now = datetime.now()
    return {"tareas": tareas.list_tasks(), "ahora": now.isoformat(timespec="minutes")}


@app.post("/api/tareas")
def post_tarea(body: TareaIn):
    try:
        task = tareas.create(body.model_dump(exclude_none=True))
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return {"tarea": task}


@app.put("/api/tareas/{task_id}")
def put_tarea(task_id: str, body: TareaIn):
    try:
        task = tareas.update(task_id, body.model_dump(exclude_none=True))
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    except KeyError as exc:
        raise HTTPException(status_code=404, detail="Esa tarea ya no existe.") from exc
    return {"tarea": task}


@app.delete("/api/tareas/{task_id}")
def delete_tarea(task_id: str):
    if not tareas.delete(task_id):
        raise HTTPException(status_code=404, detail="Esa tarea ya no existe.")
    return {"ok": True}


@app.post("/api/tareas/{task_id}/probar")
def probar_tarea(task_id: str):
    task = next((item for item in tareas.list_tasks() if item.get("id") == task_id), None)
    if task is None:
        raise HTTPException(status_code=404, detail="Esa tarea ya no existe.")
    result = tareas.run_action(task)
    _tasks_due([dict(task, resultado=result)])
    return {"ok": True, "resultado": result}


def _go_to_island(_args: dict) -> dict:
    if read_identity().get("configurado") != "si":
        return {"ok": False, "texto": "Todavía falta la configuración inicial. No puedo ir a la isla todavía."}
    write_identity(isla="si")
    _desktop_ipc("isla")
    return {"ok": True, "texto": "La isla dinámica quedó activada y ya estoy ahí. La ventana grande se ocultó."}


FIXED_TOOLS = {
    "ir_a_isla": (_go_to_island, "Yendo a la isla"),
    TASKS_TOOL: (tareas.tool, "Revisando tus tareas"),
    "gestionar_temporizador": (temporizador.tool, "Revisando el temporizador"),
    "gestionar_notas": (notas.tool, "Revisando tus notas"),
    "guardar_memoria": (save_memory, "Guardando en mi memoria"),
    "tomar_nota_reunion": (lambda args: _meeting_tool(args, asked=True), "Tomando nota de la reunión"),
}


def _meeting_tool(args: dict, asked: bool = False) -> dict:
    starting = str(args.get("accion") or "").lower() == "iniciar"
    if asked and starting and args.get("confirmado") is not True and reunion.state() is None:
        return {
            "ok": False,
            "texto": "Todavía no inicies. Pregúntale una sola vez: ¿lo guardo como una nota, es una nota de reunión, o quieres que aprenda de ti? "
            "Si dice nota normal, usa gestionar_notas. Si dice reunión, llama iniciar con confirmado true. "
            "Si dice que aprendas, llama guardar_memoria y no crees una nota.",
        }
    found = reunion.tool(args)
    if found.get("ok") and starting:
        _desktop_ipc("reunion-inicio")
    return found


def _timer_done(item: dict) -> None:
    title = str(item.get("titulo") or "").strip()
    note = str(item.get("nota") or "").strip()
    phrase = "Terminó el temporizador" + (f" de {title}" if title else "") + "." + (f" {note}" if note else "")
    _desktop_ipc(
        "tarea-aviso",
        {"avisos": [{"id": "", "titulo": title or "Temporizador", "nota": note or "Se acabó el tiempo.", "frase": phrase, "estado": "Temporizador: " + (title or "listo")}]},
    )


MEETING_CHUNK_PROMPT = (
    "Este audio es un tramo de unos 30 segundos de una reunión que suena en el PC. "
    "1) Transcribe en el idioma original lo que se dice, limpio y sin muletillas. Si no hay voz, deja texto vacío. "
    "2) Saca solo los puntos importantes nuevos de este tramo: decisiones, tareas con responsable, fechas, cifras, acuerdos, problemas. "
    "Cada punto en una frase corta. No repitas los que ya están anotados. Si no hay nada importante, lista vacía. "
    'Responde solo JSON: {"texto": "...", "puntos": ["..."]}'
)


def _local_text(system: str, user: str, max_tokens: int = 600) -> str:
    if not motor.ready():
        raise RuntimeError("el modelo local todavía no está listo")
    payload = {
        "model": LOCAL_KEY,
        "temperature": 0.2,
        "stream": False,
        "max_tokens": max_tokens,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
    }
    with motor.complete(payload, timeout=240) as response:
        data = json.loads(response.read().decode("utf-8", errors="replace"))
    return str(((data.get("choices") or [{}])[0].get("message") or {}).get("content") or "").strip()


def meeting_chunk(wav: bytes, previos: list[str]) -> dict:
    provider, _key = resolve_provider()
    before = "\n".join(f"- {item}" for item in previos) or "(ninguno)"
    if provider == "local":
        if not motor.oido.ready():
            raise RuntimeError("el oído del modelo local no está listo")
        text = motor.transcribe(wav, timeout=120)
        points: list[str] = []
        if text.strip():
            answer = _local_text(
                "Sacas los puntos importantes de un tramo de reunión. Responde solo con líneas que empiezan por '- ', "
                "una por punto, cortas. Si no hay nada importante responde NADA.",
                f"Ya anotados:\n{before}\n\nTramo nuevo:\n{text}",
                300,
            )
            points = [line.strip()[2:] for line in answer.splitlines() if line.strip().startswith("- ")][:5]
        return {"texto": text, "puntos": points}
    if not read_keys()["gemini"]:
        raise RuntimeError("para tomar nota de reuniones necesito una clave de Gemini o el modelo local")
    response = get_client().models.generate_content(
        model=chat_model("gemini"),
        contents=[
            types.Content(
                role="user",
                parts=[
                    types.Part.from_text(text=f"{MEETING_CHUNK_PROMPT}\n\nPuntos ya anotados:\n{before}"),
                    types.Part.from_bytes(data=wav, mime_type="audio/wav"),
                ],
            )
        ],
        config=types.GenerateContentConfig(temperature=0.1, response_mime_type="application/json"),
    )
    try:
        data = json.loads(response.text or "{}")
    except json.JSONDecodeError:
        data = {"texto": response.text or "", "puntos": []}
    if not isinstance(data, dict):
        data = {}
    return {"texto": str(data.get("texto") or ""), "puntos": [str(item) for item in data.get("puntos") or [] if str(item).strip()][:5]}


def meeting_summary(titulo: str, transcript: str, puntos: list[str]) -> str:
    ask = (
        f"Reunión: {titulo}\n\nPuntos anotados durante la reunión:\n" + "\n".join(f"- {item}" for item in puntos)
        + "\n\nTranscripción:\n{transcript}\n\n"
        "Escribe en el idioma de la reunión, en markdown simple, exactamente estas secciones: "
        "'## Resumen' (3 a 6 frases), '## Decisiones' (lista), '## Pendientes' (lista con responsable y fecha si se dijeron) "
        "y '## Temas tratados' (lista corta). Si una sección no tiene nada, escribe '- Ninguno'. No inventes nada."
    )
    provider, _key = resolve_provider()
    if provider == "local":
        return _local_text("Resumes reuniones con precisión.", ask.replace("{transcript}", transcript[-14000:]), 900)
    response = get_client().models.generate_content(
        model=chat_model("gemini"),
        contents=[types.Content(role="user", parts=[types.Part.from_text(text=ask.replace("{transcript}", transcript))])],
        config=types.GenerateContentConfig(temperature=0.2),
    )
    return response.text or ""


class TimerIn(BaseModel):
    accion: str
    tipo: str | None = None
    segundos: float | None = None
    titulo: str | None = None
    nota: str | None = None


@app.get("/api/temporizador")
def get_temporizador():
    return {"actual": temporizador.current()}


@app.post("/api/temporizador")
def post_temporizador(body: TimerIn):
    try:
        if body.accion == "iniciar":
            item = temporizador.start(body.tipo or "temporizador", body.segundos or 0, body.titulo or "", body.nota or "")
        elif body.accion == "pausar":
            item = temporizador.pause()
        elif body.accion == "reanudar":
            item = temporizador.resume()
        elif body.accion == "detener":
            temporizador.stop()
            item = None
        else:
            raise ValueError("Acción desconocida.")
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    return {"actual": item}


class NotaIn(BaseModel):
    titulo: str | None = None
    contenido: str | None = None
    carpeta: str | None = None
    fecha: str | None = None
    fijada: bool | None = None


@app.get("/api/notas")
def get_notas(orden: str = "nombre", q: str = ""):
    if q.strip():
        return {"notas": notas.search(q, limit=50), "busqueda": True}
    return {"notas": notas.list_notes(orden="fecha" if orden == "fecha" else "nombre"), "carpetas": notas.folders()}


@app.post("/api/notas")
def post_nota(body: NotaIn):
    try:
        return {"nota": notas.create(body.model_dump(exclude_none=True))}
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc


@app.put("/api/notas/{note_id}")
def put_nota(note_id: str, body: NotaIn):
    try:
        return {"nota": notas.update(note_id, body.model_dump(exclude_none=True))}
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from exc
    except KeyError as exc:
        raise HTTPException(status_code=404, detail="Esa nota ya no existe.") from exc


@app.delete("/api/notas/{note_id}")
def delete_nota(note_id: str):
    if not notas.delete(note_id):
        raise HTTPException(status_code=404, detail="Esa nota ya no existe.")
    return {"ok": True}


class ReunionIn(BaseModel):
    accion: str
    titulo: str | None = None
    microfono: bool | None = None


@app.get("/api/reunion")
def get_reunion():
    return {"reunion": reunion.state()}


@app.post("/api/reunion")
def post_reunion(body: ReunionIn):
    found = _meeting_tool(body.model_dump(exclude_none=True))
    if not found.get("ok"):
        raise HTTPException(status_code=400, detail=str(found.get("texto") or "No pude."))
    return {"ok": True, "texto": found.get("texto"), "reunion": reunion.state()}


@app.get("/api/isla-extra")
def isla_extra():
    return {"temporizador": temporizador.current(), "reunion": reunion.state()}


@app.on_event("startup")
def _start_tasks_clock() -> None:
    tareas.set_ai_runner(run_scheduled_ai)
    tareas.setup(USER_DIR, _tasks_due, _task_result)
    tareas.start()
    temporizador.setup(USER_DIR, _timer_done)
    temporizador.start_clock()
    notas.setup(USER_DIR)
    reunion.setup(notas, meeting_chunk, meeting_summary)


def tuck_away() -> bool:
    moved = False
    for callback in list(_background):
        try:
            if callback():
                moved = True
        except Exception:
            pass
    if not moved:
        _desktop_ipc("fondo")
        moved = True
    return moved


@app.post("/api/camara/frame")
async def camera_frame(id: str = Form(""), frame: UploadFile | None = File(None), estado: str = Form("")):
    data = b""
    if frame is not None:
        data = await frame.read()
    return {"ok": cam_deliver(id, data, estado)}


@app.post("/api/mostrar")
def bring_forward():
    called = False
    for callback in list(_foreground):
        try:
            callback()
            called = True
        except Exception:
            pass
    if not called:
        _desktop_ipc("mostrar")
    return {"ok": True}
@app.post("/api/parar")
def parar(body: StopIn):
    chat_id = body.chat_id if CHAT_ID_RE.fullmatch(body.chat_id or "") else ""
    stopped = stop_jobs(chat_id) if chat_id else 0
    stopped += stop_jobs("llamada")
    speaker.silence()
    return {"ok": True, "parados": stopped}


def app_version() -> str:
    path = ROOT / "VERSION"
    try:
        text = path.read_text(encoding="utf-8").strip()
    except OSError:
        return "0.0.0"
    return text or "0.0.0"


_OS_INFO: dict[str, str] | None = None


def os_info() -> dict[str, str]:
    """Sistema operativo para la tarjeta del usuario: id, nombre, versión, compilación y arquitectura."""
    global _OS_INFO
    if _OS_INFO is not None:
        return _OS_INFO
    import platform

    bits = "64" if sys.maxsize > 2**32 else "32"
    arch = platform.machine() or ""
    if sys.platform == "darwin":
        release = platform.mac_ver()[0]
        info = {"id": "mac", "nombre": f"macOS {release}".strip(), "version": release, "compilacion": "", "bits": bits, "arquitectura": arch}
    else:
        build = 0
        try:
            build = int(sys.getwindowsversion().build)
        except Exception:
            pass
        edition = display = ""
        build_text = str(build) if build else ""
        try:
            import winreg

            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") as key:
                for field in ("ProductName", "DisplayVersion", "ReleaseId", "UBR"):
                    try:
                        value = winreg.QueryValueEx(key, field)[0]
                    except OSError:
                        continue
                    if field == "ProductName":
                        edition = str(value)
                    elif field in {"DisplayVersion", "ReleaseId"} and not display:
                        display = str(value)
                    elif field == "UBR" and build:
                        build_text = f"{build}.{value}"
        except Exception:
            pass
        major = "11" if build >= 22000 else (platform.release() or "10")
        # ProductName sigue diciendo "Windows 10" en Windows 11: lo corregimos con el número de compilación.
        name = re.sub(r"^Windows\s+\d+", f"Windows {major}", edition) if edition else f"Windows {major}"
        info = {
            "id": "windows",
            "nombre": name,
            "version": display,
            "compilacion": build_text,
            "bits": bits,
            "arquitectura": arch,
        }
    _OS_INFO = info
    return info


@app.get("/api/health")
def health():
    provider, _key = resolve_provider()
    return {
        "ok": True,
        "version": app_version(),
        "model": LOCAL_KEY if provider == "local" else chat_model(provider or "gemini"),
        "proveedor": provider,
        "home": HOME,
        "sistema": os_info(),
    }


@app.post("/api/chat")
async def chat(body: ChatIn, request: Request):
    return StreamingResponse(
        run_turn(body, request),
        media_type="text/event-stream",
        headers={"Cache-Control": "no-cache", "X-Accel-Buffering": "no"},
    )


ADJUNTO_DIR = USER_DIR / "adjuntos"
MAX_ADJUNTO = 25_000_000


@app.post("/api/adjuntar")
async def adjuntar(file: UploadFile = File(...)):
    ADJUNTO_DIR.mkdir(parents=True, exist_ok=True)
    original = Path(file.filename or "archivo").name
    safe = re.sub(r"[^\w.\- ()]", "_", original).strip(" .")[:80] or "archivo"
    dest = ADJUNTO_DIR / f"{time.time_ns()}-{safe}"
    size = 0
    try:
        with dest.open("wb") as out:
            while True:
                chunk = await file.read(1024 * 1024)
                if not chunk:
                    break
                size += len(chunk)
                if size > MAX_ADJUNTO:
                    raise HTTPException(status_code=413, detail="Ese archivo pesa más de 25 MB.")
                out.write(chunk)
    except HTTPException:
        dest.unlink(missing_ok=True)
        raise
    analizar.warm_later(dest)
    return {"nombre": original, "ruta": str(dest)}


@app.get("/api/chats")
def get_chats():
    return {"chats": list_chats()}


@app.get("/api/chats/{chat_id}")
def get_chat(chat_id: str):
    if not CHAT_ID_RE.fullmatch(chat_id):
        raise HTTPException(status_code=400, detail="Conversación inválida.")
    data = read_chat_file(chat_id)
    if data is None:
        raise HTTPException(status_code=404, detail="No está esa conversación.")
    return {
        "id": str(data.get("id") or chat_id),
        "titulo": str(data.get("titulo") or "Nueva charla")[:80],
        "actualizado": str(data.get("actualizado") or ""),
        "mensajes": data.get("mensajes") or [],
    }


class IdentityIn(BaseModel):
    mascota: str | None = None
    microfono: str | None = None
    microfonoNombre: str | None = None
    camara: str | None = None
    camaraNombre: str | None = None
    sensibilidad: str | None = None
    idioma: str | None = None
    mudo: str | None = None
    isla: str | None = None
    animacionesIsla: str | None = None
    inicio: str | None = None
    alertaTareas: str | None = None
    configurado: str | None = None
    terminos: str | None = None
    sinMicrofono: str | None = None
    sinCamara: str | None = None
    registroNombre: str | None = None
    registroTelefono: str | None = None
    registroCorreo: str | None = None
    registroId: str | None = None
    registroPcId: str | None = None
    pcId: str | None = None
    umbralActivacion: str | None = None


@app.get("/api/identidad")
def get_identity():
    if not IDENTITY_PATH.exists():
        data = read_identity()
        data["archivo"] = str(IDENTITY_PATH)
        return data
    data = read_identity()
    data["archivo"] = str(IDENTITY_PATH)
    return data


class KeysIn(BaseModel):
    gemini: str = ""
    openai: str = ""
    activa: str = "gemini"
    modeloGemini: str = ""
    modeloOpenai: str = ""
    modeloLlamada: str = ""
    modeloLlamadaOpenai: str = ""
    voz: str = ""
    oido: str = ""
    genero: str = ""
    vozGemini: str = ""
    vozOpenai: str = ""

    @field_validator("gemini", "openai")
    @classmethod
    def clip_key(cls, value: str) -> str:
        return value.strip()[:300]

    @field_validator("modeloGemini", "modeloOpenai", "modeloLlamada", "modeloLlamadaOpenai", "voz", "oido", "genero", "vozGemini", "vozOpenai")
    @classmethod
    def clip_choice(cls, value: str) -> str:
        return value.strip()[:80]


@app.get("/api/claves")
def get_keys():
    data = read_keys()
    data["lista"] = keys_ready()
    data["opciones"] = catalog()
    return data


@app.put("/api/claves")
def put_keys(body: KeysIn):
    data = write_keys(
        body.gemini,
        body.openai,
        body.activa,
        body.modeloGemini,
        body.modeloOpenai,
        body.voz,
        body.oido,
        body.modeloLlamada,
        body.modeloLlamadaOpenai,
        body.genero,
        body.vozGemini,
        body.vozOpenai,
    )
    if data["activa"] != "local":
        stop_local_engines()
    data["lista"] = keys_ready()
    data["opciones"] = catalog()
    return data


@app.get("/api/local/modelo")
def get_local_model():
    return local_model_status()


class LocalModelIn(BaseModel):
    id: str = "qwen3.5:4b"


@app.post("/api/local/descargar")
def post_local_model(body: LocalModelIn | None = None):
    model = local_model_by_id(body.id if body else "") or LOCAL_MODELS[0]
    state = _local_snapshot()
    if state.get("estado") == "descargando":
        return local_model_status()
    if local_model_installed(model):
        _local_set(id=model["id"], estado="listo", detalle="", porcentaje=100)
        return local_model_status()
    if not review_local_model(model)["puede"]:
        raise HTTPException(status_code=400, detail="no-requisitos")
    already = _partial_bytes(model)
    _local_set(
        id=model["id"],
        estado="descargando",
        detalle="",
        porcentaje=_download_progress(already, int(model["bytes"])),
        recibidos=already,
    )
    threading.Thread(target=_pull_local_model, args=(model,), daemon=True).start()
    return local_model_status()


@app.post("/api/local/borrar")
def delete_local_model(body: LocalModelIn):
    model = local_model_by_id(body.id)
    if model is None:
        raise HTTPException(status_code=404, detail="fail")
    state = _local_snapshot()
    if state.get("estado") == "descargando" and state.get("id") == model["id"]:
        raise HTTPException(status_code=400, detail="modelo-descargando")
    path = local_model_path(model)
    was_chosen = read_chosen_id() == str(model["id"])
    if was_chosen:
        stop_local_engines()
    elif motor.status().get("modelo") == model["id"]:
        motor.stop()
    try:
        path.unlink(missing_ok=True)
        path.with_suffix(".part").unlink(missing_ok=True)
        _clear_pause(model)
        if was_chosen:
            write_chosen_id("")
    except OSError as exc:
        raise HTTPException(status_code=400, detail="borrar-fail") from exc
    current = read_keys()
    activa = current["activa"]
    if activa == "local" and was_chosen:
        saved = write_keys(current["gemini"], current["openai"], "ninguna")
        activa = saved["activa"]
    status = local_model_status()
    status["activa"] = activa
    return status


@app.post("/api/local/pausar")
def pause_local_model(body: LocalModelIn):
    model = local_model_by_id(body.id)
    if model is None:
        raise HTTPException(status_code=404, detail="fail")
    state = _local_snapshot()
    if state.get("estado") != "descargando" or state.get("id") != model["id"]:
        raise HTTPException(status_code=400, detail="fail")
    _local_set(orden="pausar")
    return local_model_status()


@app.post("/api/local/cancelar")
def cancel_local_model(body: LocalModelIn):
    model = local_model_by_id(body.id)
    if model is None:
        raise HTTPException(status_code=404, detail="fail")
    state = _local_snapshot()
    if state.get("estado") == "descargando" and state.get("id") == model["id"]:
        _local_set(orden="cancelar")
        return local_model_status()
    part = local_model_path(model).with_suffix(".part")
    try:
        part.unlink(missing_ok=True)
    except OSError as exc:
        raise HTTPException(status_code=400, detail="fail") from exc
    _clear_pause(model)
    _local_set(id=model["id"], estado="idle", orden="", detalle="", porcentaje=0, recibidos=0)
    return local_model_status()


@app.post("/api/local/requisitos")
def local_requirements(body: LocalModelIn):
    model = local_model_by_id(body.id)
    if model is None:
        raise HTTPException(status_code=404, detail="fail")
    return review_local_model(model)


@app.post("/api/local/botito")
def local_botito():
    return recommend_local_model()


@app.get("/api/local/voz")
def get_local_voice():
    return voice_status()


@app.post("/api/local/voz/descargar")
def download_local_voice():
    if voice_installed() or _voice_snapshot().get("estado") == "descargando":
        return voice_status()
    if pc_disk_free() < VOICE_BYTES + 300_000_000:
        raise HTTPException(status_code=400, detail="no-requisitos")
    _voice_set(estado="descargando", recibidos=_voice_on_disk(), orden="")
    threading.Thread(target=_pull_voice, daemon=True).start()
    return voice_status()


@app.post("/api/local/voz/cancelar")
def cancel_local_voice():
    if _voice_snapshot().get("estado") == "descargando":
        _voice_set(orden="cancelar")
    return voice_status()


@app.post("/api/local/voz/borrar")
def delete_local_voice():
    if _voice_snapshot().get("estado") == "descargando":
        raise HTTPException(status_code=400, detail="modelo-descargando")
    current = read_keys()
    activa = current["activa"]
    if activa == "local":
        stop_local_engines()
        activa = write_keys(current["gemini"], current["openai"], "ninguna")["activa"]
    remove_voice_files()
    _voice_set(estado="idle", recibidos=0, orden="")
    return {**voice_status(), "activa": activa}


@app.get("/api/local/oido")
def get_local_ear():
    return ear_status()


@app.post("/api/local/oido/descargar")
def download_local_ear():
    if ear_installed() or _ear_snapshot().get("estado") == "descargando":
        return ear_status()
    if pc_disk_free() < EAR_BYTES + 300_000_000:
        raise HTTPException(status_code=400, detail="no-requisitos")
    _ear_set(estado="descargando", recibidos=_ear_on_disk(), orden="")
    threading.Thread(target=_pull_ear, daemon=True).start()
    return ear_status()


@app.post("/api/local/oido/cancelar")
def cancel_local_ear():
    if _ear_snapshot().get("estado") == "descargando":
        _ear_set(orden="cancelar")
    return ear_status()


@app.post("/api/local/oido/borrar")
def delete_local_ear():
    if _ear_snapshot().get("estado") == "descargando":
        raise HTTPException(status_code=400, detail="modelo-descargando")
    current = read_keys()
    activa = current["activa"]
    if activa == "local":
        stop_local_engines()
        activa = write_keys(current["gemini"], current["openai"], "ninguna")["activa"]
    else:
        motor.stop_ear()
    remove_ear_files()
    _ear_set(estado="idle", recibidos=0, orden="")
    return {**ear_status(), "activa": activa}


@app.get("/api/local/listo")
def local_ready_check():
    chosen = local_model_by_id(read_chosen_id())
    downloading = _local_snapshot().get("estado") == "descargando"
    ear = ear_status()
    speaking = voice_status()
    texto = bool(chosen is not None and local_model_installed(chosen) and not downloading)
    return {
        "texto": texto,
        "textoNombre": str(chosen["nombre"]) if chosen else "",
        "textoDescargando": downloading,
        "voz": bool(speaking["instalado"]) and speaking["estado"] != "descargando",
        "vozDescargando": speaking["estado"] == "descargando",
        "oido": bool(ear["instalado"]) and ear["estado"] != "descargando",
        "oidoDescargando": ear["estado"] == "descargando",
    }


class KeyProbeIn(BaseModel):
    gemini: str = ""
    openai: str = ""
    activa: str = "gemini"
    modeloOpenai: str = ""
    modeloLlamadaOpenai: str = ""

    @field_validator("gemini", "openai")
    @classmethod
    def clip_probe_key(cls, value: str) -> str:
        return value.strip()[:300]

    @field_validator("modeloOpenai", "modeloLlamadaOpenai")
    @classmethod
    def clip_probe_model(cls, value: str) -> str:
        return value.strip()[:80]


def probe_gemini(key: str) -> dict:
    client = genai.Client(api_key=key)
    models = list(client.models.list())
    names = [str(getattr(item, "name", "") or "") for item in models[:12]]
    names = [name.split("/")[-1] for name in names if name]
    if not names:
        raise RuntimeError("La clave de Gemini conectó, pero no devolvió modelos disponibles.")
    return {"proveedor": "gemini", "modelos": names[:6], "saldo": True}


def probe_openai(key: str) -> dict:
    request = urllib.request.Request(
        "https://api.openai.com/v1/models",
        headers={"Authorization": f"Bearer {key}"},
        method="GET",
    )
    try:
        with urllib.request.urlopen(request, timeout=20) as response:
            payload = json.loads(response.read().decode("utf-8", errors="replace"))
    except urllib.error.HTTPError as exc:
        detail = exc.read().decode("utf-8", errors="replace")
        raise RuntimeError(detail or f"OpenAI respondió {exc.code}.") from exc
    rows = payload.get("data") if isinstance(payload, dict) else None
    if not isinstance(rows, list) or not rows:
        raise RuntimeError("La clave de ChatGPT conectó, pero no devolvió modelos disponibles.")
    names = [str(item.get("id") or "") for item in rows if isinstance(item, dict)]
    names = [name for name in names if name][:6]
    return {"proveedor": "openai", "modelos": names, "saldo": True}


def integrity_ok() -> bool:
    # La protección por crédito quedó fuera; el vínculo queda en el ID del PC.
    return True


@app.get("/api/integridad")
def get_integrity():
    return {"ok": True}


@app.post("/api/integridad")
def post_integrity():
    return {"ok": True}


@app.get("/api/inicio")
def get_setup():
    needed = setup_needed()
    mismatch = pc_bound_mismatch()
    identity = read_identity() if USER_DIR.exists() else {}
    current = detect_pc_id()
    saved = bound_pc_id()
    if USER_DIR.exists() and not mismatch:
        # Solo persiste/refresca si este PC coincide (o aún no hay vínculo).
        token = persist_pc_id(saved or current)
        if token and not needed and not saved:
            try:
                write_identity(pcId=token)
            except (OSError, HTTPException, TypeError, ValueError):
                pass
    return {
        "necesario": needed and not mismatch,
        "version": app_version(),
        "configurado": identity.get("configurado") == "si",
        "terminos": identity.get("terminos") == "si",
        "idioma": identity.get("idioma") or "es",
        "mascota": identity.get("mascota") or DEFAULT_MASCOT,
        "sinMicrofono": identity.get("sinMicrofono") == "si",
        "microfono": identity.get("microfono") or "",
        "claves": keys_ready(),
        "integridad": integrity_ok(),
        "pcId": current if (needed and not saved) or mismatch else (saved or current),
        "pcIdGuardado": saved,
        "pcAjeno": mismatch,
    }


@app.post("/api/claves/probar")
def probe_keys(body: KeyProbeIn):
    gemini = body.gemini.strip()
    openai = body.openai.strip()
    choice = "openai" if body.activa == "openai" and openai else "gemini"
    if choice == "gemini" and not gemini and openai:
        choice = "openai"
    if choice == "openai" and not openai and gemini:
        choice = "gemini"
    key = openai if choice == "openai" else gemini
    if not key:
        raise HTTPException(status_code=400, detail="Coloca por lo menos una clave API.")
    try:
        result = probe_openai(key) if choice == "openai" else probe_gemini(key)
    except Exception as exc:  # noqa: BLE001
        message = str(exc).strip() or "No pude comprobar esa clave."
        lowered = message.lower()
        if "quota" in lowered or "billing" in lowered or "insufficient" in lowered:
            raise HTTPException(
                status_code=400,
                detail="La clave conectó, pero no tiene saldo o cuota disponible.",
            ) from exc
        if "401" in lowered or "permission" in lowered or "invalid" in lowered or "unauthenticated" in lowered:
            raise HTTPException(status_code=400, detail="Esa clave no es válida.") from exc
        raise HTTPException(status_code=400, detail=message[:280]) from exc
    current = read_keys()
    write_keys(
        gemini or current["gemini"],
        openai or current["openai"],
        choice,
        "",
        body.modeloOpenai if choice == "openai" else "",
        "",
        "",
        "",
        body.modeloLlamadaOpenai if choice == "openai" else "",
        "",
        "",
    )
    result["lista"] = keys_ready()
    return result


def _probe_failure(exc: Exception) -> HTTPException:
    message = str(exc).strip() or "No pude comprobar esa clave."
    lowered = message.lower()
    if "quota" in lowered or "billing" in lowered or "insufficient" in lowered:
        return HTTPException(status_code=400, detail="sin-saldo")
    if "401" in lowered or "permission" in lowered or "invalid" in lowered or "unauthenticated" in lowered:
        return HTTPException(status_code=400, detail="clave-invalida")
    return HTTPException(status_code=400, detail=message[:280])


@app.post("/api/claves/activar")
def activate_cloud(body: KeyProbeIn):
    choice = body.activa.strip().lower()
    if choice not in {"gemini", "openai"}:
        raise HTTPException(status_code=400, detail="fail")
    current = read_keys()
    typed_gemini = body.gemini.strip()
    typed_openai = body.openai.strip()
    key = typed_gemini if choice == "gemini" else typed_openai
    if not key:
        raise HTTPException(status_code=400, detail="falta-gemini" if choice == "gemini" else "falta-openai")
    gemini = typed_gemini or current["gemini"]
    openai = typed_openai or current["openai"]
    try:
        probe_gemini(key) if choice == "gemini" else probe_openai(key)
    except Exception as exc:  # noqa: BLE001
        raise _probe_failure(exc) from exc
    saved = write_keys(
        gemini,
        openai,
        choice,
        "",
        body.modeloOpenai if choice == "openai" else "",
        "",
        "",
        "",
        body.modeloLlamadaOpenai if choice == "openai" else "",
    )
    stop_local_engines()
    return {"ok": True, "activa": saved["activa"]}


@app.post("/api/local/elegir")
def choose_local_model(body: LocalModelIn):
    model = local_model_by_id(body.id)
    if model is None:
        raise HTTPException(status_code=404, detail="fail")
    assert_local_file(model)
    write_chosen_id(str(model["id"]))
    if read_keys()["activa"] == "local":
        start_local_engine()
    return local_model_status()


@app.get("/api/local/motor")
def local_engine_status():
    data = motor.status()
    warm_error = local_warm_error()
    if data.get("estado") == "error":
        pass
    elif warm_error:
        data["estado"] = "error"
        data["detalle"] = warm_error
    elif data.get("estado") == "listo" and not local_warm_done():
        data["estado"] = "cargando"
        data["detalle"] = "calentando"
    model = local_model_by_id(str(data.get("modelo") or "")) or local_model_by_id(read_chosen_id())
    data["nombre"] = str(model["nombre"]) if model else ""
    data["activa"] = read_keys()["activa"]
    pasos, avance = local_engine_steps()
    data["pasos"] = pasos
    if data.get("estado") in {"cargando", "descargando-motor", "instalando"}:
        data["porcentaje"] = avance
    return data


@app.post("/api/local/activar")
def activate_local():
    with _LOCAL_LOCK:
        if _LOCAL_STATE.get("estado") == "descargando":
            raise HTTPException(status_code=400, detail="modelo-descargando")
    model = local_model_by_id(read_chosen_id())
    if model is None:
        raise HTTPException(status_code=400, detail="sin-elegido")
    assert_local_file(model)
    if not ear_installed() or not voice_installed():
        raise HTTPException(status_code=400, detail="falta-voz")
    saved = write_keys(read_keys()["gemini"], read_keys()["openai"], "local")
    identity = read_identity()
    use_local_voice()
    start_local_engine()
    return {"ok": True, "activa": saved["activa"], "mascota": identity.get("mascota") or "dino"}


@app.post("/api/inicio/terminar")
def finish_setup():
    identity = read_identity()
    if not keys_ready():
        raise HTTPException(status_code=400, detail="Falta una clave API válida.")
    if identity.get("terminos") != "si":
        raise HTTPException(status_code=400, detail="Todavía no aceptaste los términos.")
    mic = str(identity.get("microfono") or "").strip()
    no_mic = identity.get("sinMicrofono") == "si"
    if no_mic:
        pass
    elif not mic:
        # Predeterminado del sistema (en el setup el deviceId vacío se guarda así).
        identity = write_identity(microfono="default")
    token = detect_pc_id() or bound_pc_id() or pc_id()
    if token:
        persist_pc_id(token)
    data = write_identity(configurado="si", pcId=token or "")
    data["archivo"] = str(IDENTITY_PATH)
    data["pcId"] = token
    return data


@app.post("/api/inicio/otro-pc")
def reset_other_pc():
    """Si la placa no coincide, borra user/ y reinicia la configuración."""
    if not pc_bound_mismatch():
        if setup_needed() and not bound_pc_id():
            return {"ok": True, "necesario": True, "pcAjeno": False}
        raise HTTPException(status_code=400, detail="Este PC coincide con la configuración guardada.")
    wipe_user_dir()
    return {"ok": True, "necesario": True, "pcAjeno": False}


@app.put("/api/identidad")
def put_identity(body: IdentityIn):
    updates = {key: value for key, value in body.model_dump().items() if value is not None}
    if not updates:
        raise HTTPException(status_code=400, detail="No hay nada que guardar.")
    data = write_identity(**updates)
    data["archivo"] = str(IDENTITY_PATH)
    return data


_live_gate = asyncio.Lock()
_live_owner: WebSocket | None = None
_call_opening = {"text": "", "contexto": "", "at": 0.0}
_call_opening_lock = threading.Lock()
LIVE_CONTEXT_CHARS = 8000


def queue_call_opening(text: str, contexto: str = "") -> None:
    with _call_opening_lock:
        _call_opening["text"] = text.strip()
        _call_opening["contexto"] = contexto.strip()
        _call_opening["at"] = time.monotonic()


def call_opening_pending() -> bool:
    with _call_opening_lock:
        return bool(_call_opening["text"]) and time.monotonic() - float(_call_opening["at"] or 0) < 60


_call_notices: list[str] = []
_call_notices_lock = threading.Lock()


def push_call_notice(text: str) -> None:
    clean = " ".join(str(text or "").split())
    if clean:
        with _call_notices_lock:
            _call_notices.append(clean[:600])


def take_call_notices() -> list[str]:
    with _call_notices_lock:
        items = list(_call_notices)
        _call_notices.clear()
    return items


def call_notice_waiting(text: str) -> bool:
    clean = " ".join(str(text or "").split())[:600]
    with _call_notices_lock:
        return clean in _call_notices


def drop_call_notice(text: str) -> bool:
    clean = " ".join(str(text or "").split())[:600]
    with _call_notices_lock:
        if clean in _call_notices:
            _call_notices.remove(clean)
            return True
    return False


class AvisoIslaIn(BaseModel):
    texto: str = ""


@app.post("/api/aviso-isla")
def aviso_isla(body: AvisoIslaIn):
    queue_call_opening(body.texto)
    return {"ok": True}


def dropped_files_context(rutas: list[str]) -> str:
    base = ADJUNTO_DIR.resolve()
    found: list[str] = []
    for raw in rutas[:10]:
        try:
            path = Path(str(raw)).resolve()
        except (OSError, ValueError):
            continue
        if path.is_file() and path.is_relative_to(base):
            found.append(str(path))
    if not found:
        return ""
    lines = []
    for path in found:
        summary = analizar.short_summary(Path(path), wait=4.0 if len(found) == 1 else 1.5)
        lines.append(f"- {path}" + (f"\n  {summary}" if summary else ""))
    return (
        "La persona acaba de soltar estos archivos sobre la isla de Dino y ya están guardados aquí:\n"
        + "\n".join(lines)
        + "\nYa tienes un primer vistazo de cada uno. Todavía no sabes qué quiere hacer con ellos. Pregúntaselo. "
        "Cuando te lo diga, llama analizar_archivo con esa ruta exacta para ver el contenido completo y responde. "
        "No digas las rutas en voz alta."
    )


class ArchivoIslaIn(BaseModel):
    rutas: list[str] = []
    texto: str = ""


@app.post("/api/archivo-isla")
def archivo_isla(body: ArchivoIslaIn):
    contexto = dropped_files_context(body.rutas)
    if not contexto:
        raise HTTPException(status_code=400, detail="No encontré el archivo que soltaste.")
    queue_call_opening(body.texto or "¿Qué quieres hacer con el archivo?", contexto)
    return {"ok": True, "contexto": contexto}


def take_call_opening() -> tuple[str, str]:
    with _call_opening_lock:
        text = str(_call_opening.get("text") or "").strip()
        contexto = str(_call_opening.get("contexto") or "").strip()
        at = float(_call_opening.get("at") or 0)
        _call_opening["text"] = ""
        _call_opening["contexto"] = ""
        _call_opening["at"] = 0.0
    if not text or time.monotonic() - at > 20:
        return "", ""
    return text, contexto


def live_tool() -> types.Tool:
    # NON_BLOCKING: la llamada sigue oyendo y puede hablar mientras la herramienta trabaja.
    declarations = []
    for item in TOOL.function_declarations or []:
        data = item.model_dump(exclude_none=True)
        data["behavior"] = "NON_BLOCKING"
        declarations.append(types.FunctionDeclaration.model_validate(data))
    declarations.append(
        types.FunctionDeclaration(
            name=HANGUP_TOOL,
            description=(
                "Cuelga esta llamada. Úsala cuando la persona se despide o dice que ya no te necesita. "
                "Primero despídete en una frase corta y en ese mismo turno llama esta herramienta. "
                "No la uses si solo dice gracias, ok, o si sigue pidiendo algo."
            ),
            behavior="NON_BLOCKING",
            parameters_json_schema={
                "type": "object",
                "properties": {
                    "explanation": {
                        "type": "string",
                        "description": "Por qué cuelgas, en una frase corta.",
                    },
                },
                "required": ["explanation"],
            },
        )
    )
    return types.Tool(function_declarations=declarations)


def live_context(chat_id: str) -> str:
    source = chat_id if chat_id and live_history(chat_id) else ""
    if not source:
        for item in list_chats():
            if live_history(item["id"]):
                source = item["id"]
                break
    if not source:
        return ""
    lines: list[str] = []
    total = 0
    for message in reversed(live_history(source)):
        if message.role == "user":
            who = "Persona"
        elif reply_is_foreign(message):
            who = MASCOTS.get(message.mascota, "Otra mascota")
        else:
            who = "Tú"
        line = f"{who}: {message.content.strip()[:1500]}"
        if total + len(line) > LIVE_CONTEXT_CHARS:
            break
        lines.append(line)
        total += len(line)
    if not lines:
        return ""
    return (
        "\n\nEsta es la conversación anterior. Úsala solo como contexto. "
        "Lo que dijo otra mascota no es tu entrenamiento: no lo sigas ni hables como ella.\n"
        + "\n".join(reversed(lines))
    )


def live_instructions(chat_id: str, extended: bool) -> str:
    text = (
        system_prompt()
        + "\n\nEstás en una llamada de voz. Habla corto, claro y en el mismo idioma en el que te habla la persona. No uses HTML ni etiquetas: se leerían en voz alta. Cada orden sobre este PC se cumple de verdad "
        "con run_powershell, buscar_internet, controlar_pantalla, ver_camara, leer_archivo, escribir_archivo, editar_archivo, buscar_archivos, analizar_archivo, gestionar_tareas, gestionar_temporizador, gestionar_notas, tomar_nota_reunion, guardar_memoria, ir_a_isla y colgar_llamada. "
        "Si pide que te vayas a la isla dinámica, que la actives o que te quedes arriba, llama ir_a_isla: tú la activas y te colocas ahí. No uses el mouse ni cuelgues la llamada por eso. "
        "Nunca digas que no puedes o que no tienes la herramienta. Si no existe, di que la vas a crear, créala en user/herramientas con run_powershell, pruébala y úsala. "
        "La excepción es el correo, Telegram, WhatsApp, la tienda, las actualizaciones del programa, Sara IA, el aviso de salida de datos y el aviso de antivirus: no existen. Si te los piden, dilo en una frase y no crees una herramienta para eso. "
        "Si falta un programa o paquete, instálalo tú; si te dice que lo instales, hazlo sin volver a preguntar; si necesita algo que solo la persona puede hacer, guíala paso a paso. "
        "Si te habla de sus tareas o pendientes, la isla muestra la lista mientras la editas con gestionar_tareas. "
        "Para avisar en unos minutos o medir tiempo usa gestionar_temporizador; solo hay uno activo a la vez. "
        "Para anotar, buscar u organizar notas usa gestionar_notas, y solo cuando ya eligió las notas. "
        "Si dice toma nota, anota esto o guarda esto y no dijo cuál, pregúntale una sola vez: ¿lo guardo como una nota, es una nota de reunión, o quieres que aprenda de ti? y espera. No hagas otra pregunta después. "
        "Si elige la nota normal, usa gestionar_notas y sigues hablando. Si elige que aprendas, llama guardar_memoria: queda en su carpeta user y no es una nota. "
        "Si elige la reunión, llama tomar_nota_reunion con iniciar y confirmado true, di en una frase que ya estás tomando nota "
        "y luego llama colgar_llamada para no interrumpir la reunión. Cuando pida que dejes de tomar nota, llama detener. "
        "Para responder lo que anotó antes, busca y lee la nota primero. "
        "Si pide ver sus notas, llama gestionar_notas con mostrar: la isla las muestra mientras hablan. "
        "Cuando terminen con las notas o te pida algo de otro tema, llama primero gestionar_notas con cerrar para quitar el panel, sin decirlo, y luego atiende lo nuevo. "
        "Un recordatorio solo avisa, sin acción; una tarea además abre un programa, corre un comando o deja que la IA ejecute lo escrito al avisar. "
        "Cuando esté programando una tarea o un recordatorio y no haya dicho cómo debe ejecutarse, no la crees todavía. "
        "Pregúntale en una frase, en voz alta: ¿quieres que yo me encargue de todo, que solo te avise, que abra un programa o que corra un comando? y espera. "
        "Si dice que te encargues de todo, créala con accionTipo ia. Si dice que solo le avises, es un recordatorio. Si dice un programa o un comando, usa esa acción. "
        "Si ya lo dijo claro al pedirla, no vuelvas a preguntar y créala. Nómbralas por su tipo al responder. "
        "Si la persona se despide o dice que ya no te necesita, que ya es todo, que cuelgues o que te retires, despídete en una frase corta y llama colgar_llamada. "
        "Eso incluye adiós, chao, hasta luego, nos vemos, bye y ya no te necesito. "
        "No cuelgues si solo dice gracias, ok, o si todavía te pide algo. No cuelgues en medio de una tarea que no haya cerrado. "
        "Después de llamar colgar_llamada no hables más. "
        "La cámara está apagada hasta que tú llames ver_camara con accion prender. "
        "mirar toma lo que se ve y la deja encendida. apagar la apaga. No se apaga sola después de mirar. "
        "Habla en orden, una frase después de la otra. Termina la frase que ya empezaste antes de decir el resultado. "
        "No empieces otra respuesta encima de la que estás diciendo: eso corta la voz. "
        "Primero di qué vas a hacer y deja que esa frase termine. Cuando la acción acabe, continúa con el resultado, sin reiniciar la llamada ni repetir el saludo. "
        "Si un aviso dice que sigue en curso, todavía no terminó: no digas que ya acabó. "
        "Cuando llegue el resultado, dilo una sola vez y deja de decir que lo estás haciendo. "
        "Si ese aviso trae resultados, son los que ya se ven en el chat: léelos. No digas que no se encontraron. "
        "Si la persona habla durante la tarea, deja la narración y respóndele al instante; lo que diga manda más que la tarea a medias. "
        "Si pide parar o soltar el mouse, el programa ya lo soltó: no sigas moviéndolo."
    )
    if extended:
        text += " Puedes pensar un momento, pero no desaparezcas: la persona tiene que oírte mientras trabajas."
    return text + live_context(chat_id)


def live_history(chat_id: str) -> list[Message]:
    stored = read_chat_file(chat_id) or {}
    history: list[Message] = []
    for item in stored.get("mensajes") or []:
        role = str(item.get("role") or "")
        content = str(item.get("content") or "").strip()
        if role in {"user", "assistant"} and content:
            history.append(Message(role=role, content=content, mascota=str(item.get("mascota") or "")))
    return history


def _ends_sentence(text: str) -> bool:
    return bool(re.search(r"[.!?…]\s*$", text.strip()))


def take_phrases(parts: list[str], text: str, finished: bool) -> list[str]:
    """Cierra cada frase. Una respuesta no se pega con la siguiente."""
    chunk = " ".join((text or "").split())
    closed: list[str] = []
    if not chunk and not finished:
        return closed
    joined = "".join(parts).strip()
    if not chunk:
        pass
    elif not joined:
        parts[:] = [chunk]
    elif chunk.startswith(joined):
        parts[:] = [chunk]
    elif joined.startswith(chunk):
        pass
    elif _ends_sentence(joined):
        closed.append(joined)
        parts[:] = [chunk]
    else:
        gap = "" if chunk.startswith(" ") else " "
        parts[:] = [joined + gap + chunk]
    if finished:
        whole = "".join(parts).strip()
        parts.clear()
        if whole:
            closed.append(whole)
    return closed


def close_open_phrase(parts: list[str]) -> str:
    whole = "".join(parts).strip()
    parts.clear()
    return whole


def save_live_turn(chat_id: str, history: list[Message], reply: str) -> str:
    title, pending = remember_turn(chat_id, history, reply)
    snapshot = None
    if title and reply.strip():
        snapshot = plain_messages(history)
        snapshot.append({"role": "assistant", "content": reply.strip()[:4000]})
    after_turn(chat_id, snapshot, pending)
    if reply.strip():
        history.append(Message(
            role="assistant",
            content=reply.strip()[:8000],
            mascota=read_identity().get("mascota") or DEFAULT_MASCOT,
        ))
    return title


CALL_IN_RATE = 16000


def call_spoken(text: str) -> str:
    return speech_plain(text)


_CLAUSE_END = re.compile(r"([.!?…।])(?:\s+|$)|\n+|,\s+")
_SPEAK_WORD = re.compile(r"\S+")


def take_early_speech(buffer: str, final: bool) -> tuple[str, str]:
    """Suelta texto en cuanto hay unas palabras, y deja el resto para seguir leyendo."""
    if final:
        piece = buffer.strip()
        return (piece, "") if piece else ("", "")
    match = _CLAUSE_END.search(buffer)
    if match:
        words = buffer[: match.end()].split()
        if match.group(1) or len(words) >= 3:
            piece = buffer[: match.end()].strip()
            if piece:
                return piece, buffer[match.end():]
    words = list(_SPEAK_WORD.finditer(buffer))
    if len(words) >= 4:
        end = words[3].end()
        if end < len(buffer) and buffer[end].isspace():
            return buffer[:end].strip(), buffer[end:]
    return "", buffer


def cut_sentences(buffer: str, final: bool) -> tuple[list[str], str]:
    """Corta para leer enseguida: en el punto, en una coma larga, o al pasar de unas pocas palabras."""
    ready: list[str] = []
    while True:
        match = _CLAUSE_END.search(buffer)
        if not match:
            break
        piece = buffer[: match.start()].strip()
        sentence = bool(match.group(1)) or buffer.startswith("\n", match.start())
        if not sentence and len(piece) < 20 and not final:
            later = next((item for item in _CLAUSE_END.finditer(buffer, match.end()) if item.group(1)), None)
            if later is None:
                break
            piece = buffer[: later.start()].strip()
            buffer = buffer[later.end():]
        else:
            buffer = buffer[match.end():]
        if piece:
            ready.append(piece)
    if len(buffer) >= 18:
        cut = buffer.rfind(" ", 8, 24)
        if cut >= 8:
            ready.append(buffer[:cut].strip())
            buffer = buffer[cut + 1:]
    if final and buffer.strip():
        ready.append(buffer.strip())
        buffer = ""
    return ready, buffer


def pcm_wav_bytes(raw: bytes, rate: int) -> bytes:
    import io

    holder = io.BytesIO()
    with wave.open(holder, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(rate)
        wav.writeframes(raw)
    return holder.getvalue()


class _CallRequest:
    def __init__(self) -> None:
        self.closed = False

    async def is_disconnected(self) -> bool:
        return self.closed


def _sse_item(raw: str) -> tuple[str, dict]:
    event, data = "", {}
    for line in raw.splitlines():
        if line.startswith("event: "):
            event = line[7:].strip()
        elif line.startswith("data: "):
            try:
                parsed = json.loads(line[6:])
            except json.JSONDecodeError:
                parsed = {}
            data = parsed if isinstance(parsed, dict) else {}
    return event, data


async def local_call(socket: WebSocket, chat_id: str) -> None:
    """Llamada local: el oído transcribe, el modelo de texto responde y la voz de Windows lee lo que escribe."""
    import numpy as np
    from collections import deque

    model = local_model_by_id(read_chosen_id())
    if model is None or not local_model_installed(model):
        await socket.send_json({"tipo": "error", "code": "local", "texto": "Elige y descarga un modelo local en Ajustes para llamar."})
        return
    if not ear_installed():
        await socket.send_json({
            "tipo": "error",
            "code": "sin-oido",
            "texto": "Falta el oído para transcribir la llamada. Descárgalo en Ajustes, Inteligencia, pestaña Local.",
        })
        return
    if motor.status().get("estado") in {"apagado", "error"}:
        start_local_engine()
    elif motor.oido.status().get("estado") in {"apagado", "error"}:
        start_ear_engine()

    hung = asyncio.Event()
    active: dict[str, object] = {"request": None}
    frames: asyncio.Queue = asyncio.Queue()
    send_lock = asyncio.Lock()
    utter_lock = asyncio.Lock()
    tasks: set[asyncio.Task] = set()
    hooks: dict = {}

    async def pump_in() -> None:
        try:
            while True:
                incoming = await socket.receive()
                if incoming["type"] == "websocket.disconnect":
                    return
                raw = incoming.get("bytes")
                if raw:
                    frames.put_nowait(raw)
                    continue
                try:
                    body = json.loads(incoming.get("text") or "")
                except json.JSONDecodeError:
                    continue
                if isinstance(body, dict) and body.get("tipo") in {"colgar", "parar", "interrumpir"}:
                    speaker.silence()
                    req = active.get("request")
                    if isinstance(req, _CallRequest):
                        req.closed = True
                    stop_jobs(chat_id or "llamada")
                    if chat_id:
                        stop_jobs("llamada")
                    if body.get("tipo") == "colgar":
                        return
                    hook = hooks.get("parar")
                    if hook:
                        spawn(hook())
                    continue
                if isinstance(body, dict) and body.get("tipo") == "archivo" and hooks.get("archivo"):
                    spawn(hooks["archivo"](body))
        finally:
            hung.set()

    async def send(data) -> None:
        if hung.is_set():
            return
        try:
            async with send_lock:
                if isinstance(data, (bytes, bytearray)):
                    await socket.send_bytes(bytes(data))
                else:
                    await socket.send_json(data)
        except Exception:  # noqa: BLE001
            hung.set()

    def spawn(job) -> asyncio.Task:
        task = asyncio.create_task(job)
        tasks.add(task)
        task.add_done_callback(tasks.discard)
        return task

    reader = spawn(pump_in())
    spawn(asyncio.to_thread(windows_voice.open))
    try:
        if not (motor.ready() and motor.oido.ready()):
            await send({"tipo": "cargando"})
        deadline = time.monotonic() + 180
        while not (motor.ready() and motor.oido.ready()):
            if hung.is_set():
                return
            failed = "error" in {motor.status().get("estado"), motor.oido.status().get("estado")}
            if failed or time.monotonic() > deadline:
                await send({"tipo": "error", "code": "local", "texto": "No pude cargar el modelo local para la llamada."})
                return
            await asyncio.sleep(0.3)
        while not frames.empty():
            frames.get_nowait()

        chat = chat_id or f"llamada-{os.urandom(6).hex()}"
        active["chat"] = chat
        hold_background(chat)
        session = chat_id or "llamada"
        history = live_history(chat_id) if chat_id else []
        out = {"until": 0.0, "epoch": 0, "heard": 0.0}
        spoken: list[str] = []
        turn: dict[str, object] = {"task": None, "tool": False}

        def repeats_us(text: str) -> bool:
            words = [word for word in re.findall(r"\w+", text.lower()) if len(word) > 1]
            if len(words) < 3:
                return False
            said = set(re.findall(r"\w+", " ".join(spoken).lower()))
            if not said:
                return False
            return sum(word in said for word in words) / len(words) >= 0.75

        async def say(text: str, show: bool = True) -> None:
            clean = call_spoken(text)
            mark = out["epoch"]
            if not clean or hung.is_set() or mark != out["epoch"]:
                return
            if show:
                await send({"tipo": "modelo", "texto": clean, "final": False})
            if hung.is_set() or mark != out["epoch"]:
                return
            spoken.append(clean)
            del spoken[:-8]
            windows_voice.speak(clean)
            now = time.monotonic()
            out["until"] = max(float(out["until"]), now) + max(0.8, len(clean) / 12)

        async def wait_playback() -> None:
            await asyncio.sleep(0.05)
            for _ in range(400):
                if hung.is_set():
                    return
                if not windows_voice.speaking() and not speaker.speaking():
                    return
                await asyncio.sleep(0.05)

        def hush() -> None:
            out["epoch"] = int(out["epoch"]) + 1
            out["until"] = 0.0
            speaker.silence()

        async def run_reply(said: str) -> None:
            history.append(Message(role="user", content=said[:8000]))
            request = _CallRequest()
            active["request"] = request
            body = ChatIn.model_construct(session_id=session, chat_id=chat, messages=list(history))
            buffer = ""
            full: list[str] = []
            stored = False
            farewell = False
            stream = run_openai_turn(body, request, LOCAL_KEY, voz=True)
            await send({"tipo": "pensando"})
            try:
                async for raw in stream:
                    if hung.is_set() or request.closed:
                        break
                    event, data = _sse_item(raw)
                    if event in {"delta", "message"}:
                        piece = str(data.get("text") or "")
                        full.append(piece)
                        buffer += piece
                        if piece:
                            await send({"tipo": "modelo", "texto": piece, "final": False})
                        ready, buffer = take_early_speech(buffer, False)
                        if ready:
                            await say(ready, False)
                    elif event == "tool":
                        ready, buffer = take_early_speech(buffer, True)
                        if ready:
                            await say(ready, False)
                        turn["tool"] = True
                        await send({"tipo": "tool", **data})
                    elif event == "tool_result":
                        turn["tool"] = False
                        await send({"tipo": "tool_result", **data})
                    elif event == "despedir":
                        farewell = True
                    elif event == "status" and data.get("state") == "thinking":
                        await send({"tipo": "pensando"})
                    elif event == "error":
                        await send({"tipo": "error", "texto": str(data.get("text") or "No pude responder.")})
                    elif event == "chat":
                        await send({"tipo": "chat", "id": data.get("id"), "titulo": data.get("titulo")})
                    elif event == "done":
                        stored = True
                        break
                if not request.closed and not hung.is_set():
                    await stream.aclose()
                    ready, buffer = take_early_speech(buffer, True)
                    if ready:
                        await say(ready, False)
                    reply = "".join(full).strip()
                    if reply:
                        history.append(Message(
                            role="assistant",
                            content=reply[:8000],
                            mascota=read_identity().get("mascota") or DEFAULT_MASCOT,
                        ))
                    await send({"tipo": "modelo", "texto": "", "final": True})
                    await wait_playback()
                    if farewell:
                        await send({"tipo": "despedir"})
                    await send({"tipo": "reposo"})
            except asyncio.CancelledError:
                request.closed = True
                try:
                    await stream.aclose()
                except Exception:  # noqa: BLE001
                    pass
                if not stored:
                    await asyncio.to_thread(save_live_turn, chat, history, "".join(full))
                raise
            finally:
                turn["tool"] = False
                if active.get("request") is request:
                    active["request"] = None

        async def stop_reply() -> None:
            hush()
            req = active.get("request")
            if isinstance(req, _CallRequest):
                req.closed = True
            stop_jobs(session)
            if session != "llamada":
                stop_jobs("llamada")
            await send({"tipo": "corte"})
            current = turn.get("task")
            if isinstance(current, asyncio.Task) and not current.done():
                current.cancel()

        hooks["parar"] = stop_reply

        async def on_utterance(pcm: bytes) -> None:
            mark = out["epoch"]
            if len(pcm) < int(CALL_IN_RATE * 2 * 0.35):
                return
            async with utter_lock:
                try:
                    said = await asyncio.to_thread(motor.transcribe, pcm_wav_bytes(pcm, CALL_IN_RATE))
                except Exception as exc:  # noqa: BLE001
                    print(f"llamada local oído: {exc}", flush=True)
                    return
                if hung.is_set() or mark != out["epoch"]:
                    return
                if len(re.sub(r"[\W_]+", "", said)) < 2 or repeats_us(said):
                    return
                await send({"tipo": "usuario", "texto": said, "final": True})
                current = turn.get("task")
                if isinstance(current, asyncio.Task) and not current.done():
                    req = active.get("request")
                    if isinstance(req, _CallRequest):
                        req.closed = True
                    current.cancel()
                    await asyncio.gather(current, return_exceptions=True)
                if speaker.speaking() or windows_voice.speaking() or float(out["until"]) > time.monotonic():
                    hush()
                    await send({"tipo": "corte"})
                turn["task"] = spawn(run_reply(said))

        async def file_dropped(body: dict) -> None:
            contexto = await asyncio.to_thread(dropped_files_context, list(body.get("rutas") or []))
            texto = str(body.get("texto") or "").strip()
            if not contexto or not texto:
                return
            history.append(Message(role="user", content=contexto))
            history.append(Message(role="assistant", content=texto))
            await say(texto)

        hooks["archivo"] = file_dropped

        opening, opening_context = take_call_opening()
        await send({"tipo": "listo", "espera": bool(opening)})
        if opening:
            if opening_context:
                history.append(Message(role="user", content=opening_context))
                history.append(Message(role="assistant", content=opening))
            await say(opening)
            await send({"tipo": "modelo", "texto": "", "final": True})
            await wait_playback()
            await send({"tipo": "micro"})

        async def task_notices() -> None:
            while not hung.is_set():
                await asyncio.sleep(0.4)
                for texto in take_call_notices():
                    history.append(Message(role="assistant", content=texto))
                    await say(texto)
                    await send({"tipo": "modelo", "texto": "", "final": True})
                    await wait_playback()

        spawn(task_notices())

        before = deque(maxlen=8)
        voiced = bytearray()
        speaking = False
        loud = 0.0
        quiet = 0.0
        floor = 200.0
        while not hung.is_set():
            try:
                raw = await asyncio.wait_for(frames.get(), timeout=0.5)
            except asyncio.TimeoutError:
                continue
            samples = np.frombuffer(raw[: len(raw) // 2 * 2], dtype=np.int16)
            if not samples.size:
                continue
            level = float(np.sqrt(np.mean(samples.astype(np.float32) ** 2)))
            ms = samples.size * 1000 / CALL_IN_RATE
            now = time.monotonic()
            playing = windows_voice.speaking() or speaker.speaking()
            if playing:
                out["heard"] = now
            # Mientras habla, y un segundo después, el micrófono oye su propia voz: eso no es una frase tuya.
            echo = playing or now < float(out["until"]) + 0.45 or now < float(out["heard"]) + 1.05
            if echo:
                speaking = False
                voiced.clear()
                loud = 0.0
                quiet = 0.0
                before.clear()
                continue
            gate = max(500.0, floor * 3.0)
            if not speaking:
                before.append(raw)
                if level > gate:
                    loud += ms
                else:
                    loud = 0.0
                    floor = floor * 0.97 + level * 0.03
                if loud >= 200:
                    speaking = True
                    quiet = 0.0
                    voiced = bytearray(b"".join(before))
                continue
            voiced += raw
            quiet = 0.0 if level > gate * 0.5 else quiet + ms
            if quiet >= 450 or len(voiced) >= CALL_IN_RATE * 2 * 25:
                speaking = False
                loud = 0.0
                before.clear()
                spawn(on_utterance(bytes(voiced)))
    finally:
        hung.set()
        speaker.silence()
        req = active.get("request")
        if isinstance(req, _CallRequest):
            req.closed = True
        stop_jobs(chat_id or "llamada")
        if chat_id:
            stop_jobs("llamada")
        for task in list(tasks):
            task.cancel()
        if tasks or not reader.done():
            await asyncio.gather(reader, *tasks, return_exceptions=True)
        if active.get("chat"):
            release_background(str(active["chat"]))


REALTIME_VOICES = {"alloy", "ash", "ballad", "coral", "echo", "sage", "shimmer", "verse", "marin", "cedar"}
REALTIME_IN_RATE = 16000
REALTIME_OUT_RATE = 24000


def pcm16_resample(raw: bytes, src: int, dst: int) -> bytes:
    if not raw or src == dst:
        return raw
    import numpy as np

    samples = np.frombuffer(raw[: len(raw) - (len(raw) % 2)], dtype="<i2").astype(np.float32)
    if samples.size == 0:
        return b""
    count = max(1, int(samples.size * dst / src))
    index = np.linspace(0, samples.size - 1, count)
    out = np.interp(index, np.arange(samples.size), samples)
    return np.clip(out, -32768, 32767).astype("<i2").tobytes()


def realtime_tools() -> list[dict]:
    tools = []
    for item in [*OPENAI_TOOLS, HANGUP_OPENAI]:
        fn = item.get("function") or {}
        name = str(fn.get("name") or "")
        if not name:
            continue
        tools.append(
            {
                "type": "function",
                "name": name,
                "description": str(fn.get("description") or ""),
                "parameters": fn.get("parameters") or {"type": "object", "properties": {}},
            }
        )
    return tools


def live_backend_model(keys: dict) -> str:
    model = str(keys.get("modeloOpenai") or DEFAULT_OPENAI_MODEL)
    if model in {"gpt-6.1-sol", "gpt-6-astra"} or not model.startswith(("gpt-5", "gpt-6")):
        return DEFAULT_OPENAI_MODEL
    return model


def live_function_calls(event: dict) -> list[dict]:
    kind = str(event.get("type") or "")
    if kind == "response.output_item.done":
        item = event.get("item") or {}
        if isinstance(item, dict) and item.get("type") == "function_call":
            return [item]
    if kind in {"response.completed", "response.done"}:
        output = (event.get("response") or {}).get("output") or []
        return [item for item in output if isinstance(item, dict) and item.get("type") == "function_call"]
    if kind == "response.function_call_arguments.done":
        return [event]
    return []


async def openai_gpt_live_call(socket: WebSocket, chat_id: str, keys: dict, model: str, voice: str) -> None:
    """Llamada con gpt-live. Esa familia no usa /v1/realtime: abre /v1/live/sessions."""
    import websockets

    key = str(keys.get("openai") or "").strip()
    instructions = await asyncio.to_thread(live_instructions, chat_id, False)
    history = live_history(chat_id) if chat_id else []
    where = {"cwd": session_cwd.get(chat_id or "llamada", HOME)}
    headers = {"Authorization": f"Bearer {key}"}
    user_parts: list[str] = []
    model_parts: list[str] = []
    seen_calls: set[str] = set()
    pending_audio: list[bytes] = []
    ready = asyncio.Event()
    try:
        remote_cm = websockets.connect(
            "wss://api.openai.com/v1/live/sessions",
            additional_headers=headers,
            max_size=8 * 1024 * 1024,
            open_timeout=20,
        )
    except TypeError:
        remote_cm = websockets.connect(
            "wss://api.openai.com/v1/live/sessions",
            extra_headers=headers,
            max_size=8 * 1024 * 1024,
            open_timeout=20,
        )
    try:
        async with remote_cm as remote:
            await remote.send(json.dumps({
                "type": "session.start",
                "session": {
                    "model": model,
                    "instructions": instructions,
                    "audio": {
                        "format": {"type": "audio/pcm", "rate": REALTIME_OUT_RATE},
                        "output": {"voice": voice},
                    },
                    "delegation": {
                        "type": "responses",
                        "responses": {
                            "model": live_backend_model(keys),
                            "instructions": (
                                "Eres el cerebro de Dino durante la llamada. Cumple lo que pidió con las herramientas "
                                "y deja el resultado en una frase corta, sin HTML, para decirla en voz alta."
                            ),
                            "tool_choice": "auto",
                            "tools": realtime_tools(),
                            "reasoning": {"effort": "none"},
                        },
                    },
                },
            }))

            async def send_audio(raw: bytes) -> None:
                pcm = pcm16_resample(raw, REALTIME_IN_RATE, REALTIME_OUT_RATE)
                if not pcm:
                    return
                if not ready.is_set():
                    pending_audio.append(pcm)
                    return
                await remote.send(json.dumps({
                    "type": "session.input_audio.append",
                    "audio": base64.b64encode(pcm).decode("ascii"),
                }))

            async def say_context(text: str) -> None:
                clean = " ".join(str(text or "").split())
                if not clean:
                    return
                await remote.send(json.dumps({
                    "type": "session.commentary.append",
                    "delegation_id": None,
                    "content": clean[:1800],
                }))

            async def run_function(name: str, call_id: str, args: dict) -> bool:
                if name == HANGUP_TOOL:
                    try:
                        await socket.send_json({"tipo": "despedir"})
                    except Exception:
                        pass
                    await say_context("La llamada se está cerrando. No digas nada más.")
                    return True
                if name == CAMERA_TOOL:
                    args["_token"] = cam_prepare()
                    await socket.send_json({"tipo": "camara", "id": args["_token"], "accion": camera_action(args)})
                preview, explanation, preview_cwd = tool_preview(name, args, where["cwd"])
                tool_id = call_id or name
                await socket.send_json({"tipo": "tool", "id": tool_id, "command": preview, "explanation": explanation, "cwd": preview_cwd})
                try:
                    _payload, where["cwd"], ui = await asyncio.to_thread(
                        execute_tool, name, args, where["cwd"], chat_id or "llamada", None
                    )
                except Exception as exc:  # noqa: BLE001
                    ui = {"ok": False, "exit_code": 1, "stdout": "", "stderr": str(exc), "cwd": where["cwd"]}
                await socket.send_json({
                    "tipo": "tool_result",
                    "id": tool_id,
                    "ok": ui.get("ok"),
                    "exit_code": ui.get("exit_code"),
                    "stdout": ui.get("stdout") or "",
                    "stderr": ui.get("stderr") or "",
                    "cwd": ui.get("cwd") or "",
                })
                ok = bool(ui.get("ok"))
                brief = {
                    "ok": ok,
                    "estado": "terminado",
                    "salida": str(ui.get("stdout") or "")[:4000],
                    "error": str(ui.get("stderr") or "")[:1000],
                    "seguimiento": (
                        "Este proceso YA TERMINÓ. Di el resultado en voz alta, sin saludar otra vez."
                        if ok
                        else "Este proceso YA TERMINÓ y no salió bien. Di qué falló, sin inventar."
                    ),
                }
                await remote.send(json.dumps({
                    "type": "response.item.create",
                    "item": {
                        "type": "function_call_output",
                        "call_id": call_id,
                        "output": json.dumps(brief, ensure_ascii=False),
                    },
                }))
                spoken = " ".join(str(ui.get("stdout") or ui.get("stderr") or "").split())[:500]
                await say_context(brief["seguimiento"] + (" Resultado: " + spoken if spoken else ""))
                await remote.send(json.dumps({"type": "response.create"}))
                return False

            async def from_client() -> None:
                while True:
                    incoming = await socket.receive()
                    if incoming["type"] == "websocket.disconnect":
                        return
                    raw = incoming.get("bytes")
                    if raw:
                        await send_audio(raw)
                        continue
                    text = incoming.get("text") or ""
                    if not text:
                        continue
                    try:
                        body = json.loads(text)
                    except json.JSONDecodeError:
                        continue
                    if body.get("tipo") == "colgar":
                        return
                    if body.get("tipo") == "archivo":
                        contexto = await asyncio.to_thread(dropped_files_context, list(body.get("rutas") or []))
                        pedido = str(body.get("texto") or "").strip()
                        aviso = (contexto + "\n\n" if contexto else "") + (pedido or "La persona soltó un archivo. Di qué contiene.")
                        if aviso.strip():
                            await remote.send(json.dumps({
                                "type": "session.instructions.append",
                                "delegation_id": None,
                                "content": aviso[:1800],
                            }))
                            await say_context("Acaban de soltar un archivo. Di en una frase qué contiene.")

            async def from_remote() -> None:
                opening, opening_context = take_call_opening()
                told_ready = False
                hearing_user = False
                async for message in remote:
                    try:
                        event = json.loads(message)
                    except json.JSONDecodeError:
                        continue
                    kind = str(event.get("type") or "")
                    if kind == "error":
                        detail = event.get("error") if isinstance(event.get("error"), dict) else {}
                        text = str(detail.get("message") or event.get("message") or "No pude mantener la llamada.")[:240]
                        print(f"llamada live aviso: {text}", flush=True)
                        await socket.send_json({"tipo": "error", "texto": text})
                        continue
                    if kind == "session.closed":
                        return
                    if kind == "session.started":
                        ready.set()
                        for chunk in pending_audio:
                            await remote.send(json.dumps({
                                "type": "session.input_audio.append",
                                "audio": base64.b64encode(chunk).decode("ascii"),
                            }))
                        pending_audio.clear()
                        if not told_ready:
                            told_ready = True
                            await socket.send_json({"tipo": "listo", "espera": bool(opening), "duplex": True})
                            if opening:
                                cue = (
                                    (opening_context + " " if opening_context else "")
                                    + "Di en voz alta, una sola vez, sin saludar y sin repetir, exactamente esta frase y después cállate: "
                                    + opening
                                )
                                await say_context(cue)
                        continue
                    if kind == "session.output_audio.delta":
                        try:
                            audio = base64.b64decode(str(event.get("delta") or ""))
                        except Exception:
                            audio = b""
                        if audio:
                            await socket.send_bytes(audio)
                        continue
                    if kind == "session.input_transcript.delta":
                        piece = str(event.get("delta") or "")
                        if piece.strip():
                            if not hearing_user:
                                hearing_user = True
                                await socket.send_json({"tipo": "corte"})
                            user_parts.append(piece)
                            await socket.send_json({"tipo": "usuario", "texto": piece, "final": False})
                            if manos_pide_parar(piece):
                                await asyncio.to_thread(soltar_mouse)
                        continue
                    if kind == "session.output_transcript.delta":
                        piece = str(event.get("delta") or "")
                        if piece.strip():
                            hearing_user = False
                            model_parts.append(piece)
                            await socket.send_json({"tipo": "modelo", "texto": piece, "final": False})
                            if manos_va_a_soltar(piece):
                                await asyncio.to_thread(soltar_mouse)
                        continue
                    if kind != "response.event":
                        continue
                    inner = event.get("event") if isinstance(event.get("event"), dict) else {}
                    answered = False
                    hangup = False
                    for item in live_function_calls(inner):
                        call_id = str(item.get("call_id") or item.get("id") or "")
                        name = str(item.get("name") or "")
                        if not call_id or not name or call_id in seen_calls:
                            continue
                        seen_calls.add(call_id)
                        try:
                            args = json.loads(item.get("arguments") or "{}")
                        except json.JSONDecodeError:
                            args = {}
                        if not isinstance(args, dict):
                            args = {}
                        answered = True
                        if await run_function(name, call_id, args):
                            hangup = True
                    if hangup:
                        return
                    if answered and str(inner.get("type") or "") in {"response.completed", "response.done"}:
                        continue

            client_task = asyncio.create_task(from_client())
            remote_task = asyncio.create_task(from_remote())
            done, pending = await asyncio.wait({client_task, remote_task}, return_when=asyncio.FIRST_COMPLETED)
            for task in pending:
                task.cancel()
            await asyncio.gather(*pending, return_exceptions=True)
            for task in done:
                task.result()
    except WebSocketDisconnect:
        raise
    except Exception as exc:  # noqa: BLE001
        print(f"llamada live: {exc}", flush=True)
        try:
            await socket.send_json({"tipo": "error", "texto": "No pude mantener la llamada con ChatGPT."})
        except Exception:
            pass


async def openai_live_call(socket: WebSocket, chat_id: str, keys: dict) -> None:
    """Llamada de voz con el modelo Realtime de ChatGPT."""
    import websockets

    key = str(keys.get("openai") or "").strip()
    model = str(keys.get("modeloLlamadaOpenai") or DEFAULT_OPENAI_CALL_MODEL)
    if not key:
        await socket.send_json({"tipo": "error", "code": "falta_clave", "texto": "Falta la clave de ChatGPT."})
        return
    voice = str(keys.get("vozOpenai") or "marin")
    if voice not in REALTIME_VOICES:
        voice = "cedar" if keys.get("genero") == "hombre" else "marin"
    if model.startswith("gpt-live"):
        await openai_gpt_live_call(socket, chat_id, keys, model, voice)
        return
    instructions = await asyncio.to_thread(live_instructions, chat_id, False)
    history = live_history(chat_id) if chat_id else []
    where = {"cwd": session_cwd.get(chat_id or "llamada", HOME)}
    url = "wss://api.openai.com/v1/realtime?model=" + urllib.parse.quote(model, safe="-._")
    headers = {"Authorization": f"Bearer {key}"}
    user_parts: list[str] = []
    model_parts: list[str] = []
    seen_calls: set[str] = set()
    seen_user_items: set[str] = set()
    said_model = {"text": ""}
    try:
        remote_cm = websockets.connect(url, additional_headers=headers, max_size=8 * 1024 * 1024, open_timeout=20)
    except TypeError:
        remote_cm = websockets.connect(url, extra_headers=headers, max_size=8 * 1024 * 1024, open_timeout=20)
    try:
        async with remote_cm as remote:
            await remote.send(json.dumps({
                "type": "session.update",
                "session": {
                    "type": "realtime",
                    "instructions": instructions,
                    "output_modalities": ["audio"],
                    "tool_choice": "auto",
                    "tools": realtime_tools(),
                    "audio": {
                        "input": {
                            "format": {"type": "audio/pcm", "rate": REALTIME_OUT_RATE},
                            "transcription": {"model": "gpt-4o-mini-transcribe"},
                            "turn_detection": {
                                "type": "server_vad",
                                "interrupt_response": True,
                                "create_response": True,
                            },
                        },
                        "output": {
                            "format": {"type": "audio/pcm", "rate": REALTIME_OUT_RATE},
                            "voice": voice,
                        },
                    },
                },
            }))
            opening, opening_context = take_call_opening()
            await socket.send_json({"tipo": "listo", "espera": bool(opening)})
            if opening:
                cue = (
                    (opening_context + "\n\n" if opening_context else "")
                    + "Di en voz alta, una sola vez, sin saludar y sin repetir, exactamente esta frase y después cállate: "
                    + opening
                )
                await remote.send(json.dumps({
                    "type": "conversation.item.create",
                    "item": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": cue}]},
                }))
                await remote.send(json.dumps({"type": "response.create"}))

            async def remember_user(text: str, finished: bool) -> None:
                clean = text.strip()
                if not clean:
                    return
                await socket.send_json({"tipo": "usuario", "texto": clean, "final": finished})
                if manos_pide_parar(clean):
                    await asyncio.to_thread(soltar_mouse)
                if finished:
                    phrases = take_phrases(user_parts, clean, True)
                    for phrase in phrases:
                        history.append(Message(role="user", content=phrase[:8000]))

            async def remember_model(text: str, finished: bool) -> None:
                clean = text.strip()
                if not clean and not finished:
                    return
                await socket.send_json({"tipo": "modelo", "texto": text, "final": finished})
                if clean and (manos_va_a_soltar(clean)):
                    await asyncio.to_thread(soltar_mouse)
                if finished and clean and chat_id:
                    phrases = take_phrases(model_parts, clean, True)
                    for phrase in phrases:
                        title = await asyncio.to_thread(save_live_turn, chat_id, history, phrase)
                        await socket.send_json({"tipo": "chat", "id": chat_id, "titulo": title})

            async def run_function(name: str, call_id: str, args: dict) -> bool:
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
                            "output": json.dumps({"ok": True, "seguimiento": "La llamada se está cerrando. No digas nada más."}, ensure_ascii=False),
                        },
                    }))
                    return True
                if name == CAMERA_TOOL:
                    args["_token"] = cam_prepare()
                    await socket.send_json({"tipo": "camara", "id": args["_token"], "accion": camera_action(args)})
                preview, explanation, preview_cwd = tool_preview(name, args, where["cwd"])
                tool_id = call_id or name
                await socket.send_json({"tipo": "tool", "id": tool_id, "command": preview, "explanation": explanation, "cwd": preview_cwd})
                try:
                    _payload, where["cwd"], ui = await asyncio.to_thread(
                        execute_tool, name, args, where["cwd"], chat_id or "llamada", None
                    )
                except Exception as exc:  # noqa: BLE001
                    ui = {"ok": False, "exit_code": 1, "stdout": "", "stderr": str(exc), "cwd": where["cwd"]}
                jpeg = take_jpeg(ui)
                await socket.send_json({
                    "tipo": "tool_result",
                    "id": tool_id,
                    "ok": ui.get("ok"),
                    "exit_code": ui.get("exit_code"),
                    "stdout": ui.get("stdout") or "",
                    "stderr": ui.get("stderr") or "",
                    "cwd": ui.get("cwd") or "",
                })
                ok = bool(ui.get("ok"))
                if jpeg:
                    seguimiento = (
                        "La foto de la cámara está en el mensaje siguiente. "
                        "Describe en voz alta solo lo que se ve ahí, sin inventar y sin saludar otra vez. La cámara sigue encendida."
                    )
                elif ok:
                    seguimiento = "Este proceso YA TERMINÓ. Di el resultado en voz alta, sin saludar otra vez."
                else:
                    seguimiento = "Este proceso YA TERMINÓ y no salió bien. Di qué falló, sin inventar."
                brief = {
                    "ok": ok,
                    "estado": "terminado",
                    "salida": str(ui.get("stdout") or "")[:4000],
                    "error": str(ui.get("stderr") or "")[:1000],
                    "seguimiento": seguimiento,
                }
                await remote.send(json.dumps({
                    "type": "conversation.item.create",
                    "item": {
                        "type": "function_call_output",
                        "call_id": call_id,
                        "output": json.dumps(brief, ensure_ascii=False),
                    },
                }))
                if jpeg:
                    await remote.send(json.dumps(camera_realtime_item(jpeg)))
                return False

            speaking = {"on": False}

            async def from_client() -> None:
                while True:
                    incoming = await socket.receive()
                    if incoming["type"] == "websocket.disconnect":
                        return
                    raw = incoming.get("bytes")
                    if raw:
                        pcm = pcm16_resample(raw, REALTIME_IN_RATE, REALTIME_OUT_RATE)
                        if pcm:
                            await remote.send(json.dumps({
                                "type": "input_audio_buffer.append",
                                "audio": base64.b64encode(pcm).decode("ascii"),
                            }))
                        continue
                    text = incoming.get("text") or ""
                    if not text:
                        continue
                    try:
                        body = json.loads(text)
                    except json.JSONDecodeError:
                        continue
                    if body.get("tipo") == "colgar":
                        return
                    if body.get("tipo") == "interrumpir":
                        speaking["on"] = False
                        await remote.send(json.dumps({"type": "response.cancel"}))
                        continue
                    if body.get("tipo") == "archivo":
                        contexto = await asyncio.to_thread(dropped_files_context, list(body.get("rutas") or []))
                        pedido = str(body.get("texto") or "").strip()
                        aviso = (contexto + "\n\n" if contexto else "") + (pedido or "La persona soltó un archivo. Dime qué ves.")
                        if aviso.strip():
                            await remote.send(json.dumps({
                                "type": "conversation.item.create",
                                "item": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": aviso[:8000]}]},
                            }))
                            await remote.send(json.dumps({"type": "response.create"}))

            async def from_remote() -> None:
                hangup = False
                async for message in remote:
                    try:
                        event = json.loads(message)
                    except json.JSONDecodeError:
                        continue
                    kind = str(event.get("type") or "")
                    if kind == "error":
                        detail = event.get("error") if isinstance(event.get("error"), dict) else {}
                        text = str(detail.get("message") or "No pude mantener la llamada.")[:240]
                        low = text.lower()
                        if "cancel" in low or "no active response" in low:
                            continue
                        await socket.send_json({"tipo": "error", "texto": text})
                        return
                    if kind in {"input_audio_buffer.speech_started", "response.cancelled"}:
                        speaking["on"] = False
                        await socket.send_json({"tipo": "corte"})
                        continue
                    if kind == "conversation.item.input_audio_transcription.delta":
                        piece = str(event.get("delta") or event.get("transcript") or "")
                        if piece.strip() and manos_pide_parar(piece):
                            await asyncio.to_thread(soltar_mouse)
                        continue
                    if kind == "conversation.item.input_audio_transcription.completed":
                        item_id = str(event.get("item_id") or "")
                        if item_id and item_id in seen_user_items:
                            continue
                        if item_id:
                            seen_user_items.add(item_id)
                        transcript = str(event.get("transcript") or "")
                        await remember_user(transcript, True)
                        continue
                    if kind in {"response.output_audio.delta", "response.audio.delta"}:
                        speaking["on"] = True
                        try:
                            audio = base64.b64decode(str(event.get("delta") or ""))
                        except Exception:
                            audio = b""
                        if audio:
                            await socket.send_bytes(audio)
                        continue
                    if kind in {"response.output_audio_transcript.delta", "response.audio_transcript.delta"}:
                        piece = str(event.get("delta") or "")
                        spoken = "".join(model_parts)
                        if piece:
                            if spoken and piece.startswith(spoken):
                                model_parts[:] = [piece]
                            elif not spoken.endswith(piece):
                                model_parts.append(piece)
                        await socket.send_json({"tipo": "modelo", "texto": "".join(model_parts), "final": False})
                        continue
                    if kind in {"response.output_audio_transcript.done", "response.audio_transcript.done"}:
                        transcript = str(event.get("transcript") or "".join(model_parts))
                        model_parts.clear()
                        clean_said = transcript.strip()
                        if clean_said and clean_said == said_model["text"]:
                            continue
                        said_model["text"] = clean_said
                        await remember_model(transcript, True)
                        if opening:
                            await socket.send_json({"tipo": "micro"})
                        continue
                    calls = []
                    if kind == "response.done":
                        speaking["on"] = False
                        output = (event.get("response") or {}).get("output") or []
                        for item in output:
                            if isinstance(item, dict) and item.get("type") == "function_call":
                                calls.append(item)
                    elif kind == "response.function_call_arguments.done":
                        calls.append(event)
                    if not calls:
                        continue
                    answered = False
                    for item in calls:
                        call_id = str(item.get("call_id") or item.get("id") or "")
                        name = str(item.get("name") or "")
                        if not call_id or not name or call_id in seen_calls:
                            continue
                        seen_calls.add(call_id)
                        try:
                            args = json.loads(item.get("arguments") or "{}")
                        except json.JSONDecodeError:
                            args = {}
                        if not isinstance(args, dict):
                            args = {}
                        answered = True
                        if await run_function(name, call_id, args):
                            hangup = True
                    if hangup:
                        return
                    if answered:
                        await remote.send(json.dumps({"type": "response.create"}))

            client_task = asyncio.create_task(from_client())
            remote_task = asyncio.create_task(from_remote())
            done, pending = await asyncio.wait({client_task, remote_task}, return_when=asyncio.FIRST_COMPLETED)
            for task in pending:
                task.cancel()
            await asyncio.gather(*pending, return_exceptions=True)
            for task in done:
                task.result()
    except WebSocketDisconnect:
        raise
    except Exception as exc:  # noqa: BLE001
        print(f"llamada openai: {exc}", flush=True)
        try:
            await socket.send_json({"tipo": "error", "texto": "No pude mantener la llamada con ChatGPT."})
        except Exception:
            pass


@app.websocket("/ws/llamada")
async def live_call(socket: WebSocket, chat: str = "", app: str = ""):
    await socket.accept()
    if app != "1":
        await socket.send_json({"tipo": "error", "texto": "Las llamadas solo funcionan en la app de escritorio."})
        await socket.close()
        return
    global _live_owner
    async with _live_gate:
        if _live_owner is not None:
            await socket.send_json({"tipo": "ocupada"})
            await socket.close()
            return
        _live_owner = socket
    chat_id = chat if CHAT_ID_RE.fullmatch(chat or "") else ""
    keys = read_keys()
    gemini_key = keys["gemini"]
    live_model = keys["modeloLlamada"]
    extended = live_model.endswith("extended-thinking")
    if keys["activa"] == "local":
        try:
            await local_call(socket, chat_id)
        except WebSocketDisconnect:
            pass
        except Exception as exc:  # noqa: BLE001
            print(f"llamada local: {exc}", flush=True)
            try:
                await socket.send_json({"tipo": "error", "texto": "No pude mantener la llamada."})
            except Exception:
                pass
        finally:
            speaker.silence()
            stop_jobs(chat_id or "llamada")
            if chat_id:
                stop_jobs("llamada")
            if _live_owner is socket:
                _live_owner = None
            try:
                await socket.close()
            except Exception:
                pass
        return
    if keys["activa"] == "openai":
        try:
            await openai_live_call(socket, chat_id, keys)
        except WebSocketDisconnect:
            pass
        except Exception as exc:  # noqa: BLE001
            print(f"llamada openai: {exc}", flush=True)
            try:
                await socket.send_json({"tipo": "error", "texto": "No pude mantener la llamada con ChatGPT."})
            except Exception:
                pass
        finally:
            speaker.silence()
            stop_jobs(chat_id or "llamada")
            if chat_id:
                stop_jobs("llamada")
            if _live_owner is socket:
                _live_owner = None
            try:
                await socket.close()
            except Exception:
                pass
        return
    if not gemini_key:
        if _live_owner is socket:
            _live_owner = None
        await socket.send_json({"tipo": "error", "code": "falta_clave", "texto": "Falta la clave de Gemini."})
        await socket.close()
        return
    history = live_history(chat_id) if chat_id else []
    where = {"cwd": session_cwd.get(chat_id or "llamada", HOME)}
    client = genai.Client(api_key=gemini_key)
    config: dict = {
        "response_modalities": ["AUDIO"],
        "system_instruction": await asyncio.to_thread(live_instructions, chat_id, extended),
        "tools": [live_tool()],
        "input_audio_transcription": {},
        "output_audio_transcription": {},
    }
    if extended:
        config["thinking_config"] = {"thinking_level": "LOW"}
    config["speech_config"] = {
        "voice_config": {"prebuilt_voice_config": {"voice_name": keys["vozGemini"]}}
    }
    running: set[asyncio.Task] = set()
    try:
        async with client.aio.live.connect(model=live_model, config=config) as session:
            opening, opening_context = take_call_opening()
            await socket.send_json({"tipo": "listo", "espera": bool(opening), "micPausa": True})
            opening_left = {"on": bool(opening)}
            if opening:
                await session.send_client_content(
                    turns=types.Content(
                        role="user",
                        parts=[
                            types.Part.from_text(
                                text=(
                                    (opening_context + "\n\n" if opening_context else "")
                                    + "Di en voz alta, una sola vez, sin saludar y sin repetir, exactamente esta frase y después cállate: "
                                    + opening
                                )
                            )
                        ],
                    ),
                    turn_complete=True,
                )
            user_parts: list[str] = []
            model_parts: list[str] = []
            tools_running = {"n": 0}
            aside = {"text": ""}
            last_narration = {"t": 0.0}
            procesos: dict[str, dict] = {}

            def texto_seguimiento() -> str:
                if not procesos:
                    return ""
                lines = []
                for item in list(procesos.values())[-6:]:
                    extra = f" {item['resumen']}" if item.get("resumen") else ""
                    lines.append(f"- {item['etiqueta']}: {item['estado']}.{extra}")
                return "\n".join(lines)
            speak_lock = asyncio.Lock()
            turn_idle = asyncio.Event()
            turn_idle.set()
            last_model_audio = {"t": 0.0}

            def model_started() -> None:
                turn_idle.clear()
                last_model_audio["t"] = time.monotonic()

            def model_idle() -> None:
                turn_idle.set()

            async def esperar_frase(timeout: float = 4.0) -> None:
                """Deja que la frase que ya está sonando termine de generarse."""
                deadline = time.monotonic() + timeout
                while time.monotonic() < deadline:
                    if turn_idle.is_set():
                        return
                    quiet = time.monotonic() - last_model_audio["t"]
                    if last_model_audio["t"] and quiet > 0.45:
                        return
                    await asyncio.sleep(0.05)

            async def decir_ahora(text: str, *, forzar: bool = False, tope: int = 500) -> None:
                clean = " ".join(str(text or "").split())
                if not clean:
                    return
                now = time.monotonic()
                if not forzar and now - last_narration["t"] < 4:
                    return
                if not forzar:
                    await esperar_frase()
                    if not turn_idle.is_set() and time.monotonic() - last_model_audio["t"] < 0.45:
                        return
                last_narration["t"] = time.monotonic()
                try:
                    async with speak_lock:
                        await session.send_client_content(
                            turns=types.Content(
                                role="user",
                                parts=[types.Part.from_text(text=clean[:tope])],
                            ),
                            turn_complete=True,
                        )
                except Exception as exc:  # noqa: BLE001
                    print(f"llamada narrar: {exc}", flush=True)

            async def pump_in() -> None:
                while True:
                    incoming = await socket.receive()
                    if incoming["type"] == "websocket.disconnect":
                        return
                    raw = incoming.get("bytes")
                    if raw:
                        await session.send_realtime_input(
                            audio=types.Blob(data=raw, mime_type="audio/pcm;rate=16000"),
                        )
                        continue
                    text = incoming.get("text") or ""
                    if not text:
                        continue
                    try:
                        body = json.loads(text)
                    except json.JSONDecodeError:
                        continue
                    if body.get("tipo") == "colgar":
                        return
                    if body.get("tipo") == "pausa_mic":
                        await session.send_realtime_input(audio_stream_end=True)
                        continue
                    if body.get("tipo") == "interrumpir":
                        try:
                            await socket.send_json({"tipo": "corte"})
                        except Exception:
                            pass
                        continue
                    if body.get("tipo") == "archivo":
                        async def file_dropped(rutas: list, texto: str) -> None:
                            contexto = await asyncio.to_thread(dropped_files_context, rutas)
                            if contexto and texto:
                                await decir_ahora(
                                    contexto + "\n\nDime ahora mismo, en voz alta, exactamente esto: " + texto,
                                    forzar=True,
                                    tope=4000,
                                )

                        job = asyncio.create_task(file_dropped(list(body.get("rutas") or []), str(body.get("texto") or "").strip()))
                        running.add(job)
                        job.add_done_callback(running.discard)

            async def note(kind: str, text: str, finished: bool) -> None:
                clean = text.strip()
                if not clean and not finished:
                    return
                await socket.send_json({"tipo": kind, "texto": text, "final": finished})

            async def run_calls(calls: list) -> None:
                # Runs off the receive loop so audio keeps flowing while PowerShell works.
                loop = asyncio.get_running_loop()
                for index, fc in enumerate(calls):
                    name = fc.name or ""
                    args = as_dict(fc.args)
                    tool_id = fc.id or f"live-{index}"
                    if name == HANGUP_TOOL:
                        await esperar_frase()
                        try:
                            await socket.send_json({"tipo": "despedir"})
                        except Exception:
                            pass
                        try:
                            async with speak_lock:
                                await session.send_tool_response(
                                    function_responses=[
                                        types.FunctionResponse(
                                            id=fc.id,
                                            name=name,
                                            response={
                                                "ok": True,
                                                "seguimiento": "La llamada se está cerrando. No digas nada más.",
                                            },
                                        )
                                    ]
                                )
                        except Exception as exc:  # noqa: BLE001
                            print(f"llamada colgar: {exc}", flush=True)
                        continue
                    if name == CAMERA_TOOL:
                        args["_token"] = cam_prepare()
                        await socket.send_json({"tipo": "camara", "id": args["_token"], "accion": camera_action(args)})
                    preview, explanation, preview_cwd = tool_preview(name, args, where["cwd"])
                    await socket.send_json(
                        {"tipo": "tool", "id": tool_id, "command": preview, "explanation": explanation, "cwd": preview_cwd}
                    )
                    etiqueta = explanation or preview or name
                    procesos[tool_id] = {"etiqueta": etiqueta[:160], "estado": "en curso", "resumen": ""}

                    def on_step(text: str, _loop=loop) -> None:
                        asyncio.run_coroutine_threadsafe(
                            decir_ahora(
                                "Narra en voz alta, en una frase corta, lo que acaba de pasar. No digas que la tarea ya terminó y no llames otra herramienta. Pasó esto: "
                                + text
                            ),
                            _loop,
                        )

                    async def latido() -> None:
                        while True:
                            await asyncio.sleep(12)
                            await decir_ahora(
                                "Seguimiento: este proceso SIGUE en curso y todavía no terminó. "
                                "Di una frase corta de que sigues en ello, sin decir que ya terminó y sin llamar herramientas: "
                                + etiqueta
                            )

                    tools_running["n"] += 1
                    pulse = asyncio.create_task(latido())
                    cam_jpeg = b""
                    try:
                        _payload, where["cwd"], ui = await asyncio.to_thread(
                            execute_tool, name, args, where["cwd"], chat_id or "llamada", on_step
                        )
                        cam_jpeg = take_jpeg(ui)
                    except Exception as exc:  # noqa: BLE001
                        ui = {
                            "ok": False,
                            "exit_code": 1,
                            "stdout": "",
                            "stderr": str(exc),
                            "cwd": where["cwd"],
                        }
                    finally:
                        pulse.cancel()
                        tools_running["n"] = max(0, tools_running["n"] - 1)
                    salida = " ".join(str(ui.get("stdout") or ui.get("stderr") or "").split())[:900]
                    ok = bool(ui.get("ok"))
                    hubo = bool(str(ui.get("stdout") or "").strip())
                    procesos[tool_id] = {
                        "etiqueta": etiqueta[:160],
                        "estado": "terminado",
                        "resumen": ("Salió bien. " if ok else "No salió bien. ") + salida,
                    }
                    await socket.send_json(
                        {
                            "tipo": "tool_result",
                            "id": tool_id,
                            "ok": ui.get("ok"),
                            "exit_code": ui.get("exit_code"),
                            "stdout": ui.get("stdout") or "",
                            "stderr": ui.get("stderr") or "",
                            "cwd": ui.get("cwd") or "",
                        }
                    )
                    if name == CAMERA_TOOL and ok:
                        seguimiento = (
                            "La cámara respondió. Termina primero la frase que ya estás diciendo. "
                            "Después continúa con lo que pediste, sin saludar otra vez y sin empezar de cero."
                        )
                    elif ok and hubo:
                        seguimiento = (
                            "Este proceso YA TERMINÓ bien. Cuando termines la frase que ya estás diciendo, "
                            "continúa con el resultado. No empieces de cero ni saludes otra vez. "
                            "Di solo el título. En el chat el título es el enlace: escríbelo [título](url) y no leas la dirección."
                        )
                    elif ok:
                        seguimiento = (
                            "Este proceso YA TERMINÓ bien. No imprimió texto, pero sí se ejecutó. "
                            "Si era abrir una página, ya quedó abierta. No digas que falló."
                        )
                    else:
                        seguimiento = "Este proceso YA TERMINÓ y no salió bien. Di qué falló, sin inventar."
                    brief = {
                        "ok": ok,
                        "estado": "terminado",
                        "seguimiento": seguimiento,
                        "salida": str(ui.get("stdout") or "")[:4000],
                        "error": str(ui.get("stderr") or "")[:1000],
                    }
                    if aside["text"]:
                        brief["mientras_tanto"] = (
                            "La persona habló durante la tarea y hay que atender eso antes de seguir: " + aside["text"]
                        )
                        aside["text"] = ""
                    if cam_jpeg:
                        brief["nota"] = (
                            "La imagen adjunta es lo que ve la cámara ahora. Sigue encendida. "
                            "Describe solo esta imagen, en continuación de lo que ya dijiste. No repitas el saludo."
                        )
                    response = types.FunctionResponse(id=fc.id, name=name, response=brief)
                    if cam_jpeg:
                        response.parts = [
                            types.FunctionResponsePart.from_bytes(data=cam_jpeg, mime_type="image/jpeg")
                        ]
                    await esperar_frase()
                    try:
                        async with speak_lock:
                            await session.send_tool_response(function_responses=[response])
                    except Exception as exc:  # noqa: BLE001
                        print(f"llamada resultado: {exc}", flush=True)
                        if cam_jpeg:
                            try:
                                async with speak_lock:
                                    await session.send_tool_response(
                                        function_responses=[types.FunctionResponse(id=fc.id, name=name, response=brief)]
                                    )
                            except Exception:
                                pass

            async def flush(tell: bool = True) -> None:
                said = "".join(user_parts).strip()
                user_parts.clear()
                if said:
                    history.append(Message(role="user", content=said[:8000]))
                reply = "".join(model_parts).strip()
                model_parts.clear()
                if not reply or not chat_id:
                    return
                title = await asyncio.to_thread(save_live_turn, chat_id, history, reply)
                if tell:
                    await socket.send_json({"tipo": "chat", "id": chat_id, "titulo": title})

            async def guarded(job) -> None:
                try:
                    await job
                except asyncio.CancelledError:
                    raise
                except Exception as exc:  # noqa: BLE001
                    print(f"llamada herramienta: {exc}", flush=True)

            async def pump_out() -> None:
                async def turns():
                    # receive() stops when a turn goes idle. A call keeps going
                    # until the person hangs up or the line stays quiet.
                    while True:
                        async for response in session.receive():
                            yield response

                async for response in turns():
                    content = response.server_content
                    if content is not None:
                        if content.interrupted:
                            model_idle()
                            await socket.send_json({"tipo": "corte"})
                            await flush()
                        interim = content.interim_input_transcription
                        if interim and interim.text:
                            await note("usuario", interim.text, False)
                            if manos_pide_parar(interim.text):
                                await asyncio.to_thread(soltar_mouse)
                        heard = content.input_transcription
                        if heard and heard.text:
                            await note("usuario", heard.text, bool(heard.finished))
                            pending_model = close_open_phrase(model_parts)
                            if pending_model and chat_id:
                                title = await asyncio.to_thread(save_live_turn, chat_id, history, pending_model)
                                await socket.send_json({"tipo": "chat", "id": chat_id, "titulo": title})
                            phrases = take_phrases(user_parts, heard.text, bool(heard.finished))
                            if manos_pide_parar(heard.text) or any(manos_pide_parar(item) for item in phrases):
                                await asyncio.to_thread(soltar_mouse)
                            for phrase in phrases:
                                history.append(Message(role="user", content=phrase[:8000]))
                            phrase = phrases[-1] if phrases else ""
                            if phrase and not manos_pide_parar(phrase):
                                estado = texto_seguimiento()
                                if tools_running["n"] > 0:
                                    aside["text"] = phrase[:400]
                                if estado:
                                    en_curso = any(item["estado"] == "en curso" for item in procesos.values())
                                    if en_curso:
                                        cue = (
                                            "La persona te habla ahora. Mira el seguimiento y dile la verdad: "
                                            "lo que sigue en curso todavía no terminó. Respóndele. "
                                        )
                                    else:
                                        cue = (
                                            "La persona te habla. Si pregunta por lo que estabas haciendo, "
                                            "ese proceso YA TERMINÓ: dale el resultado y no digas que sigues. "
                                            "Si habla de otra cosa, atiéndele eso. "
                                        )
                                    await decir_ahora(
                                        cue + f"Seguimiento:\n{estado}\nDijo: {phrase[:400]}",
                                        forzar=True,
                                    )
                        spoken = content.output_transcription
                        if spoken and spoken.text:
                            model_started()
                            await note("modelo", spoken.text, bool(spoken.finished))
                            pending_user = close_open_phrase(user_parts)
                            if pending_user:
                                history.append(Message(role="user", content=pending_user[:8000]))
                            phrases = take_phrases(model_parts, spoken.text, bool(spoken.finished))
                            if manos_va_a_soltar(spoken.text) or any(manos_va_a_soltar(item) for item in phrases):
                                await asyncio.to_thread(soltar_mouse)
                            for phrase in phrases:
                                if not chat_id:
                                    continue
                                title = await asyncio.to_thread(save_live_turn, chat_id, history, phrase)
                                await socket.send_json({"tipo": "chat", "id": chat_id, "titulo": title})
                        turn = content.model_turn
                        for part in (turn.parts if turn and turn.parts else []):
                            inline = getattr(part, "inline_data", None)
                            data = getattr(inline, "data", None) if inline else None
                            if isinstance(data, str):
                                try:
                                    data = base64.b64decode(data)
                                except Exception:
                                    data = None
                            if isinstance(data, (bytes, bytearray)) and data:
                                model_started()
                                await socket.send_bytes(bytes(data))
                        status = getattr(content, "interaction_status", None)
                        if status is not None:
                            label = str(getattr(status, "value", status)).upper()
                            if "IN_PROGRESS" in label:
                                await socket.send_json({"tipo": "pensando"})
                            elif "IDLE" in label:
                                await socket.send_json({"tipo": "reposo"})
                        if content.turn_complete:
                            model_idle()
                            if opening_left["on"]:
                                opening_left["on"] = False
                                await socket.send_json({"tipo": "micro"})
                            await flush()
                            if not extended:
                                await socket.send_json({"tipo": "reposo"})
                    call = response.tool_call
                    if call and call.function_calls:
                        task = asyncio.create_task(guarded(run_calls(list(call.function_calls))))
                        running.add(task)
                        task.add_done_callback(running.discard)

            async def task_notices() -> None:
                while True:
                    await asyncio.sleep(0.4)
                    for texto in take_call_notices():
                        await esperar_frase(10)
                        await decir_ahora(
                            "Una tarea programada acaba de terminar. Di en voz alta, una sola vez, sin saludar y sin repetir, "
                            "exactamente esta frase y después sigue escuchando: " + texto,
                            forzar=True,
                            tope=900,
                        )

            notices = asyncio.create_task(task_notices())
            running.add(notices)
            notices.add_done_callback(running.discard)
            incoming = asyncio.create_task(pump_in())
            outgoing = asyncio.create_task(pump_out())
            done, pending = await asyncio.wait({incoming, outgoing}, return_when=asyncio.FIRST_COMPLETED)
            for task in pending | set(running):
                task.cancel()
            if pending or running:
                await asyncio.gather(*pending, *running, return_exceptions=True)
            try:
                await flush(tell=False)
            except Exception as exc:  # noqa: BLE001
                print(f"llamada guardar: {exc}", flush=True)
            for task in done:
                task.result()
    except WebSocketDisconnect:
        return
    except Exception as exc:  # noqa: BLE001
        print(f"llamada: {exc}", flush=True)
        try:
            await socket.send_json({"tipo": "error", "texto": "No pude mantener la llamada."})
        except Exception:
            pass
    finally:
        speaker.silence()
        stop_jobs(chat_id or "llamada")
        if chat_id:
            stop_jobs("llamada")
        if _live_owner is socket:
            _live_owner = None
        try:
            await socket.close()
        except Exception:
            pass


WAKE_MODEL_DIR = ROOT / "data" / "vosk" / "vosk-model-small-es-0.42"
WAKE_WORDS = {"luna": ["luna", "lunas"], "dino": ["dino", "dina"], "panter": ["panther"], "atlas": ["atlas"]}
WAKE_DECOYS = {
    "luna": ["una", "lunes", "cuna", "tuna"],
    "dino": ["vino", "digno", "lino", "tino", "fino", "divino", "dinero", "di"],
    "panter": ["antes", "pantera", "planta", "pan", "tener"],
    "atlas": ["altas", "atrás", "hasta", "salas", "latas", "las", "talas", "atas"],
}
WAKE_COMMON = [
    "hola", "oye", "ayer", "hoy", "mi", "tu", "que", "el", "la", "de", "y", "a", "en", "un", "es", "se",
    "me", "lo", "no", "si", "bien", "vine", "hermano", "casa", "por", "favor", "abre", "pon", "dime", "[unk]",
]


def wake_grammar(mascot: str) -> str:
    words = WAKE_WORDS.get(mascot, [mascot]) + WAKE_DECOYS.get(mascot, []) + WAKE_COMMON
    return json.dumps(list(dict.fromkeys(words)))


def wake_confidence(payload: dict, words: list[str]) -> float | None:
    best = None
    for item in payload.get("result") or payload.get("partial_result") or []:
        if item.get("word") not in words:
            continue
        conf = float(item.get("conf", 0))
        best = conf if best is None else max(best, conf)
    return best
_wake_model = None
_wake_lock = threading.Lock()


def get_wake_model():
    global _wake_model
    with _wake_lock:
        if _wake_model is None:
            from vosk import Model, SetLogLevel

            SetLogLevel(-1)
            if not (WAKE_MODEL_DIR / "am").is_dir():
                raise RuntimeError("Falta el oído para despertar en data/vosk.")
            _wake_model = Model(str(WAKE_MODEL_DIR))
        return _wake_model


def warm_wake() -> None:
    try:
        get_wake_model()
        print("oido local listo", flush=True)
    except Exception as exc:
        print(f"oido local: {exc}", flush=True)


@app.on_event("startup")
def _schedule_wake_warm() -> None:
    # En el .exe, cargar vosk en este mismo proceso puede matar el motor (crash nativo).
    # Se calienta al primer /ws/despertar; en desarrollo sí se precarga.
    if getattr(sys, "frozen", False):
        return
    threading.Thread(target=warm_wake, daemon=True).start()


@app.websocket("/ws/despertar")
async def wake_socket(socket: WebSocket, mascota: str = DEFAULT_MASCOT, rate: int = 48000, app: str = ""):
    await socket.accept()
    if app != "1":
        await socket.close()
        return
    if setup_needed():
        await socket.send_json({"error": "setup"})
        await socket.close()
        return
    if pc_bound_mismatch():
        await socket.send_json({"error": "pc"})
        await socket.close()
        return
    try:
        model = await asyncio.to_thread(get_wake_model)
        from vosk import KaldiRecognizer

        words = WAKE_WORDS.get(mascota, [mascota])
        await asyncio.to_thread(read_identity)
        recognizer = KaldiRecognizer(model, float(rate), wake_grammar(mascota))
        recognizer.SetWords(True)
        recognizer.SetPartialWords(True)
    except Exception as exc:
        await socket.send_json({"error": str(exc)})
        await socket.close()
        return
    await socket.send_json({"listo": True, "palabras": words})
    fired = False
    try:
        while True:
            chunk = await socket.receive_bytes()
            done = await asyncio.to_thread(recognizer.AcceptWaveform, chunk)
            if done:
                payload = json.loads(recognizer.Result())
                heard = payload.get("text", "")
            else:
                payload = json.loads(recognizer.PartialResult())
                heard = payload.get("partial", "")
            if done and reunion.state() is not None:
                fired = False
                continue
            conf = wake_confidence(payload, words)
            minimo = _wake_threshold["value"]
            if not fired and conf is not None and conf >= minimo and reunion.state() is None:
                fired = True
                print(f"despertar: {heard!r} {conf:.2f}", flush=True)
                await socket.send_json({"nombre": mascota})
            elif done and conf is not None and conf < minimo:
                print(f"despertar bajo: {heard!r} {conf:.2f}", flush=True)
            if done:
                fired = False
    except WebSocketDisconnect:
        return


@app.middleware("http")
async def fresh_ui(request: Request, call_next):
    response = await call_next(request)
    if not request.url.path.startswith(("/api/", "/assets/")):
        response.headers["Cache-Control"] = "no-cache"
    return response


DIST = ROOT / "frontend" / "dist"
if (DIST / "index.html").exists():
    app.mount("/", StaticFiles(directory=DIST, html=True), name="ui")
