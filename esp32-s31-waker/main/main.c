// ESP32-S31 開機板（Guition JC1060F570C_I_W_Y）
//
// - Wi-Fi 連家裡網路，UDP 8888 收手機指令（與主按鍵器同一套 JSON）
// - 網孔用網路線直接接 Dell WD19TB 基座：收到 wake 就送網路喚醒封包，讓關機的筆電開機
// - 自動記住基座網卡的 MAC：筆電開著時基座會送出封包，看到的來源位址就是要喚醒的目標
// - 沒有 Wi-Fi 帳密時開熱點「S31-Waker」（密碼 wake1234），手機連上後開 http://192.168.4.1 設定
//
// 指令（UDP 8888）：
//   {"action":"ping"}                 → {"status":"ok","action":"pong","dev":"s31-waker",...}
//     可帶 "pc_link"：主控台設定的副屏傳輸方式（1 自動、2 USB、3 Wi-Fi）；回覆的 pc_link 是板子上剛點選的，0＝沒有
//     主控台會帶 "spk"：電腦目前的喇叭（1 原本的、2 S31）；回覆的 spk_n 是在主頁按了幾次「切喇叭」
//   {"action":"wake"[,"mac":"AA:.."]} → 送網路喚醒封包
//   {"action":"wol_set","mac":"AA:.."} → 手動指定目標 MAC
//   {"action":"mode"[,"set":"game|screen"]} → 查詢或切換遊戲／副屏模式
//   {"action":"guide"} → 主控台定時來問使用者在任務清單點了什麼，回 {"n":第幾次,"page":頁或 -1（要看清單）,"y":高度,"age":多久以前 ms}
//   {"action":"panel","fight":戰鬥循環在跑,"guide":請打開任務攻略} → 主控台來問控制台頁面：{"open":有沒有打開,"have":板子上是第幾版（0＝沒有）,"n":第幾次點,"x","y","v":點的是第幾版,"age"}
//   {"action":"tap","key":"shift+1"[,"hold_ms":50]}、press／release（key 單字元或 btn）、click、move、scroll、release_all
//                                      → USB 鍵鼠，格式同主按鍵器；只有遊戲模式能按，放開隨時可用
//   {"action":"screen"[,"show":"status|saver|off"][,"saver_s":60][,"off_s":600][,"bright":70][,"dim":12][,"tap_x":0,"tap_y":0]}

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
#include "app_mode.h"
#include "usb_hid.h"
#include "usb_audio.h"
#include "xinput.h"
#include "fish.h"
#include "pc_screen.h"
#include "guide.h"
#include "ota.h"
#include "soc/usb_utmi_struct.h"

#if __has_include("wifi_secrets.h") && !defined(SHARE_BUILD)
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
static char s_ssid[33], s_pass[65];
static bool s_wifi_builtin;          // 帳密來自編譯時的 wifi_secrets.h，還沒存進板子
static int s_wakes_sent;
static volatile bool s_wake_req;       // 螢幕上按了喚醒電腦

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
    cJSON_AddStringToObject(o, "mode", app_mode_name());
    cJSON_AddBoolToObject(o, "usb", usb_hid_is_mounted());
    cJSON_AddNumberToObject(o, "usb_drops", usb_hid_drops());
    cJSON_AddNumberToObject(o, "pc_link", pc_screen_wish());
    cJSON_AddBoolToObject(o, "fish", fish_armed());
    cJSON_AddNumberToObject(o, "spk_n", screen_spk_taps());
    cJSON_AddBoolToObject(o, "phone", phone_screen_active());
    cJSON_AddStringToObject(o, "fw", ota_version());
}

// ---------- USB 鍵鼠指令 ----------

static const char *hid_err(void)
{
    switch (usb_hid_last_error()) {
        case USB_HID_ERR_BUSY:            return "hid_busy";
        case USB_HID_ERR_INVALID:         return "invalid_key";
        case USB_HID_ERR_RELEASE_PENDING: return "release_pending";
        case USB_HID_ERR_NOT_READY:       return "usb_not_ready";
        case USB_HID_ERR_DISABLED:        return "not_game_mode";
        default:                          return "hid_failed";
    }
}

