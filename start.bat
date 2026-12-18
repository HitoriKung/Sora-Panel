@echo off
rem Starts SORA PANEL from this folder. Builds it first when there is no program yet.
cd /d "%~dp0"
if not exist target\release\sorapanel.exe (
  cargo build --release || goto :failed
)
echo Panel: http://localhost:8880
echo The first time, this page asks for the administrator's name and password.
echo Press Ctrl+C to stop.
target\release\sorapanel.exe
if errorlevel 1 goto :failed
exit /b 0
:failed
echo.
echo SORA PANEL did not start. The reason is in the lines above.
pause
exit /b 1
