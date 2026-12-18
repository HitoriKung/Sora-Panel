@echo off
rem Makes SORA PANEL start with Windows, before anyone signs in.
cd /d "%~dp0"
net session >nul 2>&1
if errorlevel 1 (
  echo This needs an administrator.
  echo Right-click this file and choose "Run as administrator".
  pause
  exit /b 1
)
if not exist target\release\sorapanel.exe (
  echo The program is not built yet. Run start.bat once, then close it.
  pause
  exit /b 1
)
tasklist /fi "imagename eq sorapanel.exe" | find /i "sorapanel.exe" >nul
if not errorlevel 1 (
  echo SORA PANEL is running now. Close its window first, then run this file again.
  pause
  exit /b 1
)
target\release\sorapanel.exe service install
pause
