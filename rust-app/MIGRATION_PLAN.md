# Rust 遷移進度總表 (`rust` 分支)

- **基準版本（Baseline）**：Python `v4.4.0`（Git commit `58d4200`）
- **UI 框架**：純 Rust 原生 `eframe / egui`（GPU 硬體加速）
- **工作目錄**：`rust-app/`（建議以 `git worktree` 獨立檢出，避免干擾 `main`）

---

## 階段進度

### Phase 0：環境準備與商業風 UI 骨架
- [x] 建立 `rust` 分支與獨立 `git worktree`
- [x] 建立 `rust-app/README.md` 與 `rust-app/MIGRATION_PLAN.md`
- [x] 安裝本機 Rust 工具鏈（`rustup` / `cargo`）
- [x] 建立 `Cargo.toml` 與深色商業風主題（載入 Windows 微軟正黑體，支援繁體中文）
- [x] 建立 7 分頁左側導覽列、頂部標題與狀態徽章、底部狀態列（含即時幀率顯示）
- [x] 完成 `cargo build --release` 與 `cargo test` 驗證並推送至 `origin/rust`

### Phase 1：設定檔相容與「版本資訊」分頁
- [x] 唯讀解析既有 `python/config.json`（Profile、UDP 端點、節點結構與色塊預覽）
- [x] 移植「版本資訊」分頁（Rust 程式版本、ESP32 `project_description.json` / `lcd_version`、魔獸插件 `.toc` 與遊戲目錄比對）
- [x] 支援一鍵複製版本摘要與單元測試

### Phase 2：ESP32 UDP 通訊層與「戰鬥主控台」基本控制
- [x] 移植 `transport.py`（獨立 UDP 執行緒、有界佇列、IPv4 驗證、Dry Run 安全鎖、斷線 `release_all`）
- [x] 移植 `firmware_replies.py`（中文錯誤對照與連續致命錯誤自動停止保護）
- [x] 串接「初始化 UDP / 發送 Ping / 全部放開 / 中斷連線 / 停止全部 / 連線狀態徽章 / 即時通訊紀錄」

### Phase 3：DXGI 高速截圖與視覺採色引擎
- [x] 實作 Windows DXGI / `Windows.Graphics.Capture` 螢幕擷取模組（取代 `mss` GDI，含 GDI BitBlt 自動回退）
- [x] 移植像素節點比對、容差判定與 `F8` 採色校準
- [x] 顯示即時 `avg_grab_ms` / `max_grab_ms` 效能監控

### Phase 4：戰鬥決策核心與職業邏輯
- [x] 移植 `decision.py` / `detector.py` 監控迴圈（無 GIL 25ms 穩定節拍）
- [x] 實作 Windows 全域熱鍵（`Delete` 啟停、AOE 切換）
- [x] 讀取 `eab_sync`（魔獸 SavedVariables）與常用職業預設

### Phase 5：其餘分頁逐一補齊
- [x] 自動釣魚（含 UAC 音訊監控）
- [x] 硬體與進階（LCD 設定、Wi-Fi、設定備份還原）
- [x] 戰鬥報告（`/combatlog` / `fight_*.jsonl` 分析）
- [x] 生活專業

### Phase 6：無損安全存檔與實戰戰鬥紀錄器
- [x] JSON DOM 局部無損修補存檔（強制先自動備份＋Windows 原子替換，100% 保留 Python 專屬欄位）
- [x] 支援 F8 採色寫入儲存與一鍵同步 `/eab` SavedVariables 座標至 `python/config.json`
- [x] 非阻塞背景寫檔戰鬥紀錄器（`fight_rust_*.jsonl`），戰鬥結束自動刷新戰報分頁

### Phase 7：實戰安全防護閘門（Heartbeat / Identity / Cast Guard）
- [x] 移植 `heartbeat_guard.py`（插件白／橘交替心跳監控，畫面凍結或被擋超過 `timeout_ms` 立刻暫停送鍵）
- [x] 移植 `identity_guard.py`（插件 v4.3 56 格四階色條 CRC-8 解碼，連續不符即鎖定送鍵，支援新手未選專精）
- [x] 移植 `cast_guard.py`（`dark` / `brightness` / `color` 三模式施法防打斷＋`allow_keys` 白名單穿插放行）
- [x] 整合進無 GIL 背景視覺執行緒（0 額外全螢幕截圖開銷）並於「戰鬥主控台」即時顯示安全防護燈號與攔截統計

