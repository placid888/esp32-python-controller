// Wi-Fi 帳密管理與設定熱點（captive portal）
// - 帳密存在 NVS（namespace "wifi_cfg"），沒存過才用 wifi_secrets.h 的編譯預設值。
// - 開機或斷線後 30 秒仍連不上（或根本沒有帳密）→ 開熱點 ESP32-WOW-XXXX，
//   手機連上會自動跳出設定頁（DNS 全部指向 192.168.4.1）。
// - 連上路由器 5 秒後、且沒有手機連在熱點上 → 自動關閉熱點。
#include "wifi_prov.h"
#include "usb_descriptors.h"

#if __has_include("wifi_secrets.h")
#include "wifi_secrets.h"
#else
static const char WIFI_SSID[] = "";
static const char WIFI_PASSWORD[] = "";
#endif

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <unistd.h>

#include "esp_event.h"
#include "esp_http_server.h"
#include "esp_log.h"
#include "esp_mac.h"
#include "esp_netif.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "nvs.h"

static const char *TAG = "wifi_prov";

#define PROV_NVS_NS              "wifi_cfg"
#define AP_START_AFTER_US        (30LL * 1000000LL)
#define AP_STOP_AFTER_CONN_US    (5LL * 1000000LL)
#define RESTART_DELAY_US         (1500LL * 1000LL)
#define MAX_SCAN                 16

static char s_ssid[33];
static char s_pass[65];
static char s_ap_ssid[33];
static char s_ap_pass[16];
static char s_mac_str[18];

static volatile wifi_prov_state_t s_state = WIFI_PROV_NO_CONFIG;
static volatile uint8_t s_last_reason = 0;
static volatile uint32_t s_retries = 0;
static volatile bool s_ap_active = false;
static volatile uint8_t s_ap_clients = 0;
static volatile int64_t s_restart_at_us = 0;
static volatile int64_t s_reconnect_at_us = 0;
static volatile int64_t s_disconnected_since_us = 0;
static volatile int64_t s_connected_since_us = 0;
static volatile bool s_ignore_next_disc = false;

static esp_netif_t *s_ap_netif = NULL;
static httpd_handle_t s_httpd = NULL;
static volatile bool s_dns_run = false;
static TaskHandle_t s_dns_task = NULL;

static SemaphoreHandle_t s_scan_mtx = NULL;
static char s_scan_ssid[MAX_SCAN][33];
static int8_t s_scan_rssi[MAX_SCAN];
static int s_scan_n = 0;
static volatile bool s_scan_req = false;
static volatile uint32_t s_scan_seq = 0;

static inline int64_t now_us(void) { return esp_timer_get_time(); }

const char *wifi_prov_state_name(wifi_prov_state_t s)
{
    switch (s) {
        case WIFI_PROV_NO_CONFIG:   return "no_config";
        case WIFI_PROV_CONNECTING:  return "connecting";
        case WIFI_PROV_CONNECTED:   return "connected";
        case WIFI_PROV_FAIL_NO_AP:  return "no_ap";
        case WIFI_PROV_FAIL_AUTH:   return "auth_fail";
        default:                    return "failed";
    }
}

static const char *state_zh(wifi_prov_state_t s)
{
    switch (s) {
        case WIFI_PROV_NO_CONFIG:   return "尚未設定 Wi-Fi";
        case WIFI_PROV_CONNECTING:  return "連線中…";
        case WIFI_PROV_CONNECTED:   return "已連線";
        case WIFI_PROV_FAIL_NO_AP:  return "找不到這個 Wi-Fi（請確認名稱，且路由器有開 2.4GHz）";
        case WIFI_PROV_FAIL_AUTH:   return "密碼錯誤或被路由器拒絕";
        default:                    return "連線失敗";
    }
}

bool wifi_prov_ap_active(void) { return s_ap_active; }

void wifi_prov_get_status(wifi_prov_status_t *out)
{
    if (!out) return;
    memset(out, 0, sizeof(*out));
    out->state = s_state;
    out->ap_active = s_ap_active;
    out->ap_clients = s_ap_clients;
    out->last_reason = s_last_reason;
    out->retries = s_retries;
    snprintf(out->ssid, sizeof(out->ssid), "%s", s_ssid);
    snprintf(out->ap_ssid, sizeof(out->ap_ssid), "%s", s_ap_ssid);
    snprintf(out->ap_pass, sizeof(out->ap_pass), "%s", s_ap_pass);
    snprintf(out->mac, sizeof(out->mac), "%s", s_mac_str);
    if (s_state == WIFI_PROV_CONNECTED) {
        wifi_ap_record_t ap;
        if (esp_wifi_sta_get_ap_info(&ap) == ESP_OK) out->rssi = ap.rssi;
    }
}

