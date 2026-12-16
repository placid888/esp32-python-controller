# ESP32 WoW Controller Suite（四大核心專案整合版 · `rust` 分支）

本倉庫（`rust` 分支）目前已演進為 **四大核心專案** 協同運作的魔獸世界 12.1 (Midnight) 硬體輔助與雙螢幕生態系（舊版 `python/` 控制台已暫停新開發，保留作為相容資料與基準）：

1. **`rust-app/` — Windows Rust 原生商業風主控台（主力控制核心）**
   - `egui / eframe` 原生 60Hz 無卡頓介面 + DXGI 高速擷取 + 無 GIL 25ms 戰鬥決策引擎（144 項單元測試通過）。
2. **`esp32-uac-fishing/` — 主按鍵器 ESP32-S3 韌體（USB HID + UAC 音訊釣魚 + 小螢幕）**
   - 模擬原生 USB 鍵盤／滑鼠 HID、`UDP :8888` 指令接收、UAC2 喇叭水花音訊自動釣魚。
3. **`esp32-cyd-panel/` — 第二台獨立 ESP32-2432S028 (CYD 2.8 吋) 雙模觸控戰術副螢幕**
   - `320×240` 零閃爍分帶抗鋸齒繁中顯示、USB 有線 (`115200`) ＋ Wi-Fi (`UDP :8889`) 雙模通訊、XPT2046 開機 4 步驗收觸控校正、觸控小鍵盤配網、魔獸 13 職業對戰屏保。
4. **`wow-addon/` — 魔獸世界 12.1 唯讀狀態色塊插件 (`ESP32AssistBlocks` / `/eab`)**
   - 13 顆狀態色塊、心跳燈號、主快捷欄 1~0 單鍵條件燈、角色身分與拾取色塊編碼。

> **安全設計原則**：電腦端完全不讀取或修改魔獸記憶體；只透過畫面像素取樣與 WoW SavedVariables 唯讀檔案連動，並由獨立硬體 ESP32-S3 模擬 USB 鍵盤／滑鼠輸入。插件心跳、角色身分比對等多層保護在狀態不確定時一律「不按」。

---

## 目前進度與未完成／待實測清單（2026-12-16）

### 一、各專案已完成進度

| 專案 | 版本／完成度 | 已完成項目 |
| :--- | :---: | :--- |
| **`rust-app/` (Rust 主控台)** | **100%** | 7 大主分頁、100% Python 功能移植、精確送鍵時間戳記、Mini HUD、CYD 雙模設定與雙向觸控；**手機副屏支援**：多機推送、遙控白名單、遊戲警示轉發、遊戲聲音串流（UDP 8890）、遊戲畫面串流（UDP 8891）、手機抓點與節點按鍵編輯；`144` 項單元測試通過。 |
| **`android-panel/` (戰術副屏 App)** | **1.5** | 實戰／戰況／戰報／工具／系統五頁；工具含主機、畫面、按鍵、釣魚、專業、技能、分析；收聽遊戲聲音、遊戲警示語音與通知、47 種合成音效。詳見 [`android-panel/README.md`](android-panel/README.md)。 |
| **`esp32-cyd-panel/` (2.8 吋 CYD 副螢幕)** | **95%** | 繁中抗鋸齒字庫、USB+Wi-Fi 雙模、開機觸控校正、零閃爍渲染、Wi-Fi 觸控小鍵盤、13 職業屏保。 |
| **`esp32-uac-fishing/` (ESP32-S3 主按鍵器)** | **100%** | USB HID 鍵鼠模擬、UAC 音訊釣魚、`UDP :8888`、ST7789 LCD、電源管理。 |
| **`wow-addon/` (`/eab` 魔獸插件)** | **4.5** | 13 狀態色塊＋心跳、快捷欄條件燈、身分／拾取色塊；4.5 新增遊戲警示色條（22 種事件，位於身分色條下方 30 px）。 |

### 二、尚未完成／待實機驗證項目（Next Todo）

