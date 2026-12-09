# Dino 2 — nativo en Rust + TypeScript

Dino reescrito como app nativa multiplataforma: el backend que antes era Python
(FastAPI + pywebview, ~15 000 líneas) ahora es **Rust** (~24 000 líneas) dentro de una app
**Tauri v2**, y la interfaz sigue siendo la misma de **React + TypeScript**. El diseño, las
mascotas, la isla flotante y las animaciones no cambian.

Funciona en **Windows 10/11 (x64 y ARM64), macOS 11+ (Apple Silicon e Intel) y Linux (x64 y ARM64)**.

## Qué hay de nuevo

| Área | Antes (Python) | Ahora (Rust) |
|---|---|---|
| Plataformas | Windows (y un port aparte de macOS) | Windows, macOS y Linux con el mismo código |
| Arranque | Python + dependencias + WebView2 + splash | Un solo ejecutable; instaladores `.msi/.exe`, `.dmg`, `.deb/.rpm/.AppImage` |
| Inteligencias | Gemini, OpenAI, local | + **Claude (Anthropic)** y **Tu servidor** |
| Tu servidor | — | Cualquier API compatible con OpenAI (LM Studio, vLLM, llama.cpp, LocalAI, OpenRouter…), **Ollama** o compatible con Anthropic; botón «Detectar modelos» |
| Modelos de texto locales | 1 (Qwen3.5 4B) | 10 (Qwen3.5 2B/4B/9B, Gemma 4 E2B/E4B/12B, gpt-oss 20B, Qwen3.6 27B y 35B-A3B, Qwen3 Coder 30B) |
| Voces locales | Supertonic | **64**: Supertonic 3 (10), Kokoro v1.0 (21), Piper (32 en 11 idiomas), Matcha |
| Oído local (voz a texto) | Qwen3-ASR | **13**: Qwen3-ASR, Whisper tiny→turbo, Parakeet v3, Canary, FastConformer ES, Moonshine, SenseVoice |
| Ver imágenes / pantalla | Solo Gemini | Gemini, OpenAI, Claude y tu servidor |
| Llamada de voz | Gemini Live, OpenAI Realtime | + llamada encadenada (oído → modelo → voz) con Claude, tu servidor y local |
| Terminal del asistente | PowerShell | PowerShell / zsh / bash según el sistema |

## Arquitectura

```
dino/
├── src/                    Interfaz React + TypeScript (la misma de antes)
│   ├── bridge.ts           Sustituye a window.pywebview.api usando comandos de Tauri
│   └── LocalCatalog.tsx    Catálogos de voces y oído (filtros, probar, descargar)
└── src-tauri/src/
    ├── server.rs           axum en 127.0.0.1:8787: misma API /api/* y /ws/* que FastAPI
    ├── settings.rs         identidad y claves (user/identidad.json, user/claves.json)
    ├── api/                chat, config, notas, tareas, temporizador, reunión, isla,
    │                       local_llm (llama.cpp), realtime (llamada, palabra de activación, cámara)
    ├── providers/          gemini, openai (+ tu servidor / local), anthropic, ollama
    ├── tools/              terminal, archivos, analizar, búsqueda web, visión, pantalla
    ├── voice/              voz y oído locales (sherpa-onnx), voz en la nube y del sistema
    └── desktop/            ventanas Tauri, isla, bandeja, arranque con el sistema
```

La interfaz llama a rutas relativas (`/api/...`), así que el servidor Rust responde con las
mismas formas JSON y los mismos eventos SSE que el Python. Los motores pesados (llama.cpp,
sherpa-onnx, Vosk) se descargan la primera vez que se usan, para el sistema y procesador
de cada equipo.

Los datos del usuario viven en `%APPDATA%\Dino\user` (Windows),
`~/Library/Application Support/Dino/user` (macOS) o `~/.local/share/Dino/user` (Linux).
Se puede cambiar con la variable `DINO_HOME`.

## Desarrollo

Requisitos: Rust estable, Node 20+. En Linux: `libwebkit2gtk-4.1-dev libappindicator3-dev
librsvg2-dev libasound2-dev libxdo-dev`.

```bash
npm install
npm run app:dev      # Vite + Rust con recarga
npm run app:build    # instaladores en src-tauri/target/release/bundle/
cd src-tauri && cargo test --lib
```

El workflow `.github/workflows/build.yml` compila los instaladores de las 5 plataformas al
subir una etiqueta `v*`.

## Diferencias conocidas con el original

- En macOS y Linux la isla no recorta su forma ni tiene el brillo de Windows, y la
  animación de actividad (navegador/copiar) es solo de Windows.
- Grabar el audio del equipo en una reunión necesita en macOS/Linux un dispositivo
  virtual (BlackHole, monitor de PulseAudio); en Windows se graba directo.
- Solo se compiló y probó en Windows x64. El código específico de macOS y Linux todavía no
  se ha compilado: la primera ejecución del workflow de CI lo verificará.
