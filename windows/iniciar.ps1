param([switch]$Revisar)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

$versionFile = Join-Path $root "VERSION"
$appVersion = if (Test-Path $versionFile) { (Get-Content $versionFile -Raw).Trim() } else { "0.0.0" }
if (-not $appVersion) { $appVersion = "0.0.0" }

$venvPython = Join-Path $root ".venv\Scripts\python.exe"
$venvPythonw = Join-Path $root ".venv\Scripts\pythonw.exe"
$requirements = Join-Path $root "backend\requirements.txt"
$depsStamp = Join-Path $root ".venv\luna-deps.txt"
$frontend = Join-Path $root "frontend"
$distIndex = Join-Path $frontend "dist\index.html"
$nodeStamp = Join-Path $frontend "node_modules\.luna-deps.txt"
$voskDir = Join-Path $root "data\vosk\vosk-model-small-es-0.42"

$voskUrl = "https://alphacephei.com/vosk/models/vosk-model-small-es-0.42.zip"
$webview2Url = "https://go.microsoft.com/fwlink/p/?LinkId=2124703"
$pythonUrl = "https://www.python.org/ftp/python/3.12.8/python-3.12.8-amd64.exe"
$nodeUrl = "https://nodejs.org/dist/v22.12.0/node-v22.12.0-x64.msi"
$pythonModules = "fastapi, uvicorn, multipart, google.genai, webview, clr, vosk, ddgs, pystray, PIL, numpy"

function Say([string]$text) {
    Write-Host "  $text"
}

function Step([string]$text) {
    Write-Host ""
    Write-Host "> $text" -ForegroundColor Cyan
}

function Refresh-Path {
    $machine = [Environment]::GetEnvironmentVariable("Path", "Machine")
    $user = [Environment]::GetEnvironmentVariable("Path", "User")
    $env:Path = "$machine;$user"
}

function Has-Winget {
    return [bool](Get-Command winget -ErrorAction SilentlyContinue)
}

function Download([string]$url, [string]$target) {
    $folder = Split-Path -Parent $target
    if (-not (Test-Path $folder)) { New-Item -ItemType Directory -Path $folder -Force | Out-Null }
    $partial = "$target.part"
    if (Test-Path $partial) { Remove-Item $partial -Force }
    Invoke-WebRequest -Uri $url -OutFile $partial -UseBasicParsing
    Move-Item $partial $target -Force
}

function Hash-Of([string[]]$paths) {
    $parts = foreach ($path in $paths) {
        if (Test-Path $path) { (Get-FileHash $path -Algorithm SHA256).Hash } else { "none" }
    }
    return ($parts -join "|")
}

function Python-Version([string]$exe, [string[]]$prefix) {
    try {
        $out = & $exe @prefix -c "import sys; print('%d.%d' % sys.version_info[:2])" 2>$null
        if ($LASTEXITCODE -ne 0 -or -not $out) { return $null }
        return [version]("$out".Trim())
    } catch {
        return $null
    }
}

function Find-Python {
    $candidates = New-Object System.Collections.ArrayList
    if (Get-Command py -ErrorAction SilentlyContinue) {
        foreach ($minor in "3.12", "3.13", "3.11", "3.10") {
            [void]$candidates.Add(@{ Exe = "py"; Args = @("-$minor") })
        }
    }
    foreach ($name in "python", "python3") {
        $command = Get-Command $name -ErrorAction SilentlyContinue
        if ($command -and $command.Source -notlike "*WindowsApps*") {
            [void]$candidates.Add(@{ Exe = $command.Source; Args = @() })
        }
    }
    foreach ($folder in "$env:LOCALAPPDATA\Programs\Python\Python312", "$env:LOCALAPPDATA\Programs\Python\Python313",
                        "$env:ProgramFiles\Python312", "$env:ProgramFiles\Python313") {
        $exe = Join-Path $folder "python.exe"
        if (Test-Path $exe) { [void]$candidates.Add(@{ Exe = $exe; Args = @() }) }
    }
    foreach ($candidate in $candidates) {
        $version = Python-Version $candidate.Exe $candidate.Args
        if ($version -and $version -ge [version]"3.10" -and $version -lt [version]"3.14") {
            return $candidate
        }
    }
    return $null
}

