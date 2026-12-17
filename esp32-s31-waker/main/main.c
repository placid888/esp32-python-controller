// ESP32-S31 開機板（Guition JC1060F570C_I_W_Y）
//
// - Wi-Fi 連家裡網路，UDP 8888 收手機指令（與主按鍵器同一套 JSON）
// - 網孔用網路線直接接 Dell WD19TB 基座：收到 wake 就送網路喚醒封包，讓關機的筆電開機
// - 自動記住基座網卡的 MAC：筆電開著時基座會送出封包，看到的來源位址就是要喚醒的目標
// - 沒有 Wi-Fi 帳密時開熱點「S31-Waker」（密碼 wake1234），手機連上後開 http://192.168.4.1 設定
//
// 指令（UDP 8888）：
//   {"action":"ping"}                 → {"status":"ok","action":"pong","dev":"s31-waker",...}
//   {"action":"wake"[,"mac":"AA:.."]} → 送網路喚醒封包
//   {"action":"wol_set","mac":"AA:.."} → 手動指定目標 MAC
//   {"action":"screen"[,"show":"status|saver|off"][,"saver_s":60][,"off_s":600][,"bright":70][,"dim":12]}

#include <stdio.h>
#include <string.h>
#include <ctype.h>
#include <stdlib.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "esp_log.h"
#include "esp_event.h"
#include "esp_netif.h"
#include "esp_wifi.h"
#include "esp_eth.h"
#include "esp_mac.h"
#include "esp_timer.h"
#include "esp_system.h"
#include "esp_http_server.h"
#include "nvs_flash.h"
#include "nvs.h"
#include "cJSON.h"
#include "lwip/sockets.h"
#include "ethernet_init.h"
#include "esp_netif_sntp.h"
#include "screen.h"

#if __has_include("wifi_secrets.h")
#include "wifi_secrets.h"
#else
static const char WIFI_SSID[] = "";
static const char WIFI_PASSWORD[] = "";
#endif

static const char *TAG = "s31-waker";

#define UDP_PORT 8888
#define NVS_NS "waker"
#define SETUP_AP_SSID "S31-Waker"
#define SETUP_AP_PASS "wake1234"

static esp_eth_handle_t s_eth;
static bool s_eth_link;
static uint8_t s_eth_mac[6];
static uint8_t s_target[6];          // 要喚醒的網卡（基座）
static bool s_target_set;
static bool s_target_manual;          // 使用者手動指定的就不再自動覆蓋
static int64_t s_target_seen_us;      // 最後一次看到目標送出封包
static bool s_wifi_up;
static bool s_setup_ap;
static char s_wifi_ip[16] = "";
static int s_wakes_sent;

// ---------- 小工具 ----------

static void mac_to_str(const uint8_t *m, char *out)
{
    sprintf(out, "%02X:%02X:%02X:%02X:%02X:%02X", m[0], m[1], m[2], m[3], m[4], m[5]);
}

static bool parse_mac(const char *s, uint8_t *out)
{
    int v[6];
    if (!s) return false;
    if (sscanf(s, "%x%*[:-]%x%*[:-]%x%*[:-]%x%*[:-]%x%*[:-]%x", &v[0], &v[1], &v[2], &v[3], &v[4], &v[5]) != 6) {
        return false;
    }
    for (int i = 0; i < 6; i++) {
        if (v[i] < 0 || v[i] > 255) return false;
        out[i] = (uint8_t)v[i];
    }
    // 不接受廣播／全零／多播位址
    bool zero = true, bcast = true;
    for (int i = 0; i < 6; i++) {
        zero &= out[i] == 0;
        bcast &= out[i] == 0xFF;
    }
    return !zero && !bcast && !(out[0] & 1);
}