static int num(const cJSON *doc, const char *key, int def, int lo, int hi)
{
    const cJSON *j = cJSON_GetObjectItem(doc, key);
    if (!cJSON_IsNumber(j)) return def;
    return j->valuedouble < lo ? lo : j->valuedouble > hi ? hi : j->valueint;
}

static const char *str(const cJSON *doc, const char *key)
{
    const cJSON *j = cJSON_GetObjectItem(doc, key);
    return cJSON_IsString(j) ? j->valuestring : "";
}

// 1 左、2 右、4 中；不認得的回 0
static uint8_t mouse_btn(const char *s)
{
    return strcmp(s, "left") == 0 ? 1 : strcmp(s, "right") == 0 ? 2 : strcmp(s, "middle") == 0 ? 4 : 0;
}

// 不是鍵鼠指令回 NULL
static char *handle_hid(const char *action, const cJSON *doc)
{
    const char *key = str(doc, "key"), *btn = str(doc, "btn");
    bool one = key[0] && !key[1], ok = false;
    const char *err = NULL;
    if (strcmp(action, "tap") == 0) {
        if (!key[0]) err = "missing_key";
        else ok = usb_hid_tap_combo(key, num(doc, "hold_ms", 50, 15, 250));
    } else if (strcmp(action, "press") == 0) {
        if (one) ok = usb_hid_press_ascii(key[0]);
        else if (mouse_btn(btn)) ok = usb_hid_mouse_press(mouse_btn(btn));
        else err = "invalid_key";
    } else if (strcmp(action, "release") == 0) {
        if (key[0]) ok = usb_hid_release_ascii(key[0]);
        else if (mouse_btn(btn)) ok = usb_hid_mouse_release(mouse_btn(btn));
        else err = "invalid_key";
    } else if (strcmp(action, "click") == 0) {
        uint8_t b = btn[0] ? mouse_btn(btn) : 1;
        if (b) ok = usb_hid_mouse_click(b, num(doc, "hold_ms", 50, 15, 250));
        else err = "invalid_key";
    } else if (strcmp(action, "move") == 0) {
        ok = usb_hid_mouse_move(num(doc, "x", 0, -127, 127), num(doc, "y", 0, -127, 127), 0);
    } else if (strcmp(action, "scroll") == 0) {
        ok = usb_hid_mouse_move(0, 0, num(doc, "y", 0, -127, 127));
    } else if (strcmp(action, "release_all") == 0) {
        xinput_neutral();
        ok = usb_hid_release_all();
        if (!ok) err = usb_hid_is_mounted() ? "release_pending" : "usb_not_ready";
    } else {
        return NULL;
    }
    if (!ok) return error_json(action, err ? err : hid_err());
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "ok");
    cJSON_AddStringToObject(o, "action", action);
    return reply_json(o);
}

static char *handle_mode(const cJSON *doc)
{
    const char *set = str(doc, "set");
    if (strcmp(set, "game") == 0) app_mode_set(APP_MODE_GAME);
    else if (strcmp(set, "screen") == 0) app_mode_set(APP_MODE_SCREEN);
    else if (cJSON_GetObjectItem(doc, "set")) return error_json("mode", "bad_mode");
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "ok");
    cJSON_AddStringToObject(o, "action", "mode");
    cJSON_AddStringToObject(o, "mode", app_mode_name());
    cJSON_AddBoolToObject(o, "usb", usb_hid_is_mounted());
    return reply_json(o);
}

// 查 USB 間歇重連用：看（或暫時改）收發器的 0 終端電阻、1 靜噪門檻、2 輸出擺幅；重開就還原
static char *handle_usb_phy(const cJSON *doc)
{
    volatile uint32_t *r = (volatile uint32_t *)&USB_UTMI;
    int i = num(doc, "reg", -1, -1, 99), v = num(doc, "value", -1, -1, 999);
    if (i >= 0 && i <= 2 && v >= 0 && v <= 255) r[i] = v;
    char b[16];
    snprintf(b, sizeof(b), "%02x %02x %02x", (unsigned)(r[0] & 0xff), (unsigned)(r[1] & 0xff), (unsigned)(r[2] & 0xff));
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "ok");
    cJSON_AddStringToObject(o, "action", "usb_phy");
    cJSON_AddStringToObject(o, "regs", b);
    cJSON_AddNumberToObject(o, "usb_drops", usb_hid_drops());
    return reply_json(o);
}

