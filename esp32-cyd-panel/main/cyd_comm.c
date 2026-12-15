/**
 * @file cyd_comm.c
 * @brief USB UART0 + Wi-Fi UDP :8889 雙模非阻塞收發與 NVS 安全配網實作
 */

#include "cyd_comm.h"
#include "cyd_display.h"
#include <stdio.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/semphr.h"
#include "driver/uart.h"
#include "esp_event.h"
#include "esp_http_server.h"
#include "esp_log.h"
#include "esp_mac.h"
#include "esp_random.h"
#include "esp_netif.h"
#include "esp_timer.h"
#include "esp_wifi.h"
#include "lwip/sockets.h"
#include "nvs_flash.h"
#include "nvs.h"

static const char *TAG = "CYD_COMM";
#define WIFI_NVS_NS     "cyd_wifi"
#define LINK_ALIVE_US   (12LL * 1000000LL)

static cyd_json_rx_cb_t s_rx_cb = NULL;
static SemaphoreHandle_t s_lock = NULL;

static bool s_wifi_ok = false;
static bool s_ap_mode = false;
static char s_ssid[33] = {0};
static char s_pass[65] = {0};
static char s_ip[20] = "0.0.0.0";
static char s_ap_ssid[33] = {0};
static char s_ap_pass[12] = {0};      /* 每次開機隨機 8 位數，只顯示在 CYD 系統頁（需實體在場才看得到） */
static esp_timer_handle_t s_reconnect_timer = NULL;
static volatile bool s_scan_busy = false;
static volatile bool s_scan_done = false;

static int s_udp_sock = -1;
static struct sockaddr_in s_last_udp_peer = {0};
static bool s_has_udp_peer = false;
static int64_t s_last_usb_rx_us = 0;
static int64_t s_last_udp_rx_us = 0;
static uint32_t s_sta_fail_cnt = 0;
static httpd_handle_t s_httpd = NULL;

/* UDP 配對碼：6 位數存於 NVS，區網封包需帶 "k":"配對碼" 才會被處理（探索 ping 除外） */
static char s_pair[8] = {0};
static char s_pair_needle[20] = {0};

/* 診斷計數 */
static volatile uint32_t s_cnt_usb_rx = 0;
static volatile uint32_t s_cnt_udp_rx = 0;
static volatile uint32_t s_cnt_udp_reject = 0;

static void send_pong_reply(bool to_usb, const struct sockaddr_in *peer);

static void pair_set_locked(const char *code)
{
    strncpy(s_pair, code, sizeof(s_pair) - 1);
    s_pair[sizeof(s_pair) - 1] = '\0';
    snprintf(s_pair_needle, sizeof(s_pair_needle), "\"k\":\"%s\"", s_pair);
}

