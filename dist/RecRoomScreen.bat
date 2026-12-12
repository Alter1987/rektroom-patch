@echo off
setlocal
cd /d "%~dp0"
if not exist "Injector.exe" (
    echo Injector.exe is missing. Repair the game in the RektRoom launcher.
    pause
    exit /b 1
)
"%~dp0Injector.exe" --check-install
if errorlevel 1 (
    pause
    exit /b 1
)
start "RektRoom patch" "%~dp0Injector.exe"
"%~dp0Injector.exe" --wait-ready
if errorlevel 1 (
    pause
    exit /b 1
)
start "" "%~dp0RecRoom.exe" +forcemode:screen
