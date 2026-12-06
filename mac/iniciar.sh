#!/bin/bash
# Prepara y abre Dino en macOS desde el código (equivalente a iniciar.ps1 de Windows).
# Uso: ./iniciar.sh            prepara lo que falte y abre Dino
#      ./iniciar.sh --revisar  solo prepara, sin abrir
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"
# Al copiar desde Windows se pierde el permiso de ejecución: lo dejamos puesto para el doble clic.
chmod +x "$ROOT/iniciar.sh" "$ROOT/build_app.sh" "$ROOT/Iniciar Dino.command" 2>/dev/null || true

APP_VERSION="$(tr -d '[:space:]' < VERSION 2>/dev/null || echo 0.0.0)"
VENV="$ROOT/.venv"
PY="$VENV/bin/python3"
REQ="$ROOT/backend/requirements.txt"
DEPS_STAMP="$VENV/luna-deps.txt"
FRONT="$ROOT/frontend"
NODE_STAMP="$FRONT/node_modules/.luna-deps.txt"
VOSK_DIR="$ROOT/data/vosk/vosk-model-small-es-0.42"
VOICES_DIR="$ROOT/data/voces"
VOSK_URL="https://alphacephei.com/vosk/models/vosk-model-small-es-0.42.zip"
PIPER_BASE="https://huggingface.co/rhasspy/piper-voices/resolve/main/es/es_MX"
PY_MODULES="fastapi, uvicorn, multipart, google.genai, webview, piper, vosk, ddgs, pystray, PIL, numpy, psutil, objc, AppKit, WebKit, Quartz"

step() { printf '\n\033[36m> %s\033[0m\n' "$1"; }
say() { printf '  %s\n' "$1"; }
fail() {
  printf '\n\033[31mNo pude preparar el asistente (v%s):\n  %s\033[0m\n\n' "$APP_VERSION" "$1"
  exit 1
}

hash_of() {
  local out=""
  for path in "$@"; do
    if [ -f "$path" ]; then out+="$(shasum -a 256 "$path" | cut -d' ' -f1)|"; else out+="none|"; fi
  done
  printf '%s' "$out"
}

py_ok() {
  "$1" -c 'import sys; v=sys.version_info[:2]; raise SystemExit(0 if (3,10) <= v < (3,14) else 1)' 2>/dev/null
}

case "$(uname -m)" in
  arm64|aarch64) PY_ARCH="aarch64"; NODE_ARCH="arm64" ;;
  *) PY_ARCH="x86_64"; NODE_ARCH="x64" ;;
esac
TOOLS="$ROOT/tools"
PORTABLE_PY="$TOOLS/python/bin/python3"
PY_URL="https://github.com/astral-sh/python-build-standalone/releases/download/20241016/cpython-3.12.7+20241016-${PY_ARCH}-apple-darwin-install_only.tar.gz"
NODE_VERSION="22.12.0"
NODE_URL="https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-darwin-${NODE_ARCH}.tar.gz"
[ -x "$TOOLS/node/bin/node" ] && export PATH="$TOOLS/node/bin:$PATH"

find_python() {
  for candidate in "$PORTABLE_PY" python3.12 python3.13 python3.11 python3.10 python3 \
                   /opt/homebrew/bin/python3.12 /usr/local/bin/python3.12 \
                   /Library/Frameworks/Python.framework/Versions/3.12/bin/python3; do
    if command -v "$candidate" >/dev/null 2>&1 && py_ok "$(command -v "$candidate")"; then
      command -v "$candidate"
      return 0
    fi
  done
  return 1
}

ensure_python() {
  if find_python >/dev/null; then return; fi
  step "Instalando Python 3.12 (portable, dentro de la carpeta de Dino)"
  local tgz
  tgz="$(mktemp -t dino-python).tar.gz"
  download "$PY_URL" "$tgz"
  rm -rf "$TOOLS/python"
  mkdir -p "$TOOLS"
  tar -xzf "$tgz" -C "$TOOLS"
  rm -f "$tgz"
  find_python >/dev/null || fail "Python quedó descargado pero no arranca en este Mac."
}

ensure_venv() {
  if [ -x "$PY" ] && py_ok "$PY"; then return 1; fi
  ensure_python
  step "Preparando el entorno de Python"
  rm -rf "$VENV"
  "$(find_python)" -m venv "$VENV" || fail "No pude crear el entorno de Python en .venv."
  return 0
}

ensure_python_deps() {
  local fresh="$1"
  local wanted stamped
  wanted="$(hash_of "$REQ")"
  stamped="$(cat "$DEPS_STAMP" 2>/dev/null || true)"
  if [ "$fresh" = "0" ] && [ "$stamped" = "$wanted" ] && "$PY" -c "import $PY_MODULES" 2>/dev/null; then return; fi
  step "Instalando las librerías de Python"
  "$PY" -m pip install --upgrade pip --disable-pip-version-check -q
  "$PY" -m pip install -r "$REQ" --disable-pip-version-check || fail "pip no pudo instalar backend/requirements.txt."
  "$PY" -c "import $PY_MODULES" || fail "Las librerías se instalaron pero alguna no carga. Revisa el mensaje de arriba."
  printf '%s' "$wanted" > "$DEPS_STAMP"
}