static void pair_generate_and_save(void)
{
    char code[8];
    snprintf(code, sizeof(code), "%06lu", (unsigned long)(esp_random() % 1000000UL));
    pair_set_locked(code);
    nvs_handle_t h;
    if (nvs_open(WIFI_NVS_NS, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_str(h, "pair", s_pair);
        nvs_commit(h);
        nvs_close(h);
    }
}

static void pair_load(void)
{
    nvs_handle_t h;
    char code[8] = {0};
    size_t len = sizeof(code);
    if (nvs_open(WIFI_NVS_NS, NVS_READONLY, &h) == ESP_OK) {
        if (nvs_get_str(h, "pair", code, &len) != ESP_OK) code[0] = '\0';
        nvs_close(h);
    }
    if (strlen(code) == 6) {
        pair_set_locked(code);
    } else {
        pair_generate_and_save();
    }
}

void cyd_comm_get_pair(char *out, size_t cap)
{
    if (!out || cap == 0) return;
    strncpy(out, s_pair, cap - 1);
    out[cap - 1] = '\0';
}

void cyd_comm_reset_pair(void)
{
    xSemaphoreTake(s_lock, portMAX_DELAY);
    pair_generate_and_save();
    s_has_udp_peer = false; /* 舊配對的主控台失去事件回傳資格 */
    bool usb_live = s_last_usb_rx_us > 0 && (esp_timer_get_time() - s_last_usb_rx_us) < LINK_ALIVE_US;
    xSemaphoreGive(s_lock);
    if (usb_live) {
        send_pong_reply(true, NULL); /* USB 連著時立即把新配對碼回報給主控台 */
    }
}

void cyd_comm_get_diag(cyd_comm_diag_t *out)
{
    if (!out) return;
    out->usb_rx = s_cnt_usb_rx;
    out->udp_rx = s_cnt_udp_rx;
    out->udp_reject = s_cnt_udp_reject;
}

static bool load_wifi_nvs(void)
{
    nvs_handle_t h;
    if (nvs_open(WIFI_NVS_NS, NVS_READONLY, &h) != ESP_OK) return false;
    size_t sl = sizeof(s_ssid), pl = sizeof(s_pass);
    esp_err_t e1 = nvs_get_str(h, "ssid", s_ssid, &sl);
    if (nvs_get_str(h, "pass", s_pass, &pl) != ESP_OK) s_pass[0] = '\0';
    nvs_close(h);
    return (e1 == ESP_OK && s_ssid[0] != '\0');
}

/* 極簡配網網頁（當沒有 USB 線也尚未設定 Wi-Fi 時，連 CYD 熱點開 192.168.4.1 即可設定） */
static esp_err_t http_root_get(httpd_req_t *req)
{
    const char *html =
        "<!doctype html><html><head><meta charset='utf-8'>"
        "<meta name='viewport' content='width=device-width,initial-scale=1'>"
        "<title>CYD 副螢幕 Wi-Fi 設定</title>"
        "<style>body{background:#0f172a;color:#f8fafc;font-family:sans-serif;padding:20px}"
        "input,button{width:100%;padding:10px;margin:8px 0;border-radius:6px;border:1px solid #334155}"
        "button{background:#3b82f6;color:#fff;font-weight:bold;border:none}</style></head>"
        "<body><h3>ESP32 CYD 戰術副螢幕 Wi-Fi 設定</h3>"
        "<form method='POST' action='/save'>"
        "<label>Wi-Fi 名稱 (2.4GHz SSID)</label><input name='s' maxlength='32' required>"
        "<label>Wi-Fi 密碼（無密碼可留空）</label><input name='p' type='password' maxlength='63'>"
        "<button type='submit'>儲存並連線</button></form></body></html>";
    httpd_resp_set_type(req, "text/html; charset=utf-8");
    return httpd_resp_send(req, html, HTTPD_RESP_USE_STRLEN);
}

static void url_decode(char *dst, size_t dst_len, const char *src)
{
    size_t di = 0;
    while (*src && di + 1 < dst_len) {
        if (*src == '+') {
            dst[di++] = ' ';
            src++;
        } else if (*src == '%' && src[1] && src[2]) {
            char hex[3] = { src[1], src[2], 0 };
            dst[di++] = (char)strtol(hex, NULL, 16);
            src += 3;
        } else {
            dst[di++] = *src++;
        }
    }
    dst[di] = '\0';
}

static esp_err_t http_save_post(httpd_req_t *req)
{
    char buf[256] = {0};
    int r = httpd_req_recv(req, buf, sizeof(buf) - 1);
    if (r <= 0) return ESP_FAIL;
    buf[r] = '\0';

    char raw_s[96] = {0}, raw_p[128] = {0};
    httpd_query_key_value(buf, "s", raw_s, sizeof(raw_s));
    httpd_query_key_value(buf, "p", raw_p, sizeof(raw_p));
    char ssid[33] = {0}, pass[65] = {0}, err[64] = {0};
    url_decode(ssid, sizeof(ssid), raw_s);
    url_decode(pass, sizeof(pass), raw_p);

    httpd_resp_set_type(req, "text/plain; charset=utf-8");
    if (!cyd_comm_set_wifi(ssid, pass, err, sizeof(err))) {
        return httpd_resp_send(req, err, HTTPD_RESP_USE_STRLEN);
    }
    return httpd_resp_send(req, "已儲存 Wi-Fi 設定，正在連線中！", HTTPD_RESP_USE_STRLEN);
}

static void start_ap_portal_if_needed(void)
{
    if (s_ap_mode) return;
    uint8_t mac[6] = {0};
    esp_read_mac(mac, ESP_MAC_WIFI_SOFTAP);
    snprintf(s_ap_ssid, sizeof(s_ap_ssid), "CYD-HUD-%02X%02X", mac[4], mac[5]);
    if (s_ap_pass[0] == '\0') {
        snprintf(s_ap_pass, sizeof(s_ap_pass), "%08lu", (unsigned long)(esp_random() % 100000000UL));
    }

    wifi_config_t ap_cfg = {0};
    strncpy((char *)ap_cfg.ap.ssid, s_ap_ssid, sizeof(ap_cfg.ap.ssid) - 1);
    ap_cfg.ap.ssid_len = (uint8_t)strlen(s_ap_ssid);
    strncpy((char *)ap_cfg.ap.password, s_ap_pass, sizeof(ap_cfg.ap.password) - 1);
    ap_cfg.ap.max_connection = 2;
    ap_cfg.ap.authmode = WIFI_AUTH_WPA2_PSK; /* 不再開放熱點：密碼顯示於 CYD 系統頁 */

    esp_wifi_set_mode(WIFI_MODE_APSTA);
    esp_wifi_set_config(WIFI_IF_AP, &ap_cfg);
    s_ap_mode = true;

    if (!s_httpd) {
        httpd_config_t hcfg = HTTPD_DEFAULT_CONFIG();
        if (httpd_start(&s_httpd, &hcfg) == ESP_OK) {
            static const httpd_uri_t u_root = { .uri = "/", .method = HTTP_GET, .handler = http_root_get };
            static const httpd_uri_t u_save = { .uri = "/save", .method = HTTP_POST, .handler = http_save_post };
            httpd_register_uri_handler(s_httpd, &u_root);
            httpd_register_uri_handler(s_httpd, &u_save);
        }
    }
    ESP_LOGW(TAG, "已開啟配網熱點：%s (http://192.168.4.1)，密碼見 CYD 系統頁", s_ap_ssid);
}

/* 連上家用 Wi-Fi 後立即關閉配網熱點與網頁，避免旁人經由熱點或區網改寫 Wi-Fi 設定 */
static void stop_ap_portal(void)
{
    if (!s_ap_mode) return;
    if (s_httpd) {
        httpd_stop(s_httpd);
        s_httpd = NULL;
    }
    esp_wifi_set_mode(WIFI_MODE_STA);
    s_ap_mode = false;
    ESP_LOGW(TAG, "已連上 Wi-Fi，關閉配網熱點");
}

static void reconnect_timer_cb(void *arg)
{
    (void)arg;
    if (!s_scan_busy) {
        esp_wifi_connect();
    }
}

/* 斷線重連採指數退避：1s → 2s → 4s … 上限 30 秒，避免連續重試干擾熱點與掃描 */
static void schedule_reconnect(void)
{
    if (!s_reconnect_timer) return;
    uint32_t n = s_sta_fail_cnt;
    uint64_t delay_ms = (n >= 6) ? 30000ULL : (1000ULL << (n > 0 ? n - 1 : 0));
    if (delay_ms > 30000ULL) delay_ms = 30000ULL;
    esp_timer_stop(s_reconnect_timer);
    esp_timer_start_once(s_reconnect_timer, delay_ms * 1000ULL);
}

static void apply_sta_connect(void)
{
    if (s_ssid[0] == '\0') {
        start_ap_portal_if_needed();
        return;
    }
    wifi_config_t sta_cfg = {0};
    strncpy((char *)sta_cfg.sta.ssid, s_ssid, sizeof(sta_cfg.sta.ssid) - 1);
    strncpy((char *)sta_cfg.sta.password, s_pass, sizeof(sta_cfg.sta.password) - 1);
    esp_wifi_set_mode(s_ap_mode ? WIFI_MODE_APSTA : WIFI_MODE_STA);
    esp_wifi_set_config(WIFI_IF_STA, &sta_cfg);
    esp_wifi_connect();
}

static void wifi_event_handler(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    (void)arg;
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_START) {
        apply_sta_connect();
    } else if (base == WIFI_EVENT && id == WIFI_EVENT_STA_DISCONNECTED) {
        xSemaphoreTake(s_lock, portMAX_DELAY);
        s_wifi_ok = false;
        strncpy(s_ip, "0.0.0.0", sizeof(s_ip));
        xSemaphoreGive(s_lock);
        s_sta_fail_cnt++;
        if (s_sta_fail_cnt >= 8 && !s_ap_mode) {
            start_ap_portal_if_needed();
        }
        if (s_ssid[0] != '\0') {
            schedule_reconnect();
        }
    } else if (base == WIFI_EVENT && id == WIFI_EVENT_SCAN_DONE) {
        s_scan_done = true;
        s_scan_busy = false;
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        ip_event_got_ip_t *ev = (ip_event_got_ip_t *)data;
        xSemaphoreTake(s_lock, portMAX_DELAY);
        snprintf(s_ip, sizeof(s_ip), IPSTR, IP2STR(&ev->ip_info.ip));
        s_wifi_ok = true;
        s_sta_fail_cnt = 0;
        xSemaphoreGive(s_lock);
        ESP_LOGW(TAG, "Wi-Fi 已連線 IP: %s", s_ip);
        stop_ap_portal();
    }
}

