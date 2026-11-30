@echo off
title Uninstall Cheat Menu
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\_installer\installer.ps1" -Package cheatmenu -Mode uninstall
echo.
pause