function Ensure-Python {
    $found = Find-Python
    if ($found) { return $found }
    Step "Instalando Python 3.12"
    if (Has-Winget) {
        Say "Usando winget..."
        winget install --id Python.Python.3.12 -e --scope user --silent --accept-package-agreements --accept-source-agreements | Out-Host
    }
    Refresh-Path
    $found = Find-Python
    if ($found) { return $found }
    Say "Descargando el instalador de python.org..."
    $installer = Join-Path $env:TEMP "luna-python-setup.exe"
    Download $pythonUrl $installer
    Start-Process -FilePath $installer -ArgumentList "/quiet", "InstallAllUsers=0", "PrependPath=1", "Include_launcher=1", "Include_test=0" -Wait
    Remove-Item $installer -Force -ErrorAction SilentlyContinue
    Refresh-Path
    $found = Find-Python
    if (-not $found) { throw "No pude instalar Python. Instala Python 3.12 desde python.org y vuelve a abrir Iniciar." }
    return $found
}

function Venv-Ok {
    if (-not (Test-Path $venvPython)) { return $false }
    $version = Python-Version $venvPython @()
    return [bool]($version -and $version -ge [version]"3.10" -and $version -lt [version]"3.14")
}

function Ensure-Venv {
    if (Venv-Ok) { return $false }
    $python = Ensure-Python
    Step "Preparando el entorno de Python"
    if (Test-Path (Join-Path $root ".venv")) {
        Say "El entorno anterior no sirve, lo creo de nuevo."
        Remove-Item (Join-Path $root ".venv") -Recurse -Force
    }
    $prefix = $python.Args
    & $python.Exe @prefix -m venv (Join-Path $root ".venv")
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $venvPython)) { throw "No pude crear el entorno de Python en .venv." }
    return $true
}

function Python-Deps-Ok {
    & $venvPython -c "import $pythonModules" 2>$null | Out-Null
    return ($LASTEXITCODE -eq 0)
}

function Ensure-PythonDeps([bool]$fresh) {
    $wanted = Hash-Of @($requirements)
    $stamped = if (Test-Path $depsStamp) { (Get-Content $depsStamp -Raw).Trim() } else { "" }
    if (-not $fresh -and $stamped -eq $wanted -and (Python-Deps-Ok)) { return }
    Step "Instalando las librerías de Python"
    & $venvPython -m pip install --upgrade pip --disable-pip-version-check -q | Out-Host
    & $venvPython -m pip install -r $requirements --disable-pip-version-check | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "pip no pudo instalar las librerías de backend\requirements.txt." }
    if (-not (Python-Deps-Ok)) { throw "Las librerías se instalaron pero alguna no carga. Revisa el mensaje de arriba." }
    Set-Content -Path $depsStamp -Value $wanted -Encoding ascii
}

function Newest-Source {
    $items = @(Get-ChildItem (Join-Path $frontend "src") -Recurse -File)
    foreach ($name in "index.html", "package.json", "package-lock.json", "vite.config.ts", "tsconfig.json") {
        $path = Join-Path $frontend $name
        if (Test-Path $path) { $items += Get-Item $path }
    }
    $publicDir = Join-Path $frontend "public"
    if (Test-Path $publicDir) { $items += @(Get-ChildItem $publicDir -Recurse -File) }
    return ($items | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1).LastWriteTimeUtc
}

function Frontend-Fresh {
    if (-not (Test-Path $distIndex)) { return $false }
    return ((Get-Item $distIndex).LastWriteTimeUtc -ge (Newest-Source))
}

