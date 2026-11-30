@echo off
title Uninstall Custom Menu Background
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\_installer\installer.ps1" -Package background -Mode uninstall
echo.
pause