### Phase 8：進階職業與戰鬥輔助邏輯
- [x] 移植 `reflex_guard.py`（緊急反射層：自身低血量保命 `LowHP` 優先於目標讀條自動斷法 `Interrupt`，各具獨立冷卻）
- [x] 移植 `dispel_guard.py`（敵對目標增益優先驅散，高於一般輸出且具冷卻保護）
- [x] 移植 `boss_priority.py`（高血量／菁英／首領目標動態切換技能順位）
- [x] 移植 `priority_boost.py`（條件式觸發技插隊，最多 5 條規則，嚴守 `require_base` 與 AoE 白名單）
- [x] 移植 `mark_opener.py`（獵人印記開場重試計時器，依 `Node_Mark` 視覺訊號與換目標自動重設）

### Phase 9：實戰懸浮小視窗（Mini HUD）與 ESP32 LCD 中文同步
- [x] 實作 `eframe` 原生置頂無邊框 Mini HUD 懸浮控制列（可拖曳、收合／展開、監控啟停、單體／AoE 切換、急停與狀態列）
- [x] 實作 `lcd_sync.rs`（Windows 原生 GDI 1-bit 微軟正黑體中文點陣圖＋Base64、1024-byte 封包保護）
- [x] 串接角色身分相符／不符自動推送中文點陣至 ESP32 LCD，並於「硬體與進階」提供 4 套 LCD 主題與手動一鍵同步

### Phase 10：5 人小隊補師與隊友支援系統（`party_healer`）
- [x] 移植 `PartyBarScanner`（5 格 10 段血條演算法、抗文字／圖示遮擋、辨識空位／死亡／超距、50ms 節流擷取）
- [x] 移植 `PartyHealerEngine`（5 大策略：`holy` / `direct_heal` / `discipline` / `preventive_heal` / `ally_utility`，兩段式選目標＋施法、護盾／耀鎖定與戰鬥中自動 `assist_key`）
- [x] 串接至戰鬥迴圈最高戰術層並於「戰鬥主控台」即時顯示 5 格小隊血量與動作次數

### Phase 11：圖形化參數編輯器與無損安全存檔
- [x] 實作 `save_runtime_settings_safely`（完整參數與按鍵衝突驗證＋強制自動備份＋局部 JSON DOM 修補＋Windows 原子替換，100% 保留 Python 專屬欄位）
- [x] 於「硬體與進階」分頁提供三大安全防護、五大進階戰術與 5 人小隊補師的可摺疊圖形化編輯器與一鍵存檔／還原

### Phase 12：一鍵場景模式、戰後自動拾取剝皮與魔獸前景守衛
- [x] 移植 `scene_modes.py`（單刷／5人副本／打木樁／自動釣魚 4 大場景一鍵切換＋盜賊潛行保護＋自動無損存檔，整合至主控台與 Mini HUD）
- [x] 移植 `profession_assist.py`（非阻塞戰後自動拾取與自動剝皮狀態機，重進戰立刻讓位，於「生活專業」分頁提供開關與無損存檔）
- [x] 實作 Windows 原生魔獸前景視窗守衛（250ms 節流檢查前景視窗，切出魔獸自動暫停送鍵防誤按）

### Phase 13：深度戰鬥效率分析與 ESP32 LCD 戰鬥結算推播
- [x] 移植 `combat_efficiency.py` 核心（依職業專精判定 1.0s / 1.3s GCD、過濾無效連按估算有效施放與利用率、偵測重按浪費鍵與白話優化建議）
- [x] 移植 `combat_summary` 全螢幕 4 格中文點陣結算推播至 ESP32 LCD（支援手動一鍵推播與戰後自動推播開關）

### Phase 14：自動判別群怪 AoE、一鍵採集上坐騎與 ST7789 即時預覽畫布
- [x] 移植 `aoe_mode.py::observe_auto`（`AutoAoeDetector` 防抖動自動切換 AoE，尊重手動 F7 切換並於亮燈手動關時自動壓制）
- [x] 移植 `GatherMountRunner` 非阻塞兩段式「採集互動鍵 → 等待讀條 → 自動上坐騎」（支援隨時急停）
- [x] 於「硬體與進階」分頁以 `egui::Painter` 實作 ESP32-S3 ST7789（240×135）所見即所得即時預覽畫布（含 16×16 像素圖案與三狀態切換）