// ---------------------------------------------------------------- 帳密存取
static void load_credentials(void)
{
    s_ssid[0] = '\0';
    s_pass[0] = '\0';
    nvs_handle_t h;
    if (nvs_open(PROV_NVS_NS, NVS_READONLY, &h) == ESP_OK) {
        size_t l1 = sizeof(s_ssid), l2 = sizeof(s_pass);
        if (nvs_get_str(h, "ssid", s_ssid, &l1) != ESP_OK) s_ssid[0] = '\0';
        if (s_ssid[0] && nvs_get_str(h, "pass", s_pass, &l2) != ESP_OK) s_pass[0] = '\0';
        nvs_close(h);
    }
    if (s_ssid[0]) {
        ESP_LOGI(TAG, "Wi-Fi credentials from NVS: %s", s_ssid);
        return;
    }
    snprintf(s_ssid, sizeof(s_ssid), "%s", WIFI_SSID);
    snprintf(s_pass, sizeof(s_pass), "%s", WIFI_PASSWORD);
    ESP_LOGI(TAG, "Wi-Fi credentials from build default: %s", s_ssid[0] ? s_ssid : "(none)");
}

static const char *validate_credentials(const char *ssid, const char *pass)
{
    if (!ssid || !ssid[0]) return "ssid_empty";
    if (strlen(ssid) > 32) return "ssid_too_long";
    size_t pl = pass ? strlen(pass) : 0;
    if (pl > 0 && pl < 8) return "password_too_short";
    if (pl > 64) return "password_too_long";
    return NULL;
}

bool wifi_prov_set_credentials(const char *ssid, const char *pass, const char **err)
{
    const char *e = validate_credentials(ssid, pass);
    if (e) {
        if (err) *err = e;
        return false;
    }
    nvs_handle_t h;
    if (nvs_open(PROV_NVS_NS, NVS_READWRITE, &h) != ESP_OK) {
        if (err) *err = "nvs_open_failed";
        return false;
    }
    esp_err_t r = nvs_set_str(h, "ssid", ssid);
    if (r == ESP_OK) r = nvs_set_str(h, "pass", pass ? pass : "");
    if (r == ESP_OK) r = nvs_commit(h);
    nvs_close(h);
    if (r != ESP_OK) {
        if (err) *err = "nvs_write_failed";
        return false;
    }
    snprintf(s_ssid, sizeof(s_ssid), "%s", ssid);
    snprintf(s_pass, sizeof(s_pass), "%s", pass ? pass : "");
    ESP_LOGI(TAG, "Wi-Fi credentials saved (%s); restarting", s_ssid);
    s_restart_at_us = now_us() + RESTART_DELAY_US;
    return true;
}

static void apply_sta_config(void)
{
    wifi_config_t c = {0};
    memcpy(c.sta.ssid, s_ssid, strnlen(s_ssid, sizeof(c.sta.ssid)));
    memcpy(c.sta.password, s_pass, strnlen(s_pass, sizeof(c.sta.password)));
    // 與先前可正常連線的韌體相同的最小設定（只指定名稱、密碼與 WPA2 門檻）
    c.sta.threshold.authmode = s_pass[0] ? WIFI_AUTH_WPA2_PSK : WIFI_AUTH_OPEN;
    esp_err_t r = esp_wifi_set_config(WIFI_IF_STA, &c);
    if (r != ESP_OK) ESP_LOGE(TAG, "set STA config failed: %s", esp_err_to_name(r));
}

