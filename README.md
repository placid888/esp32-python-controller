# ESP32-S31 魔獸主控台（Rust）

用 Windows 主控台看遊戲畫面上的色塊，決定要按哪個技能，再請 ESP32-S31 當 USB 鍵盤滑鼠按下去。
設定、戰鬥資訊、任務攻略可以在 S31 的 7 吋觸控螢幕和手機上看與改，不用切出遊戲。

**主專案是 Rust 主控台（`rust-app/`）加 ESP32-S31（`esp32-s31-waker/`）。** 舊的 Python 主控台已放棄，封存在 [`python-legacy`](https://github.com/placid888/esp32-python-controller/tree/python-legacy) 分支；ESP32-S3 按鍵器放在 [`esp32-s3`](https://github.com/placid888/esp32-python-controller/tree/esp32-s3) 分支。

> **這份說明寫給兩種讀者**：專案主人，以及第一次看到這個專案的人或 AI。
> 最後更新：2026-12-29。開發在 **`s31-game-mode`** 分支，每一批完成後同步到 `main`。

## 30 秒看懂

| | |
| :--- | :--- |
| **主程式** | `rust-app/`（Windows 主控台，Rust）。所有判斷都在這裡 |
| **主硬體** | `esp32-s31-waker/`（ESP32-S31 7 吋觸控板）：模擬 USB 鍵盤滑鼠、觸控控制台、電腦副屏 |
| **搭配** | `wow-addon/`（遊戲插件，一定要裝）、`android-panel/`（手機 App，可以不裝） |
| **其他硬體** | S3 按鍵器（舊的，還能用）、CYD 2.8 吋小螢幕（可以不接） |
| **資料來源** | 遊戲畫面的像素、插件存檔、戰鬥紀錄檔。**不讀也不改遊戲記憶體** |
| **已放棄** | 舊的 Python 主控台，封存在 `python-legacy` 分支。**這裡的 `python/` 資料夾要留著**，原因見[下面](#python舊主控台已刪除資料夾要留著) |

## 各專案的關係

```mermaid
flowchart LR
  subgraph PC["Windows 電腦"]
    WOW["魔獸世界"]
    ADDON["wow-addon<br/>插件（Lua）"]
    APP["rust-app<br/>主控台（Rust）"]
    CFG[("python/config.json<br/>設定與資料")]
  end
  S31["esp32-s31-waker<br/>S31 7 吋觸控板（主硬體）"]
  S3["esp32-uac-fishing<br/>S3 按鍵器（舊）"]
  CYD["esp32-cyd-panel<br/>CYD 2.8 吋副螢幕"]
  PHONE["android-panel<br/>手機 App"]

  WOW --- ADDON
  ADDON -- "畫面上的色塊、存檔" --> APP
  CFG <--> APP
  APP -. "UDP 8888 按鍵指令" .-> S3
  APP -- "UDP 8888、HTTP、副屏畫面" --> S31
  APP <-- "USB 序列埠或 UDP 8889" --> CYD
  APP <-- "UDP 8889～8892" --> PHONE
  PHONE -- "HTTP 攻略與韌體、TCP 8895 手機畫面" --> S31
  S3 -. "USB 鍵盤滑鼠" .-> WOW
  S31 -- "USB 鍵盤滑鼠" --> WOW
```

一次按鍵的流程：

1. 插件把「哪一格技能現在可以按」畫成固定位置的小色塊。
2. 主控台截取遊戲畫面，讀那些色塊的顏色。
3. 主控台先過安全檢查（插件心跳、角色身分、魔獸是不是在最前面、有沒有在施法），再照優先順序選一個技能。
4. 主控台送 UDP JSON，例如 `{"action":"tap","key":"3"}`。
5. ESP32 用 USB 鍵盤按下 3，遊戲收到的是一般鍵盤輸入。
6. 插件回報技能有沒有真的放出來，主控台用來做戰報與教學。

### 誰依賴誰

| 專案 | 需要誰 | 沒有它會怎樣 |
| :--- | :--- | :--- |
| `rust-app/` | `python/` 裡的設定與天賦資料；編譯時會讀 `wow-addon/` 的一個 Lua 檔 | 整套不能用 |
| `wow-addon/` | 只需要遊戲 | 主控台沒有色塊可讀，不會按鍵 |
| `esp32-s31-waker/` | 主控台畫頁面、送指令 | 沒有觸控控制台、攻略頁與副屏；按鍵可以改用 S3 |
| `esp32-uac-fishing/`（舊） | 主控台送指令 | 不影響，按鍵用 S31 |
| `android-panel/` | 主控台要開著，並已配對；練專業連過一次後可離線看，任務攻略、升級路線、技能教學按過「存到手機」後可離線看 | 不影響其他部分 |
| `esp32-cyd-panel/` | 主控台送狀態 | 不影響其他部分 |
| `chrome-auto-next/` | 都不需要，獨立的瀏覽器擴充功能 | 不影響其他部分 |
| `tools/trade_routes.py` | 使用者自己下載的遊戲資料表 | 「練專業」頁沒有內容 |
| `tools/quest_routes.py` | 使用者自己收集的任務資料與指南 | 「升級路線」頁沒有內容 |

**重要設計**：控制台頁面只在主控台算一次（`rust-app/src/s31_panel*.rs`）。S31 收到的是畫好的圖，手機收到的是 JSON、自己畫。所以加新頁面通常只改 Rust，**韌體和手機 App 都不用更新**。

## 專案清單與目前進度

「實測」指真的在遊戲或硬體上用過；「模擬測過」指單元測試、模擬器或假裝置測過。

| 資料夾 | 是什麼 | 技術 | 版本 | 狀態 |
| :--- | :--- | :--- | :--- | :--- |
| [`rust-app/`](rust-app/) | Windows 主控台 | Rust 2021、eframe / egui 0.31、windows 0.58 | 0.1.0 | **主力開發中**。單元測試 442 項通過、50 項要手動執行 |
| [`esp32-s31-waker/`](esp32-s31-waker/) | S31 7 吋板：觸控控制台、電腦副屏、USB 鍵鼠、釣魚、網路喚醒 | C、ESP-IDF 6.1 | 5.6 | **開發中**。副屏、控制台、遊戲模式實測過；從關機喚醒電腦還沒測 |
| [`wow-addon/`](wow-addon/) | 遊戲插件 `ESP32AssistBlocks`（`/eab`） | Lua，介面版本 12.1 | 5.9 | **開發中**。5.8 實測過；5.9 的材料記錄還沒實測 |
| [`android-panel/`](android-panel/) | 手機「戰術副屏」：看狀態、改設定、遙控 | Kotlin、Jetpack Compose、Material 3，Android 8 以上 | 5.9 | **開發中**。詳見它的 [README](android-panel/README.md) |
| [`esp32-uac-fishing/`](esp32-uac-fishing/) | S3 按鍵器：USB 鍵鼠、聽水聲釣魚、小螢幕 | C、ESP-IDF 5.5.5 | 無版本號 | **穩定，只修問題**。以 [`esp32-s3`](https://github.com/placid888/esp32-python-controller/tree/esp32-s3) 分支為準 |
| [`esp32-cyd-panel/`](esp32-cyd-panel/) | CYD 2.8 吋觸控副螢幕 | C、ESP-IDF 5.5.5 | 1.1 | **暫不改動** |
| [`chrome-auto-next/`](chrome-auto-next/) | 短影片播完自動下一部，搭配 S31 當副屏看影片 | Chrome 擴充功能 | 見 manifest | 完成 |
| [`tools/`](tools/) | 把遊戲資料算成專業升級路線與解任務路線 | Python 3，只用標準函式庫 | － | 完成 |
| [`python/`](python/) | 設定、天賦資料與三個產生器 | Python 3 | － | 舊主控台已刪除，只留用得到的 |

### 現在做得到什麼

- **戰鬥**：13 個職業的技能循環（含未滿 10 級）、單體與群怪、低血保命、斷法、驅散、小隊補血、安全檢查不過就不按。
- **S31 與手機控制台**：技能、防護、群怪、釣魚等設定，可以自己排快捷頁；一鍵檢查、一鍵重新抓座標。
- **戰鬥資訊**：即時技能名稱、招式冷卻、戰後報告、倒下原因、戰鬥日記、木樁測試（比較幾種技能順序的傷害）。
- **新手幫助**：一次一課的教學、技能說明、專精與天賦指引、語音提醒。
- **任務與副本**：在遊戲點任務，S31 就顯示中文攻略；副本首領攻略；交完任務指路到下一個。
- **升級路線**：照種族、職業、陣營排好 1 到滿級去哪裡，每個任務寫「一定要接／順路就接／建議不接」和理由。
- **技能怎麼按**：40 個專精、每個等級先按哪一個、為什麼。
- **練等**：練等進度、今天的成果、今日目標、每週回顧。
- **生活技能**：自動釣魚、批量加工、所有角色的材料統計、練專業（幾級到幾級做什麼、要多少材料、還差多少）。
- **S31 當電腦副屏**：USB 或 Wi-Fi、可觸控、可播聲音、可轉直立；切進遊戲模式時，留在副屏的視窗會自動搬回主螢幕。

### 還沒在真機確認的

- [ ] 新手教學、每週回顧、今日目標、設定備份、畫面風格（`35169d8`）。
- [ ] 所有人物材料、練專業（`772efcd`）：銀行分頁有沒有讀到、專業等級對不對、有沒有推薦學不到的配方。
- [ ] 手機 5.8 離線看練專業（模擬器測過）、生活技能入門介紹。
- [ ] 升級路線、技能怎麼按、手機 5.9 離線看任務攻略（模擬器用真的資料測過）。
- [ ] 切進遊戲模式時，副屏上的視窗搬回主螢幕（用測試視窗在兩個螢幕之間搬過，還沒在遊戲裡試）。
- [ ] 升級學到新技能後，有沒有自動放進循環。
- [ ] 語音提醒在遊戲裡會不會太吵；招式冷卻倒數準不準。
- [ ] S31 用網路線接基座，從關機喚醒電腦。

### 已知限制

- 主控台要開著，S31 與手機的控制台才有內容；手機離線時能看練專業、所有人物材料、任務攻略、升級路線與技能教學；離線的攻略不會顯示做到哪裡。
- 「要不要接」是從任務的前後關係和指南推出來的，不是官方說法。
- 練專業的升級機率與訓練師教授等級是估計值；成本依物品稀有度估，不是拍賣場價格。
- 遊戲 12.x 有些數值在戰鬥中讀不到，插件會改成不亮燈或忽略。

## Python：舊主控台已刪除，資料夾要留著

`python/` 原本是最早的主控台，功能已全部移到 `rust-app/`，舊程式與測試在 2026-12-27 刪除。要查舊程式，看封存分支 [`python-legacy`](https://github.com/placid888/esp32-python-controller/tree/python-legacy/python)。

資料夾暫時要留著，因為 Rust 主控台還在用裡面的少數檔案：

| 路徑 | Rust 用來做什麼 | 在 GitHub 上嗎 |
| :--- | :--- | :--- |
| `python/config.json` | 主設定檔（角色、技能、座標、裝置位址） | 否，只有 `config.example.json` |
| `python/data/*_talents.json` | 13 個職業的天賦資料 | 是 |
| `python/combat_logs/` | 每場戰鬥紀錄 | 否 |
| `python/*.json`（偏好、材料、日記、釣魚設定） | 主控台自己存的資料 | 否 |
| `python/settings-backups/` | 設定備份 | 否 |

另外有幾支產生器做出來的檔案還在用，要重做時才需要：

| 產生器 | 做出什麼 |
| :--- | :--- |
| `python/tools/macro_data/` | 插件的巨集庫 `ESP32AssistBlocks_MacrosData.lua` |
| `python/tools/talent_data/` | `python/data/` 的天賦與技能資料 |
| `python/tools/gen_lcd_zh_phrases.py` | S3 韌體的中文字 `zh_phrases.h` |

`rust-app/data/` 的比對資料與職業資料，當初由舊 Python 程式匯出（`rust-app/tools/export_*.py`，已一起刪除）。之後直接改 JSON，或從上面的舊版本找回工具。

`python/tests/` 剩兩個檔，是用 LuaJIT 測遊戲插件的。

新的功能一律寫在 `rust-app/`。

## 主控台（rust-app）從哪裡看起

全部是一般執行緒與標準函式庫的 UDP／TCP，沒有用 tokio。介面結構是 `main.rs` 的 `ControllerApp`，各功能用 `impl ControllerApp` 分散在各檔案。

| 想了解 | 看這些檔案（`rust-app/src/`） |
| :--- | :--- |
| 截圖與讀色塊 | `vision.rs`、`wgc.rs`、`strip_finder.rs`、`locate.rs` |
| 決定按哪個技能 | `decision.rs`、`combat_tactics.rs`、`class_logic.rs`、`skill_calc.rs` |
| 安全檢查 | `safety_guards.rs` |
| 送指令給 ESP32 | `transport.rs`、`board.rs`（選 S3 或 S31） |
| S31 與手機控制台 | `s31_panel.rs`（頁面清單與動作）、`s31_panel_do.rs`（按了做什麼）、`s31_panel_draw.rs`（畫給 S31）、`s31_panel_phone.rs`（送給手機），其餘 `s31_panel_*.rs` 一檔一頁 |
| 手機連線 | `phone_panel.rs`、`phone_remote.rs`、`game_video.rs`、`game_audio.rs` |
| S31 副屏 | `side_screen.rs`、`side_usb.rs`、`side_turn.rs`、`window_home.rs`（視窗搬回主螢幕） |
| 任務與副本攻略 | `quest_guide.rs`、`quest_data.rs`、`boss_data.rs`；`quest_book.rs`（打包存到手機） |
| 升級路線、技能教學 | `quest_routes.rs`、`lessons.rs`、`s31_panel_way.rs`。手機的 `QuestRoute.kt` 會自己排路線，改算法兩邊都要改（樣本 `route_case.json`） |
| 材料與練專業 | `goods.rs`、`trades.rs`、`trade_intro.rs`（文字在 `shared/trade_intro.json`，手機共用）、`phone_book.rs`（存到手機）。手機的 `TradeBook.kt` 會自己算材料，改算法兩邊都要改 |
| 設定檔 | `config.rs`、`full_backup.rs` |
| 電腦介面 | `ui/` |

## 通訊一覽

| 埠 | 方向 | 內容 |
| :--- | :--- | :--- |
| UDP 8888 | 主控台、手機 → S3／S31 | JSON：`tap`、`press`、`release`、`release_all`、`click`、`move`、`scroll`、`ping`、`wake`、釣魚、螢幕；S31 另有 `mode`、`panel`、`guide`、`screen` |
| UDP 8889 | 主控台 ↔ 手機、CYD | JSON 狀態與觸控事件；手機的封包都要帶配對碼 |
| UDP 8890 | 主控台 → 手機 | 遊戲聲音（PCM） |
| UDP 8891 | 主控台 → 手機 | 遊戲畫面（H.264 或圖片） |
| UDP 8892 | 主控台 ↔ 手機 | 連線速度測試 |
| TCP 8893 | 主控台 → S31 | 副屏畫面（JPEG）；有 USB 時優先走 USB |
| TCP 8894 | 主控台 → S31 | 電腦聲音 |
| TCP 8895 | 手機 → S31 | 手機畫面，要配對碼 |
| HTTP 80 | 主控台、手機 → S31 | `/guide` 攻略與控制台頁面、`/update` 韌體更新、`/screen.bmp` 目前畫面，要配對碼 |
| USB 序列埠 115200 | 主控台 ↔ CYD | 和 UDP 8889 同一套 JSON |

插件送資料的方式有兩種：畫面上的**色塊**（即時，狀態燈、身分、警示、任務、技能回報、材料），以及 **SavedVariables 存檔**（登出或 `/reload` 後才更新）。

## 編譯與執行

都在 Windows 上做。

```powershell
# 主控台（需要 Rust 與 Visual Studio Build Tools）
Copy-Item python\config.example.json python\config.json   # 第一次才要
cd rust-app
cargo test
cargo run --release

# 手機 App（需要 JDK 17）
cd android-panel
.\gradlew.bat :app:assembleRelease

# S31 韌體（ESP-IDF 6.1，要加 --preview）
cd esp32-s31-waker
idf.py --preview build

# S3 韌體（舊的按鍵器，ESP-IDF 5.5.5）
cd esp32-uac-fishing
idf.py build
```

- 插件：執行 `wow-addon/INSTALL_WOW_ADDON.cmd`，或把 `wow-addon/ESP32AssistBlocks` 複製到 `World of Warcraft\_retail_\Interface\AddOns`。有新增檔案時要完全重開遊戲。
- S31 第一次燒錄、Wi-Fi 更新與接線，見 [`esp32-s31-waker/README.md`](esp32-s31-waker/README.md)。
- CYD 燒錄，見 [`esp32-cyd-panel/README.md`](esp32-cyd-panel/README.md)。
- 任務攻略、副本攻略、練專業的資料**不在這個專案裡**。預設放在 `D:\WoW-Quest-Guides`，可用環境變數 `WOW_QUEST_GUIDES` 改。沒有資料時，其他功能照常。

## 給協助討論的 AI

請先讀這一頁，再依問題看上面表格指到的檔案。

**請遵守**

1. 用繁體中文回答，使用者對魔獸和程式都不熟，請用白話、一步一步寫。
2. 主專案是 Rust 主控台加 S31：看 `main` 或 `s31-game-mode` 都可以，`s31-game-mode` 最新。不要拿 `python-legacy`、`rust` 分支的內容當現況。
3. 不要在 `python/` 加主控台功能，那裡只放設定、資料與產生器。
4. 新的設定頁做在 `s31_panel*.rs`，讓 S31 和手機一起有；不要在韌體或 App 各寫一份。
5. 不做規避偵測的功能（例如模仿真人的隨機時間），也不讀寫遊戲記憶體。
6. 這個專案是公開的。不要把 Wi-Fi 密碼、配對碼、區網位址、角色名稱、攻略內容或遊戲資料表放進來；平常編譯的 S31 韌體檔含 Wi-Fi 密碼，也不能公開。
7. 沒有實測的事，請寫「沒測過」，不要寫成已完成。
8. S3 與 CYD 的韌體目前不動，除非使用者要求。

**可以討論的方向**（都還沒決定要做）

- 把 `python/` 的設定與資料搬到新位置（現在的資料夾名稱容易誤會）。
- `main.rs`（3600 多行）與 `quest_guide.rs`、`vision.rs`、`ui/settings.rs`（各 2000 多行）要不要再拆。

## 分支

| 分支 | 說明 |
| :--- | :--- |
| **`main`** | **主專案**：Rust 主控台加 ESP32-S31 |
| **`s31-game-mode`** | 主專案的開發分支，每一批完成後同步到 `main` |
| `esp32-s3` | ESP32-S3 按鍵器韌體。穩定，只修問題 |
| `python-legacy` | 舊的 Python 主控台。**已放棄維護**，只留著查資料 |
| `rust` | 早期的 Rust 版本，到 2026-12-18。名稱容易誤會，**現在的 Rust 在 `main`** |
| `zone-layout-aoe`、`perf-bindings-rotation-ext` | 舊的功能分支，已包含在 `main` |

較早的驗證紀錄在 [`VALIDATION.md`](VALIDATION.md)，Rust 移植過程在 [`rust-app/MIGRATION_PLAN.md`](rust-app/MIGRATION_PLAN.md)。

## 安全與使用提醒

- 區網通訊沒有加密，UDP 8888 的按鍵指令也沒有身分驗證。**只在自己家裡的網路使用，不要開放到網際網路。**
- 自動送按鍵可能違反遊戲的使用規範，帳號有被處分的風險，請自行評估。
- `python/config.json` 與各韌體的 `wifi_secrets.h` 含個人設定，已列入 `.gitignore`。
