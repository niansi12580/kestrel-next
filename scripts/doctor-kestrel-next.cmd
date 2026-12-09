@echo off
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0start-kestrel-next.ps1" -Doctor %*
echo.
pause