static void save_target(bool manual)
{
    nvs_handle_t h;
    if (nvs_open(NVS_NS, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_blob(h, "mac", s_target, 6);
        nvs_set_u8(h, "manual", manual ? 1 : 0);
        nvs_commit(h);
        nvs_close(h);
    }
}

static void load_target(void)
{
    nvs_handle_t h;
    if (nvs_open(NVS_NS, NVS_READONLY, &h) != ESP_OK) return;
    size_t n = 6;
    uint8_t manual = 0;
    if (nvs_get_blob(h, "mac", s_target, &n) == ESP_OK && n == 6) {
        s_target_set = true;
        nvs_get_u8(h, "manual", &manual);
        s_target_manual = manual != 0;
    }
    nvs_close(h);
}

// ---------- 網孔：學 MAC、送喚醒封包 ----------

// 收到網孔的封包：記下來源 MAC（基座網卡）；這個板子不跑網孔的 IP，看完就丟
static esp_err_t eth_input(esp_eth_handle_t hdl, uint8_t *buf, uint32_t len, void *priv)
{
    (void)hdl;
    (void)priv;
    if (len >= 14) {
        const uint8_t *src = buf + 6;
        uint8_t m[6];
        memcpy(m, src, 6);
        bool valid = !(m[0] & 1) && memcmp(m, s_eth_mac, 6) != 0 &&
                     (m[0] | m[1] | m[2] | m[3] | m[4] | m[5]) != 0;
        if (valid) {
            s_target_seen_us = esp_timer_get_time();
            if (!s_target_manual && (!s_target_set || memcmp(m, s_target, 6) != 0)) {
                memcpy(s_target, m, 6);
                s_target_set = true;
                save_target(false);
                char t[18];
                mac_to_str(m, t);
                ESP_LOGI(TAG, "記住基座網卡 MAC %s", t);
            }
        }
    }
    free(buf);
    return ESP_OK;
}

static void eth_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    if (id == ETHERNET_EVENT_CONNECTED) {
        s_eth_link = true;
        ESP_LOGI(TAG, "網孔已連線");
    } else if (id == ETHERNET_EVENT_DISCONNECTED) {
        s_eth_link = false;
        ESP_LOGW(TAG, "網孔沒有連線");
    }
}

static bool eth_start(void)
{
    esp_eth_handle_t *handles = NULL;
    uint8_t count = 0;
    if (ethernet_init_all(&handles, &count) != ESP_OK || count == 0) {
        ESP_LOGE(TAG, "網孔初始化失敗");
        return false;
    }
    s_eth = handles[0];
    esp_eth_ioctl(s_eth, ETH_CMD_G_MAC_ADDR, s_eth_mac);
    // 收所有封包才看得到基座的來源位址
    bool promisc = true;
    esp_eth_ioctl(s_eth, ETH_CMD_S_PROMISCUOUS, &promisc);
    esp_eth_update_input_path(s_eth, eth_input, NULL);
    esp_event_handler_register(ETH_EVENT, ESP_EVENT_ANY_ID, eth_event, NULL);
    return esp_eth_start(s_eth) == ESP_OK;
}

// 魔術封包內容：6 個 0xFF 加 16 次目標 MAC
static void magic_payload(uint8_t *p, const uint8_t *mac)
{
    memset(p, 0xFF, 6);
    for (int i = 0; i < 16; i++) memcpy(p + 6 + i * 6, mac, 6);
}

static uint16_t ip_checksum(const uint8_t *h, int n)
{
    uint32_t sum = 0;
    for (int i = 0; i < n; i += 2) sum += (uint32_t)(h[i] << 8 | h[i + 1]);
    while (sum >> 16) sum = (sum & 0xFFFF) + (sum >> 16);
    return (uint16_t)~sum;
}

// 兩種格式各送幾次：EtherType 0x0842（標準網路喚醒）與 UDP 廣播埠 9（多數網卡也認）
static esp_err_t send_magic(const uint8_t *mac)
{
    if (!s_eth) return ESP_ERR_INVALID_STATE;
    uint8_t f[14 + 20 + 8 + 102];
    esp_err_t last = ESP_OK;
    for (int round = 0; round < 3; round++) {
        // 1) 乙太網路層：廣播與直送各一次
        for (int dst = 0; dst < 2; dst++) {
            memset(f, 0, sizeof(f));
            if (dst == 0) memset(f, 0xFF, 6); else memcpy(f, mac, 6);
            memcpy(f + 6, s_eth_mac, 6);
            f[12] = 0x08; f[13] = 0x42;
            magic_payload(f + 14, mac);
            last = esp_eth_transmit(s_eth, f, 14 + 102);
        }
        // 2) IPv4/UDP 廣播到埠 9
        memset(f, 0, sizeof(f));
        memset(f, 0xFF, 6);
        memcpy(f + 6, s_eth_mac, 6);
        f[12] = 0x08; f[13] = 0x00;
        uint8_t *ip = f + 14;
        uint16_t tot = 20 + 8 + 102;
        ip[0] = 0x45; ip[2] = tot >> 8; ip[3] = tot & 0xFF; ip[8] = 64; ip[9] = 17;
        // 來源 0.0.0.0、目的 255.255.255.255
        memset(ip + 16, 0xFF, 4);
        uint16_t cs = ip_checksum(ip, 20);
        ip[10] = cs >> 8; ip[11] = cs & 0xFF;
        uint8_t *udp = ip + 20;
        udp[0] = 0x00; udp[1] = 9; udp[2] = 0x00; udp[3] = 9;
        udp[4] = (8 + 102) >> 8; udp[5] = (8 + 102) & 0xFF;   // UDP 檢查碼 0 = 不檢查
        magic_payload(udp + 8, mac);
        last = esp_eth_transmit(s_eth, f, 14 + tot);
        vTaskDelay(pdMS_TO_TICKS(60));
    }
    s_wakes_sent++;
    return last;
}