**待實機驗證**（目前只在 Android 模擬器＋假主控台、以及電腦端截圖／錄音煙霧測試驗證過）
- [ ] 真手機＋真主控台＋魔獸：遊戲畫面串流、手機抓點寫入、按鍵編輯後重新開戰生效。
- [ ] 插件 4.5 警示色條在魔獸內實際觸發（Lua 未經機器語法檢查，需進遊戲 `/reload` 確認無錯誤）。
- [ ] 遊戲聲音串流：WASAPI 只錄魔獸程式聲音在真實環境的延遲與斷音情況。
- [ ] CYD 實機：零閃爍渲染、Wi-Fi 鍵盤配網、實戰／釣魚雙向聯動、「僅由 CYD 顯示」分流模式。

**已知限制**
- [ ] 主控台視窗最小化時遙控是否照常：2026-12-16 用同版 eframe 0.31（glow）寫測試程式實測，視窗最小化 60 秒內畫面迴圈仍穩定每秒約 20 次，所以原先「最小化要等還原才執行」的限制應不存在；待用真主控台＋手機確認後劃掉。緊急停止、暫停、離開模式等本來就走背景執行緒。
- [ ] 遊戲畫面（App 2.4，主控台要同步更新，未實測）：全畫面與放大鏡可同時更新（放大時全畫面降為每秒 1 張）；「畫面」「遠端」頁可橫向全螢幕觀看，雙指縮放、拖曳、點選位置，遠端頁全螢幕可直接點擊。
- [ ] 小隊血條範圍要分兩次抓（左上、右下）。
- [x] 設定檔複製／改名／刪除可在手機操作（App 2.2，系統 → 設定檔；主控台先備份，戰鬥或 UDP 連線中拒絕）；釣魚按鍵已可在手機改（App 2.1）。

**手機戰術設定（App 1.9）**
- [x] 工具 → 戰術：安全防護、戰鬥輔助開關與按鍵、技能順序、王戰順序、AoE 白名單，存回設定檔（主控台 `phone_tactics.rs`，模擬器已測）。
- [x] App 2.0：小隊補師設定、條件式插隊規則（手機畫面抓色塊）、戰鬥中改設定立即重新套用（`reload_running_combat`）、實戰頁暫停／繼續送鍵（`VisionMonitor::set_paused`，模擬器已測，待實機驗證）。
- [ ] App 2.1（單元測試通過，尚未在模擬器或實機操作過）：
  - 工具 → 離開：離開模式（收到密語、你死了、失去控制等勾選的遊戲警示 → 主控台停釣、停戰鬥、停送鍵並通知手機）與定時停止（30 分～24 小時）。由主控台 `phone_away.rs` 的背景執行緒執行，手機休眠、主控台視窗最小化也照樣停；離開模式要靠插件 4.5 警示色條。
  - 釣魚頁：拾取統計（各物品數量與比例、可清空）；釣魚按鍵（甩竿、互動、魚餌、開物、清廢）可在手機改。

**手機遠端操作（App 1.6–1.8，待實機驗證）**
- [ ] 工具 → 遠端：啟動魔獸、遠端滑鼠點擊（ESP32 相對移動＋游標閉環對準）、Enter／Esc／方向鍵——尚未在實機測試對準精度。
- [ ] 喚醒電腦：ESP32 韌體新增 `{"action":"wake"}`（USB 遠端喚醒，未掛起時輕推滑鼠），需重新燒錄並在裝置管理員允許 ESP32 喚醒電腦。
- [ ] 關機開機：新增 `esp32-s31-waker/`（Guition S31 開機板，網孔接 WD19TB 基座送網路喚醒封包，自動記住基座 MAC）；已編譯，未燒錄。App 1.8 喚醒時兩塊板子同時送。
- [ ] 外出連回家：電腦裝 Tailscale（未完成安裝）；路由器小米 AX9000 正式版韌體無 Docker，外出喚醒暫不支援。

**規劃中的手機功能**（尚未實作）
- [ ] 排程定時「開始」釣魚（定時停止已在 2.1 完成）。
- [ ] 遠端重啟主控台（網路喚醒改由 S31 開機板處理，見上）。
- [ ] 快速回覆密語、手機觸控按鍵盤。
- [x] 鎖定畫面急停（App 2.3，純手機端）：常駐通知加「緊急停止」按鈕、快速設定「緊急停止」磚，不用解鎖。
- [ ] 桌面小工具、語音指令、手錶通知。
- [ ] 拾取長期趨勢與手機匯出 CSV、多角色管理（本次拾取統計已在 2.1 完成）。

