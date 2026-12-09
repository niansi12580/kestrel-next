@echo off
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bench-kestrel-next.ps1" %*
if errorlevel 1 (
    pause
    exit /b 1
)
if "%~1"=="" (
    echo %CMDCMDLINE% | find /i "/c" >nul && pause
)
