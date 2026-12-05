# ESP32 Python Controller（魔獸世界硬體 HID 自動化控制台）

本專案結合 **ESP32-S3 原生 USB HID 韌體**、**Windows Python 圖形化控制台**，以及 **魔獸世界 12.1 (Midnight) 唯讀狀態色塊插件 (`ESP32AssistBlocks` / `/eab`)**，透過純畫面採色與區域網路 UDP JSON 指令，實現高度客製化的戰鬥輔助、5 人本自動補血、敵對目標優先驅散、AoE 群怪切換、施法條防打斷與自動釣魚。

> **安全設計原則**：Python 端完全不讀取或修改魔獸記憶體；僅透過官方畫面像素採樣與 WoW SavedVariables 唯讀檔案連動，並由獨立硬體 ESP32-S3 模擬 USB 鍵盤／滑鼠輸入。

---

## 專案目錄結構

```text
esp32-python-controller/
├── README.md                        本說明文件（含架構、操作與全部 51 支 Python 檔案導覽）
├── VALIDATION.md                    歷次驗證與測試紀錄
├── docs/                            進度與技術文件
├── esp32-uac-fishing/               ESP32-S3 雙模韌體（USB HID + UAC 音訊釣魚 + ST7789 LCD）
├── wow-addon/ESP32AssistBlocks/     魔獸世界 12.1 插件 (/eab)：36 種狀態燈、單鍵規則、介面整理、法術書快照
└── python/                          Windows Python 控制台（共 51 支 .py 模組）
```

---

## 快速上手流程

### 1. 啟動 Python 控制台
```powershell
cd python
python -m venv .venv
.venv\Scripts\python.exe -m pip install -r requirements.txt
Copy-Item config.example.json config.json
.venv\Scripts\python.exe gui.py
```
> 亦可使用 `pythonw.exe START_GUI.pyw` 或桌面捷徑無黑窗啟動（啟動異常會寫入 `python/gui-startup.log`）。

### 2. 日常設定與聯動步驟
1. **魔獸內開啟 `/eab`**：
   - **第一頁「色塊設定 (13)」**：可點擊 `#1～#13` 任一卡片自訂 **36 種偵測條件**（含進戰、敵對目標、王戰、自動斷法、目標可驅散魔法、目標激怒等）。
   - **第三頁「快捷欄燈號」**：對應主快捷欄 `1~0` 純綠燈 `(0,255,0)`，點任一格可自訂該鍵冷卻／射程／資源／DoT 防連發秒數。
   - **第四頁「介面整理」**：一鍵同步 EditMode、Dominos 快捷列、MiliUI 單位框架（血條／施法條）、Chattynator 聊天室、XIV 資訊條與 `/eab` 座標，並支援一鍵 `/reload`。
2. **遊戲輸入 `/reload`**：讓魔獸將最新 `/eab` 設定與角色真實法術書／天賦快照寫入 SavedVariables。
3. **Python 控制台同步**：
   - 切到 **`🎯 技能與採色設定`** → 點 **`🔄 從魔獸 /eab 同步設定`**（自動帶入座標、等級與真實天賦，例如暗牧點了「悲慘」會自動免放暗言術：痛）。
   - 依需求在子分頁設定 **施法條防打斷**、**目標增益優先驅散**、**AoE 白名單**、或 **5 人本小隊補血（含滑鼠框選小隊血條）**。
   - 按 **`儲存設定（目前 Profile）`**。
4. **開始使用**：切到 **`⚔️ 戰鬥主控台`** → 填 ESP32 IPv4 → **`初始化 UDP`** → 確認右上角亮綠燈 → **`啟動視覺監控`**。

---

## `python/` 全部 51 支檔案完整說明

### 一、主程式與介面殼層（GUI / UI）
| 檔案名稱 | 功能說明 |
| :--- | :--- |
| `gui.py` | Tkinter 主控台入口：整合 4 大主分頁（戰鬥主控台、自動釣魚、技能與採色設定、硬體與進階）、UDP 狀態輪詢、單一實例 Mutex 鎖 (`SingleInstanceLock`) 與啟動防呆檢查。 |
| `dashboard_layout.py` | 深色電競風格主題與 4 分頁可捲動主殼層版面配置（含頂部新手教學、ESP32 連線狀態徽章與緊急「停止全部」按鈕）。 |
| `profile_ui.py` | 設定檔管理與「技能與採色設定」核心介面：包含 4 個模組化子分頁（基礎輸出與 `/eab` 同步、防打斷與王戰、AoE 與小隊補血、獵人進階）、10 格免逗號順序、滑鼠框選小隊 ROI 與節點採色表格。 |
| `spec_ui.py` | 版本／等級／職業／專精選擇列與技能書建議卡片：顯示全等級建議鍵位、39 專精主流天賦／循環口訣、7 大補師 `7/8/9/0` 補血鍵位，以及單點 6 色 WA 設定與自訂技能表編輯視窗。 |
| `mini_hud.py` | 精簡置頂可拖曳的迷你浮窗（Mini HUD），適合無邊框視窗化遊玩時快速查看監控狀態與切換 AoE／啟停。 |
| `guided_tour.py` | 互動式新手導覽模組：於控制台上繪製平滑移動的虛擬滑鼠與高亮框，並內嵌擬真《魔獸世界》模擬畫面 (`WowMiniScene`) 逐步演示操作。 |
| `settings_backup_ui.py` | 本機設定檔備份與還原圖形介面，還原前會強制確認目前非監控狀態並經使用者確認。 |
| `wa_simulator_ui.py` | 離線 WeakAuras 6 色塊模擬測試器，免開魔獸即可在本機驗證色塊採色與 ESP32 送鍵反應。 |