### Phase 15：Windows 釣魚自動音訊切換與遊戲安全重新載入
- [x] 移植 `audio_switcher.py`（Windows 原生 Registry + Core Audio COM `IPolicyConfig`，一鍵切換 ESP32 釣魚喇叭與還原原本喇叭）
- [x] 移植 `game_reload.py`（`ReloadPrompter` 非阻塞安全排程，待實機連線＋魔獸前景＋脫戰瞬間送出 `ctrl+shift+f11`，整合至 Mini HUD）

### Phase 16：全套全域熱鍵與提示音、WoWCombatLog 原生戰報與 12.1 專精速查
- [x] 擴充全域熱鍵：`F12` 急停、`Ctrl+Delete` 開關迷你列、`Ctrl+Alt+1/2/3` 一秒熱切場景，並加入非阻塞 Windows 原生 AoE 切換提示音
- [x] 實作 `wow_combatlog.rs`（唯讀尾端 4MB 高速解析魔獸 `WoWCombatLog-*.txt` 最新一場真實 DPS／總傷／爆擊率／斷法／前 4 名技能，支援一鍵推播至 ESP32 LCD）
- [x] 實作 `class_presets.rs`（全 13 職業 × 39 專精 12.1 Midnight 循環速查，整合至「技能與採色」分頁）

### Phase 17：插件同步、亮度校正與快速導覽
- [x] 實作 `addon_sync.rs`（魔獸插件一鍵比對、強制備份與安全同步至 `_retail_\Interface\AddOns\ESP32AssistBlocks`）
- [x] 實作 `brightness_cal.rs`（暗態／亮態亮度門檻自動校正助手＋低對比度警告）
- [x] 擴充 `vision.rs` 完整支援 `wow_client` 相對視窗座標換算（移除最後一處佔位註解）
- [x] 整合互動式「❓ 快速導覽與快捷鍵一覽」彈窗至頂部標題列

---

### Phase 18：送鍵與急停改走背景執行緒、移除公開 IP（2026-12-12）
- [x] 移除程式碼中的實際區網 IP：UDP 預設值改為空白並顯示提示文字，測試改用文件專用位址 `192.0.2.10`（**已推送的 Git 歷史仍保留舊值**）
- [x] `transport.rs` 新增跨執行緒共用的 `CommandSink`，Dry Run／未連線／斷線／佇列滿規則與 `send_command` 相同
- [x] 戰鬥執行緒直接把按鍵排進 UDP 佇列，不再等 UI 每 50ms 一次的畫面更新；UI 只負責記錄與日誌
- [x] 全域熱鍵直接處理：戰鬥中按 `Delete` 立刻停止送鍵、AoE 熱鍵直接切換、`F12` 立刻停止並送出 `release_all`，再通知 UI 收尾
- [x] 背景執行緒有事件時主動喚醒 UI 重繪
- [x] `VisionMonitor::is_running()` 改看執行緒是否真的還活著；戰鬥執行緒自行結束時 UI 自動收尾並存檔戰鬥紀錄
- [x] 新增 5 個測試（共 59 個通過）；release 編譯與 6 秒啟動冒煙測試通過
- [ ] 實機驗證：視窗最小化時送鍵與 F12 急停是否正常、送鍵延遲是否改善（尚未在遊戲中測試）