// ---------- UDP 指令 ----------

static char *reply_json(cJSON *o)
{
    char *s = cJSON_PrintUnformatted(o);
    cJSON_Delete(o);
    return s;
}

static char *error_json(const char *action, const char *msg)
{
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "error");
    cJSON_AddStringToObject(o, "action", action);
    cJSON_AddStringToObject(o, "msg", msg);
    return reply_json(o);
}

static void add_status(cJSON *o)
{
    char t[18] = "";
    if (s_target_set) mac_to_str(s_target, t);
    cJSON_AddStringToObject(o, "dev", "s31-waker");
    cJSON_AddBoolToObject(o, "link", s_eth_link);
    cJSON_AddStringToObject(o, "mac", t);
    cJSON_AddBoolToObject(o, "manual", s_target_manual);
    int64_t ago = s_target_seen_us ? (esp_timer_get_time() - s_target_seen_us) / 1000000 : -1;
    cJSON_AddNumberToObject(o, "seen_s", (double)ago);
    cJSON_AddNumberToObject(o, "sent", s_wakes_sent);
    cJSON_AddStringToObject(o, "screen", screen_mode_name());
}

static char *handle_cmd(const char *payload)
{
    cJSON *doc = cJSON_Parse(payload);
    if (!doc) return error_json("", "json");
    const cJSON *ja = cJSON_GetObjectItem(doc, "action");
    const char *action = cJSON_IsString(ja) ? ja->valuestring : "";
    char *out = NULL;

    if (strcmp(action, "ping") == 0) {
        cJSON *o = cJSON_CreateObject();
        cJSON_AddStringToObject(o, "status", "ok");
        cJSON_AddStringToObject(o, "action", "pong");
        add_status(o);
        out = reply_json(o);
    } else if (strcmp(action, "wake") == 0) {
        uint8_t mac[6];
        const cJSON *jm = cJSON_GetObjectItem(doc, "mac");
        bool have = false;
        if (cJSON_IsString(jm) && jm->valuestring[0]) {
            have = parse_mac(jm->valuestring, mac);
            if (!have) {
                cJSON_Delete(doc);
                return error_json("wake", "bad_mac");
            }
        } else if (s_target_set) {
            memcpy(mac, s_target, 6);
            have = true;
        }
        if (!have) {
            out = error_json("wake", "no_target_mac");
        } else if (!s_eth_link) {
            out = error_json("wake", "eth_no_link");
        } else if (send_magic(mac) != ESP_OK) {
            out = error_json("wake", "eth_send_failed");
        } else {
            cJSON *o = cJSON_CreateObject();
            cJSON_AddStringToObject(o, "status", "ok");
            cJSON_AddStringToObject(o, "action", "wake");
            cJSON_AddStringToObject(o, "via", "wol");
            add_status(o);
            out = reply_json(o);
            char t[18];
            mac_to_str(mac, t);
            ESP_LOGI(TAG, "已送網路喚醒封包給 %s", t);
            screen_notice("已送出喚醒封包，電腦開機中");
        }
    } else if (strcmp(action, "wol_set") == 0) {
        const cJSON *jm = cJSON_GetObjectItem(doc, "mac");
        uint8_t mac[6];
        if (cJSON_IsString(jm) && jm->valuestring[0] == '\0') {
            // 清空：恢復自動學習
            s_target_manual = false;
            save_target(false);
            cJSON *o = cJSON_CreateObject();
            cJSON_AddStringToObject(o, "status", "ok");
            cJSON_AddStringToObject(o, "action", "wol_set");
            add_status(o);
            out = reply_json(o);
        } else if (cJSON_IsString(jm) && parse_mac(jm->valuestring, mac)) {
            memcpy(s_target, mac, 6);
            s_target_set = true;
            s_target_manual = true;
            save_target(true);
            cJSON *o = cJSON_CreateObject();
            cJSON_AddStringToObject(o, "status", "ok");
            cJSON_AddStringToObject(o, "action", "wol_set");
            add_status(o);
            out = reply_json(o);
        } else {
            out = error_json("wol_set", "bad_mac");
        }
    } else if (strcmp(action, "screen") == 0) {
        screen_cfg_t c = screen_get_cfg();
        bool change = false;
        const cJSON *j;
        // 先夾在欄位放得下的範圍，細部上下限由 screen_set_cfg 處理
#define NUM(key, field, max) \
        if (cJSON_IsNumber(j = cJSON_GetObjectItem(doc, key))) { \
            double v = j->valuedouble; \
            c.field = v < 0 ? 0 : v > (max) ? (max) : v; \
            change = true; \
        }
        NUM("saver_s", saver_s, 3600)
        NUM("off_s", off_s, 86400)
        NUM("bright", bright, 100)
        NUM("dim", dim, 100)
#undef NUM
        if (change) c = screen_set_cfg(c);
        j = cJSON_GetObjectItem(doc, "show");
        const char *show = cJSON_IsString(j) ? j->valuestring : "";
        if (strcmp(show, "status") == 0) screen_show(SCREEN_STATUS);
        else if (strcmp(show, "saver") == 0) screen_show(SCREEN_SAVER);
        else if (strcmp(show, "off") == 0) screen_show(SCREEN_OFF);
        cJSON *o = cJSON_CreateObject();
        cJSON_AddStringToObject(o, "status", "ok");
        cJSON_AddStringToObject(o, "action", "screen");
        cJSON_AddStringToObject(o, "screen", show[0] ? show : screen_mode_name());
        cJSON_AddNumberToObject(o, "saver_s", c.saver_s);
        cJSON_AddNumberToObject(o, "off_s", c.off_s);
        cJSON_AddNumberToObject(o, "bright", c.bright);
        cJSON_AddNumberToObject(o, "dim", c.dim);
        out = reply_json(o);
    } else {
        out = error_json(action, "unknown_action");
    }
    cJSON_Delete(doc);
    return out;
}