--- | :---: | :--- |
| **`rust-app/` (Rust 主控台)** | **100%** | 7 大主分頁（儀表板／自動釣魚／生活專業／技能與天賦／進階與硬體／戰鬥報告／版本資訊）、100% Python 功能移植、精確送鍵時間戳記、Mini HUD 懸浮列、CYD 雙模設定卡片與雙向觸控連動、`128 / 128` 單元測試通過。 |
| **`esp32-cyd-panel/` (2.8 吋 CYD 副螢幕)** | **95%** | `16px+20px` 4-bit 抗鋸齒繁中字庫分區 (`2.47 MB`)、USB+Wi-Fi 雙模收發、開機 4 步含靶心驗收觸控校正 (`BOOT` 鍵隨時重校)、零閃爍分帶合成渲染、3 層 Wi-Fi 觸控小鍵盤與熱點掃描、魔獸 13 職業對戰屏保。 |
| **`esp32-uac-fishing/` (ESP32-S3 主按鍵器)** | **100%** | USB HID 鍵鼠模擬、UAC 音訊釣魚、`UDP :8888`、ST7789 LCD 樣式／戰後結算／中文點陣顯示、電源休眠管理。 |
| **`wow-addon/` (`/eab` 魔獸插件)** | **100%** | 12.1 (Midnight) 完整相容、13 狀態色塊＋心跳、1~0 快捷欄條件燈、身分／拾取色塊編碼與介面整理。 |

### 二、尚未完成／待實機驗證項目（Next Todo）

- [ ] **CYD 實機體驗驗收**：驗證零閃爍分帶渲染、系統頁「Wi-Fi 鍵盤設定」掃描／輸入家裡 Wi-Fi 密碼並切換 `UDP :8889` 無線模式。
- [ ] **CYD 實戰與釣魚雙向聯動測試**：於魔獸實戰或木樁開啟 Rust 主控台，測試點擊副螢幕「啟動／停止戰鬥」、「單體／AoE」、「單刷／副本／木樁」、「緊急停止」與戰後前 4 招傷害長條圖自動彈出。
- [ ] **CYD 雙螢幕分流模式實測**：勾選設定頁「僅由 CYD 顯示畫面」，確認主 ESP32-S3 專心零干擾高速送鍵。
- [ ] **（可選）CYD 進階增強**：為 CYD 新增副螢幕專用的多配色主題切換，或透過副螢幕即時顯示小隊補血血條狀態。

---

## 目錄

