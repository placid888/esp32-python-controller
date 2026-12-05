#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Wi-Fi 帳密管理：帳密存 NVS（沒存過才用 wifi_secrets.h 的預設值），
// 連不上 30 秒自動開設定熱點 + 手機設定頁（192.168.4.1）。
typedef enum {
    WIFI_PROV_NO_CONFIG = 0,
    WIFI_PROV_CONNECTING,
    WIFI_PROV_CONNECTED,
    WIFI_PROV_FAIL_NO_AP,
    WIFI_PROV_FAIL_AUTH,
    WIFI_PROV_FAIL_OTHER,
} wifi_prov_state_t;

typedef struct {
    wifi_prov_state_t state;
    bool ap_active;
    uint8_t ap_clients;
    uint8_t last_reason;
    uint32_t retries;
    int8_t rssi;              // 0 = 未連線
    char ssid[33];            // 目前設定要連的 Wi-Fi
    char ap_ssid[33];         // 設定熱點名稱
    char ap_pass[16];         // 設定熱點密碼（純數字，LCD 可正確顯示）
    char mac[18];
} wifi_prov_status_t;

// 需在 esp_wifi_init() 與 STA netif 建立之後呼叫；會設定並啟動 Wi-Fi。
void wifi_prov_start(void);
void wifi_prov_get_status(wifi_prov_status_t *out);
const char *wifi_prov_state_name(wifi_prov_state_t s);
bool wifi_prov_ap_active(void);
// 驗證並寫入 NVS，成功後約 1.5 秒自動重開機套用。err 可為 NULL。
bool wifi_prov_set_credentials(const char *ssid, const char *pass, const char **err);
