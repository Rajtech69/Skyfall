@echo off
rem Double-click installer for Skyfall: runs install.ps1 with the policy bypass.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
pause