static void udp_task(void *arg)
{
    int sock = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    int yes = 1;
    setsockopt(sock, SOL_SOCKET, SO_BROADCAST, &yes, sizeof(yes));
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons(UDP_PORT), .sin_addr.s_addr = htonl(INADDR_ANY) };
    if (bind(sock, (struct sockaddr *)&a, sizeof(a)) != 0) {
        ESP_LOGE(TAG, "UDP %d 綁定失敗", UDP_PORT);
        vTaskDelete(NULL);
        return;
    }
    char buf[512];
    for (;;) {
        struct sockaddr_in src;
        socklen_t sl = sizeof(src);
        int n = recvfrom(sock, buf, sizeof(buf) - 1, 0, (struct sockaddr *)&src, &sl);
        if (n <= 0) continue;
        buf[n] = '\0';
        char *r = handle_cmd(buf);
        if (r) {
            sendto(sock, r, strlen(r), 0, (struct sockaddr *)&src, sl);
            free(r);
        }
    }
}

// ---------- Wi-Fi 與設定熱點 ----------

static char s_ssid[33], s_pass[65];

static void wifi_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_START) {
        esp_wifi_connect();
    } else if (base == WIFI_EVENT && id == WIFI_EVENT_STA_DISCONNECTED) {
        s_wifi_up = false;
        vTaskDelay(pdMS_TO_TICKS(2000));
        esp_wifi_connect();
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        const ip_event_got_ip_t *e = data;
        snprintf(s_wifi_ip, sizeof(s_wifi_ip), IPSTR, IP2STR(&e->ip_info.ip));
        s_wifi_up = true;
        ESP_LOGI(TAG, "Wi-Fi 已連線：%s（UDP %d）", s_wifi_ip, UDP_PORT);
    }
}