// ---------------------------------------------------------------- 事件
static void prov_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    (void)arg;
    if (base == WIFI_EVENT) {
        switch (id) {
            case WIFI_EVENT_STA_START:
                if (s_ssid[0]) {
                    s_state = WIFI_PROV_CONNECTING;
                    esp_wifi_connect();
                }
                break;
            case WIFI_EVENT_STA_DISCONNECTED: {
                wifi_event_sta_disconnected_t *ev = (wifi_event_sta_disconnected_t *)data;
                uint8_t reason = ev ? ev->reason : 0;
                if (s_connected_since_us) {
                    s_connected_since_us = 0;
                    s_disconnected_since_us = now_us();
                }
                if (s_ignore_next_disc || reason == WIFI_REASON_ASSOC_LEAVE) {
                    s_ignore_next_disc = false;
                } else {
                    s_last_reason = reason;
                    s_retries++;
                    switch (reason) {
                        case WIFI_REASON_NO_AP_FOUND:
                        case WIFI_REASON_NO_AP_FOUND_W_COMPATIBLE_SECURITY:
                        case WIFI_REASON_NO_AP_FOUND_IN_AUTHMODE_THRESHOLD:
                        case WIFI_REASON_NO_AP_FOUND_IN_RSSI_THRESHOLD:
                            s_state = WIFI_PROV_FAIL_NO_AP;
                            break;
                        case WIFI_REASON_AUTH_FAIL:
                        case WIFI_REASON_AUTH_EXPIRE:
                        case WIFI_REASON_4WAY_HANDSHAKE_TIMEOUT:
                        case WIFI_REASON_HANDSHAKE_TIMEOUT:
                        case WIFI_REASON_MIC_FAILURE:
                            s_state = WIFI_PROV_FAIL_AUTH;
                            break;
                        default:
                            s_state = (s_retries <= 2) ? WIFI_PROV_CONNECTING : WIFI_PROV_FAIL_OTHER;
                            break;
                    }
                    ESP_LOGW(TAG, "STA disconnected reason=%u (%s)", reason, wifi_prov_state_name(s_state));
                }
                if (s_ssid[0]) {
                    s_reconnect_at_us = now_us() + ((s_retries < 5) ? 2000000LL : 10000000LL);
                }
                break;
            }
            case WIFI_EVENT_AP_STACONNECTED:
                if (s_ap_clients < 255) s_ap_clients++;
                break;
            case WIFI_EVENT_AP_STADISCONNECTED:
                if (s_ap_clients > 0) s_ap_clients--;
                break;
            default:
                break;
        }
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        s_state = WIFI_PROV_CONNECTED;
        s_retries = 0;
        s_last_reason = 0;
        s_reconnect_at_us = 0;
        s_disconnected_since_us = 0;
        s_connected_since_us = now_us();
    }
}

// ---------------------------------------------------------------- 掃描
static void do_scan(void)
{
    bool connected = (s_state == WIFI_PROV_CONNECTED);
    if (!connected) {
        s_ignore_next_disc = true;
        esp_wifi_disconnect();
        vTaskDelay(pdMS_TO_TICKS(100));
    }
    wifi_scan_config_t sc = {0};
    sc.show_hidden = false;
    if (esp_wifi_scan_start(&sc, true) == ESP_OK) {
        uint16_t n = 0;
        esp_wifi_scan_get_ap_num(&n);
        if (n > 24) n = 24;
        wifi_ap_record_t *recs = n ? calloc(n, sizeof(wifi_ap_record_t)) : NULL;
        if (recs && esp_wifi_scan_get_ap_records(&n, recs) == ESP_OK) {
            if (xSemaphoreTake(s_scan_mtx, pdMS_TO_TICKS(200)) == pdTRUE) {
                s_scan_n = 0;
                for (int i = 0; i < n && s_scan_n < MAX_SCAN; i++) {
                    const char *name = (const char *)recs[i].ssid;
                    if (!name[0]) continue;
                    bool dup = false;
                    for (int j = 0; j < s_scan_n; j++) {
                        if (strcmp(s_scan_ssid[j], name) == 0) { dup = true; break; }
                    }
                    if (dup) continue;
                    snprintf(s_scan_ssid[s_scan_n], sizeof(s_scan_ssid[0]), "%s", name);
                    s_scan_rssi[s_scan_n] = recs[i].rssi;
                    s_scan_n++;
                }
                xSemaphoreGive(s_scan_mtx);
            }
        } else {
            esp_wifi_clear_ap_list();
        }
        free(recs);
    }
    s_scan_seq++;
    if (!connected && s_ssid[0]) {
        s_reconnect_at_us = now_us() + 1000000LL;
    }
}

