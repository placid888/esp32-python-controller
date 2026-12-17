# S31 開機板（網路喚醒＋電腦副屏）

用 Guition JC1060F570C_I_W_Y（ESP32-S31，7 吋）當「開機板」：插著電、連著家裡 Wi-Fi，網孔用網路線直接接 Dell WD19TB 基座。手機按「喚醒電腦」時，它從網孔送網路喚醒封包，讓**關機中**的筆電開機。

> 主按鍵器（ESP32-S3）的 USB 喚醒只能叫醒「睡眠」；關機要靠這塊板子。App 1.8 起，兩塊會同時送。

## 接線

```
手機 ──Wi-Fi──> 開機板(S31) ──網路線──> WD19TB 基座 ──Thunderbolt──> 筆電
```

開機板只用網孔送封包，不在網孔上跑 IP；手機指令走 Wi-Fi 的 UDP 8888。

## 編譯與燒錄（ESP-IDF 6.1，esp32s31 是預覽目標）

```powershell
& C:\Espressif\tools\Microsoft.v6.1.PowerShell_profile.ps1
idf.py --preview set-target esp32s31
idf.py --preview build
idf.py --preview -p COMx flash monitor
```

網路晶片設定（IP101、RMII、MDC 53 / MDIO 10 / RST 17 / 時脈輸入 GPIO13）取自廠商出廠程式，寫在 `sdkconfig.defaults`。

## 第一次設定 Wi-Fi

- 方法一：複製 `main/wifi_secrets.example.h` 成 `wifi_secrets.h` 填好再編譯（此檔不會上傳）。
- 方法二：直接燒，開機後手機連熱點 **S31-Waker**（密碼 `wake1234`），開 `http://192.168.4.1` 填 Wi-Fi，板子會重開並連上。

開機訊息（`monitor`）每 30 秒印一次 Wi-Fi IP、網孔連線、目標 MAC。把 IP 填到 App「工具 → 遠端 → 板子位址 → 開機板 IP」。

## 目標 MAC

- **自動**：筆電開著、接在基座上時，基座網卡會送出封包，開機板看到來源位址就自動記住（存在 NVS）。
- **手動**：`{"action":"wol_set","mac":"AA:BB:CC:DD:EE:FF"}`；送 `"mac":""` 恢復自動。

## UDP 指令（8888）

| 指令 | 回覆 |
|---|---|
| `{"action":"ping"}` | `{"status":"ok","action":"pong","dev":"s31-waker","link":true,"mac":"…","seen_s":12,"sent":0}` |
| `{"action":"wake"}`（可帶 `"mac"`） | `{"status":"ok","action":"wake","via":"wol",…}` 或錯誤 `no_target_mac` / `eth_no_link` / `eth_send_failed` |
| `{"action":"wol_set","mac":"…"}` | `{"status":"ok","action":"wol_set",…}` |

| `{"action":"screen"}`（可帶下表欄位與 `"show":"status"`／`"saver"`／`"off"`） | 目前模式與生效的設定 |

每次喚醒送 3 輪：EtherType 0x0842（廣播＋直送）與 UDP 埠 9 廣播。

## 螢幕與螢幕保護

面板是 IPS，不會像 OLED 永久燒屏，但固定畫面久了會殘影、背光會老化，所以沒有操作時分三段：

| 模式 | 內容 | 設定（存在 NVS） |
|---|---|---|
| 狀態頁 | 時鐘、Wi-Fi、網孔、喚醒目標 | `bright` 亮度 5~100，預設 70 |
| 螢幕保護 | 全黑底、只有暗色時鐘，每 20 秒淡出後換位置 | `saver_s` 10~3600 秒，預設 60（不能停用）；`dim` 亮度 1~40，預設 12 |
| 關背光 | 全黑、背光關閉 | `off_s` 預設 600 秒，0＝不關 |

碰一下螢幕、收到有效的 `wake`，或送 `"show":"status"` 就會亮。`http://板子IP/screen.bmp` 可以看目前畫面。
時間由網路對時（台灣時間）。改了畫面文字要重跑 `python tools/gen_font.py`（需要 Pillow 與 Windows 內建字型），否則新字不會顯示。

