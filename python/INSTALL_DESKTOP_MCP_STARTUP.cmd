@echo off
setlocal
set "SCRIPT_DIR=%~dp0"
set "STARTUP_VBS=%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup\AntigravityDesktopMCP.vbs"

echo Stopping any previous Desktop MCP Server instance...
powershell -NoProfile -Command "Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*mcp_desktop_server.py*' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }"

(
  echo Set WshShell = CreateObject("WScript.Shell"^)
  echo WshShell.CurrentDirectory = "%SCRIPT_DIR%"
  echo WshShell.Run "pythonw -B ""%SCRIPT_DIR%mcp_desktop_server.py""", 0, False
) > "%STARTUP_VBS%"

echo [OK] Installed silent auto-start script:
echo      %STARTUP_VBS%
echo Starting Windows Desktop MCP Server in background now...
wscript "%STARTUP_VBS%"
timeout /t 2 /nobreak >nul
powershell -NoProfile -Command "try { $r = Invoke-RestMethod http://127.0.0.1:8765/health -TimeoutSec 3; Write-Host ('[OK] MCP Server running! Desktop=' + $r.desktop + ', interactive=' + $r.is_interactive_default) } catch { Write-Host ('[WARN] Could not reach http://127.0.0.1:8765/health: ' + $_.Exception.Message) }"
pause
