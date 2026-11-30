@echo off
rem Puts the songs from your Custom Music folder into Project Avalanche (see README.txt).
cd /d "%~dp0"
where py >nul 2>nul
if %errorlevel%==0 (
    py -3 update_custom_music.py
) else (
    where python >nul 2>nul
    if errorlevel 1 (
        echo Python 3 is needed: install it from python.org and tick "Add python.exe to PATH".
    ) else (
        python update_custom_music.py
    )
)
echo.
pause
