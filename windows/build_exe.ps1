# Empaqueta Luna en una carpeta con .exe para pruebas (PyInstaller onedir).
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

$python = Join-Path $root ".venv\Scripts\python.exe"
$pip = Join-Path $root ".venv\Scripts\pip.exe"
$out = Join-Path $root "dist-exe"
$appName = "Dino"
$icon = Join-Path $root "data\icons\dino.ico"
if (-not (Test-Path $icon)) { throw "Falta data\icons\dino.ico" }

if (-not (Test-Path $python)) { throw "Falta .venv. Corre primero Iniciar Windows.bat" }

Write-Host "> Frontend" -ForegroundColor Cyan
npm run build --prefix frontend
if ($LASTEXITCODE -ne 0) { throw "Falló npm run build" }

Write-Host "> Librerías de backend\requirements.txt" -ForegroundColor Cyan
& $python -m pip install -q --disable-pip-version-check -r (Join-Path $root "backend\requirements.txt")
if ($LASTEXITCODE -ne 0) { throw "No pude instalar las librerías de backend\requirements.txt" }

Write-Host "> PyInstaller" -ForegroundColor Cyan
& $python -m pip install -q --disable-pip-version-check "pyinstaller>=6.0"
if ($LASTEXITCODE -ne 0) { throw "No pude instalar PyInstaller" }

if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Path $out -Force | Out-Null

& $python -m PyInstaller `
  --noconfirm `
  --clean `
  --windowed `
  --name $appName `
  --icon $icon `
  --distpath $out `
  --workpath (Join-Path $out "build") `
  --specpath (Join-Path $out "spec") `
  --paths $root `
  --hidden-import _overlapped `
  --hidden-import asyncio.windows_events `
  --hidden-import asyncio.windows_utils `
  --hidden-import uvicorn.logging `
  --hidden-import uvicorn.loops `
  --hidden-import uvicorn.loops.auto `
  --hidden-import uvicorn.protocols `
  --hidden-import uvicorn.protocols.http `
  --hidden-import uvicorn.protocols.http.auto `
  --hidden-import uvicorn.protocols.websockets `
  --hidden-import uvicorn.protocols.websockets.auto `
  --hidden-import uvicorn.lifespan `
  --hidden-import uvicorn.lifespan.on `
  --hidden-import multipart `
  --hidden-import google.genai `
  --hidden-import webview `
  --hidden-import clr_loader `
  --hidden-import pythonnet `
  --hidden-import vosk `
  --exclude-module piper `
  --hidden-import numpy `
  --hidden-import onnxruntime `
  --collect-binaries onnxruntime `
  --hidden-import ddgs `
  --hidden-import pystray `
  --hidden-import PIL `
  --hidden-import pypdf `
  --hidden-import soundcard `
  --collect-data soundcard `
  --collect-submodules backend `
  --collect-all vosk `
  --collect-all pythonnet `
  --collect-all webview `
  desktop.py

if ($LASTEXITCODE -ne 0) { throw "Falló PyInstaller" }

$appDir = Join-Path $out $appName
if (-not (Test-Path (Join-Path $appDir "$appName.exe"))) {
  throw "No encontré $appName.exe en $appDir"
}
Write-Host "> Comprobando librerías dentro del .exe" -ForegroundColor Cyan
$libReport = Join-Path $out "librerias-faltantes.txt"
$check = Start-Process -FilePath (Join-Path $appDir "$appName.exe") -ArgumentList "--check-libs", "`"$libReport`"" -Wait -PassThru
if ($check.ExitCode -ne 0) {
  $detail = if (Test-Path $libReport) { Get-Content $libReport -Raw } else { "sin detalle" }
  throw "El paquete quedó sin librerías:`n$detail`nRevisa backend\requirements.txt y vuelve a compilar."
}
Remove-Item $libReport -ErrorAction SilentlyContinue

Write-Host "> Copiando interfaz, datos y VERSION" -ForegroundColor Cyan
$frontendDest = Join-Path $appDir "frontend"
New-Item -ItemType Directory -Path $frontendDest -Force | Out-Null
Copy-Item -Recurse -Force (Join-Path $root "frontend\dist") (Join-Path $frontendDest "dist")
$dataSrc = Join-Path $root "data"
$dataDst = Join-Path $appDir "data"
if (Test-Path $dataDst) { Remove-Item $dataDst -Recurse -Force -ErrorAction SilentlyContinue }
New-Item -ItemType Directory -Path $dataDst -Force | Out-Null
# Omite caché WebView2 (puede estar bloqueada) — no hace falta en el paquete.
# El oído para despertar va dentro: lo usan Gemini, ChatGPT y Local.
robocopy $dataSrc $dataDst /E /XD EBWebView /NFL /NDL /NJH /NJS /nc /ns /np | Out-Null
if ($LASTEXITCODE -ge 8) { throw "Falló al copiar data (robocopy $LASTEXITCODE)" }
Copy-Item -Force (Join-Path $root "VERSION") (Join-Path $appDir "VERSION")
$loader = Join-Path $appDir "_internal\webview\lib\runtimes\win-x64\native\WebView2Loader.dll"
if (Test-Path $loader) {
  Copy-Item -Force $loader (Join-Path $appDir "WebView2Loader.dll")
}

# No crear user/: si no existe, el programa abre la configuración inicial.
$userDir = Join-Path $appDir "user"
if (Test-Path $userDir) {
  Remove-Item $userDir -Recurse -Force
}

Write-Host ""
Write-Host "Listo: $appDir\$appName.exe" -ForegroundColor Green
Write-Host "Abre esa carpeta y ejecuta $appName.exe (deja _internal, data y frontend junto al exe)."
