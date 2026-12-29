# python：設定、天賦資料與產生器

舊的 Python 主控台已在 2026-12-27 刪除，功能都在 [`rust-app/`](../rust-app/)。**這個資料夾不能刪**，Rust 主控台還在用。要查舊程式，看封存分支 [`python-legacy`](https://github.com/placid888/esp32-python-controller/tree/python-legacy/python)（已放棄維護）。

| 檔案 | 用途 |
| :--- | :--- |
| `config.example.json` | 設定範本；第一次用時複製成 `config.json` |
| `data/*_talents.json` | 13 個職業的天賦資料，主控台會讀 |
| `tools/macro_data/` | 產生插件的巨集庫 `ESP32AssistBlocks_MacrosData.lua` |
| `tools/talent_data/` | 產生 `data/` 的天賦資料；用到 `wow_spellbook.py`、`skill_model.py`、`class_registry.py` |
| `tools/gen_lcd_zh_phrases.py` | 產生 S3 韌體的中文字 `zh_phrases.h`（S3 韌體在 `esp32-s3` 分支，要在那邊執行）；用到 `lcd_identity.py` |
| `tests/` | 用 LuaJIT 測遊戲插件，不是測 Python |

主控台自己存的設定、偏好、戰鬥紀錄與備份也放在這裡，都不會上傳。

## 測試

```powershell
cd python
pip install lupa
$env:PYTHONPATH="$PWD;$PWD\tests"
python -B -m unittest test_addon_slot_rules test_macro_library
```
