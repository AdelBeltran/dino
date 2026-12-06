#!/bin/bash
# Empaqueta Dino para macOS: dist-app/Dino.app y dist-app/Dino-{version}-mac.zip (PyInstaller).
# Se corre en un Mac. La app queda para el chip de este Mac (Apple Silicon o Intel).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

PY="$ROOT/.venv/bin/python3"
OUT="$ROOT/dist-app"
APP_NAME="Dino"
BUNDLE_ID="com.softwcloud.dino"
VERSION="$(tr -d '[:space:]' < VERSION)"

[ -x "$PY" ] || { echo "Falta .venv. Corre primero ./iniciar.sh --revisar"; exit 1; }

echo "> Frontend"
npm run build --prefix frontend

echo "> Librerías de backend/requirements.txt"
"$PY" -m pip install -q --disable-pip-version-check -r backend/requirements.txt

echo "> PyInstaller"
"$PY" -m pip install -q --disable-pip-version-check "pyinstaller>=6.0"

rm -rf "$OUT"
mkdir -p "$OUT"

echo "> Icono"
[ -f "$ROOT/data/icons/dino.ico" ] || { echo "Falta data/icons/dino.ico"; exit 1; }
ICONSET="$OUT/icon.iconset"
mkdir -p "$ICONSET"
"$PY" - "$ROOT/data/icons/dino.ico" "$ICONSET" <<'PYEOF'
import sys
from pathlib import Path
from PIL import Image

source, folder = Path(sys.argv[1]), Path(sys.argv[2])
image = Image.open(source)
image.size = max(image.ico.sizes())
image = image.convert("RGBA")
for size in (16, 32, 128, 256, 512):
    image.resize((size, size), Image.Resampling.LANCZOS).save(folder / f"icon_{size}x{size}.png")
    image.resize((size * 2, size * 2), Image.Resampling.LANCZOS).save(folder / f"icon_{size}x{size}@2x.png")
PYEOF
iconutil -c icns "$ICONSET" -o "$OUT/Dino.icns"

# Datos sin la caché de WebKit, los modelos ni las voces de Piper.
# Esas voces (120 MB) y onnxruntime se bajan a user solo si la persona elige Local.
STAGE="$OUT/stage"
mkdir -p "$STAGE"
rsync -a --exclude webview --exclude modelos --exclude voces --exclude 'desktop-ipc.json' --exclude '*.ico' data/ "$STAGE/data/"

"$PY" -m PyInstaller \
  --noconfirm \
  --clean \
  --windowed \
  --name "$APP_NAME" \
  --icon "$OUT/Dino.icns" \
  --osx-bundle-identifier "$BUNDLE_ID" \
  --distpath "$OUT" \
  --workpath "$OUT/build" \
  --specpath "$OUT/spec" \
  --paths "$ROOT" \
  --add-data "$ROOT/frontend/dist:frontend/dist" \
  --add-data "$STAGE/data:data" \
  --add-data "$ROOT/VERSION:." \
  --add-data "$ROOT/backend/requirements.txt:backend" \
  --hidden-import uvicorn.logging \
  --hidden-import uvicorn.loops \
  --hidden-import uvicorn.loops.auto \
  --hidden-import uvicorn.protocols \
  --hidden-import uvicorn.protocols.http \
  --hidden-import uvicorn.protocols.http.auto \
  --hidden-import uvicorn.protocols.websockets \
  --hidden-import uvicorn.protocols.websockets.auto \
  --hidden-import uvicorn.lifespan \
  --hidden-import uvicorn.lifespan.on \
  --hidden-import multipart \
  --hidden-import google.genai \
  --hidden-import webview \
  --hidden-import webview.platforms.cocoa \
  --hidden-import pystray._darwin \
  --hidden-import objc \
  --hidden-import AppKit \
  --hidden-import Foundation \
  --hidden-import WebKit \
  --hidden-import Quartz \
  --hidden-import ApplicationServices \
  --hidden-import AVFoundation \
  --hidden-import PyObjCTools.AppHelper \
  --hidden-import psutil \
  --hidden-import vosk \
  --hidden-import piper \
  --collect-data piper \
  --collect-binaries piper \
  --hidden-import numpy \
  --exclude-module onnxruntime \
  --hidden-import ddgs \
  --hidden-import pystray \
  --hidden-import PIL \
  --hidden-import pypdf \
  --hidden-import soundcard \
  --collect-data soundcard \
  --collect-submodules backend \
  --collect-all vosk \
  --collect-all webview \
  desktop.py

APP="$OUT/$APP_NAME.app"
[ -d "$APP" ] || { echo "No encontré $APP"; exit 1; }

drop_hebrew() {
  # Dino no habla hebreo. nakdimon.onnx pesa unos 20 MB y no hace falta para hablar.
  while IFS= read -r dir; do
    rm -rf "$dir"
  done < <(find "$APP" \( -type d -o -type l \) -path '*/piper/hebrew')
  find "$APP" -name 'nakdimon.onnx' -delete
}

echo "> Sin el modelo de hebreo"
drop_hebrew

echo "> Info.plist (permisos y versión)"
PLIST="$APP/Contents/Info.plist"
set_key() {
  /usr/libexec/PlistBuddy -c "Delete :$1" "$PLIST" 2>/dev/null || true
  /usr/libexec/PlistBuddy -c "Add :$1 $2 $3" "$PLIST"
}
set_key CFBundleShortVersionString string "$VERSION"
set_key CFBundleVersion string "$VERSION"
set_key LSMinimumSystemVersion string "12.0"
set_key NSHighResolutionCapable bool true
set_key NSMicrophoneUsageDescription string "Dino usa el micrófono para escucharte cuando le hablas."
set_key NSCameraUsageDescription string "Dino usa la cámara solo cuando le pides que mire."
set_key NSAppleEventsUsageDescription string "Dino controla otras apps cuando se lo pides."
set_key NSScreenCaptureUsageDescription string "Dino mira la pantalla cuando le pides que haga algo en ella."
set_key NSAudioCaptureUsageDescription string "Dino escucha el audio del Mac para tomar notas de una reunión."
cp "$OUT/Dino.icns" "$APP/Contents/Resources/Dino.icns"
set_key CFBundleIconFile string "Dino.icns"

echo "> Firma local (ad-hoc)"
codesign --force --deep --sign - "$APP"

echo "> Comprobando librerías dentro de la app"
REPORT="$OUT/librerias-faltantes.txt"
if ! DINO_NO_SPLASH=1 "$APP/Contents/MacOS/$APP_NAME" --check-libs "$REPORT"; then
  echo "El paquete quedó sin librerías:"
  cat "$REPORT" 2>/dev/null || echo "sin detalle"
  exit 1
fi
rm -f "$REPORT"
# user es información sensible. La prueba de librerías no debe dejarla en la compilación.
rm -rf "$OUT/user"
drop_hebrew
if find "$APP" \( -name 'nakdimon.onnx' -o -type d -path '*/piper/hebrew' -o -type l -path '*/piper/hebrew' \) -print -quit | grep -q .; then
  echo "El modelo de hebreo sigue dentro de la app."
  exit 1
fi

echo "> Zip de actualización"
ZIP="$OUT/$APP_NAME-$VERSION-mac.zip"
rm -f "$ZIP"
# La carpeta user nunca va en el zip ni dentro de Dino.app. Se crea al abrir, junto a la app.
/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"
rm -rf "$STAGE" "$ICONSET"

echo ""
echo "Listo: $APP"
echo "Zip:   $ZIP"
