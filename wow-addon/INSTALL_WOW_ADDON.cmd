@echo off
chcp 65001 >nul
setlocal EnableDelayedExpansion

set "SRC=%~dp0ESP32AssistBlocks"
set "TARGET="

if exist "D:\World of Warcraft\_retail_\Interface\AddOns\" (
    set "TARGET=D:\World of Warcraft\_retail_\Interface\AddOns\ESP32AssistBlocks"
) else if exist "C:\Program Files (x86)\World of Warcraft\_retail_\Interface\AddOns\" (
    set "TARGET=C:\Program Files (x86)\World of Warcraft\_retail_\Interface\AddOns\ESP32AssistBlocks"
)

if "%TARGET%"=="" (
    echo [錯誤] 找不到《魔獸世界》_retail_\Interface\AddOns 目錄！
    echo 請手動將 "%SRC%" 複製到魔獸 AddOns 目錄下。
    pause
    exit /b 1
)

echo 來源目錄: "%SRC%"
echo 目標目錄: "%TARGET%"

if exist "%TARGET%" (
    for /f %%I in ('powershell -NoProfile -Command "Get-Date -Format yyyyMMdd_HHmmss"') do set "TS=%%I"
    set "BAK=%~dp0backups\ESP32AssistBlocks_!TS!"
    echo 備份舊版插件至: "!BAK!"
    mkdir "!BAK!" >nul 2>&1
    xcopy "%TARGET%\*" "!BAK!\" /E /I /Y >nul
)

mkdir "%TARGET%" >nul 2>&1
xcopy "%SRC%\*" "%TARGET%\" /E /I /Y >nul

if errorlevel 1 (
    echo [錯誤] 複製插件失敗！
    pause
    exit /b 1
)

echo.
echo [完成] 已成功安裝 ESP32AssistBlocks v4.3！
echo 請在《魔獸世界》內輸入 /reload 重新載入介面即可生效。
pause
