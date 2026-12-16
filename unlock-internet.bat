@echo off
chcp 65001 >nul
title UNLOCK INTERNET 2.0
set "UNLOCK_ROOT=%~dp0."
if not exist "%~dp0zapret\bin\winws.exe" (
    if exist "C:\Users\Admin\Desktop\unlock-internet-master\unlock-internet-master\zapret\bin\winws.exe" (
        set "UNLOCK_ROOT=C:\Users\Admin\Desktop\unlock-internet-master\unlock-internet-master"
    )
)
start "" "%~dp0target\release\unlock-internet.exe" %*
