# ESP32-2432S028 (Guition 雙 USB CYD) 2.8 吋雙模觸控戰術副螢幕韌體

專為 **ESP32 Rust 魔獸世界控制器** 設計的第二塊獨立 **320×240 全彩抗鋸齒繁體中文觸控戰術副螢幕** 韌體（ESP-IDF v5.5.5 原生 C + FreeRTOS）。

## 硬體規格與腳位對照（Guition 2USB v3 實測版）
- **晶片**：`ESP32-D0WD-V3`（雙核心 240MHz, 4MB SPI Flash DIO 40MHz, WCH CH340 USB 轉序列埠）
- **螢幕**：2.8 吋 `ST7789` 320×240（`BGR` 順序、無色彩反相、Big-Endian RGB565）
  - `MOSI=13`, `MISO=12`, `SCLK=14`, `CS=15`, `DC=2`, `RST=-1`, 背光 `BL=GPIO21`（LEDC PWM 5kHz）
  - 預設方向：**USB 連接埠朝左**（`swap_xy=true, mirror_x=false, mirror_y=false`），支援觸控／電腦端一鍵 180° 翻轉（自動記憶於 NVS）
- **電阻觸控（XPT2046 獨立軟體 SPI）**：
  - `CLK=25`, `MOSI=32`, `MISO=39`, `CS=33`, `IRQ=36`（支援 3 點觸控校正與方向翻轉自動鏡射）
- **背面 5050 RGB 狀態燈（低電位點亮）**：
  - `R=GPIO4`, `G=GPIO16`, `B=GPIO17`（戰鬥綠／群怪橘／模擬黃／待機青）

## Flash 分區規劃（4MB）
| 分區名稱 | 類型 | 起始位址 | 大小 | 用途 |
| :--- | :--- | :--- | :--- | :--- |
| `nvs` | `data/nvs` | `0x009000` | `24 KB` | 儲存 Wi-Fi 帳密、螢幕方向、亮度、3 點觸控校正（零硬編碼機密） |
| `phy_init` | `data/phy` | `0x00F000` | `4 KB` | RF PHY 初始化參數 |
| `factory` | `app/factory` | `0x010000` | `1,344 KB` (`0x150000`) | CYD 雙模觸控戰術 HUD 主韌體（實測約 `872 KB`，餘裕 `35%`） |
| `font_data` | `data/0x40` | `0x160000` | `2,688 KB` (`0x2A0000`) | 4-bit (16 階灰階抗鋸齒) 繁體中文點陣字庫（`16px` 13,880 字 + `20px` 6,046 字，`esp_partition_mmap` 零 RAM 佔用） |

## 雙模通訊架構（有線 USB + 無線 Wi-Fi 雙棲）
1. **方式 2：USB 有線即插即用（`UART0 @ 115200 8N1`）**
   - 直接以單條 USB 線插上電腦（如 `COM4`），無須設定 Wi-Fi 即可雙向收發 UTF-8 JSON（`{...}\n`），並可由 Rust 主控台一鍵把家裡 Wi-Fi 寫入 CYD NVS。
2. **方式 1：Wi-Fi UDP 無線連線（Port `8889`）**
   - 已配網時自動連線家裡 Wi-Fi 並開啟 `UDP :8889`（與原本按鍵器 ESP32-S3 的 `:8888` 完全錯開零衝突）；未配網（或連線連續失敗 8 次）時自動開啟 `CYD-HUD-XXXX`（`192.168.4.1`）網頁配網熱點；熱點使用 WPA2，**密碼為每次開機隨機 8 位數，顯示在 CYD「系統」分頁**，連上家用 Wi-Fi 後熱點與配網網頁會自動關閉。
3. **安全限制**：`wifi_set` 帳密寫入只接受 USB 有線；區網 UDP 送來的 `wifi_set` 一律忽略。

## 編譯與燒錄指令（Windows PowerShell + ESP-IDF v5.5.5）

