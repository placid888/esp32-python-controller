@echo off
cd /d "%~dp0"
echo === ESP32 Auto Fishing (Dry Run default; edit --live to enable HID) ===
echo ESP32 IP is read from config.json; override with --host ^<ESP32_IP^>
echo Usage example: python -B auto_fishing.py --host 192.168.1.50 --cast-key 9 --live
python -B "%~dp0auto_fishing.py" --cast-key 9
pause