static void send_usb_line(const char *json_line)
{
    /* 整行（含換行）單次寫出，避免其他任務的日誌插入 JSON 行中間 */
    char buf[256];
    size_t n = strlen(json_line);
    if (n + 1 < sizeof(buf)) {
        memcpy(buf, json_line, n);
        buf[n] = '\n';
        uart_write_bytes(UART_NUM_0, buf, n + 1);
    } else {
        uart_write_bytes(UART_NUM_0, json_line, n);
        uart_write_bytes(UART_NUM_0, "\n", 1);
    }
}

void cyd_comm_send_reply_raw(const char *json_line, bool to_usb, const struct sockaddr_in *udp_peer)
{
    if (to_usb) {
        send_usb_line(json_line);
    } else if (s_udp_sock >= 0 && udp_peer) {
        sendto(s_udp_sock, json_line, strlen(json_line), 0,
               (const struct sockaddr *)udp_peer, sizeof(*udp_peer));
    }
}

/* 將字串跳脫為合法 JSON 字串內容（處理 " \\ 與控制字元） */
static void json_escape(char *dst, size_t cap, const char *src)
{
    size_t di = 0;
    for (const unsigned char *p = (const unsigned char *)src; *p && di + 7 < cap; p++) {
        if (*p == '"' || *p == '\\') {
            dst[di++] = '\\';
            dst[di++] = (char)*p;
        } else if (*p < 0x20) {
            di += (size_t)snprintf(dst + di, cap - di, "\\u%04x", *p);
        } else {
            dst[di++] = (char)*p;
        }
    }
    dst[di] = '\0';
}

