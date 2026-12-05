@echo off
cd /d "%~dp0"
if exist ".venv\Scripts\python.exe" (
    ".venv\Scripts\python.exe" uac_fishing_monitor.py
) else (
    python uac_fishing_monitor.py
)