### Phase 19：補齊未移植模組（2026-12-12，批次 1～11 完成，未 commit）
- [x] 設定管理（`profile_store` / `settings_backup`）→ `profile_admin.rs`：Profile 複製新增、改名、刪除、寫回 `last_used`、切換職業專精；備份改用與 Python 相同的 `.wowbackup.json`（SHA-256）格式，可還原 Python／Rust 備份及 Rust 自動備份；修改前必備份、寫入前比對雜湊避免覆蓋 Python 剛存的內容；`serde_json` 開啟 `preserve_order` 保留欄位順序
- [x] 傷害結算色條（`damage_strip`）→ `damage_strip.rs`：解碼、分頁收齊、補寫到剛結束的戰鬥紀錄、戰報與 LCD 沒有 /combatlog 時改用它的 DPS／總傷；身分色條解碼抽成共用 `decode_frame_cells`
- [x] 跨場分析（`combat_optimizer`）→ `combat_optimizer.rs`：依職業專精／分類彙整、移動擬合站立秒數、連點冗餘建議、一鍵調高防連發冷卻、歸零戰鬥紀錄（按兩次確認）
- [x] Rust 戰鬥紀錄 meta 補 `class_id` / `spec_id`，Python 戰報也能分組
- [x] 職業循環一鍵套用（`class_logic_presets` + `class_logic_ui` + `wow_spellbook.get_spells`）→ `class_logic.rs`、`class_logic_ui.rs`：
  - 靜態資料（39 專精邏輯、技能書、AoE 推薦順序、天賦熱鍵、施法資料、12.1 技能名稱表）由 `tools/export_class_logic_data.py` 匯出成 `data/class_logic_data.json`（約 290 KB）內嵌，執行時不需要 Python；Python 資料更新後重跑匯出腳本
  - 移植專精參數驗證、統一分區（1~0、Shift+1~0：群怪／擴充／驅散控場機動／巨集）、/eab 規則、群怪白名單、循環說明鍵位改寫、/eab 內建巨集自動帶入（含自動按安全檢查）、`Pending.lua` 產生與寫入（先自動同步插件、保留 PendingCombatLog）
  - 一鍵套用：寫回 config.json（先備份到 `python/backups/`）、只啟用已解鎖輸出鍵、第二排依開關建立／停用、存專精參數、反射守護鍵、群怪白名單；套用後排程遊戲重新載入
  - 角色等級與版本共用 Python 的 `guide_state.json`
  - 「技能與採色」分頁的靜態速查卡改成可調參數、預覽 20 格擺位與 Icy Veins 循環說明的卡片
- [x] 遊戲按鍵綁定（`game_bindings` + `hid_keys` + `eab_sync.choose_enemy_count_block`）→ `game_bindings.rs`
- [x] /eab 內建巨集庫解析（`eab_macros_parser.parse_builtin_macros_lua`）→ `class_logic::parse_builtin_macros_lua`（`eab_sync` 新增共用的 `parse_lua_table_after`、數字鍵排序 `lua_array_values`，字串支援 `\r`）
- [x] 傷害結算改顯示台服技能名稱、對到的鍵位與每次施放平均傷害（對齊 `combat_efficiency.damage_breakdown`）
- [x] 技能計算器（`skill_calc` + `skill_calc_ui`）→ `skill_calc.rs` 與職業循環卡片下方的「技能計算」卡：四種情境（站樁／高機動／練等快殺／精英長戰）、每鍵權重與打得完比例、平常／王戰兩套順序一鍵套用（讀條技一律加「移動中不放」、寫 `skill_priority`、`boss_priority.skill_priority`、`skill_calc` 紀錄）與還原上一套；確認對話框改成「再按一次確認」
- [x] 跨場分析補上每鍵每次施放平均傷害（`avg_dmg_by_key`），技能計算可勾選「用實測傷害校正權重」（Python 介面沒有這個入口，屬新增）
  - Python `combat_optimizer` 傷害色條那一支讀 `sp['damage']`，但 `damage_breakdown` 的欄位叫 `amount`，所以永遠累計不到；Rust 照原本意圖讀傷害量。/combatlog 那一支行為相同
- [x] 職業天賦頁（`rogue_talent_guide`）→ `talent_guide.rs`、`talent_guide_ui.rs`：職業循環卡片的「🌳 天賦頁」開獨立視窗；三棵天賦樹（通用／英雄／專精）依等級標示建議點數、/eab 快照已學會／待點、點格子看說明；階段攻略、1~0 配鍵建議、/eab 連動檢查清單；套用流派配鍵（先備份，寫目前 Profile 選的專精，同步 Pending.lua）
  - 天賦資料（`python/data/*_talents.json`，約 2.6 MB）執行時直接讀，不內嵌
  - 對照答案由 `tools/export_talent_golden.py` 產生 `data/talent_golden.json`：13 職業全部專精與流派 × 4 個等級 × 5 種 /eab 狀態的檢查清單、Pending.lua（存 SHA-256）、點數分配，以及 4524 筆名稱換行，全部一致
  - 套用確認改成「再按一次」；寫入 Pending.lua 改用共用函式（會先同步插件、保留 PendingCombatLog）
  - `spec_data`（Python 設定樹轉舊版平面設定）不需要移植：Rust `config.rs` 直接讀樹狀設定，Python `ensure_tree` 已把 13 職業全部專精寫進 config.json
