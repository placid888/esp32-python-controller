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
#define CYD_FW_VERSION  "1.1"

typedef struct {
    bool wifi_connected;
    bool ap_mode;
    bool usb_active;     /* 最近 12 秒內曾由 USB Serial 收到 PC 封包 */
    bool udp_active;     /* 最近 12 秒內曾由 Wi-Fi UDP 收到 PC 封包 */
    int8_t rssi;
    char ssid[33];
    char ip[20];
    char ap_ssid[33];
    char ap_pass[12];    /* 配網熱點 WPA2 密碼（每次開機隨機 8 位數） */
} cyd_comm_status_t;

typedef void (*cyd_json_rx_cb_t)(const char *json_str, bool from_usb);

esp_err_t cyd_comm_init(cyd_json_rx_cb_t on_rx);
void cyd_comm_get_status(cyd_comm_status_t *out);

typedef struct {
    char ssid[33];
    int8_t rssi;
    bool open;
} cyd_wifi_ap_t;

/* 儲存新 Wi-Fi 帳密至 NVS 並立即套用重連（嚴格檢查長度範圍） */
bool cyd_comm_set_wifi(const char *ssid, const char *pass, char *err_buf, size_t err_len);

/* 非阻塞掃描附近 2.4GHz Wi-Fi：先 start，之後輪詢 poll（掃描中回傳 -1，完成回傳筆數） */
bool cyd_comm_scan_start(void);
int cyd_comm_scan_poll(cyd_wifi_ap_t *out_aps, int max_aps);

/* 清除 NVS 內的 Wi-Fi 帳密並開啟配網熱點（僅限 USB 指令 wifi_clear） */
void cyd_comm_clear_wifi(void);

/* 讀取目前儲存於 NVS 的 Wi-Fi SSID（不回傳密碼） */
void cyd_comm_get_saved_ssid(char *out_ssid, size_t cap);

/* 將觸控事件 JSON 沿目前活躍通道（USB 及／或 UDP）回傳給 PC Rust 主控台 */
void cyd_comm_send_event(const char *event_name, const char *val_opt);

/* 同上，但附帶序號 seq（> 0）供 PC 回覆 {"cmd":"ack","seq":N} 確認送達；用於急停等關鍵指令 */
void cyd_comm_send_event_seq(const char *event_name, const char *val_opt, uint32_t seq);

typedef struct {
    uint32_t usb_rx;      /* USB 收到的指令行數 */
    uint32_t udp_rx;      /* 配對碼正確的 UDP 封包數 */
    uint32_t udp_reject;  /* 配對碼錯誤被丟棄的 UDP 封包數 */
} cyd_comm_diag_t;

/* UDP 配對碼（6 位數，存 NVS）：讀取／重新產生 */
void cyd_comm_get_pair(char *out, size_t cap);
void cyd_comm_reset_pair(void);
void cyd_comm_get_diag(cyd_comm_diag_t *out);