void cyd_comm_send_event_seq(const char *event_name, const char *val_opt, uint32_t seq)
{
    char buf[200];
    char seq_part[24] = {0};
    if (seq) snprintf(seq_part, sizeof(seq_part), ",\"seq\":%lu", (unsigned long)seq);
    if (val_opt && val_opt[0]) {
        char esc[96];
        json_escape(esc, sizeof(esc), val_opt);
        snprintf(buf, sizeof(buf), "{\"cyd_event\":\"%s\",\"val\":\"%s\"%s}", event_name, esc, seq_part);
    } else {
        snprintf(buf, sizeof(buf), "{\"cyd_event\":\"%s\"%s}", event_name, seq_part);
    }

    int64_t now = esp_timer_get_time();
    xSemaphoreTake(s_lock, portMAX_DELAY);
    bool usb_live = (s_last_usb_rx_us > 0 && (now - s_last_usb_rx_us) < LINK_ALIVE_US * 3);
    bool udp_live = (s_has_udp_peer && s_udp_sock >= 0);
    struct sockaddr_in peer = s_last_udp_peer;
    xSemaphoreGive(s_lock);

    /* 若 USB 有連就送 USB；若 UDP 有對端也同步送 UDP（或兩邊哪邊通就走哪邊） */
    if (usb_live || !udp_live) {
        send_usb_line(buf);
    }
    if (udp_live) {
        sendto(s_udp_sock, buf, strlen(buf), 0, (const struct sockaddr *)&peer, sizeof(peer));
    }
}

void cyd_comm_send_event(const char *event_name, const char *val_opt)
{
    cyd_comm_send_event_seq(event_name, val_opt, 0);
}