static bool load_wifi(void)
{
    nvs_handle_t h;
    s_ssid[0] = s_pass[0] = '\0';
    if (nvs_open(NVS_NS, NVS_READONLY, &h) == ESP_OK) {
        size_t l1 = sizeof(s_ssid), l2 = sizeof(s_pass);
        if (nvs_get_str(h, "ssid", s_ssid, &l1) != ESP_OK) s_ssid[0] = '\0';
        if (s_ssid[0] && nvs_get_str(h, "pass", s_pass, &l2) != ESP_OK) s_pass[0] = '\0';
        nvs_close(h);
    }
    if (!s_ssid[0] && WIFI_SSID[0]) {
        snprintf(s_ssid, sizeof(s_ssid), "%s", WIFI_SSID);
        snprintf(s_pass, sizeof(s_pass), "%s", WIFI_PASSWORD);
    }
    return s_ssid[0] != '\0';
}

// 表單送來的 a%20b+c → "a b c"
static void url_decode(char *s)
{
    char *o = s;
    for (; *s; s++) {
        if (*s == '+') {
            *o++ = ' ';
        } else if (*s == '%' && isxdigit((unsigned char)s[1]) && isxdigit((unsigned char)s[2])) {
            char h[3] = { s[1], s[2], 0 };
            *o++ = (char)strtol(h, NULL, 16);
            s += 2;
        } else {
            *o++ = *s;
        }
    }
    *o = '\0';
}

static const char SETUP_PAGE[] =
    "<!DOCTYPE html><html lang=zh-Hant><meta charset=utf-8>"
    "<meta name=viewport content='width=device-width,initial-scale=1'>"
    "<title>S31 開機板設定</title>"
    "<style>body{font-family:sans-serif;background:#111;color:#eee;padding:24px;max-width:420px;margin:auto}"
    "input,button{width:100%;font-size:18px;padding:12px;margin:8px 0;box-sizing:border-box;border-radius:8px;border:1px solid #555;background:#222;color:#eee}"
    "button{background:#4fb3ff;color:#000;border:0}</style>"
    "<h2>S31 開機板 Wi-Fi 設定</h2><p>填家裡的 2.4GHz Wi-Fi，儲存後板子會重新開機並連上。</p>"
    "<form method=post action=/save><input name=ssid placeholder='Wi-Fi 名稱' required maxlength=32>"
    "<input name=pass type=password placeholder='Wi-Fi 密碼' maxlength=64>"
    "<button>儲存並重新開機</button></form></html>";

static esp_err_t page_get(httpd_req_t *req)
{
    httpd_resp_set_type(req, "text/html; charset=utf-8");
    return httpd_resp_send(req, SETUP_PAGE, HTTPD_RESP_USE_STRLEN);
}

