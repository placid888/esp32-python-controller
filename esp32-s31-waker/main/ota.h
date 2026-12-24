#pragma once
// Wi-Fi 更新韌體。都要帶標頭 X-Code: 螢幕上顯示的 6 位數配對碼；不對回 403：
//   GET  /update → {"status":"ok","version":"5.0","built":"..","slot":"ota_0","pending":false,"max_bytes":4194304}
//   POST /update → 內容是 esp32_s31_waker.bin。整份收完、確認是這塊板子的程式才開始寫；
//                  寫到沒在用的那一格，驗證過才切換，回 {"status":"ok"} 後重開。失敗時原本的程式不受影響
// 新程式第一次開機要連上 Wi-Fi 並正常跑 20 秒才算數；3 分鐘內做不到或中途當機，會自動退回上一版。

#include <stdbool.h>
#include "esp_err.h"
#include "esp_http_server.h"

typedef enum { OTA_IDLE, OTA_RECEIVING, OTA_WRITING, OTA_DONE } ota_state_t;

void ota_register(httpd_handle_t srv);
ota_state_t ota_view(int *percent);
// 開機後每秒呼叫一次，直到回傳 false：新程式夠穩定就確認，太久連不上就退回
bool ota_check_boot(bool online);
const char *ota_version(void);
