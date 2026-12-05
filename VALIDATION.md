# 驗證紀錄

## 目前狀態（2026-12-05）

- `python/` 共 66 支 `.py`（README 列出的 51 支主程式全數存在，另有 v3 新模組、`tests/` 7 支、`tools/` 1 支）。全部 AST 解析通過；58 支頂層模組可正常 import。
- 測試指令（在 `python/` 下，先 `Copy-Item config.example.json config.json`）：
  `$env:PYTHONPATH="$PWD;$PWD\tests"; Get-ChildItem tests\test_*.py | % { python -B -m unittest $_.BaseName }`
  結果：7 個測試檔共 39 項全部通過（decision_lockout 3、fast_reaction 2、firmware_replies 7、heartbeat 6、hid_keys 5、priority_boost 12、safety_settings 4）。
- **已移除的舊檔**：`TEST_HUNTER_123.cmd`、`hunter_123_icons.py`、`skill_cooldown_adapter` 與 phase3／4／5、`test_wow_diagnostic`、`test_coordinate_mode`、`tests_udp`（175 項）。下方 2026-11-15 紀錄中的指令與入口已不能直接執行，只保留作歷史參考。
- 原始碼中寫死的設備 IP 已移除：`START_FISHING.cmd` 與 `mcp_desktop_server.py` 改為未指定時由 `auto_fishing.py` 讀取 `config.json`；介面提示改用範例 IP。
- 本次未開 GUI、未對 ESP32 送 UDP／HID 命令，也不是遊戲內驗證。

## 歷史：2026-11-15 快照驗證

- 139個來源檔同步；只有整理副本做秘密移除、路徑／端點去識別化、便攜式入口及schema4範例遷移。原專案未改。
- Python／PYw AST解析通過；Wi-Fi精確值與常見token格式掃描通過。config.json忽略且不提交。
- 選定測試指令：`cd python; Copy-Item config.example.json config.json; python -B -m unittest test_wow_diagnostic test_coordinate_mode test_skill_cooldown_phase3 test_skill_cooldown_phase4 test_skill_cooldown_phase5 -v`。
- 最終98項通過，6.303秒，exit 0。首次缺config出現49 errors；使用舊schema3範例剩1 failure；本次升schema4後重跑通過。不隱藏這兩次失敗。
- 本次沒有重跑全部tests_udp。2026-11-14該套175項曾5 failures／9 errors；不能由本次98項推論全部修好。
- 沒有重新編譯／燒錄ESP32，也沒有在本次上傳過程送任何HID或UDP命令。
- 最新123試驗在啟動即退出後做了前景等待與錯誤記錄修正；修正後live驗證仍待完成。
- 原始本機測試記錄保留於工作區progress-publish-20261115；不把個人路徑及原圖一起上傳。