// ---------------------------------------------------------------- DNS（全部指向 192.168.4.1）
static void dns_task(void *arg)
{
    (void)arg;
    int sock = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    if (sock >= 0) {
        struct sockaddr_in a = {0};
        a.sin_family = AF_INET;
        a.sin_port = htons(53);
        a.sin_addr.s_addr = htonl(INADDR_ANY);
        struct timeval tv = {.tv_sec = 0, .tv_usec = 500000};
        setsockopt(sock, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
        if (bind(sock, (struct sockaddr *)&a, sizeof(a)) < 0) {
            close(sock);
            sock = -1;
        }
    }
    static uint8_t buf[512];
    while (sock >= 0 && s_dns_run) {
        struct sockaddr_in src = {0};
        socklen_t sl = sizeof(src);
        int n = recvfrom(sock, buf, sizeof(buf), 0, (struct sockaddr *)&src, &sl);
        if (n < 12) continue;
        if ((buf[2] & 0x80) || buf[4] != 0 || buf[5] != 1) continue; // 只處理單一問題的查詢
        int p = 12;
        while (p < n && buf[p] != 0) p += buf[p] + 1;
        p += 1;
        if (p + 4 > n) continue;
        uint16_t qtype = (uint16_t)((buf[p] << 8) | buf[p + 1]);
        p += 4;
        bool answer = (qtype == 1);
        if (answer && p + 16 > (int)sizeof(buf)) continue;
        buf[2] = 0x81; buf[3] = 0x80;
        buf[6] = 0; buf[7] = answer ? 1 : 0;
        buf[8] = buf[9] = buf[10] = buf[11] = 0;
        int len = p;
        if (answer) {
            const uint8_t ans[16] = {0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 168, 4, 1};
            memcpy(buf + p, ans, sizeof(ans));
            len += sizeof(ans);
        }
        sendto(sock, buf, len, 0, (struct sockaddr *)&src, sl);
    }
    if (sock >= 0) close(sock);
    s_dns_task = NULL;
    vTaskDelete(NULL);
}

// ---------------------------------------------------------------- 網頁
static void send_escaped(httpd_req_t *req, const char *s)
{
    char out[160];
    size_t o = 0;
    for (; *s; s++) {
        const char *rep = NULL;
        switch (*s) {
            case '&': rep = "&amp;"; break;
            case '<': rep = "&lt;"; break;
            case '>': rep = "&gt;"; break;
            case '"': rep = "&quot;"; break;
            case '\'': rep = "&#39;"; break;
            default: break;
        }
        if (o + 8 >= sizeof(out)) {
            httpd_resp_send_chunk(req, out, o);
            o = 0;
        }
        if (rep) {
            size_t rl = strlen(rep);
            memcpy(out + o, rep, rl);
            o += rl;
        } else {
            out[o++] = *s;
        }
    }
    if (o) httpd_resp_send_chunk(req, out, o);
}

static const char PAGE_HEAD[] =
    "<!doctype html><html lang=zh-Hant><head><meta charset=utf-8>"
    "<meta name=viewport content='width=device-width,initial-scale=1'>"
    "<title>ESP32 Wi-Fi 設定</title><style>"
    "body{font-family:system-ui,sans-serif;max-width:440px;margin:0 auto;padding:16px;background:#0f1522;color:#e8edf7}"
    "h1{font-size:21px;margin:8px 0 4px}.s{color:#94a3b8;font-size:14px;margin:4px 0}"
    ".st{padding:10px 12px;border-radius:8px;background:#1a2233;margin:12px 0}"
    ".bad{border-left:4px solid #f87171}.ok{border-left:4px solid #34d399}"
    ".n{display:flex;justify-content:space-between;padding:12px;border-bottom:1px solid #26304a;cursor:pointer}"
    ".n:active{background:#1f2a40}.list{background:#141c2c;border-radius:8px;margin:8px 0}"
    "label{display:block;margin:14px 0 6px;font-size:15px}"
    "input[type=text],input[type=password]{width:100%;box-sizing:border-box;padding:13px;font-size:17px;border-radius:8px;border:1px solid #3b4660;background:#1a2233;color:#fff}"
    "button{width:100%;padding:15px;font-size:17px;margin-top:18px;border:0;border-radius:8px;background:#2f7cf6;color:#fff;font-weight:600}"
    "a{color:#7fb2ff}</style></head><body><h1>📶 ESP32 Wi-Fi 設定</h1>";

static esp_err_t page_root(httpd_req_t *req)
{
    httpd_resp_set_type(req, "text/html; charset=utf-8");
    httpd_resp_set_hdr(req, "Cache-Control", "no-store");
    httpd_resp_send_chunk(req, PAGE_HEAD, HTTPD_RESP_USE_STRLEN);

    wifi_prov_state_t st = s_state;
    httpd_resp_sendstr_chunk(req, st == WIFI_PROV_CONNECTED ? "<div class='st ok'>" : "<div class='st bad'>");
    httpd_resp_sendstr_chunk(req, "目前狀態：");
    httpd_resp_sendstr_chunk(req, state_zh(st));
    if (s_ssid[0]) {
        httpd_resp_sendstr_chunk(req, "<br><span class=s>設定的 Wi-Fi：");
        send_escaped(req, s_ssid);
        httpd_resp_sendstr_chunk(req, "</span>");
    }
    httpd_resp_sendstr_chunk(req, "</div><div class=s>附近的 Wi-Fi（點一下帶入名稱）：</div><div class=list>");

    if (xSemaphoreTake(s_scan_mtx, pdMS_TO_TICKS(500)) == pdTRUE) {
        if (s_scan_n == 0) {
            httpd_resp_sendstr_chunk(req, "<div class=n>掃描中，請按下方「重新掃描」</div>");
        }
        for (int i = 0; i < s_scan_n; i++) {
            char sig[24];
            int r = s_scan_rssi[i];
            snprintf(sig, sizeof(sig), "%s", r > -60 ? "訊號強" : (r > -75 ? "訊號中" : "訊號弱"));
            httpd_resp_sendstr_chunk(req, "<div class=n onclick=\"document.getElementById('ssid').value=this.dataset.s;document.getElementById('pass').focus()\" data-s=\"");
            send_escaped(req, s_scan_ssid[i]);
            httpd_resp_sendstr_chunk(req, "\"><span>");
            send_escaped(req, s_scan_ssid[i]);
            httpd_resp_sendstr_chunk(req, "</span><span class=s>");
            httpd_resp_sendstr_chunk(req, sig);
            httpd_resp_sendstr_chunk(req, "</span></div>");
        }
        xSemaphoreGive(s_scan_mtx);
    }
    httpd_resp_sendstr_chunk(req, "</div><a href=/rescan>🔄 重新掃描</a>"
        "<form method=post action=/save><label for=ssid>Wi-Fi 名稱</label>"
        "<input type=text name=ssid id=ssid maxlength=32 required autocapitalize=off autocorrect=off value=\"");
    send_escaped(req, s_ssid);
    httpd_resp_sendstr_chunk(req, "\"><label for=pass>Wi-Fi 密碼</label>"
        "<input type=password name=pass id=pass maxlength=64 autocapitalize=off autocorrect=off>"
        "<label><input type=checkbox onclick=\"pass.type=this.checked?'text':'password'\"> 顯示密碼</label>"
        "<button type=submit>儲存並重新連線</button></form>"
        "<p class=s>ESP32 只能連 2.4GHz Wi-Fi。儲存後 ESP32 會重新開機，請把手機切回原本的 Wi-Fi。</p>"
        "</body></html>");
    httpd_resp_send_chunk(req, NULL, 0);
    return ESP_OK;
}

static void url_decode(char *s)
{
    char *o = s;
    for (; *s; s++) {
        if (*s == '+') {
            *o++ = ' ';
        } else if (*s == '%' && isxdigit((unsigned char)s[1]) && isxdigit((unsigned char)s[2])) {
            char hex[3] = {s[1], s[2], 0};
            *o++ = (char)strtol(hex, NULL, 16);
            s += 2;
        } else {
            *o++ = *s;
        }
    }
    *o = '\0';
}

static esp_err_t page_save(httpd_req_t *req)
{
    char body[512];
    int total = req->content_len;
    if (total <= 0 || total >= (int)sizeof(body)) {
        httpd_resp_send_err(req, HTTPD_400_BAD_REQUEST, "bad form");
        return ESP_FAIL;
    }
    int got = 0;
    while (got < total) {
        int r = httpd_req_recv(req, body + got, total - got);
        if (r <= 0) {
            if (r == HTTPD_SOCK_ERR_TIMEOUT) continue;
            return ESP_FAIL;
        }
        got += r;
    }
    body[got] = '\0';

    char ssid[200] = "", pass[200] = "";
    httpd_query_key_value(body, "ssid", ssid, sizeof(ssid));
    httpd_query_key_value(body, "pass", pass, sizeof(pass));
    url_decode(ssid);
    url_decode(pass);

    const char *err = NULL;
    bool ok = wifi_prov_set_credentials(ssid, pass, &err);

    httpd_resp_set_type(req, "text/html; charset=utf-8");
    httpd_resp_send_chunk(req, PAGE_HEAD, HTTPD_RESP_USE_STRLEN);
    if (ok) {
        httpd_resp_sendstr_chunk(req, "<div class='st ok'>✅ 已儲存！ESP32 正在重新開機並連線到「");
        send_escaped(req, ssid);
        httpd_resp_sendstr_chunk(req, "」。</div><p>請把手機切回原本的 Wi-Fi。約 20 秒後看 ESP32 螢幕：</p>"
            "<p>・顯示 IP → 成功，回電腦按「🔍 尋找 ESP32」。<br>"
            "・又出現設定畫面 → 名稱或密碼不對，再連一次熱點重設。</p>");
    } else {
        const char *msg = "格式不正確";
        if (err && strcmp(err, "ssid_empty") == 0) msg = "請輸入 Wi-Fi 名稱";
        else if (err && strcmp(err, "password_too_short") == 0) msg = "密碼至少要 8 個字元（沒有密碼請留空）";
        else if (err && strncmp(err, "nvs", 3) == 0) msg = "寫入記憶體失敗，請重試";
        httpd_resp_sendstr_chunk(req, "<div class='st bad'>⚠️ ");
        httpd_resp_sendstr_chunk(req, msg);
        httpd_resp_sendstr_chunk(req, "</div><a href=/>← 返回</a>");
    }
    httpd_resp_sendstr_chunk(req, "</body></html>");
    httpd_resp_send_chunk(req, NULL, 0);
    return ESP_OK;
}

static esp_err_t page_rescan(httpd_req_t *req)
{
    uint32_t seq = s_scan_seq;
    s_scan_req = true;
    for (int i = 0; i < 60 && s_scan_seq == seq; i++) vTaskDelay(pdMS_TO_TICKS(100));
    httpd_resp_set_status(req, "302 Found");
    httpd_resp_set_hdr(req, "Location", "/");
    httpd_resp_send(req, NULL, 0);
    return ESP_OK;
}

// 手機的「連網檢查」網址一律導回設定頁 → 系統自動跳出登入／設定畫面
static esp_err_t redirect_404(httpd_req_t *req, httpd_err_code_t err)
{
    (void)err;
    httpd_resp_set_status(req, "302 Found");
    httpd_resp_set_hdr(req, "Location", "http://192.168.4.1/");
    httpd_resp_send(req, "", 0);
    return ESP_OK;
}

static void start_http(void)
{
    if (s_httpd) return;
    httpd_config_t cfg = HTTPD_DEFAULT_CONFIG();
    cfg.max_open_sockets = 4;
    cfg.lru_purge_enable = true;
    cfg.stack_size = 6144;
    if (httpd_start(&s_httpd, &cfg) != ESP_OK) {
        s_httpd = NULL;
        ESP_LOGE(TAG, "httpd start failed");
        return;
    }
    httpd_uri_t u_root = {.uri = "/", .method = HTTP_GET, .handler = page_root};
    httpd_uri_t u_save = {.uri = "/save", .method = HTTP_POST, .handler = page_save};
    httpd_uri_t u_scan = {.uri = "/rescan", .method = HTTP_GET, .handler = page_rescan};
    httpd_register_uri_handler(s_httpd, &u_root);
    httpd_register_uri_handler(s_httpd, &u_save);
    httpd_register_uri_handler(s_httpd, &u_scan);
    httpd_register_err_handler(s_httpd, HTTPD_404_NOT_FOUND, redirect_404);
}

static void stop_http(void)
{
    if (s_httpd) {
        httpd_stop(s_httpd);
        s_httpd = NULL;
    }
}

// ---------------------------------------------------------------- 熱點開關
static void start_ap(void)
{
    if (s_ap_active) return;
    if (!s_ap_netif) s_ap_netif = esp_netif_create_default_wifi_ap();

    wifi_config_t ap = {0};
    size_t sl = strlen(s_ap_ssid);
    memcpy(ap.ap.ssid, s_ap_ssid, sl);
    ap.ap.ssid_len = (uint8_t)sl;
    memcpy(ap.ap.password, s_ap_pass, strlen(s_ap_pass));
    ap.ap.channel = 1;
    ap.ap.max_connection = 3;
    ap.ap.authmode = WIFI_AUTH_WPA2_PSK;
    ap.ap.pmf_cfg.required = false;

    esp_wifi_set_mode(WIFI_MODE_APSTA);
    esp_wifi_set_config(WIFI_IF_AP, &ap);
    s_ap_clients = 0;
    s_ap_active = true;
    start_http();
    if (!s_dns_task) {
        s_dns_run = true;
        xTaskCreate(dns_task, "dns_srv", 3072, NULL, 4, &s_dns_task);
    }
    s_scan_req = true;
    ESP_LOGW(TAG, "Setup AP started: %s", s_ap_ssid);
}

static void stop_ap(void)
{
    if (!s_ap_active) return;
    s_dns_run = false;
    stop_http();
    esp_wifi_set_mode(WIFI_MODE_STA);
    s_ap_active = false;
    s_ap_clients = 0;
    ESP_LOGI(TAG, "Setup AP stopped");
}

static void prov_task(void *arg)
{
    (void)arg;
    while (1) {
        int64_t t = now_us();

        if (s_restart_at_us && t >= s_restart_at_us) {
            usb_hid_request_release_all();   // 主迴圈會在 15ms 內安全放開所有鍵
            vTaskDelay(pdMS_TO_TICKS(300));
            esp_restart();
        }

        bool connected = (s_state == WIFI_PROV_CONNECTED);

        if (!connected && s_ssid[0] && s_reconnect_at_us && t >= s_reconnect_at_us) {
            if (s_ap_active && s_ap_clients > 0) {
                s_reconnect_at_us = t + 15000000LL;   // 有手機在設定頁上，先不要跳頻道
            } else {
                s_reconnect_at_us = 0;
                esp_wifi_connect();
            }
        }

        if (!connected && !s_ap_active) {
            if (!s_ssid[0] || (s_disconnected_since_us && (t - s_disconnected_since_us) >= AP_START_AFTER_US)) {
                start_ap();
            }
        }

        if (connected && s_ap_active && s_ap_clients == 0 && s_connected_since_us &&
            (t - s_connected_since_us) >= AP_STOP_AFTER_CONN_US) {
            stop_ap();
        }

        if (s_scan_req) {
            s_scan_req = false;
            do_scan();
        }

        vTaskDelay(pdMS_TO_TICKS(200));
    }
}

void wifi_prov_start(void)
{
    s_scan_mtx = xSemaphoreCreateMutex();

    uint8_t mac[6] = {0};
    esp_read_mac(mac, ESP_MAC_WIFI_STA);
    snprintf(s_mac_str, sizeof(s_mac_str), "%02X:%02X:%02X:%02X:%02X:%02X",
             mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]);
    snprintf(s_ap_ssid, sizeof(s_ap_ssid), "ESP32-WOW-%02X%02X", mac[4], mac[5]);
    uint32_t seed = ((uint32_t)mac[3] << 16) | ((uint32_t)mac[4] << 8) | mac[5];
    snprintf(s_ap_pass, sizeof(s_ap_pass), "%08lu", (unsigned long)((seed * 2654435761UL) % 100000000UL));

    load_credentials();
    s_state = s_ssid[0] ? WIFI_PROV_CONNECTING : WIFI_PROV_NO_CONFIG;
    s_disconnected_since_us = now_us();

    esp_event_handler_instance_register(WIFI_EVENT, ESP_EVENT_ANY_ID, &prov_event, NULL, NULL);
    esp_event_handler_instance_register(IP_EVENT, IP_EVENT_STA_GOT_IP, &prov_event, NULL, NULL);

    esp_wifi_set_mode(WIFI_MODE_STA);
    apply_sta_config();
    esp_wifi_start();
    esp_wifi_set_ps(WIFI_PS_NONE);

    xTaskCreatePinnedToCore(prov_task, "wifi_prov", 4096, NULL, 4, NULL, 1);
}
