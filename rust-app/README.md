# ESP32 Controller — Rust 原生重構版 (`rust-app`)

本目錄為 `esp32-python-controller` 的 **純 Rust 原生桌面重構版**（位於 `rust` 分支），採用 `eframe / egui` GPU 硬體加速渲染，目標是徹底解決 Tkinter 在元件數量成長後的拖拉、縮放與捲動卡頓問題，並逐步導入 Windows DXGI 高速截圖與零 GIL 偵測迴圈。

## 並行開發原則（避免重複工作）

1. **實體隔離**：
   - `main` 分支維持現有 Python 主控台正常運作與日常功能開發。
   - `rust` 分支透過 `git worktree` 獨立掛載（例如 `c:\esp\projects\esp32-rust-worktree`），互不干擾。
2. **鎖定基準點（Baseline）**：
   - 本重構以 `main` 的 **`v4.4.0`（commit `58d4200`）** 為第一階段基準點。
   - 依序完成 Phase 0 → Phase 4 核心能力前，**不中途回頭追 Python 新功能**；待 Rust 版可獨立取代日常使用後，再以 `git log 58d4200..main` 一次性對齊差異。
3. **共用設定與硬體協議**：
   - 直接相容既有 `python/config.json`、`wow-addon/ESP32AssistBlocks` 與 ESP32 UDP 封包格式，方便隨時切換驗證。

## 環境需求（Windows）

- Visual Studio Build Tools（MSVC C++ 工具鏈）
- Rust 工具鏈（`rustup` / `cargo`，`stable-x86_64-pc-windows-msvc`）

## 建置與執行

```powershell
cd rust-app
cargo run --release
```

若只要快速檢查編譯與測試：

```powershell
cd rust-app
cargo test
```

## 遷移進度追蹤

每次新對話接續開發時，請直接參閱 [MIGRATION_PLAN.md](MIGRATION_PLAN.md) 查看目前完成的 Phase 與下一步待辦。
