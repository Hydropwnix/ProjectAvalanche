@echo off
title Uninstall Custom Music Player
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\_installer\installer.ps1" -Package music -Mode uninstall
echo.
pause