- [x] 技能表編輯（`spec_ui.open_spellbook_editor` + `wow_spellbook.save/reset_custom_spec_spells`）→ `spellbook_editor.rs`：職業循環卡片「✏️ 編輯技能表」，新增／修改／刪除（最多 10 列）、驗證規則相同、寫 `python/custom_spellbook.json`（與 Python 共用、相同 JSON 格式），存檔後職業循環與技能計算立即改用
- [x] 單點 6 色 WA 色塊（`spec_ui.open_wa_six_color_dialog`）→ 同檔「🎨 單點 6 色 WA」：Python 是改表單後要再按「儲存設定」，Rust 版直接備份並寫入 config.json
- 技能書卡片（`spec_ui.create_spellbook_card` 的已解鎖技能、即將解鎖、全等級總覽）與「一鍵套用建議快捷鍵」：由職業循環卡片的 20 格預覽與一鍵套用取代，不另外移植
- [x] 視覺化 20 格技能條（`action_bar_designer_ui`）→ `bar_designer.rs`、`bar_designer_ui.rs`：職業循環卡片「🎮 20 格技能條」；兩排 20 格拖曳交換、右鍵清空、選中格情境規則（自動情境／免射程／參與亮燈）、技能與巨集庫（本職業／通用／遊戲自建 /m／本專精技能／全部，可搜尋、雙擊放入）、重載建議、同步（先備份，寫節點、第二排座標、群怪白名單、`_custom_bars`，再寫 Pending.lua 含按鍵綁定與 /eab 色塊需求）；同步確認改成「再按一次」
- [x] 魔獸自建巨集 `macros-cache.txt`（`eab_macros_parser.parse_wow_macros_cache` / `load_wow_custom_macros`）→ `bar_designer::parse_wow_macros_cache`、`load_wow_custom_macros`
  - 對照答案 `tools/export_bar_golden.py` → `data/bar_golden.json`：13 職業全部專精 × Lv.5／30／90 × 預設／關閉巨集與輔助鍵，共 240 組預設 20 格與規則，以及 macros-cache 範例解析，全部一致
- [x] 插件 token 與套用時間改用本機時間（`GetLocalTime`），與 Python 一致
- 驗證方式：匯出腳本同時產生 `data/class_logic_golden.json`（13 職業 × 全專精 × Lv.5／30／90 × 預設／全反向參數，共 240 組 Python 實際輸出），Rust 測試逐組比對參數、20 格擺位、規則、群怪白名單、說明文字與巨集帶入，全部一致；也故意改壞一行確認比對會抓到。技能計算另有 13 職業 × 全專精 × Lv.30／90 × 4 情境（高機動多一組 0.8 秒站立）的 Python 輸出，比對順序、說明、打得完比例與表格每一欄，全部一致
- 已知落差：
  - 獵人鋒銳射擊節奏與獵人印記偵測的設定控制項沒有放進這張卡片（批次 10 已放到「進階安全與戰術參數」）
- [x] 釣魚拾取清單（`wow_loot_tracker` 與 `uac_fishing_monitor` 拾取部分）→ `loot_tracker.rs`、`loot_ui.rs`：自動釣魚頁新卡片；讀 `Logs\WoWChatLog.txt`（先找 SavedVariables 所在版本目錄）、載入歷史、清空、統計數量與佔比、寫 `fishing_debug/uac_fishing_loot.csv`；插件拾取色塊（身分色塊下方 10px，magic 0x4C）有新序號就推 ESP32 釣魚畫面拾取行與大字（含品質顏色）；「歸零統計」一併清空。只在自動釣魚頁或 ESP32 釣魚啟動時輪詢（色塊 0.3 秒、聊天紀錄 0.8 秒）
  - 聊天紀錄解析對照 Python 正規式的 13 種寫法（含中括號失敗退回純文字），全部一致