### 二、核心視覺偵測與決策引擎
| 檔案名稱 | 功能說明 |
| :--- | :--- |
| `main.py` | 命令列 (CLI) 入口，與 GUI 共用同一套 `DetectorWorker` 核心偵測與決策管線。 |
| `detector.py` | 獨立背景偵測工作執行緒 (`DetectorWorker`)：100Hz 畫面取樣與優先權仲裁（讀條保護 → 5 人本補血 → 目標增益優先驅散 → 獵人印記 → AoE 換目標 → 一般技能），`stop()` 具超時與 `daemon=True` 防卡死保護。 |
| `decision.py` | 技能仲裁與隨機延遲排程引擎 (`DecisionEngine`)：負責最高優先技能挑選、單一 in-flight 事件管理與防連發延遲。 |
| `vision.py` | 基於 `mss` 的高速螢幕擷取封裝 (`GameVision`)，提供單點／3×3／5×5 區域 RGB 取樣。 |
| `skill_model.py` | 技能順序 (`Skill_1..Skill_0`)、固定 HID 按鍵對照、順位正規化與鋒銳射擊預設的單一事實來源。 |
| `wow_sampling.py` | Fail-closed 安全節點取樣工具（純畫面取樣，不碰 GUI 與網路輸出）。 |

### 三、戰鬥策略與防護模組
| 檔案名稱 | 功能說明 |
| :--- | :--- |
| `cast_guard.py` | 玩家施法條防打斷守衛：支援 `dark`（變暗）、`brightness`（變亮）、`color`（指定 RGB）模式與容許穿插鍵，保護讀條與引導法術不中斷。 |
| `dispel_guard.py` | 敵對目標增益優先驅散模組：獨立偵測目標可驅散魔法／激怒色塊，高於所有一般輸出優先送出驅散鍵，內建冷卻節流與全 13 職業驅散技對照提示。 |
| `party_healer.py` | 5 人副本小隊血條掃描器 (`PartyBarScanner`) 與補血／支援策略引擎 (`PartyHealerEngine`)：分離全域 ROI 掃描設定與各職業專精策略（直覺補血、預鋪鎖定、隊友輔助＋協助主坦切怪）。 |
| `aoe_mode.py` | 全職業 AoE 模式狀態機：支援嚴格技能白名單、全域熱鍵切換（如 `F7`）、戰鬥死怪自動換目標、脫戰自動切回單體、提示音與點擊穿透大字浮層。 |
| `boss_priority.py` | 高血量／菁英／首領目標偵測模組：偵測到王戰色塊時自動切換至王戰專屬技能順位。 |
| `mark_opener.py` | 獵人印記開怪狀態機 (`OpenerMark`)：管理開戰前／開戰後印記重試間隔與次數上限。 |
| `mark_icon.py` | 純 NumPy 實作的原生目標減益圖示偵測器，支援與 WA 色塊組成雙保險印記偵測。 |

### 四、角色專精資料與魔獸 `/eab` 聯動
| 檔案名稱 | 功能說明 |
| :--- | :--- |
| `class_registry.py` | 全 13 職業、39 專精的純資料註冊表（含名稱、專精 ID 與各專精建議補血策略）。 |
| `wow_spellbook.py` | 魔獸 12.1（與經典服）各等級練級技能書：內建 1~0 順排建議鍵位、全等級總覽、全 39 專精主流天賦與循環口訣、7 大補師 `7/8/9/0` 補血鍵位對照，以及遊戲天賦連動規則（如暗牧「悲慘」自動排除痛）。 |
| `eab_sync.py` | 魔獸 `/eab` SavedVariables (`ESP32AssistBlocks.lua`) 解析與同步器：讀取真實色塊座標、單鍵開關與角色法術書／天賦快照，並提供節點中文名稱對照。 |
| `spec_data.py` | 設定檔核心樹狀資料結構管理：負責全域設定、職業共用閘門節點與各專精獨立設定（`aoe_mode`、`party_support`、`dispel_guard` 等）的讀寫與相容視圖生成。 |
| `profile_store.py` | 版本化 Profile 儲存層（`config.json`）：負責設定檔遷移、驗證與原子性寫入。 |

