@echo off
setlocal
cd /d "%~dp0"
if not exist "target\release\modern-aoi-launcher.exe" (
    cargo build --locked --release -p launcher
    if errorlevel 1 (
        pause
        exit /b 1
    )
)
start "" "target\release\modern-aoi-launcher.exe"
