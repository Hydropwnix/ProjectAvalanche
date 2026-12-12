@echo off
title Uninstall On-foot
cd /d "%~dp0.."
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\Installer\installer.ps1" -Mode uninstall
echo.
pause