static esp_err_t page_save(httpd_req_t *req)
{
    char body[256];
    int n = httpd_req_recv(req, body, sizeof(body) - 1);
    if (n <= 0) return httpd_resp_send_500(req);
    body[n] = '\0';
    char ssid[33] = "", pass[65] = "";
    httpd_query_key_value(body, "ssid", ssid, sizeof(ssid));
    httpd_query_key_value(body, "pass", pass, sizeof(pass));
    url_decode(ssid);
    url_decode(pass);
    if (!ssid[0]) return httpd_resp_send_500(req);
    nvs_handle_t h;
    if (nvs_open(NVS_NS, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_str(h, "ssid", ssid);
        nvs_set_str(h, "pass", pass);
        nvs_commit(h);
        nvs_close(h);
    }
    httpd_resp_set_type(req, "text/html; charset=utf-8");
    httpd_resp_sendstr(req, "<meta charset=utf-8><body style='font-family:sans-serif;background:#111;color:#eee;padding:24px'>"
                            "<h2>已儲存</h2><p>板子正在重新開機，手機請連回家裡的 Wi-Fi。</p>");
    vTaskDelay(pdMS_TO_TICKS(800));
    esp_restart();
    return ESP_OK;
}

// 連上家裡 Wi-Fi 後只提供目前畫面的截圖（檢查顯示用）；設定頁只在熱點模式開
static void start_screen_http(void)
{
    httpd_config_t cfg = HTTPD_DEFAULT_CONFIG();
    httpd_handle_t srv = NULL;
    if (httpd_start(&srv, &cfg) != ESP_OK) return;
    httpd_uri_t u = { .uri = "/screen.bmp", .method = HTTP_GET, .handler = screen_bmp_handler };
    httpd_register_uri_handler(srv, &u);
}

static void start_setup_ap(void)
{
    s_setup_ap = true;
    esp_netif_create_default_wifi_ap();
    wifi_config_t ap = { 0 };
    snprintf((char *)ap.ap.ssid, sizeof(ap.ap.ssid), "%s", SETUP_AP_SSID);
    snprintf((char *)ap.ap.password, sizeof(ap.ap.password), "%s", SETUP_AP_PASS);
    ap.ap.ssid_len = strlen(SETUP_AP_SSID);
    ap.ap.max_connection = 2;
    ap.ap.authmode = WIFI_AUTH_WPA2_PSK;
    ap.ap.channel = 6;
    esp_wifi_set_mode(WIFI_MODE_AP);
    esp_wifi_set_config(WIFI_IF_AP, &ap);
    esp_wifi_start();

    httpd_config_t cfg = HTTPD_DEFAULT_CONFIG();
    httpd_handle_t srv = NULL;
    if (httpd_start(&srv, &cfg) == ESP_OK) {
        httpd_uri_t g = { .uri = "/", .method = HTTP_GET, .handler = page_get };
        httpd_uri_t p = { .uri = "/save", .method = HTTP_POST, .handler = page_save };
        httpd_register_uri_handler(srv, &g);
        httpd_register_uri_handler(srv, &p);
    }
    ESP_LOGW(TAG, "沒有 Wi-Fi 帳密：已開熱點 %s（密碼 %s），手機連上後開 http://192.168.4.1", SETUP_AP_SSID, SETUP_AP_PASS);
}

static void start_wifi(void)
{
    wifi_init_config_t ic = WIFI_INIT_CONFIG_DEFAULT();
    esp_wifi_init(&ic);
    esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, wifi_event, NULL);
    esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, wifi_event, NULL);
    if (!load_wifi()) {
        start_setup_ap();
        return;
    }
    esp_netif_create_default_wifi_sta();
    wifi_config_t sta = { 0 };
    memcpy(sta.sta.ssid, s_ssid, strnlen(s_ssid, sizeof(sta.sta.ssid)));
    memcpy(sta.sta.password, s_pass, strnlen(s_pass, sizeof(sta.sta.password)));
    esp_wifi_set_mode(WIFI_MODE_STA);
    esp_wifi_set_config(WIFI_IF_STA, &sta);
    // 一直連著才收得到手機指令：關掉省電
    esp_wifi_start();
    esp_wifi_set_ps(WIFI_PS_NONE);

    // 時鐘對時（台灣時間）
    setenv("TZ", "CST-8", 1);
    tzset();
    esp_sntp_config_t sc = ESP_NETIF_SNTP_DEFAULT_CONFIG("pool.ntp.org");
    esp_netif_sntp_init(&sc);
    start_screen_http();
}

static void fill_info(screen_info_t *o)
{
    o->wifi_up = s_wifi_up;
    o->setup_ap = s_setup_ap;
    snprintf(o->ip, sizeof(o->ip), "%s", s_wifi_ip);
    o->eth_ok = s_eth != NULL;
    o->eth_link = s_eth_link;
    o->target_set = s_target_set;
    if (s_target_set) mac_to_str(s_target, o->target);
}

void app_main(void)
{
    esp_err_t r = nvs_flash_init();
    if (r == ESP_ERR_NVS_NO_FREE_PAGES || r == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        nvs_flash_erase();
        nvs_flash_init();
    }
    esp_netif_init();
    esp_event_loop_create_default();
    load_target();

    // 螢幕失敗不影響開機功能
    esp_err_t sr = screen_start(fill_info);
    if (sr != ESP_OK) ESP_LOGE(TAG, "螢幕無法使用：%s", esp_err_to_name(sr));

    if (!eth_start()) {
        ESP_LOGE(TAG, "網孔無法使用，只能回報狀態");
    }
    start_wifi();
    xTaskCreate(udp_task, "udp_cmd", 6144, NULL, 5, NULL);

    for (;;) {
        char t[18] = "未知";
        if (s_target_set) mac_to_str(s_target, t);
        ESP_LOGI(TAG, "Wi-Fi %s %s · 網孔 %s · 目標 %s%s",
                 s_wifi_up ? "已連" : "未連", s_wifi_ip,
                 s_eth_link ? "已連" : "未連", t, s_target_manual ? "（手動）" : "");
        vTaskDelay(pdMS_TO_TICKS(30000));
    }
}