- [x] 移動偵測（`movement_probe`）→ `diagnostics::is_moving`；戰鬥紀錄 frame 補上 `active`（有取樣戰鬥節點用它，否則用有目標）與 `moving`。之前 Rust frame 沒有 `active`，戰報的移動中斷統計一直是空的
- [x] 診斷紀錄（`target_diagnostics`、`dry_monitor` 的紀錄部分、`log_rotate`）→ `diagnostics.rs`：`diagnostics/node_target_runtime.jsonl`（節點狀態改變或每 0.75 秒、送鍵 DISPATCH_TRACE、開始／停止）、Dry Run 時另寫 `dry_monitor_runtime.jsonl`（STATE、WOULD_SEND、MONITOR_STOP 含次數）；超過 5 MB 輪替 `.1`；背景執行緒寫檔，佇列滿就丟棄
  - 差異：Rust 從 UI 執行緒的視覺快照取樣（受畫面更新頻率限制），不是每個 25ms 節拍；WOULD_SEND 不再重新驗證閘門（Rust 戰鬥執行緒已決定送出），改附上最近一次狀態
- [x] 不需移植：`focus_digits`／`focus_monitor`（沒被任何地方引用的集中值讀取原型）；`mark_trace` 的獵人標記轉換細節（Rust 標記開場在戰鬥執行緒內，`Node_Mark` 取樣已由節點診斷紀錄涵蓋）
- [x] 互動式新手導覽（`guided_tour`）→ `guided_tour.rs`：「❓ 導覽」視窗新增「🎓 開始互動導覽」；7 步依序切換到對應分頁，導覽卡內播放擬真魔獸畫面動畫（技能優先、F8 採集、施法防打斷、實戰），每步 6.5 秒自動前進，可暫停、上一步、下一步、Esc 關閉。步驟文字改成 Rust 介面的按鈕名稱
  - 差異：沒有畫整個主視窗的透明浮層與移動指標／高亮框（egui 無法跨元件定位），改在說明裡指出按鈕位置
- [x] 離線 WA 6 色模擬器（`wa_simulator_ui`）→ `guided_tour.rs`：F8 採集卡片「🧪 離線 WA 測試」；置頂無邊框 44×44 色塊（預設對準 Skill_1），7 色按鈕、移動座標、每秒自動輪播
- [x] 不需移植：`windows_automation_tutorial`（沒被 GUI 引用的獨立教學腳本）
- 驗證：97 個測試通過，編譯零警告；尚未在遊戲中測試；天賦頁、20 格技能條、技能表編輯、拾取卡片、導覽與 WA 模擬器都還沒目視檢查排版；WA 色塊在高 DPI／多螢幕下的實際位置要實測
- [x] 獵人印記原生目標圖示偵測（`mark_icon`）→ `mark_icon.rs`：範本（55×55）與 Pillow 雙線性縮放、正規化相關比對、門檻與 R 通道下限完全照 Python；`tools/export_mark_icon_data.py` 匯出範本與對照答案（10 種縮放尺寸逐像素一致、8 組合成比對、ROI 解析）。戰鬥執行緒依 `hunter_mark_detect_mode` 決定印記判斷：`wa_node` 只看 WA 綠方塊、`debuff_icon` 只看圖示、`both` 兩者任一（WA 已亮就不再截圖）
- [x] AoE 自動換目標（`aoe_mode.AoeTargetController`）→ `decision::AoeTabScheduler`：戰鬥中目標死亡／消失時，依緩衝、重試間隔、上限次數送 `tab_key`（預設 f11）；不清除技能冷卻
- [x] AoE 脫戰自動回單體改成與 Python 相同：這次開啟 AoE 後有進過戰鬥，脫戰才開始倒數（之前一開 AoE 就可能倒數）
- [x] profile_ui／spec_ui 補完 → `combat_settings.rs`（邏輯）、`combat_settings_ui.rs`（介面，放在「進階安全與戰術參數」存檔按鈕上方）：
  - 開戰模式（自動開戰／手動第一下）、1~0 技能順序小格子與還原預設
  - 王戰順位、RGB、容差、測試按鈕、WeakAuras 設定教學視窗；驅散色塊 X／Y／RGB、測試按鈕、各職業驅散提示；施法條測試按鈕
  - 獵人：印記模式中文標籤、偵測方式、圖示區 ROI（可用 F8 框選）、圖示大小與門檻、測試圖示偵測；鋒銳射擊節奏 5 種預設與套用（雙優先會在插隊規則最前面加一條），條件式插隊狀態文字
  - 完整 AoE 設定：啟用、切換熱鍵、白名單（含 S1～S0）、提示音、自動換目標與換目標鍵／緩衝／重試／上限、脫戰回單體與延遲、大字提示開關與座標、自動判別群怪隻數與進出延遲、安全換目標巨集教學
  - 小隊：隊友 1~5 選取鍵、群補人數、套用專精建議策略、專精提示、F8 兩點框選血條 ROI（寫入並標記已校準）、掃描測試（有讀到血條即標記已校準）
  - 節點表編輯：Node_Target、1~0、S1～S0、Node_Combat、Node_Mark 的啟用／座標／門檻／延遲／模式，進階欄位 RGB／容差／取樣／比例，只顯示已啟用；閘門寫職業共用（專精有覆寫時一併更新），技能寫目前專精，沒用到的第二排不建立
  - 🪪 抓取遊戲人物：先讀即時身分色條，讀不到再讀 SavedVariables 的 lastPlayer／playerSnapshot；切到（或建立）同名 Profile、選好職業專精並同步角色等級
  - 職業循環卡片：等級 −1／+1／+5 按鈕；選經典服時提示該職業不在經典服
  - 存檔（`save_runtime_settings_safely`）補寫：王戰 RGB 與順位、驅散 X／Y／RGB、印記偵測欄位、隊友鍵與 ROI 校準旗標、群補人數、技能順序、完整 AoE 設定；存檔前先驗證，任何文字欄格式錯誤就不存
  - 對照答案 `tools/export_combat_settings_golden.py` → `data/combat_settings_golden.json`：技能順序與 AoE 白名單解析、換目標鍵、熱鍵標準寫法（Rust 熱鍵改成固定 Ctrl+Alt+Shift 順序與 Python 一致）、隊友鍵、AoE 範圍驗證、鋒銳射擊預設與插隊規則，全部一致