static void send_pong_reply(bool to_usb, const struct sockaddr_in *peer)
{
    char ip_copy[20];
    char pair_part[32] = {0};
    xSemaphoreTake(s_lock, portMAX_DELAY);
    strncpy(ip_copy, s_ip, sizeof(ip_copy));
    if (to_usb) {
        /* 配對碼只經 USB 有線回報，區網探索封包拿不到 */
        snprintf(pair_part, sizeof(pair_part), ",\"pair\":\"%s\"", s_pair);
    }
    xSemaphoreGive(s_lock);

    char reply[260];
    snprintf(reply, sizeof(reply),
             "{\"cyd_ack\":\"pong\",\"device\":\"ESP32-CYD-2432S028\",\"ver\":\"" CYD_FW_VERSION "\","
             "\"ip\":\"%s\",\"port\":%d,\"usb_left\":%s,\"bright\":%u,\"gamma\":%u%s}",
             ip_copy, CYD_UDP_PORT,
             cyd_display_is_usb_left() ? "true" : "false",
             (unsigned)cyd_display_get_brightness(),
             (unsigned)cyd_display_get_gamma(), pair_part);
    cyd_comm_send_reply_raw(reply, to_usb, peer);
}

/* 背景執行緒 1：監聽 Wi-Fi UDP :8889（支援單播與區網廣播探索） */
static void udp_rx_task(void *arg)
{
    (void)arg;
    int sock = socket(AF_INET, SOCK_DGRAM, IPPROTO_IP);
    if (sock < 0) {
        ESP_LOGE(TAG, "建立 UDP Socket 失敗");
        vTaskDelete(NULL);
        return;
    }
    int opt = 1;
    setsockopt(sock, SOL_SOCKET, SO_BROADCAST, &opt, sizeof(opt));

    struct sockaddr_in addr = {
        .sin_family = AF_INET,
        .sin_port = htons(CYD_UDP_PORT),
        .sin_addr.s_addr = htonl(INADDR_ANY),
    };
    if (bind(sock, (struct sockaddr *)&addr, sizeof(addr)) < 0) {
        ESP_LOGE(TAG, "UDP bind %d 失敗", CYD_UDP_PORT);
        close(sock);
        vTaskDelete(NULL);
        return;
    }
    s_udp_sock = sock;

    char rx_buf[1024];
    while (1) {
        struct sockaddr_in src = {0};
        socklen_t slen = sizeof(src);
        int len = recvfrom(sock, rx_buf, sizeof(rx_buf) - 1, 0, (struct sockaddr *)&src, &slen);
        if (len <= 0) continue;
        rx_buf[len] = '\0';

        bool is_probe = strstr(rx_buf, "\"discover_cyd\"") || strstr(rx_buf, "\"discover\"") ||
                        strstr(rx_buf, "\"ping\"");
        if (is_probe) {
            send_pong_reply(false, &src);
            continue; /* 探索封包只回 pong，不進入指令處理 */
        }
        xSemaphoreTake(s_lock, portMAX_DELAY);
        bool paired = s_pair_needle[0] && strstr(rx_buf, s_pair_needle) != NULL;
        xSemaphoreGive(s_lock);
        if (!paired) {
            s_cnt_udp_reject++;
            continue; /* 配對碼不符：區網其他裝置送來的封包一律丟棄 */
        }
        s_cnt_udp_rx++;
        {
            /* 只有真正推送狀態的主控台才成為觸控事件回傳對象；區網探索封包不會搶走對端 */
            xSemaphoreTake(s_lock, portMAX_DELAY);
            s_last_udp_peer = src;
            s_has_udp_peer = true;
            s_last_udp_rx_us = esp_timer_get_time();
            xSemaphoreGive(s_lock);
        }

        if (s_rx_cb) {
            s_rx_cb(rx_buf, false);
        }
    }
}

/* 背景執行緒 2：監聽 USB Serial UART0 (115200 bps) 行協定 `{...}\n` */
static void usb_uart_rx_task(void *arg)
{
    (void)arg;
    char line[1024];
    size_t pos = 0;
    uint8_t ch = 0;

    while (1) {
        int r = uart_read_bytes(UART_NUM_0, &ch, 1, pdMS_TO_TICKS(50));
        if (r <= 0) continue;

        if (ch == '\n' || ch == '\r') {
            if (pos > 2) {
                line[pos] = '\0';
                /* 僅處理以 '{' 開頭的合法 JSON 指令，忽略雜訊 */
                char *brace = strchr(line, '{');
                if (brace) {
                    xSemaphoreTake(s_lock, portMAX_DELAY);
                    s_last_usb_rx_us = esp_timer_get_time();
                    xSemaphoreGive(s_lock);
                    s_cnt_usb_rx++;

                    if (strstr(brace, "\"ping\"") || strstr(brace, "\"discover_cyd\"")) {
                        send_pong_reply(true, NULL);
                    }
                    if (s_rx_cb) {
                        s_rx_cb(brace, true);
                    }
                }
            }
            pos = 0;
        } else if (pos + 1 < sizeof(line)) {
            line[pos++] = (char)ch;
        } else {
            pos = 0; /* 超長異常行直接丟棄保護緩衝區 */
        }
    }
}