1. [專案目錄結構](#專案目錄結構)
2. [最新功能總覽（2026-12）](#最新功能總覽2026-12)
3. [快速上手](#快速上手)
4. [ESP32 韌體（esp32-uac-fishing）](#esp32-韌體esp32-uac-fishing)
5. [魔獸插件 ESP32AssistBlocks v4.3（/eab）](#魔獸插件-esp32assistblocks-v43eab)
6. [Python 控制台模組說明（65 支，舊版基準已暫停）](#python-控制台模組說明65-支)
7. [資料檔](#資料檔)
8. [UDP 通訊協定](#udp-通訊協定)
9. [測試](#測試)
10. [安全與使用提醒](#安全與使用提醒)

---

## 專案目錄結構

```text
esp32-python-controller/ (rust 分支)
├── README.md                          本說明文件（四大專案總覽與進度紀錄）
├── VALIDATION.md                      歷次驗證與測試紀錄
├── docs/                              進度與技術文件
├── rust-app/                          [專案 1] Windows Rust 原生主控台（主力）
│   ├── Cargo.toml
│   └── src/                           egui 介面、DXGI 擷取、25ms 決策、cyd_panel 雙模通訊
├── esp32-uac-fishing/                 [專案 2] ESP32-S3 主按鍵器韌體（USB HID + UAC 釣魚 + LCD）
│   └── main/
├── esp32-cyd-panel/                   [專案 3] ESP32-2432S028 CYD 2.8 吋雙模觸控戰術副螢幕
│   ├── partitions.csv                 4MB Flash 分區表（含 0x160000 抗鋸齒繁中字庫分區）
│   ├── tools/build_cyd_font.py        4-bit 抗鋸齒繁體中文雙字級字庫產生器
│   └── main/                          零閃爍分帶 UI、XPT2046 4步校正、Wi-Fi 小鍵盤、魔獸屏保
├── wow-addon/                         [專案 4] 魔獸 12.1 插件 ESP32AssistBlocks（/eab）
│   ├── ESP32AssistBlocks/
│   └── INSTALL_WOW_ADDON.cmd          一鍵安裝到 World of Warcraft\_retail_\Interface\AddOns
└── python/                            [舊版基準] Windows Python 控制台（已暫停開發）
```

---

## 最新功能總覽（2026-12）

| 類別 | 功能 | 說明 |
| :--- | :--- | :--- |
| 技能鍵智能化 | 第一階段：戰鬥回放與診斷報告 | 每場戰鬥自動記錄燈號、選鍵、被擋原因與 ESP32 回覆，「📊 戰鬥報告」分頁顯示空轉時間、反應延遲、順位檢查。 |
| 技能鍵智能化 | 第二階段：全職業單鍵條件 | `/eab` 第三頁每格可設主／次資源上下限、充能、目標血量 %、自身增益、觸發高亮、潛行；依專精分開儲存；讀不到（12.x 秘密值）時可選「不亮燈」或「忽略」；`/eab probe` 檢測哪些數值戰鬥中讀得到。 |
| 安全 | 角色身分比對 | 插件畫出「身分色塊」（職業、專精、英雄天賦、角色名稱），Python 比對選的職業，不符立刻暫停送鍵並放開所有按鍵，ESP32 顯示紅色 WRONG CLASS。 |
| 安全 | 插件心跳 | 心跳色塊停止白／橘交替超過 0.3 秒即暫停所有送鍵；心跳位置可在 `/eab` 拖曳，Python 自動跟上。 |
| ESP32 | Wi-Fi 設定不用重新燒錄 | 帳密存 ESP32 記憶體；連不上 30 秒自動開熱點 `ESP32-WOW-XXXX`，手機連上會跳出設定頁；Python「📶 ESP32 Wi-Fi 設定…」可直接送新帳密；「🔍 自動尋找 ESP32」自動填 IP。 |
| ESP32 | 中文 LCD | 戰鬥標題顯示「角色名·專精」，停手 3 秒切身分畫面；釣魚即時顯示拾取物品（品質上色，拾取瞬間大字 4 秒）。 |
| ESP32 | 螢幕保護美化 | 中文職業／招式（12.1 台服名稱）、對話泡泡、粒子特效、畫面震動、殘血「奧義爆發」大招。 |
| 天賦頁 | 全職業 | 13 個職業、39 個專精的三區模擬天賦樹、10～90 級逐級點法、Icy Veins 流派（團本／傳奇鑰石／探究）、1~0 配鍵建議與 `/eab` 連動檢查；套用流派同時寫入 Python 1~0 與遊戲快捷列。 |
| 資料 | 12.1 台服名稱 | 全職業技能名稱、打法循環（40 專精＋7 補師）依 wago.tools DB2 與 Icy Veins 12.1.7 校正。 |

---

## 快速上手

### 1. 安裝與啟動 Python 控制台

```powershell
cd python
python -m venv .venv
.venv\Scripts\python.exe -m pip install -r requirements.txt
Copy-Item config.example.json config.json
.venv\Scripts\python.exe gui.py
```

> 也可以用 `pythonw.exe START_GUI.pyw` 無黑窗啟動（啟動異常寫入 `python/gui-startup.log`）。控制台有單一實例鎖，重複開啟會直接結束。

### 2. 安裝魔獸插件

執行 `wow-addon/INSTALL_WOW_ADDON.cmd`（或手動把 `wow-addon/ESP32AssistBlocks` 複製到 `World of Warcraft\_retail_\Interface\AddOns`），進遊戲後 `/reload`。

### 3. 連接 ESP32

1. ESP32 插上電腦 USB，等螢幕最下方出現 IP。
2. 控制台「戰鬥主控台」按 **🔍 自動尋找 ESP32**（自動填 IP）→ **初始化 UDP** → **測試 LCD**。
3. 第一次使用或換 Wi-Fi：按 **📶 ESP32 Wi-Fi 設定…**，或讓 ESP32 開設定熱點用手機設定（見下方韌體章節）。
4. 燒錄或拔插 ESP32 後，遊戲內輸入 `/console Sound_Restart`，讓魔獸聲音重新送到 ESP32（釣魚需要）。

### 4. 日常使用

1. 魔獸內 `/eab`：
   - **色塊設定**：13 顆狀態燈（進戰、目標、王戰、斷法、驅散、激怒…），「解鎖拖曳」可移動所有方塊。
   - **快捷欄燈號**：主快捷欄 1~0 綠燈，點任一格設定單鍵條件（資源、充能、目標血量、增益…）。
   - **介面整理**：一鍵同步 EditMode、Dominos、單位框架、聊天室與 `/eab` 座標。
   - **身分／拾取**：身分與拾取色塊的開關、位置、目前寫入內容與重疊檢查。
2. 遊戲 `/reload`，把設定與角色快照寫入 SavedVariables。
3. 控制台「技能與採色設定」→ **🔄 從魔獸 /eab 同步設定** → 選職業／專精 → **儲存設定**。
4. 「戰鬥主控台」→ **啟動視覺監控**。UDP 區下方的「🪪 遊戲角色」顯示身分比對結果。

---

## ESP32 韌體（esp32-uac-fishing）

- **開發環境**：ESP-IDF 5.5.5，目標 ESP32-S3（2MB Flash）。
- **編譯燒錄**：
  ```powershell
  cd esp32-uac-fishing
  Copy-Item main\wifi_secrets.example.h main\wifi_secrets.h   # 可留空，之後用手機或 Python 設定
  idf.py build
  idf.py -p COM7 flash      # 按住 BOOT 插 USB 進入燒錄模式；燒完拔插一次（不按 BOOT）
  ```
- **USB 複合裝置**：UAC2 喇叭（Windows 顯示「ESP32 Fishing Speaker」）＋ HID 鍵盤 ＋ HID 滑鼠。
- **Wi-Fi**：
  - 帳密存在 NVS（`wifi_cfg`），沒存過才用 `wifi_secrets.h` 的預設值。
  - 開機或斷線後 30 秒連不上 → 開熱點 `ESP32-WOW-XXXX`（8 位數字密碼顯示在螢幕），手機連上自動跳出設定頁（`192.168.4.1`）。
  - 螢幕最下行顯示狀態與 ESP-IDF 斷線代碼，例如 `WIFI:NO AP 201`、`WIFI:BAD PW 15`。
- **LCD 畫面**：
  - 釣魚：音量條、門檻、上鉤數、IP；拾取時大字 4 秒，之後保留小字一行。
  - 戰鬥：大字按鍵、計數；標題列中文「角色·專精」；停手 3 秒切身分畫面；職業不符顯示紅色 WRONG CLASS。
  - 螢幕保護：聯盟 vs 部落 9 職業對戰動畫，可設定閒置秒數與背光睡眠。
- **中文點陣字**：動態文字（角色名、物品）由 Python 畫好用 `lcd_bitmap` 傳送；螢幕保護的固定句子由 `python/tools/gen_lcd_zh_phrases.py` 產生 `main/zh_phrases.h`。

---

## 魔獸插件 ESP32AssistBlocks v4.3（/eab）

| 分頁／指令 | 說明 |
| :--- | :--- |
| 色塊設定 (13) | Y=166 一排 13 顆狀態燈＋心跳（白／橘交替）。每格 36 種條件可選；「解鎖拖曳 / 常亮測試」可移動全部方塊（含心跳、身分／拾取色塊）。 |
| 常用巨集庫 | 各職業常用巨集一鍵建立。 |
| 快捷欄燈號 | 主快捷欄 1~0 綠燈（預設 Y=194）。單鍵條件：主資源 ≥／≤（法力用 %）、次要資源（連擊點、聖能、靈魂碎片、精華、符文、真氣、秘法充能）、充能層數、目標血量 %、自身增益有／沒有／層數、觸發高亮、潛行；讀不到時「不亮燈」或「忽略」；條件依專精分開儲存。 |
| 介面整理 | EditMode、Dominos、單位框架、Chattynator、XIV 資訊條與座標一鍵同步。 |
| 身分／拾取 | 56 格身分色塊（預設 X=412, Y=166）與下方拾取色塊（Y+10）：開關、座標、解鎖拖曳、目前寫入內容、重疊警告。 |
| `/eab probe [秒數]` | 檢測 13 類數值在戰鬥外／戰鬥中是否為 12.x 秘密值，結果存 `ESP32AssistBlocksDB.secretProbe`（`/eab probe stop` 提早結束）。 |
| 自動聊天紀錄 | 登入自動開 `/chatlog`（拾取清單用；檔案非即時寫入，即時顯示改用拾取色塊）。 |

**色塊編碼（身分／拾取）**：每格 4×8 實體像素，R/G/B 各四階（0/85/170/255）＝6 bits；開頭洋紅＋青色定位，接著 `[magic][版本][長度][資料][CRC-8]`。身分 magic `E`（職業、專精、等級、英雄天賦、名稱 UTF-8），拾取 magic `L`（序號、品質、數量、物品 ID、名稱）。Python 端實作在 `identity_guard.py`，兩邊有 LuaJIT 交叉測試。

---

## Python 控制台模組說明（65 支）

### 一、主程式與介面

| 檔案 | 功能 |
| :--- | :--- |
| `gui.py` | Tkinter 主控台：4 大分頁、UDP 狀態輪詢、單一實例鎖、偵測事件處理（心跳、身分比對、AoE…）、ESP32 中文身分推送、自動尋找 ESP32。 |
| `dashboard_layout.py` | 深色主題與分頁版面、頂部狀態徽章與緊急停止。 |
| `profile_ui.py` | 「技能與採色設定」：基礎輸出與 `/eab` 同步、防打斷與王戰、AoE 與小隊補血、獵人進階、節點採色表格。 |
| `spec_ui.py` | 版本／等級／職業／專精選擇、技能書建議卡、打法循環與補師 7/8/9/0、天賦頁入口。 |
| `rogue_talent_guide.py` | 多職業天賦頁（13 個職業）：三區模擬天賦樹、10～90 級流派、1~0 配鍵建議、套用草稿、`/eab` 連動檢查。依主視窗職業載入 `data/<職業>_talents.json`。 |
| `combat_report_ui.py` | 「📊 戰鬥報告」分頁：最近戰鬥列表、時間軸與文字報告。 |
| `safety_ui.py` | 「💓 心跳與緊急反射」設定分頁。 |
| `wifi_setup_ui.py` | 「📶 ESP32 Wi-Fi 設定」視窗：尋找 ESP32、套用 IP、送出新 Wi-Fi 帳密、手機設定說明。 |
| `mini_hud.py` | 置頂迷你浮窗。 |
| `guided_tour.py` | 互動式新手導覽（虛擬滑鼠＋模擬魔獸畫面）。 |
| `settings_backup_ui.py` | 設定備份與還原介面。 |
| `wa_simulator_ui.py` | 離線 WeakAuras 6 色塊模擬測試器。 |

### 二、偵測與決策

| 檔案 | 功能 |
| :--- | :--- |
| `main.py` | 命令列入口，與 GUI 共用 `DetectorWorker`。 |
| `detector.py` | 背景偵測執行緒：心跳 → 身分比對 → 讀條保護 → 補血 → 驅散 → 印記 → AoE → 一般技能；所有紀錄掛鉤皆 try/except，不影響送鍵。 |
| `decision.py` | 技能仲裁與延遲排程、防連發鎖。 |
| `vision.py` | `mss` 螢幕擷取（單點、3×3、5×5、任意區域）。 |
| `skill_model.py` | 技能順序與 HID 按鍵對照的單一事實來源。 |
| `wow_sampling.py` | Fail-closed 節點取樣。 |
| `hid_keys.py` | ESP32 韌體按鍵規格的 Python 實作。 |

### 三、戰鬥策略與防護

| 檔案 | 功能 |
| :--- | :--- |
| `heartbeat_guard.py` | 插件心跳監控：白／橘停止交替即暫停送鍵並送一次 release_all。 |
| `identity_guard.py` | 身分／拾取色塊解碼；身分與 Python 選的職業／專精不符（連續 2 次）即暫停送鍵；讀不到不擋。 |
| `reflex_guard.py` | 緊急反射層：自身低血量保命與自動斷法插隊。 |
| `priority_boost.py` | 條件式插隊（依色塊把技能排到最前面，最多 5 條）。 |
| `cast_guard.py` | 施法條防打斷。 |
| `dispel_guard.py` | 敵對目標增益優先驅散（13 職業驅散技對照）。 |
| `party_healer.py` | 5 人本小隊血條掃描與補血策略。 |
| `aoe_mode.py` | AoE 模式狀態機（白名單、F7 熱鍵、自動換目標、脫戰切回）。 |
| `boss_priority.py` | 王戰色塊切換王戰順位。 |
| `mark_opener.py` / `mark_icon.py` | 獵人印記開怪與減益圖示偵測。 |

### 四、診斷與紀錄

| 檔案 | 功能 |
| :--- | :--- |
| `combat_recorder.py` | 戰鬥紀錄器：只排入佇列，背景執行緒依「進戰到脫戰 3 秒」切檔，存 `diagnostics/combat_logs/fight_*.jsonl`（最多 60 場）。 |
| `combat_report.py` | 戰鬥分析：各鍵亮燈秒數、送出次數、反應延遲、被擋原因、空轉、ESP32 回覆、順位檢查。 |
| `firmware_replies.py` | ESP32 回覆錯誤說明與「錯誤太多就停止」判斷。 |
| `target_diagnostics.py` / `mark_trace.py` | 節流式診斷與印記事件日誌。 |
| `dry_monitor.py` / `output_guard.py` / `output_mode_session.py` | Dry Run 觀察模式與輸出阻擋。 |
| `wow_window.py` / `wow_geometry_trace.py` | 唯讀魔獸視窗幾何查詢與追蹤。 |
| `focus_digits.py` / `focus_monitor.py` | 固定版面數字辨識原型。 |

### 五、職業資料與 `/eab` 聯動

| 檔案 | 功能 |
| :--- | :--- |
| `class_registry.py` | 13 職業、40 專精註冊表與補血策略。 |
| `wow_spellbook.py` | 12.1 技能書（台服名稱）、1~0 建議、40 專精打法循環與群怪循環、7 補師 7/8/9/0。 |
| `eab_sync.py` | SavedVariables 解析：色塊座標、單鍵規則（依專精）、角色快照、`secretProbe`、身分色塊與心跳位置。 |
| `spec_data.py` / `profile_store.py` | 設定檔資料結構、版本遷移與原子寫入。 |

### 六、校準與熱鍵

| 檔案 | 功能 |
| :--- | :--- |
| `hotkey_capture.py` | F8 座標與顏色採集。 |
| `calibration_hotkeys.py` / `calibration_ui.py` / `brightness_calibration.py` | F9／F10 亮度校準。 |
| `wow_calibration.py` | 魔獸視窗相對座標校準。 |

### 七、自動釣魚與 LCD

| 檔案 | 功能 |
| :--- | :--- |
| `uac_fishing_monitor.py` | ESP32 UAC 音訊釣魚面板；拾取清單（`/chatlog`）＋即時拾取色塊 → ESP32 釣魚畫面顯示物品。 |
| `auto_fishing.py` | 視覺浮標偵測釣魚（舊方案）。 |
| `audio_switcher.py` | Windows 預設播放裝置切換（切到 ESP32 喇叭）。 |
| `fishing_settings.py` | 釣魚參數讀寫。 |
| `wow_loot_tracker.py` | `/chatlog` 拾取解析。 |
| `lcd_settings.py` | LCD 樣式編輯器與測試。 |
| `lcd_identity.py` | 中文轉 1-bit 點陣圖（微軟正黑體）：身分標題、名稱、職業資訊、拾取（含拾取大字兩行）。 |

### 八、網路、Wi-Fi 與備份

| 檔案 | 功能 |
| :--- | :--- |
| `transport.py` | 非阻塞 UDP JSON 傳輸（`ESP32Controller`）與傳送紀錄。 |
| `esp32_wifi.py` | 廣播尋找 ESP32（`discover`）、送出 `wifi_set`、讀 Windows 目前 SSID 與已存密碼。 |
| `endpoint_settings.py` | ESP32 IP／Port 儲存。 |
| `settings_backup.py` | 設定檔備份與還原。 |

### 九、其他工具

| 檔案 | 功能 |
| :--- | :--- |
| `mcp_desktop_server.py` | 本機 MCP 伺服器（桌面截圖、鍵鼠、釣魚遠端控制）。 |
| `windows_automation_tutorial.py` | Windows 自動化入門範例。 |
| `tools/gen_lcd_zh_phrases.py` | 產生螢幕保護中文點陣字 `zh_phrases.h`。 |
| `tools/fast_reaction.py` | 一次性工具：把舊預設 180–280ms 的技能反應延遲改成 25–60ms（先備份 config.json）。 |

---

## 資料檔

| 檔案 | 內容 |
| :--- | :--- |
| `python/data/rogue_talents.json` | 盜賊三專精天賦樹、英雄天賦、每專精 6 套流派（含 Icy Veins 12.1.7 來源）、1~0 配鍵。 |
| `python/data/priest_talents.json` | 牧師：職業樹 20 格、三專精各 20 格、英雄樹（神諭者／御靈者／虛織者）各 12 格；Icy Veins 12.1.7 練等逐級點法與團本／傳奇鑰石／探究流派，Wowhead 交叉確認英雄首選。 |
| `python/data/<職業>_talents.json`（其餘 11 職業） | 戰士、聖騎士、獵人、法師、術士、德魯伊、薩滿、死亡騎士、武僧、惡魔獵人、喚能師：格式同牧師。鍵 1~6 對齊 Python 技能頁 Lv.90 鍵位，補師 7~0 對齊補師配鍵指南，其他專精 7 斷法／8 額外爆發／9 回血／0 大保命；每格都有 DB2 spell ID。 |
| `python/data/spell_reference_12_1.json` | 12.1.7 台服技能名稱精簡參考表（測試用）。 |

天賦頁資料由 wago.tools 12.1.7.71319 DB2（SpellName zhTW／enUS、Spell 說明、Trait* 位置）與 Icy Veins／Wowhead 頁面整理。

---

## UDP 通訊協定

預設 Port **8888**，每個封包一個 UTF-8 JSON 物件（上限 1024 bytes）。

| action | 說明 |
| :--- | :--- |
| `tap` / `press` / `release` / `release_all` | 鍵盤 HID（`{"action":"tap","key":"1"}`）。 |
| `click` / `move` / `scroll` | 滑鼠 HID。 |
| `lcd_test` | 螢幕顯示測試文字（不觸發 HID）。 |
| `lcd_config` / `lcd_style` / `lcd_labels` | 螢幕保護、睡眠、樣式（存 NVS）。 |
| `combat_status` | 戰鬥摘要（專精、ST/AOE、RUN/PAUSED/MISMATCH）。 |
| `lcd_bitmap` | 中文點陣圖：`slot` = `title`／`name`／`info`／`loot`／`loot_big`，`w`、`h`、`data`（base64）、`color`。 |
| `fish_start` / `fish_stop` / `fish_status` / `fish_config` / `fish_subscribe` … | 自動釣魚控制與狀態。 |
| `discover` / `wifi_status` | 回傳裝置資訊（IP、MAC、Wi-Fi 狀態、訊號；不含密碼）。 |
| `wifi_set` | `{"action":"wifi_set","ssid":"...","password":"..."}` 存入 NVS 後重新開機。 |

---

## 測試

```powershell
cd python
Copy-Item config.example.json config.json   # 第一次
$env:PYTHONPATH="$PWD;$PWD\tests"
Get-ChildItem tests\test_*.py | % { python -B -m unittest $_.BaseName }
```

- 目前 16 個測試檔共 148 項通過（詳見 `VALIDATION.md`）。
- `test_addon_slot_rules.py`、`test_identity_guard.py` 的部分測試用 [lupa](https://pypi.org/project/lupa/)（LuaJIT）直接執行插件 Lua 檔；沒安裝 lupa 時自動略過。
- 實機狀態：各功能是否已在遊戲內／ESP32 實測，請以 `VALIDATION.md` 為準。

---

## 安全與使用提醒

- UDP 封包無加密與身分驗證（含 `wifi_set`），**僅限可信區域網路使用**，切勿開放至公網。
- `python/config.json`、`esp32-uac-fishing/main/wifi_secrets.h` 含個人座標或 Wi-Fi 機密，已列入 `.gitignore`，請勿上傳。
- 本專案不做任何規避偵測的功能（例如擬人化亂數時間）。使用任何遊戲輔助工具前請自行評估並遵守遊戲平台規範。
