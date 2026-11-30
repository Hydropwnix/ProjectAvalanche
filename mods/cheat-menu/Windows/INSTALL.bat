@echo off
title Install Cheat Menu
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\_installer\installer.ps1" -Package cheatmenu -Mode install
echo.
pause