// USB 喚醒與網路喚醒都試：睡眠用 USB 較快，關機只能靠網路
static char *handle_wake(const cJSON *doc)
{
    const char *want = str(doc, "mac"), *err = NULL;
    uint8_t mac[6];
    if (want[0] && !parse_mac(want, mac)) return error_json("wake", "bad_mac");
    usb_wake_t u = want[0] ? USB_WAKE_NONE : usb_hid_wake_host();      // 指定網卡就是要叫別台
    if (!want[0] && s_target_set) memcpy(mac, s_target, 6);
    if (!want[0] && !s_target_set) err = "no_target_mac";
    else if (!s_eth_link) err = "eth_no_link";
    else if (send_magic(mac) != ESP_OK) err = "eth_send_failed";
    if (err && u == USB_WAKE_NONE) return error_json("wake", err);

    const char *via = u == USB_WAKE_REMOTE ? "remote_wakeup" : u == USB_WAKE_NUDGE ? "nudge" : "wol";
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "ok");
    cJSON_AddStringToObject(o, "action", "wake");
    cJSON_AddStringToObject(o, "via", via);
    add_status(o);
    ESP_LOGI(TAG, "喚醒電腦：%s，網路封包%s", via, err ? err : "已送");
    if (u == USB_WAKE_REMOTE) screen_notice("已送出 USB 喚醒，稍等幾秒");
    else if (u == USB_WAKE_NUDGE) screen_notice("電腦沒有睡著，已輕推滑鼠");
    else screen_notice("已送出喚醒封包，電腦開機中");
    return reply_json(o);
}

static char *handle_xpad(const cJSON *doc)
{
    if (app_mode_get() != APP_MODE_GAME) return error_json("xpad", "not_game_mode");
    if (!usb_hid_is_mounted() || !xinput_ready()) return error_json("xpad", "xpad_not_ready");
#define AXIS(k) num(doc, k, 0, -32767, 32767)
    xinput_set(num(doc, "b", 0, 0, 65535), AXIS("lx"), AXIS("ly"), AXIS("rx"), AXIS("ry"), num(doc, "lt", 0, 0, 255), num(doc, "rt", 0, 0, 255));
#undef AXIS
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "ok");
    cJSON_AddStringToObject(o, "action", "xpad");
    return reply_json(o);
}

// 主控台與手機找板子用；firmware 可分辨是哪一塊
static char *handle_discover(const char *action)
{
    uint8_t m[6] = { 0 };
    char t[18];
    esp_read_mac(m, ESP_MAC_WIFI_STA);
    mac_to_str(m, t);
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "ok");
    cJSON_AddStringToObject(o, "action", action);
    cJSON_AddStringToObject(o, "device", "esp32-wow");
    cJSON_AddStringToObject(o, "firmware", "s31");
    cJSON_AddBoolToObject(o, "xpad", true);
    cJSON_AddStringToObject(o, "ip", s_wifi_ip);
    cJSON_AddStringToObject(o, "mac", t);
    cJSON_AddNumberToObject(o, "port", UDP_PORT);
    cJSON_AddStringToObject(o, "ssid", s_ssid);
    cJSON_AddStringToObject(o, "mode", app_mode_name());
    return reply_json(o);
}

