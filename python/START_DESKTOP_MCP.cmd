@echo off
cd /d "%~dp0"
echo === Starting Windows Desktop MCP Server (http://127.0.0.1:8765/mcp) ===
echo Keep this window open (or run INSTALL_DESKTOP_MCP_STARTUP.cmd for silent auto-start).
python -B "%~dp0mcp_desktop_server.py"
pause
