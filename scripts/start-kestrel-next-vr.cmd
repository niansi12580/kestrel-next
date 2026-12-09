@echo off
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0start-kestrel-next.ps1" -Vr %*
if errorlevel 1 pause
