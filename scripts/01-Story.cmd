@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"
set "dry="
if /i "%~1"=="-DryRun" set "dry=-DryRun"
powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "%~dp0start-kestrel-next.ps1" -StoryTools %dry%
set "rc=%errorlevel%"
if not "%rc%"=="0" if not defined dry pause
exit /b %rc%
