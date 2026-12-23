@echo off
chcp 65001 >nul
title Kovan self-test
cd /d "%~dp0"
kovan-cli.exe test
echo.
pause