bool cyd_comm_set_wifi(const char *ssid, const char *pass, char *err_buf, size_t err_len)
{
    if (!ssid || strlen(ssid) == 0 || strlen(ssid) > 32) {
        if (err_buf && err_len) snprintf(err_buf, err_len, "SSID 長度須為 1~32 字元");
        return false;
    }
    size_t plen = pass ? strlen(pass) : 0;
    if (plen > 0 && (plen < 8 || plen > 63)) {
        if (err_buf && err_len) snprintf(err_buf, err_len, "Wi-Fi 密碼須為空或 8~63 字元");
        return false;
    }

    nvs_handle_t h;
    if (nvs_open(WIFI_NVS_NS, NVS_READWRITE, &h) != ESP_OK) {
        if (err_buf && err_len) snprintf(err_buf, err_len, "開啟 NVS 失敗");
        return false;
    }
    nvs_set_str(h, "ssid", ssid);
    nvs_set_str(h, "pass", pass ? pass : "");
    nvs_commit(h);
    nvs_close(h);

    xSemaphoreTake(s_lock, portMAX_DELAY);
    strncpy(s_ssid, ssid, sizeof(s_ssid) - 1);
    s_ssid[sizeof(s_ssid) - 1] = '\0';
    strncpy(s_pass, pass ? pass : "", sizeof(s_pass) - 1);
    s_pass[sizeof(s_pass) - 1] = '\0';
    s_sta_fail_cnt = 0;
    xSemaphoreGive(s_lock);

    esp_wifi_disconnect();
    apply_sta_connect();
    return true;
}

void cyd_comm_clear_wifi(void)
{
    nvs_handle_t h;
    if (nvs_open(WIFI_NVS_NS, NVS_READWRITE, &h) == ESP_OK) {
        nvs_erase_key(h, "ssid");
        nvs_erase_key(h, "pass");
        nvs_commit(h);
        nvs_close(h);
    }
    xSemaphoreTake(s_lock, portMAX_DELAY);
    s_ssid[0] = '\0';
    s_pass[0] = '\0';
    s_sta_fail_cnt = 0;
    xSemaphoreGive(s_lock);
    if (s_reconnect_timer) esp_timer_stop(s_reconnect_timer);
    esp_wifi_disconnect();
    start_ap_portal_if_needed();
}

void cyd_comm_get_saved_ssid(char *out_ssid, size_t cap)
{
    if (!out_ssid || cap == 0) return;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    strncpy(out_ssid, s_ssid, cap - 1);
    out_ssid[cap - 1] = '\0';
    xSemaphoreGive(s_lock);
}

bool cyd_comm_scan_start(void)
{
    if (s_scan_busy) return true;
    wifi_scan_config_t sc = {
        .show_hidden = false,
        .scan_type = WIFI_SCAN_TYPE_ACTIVE,
    };
    s_scan_done = false;
    s_scan_busy = true;
    esp_err_t err = esp_wifi_scan_start(&sc, false);
    if (err == ESP_ERR_WIFI_STATE) {
        /* STA 正在嘗試連線時無法掃描：先暫停連線再掃（退避計時器會在掃描結束後重連） */
        esp_wifi_disconnect();
        err = esp_wifi_scan_start(&sc, false);
    }
    if (err != ESP_OK) {
        s_scan_busy = false;
        s_scan_done = true;
        ESP_LOGW(TAG, "Wi-Fi 掃描啟動失敗: %s", esp_err_to_name(err));
        return false;
    }
    return true;
}