static char *handle_cmd(const char *payload, int sock, const struct sockaddr_in *from)
{
    cJSON *doc = cJSON_Parse(payload);
    if (!doc) return error_json("", "json");
    const cJSON *ja = cJSON_GetObjectItem(doc, "action");
    const char *action = cJSON_IsString(ja) ? ja->valuestring : "";
    char *out = NULL;

    if (strcmp(action, "ping") == 0) {
        pc_screen_note_pref(num(doc, "pc_link", 0, 0, 3));
        int spk = num(doc, "spk", 0, 0, 2);
        if (spk) screen_note_pc(spk);
        cJSON *o = cJSON_CreateObject();
        cJSON_AddStringToObject(o, "status", "ok");
        cJSON_AddStringToObject(o, "action", "pong");
        add_status(o);
        out = reply_json(o);
    } else if (strcmp(action, "usb_phy") == 0) {
        out = handle_usb_phy(doc);
    } else if (strcmp(action, "wake") == 0) {
        out = handle_wake(doc);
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
        if (cJSON_GetObjectItem(doc, "tap_x")) screen_tap(num(doc, "tap_x", 0, 0, 1023), num(doc, "tap_y", 0, 0, 599));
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
    } else if (strcmp(action, "mode") == 0) {
        out = handle_mode(doc);
    } else if (strcmp(action, "pointer") == 0) {
        // w、c 是這一輪（s）累計的滾輪與點擊次數，掉封包也不會漏或重複
        static int ps, pw, pc;
        int ses = num(doc, "s", 0, 0, 1 << 30), w = num(doc, "w", 0, -1000000, 1000000), k = num(doc, "c", 0, 0, 1000000);
        if (ses != ps) {
            ps = ses;
            pw = pc = 0;
        }
        screen_pointer(num(doc, "x", 0, 0, 1023), num(doc, "y", 0, 0, 599), num(doc, "on", 0, 0, 1), w - pw, k != pc);
        pw = w;
        pc = k;
        cJSON *o = cJSON_CreateObject();
        cJSON_AddStringToObject(o, "status", "ok");
        cJSON_AddStringToObject(o, "action", "pointer");
        cJSON_AddStringToObject(o, "screen", screen_mode_name());
        out = reply_json(o);
    } else if (strcmp(action, "guide") == 0) {
        int n, page, y, age;
        screen_guide_event(&n, &page, &y, &age);
        cJSON *o = cJSON_CreateObject();
        cJSON_AddStringToObject(o, "status", "ok");
        cJSON_AddStringToObject(o, "action", "guide");
        cJSON_AddNumberToObject(o, "n", n);
        cJSON_AddNumberToObject(o, "page", page);
        cJSON_AddNumberToObject(o, "y", y);
        cJSON_AddNumberToObject(o, "age", age);
        out = reply_json(o);
    } else if (strcmp(action, "panel") == 0) {
        panel_event_t e;
        screen_panel_event(cJSON_IsTrue(cJSON_GetObjectItem(doc, "fight")), cJSON_IsTrue(cJSON_GetObjectItem(doc, "guide")), &e);
        cJSON *o = cJSON_CreateObject();
        cJSON_AddStringToObject(o, "status", "ok");
        cJSON_AddStringToObject(o, "action", "panel");
        cJSON_AddBoolToObject(o, "open", e.open);
        cJSON_AddNumberToObject(o, "have", guide_panel());
        cJSON_AddNumberToObject(o, "n", e.n);
        cJSON_AddNumberToObject(o, "x", e.x);
        cJSON_AddNumberToObject(o, "y", e.y);
        cJSON_AddNumberToObject(o, "v", e.v);
        cJSON_AddNumberToObject(o, "age", e.age_ms);
        out = reply_json(o);
    } else if (strcmp(action, "xpad") == 0) {
        out = handle_xpad(doc);
    } else if (strcmp(action, "discover") == 0 || strcmp(action, "wifi_status") == 0) {
        out = handle_discover(action);
    } else if (strncmp(action, "lcd_", 4) == 0 || strncmp(action, "combat_", 7) == 0) {
        // 主按鍵器小螢幕專用的內容，這裡用不到，收下就好
        cJSON *o = cJSON_CreateObject();
        cJSON_AddStringToObject(o, "status", "ok");
        cJSON_AddStringToObject(o, "action", action);
        cJSON_AddBoolToObject(o, "ignored", true);
        out = reply_json(o);
    } else {
        out = handle_hid(action, doc);
        if (!out) out = fish_cmd(action, doc, sock, from);
        if (!out) out = error_json(action, "unknown_action");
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
    static EXT_RAM_BSS_ATTR char buf[1600];  // 小螢幕圖片指令約 1.4 KB
    for (;;) {
        struct sockaddr_in src;
        socklen_t sl = sizeof(src);
        int n = recvfrom(sock, buf, sizeof(buf) - 1, 0, (struct sockaddr *)&src, &sl);
        if (n <= 0) continue;
        buf[n] = '\0';
        char *r = handle_cmd(buf, sock, &src);
        if (r) {
            sendto(sock, r, strlen(r), 0, (struct sockaddr *)&src, sl);
            free(r);
        }
    }
}

// ---------- Wi-Fi 與設定熱點 ----------

static void wifi_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_START) {
        esp_wifi_connect();
    } else if (base == WIFI_EVENT && id == WIFI_EVENT_STA_DISCONNECTED) {
        s_wifi_up = false;
        usb_hid_request_release_all();       // 收不到放開指令了，先放開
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
        s_wifi_builtin = true;
    }
    return s_ssid[0] != '\0';
}