- [x] class_registry：職業／專精清單、經典服可用與否已在 `class_logic_data.json`；補上專精預設小隊策略、策略提示與預設群組
- 與 Python 的差異：
  - 測試按鈕：Python 隱藏視窗 250ms 後擷取；Rust 延遲 3 秒擷取，讓使用者自己切回遊戲
  - 小隊 ROI 與印記圖示區：Python 拖曳全螢幕框選；Rust 用 F8 在兩個對角各按一次
  - 存檔：Python 改欄位即自動存；Rust 按「💾 驗證並無損儲存」才存。鋒銳射擊節奏、節點表、抓取遊戲人物則按下即備份並寫入（會重新載入，未存的欄位會被還原）
  - AoE 畫面大字浮層：批次 11 已補（見下）；拖曳後的座標要按存檔才記住（Python 放開滑鼠即存）
- 驗證：111 個測試通過，編譯零警告；新介面尚未目視檢查排版，也尚未在遊戲中測試
- [x] 批次 11（收尾）：
  - AoE 狀態浮層（Python `AoeStatusOverlay`）→ `combat_settings_ui::render_aoe_overlay`：置頂無邊框，鎖定時滑鼠點擊穿透；戰鬥循環中且 AoE 開啟才顯示，文字與配色依狀態（換目標中 n/上限、達上限請手動選怪、一般／含換目標鍵）；「✥ 調整浮層位置」解鎖後可拖曳，座標以實體像素存回草稿；X 為 -1 時置中。戰鬥執行緒快照新增換目標狀態（等待中、次數、達上限）
  - 「進階戰術」區原本的印記模式下拉（英文代號）移除，改由獵人區塊的中文選單設定
  - 魔獸安裝目錄統一由 `wow_paths.rs` 提供：環境變數 `ESP32_WOW_ROOT`（可用 `;` 分隔）→ 登錄檔 Blizzard `InstallPath` → 常見路徑；`addon_sync`、`eab_sync`、`version_info`、`wow_combatlog`、`loot_tracker` 不再各自寫死。Python 沒有對應的設定欄位，所以不寫進 config.json
  - 戰術插隊順序抽成 `decision::pick_tactical`（小隊支援 > 緊急反射 > 優先驅散 > 獵人印記 > 補師協助 > AoE 換目標 > 一般循環），前面有結果就不再呼叫後面的判斷；戰鬥執行緒改用它，各分支內容不變；新增順序與短路測試
  - `main.rs` 拆檔：各分頁的 `render_*` 搬到 `src/ui/`（dashboard、versions、skills、fishing、profession、settings、reports、mini_hud、chrome），內容未改；`main.rs` 由約 4950 行降到約 1390 行
  - 驗證：114 個測試通過，編譯零警告