ensure_node() {
  if command -v npm >/dev/null 2>&1; then return; fi
  step "Instalando Node.js (portable, dentro de la carpeta de Dino)"
  local tgz
  tgz="$(mktemp -t dino-node).tar.gz"
  download "$NODE_URL" "$tgz"
  rm -rf "$TOOLS/node" "$TOOLS/node-v${NODE_VERSION}-darwin-${NODE_ARCH}"
  mkdir -p "$TOOLS"
  tar -xzf "$tgz" -C "$TOOLS"
  mv "$TOOLS/node-v${NODE_VERSION}-darwin-${NODE_ARCH}" "$TOOLS/node"
  rm -f "$tgz"
  export PATH="$TOOLS/node/bin:$PATH"
  command -v npm >/dev/null 2>&1 || fail "Node.js quedó descargado pero npm no arranca."
}

frontend_fresh() {
  local index="$FRONT/dist/index.html"
  [ -f "$index" ] || return 1
  [ -z "$(find "$FRONT/src" "$FRONT/index.html" "$FRONT/package.json" "$FRONT/vite.config.ts" "$FRONT/tsconfig.json" -newer "$index" -type f 2>/dev/null | head -n 1)" ]
}

ensure_frontend() {
  if frontend_fresh; then return; fi
  ensure_node
  local wanted stamped
  wanted="$(hash_of "$FRONT/package.json" "$FRONT/package-lock.json")"
  stamped="$(cat "$NODE_STAMP" 2>/dev/null || true)"
  if [ ! -x "$FRONT/node_modules/.bin/vite" ] || [ "$stamped" != "$wanted" ]; then
    step "Instalando las librerías de la interfaz"
    if [ -f "$FRONT/package-lock.json" ]; then
      (cd "$FRONT" && npm ci --no-audit --no-fund) || fail "npm no pudo instalar las librerías de la interfaz."
    else
      (cd "$FRONT" && npm install --no-audit --no-fund) || fail "npm no pudo instalar las librerías de la interfaz."
    fi
  fi
  printf '%s' "$wanted" > "$NODE_STAMP"
  step "Construyendo la interfaz"
  (cd "$FRONT" && npm run build) || fail "No pude construir la interfaz (npm run build)."
}

download() {
  local url="$1" target="$2"
  mkdir -p "$(dirname "$target")"
  curl -fL --retry 3 -o "$target.part" "$url" || fail "No pude descargar $url"
  mv "$target.part" "$target"
}

ensure_vosk() {
  [ -d "$VOSK_DIR/am" ] && return
  step "Descargando el oído para despertar a la mascota"
  local zip
  zip="$(mktemp -t luna-vosk).zip"
  download "$VOSK_URL" "$zip"
  mkdir -p "$(dirname "$VOSK_DIR")"
  rm -rf "$VOSK_DIR"
  /usr/bin/ditto -x -k "$zip" "$(dirname "$VOSK_DIR")"
  rm -f "$zip"
  [ -d "$VOSK_DIR/am" ] || fail "El modelo de voz local no quedó en $VOSK_DIR."
}

ensure_voices() {
  local voice path suffix target
  for entry in "es_MX-claude-high:claude/high" "es_MX-ald-medium:ald/medium"; do
    voice="${entry%%:*}"
    path="${entry#*:}"
    for suffix in .onnx .onnx.json; do
      target="$VOICES_DIR/$voice$suffix"
      [ -s "$target" ] && continue
      step "Descargando la voz local $voice$suffix"
      download "$PIPER_BASE/$path/$voice$suffix" "$target"
    done
  done
}

ensure_local_engine() {
  local has
  has="$("$PY" -c "from pathlib import Path; import backend.motor_local as m; m.configure(Path('user')); print('si' if m.engine_installed() else 'no')" 2>/dev/null | tail -n 1 || true)"
  [ "$has" = "si" ] && return
  step "Descargando el motor de modelos locales (llama.cpp)"
  "$PY" -c "from pathlib import Path; import backend.motor_local as m; m.configure(Path('user')); m.ensure_engine()" \
    || say "No pude descargarlo ahora. Se instalará cuando elijas un modelo local."
}

printf '\033[36mDino / Luna  v%s (macOS)\033[0m\n' "$APP_VERSION"
echo "Revisando lo que necesita para arrancar..."
fresh=0
if ensure_venv; then fresh=1; fi
ensure_python_deps "$fresh"
ensure_frontend
ensure_vosk
ensure_voices
ensure_local_engine
printf '\n\033[32mTodo listo. Versión %s\033[0m\n' "$APP_VERSION"
[ "${1:-}" = "--revisar" ] && exit 0
nohup "$PY" desktop.py >/dev/null 2>&1 &
echo "Dino se está abriendo."