### 五、校準、熱鍵、視窗與診斷工具
| 檔案名稱 | 功能說明 |
| :--- | :--- |
| `hotkey_capture.py` | Windows 全域 `F8` 座標與顏色採集背景執行緒（獨立擁有 Win32 訊息迴圈與 MSS 實例，不阻塞 Tk 主執行緒）。 |
| `calibration_hotkeys.py` | 全域 `F9 / F10` 亮度校準熱鍵監聽器，事件安全回傳至 Tk 主執行緒路由。 |
| `calibration_ui.py` | 亮度與色塊校準流程圖形介面，負責引導亮／暗取樣並計算建議門檻。 |
| `brightness_calibration.py` | 唯讀亮度校準演算法，完全獨立於偵測器與傳輸層。 |
| `wow_calibration.py` | 針對魔獸視窗相對座標 (`wow_client`) 的唯讀 `F8` 校準工具。 |
| `wow_window.py` | 唯讀魔獸視窗幾何資訊查詢（取得視窗標題、客戶區座標與前景狀態，不掛鉤也不讀記憶體）。 |
| `wow_geometry_trace.py` | 唯讀視窗幾何變化追蹤記錄器，協助排查視窗移動或縮放造成的取樣偏移。 |
| `target_diagnostics.py` | 節流式即時診斷記錄器（支援 `sink=None` 避免主執行緒卡頓），追蹤節點像素、閘門與送鍵延遲。 |
| `mark_trace.py` | 背景守護寫入執行緒的印記與事件日誌記錄器（輸出至 `python/logs/mark_trace.log`）。 |
| `dry_monitor.py` | Dry Run 觀察模式診斷器：完整運行 `DetectorWorker` 邏輯但阻斷最終實體輸出，用於安全驗證。 |
| `output_guard.py` | 行程內診斷輸出守衛，於 Dry Run 模式阻擋任何意外的 UDP 封包發送。 |
| `output_mode_session.py` | GUI 輸出模式啟動與切換交接模組（預設以正常 UDP 模式啟動，僅明確指定時才進 Dry Run）。 |
| `focus_digits.py` | 固定版面數字辨識原型（用於讀取獵人集中值等可見數字）。 |
| `focus_monitor.py` | 唯讀固定版面資源數值估算器，不涉及輸入與網路。 |

### 六、自動釣魚、音訊與拾取追蹤
| 檔案名稱 | 功能說明 |
| :--- | :--- |
| `auto_fishing.py` | 視覺浮標＋水花偵測自動釣魚控制器，透過 ESP32 UDP HID 執行拋竿與收竿。 |
| `uac_fishing_monitor.py` | ESP32-S3 UAC 音訊釣魚監控面板：透過硬體音訊能量偵測上鉤水聲，含即時波形／紀錄與完整控制介面。 |
| `audio_switcher.py` | 零外部依賴的 Windows 預設音訊播放裝置切換器，方便釣魚模式自動切換輸出至 ESP32 UAC。 |
| `fishing_settings.py` | 依 Profile 讀寫與驗證自動釣魚參數設定。 |
| `wow_loot_tracker.py` | 非侵入式魔獸拾取統計追蹤器，透過解析官方 `/chatlog` 文字檔統計釣魚與打怪收穫。 |

### 七、網路傳輸、硬體設定與備份底層
| 檔案名稱 | 功能說明 |
| :--- | :--- |
| `transport.py` | 非阻塞有界佇列 UDP JSON 傳輸器 (`ESP32Controller`)，背景執行緒負責收發封包與紀錄傳送證據。 |
| `endpoint_settings.py` | ESP32 目標 IP 與 Port 的驗證與持久化儲存。 |
| `lcd_settings.py` | ESP32 雙模 ST7789 LCD（釣魚／戰鬥模式、螢幕保護與休眠秒數）設定與測試模組。 |
| `settings_backup.py` | 本機設定檔驗證與快照備份／還原核心邏輯。 |

### 八、AI 桌面工具與自動化教學腳本
| 檔案名稱 | 功能說明 |
| :--- | :--- |
| `mcp_desktop_server.py` | 本機 Streamable HTTP MCP 伺服器（`http://127.0.0.1:8765/mcp`），提供桌面資訊、全螢幕截圖、滑鼠／鍵盤操作與自動釣魚遠端控制介面。 |
| `windows_automation_tutorial.py` | Windows 自動化控制（螢幕截圖、滑鼠移動、鍵盤輸入）繁體中文入門教學範例腳本（支援安全 Dry Run 演示）。 |

---

## UDP 通訊協定簡介

預設目的 Port 為 **`8888`**，每個封包為單一 UTF-8 JSON 物件（上限 1024 bytes）：

```json
{"action":"lcd_test","message":"UDP OK"}
{"action":"tap","key":"1"}
{"action":"release_all"}
```

## 安全與使用提醒

- UDP 封包無加密與身分驗證，**僅限可信區域網路（LAN）使用**，切勿開放至公網。
- `config.json` 與 `esp32/src/wifi_secrets.h` 含個人座標或 Wi-Fi 機密，請勿公開分享至公開儲存庫。
- 使用任何遊戲輔助工具前請自行評估並遵守遊戲平台規範。
