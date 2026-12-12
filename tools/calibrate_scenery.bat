@echo off
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0calibrate_scenery.ps1"
if errorlevel 1 pause