function Ensure-Node {
    if (Get-Command npm -ErrorAction SilentlyContinue) { return }
    Step "Instalando Node.js"
    if (Has-Winget) {
        Say "Usando winget..."
        winget install --id OpenJS.NodeJS.LTS -e --silent --accept-package-agreements --accept-source-agreements | Out-Host
        Refresh-Path
    }
    if (Get-Command npm -ErrorAction SilentlyContinue) { return }
    Say "Descargando el instalador de nodejs.org..."
    $installer = Join-Path $env:TEMP "luna-node-setup.msi"
    Download $nodeUrl $installer
    Start-Process -FilePath "msiexec.exe" -ArgumentList "/i", "`"$installer`"", "/qn", "/norestart" -Wait
    Remove-Item $installer -Force -ErrorAction SilentlyContinue
    Refresh-Path
    if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
        throw "No pude instalar Node.js. Instálalo desde nodejs.org y vuelve a abrir Iniciar."
    }
}

function Ensure-Frontend {
    if (Frontend-Fresh) { return }
    $lock = Join-Path $frontend "package-lock.json"
    $wanted = Hash-Of @((Join-Path $frontend "package.json"), $lock)
    $stamped = if (Test-Path $nodeStamp) { (Get-Content $nodeStamp -Raw).Trim() } else { "" }
    $hasVite = Test-Path (Join-Path $frontend "node_modules\.bin\vite.cmd")
    $modulesOk = $hasVite -and (($stamped -eq $wanted) -or -not (Test-Path $nodeStamp))
    Ensure-Node
    if (-not $modulesOk) {
        Step "Instalando las librerías de la interfaz"
        Push-Location $frontend
        try {
            if (Test-Path $lock) { npm ci --no-audit --no-fund | Out-Host } else { npm install --no-audit --no-fund | Out-Host }
            if ($LASTEXITCODE -ne 0) { throw "npm no pudo instalar las librerías de la interfaz." }
        } finally {
            Pop-Location
        }
    }
    Set-Content -Path $nodeStamp -Value $wanted -Encoding ascii
    Step "Construyendo la interfaz"
    Push-Location $frontend
    try {
        npm run build | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "No pude construir la interfaz (npm run build)." }
    } finally {
        Pop-Location
    }
}

function Ensure-Vosk {
    if (Test-Path (Join-Path $voskDir "am")) { return }
    Step "Descargando el oído para despertar a la mascota"
    $zip = Join-Path $env:TEMP "luna-vosk.zip"
    Download $voskUrl $zip
    $parent = Split-Path -Parent $voskDir
    if (-not (Test-Path $parent)) { New-Item -ItemType Directory -Path $parent -Force | Out-Null }
    if (Test-Path $voskDir) { Remove-Item $voskDir -Recurse -Force }
    Expand-Archive -Path $zip -DestinationPath $parent -Force
    Remove-Item $zip -Force -ErrorAction SilentlyContinue
    if (-not (Test-Path (Join-Path $voskDir "am"))) { throw "El modelo de voz local no quedó en $voskDir." }
}

function Ensure-LocalEngine {
    $check = "from pathlib import Path; import backend.motor_local as m; m.configure(Path('user')); print('si' if m.engine_installed() else 'no')"
    $has = (& $venvPython -c $check 2>$null | Select-Object -Last 1)
    if ("$has".Trim() -eq "si") { return }
    Step "Descargando el motor de modelos locales (llama.cpp)"
    $install = "from pathlib import Path; import backend.motor_local as m; m.configure(Path('user')); m.ensure_engine()"
    & $venvPython -c $install | Out-Host
    if ($LASTEXITCODE -ne 0) { Say "No pude descargarlo ahora. Se instalará cuando elijas un modelo local." }
}

function Has-WebView2 {
    $id = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    $keys = @(
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$id",
        "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$id",
        "HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\$id"
    )
    foreach ($key in $keys) {
        $value = (Get-ItemProperty -Path $key -Name pv -ErrorAction SilentlyContinue).pv
        if ($value -and $value -ne "0.0.0.0") { return $true }
    }
    return $false
}

function Ensure-WebView2 {
    if (Has-WebView2) { return }
    Step "Instalando Microsoft Edge WebView2"
    $installer = Join-Path $env:TEMP "luna-webview2.exe"
    Download $webview2Url $installer
    Start-Process -FilePath $installer -ArgumentList "/silent", "/install" -Wait
    Remove-Item $installer -Force -ErrorAction SilentlyContinue
    if (-not (Has-WebView2)) { throw "No pude instalar WebView2. Instálalo desde la página de Microsoft y vuelve a abrir Iniciar." }
}

try {
    Write-Host "Dino / Luna  v$appVersion" -ForegroundColor Cyan
    Write-Host "Revisando lo que necesita para arrancar..."
    Ensure-WebView2
    $fresh = Ensure-Venv
    Ensure-PythonDeps $fresh
    Ensure-Frontend
    Ensure-Vosk
    Ensure-LocalEngine
    Write-Host ""
    Write-Host "Todo listo. Version $appVersion" -ForegroundColor Green
    if ($Revisar) { exit 0 }
    $python = if (Test-Path $venvPythonw) { $venvPythonw } else { $venvPython }
    Start-Process -FilePath $python -ArgumentList "desktop.py" -WorkingDirectory $root
    exit 0
} catch {
    Write-Host ""
    Write-Host "No pude preparar el asistente (v$appVersion):" -ForegroundColor Red
    Write-Host "  $($_.Exception.Message)" -ForegroundColor Red
    Write-Host ""
    Read-Host "Presiona Enter para cerrar"
    exit 1
}
