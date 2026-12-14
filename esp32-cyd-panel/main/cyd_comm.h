/**
 * @file cyd_comm.h
 * @brief CYD 雙模通訊路由器（方式一 Wi-Fi UDP :8889 ＋ 方式二 USB UART0 115200 JSON 行協定）
 *
 * 安全規範：零硬編碼 Wi-Fi 密碼；帳密僅存於板載 NVS（可由 PC 透過 USB 一鍵寫入或由配網熱點設定）。
 */

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "esp_err.h"

#define CYD_UDP_PORT    8889

typedef struct {
    bool wifi_connected;
    bool ap_mode;
    bool usb_active;     /* 最近 12 秒內曾由 USB Serial 收到 PC 封包 */
    bool udp_active;     /* 最近 12 秒內曾由 Wi-Fi UDP 收到 PC 封包 */
    int8_t rssi;
    char ssid[33];
    char ip[20];
    char ap_ssid[33];
} cyd_comm_status_t;

typedef void (*cyd_json_rx_cb_t)(const char *json_str, bool from_usb);

esp_err_t cyd_comm_init(cyd_json_rx_cb_t on_rx);
void cyd_comm_get_status(cyd_comm_status_t *out);

/* 儲存新 Wi-Fi 帳密至 NVS 並立即套用重連（嚴格檢查長度範圍） */
bool cyd_comm_set_wifi(const char *ssid, const char *pass, char *err_buf, size_t err_len);

/* 將觸控事件 JSON 沿目前活躍通道（USB 及／或 UDP）回傳給 PC Rust 主控台 */
void cyd_comm_send_event(const char *event_name, const char *val_opt);