## 電腦副屏

主控台「硬體與進階」頁最上面勾「把電腦畫面送到 S31」就會自動找到板子並開始送，不用填 IP。

- Windows 有 1024×600 的延伸螢幕（例如虛擬螢幕驅動）時送那一個，1:1 顯示；沒有就把主螢幕等比例縮小鏡像。
- 虛擬螢幕用 [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver)（實測 26.12.3）：`C:\VirtualDisplayDriver\vdd_settings.xml` 只留 1024×600 60 Hz，再按 Win+P 選「延伸」。
- 走 Wi-Fi TCP 8893，每格一張 JPEG（4:2:2），板子用硬體解碼；畫面沒變就不送。格式寫在 `main/pc_screen.h`。
- 面板只有 RGB565（65,536 色），「畫質優先」先解成 24 位元再做 4×4 抖色，減少漸層的色帶；「速度優先」直接解到畫面緩衝，不抖色。主控台「硬體與進階」頁可隨時切換。
- 硬體解碼器固定用 BT.601 縮限範圍（Y 16~235）還原，送的一方要照這個範圍壓縮；照一般 JPEG 送會暗部全黑、亮部全白。
- 「畫質優先」每格切成 25 張 24 行的小 JPEG，一條一條解進內部記憶體，另一顆核心同時抖色（`dither_pie.S`，向量指令，開機時與一般版比對，不符就停用）再寫上畫面。整張先解到外接記憶體再讀回來抖色，每格要多花約 18 ms。
- 觸控（單指）：副屏顯示中點螢幕，等於在電腦的那個位置觸控；點一下＝左鍵、長按＝右鍵、可拖曳。其他頁面與螢幕保護中第一下只喚醒。可在主控台關閉。從螢幕邊緣往內滑會叫出 Windows 自己的小工具。
- 最前面是系統管理員程式（例如工作管理員）時，Windows 可能擋下觸控，主控台會顯示提示。
- `components/esp_driver_jpeg` 是 ESP-IDF v6.1 同名元件的修改版：小 JPEG 的檔頭和上一張完全相同時，沿用已寫進硬體的霍夫曼表與量化表，每格省約 5 ms 以上。升級 IDF 時要重新比對。
- 解碼與寫畫面的工作優先權是 19（高於 lwIP 的 18）：每小條解完要馬上啟動下一條，被網路打斷就會空轉。把網路或抖色搬到另一顆核心都比較慢（實測）。
- 寫畫面的 DMA 突發長度用 16：用 64 速度一樣，但複雜畫面時會擠到面板，造成 `LCD underrun`（畫面閃動）。
- 換頁用驅動的 `on_frame_buf_complete`（面板真的換到新畫面才觸發），不要數垂直同步，會多等半個週期。
- 電腦 5 分鐘沒人操作時，板子照常進螢幕保護；一動滑鼠鍵盤就回到畫面。
- 沒有加密與認證：同一個區域網路的裝置都能送畫面到板子，也能用 `screen.bmp` 看到目前畫面，只適合在自己家裡用。

## 要在 BIOS／Windows 確認的事

- 筆電要**插電**（基座供電即可）。
- Dell BIOS：Wake on Dell USB-C Dock / Wake on LAN 打開；Deep Sleep Control 關閉；Block Sleep 等選項依機型。
- 7330 是否支援從關機（S5）經基座喚醒，要實測；若不行，至少睡眠／休眠應可。

## 狀態

2026-12-17 已燒錄到實機：螢幕、Wi-Fi、對時、UDP 指令、三段螢幕保護正常；網路晶片有啟動。電腦副屏畫面持續變動時實測：畫質優先每秒約 37 格、漸層平均誤差約 0.8 階；速度優先約 40 格（面板上限）、約 2 階。整個畫面都很複雜（每格約 118 KB）時，畫質優先約 25 格，這時板子每格只要約 23 ms，卡在 Wi-Fi 接收。兩種測試都沒有 underrun（2026-12-18）。
**還沒測**：接網路線到基座、從關機喚醒電腦、實際觸碰螢幕喚醒。
