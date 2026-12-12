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

### Phase 17：最終收官大滿貫（100% 移植達標）
- [x] 實作 `addon_sync.rs`（魔獸插件一鍵比對、強制備份與安全同步至 `_retail_\Interface\AddOns\ESP32AssistBlocks`）
- [x] 實作 `brightness_cal.rs`（暗態／亮態亮度門檻自動校正助手＋低對比度警告）
- [x] 擴充 `vision.rs` 完整支援 `wow_client` 相對視窗座標換算（移除最後一處佔位註解）
- [x] 整合互動式「❓ 快速導覽與快捷鍵一覽」彈窗至頂部標題列

---

## Python `main` 差異待補清單（收尾階段再統一對齊）

> Phase 0～4 期間不中途追 `main` 新功能；若有重要變更可先記在此處，或收尾時用 `git log 58d4200..main` 一次檢視。

- （目前無待補項目，基準點為 `58d4200`）
