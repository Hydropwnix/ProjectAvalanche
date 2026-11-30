@echo off
title Uninstall Enhanced Menus
cd /d "%~dp0.."
if not exist "%~dp0..\_installer\installer.ps1" (
    echo.
    echo   This was started from inside the .zip, so the installer can't find its files.
    echo   Close this window, extract the whole .zip first ^(right-click it -^> Extract All...^),
    echo   then run UNINSTALL.bat from the extracted folder.
    echo.
    pause
    exit /b 1
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0..\_installer\installer.ps1" -Package enhancedmenus -Mode uninstall
echo.
pause