```powershell
# 1. 載入本機 ESP-IDF v5.5.5 環境
$env:IDF_PATH = "C:\Espressif\frameworks\esp-idf-v5.5.5"
. C:\Espressif\frameworks\esp-idf-v5.5.5\export.ps1
Set-Location C:\esp\projects\esp32-rust-worktree\esp32-cyd-panel

# 2. （選用）重新產生 4-bit 抗鋸齒繁體中文字庫分區檔
python tools\build_cyd_font.py

# 3. 編譯韌體
idf.py build

# 4. 一次燒錄「主韌體 + 分區表 + 0x160000 繁中字庫」至 CYD（請先確認實際連接埠如 COM4）
python -m esptool --chip esp32 -p COM4 -b 460800 --before default_reset --after hard_reset write_flash --flash_mode dio --flash_size 4MB --flash_freq 40m `
  0x1000 build\bootloader\bootloader.bin `
  0x8000 build\partition_table\partition-table.bin `
  0x10000 build\esp32_cyd_panel.bin `
  0x160000 build_assets\cyd_zh_font.bin
```

## 畫面分頁（v1.1）

底部六個分頁：**實戰｜冷卻｜隊伍｜戰報｜釣魚｜系統**。

- **實戰**：左側卡片顯示目前按鍵、技能與最近 5 個送出的按鍵；未戰鬥時「啟動」需長按 0.5 秒（可在主控台關閉）。右側資訊格由主控台設定頁自訂，版面會存在晶片內，開機就顯示。點頂部角色名稱可切換設定檔。
- **冷卻**：依視覺節點判斷各技能是否就緒，並學習每個技能的冷卻長度顯示倒數。
- **隊伍**：團補模組掃到的 5 人血量條。
- **戰報**：◀ ▶ 切換「即時節奏曲線（最近 60 秒 APM）」與最近 5 場戰後結算。
- **釣魚**：水花條、本輪時間、每小時上鉤數與最近 5 筆拾取。
- **系統**：Wi-Fi、方向、色階、亮度、屏保、觸控校正；「診斷資訊」頁顯示運行時間、記憶體、收包速率、丟包數與 UDP 配對碼。

閒置時依主控台設定顯示**待機時鐘**（預設）、魔獸動畫屏保，或只調暗。

## 安全與提示

- **UDP 配對碼**：每台 CYD 有 6 位數配對碼（存 NVS），區網封包須帶 `"k":"配對碼"` 才會被處理；探索用 `ping` 不受限。配對碼只經 USB 回報，主控台以 USB 連線時會自動取得；只用 Wi-Fi 時請在「系統 → 診斷資訊」查看並填入主控台設定頁。可在診斷頁重設。
- **提示音**：P4 喇叭座（GPIO26）接小喇叭後，失聯、身分不符、急停送達／未確認、釣魚上鉤會發出提示音。
- **RGB 燈**：失聯紅燈快閃、身分不符紅燈、模擬模式黃燈慢閃、AoE 黃燈、戰鬥綠燈、釣魚青燈慢閃。

## 新增 JSON 指令（PC → CYD）

| 指令 | 內容 |
| --- | --- |
| `cfg` | `ss` 閒置畫面 0 時鐘／1 動畫／2 只調暗、`lp` 長按啟動、`snd` 提示音、`vol` 音量 |
| `time` | `sod` 一天中的秒數、`date` 日期字樣 |
| `profiles` | `l` 設定檔名稱陣列、`cur` 目前設定檔（觸控選擇回傳 `set_profile` 事件） |
| `cd` | `l`：`[標籤, 就緒, 已冷卻 0.1 秒, 冷卻總長 0.1 秒]` |
| `party` | `en` 是否啟用、`p`：`[血量%, 狀態 0 正常 1 空位 2 死亡 3 超距]` ×5 |
| `curve` | `v` 最近 30 個取樣、`unit` 單位 |
| `tiles` | `t`：`[標籤, 數值, 顏色]`、`sb` 是否顯示場景鈕 |
| `wifi_clear` | 清除 Wi-Fi 帳密（僅 USB） |

`state` 另有 `kh`（送鍵歷史）。`pong` 另回報 `gamma`，USB 回報時附 `pair`。