- [x] 批次 12（排版自檢）：
  - `ui_snapshot.rs` 截圖模式：環境變數 `ESP32_UI_SNAPSHOT=<資料夾>`，逐頁逐段截圖存 PNG 後自動關閉（不啟動熱鍵）
  - 修正主控台一鍵場景列被標題列右側按鈕擠成直排
  - 修正 16 個字型缺字符號，移除 U+FE0F
  - 驗證：114 個測試通過，編譯零警告，全部分頁截圖目視正常
- [x] 批次 13～18（實機測試回饋）：
  - 13：初始化 UDP 後補送 LCD 設定與中文身分；正式版不開命令視窗；Profile 下拉顯示職業・專精・等級；畫面英文代號中文化（`zh.rs`）
  - 14：主控台可直接切換「自動開戰／手動第一下」並存檔
  - 15：盜賊新手期鍵 2 依法術書改為「Lv.6 前偷襲、Lv.7 起伏擊」
  - 16：讀遊戲存檔已學技能（`knownSpells`），斷法／保命／驅散學會就放、自動開反射守護與插件色塊；盜賊新手期加腳踢（7）、赤紅藥瓶（9）
  - 17：UDP 連線中也能抓角色等級；技能頁新增「👤 抓遊戲等級」
  - 18：插件 BarApply 把 1~0 複製到潛行／變身快捷列（盜賊、德魯伊）
  - 驗證：119 個測試通過，編譯零警告；遊戲內行為待實測

---

## Python 模組對照（2026-12-12 檢查）

> Phase 17 原本標示「100% 移植」，實際對照 `python/*.py` 後仍有下列模組沒有 Rust 對應版本。

| 狀態 | Python 模組 |
|---|---|
| 已移植 | transport、firmware_replies、vision／detector、decision、heartbeat_guard、identity_guard、cast_guard、reflex_guard、dispel_guard、boss_priority、priority_boost、mark_opener、party_healer、scene_modes、profession_assist、aoe_mode（含自動判別）、combat_efficiency、combat_recorder、combat_report、wow_combatlog、eab_sync、audio_switcher、game_reload、mini_hud、lcd 同步、brightness_calibration、version_info |
| Phase 19 已補 | profile_store／settings_backup（Profile 管理與備份還原）、damage_strip、combat_optimizer、class_logic_presets／class_logic_ui（一鍵套用）、wow_spellbook.get_spells、game_bindings、hid_keys、eab_macros_parser 的巨集庫解析、skill_calc／skill_calc_ui、rogue_talent_guide、技能表編輯、6 色 WA、action_bar_designer_ui、macros-cache 讀取、wow_loot_tracker、movement_probe、target_diagnostics、dry_monitor（紀錄部分）、log_rotate、guided_tour、wa_simulator_ui、mark_icon、aoe_mode 自動換目標、profile_ui／spec_ui 欄位與按鈕、class_registry 小隊策略欄位；spec_data、focus_digits／focus_monitor、windows_automation_tutorial 不需移植 |
| 未移植：其他 | 無；Python 模組已全部對照完 |

## 後續建議
- 升級相依套件：`eframe 0.31 → 0.38`、`windows 0.58 → 0.101`，並評估改用 edition 2024（尚未開始：egui 介面 API 改動多，升級後整個介面都要重新目視檢查，建議等這輪遊戲實測結束再做）
- [x] 拆分 `main.rs` 為 `ui/` 一頁一檔（批次 11）
- [x] 魔獸安裝目錄統一提供（批次 11，`wow_paths.rs`）
- [x] 戰鬥決策優先順序測試（批次 11，`decision::pick_tactical`）

---

## Python `main` 差異待補清單（收尾階段再統一對齊）

> Phase 0～4 期間不中途追 `main` 新功能；若有重要變更可先記在此處，或收尾時用 `git log 58d4200..main` 一次檢視。

- （目前無待補項目，基準點為 `58d4200`）
