@echo off
setlocal
chcp 65001 >nul
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0start-kestrel-next.ps1" -Classic -Vr %*
set "kn_rc=%errorlevel%"
if not "%kn_rc%"=="0" if "%~1"=="" pause
exit /b %kn_rc%