int cyd_comm_scan_poll(cyd_wifi_ap_t *out_aps, int max_aps)
{
    if (s_scan_busy || !s_scan_done) return -1;
    s_scan_done = false;
    if (!out_aps || max_aps <= 0) return 0;

    uint16_t ap_num = 0;
    esp_wifi_scan_get_ap_num(&ap_num);
    if (ap_num == 0) {
        esp_wifi_clear_ap_list();
        return 0;
    }
    uint16_t fetch_n = (ap_num > 16) ? 16 : ap_num;
    wifi_ap_record_t recs[16];
    if (esp_wifi_scan_get_ap_records(&fetch_n, recs) != ESP_OK) {
        return 0;
    }

    int count = 0;
    for (uint16_t i = 0; i < fetch_n && count < max_aps; i++) {
        const char *name = (const char *)recs[i].ssid;
        if (!name[0]) continue;
        bool dup = false;
        for (int j = 0; j < count; j++) {
            if (strcmp(out_aps[j].ssid, name) == 0) {
                dup = true;
                break;
            }
        }
        if (dup) continue;
        strncpy(out_aps[count].ssid, name, sizeof(out_aps[count].ssid) - 1);
        out_aps[count].ssid[sizeof(out_aps[count].ssid) - 1] = '\0';
        out_aps[count].rssi = recs[i].rssi;
        out_aps[count].open = (recs[i].authmode == WIFI_AUTH_OPEN);
        count++;
    }
    /* 掃描期間暫停的 STA 連線，於此時恢復 */
    if (!s_wifi_ok && s_ssid[0] != '\0') {
        schedule_reconnect();
    }
    return count;
}

void cyd_comm_get_status(cyd_comm_status_t *out)
{
    if (!out) return;
    memset(out, 0, sizeof(*out));
    int64_t now = esp_timer_get_time();

    xSemaphoreTake(s_lock, portMAX_DELAY);
    out->wifi_connected = s_wifi_ok;
    out->ap_mode = s_ap_mode;
    out->usb_active = (s_last_usb_rx_us > 0 && (now - s_last_usb_rx_us) < LINK_ALIVE_US);
    out->udp_active = (s_last_udp_rx_us > 0 && (now - s_last_udp_rx_us) < LINK_ALIVE_US);
    strncpy(out->ssid, s_ssid, sizeof(out->ssid) - 1);
    strncpy(out->ip, s_ip, sizeof(out->ip) - 1);
    strncpy(out->ap_ssid, s_ap_ssid, sizeof(out->ap_ssid) - 1);
    strncpy(out->ap_pass, s_ap_pass, sizeof(out->ap_pass) - 1);
    xSemaphoreGive(s_lock);

    if (out->wifi_connected) {
        wifi_ap_record_t ap = {0};
        if (esp_wifi_sta_get_ap_info(&ap) == ESP_OK) {
            out->rssi = ap.rssi;
        }
    }
}

esp_err_t cyd_comm_init(cyd_json_rx_cb_t on_rx)
{
    s_rx_cb = on_rx;
    s_lock = xSemaphoreCreateMutex();

    /* 安裝 UART0 驅動以支援 USB CH340 非阻塞雙向收發 */
    uart_config_t ucfg = {
        .baud_rate = 115200,
        .data_bits = UART_DATA_8_BITS,
        .parity = UART_PARITY_DISABLE,
        .stop_bits = UART_STOP_BITS_1,
        .flow_ctrl = UART_HW_FLOWCTRL_DISABLE,
        .source_clk = UART_SCLK_DEFAULT,
    };
    uart_driver_install(UART_NUM_0, 2048, 0, 0, NULL, 0);
    uart_param_config(UART_NUM_0, &ucfg);

    load_wifi_nvs();
    pair_load();

    const esp_timer_create_args_t targs = {
        .callback = reconnect_timer_cb,
        .name = "cyd_wifi_rc",
    };
    esp_timer_create(&targs, &s_reconnect_timer);

    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    esp_netif_create_default_wifi_sta();
    esp_netif_create_default_wifi_ap();

    wifi_init_config_t wcfg = WIFI_INIT_CONFIG_DEFAULT();
    ESP_ERROR_CHECK(esp_wifi_init(&wcfg));
    ESP_ERROR_CHECK(esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, &wifi_event_handler, NULL));
    ESP_ERROR_CHECK(esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, &wifi_event_handler, NULL));

    ESP_ERROR_CHECK(esp_wifi_set_storage(WIFI_STORAGE_RAM));
    ESP_ERROR_CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    ESP_ERROR_CHECK(esp_wifi_start());
    esp_wifi_set_ps(WIFI_PS_NONE); /* 關閉省電休眠，確保 UDP 毫秒級低延遲 */

    xTaskCreate(udp_rx_task, "cyd_udp_rx", 4096, NULL, 5, NULL);
    xTaskCreate(usb_uart_rx_task, "cyd_usb_rx", 4096, NULL, 5, NULL);
    return ESP_OK;
}
