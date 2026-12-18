@echo off
rem Removes the Windows service. Accounts, websites and settings stay.
cd /d "%~dp0"
net session >nul 2>&1
if errorlevel 1 (
  echo This needs an administrator.
  echo Right-click this file and choose "Run as administrator".
  pause
  exit /b 1
)
target\release\sorapanel.exe service uninstall
pause
