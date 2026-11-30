@echo off
title RecoilSim - Update Prod data
cd /d "%~dp0"
where py >nul 2>nul
if %errorlevel%==0 (
    py -3 tools\update.py prod %*
) else (
    python tools\update.py prod %*
)
if errorlevel 1 (
    echo.
    echo The update did not finish. If Python isn't installed, get it from https://www.python.org/downloads/
)
echo.
pause
