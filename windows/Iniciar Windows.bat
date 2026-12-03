@echo off
cd /d "%~dp0"
set "VER=0.0.0"
if exist "%~dp0VERSION" set /p VER=<"%~dp0VERSION"
title Dino  v%VER%
echo.
echo   Dino / Luna  v%VER%
echo.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0iniciar.ps1" %*
