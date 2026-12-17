@echo off
setlocal EnableExtensions EnableDelayedExpansion
chcp 65001 >nul
title Unlock Internet - Setup

set "SRC=%~dp0"
set "DEST=%LOCALAPPDATA%\UnlockInternet"

echo.
echo   Unlock Internet setup
echo   Install to: %DEST%
echo.

taskkill /F /IM winws.exe >nul 2>&1
taskkill /F /IM unlock-internet.exe >nul 2>&1

if not exist "%DEST%" mkdir "%DEST%"

if exist "%SRC%dist.tar.gz" (
    tar -xzf "%SRC%dist.tar.gz" -C "%DEST%"
    if errorlevel 1 (
        echo   [X] failed to unpack files
        pause
        exit /b 1
    )
) else (
    set "EXE=%SRC%..\target\release\unlock-internet.exe"
    if not exist "!EXE!" (
        echo   [X] unlock-internet.exe not found: run cargo build --release first
        pause
        exit /b 1
    )
    robocopy "%SRC%..\zapret" "%DEST%\zapret" /e /i /y /njr /nfl /ndl /xd versions /xf *.enabled *.log *.pid *.tmp *.flag >nul
    robocopy "%SRC%..\tgproxy" "%DEST%\tgproxy" /e /i /y /njr /nfl /ndl /xd __pycache__ /xf *.pyc >nul
    copy /y "%SRC%..\icon.ico" "%DEST%\" >nul
    copy /y "!EXE!" "%DEST%\" >nul
)

if not exist "%DEST%\unlock-internet.exe" (
    echo   [X] install failed: unlock-internet.exe is missing
    pause
    exit /b 1
)

reg add "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v UnlockInternet /t REG_SZ /d "\"%DEST%\unlock-internet.exe\" --autostart" /f >nul

powershell -NoProfile -Command "$ws=New-Object -ComObject WScript.Shell; $sm=(Join-Path ([Environment]::GetFolderPath('StartMenu')) 'Programs\Unlock Internet'); New-Item -ItemType Directory -Force -Path $sm | Out-Null; foreach ($p in @((Join-Path ([Environment]::GetFolderPath('Desktop')) 'Unlock Internet.lnk'), (Join-Path $sm 'Unlock Internet.lnk'))) { $sc=$ws.CreateShortcut($p); $sc.TargetPath='%DEST%\unlock-internet.exe'; $sc.WorkingDirectory='%DEST%'; $sc.IconLocation='%DEST%\icon.ico,0'; $sc.Save() }" >nul 2>&1

echo   [ok] installed
echo   [ok] autostart enabled
echo.

start "" "%DEST%\unlock-internet.exe"
exit /b 0