# Python 主控台（已放棄維護）

> **這裡大多是測試與暫時用的檔案，不再更新，也不修錯。** 功能已全部移到 [`rust-app/`](../rust-app/)，請從[專案首頁](../README.md)開始看。
>
> **但這個資料夾不能刪**：Rust 主控台仍在用 `config.json`、`data/` 的天賦資料，並把戰鬥紀錄、偏好與備份存在這裡。

以下是停止維護時留下的說明，只供查舊程式用。

## 安裝與啟動

```powershell
cd python
python -m venv .venv
.venv\Scripts\python.exe -m pip install -r requirements.txt
Copy-Item config.example.json config.json
.venv\Scripts\python.exe gui.py
```

> 也可以用 `pythonw.exe START_GUI.pyw` 無黑窗啟動（啟動異常寫入 `python/gui-startup.log`）。控制台有單一實例鎖，重複開啟會直接結束。

## 模組說明（65 支）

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

## 資料檔

| 檔案 | 內容 |
| :--- | :--- |
| `python/data/rogue_talents.json` | 盜賊三專精天賦樹、英雄天賦、每專精 6 套流派（含 Icy Veins 12.1.7 來源）、1~0 配鍵。 |
| `python/data/priest_talents.json` | 牧師：職業樹 20 格、三專精各 20 格、英雄樹（神諭者／御靈者／虛織者）各 12 格；Icy Veins 12.1.7 練等逐級點法與團本／傳奇鑰石／探究流派，Wowhead 交叉確認英雄首選。 |
| `python/data/<職業>_talents.json`（其餘 11 職業） | 戰士、聖騎士、獵人、法師、術士、德魯伊、薩滿、死亡騎士、武僧、惡魔獵人、喚能師：格式同牧師。鍵 1~6 對齊 Python 技能頁 Lv.90 鍵位，補師 7~0 對齊補師配鍵指南，其他專精 7 斷法／8 額外爆發／9 回血／0 大保命；每格都有 DB2 spell ID。 |
| `python/data/spell_reference_12_1.json` | 12.1.7 台服技能名稱精簡參考表（測試用）。 |

天賦頁資料由 wago.tools 12.1.7.71319 DB2（SpellName zhTW／enUS、Spell 說明、Trait* 位置）與 Icy Veins／Wowhead 頁面整理。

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