static void save_wifi(const char *ssid, const char *pass)
{
    nvs_handle_t h;
    if (nvs_open(NVS_NS, NVS_READWRITE, &h) != ESP_OK) return;
    nvs_set_str(h, "ssid", ssid);
    nvs_set_str(h, "pass", pass);
    nvs_commit(h);
    nvs_close(h);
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
    save_wifi(ssid, pass);
    httpd_resp_set_type(req, "text/html; charset=utf-8");
    httpd_resp_sendstr(req, "<meta charset=utf-8><body style='font-family:sans-serif;background:#111;color:#eee;padding:24px'>"
                            "<h2>已儲存</h2><p>板子正在重新開機，手機請連回家裡的 Wi-Fi。</p>");
    vTaskDelay(pdMS_TO_TICKS(800));
    esp_restart();
    return ESP_OK;
}

// 連上家裡 Wi-Fi 後提供目前畫面的截圖（檢查顯示用）、攻略頁接收與韌體更新；設定頁只在熱點模式開
static void start_screen_http(void)
{
    httpd_config_t cfg = HTTPD_DEFAULT_CONFIG();
    cfg.stack_size = 5120;
    cfg.recv_wait_timeout = 3;
    cfg.max_open_sockets = 4;
    cfg.max_uri_handlers = 12;
    httpd_handle_t srv = NULL;
    if (httpd_start(&srv, &cfg) != ESP_OK) return;
    guide_register(srv);
    ota_register(srv);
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

static void wake_from_screen(void) { s_wake_req = true; }

// 結果由 handle_wake 顯示在螢幕上；兩條路都走不通才在這裡說明
static void do_screen_wake(void)
{
    char *r = handle_wake(NULL);
    if (r && strstr(r, "\"error\"")) screen_notice(s_target_set ? "叫不醒，USB 和網路線都沒接上電腦" : "叫不醒，沒接 USB，也還不知道網路喚醒目標");
    free(r);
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

    app_mode_init();
    // USB 失敗不影響副屏與開機功能
    esp_err_t ur = usb_hid_start();
    if (ur == ESP_OK) ur = usb_audio_start();
    if (ur == ESP_OK) ur = fish_start();
    if (ur != ESP_OK) ESP_LOGE(TAG, "USB 鍵鼠、喇叭或釣魚無法使用：%s", esp_err_to_name(ur));

    // 螢幕失敗不影響開機功能
    esp_err_t sr = screen_start(fill_info, wake_from_screen);
    if (sr != ESP_OK) ESP_LOGE(TAG, "螢幕無法使用：%s", esp_err_to_name(sr));

    if (!eth_start()) {
        ESP_LOGE(TAG, "網孔無法使用，只能回報狀態");
    }
    start_wifi();
    xTaskCreatePinnedToCore(udp_task, "udp_cmd", 6144, NULL, 5, NULL, 0);     // 畫面在核心 1，按鍵不受影響

    bool check = true;
    for (int sec = 0;; sec++) {
        if (sec % 30 == 0) {
            char t[18] = "未知";
            if (s_target_set) mac_to_str(s_target, t);
            ESP_LOGI(TAG, "Wi-Fi %s %s · 網孔 %s · 目標 %s%s",
                     s_wifi_up ? "已連" : "未連", s_wifi_ip,
                     s_eth_link ? "已連" : "未連", t, s_target_manual ? "（手動）" : "");
        }
        // 更新都是從 Wi-Fi 來的，連不上（包括沒有帳密、開了設定熱點）就要退回去
        if (check) check = ota_check_boot(s_wifi_up);
        // 編譯進來的帳密連得上，就存進板子：之後的更新檔不用再帶
        if (s_wifi_builtin && s_wifi_up) {
            s_wifi_builtin = false;
            save_wifi(s_ssid, s_pass);
            ESP_LOGI(TAG, "Wi-Fi 帳密已存進板子");
        }
        for (int i = 0; i < 10; i++) {
            if (s_wake_req) {
                s_wake_req = false;
                do_screen_wake();
            }
            vTaskDelay(pdMS_TO_TICKS(100));
        }
    }
}
