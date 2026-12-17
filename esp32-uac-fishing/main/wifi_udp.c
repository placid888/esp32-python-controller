#include "wifi_udp.h"
#include "wifi_prov.h"
#include "fish_engine.h"
#include "xinput.h"
#include "usb_descriptors.h"

#include <ctype.h>      // 用於 tolower() 處理按鍵字元大小寫
#include <math.h>       // 用於 logf(), sqrtf(), cosf(), expf() 計算對數常態分布
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <arpa/inet.h>
#include <unistd.h>

#include "cJSON.h"
#include "esp_event.h"
#include "esp_log.h"
#include "esp_netif.h"
#include "esp_random.h"
#include "esp_timer.h"  // 用於取得開機微秒時間，計算連發疲勞漂移
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "nvs_flash.h"
#include "tusb.h"

static const char *TAG = "wifi_udp";

static volatile bool s_wifi_connected = false;
static char s_ip_str[20] = "";
static int s_udp_sock = -1;
static SemaphoreHandle_t s_sock_mtx = NULL;

// 已訂閱的 Python 遙測監聽位址
static bool s_sub_active = false;
static struct sockaddr_in s_sub_addr;

// 連發疲勞漂移狀態變數（記錄上次按鍵時間與累積疲勞毫秒數）
static int64_t s_last_input_us = 0;
static float s_fatigue_ms = 0.0f;

/**
 * @brief 計算擬人化按鍵按住時長（毫秒）
 *        整合：1. 分手指曲線  2. 連發疲勞漂移  3. 對數常態分布（Log-Normal）
 * @param key_str 按鍵字串（例如 "1", "ctrl+4"），若傳入 NULL 則視為滑鼠點擊
 * @return uint32_t 計算後的按住時間（限制在 22 ~ 115 ms 之間）
 */
static uint32_t human_hold_ms(const char *key_str)
{
    // 1. 預設基準值（滑鼠點擊或未分類按鍵）
    float base_ms = 42.0f;
    float sigma = 0.18f;

    // 2. 分手指曲線：取出最後一個主要按鍵字元（相容如 "ctrl+4" 組合鍵）
    if (key_str && key_str[0] != '\0') {
        size_t len = strlen(key_str);
        char c = (char)tolower((unsigned char)key_str[len - 1]);

        if (c == '4' || c == '5' || c == '6' || c == 'r' || c == 't' || c == 'f' || c == 'g' || c == 'v' || c == 'b') {
            // 食指負責區域：最靈活、按壓時間最短
            base_ms = 40.0f;
            sigma = 0.16f;
        } else if (c == '3' || c == 'e' || c == 'd' || c == 'c') {
            // 中指負責區域：穩定迅速
            base_ms = 43.0f;
            sigma = 0.17f;
        } else if (c == '2' || c == 'w' || c == 's' || c == 'x') {
            // 無名指負責區域：略慢一點、抖動稍大
            base_ms = 48.0f;
            sigma = 0.19f;
        } else if (c == '1' || c == 'q' || c == 'a' || c == 'z' ||
                   c == '7' || c == '8' || c == '9' || c == '0' || c == '-' || c == '=') {
            // 小指或遠端延伸鍵位：按住時間自然較長
            base_ms = 53.0f;
            sigma = 0.21f;
        }
    }

    // 3. 連發疲勞漂移：根據距離上一次按鍵的時間間隔動態增減疲勞值
    int64_t now_us = esp_timer_get_time();
    if (s_last_input_us > 0) {
        float dt_ms = (float)(now_us - s_last_input_us) / 1000.0f;
        if (dt_ms < 800.0f) {
            // 連續快速輸出（間隔小於 0.8 秒）：微幅累積疲勞，上限 14ms
            s_fatigue_ms += 0.6f;
            if (s_fatigue_ms > 14.0f) {
                s_fatigue_ms = 14.0f;
            }
        } else if (dt_ms > 2000.0f) {
            // 停手休息或跑位（間隔大於 2 秒）：每秒恢復約 2.5ms 疲勞值
            s_fatigue_ms -= (dt_ms / 1000.0f) * 2.5f;
            if (s_fatigue_ms < 0.0f) {
                s_fatigue_ms = 0.0f;
            }
        }
    }
    s_last_input_us = now_us;

    // 4. 對數常態分布（使用 Box-Muller 轉換從兩組硬體亂數產生標準常態亂數 z）
    float u1 = ((float)(esp_random() & 0xFFFFFFU) + 1.0f) / 16777217.0f; // 確保 u1 介於 (0, 1] 避免 log(0)
    float u2 = ((float)(esp_random() & 0xFFFFFFU)) / 16777216.0f;        // 介於 [0, 1)
    float z = sqrtf(-2.0f * logf(u1)) * cosf(2.0f * 3.14159265f * u2);

    // 套用公式：中位數(基準 + 疲勞) * exp(離散度 * z)
    float hold = (base_ms + s_fatigue_ms) * expf(sigma * z);

    // 5. 安全邊界鉗制：避免極端尾端數值導致過短(沒偵測到)或過長(卡鍵感)
    if (hold < 22.0f) hold = 22.0f;
    if (hold > 115.0f) hold = 115.0f;

    return (uint32_t)(hold + 0.5f);
}

bool wifi_udp_is_connected(void)
{
    return s_wifi_connected;
}

void wifi_udp_get_ip(char *buf, size_t len)
{
    if (!buf || len == 0) return;
    snprintf(buf, len, "%s", s_wifi_connected ? s_ip_str : "");
}

static void wifi_event_handler(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    (void)arg;
    // 連線／重連由 wifi_prov.c 負責；這裡只維護 UDP 用的連線旗標與 IP
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_DISCONNECTED) {
        s_wifi_connected = false;
        s_ip_str[0] = '\0';
        // 僅設待放開旗標，交由主迴圈安全執行 release_all，不在事件處理函式內呼叫 HID
        usb_hid_request_release_all();
        ESP_LOGW(TAG, "Wi-Fi disconnected, release_all queued");
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        ip_event_got_ip_t *ev = (ip_event_got_ip_t *)data;
        snprintf(s_ip_str, sizeof(s_ip_str), IPSTR, IP2STR(&ev->ip_info.ip));
        s_wifi_connected = true;
        ESP_LOGI(TAG, "Wi-Fi connected, IP=%s UDP:%u", s_ip_str, UDP_SERVER_PORT);
    }
}

static uint32_t parse_hex_rgb(const char *s, uint32_t fallback)
{
    if (!s) return fallback;
    if (s[0] == '#') s++;
    if (strlen(s) != 6) return fallback;
    uint32_t val = 0;
    for (int i = 0; i < 6; i++) {
        char c = s[i];
        uint32_t d;
        if (c >= '0' && c <= '9') d = (uint32_t)(c - '0');
        else if (c >= 'a' && c <= 'f') d = (uint32_t)(10 + c - 'a');
        else if (c >= 'A' && c <= 'F') d = (uint32_t)(10 + c - 'A');
        else return fallback;
        val = (val << 4) | d;
    }
    return val;
}

static uint8_t parse_icon_id(const char *s)
{
    if (!s || !s[0]) return LCD_ICON_NONE;
    if (strcmp(s, "dagger") == 0) return LCD_ICON_DAGGER;
    if (strcmp(s, "swords") == 0) return LCD_ICON_SWORDS;
    if (strcmp(s, "shield") == 0) return LCD_ICON_SHIELD;
    if (strcmp(s, "flame")  == 0) return LCD_ICON_FLAME;
    if (strcmp(s, "skull")  == 0) return LCD_ICON_SKULL;
    if (strcmp(s, "star")   == 0) return LCD_ICON_STAR;
    if (strcmp(s, "fish")   == 0) return LCD_ICON_FISH;
    return LCD_ICON_NONE;
}

// 產生統一格式的錯誤回應 JSON
static char *make_error_json(const char *action, const char *msg)
{
    cJSON *resp = cJSON_CreateObject();
    cJSON_AddStringToObject(resp, "status", "error");
    if (action && action[0]) {
        cJSON_AddStringToObject(resp, "action", action);
    }
    cJSON_AddStringToObject(resp, "msg", (msg && msg[0]) ? msg : "failed");
    char *out = cJSON_PrintUnformatted(resp);
    cJSON_Delete(resp);
    return out;
}

// 將 USB HID 錯誤碼轉換為可讀錯誤訊息字串
static const char *hid_err_msg(usb_hid_err_t err)
{
    switch (err) {
        case USB_HID_ERR_BUSY:            return "busy";
        case USB_HID_ERR_INVALID:         return "invalid_key";
        case USB_HID_ERR_RELEASE_PENDING: return "release_pending";
        case USB_HID_ERR_NOT_READY:       return "usb_not_ready";
        default:                          return "hid_failed";
    }
}

static uint8_t parse_mouse_btn(const char *btn)
{
    if (!btn) return MOUSE_BUTTON_LEFT;
    if (strcmp(btn, "right") == 0) return MOUSE_BUTTON_RIGHT;
    if (strcmp(btn, "middle") == 0) return MOUSE_BUTTON_MIDDLE;
    return MOUSE_BUTTON_LEFT;
}

static char *build_status_json(const char *action)
{
    fish_config_t cfg;
    fish_stats_t st;
    fish_engine_get_config(&cfg);
    fish_engine_get_stats(&st);

    cJSON *root = cJSON_CreateObject();
    cJSON_AddStringToObject(root, "status", "ok");
    if (action) cJSON_AddStringToObject(root, "action", action);
    cJSON_AddBoolToObject(root, "usb_mounted", tud_mounted());
    cJSON_AddBoolToObject(root, "audio_streaming", usb_audio_is_streaming());
    cJSON_AddBoolToObject(root, "armed", st.armed);
    cJSON_AddStringToObject(root, "state", fish_state_name(st.state));
    cJSON_AddNumberToObject(root, "level", st.level);
    cJSON_AddNumberToObject(root, "peak", st.peak);
    cJSON_AddNumberToObject(root, "threshold", cfg.threshold);
    cJSON_AddNumberToObject(root, "casts", st.casts);
    cJSON_AddNumberToObject(root, "catches", st.catches);
    cJSON_AddNumberToObject(root, "run_casts", st.run_casts);
    cJSON_AddNumberToObject(root, "run_catches", st.run_catches);
    cJSON_AddNumberToObject(root, "timeouts", st.timeouts);
    cJSON_AddNumberToObject(root, "lures", st.lures);
    cJSON_AddNumberToObject(root, "opens", st.opens);
    cJSON_AddNumberToObject(root, "trashes", st.trashes);
    cJSON_AddStringToObject(root, "ip", s_ip_str);

    cJSON *jcfg = cJSON_AddObjectToObject(root, "config");
    cJSON_AddStringToObject(jcfg, "cast_key", cfg.cast_key);
    cJSON_AddStringToObject(jcfg, "interact_key", cfg.interact_key);
    cJSON_AddStringToObject(jcfg, "lure_key", cfg.lure_key);
    cJSON_AddNumberToObject(jcfg, "lure_interval_s", cfg.lure_interval_s);
    cJSON_AddStringToObject(jcfg, "open_key", cfg.open_key);
    cJSON_AddNumberToObject(jcfg, "open_every", cfg.open_every);
    cJSON_AddStringToObject(jcfg, "trash_key", cfg.trash_key);
    cJSON_AddNumberToObject(jcfg, "trash_every", cfg.trash_every);
    cJSON_AddNumberToObject(jcfg, "cast_ignore_ms", cfg.cast_ignore_ms);
    cJSON_AddNumberToObject(jcfg, "max_listen_ms", cfg.max_listen_ms);
    cJSON_AddNumberToObject(jcfg, "max_casts", cfg.max_casts);
    cJSON_AddNumberToObject(jcfg, "max_catches", cfg.max_catches);

    char *out = cJSON_PrintUnformatted(root);
    cJSON_Delete(root);
    return out;
}

// 標準 base64 解碼；回傳位元組數，格式錯誤回傳 -1
static int b64_decode(const char *in, uint8_t *out, size_t out_cap)
{
    uint32_t acc = 0;
    int bits = 0;
    size_t n = 0;
    for (const char *p = in; *p; p++) {
        int v;
        char c = *p;
        if (c >= 'A' && c <= 'Z') v = c - 'A';
        else if (c >= 'a' && c <= 'z') v = c - 'a' + 26;
        else if (c >= '0' && c <= '9') v = c - '0' + 52;
        else if (c == '+') v = 62;
        else if (c == '/') v = 63;
        else if (c == '=') break;
        else return -1;
        acc = (acc << 6) | (uint32_t)v;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            if (n >= out_cap) return -1;
            out[n++] = (uint8_t)((acc >> bits) & 0xFF);
        }
    }
    return (int)n;
}

static int parse_bmp_slot(const char *s)
{
    if (!s) return -1;
    if (strcmp(s, "title") == 0) return LCD_BMP_TITLE;
    if (strcmp(s, "name") == 0) return LCD_BMP_NAME;
    if (strcmp(s, "info") == 0) return LCD_BMP_INFO;
    if (strcmp(s, "loot") == 0) return LCD_BMP_LOOT;
    if (strcmp(s, "loot_big") == 0) return LCD_BMP_LOOT_BIG;
    if (strcmp(s, "sum_hdr") == 0) return LCD_BMP_SUM_HDR;
    if (strcmp(s, "sum_0") == 0) return LCD_BMP_SUM_0;
    if (strcmp(s, "sum_1") == 0) return LCD_BMP_SUM_1;
    if (strcmp(s, "sum_2") == 0) return LCD_BMP_SUM_2;
    if (strcmp(s, "sum_3") == 0) return LCD_BMP_SUM_3;
    return -1;
}

// 供 Python「尋找 ESP32」與 Wi-Fi 設定視窗使用（不含密碼）
static char *build_wifi_json(const char *action)
{
    wifi_prov_status_t ws;
    wifi_prov_get_status(&ws);
    cJSON *root = cJSON_CreateObject();
    cJSON_AddStringToObject(root, "status", "ok");
    cJSON_AddStringToObject(root, "action", action);
    cJSON_AddStringToObject(root, "device", "esp32-wow");
    cJSON_AddStringToObject(root, "firmware", "uac-fishing");
    cJSON_AddBoolToObject(root, "xpad", true);
    cJSON_AddStringToObject(root, "ip", s_ip_str);
    cJSON_AddStringToObject(root, "mac", ws.mac);
    cJSON_AddNumberToObject(root, "port", UDP_SERVER_PORT);
    cJSON_AddStringToObject(root, "ssid", ws.ssid);
    cJSON_AddStringToObject(root, "wifi_state", wifi_prov_state_name(ws.state));
    cJSON_AddNumberToObject(root, "rssi", ws.rssi);
    cJSON_AddNumberToObject(root, "last_reason", ws.last_reason);
    cJSON_AddBoolToObject(root, "setup_ap", ws.ap_active);
    if (ws.ap_active) cJSON_AddStringToObject(root, "setup_ap_ssid", ws.ap_ssid);
    char *out = cJSON_PrintUnformatted(root);
    cJSON_Delete(root);
    return out;
}

static char *handle_udp_json(const char *payload, const struct sockaddr_in *sender)
{
    cJSON *doc = cJSON_Parse(payload);
    if (!doc || !cJSON_IsObject(doc)) {
        if (doc) cJSON_Delete(doc);
        return strdup("{\"status\":\"error\",\"msg\":\"JSON parse failed\"}");
    }

    cJSON *jact = cJSON_GetObjectItem(doc, "action");
    const char *action = (cJSON_IsString(jact) && jact->valuestring) ? jact->valuestring : "";

    char *reply = NULL;

    // ---- 原始控制器協定（100% 相容並保留最新 HID 錯誤回報） ----
    if (strcmp(action, "tap") == 0) {
        cJSON *jk = cJSON_GetObjectItem(doc, "key");
        if (!cJSON_IsString(jk) || !jk->valuestring || !jk->valuestring[0]) {
            reply = make_error_json("tap", "missing_key");
        } else {
            cJSON *jh = cJSON_GetObjectItem(doc, "hold_ms");
            // 採用擬人化按壓模型（對數常態分布 + 分手指曲線 + 連發疲勞漂移）
            uint32_t hold_ms = human_hold_ms(jk->valuestring);
            if (cJSON_IsNumber(jh)) {
                int h = jh->valueint;
                if (h < 15) h = 15;
                if (h > 250) h = 250;
                hold_ms = (uint32_t)h;
            }
            if (usb_hid_tap_combo(jk->valuestring, hold_ms)) {
                lcd_ctrl_note_hid_action("TAP", jk->valuestring, true);
            } else {
                reply = make_error_json("tap", hid_err_msg(usb_hid_last_error()));
            }
        }
    } else if (strcmp(action, "combat_status") == 0) {
        cJSON *js = cJSON_GetObjectItem(doc, "spec");
        cJSON *jm = cJSON_GetObjectItem(doc, "mode");
        cJSON *jst = cJSON_GetObjectItem(doc, "state");
        const char *spec = (cJSON_IsString(js) && js->valuestring) ? js->valuestring : "";
        const char *mode = (cJSON_IsString(jm) && jm->valuestring) ? jm->valuestring : "ST";
        const char *st   = (cJSON_IsString(jst) && jst->valuestring) ? jst->valuestring : "RUN";
        lcd_ctrl_set_combat_status(spec, mode, st);
    } else if (strcmp(action, "press") == 0) {
        cJSON *jk = cJSON_GetObjectItem(doc, "key");
        cJSON *jb = cJSON_GetObjectItem(doc, "btn");
        if (cJSON_IsString(jk) && jk->valuestring && jk->valuestring[0] && jk->valuestring[1] == '\0') {
            if (usb_hid_press_ascii(jk->valuestring[0])) {
                lcd_ctrl_note_hid_action("HOLD", jk->valuestring, true);
            } else {
                reply = make_error_json("press", hid_err_msg(usb_hid_last_error()));
            }
        } else if (cJSON_IsString(jb) && jb->valuestring) {
            if (usb_hid_mouse_press(parse_mouse_btn(jb->valuestring))) {
                lcd_ctrl_note_hid_action("M-DN", jb->valuestring, true);
            } else {
                reply = make_error_json("press", hid_err_msg(usb_hid_last_error()));
            }
        } else {
            reply = make_error_json("press", "invalid_key");
        }
    } else if (strcmp(action, "release") == 0) {
        cJSON *jk = cJSON_GetObjectItem(doc, "key");
        cJSON *jb = cJSON_GetObjectItem(doc, "btn");
        if (cJSON_IsString(jk) && jk->valuestring && jk->valuestring[0]) {
            if (usb_hid_release_ascii(jk->valuestring[0])) {
                lcd_ctrl_note_hid_action("UP", jk->valuestring, false);
            } else {
                reply = make_error_json("release", hid_err_msg(usb_hid_last_error()));
            }
        } else if (cJSON_IsString(jb) && jb->valuestring) {
            if (usb_hid_mouse_release(parse_mouse_btn(jb->valuestring))) {
                lcd_ctrl_note_hid_action("M-UP", jb->valuestring, false);
            } else {
                reply = make_error_json("release", hid_err_msg(usb_hid_last_error()));
            }
        } else {
            reply = make_error_json("release", "invalid_key");
        }
    } else if (strcmp(action, "click") == 0) {
        cJSON *jb = cJSON_GetObjectItem(doc, "btn");
        const char *btn_str = (cJSON_IsString(jb) && jb->valuestring) ? jb->valuestring : "left";
        // 滑鼠點擊同樣套用對數常態與疲勞漂移模型
        if (usb_hid_mouse_click(parse_mouse_btn(btn_str), human_hold_ms(NULL))) {
            lcd_ctrl_note_hid_action("CLICK", btn_str, true);
        } else {
            reply = make_error_json("click", hid_err_msg(usb_hid_last_error()));
        }
    } else if (strcmp(action, "move") == 0) {
        cJSON *jx = cJSON_GetObjectItem(doc, "x");
        cJSON *jy = cJSON_GetObjectItem(doc, "y");
        int dx = cJSON_IsNumber(jx) ? jx->valueint : 0;
        int dy = cJSON_IsNumber(jy) ? jy->valueint : 0;
        if (dx < -127) dx = -127;
        if (dx > 127) dx = 127;
        if (dy < -127) dy = -127;
        if (dy > 127) dy = 127;
        if (usb_hid_mouse_move((int8_t)dx, (int8_t)dy, 0)) {
            char mv[16];
            snprintf(mv, sizeof(mv), "MV %d,%d", dx, dy);
            lcd_ctrl_note_hid_action("MOVE", mv, false);
        } else {
            reply = make_error_json("move", hid_err_msg(usb_hid_last_error()));
        }
    } else if (strcmp(action, "scroll") == 0) {
        cJSON *jy = cJSON_GetObjectItem(doc, "y");
        int wy = cJSON_IsNumber(jy) ? jy->valueint : 0;
        if (wy < -127) wy = -127;
        if (wy > 127) wy = 127;
        if (usb_hid_mouse_move(0, 0, (int8_t)wy)) {
            char sc[16];
            snprintf(sc, sizeof(sc), "SCR %d", wy);
            lcd_ctrl_note_hid_action("SCROLL", sc, false);
        } else {
            reply = make_error_json("scroll", hid_err_msg(usb_hid_last_error()));
        }
    } else if (strcmp(action, "wake") == 0) {
        // 手機直接叫 ESP32 喚醒電腦（電腦睡著時主控台不會動，只能靠 ESP32）
        usb_wake_result_t r = usb_hid_wake_host();
        if (r == USB_WAKE_REMOTE || r == USB_WAKE_NUDGE) {
            cJSON *resp = cJSON_CreateObject();
            cJSON_AddStringToObject(resp, "status", "ok");
            cJSON_AddStringToObject(resp, "action", "wake");
            cJSON_AddStringToObject(resp, "via", r == USB_WAKE_REMOTE ? "remote_wakeup" : "nudge");
            reply = cJSON_PrintUnformatted(resp);
            cJSON_Delete(resp);
            lcd_ctrl_note_hid_action("WAKE", r == USB_WAKE_REMOTE ? "USB" : "MOVE", false);
        } else {
            reply = make_error_json("wake",
                r == USB_WAKE_NOT_ALLOWED ? "wake_not_allowed" :
                r == USB_WAKE_NOT_MOUNTED ? "usb_not_mounted" : "wake_failed");
        }
    } else if (strcmp(action, "xpad") == 0) {
        // 虛擬手把：{"action":"xpad","lx":..,"ly":..,"rx":..,"ry":..,"b":按鍵位元,"lt":..,"rt":..}
        // 搖桿 -32767~32767（往上為正）；400 ms 沒更新自動回中
        int v[7] = {0};
        const char *keys[7] = {"lx", "ly", "rx", "ry", "b", "lt", "rt"};
        for (int i = 0; i < 7; i++) {
            cJSON *j = cJSON_GetObjectItem(doc, keys[i]);
            v[i] = cJSON_IsNumber(j) ? j->valueint : 0;
        }
        for (int i = 0; i < 4; i++) {
            if (v[i] < -32767) v[i] = -32767;
            if (v[i] > 32767) v[i] = 32767;
        }
        if (v[5] < 0) v[5] = 0;
        if (v[5] > 255) v[5] = 255;
        if (v[6] < 0) v[6] = 0;
        if (v[6] > 255) v[6] = 255;
        if (!xinput_ready()) {
            reply = make_error_json("xpad", "xpad_not_ready");
        } else {
            xinput_set((uint16_t)v[4], (int16_t)v[0], (int16_t)v[1], (int16_t)v[2], (int16_t)v[3], (uint8_t)v[5], (uint8_t)v[6]);
        }
    } else if (strcmp(action, "release_all") == 0) {
        usb_hid_release_all();
        xinput_neutral();
        lcd_ctrl_note_hid_action("REL ALL", "ALL UP", false);
    } else if (strcmp(action, "lcd_test") == 0) {
        cJSON *jm = cJSON_GetObjectItem(doc, "message");
        const char *msg = (cJSON_IsString(jm) && jm->valuestring) ? jm->valuestring : "LCD OK";
        lcd_ctrl_note_lcd_test(msg);
    } else if (strcmp(action, "lcd_config") == 0) {
        lcd_power_cfg_t pcfg;
        lcd_ctrl_get_power_cfg(&pcfg);
        cJSON *v;
        if ((v = cJSON_GetObjectItem(doc, "screensaver_enabled")) && cJSON_IsBool(v)) {
            pcfg.screensaver_enabled = cJSON_IsTrue(v);
        }
        if ((v = cJSON_GetObjectItem(doc, "sleep_enabled")) && cJSON_IsBool(v)) {
            pcfg.sleep_enabled = cJSON_IsTrue(v);
        }
        if ((v = cJSON_GetObjectItem(doc, "screensaver_seconds")) && cJSON_IsNumber(v)) {
            int s = v->valueint;
            if (s < 5) s = 5;
            if (s > 86400) s = 86400;
            pcfg.screensaver_seconds = (uint32_t)s;
        }
        if ((v = cJSON_GetObjectItem(doc, "sleep_seconds")) && cJSON_IsNumber(v)) {
            int s = v->valueint;
            if (s < 5) s = 5;
            if (s > 86400) s = 86400;
            pcfg.sleep_seconds = (uint32_t)s;
        }
        lcd_ctrl_set_power_cfg(pcfg.screensaver_enabled, pcfg.screensaver_seconds,
                               pcfg.sleep_enabled, pcfg.sleep_seconds);
        cJSON *resp = cJSON_CreateObject();
        cJSON_AddStringToObject(resp, "status", "ok");
        cJSON_AddStringToObject(resp, "action", "lcd_config");
        cJSON_AddBoolToObject(resp, "screensaver_enabled", pcfg.screensaver_enabled);
        cJSON_AddNumberToObject(resp, "screensaver_seconds", pcfg.screensaver_seconds);
        cJSON_AddBoolToObject(resp, "sleep_enabled", pcfg.sleep_enabled);
        cJSON_AddNumberToObject(resp, "sleep_seconds", pcfg.sleep_seconds);
        reply = cJSON_PrintUnformatted(resp);
        cJSON_Delete(resp);
    } else if (strcmp(action, "lcd_style") == 0) {
        lcd_style_cfg_t scfg;
        lcd_ctrl_get_style(&scfg);
        cJSON *v;
        if ((v = cJSON_GetObjectItem(doc, "title")) && cJSON_IsString(v) && v->valuestring) {
            snprintf(scfg.title, sizeof(scfg.title), "%.12s", v->valuestring);
        }
        if ((v = cJSON_GetObjectItem(doc, "key_prefix")) && cJSON_IsString(v) && v->valuestring) {
            snprintf(scfg.key_prefix, sizeof(scfg.key_prefix), "%.6s", v->valuestring);
        }
        if ((v = cJSON_GetObjectItem(doc, "icon")) && cJSON_IsString(v) && v->valuestring) {
            scfg.icon_id = parse_icon_id(v->valuestring);
        }
        if ((v = cJSON_GetObjectItem(doc, "bg")) && cJSON_IsString(v)) {
            scfg.bg_rgb = parse_hex_rgb(v->valuestring, scfg.bg_rgb);
        }
        if ((v = cJSON_GetObjectItem(doc, "hdr_st")) && cJSON_IsString(v)) {
            scfg.hdr_st_rgb = parse_hex_rgb(v->valuestring, scfg.hdr_st_rgb);
        }
        if ((v = cJSON_GetObjectItem(doc, "hdr_aoe")) && cJSON_IsString(v)) {
            scfg.hdr_aoe_rgb = parse_hex_rgb(v->valuestring, scfg.hdr_aoe_rgb);
        }
        if ((v = cJSON_GetObjectItem(doc, "hdr_pause")) && cJSON_IsString(v)) {
            scfg.hdr_pause_rgb = parse_hex_rgb(v->valuestring, scfg.hdr_pause_rgb);
        }
        if ((v = cJSON_GetObjectItem(doc, "key_col")) && cJSON_IsString(v)) {
            scfg.key_rgb = parse_hex_rgb(v->valuestring, scfg.key_rgb);
        }
        if ((v = cJSON_GetObjectItem(doc, "stat_col")) && cJSON_IsString(v)) {
            scfg.stat_rgb = parse_hex_rgb(v->valuestring, scfg.stat_rgb);
        }
        if ((v = cJSON_GetObjectItem(doc, "icon_col")) && cJSON_IsString(v)) {
            scfg.icon_rgb = parse_hex_rgb(v->valuestring, scfg.icon_rgb);
        }
        if ((v = cJSON_GetObjectItem(doc, "hdr_scale")) && cJSON_IsNumber(v)) {
            scfg.hdr_scale = (v->valueint <= 1) ? 1 : 2;
        }
        if ((v = cJSON_GetObjectItem(doc, "key_scale")) && cJSON_IsNumber(v)) {
            int ks = v->valueint;
            scfg.key_scale = (ks == 2 || ks == 3 || ks == 4) ? (uint8_t)ks : 0;
        }
        if ((v = cJSON_GetObjectItem(doc, "show_rate")) && cJSON_IsBool(v)) {
            scfg.show_rate = cJSON_IsTrue(v);
        }
        if ((v = cJSON_GetObjectItem(doc, "show_counts")) && cJSON_IsBool(v)) {
            scfg.show_counts = cJSON_IsTrue(v);
        }
        if ((v = cJSON_GetObjectItem(doc, "show_footer")) && cJSON_IsBool(v)) {
            scfg.show_footer = cJSON_IsTrue(v);
        }
        if ((v = cJSON_GetObjectItem(doc, "key_history")) && cJSON_IsBool(v)) {
            scfg.key_history = cJSON_IsTrue(v);
        }
        if ((v = cJSON_GetObjectItem(doc, "keep_combat")) && cJSON_IsBool(v)) {
            scfg.keep_combat = cJSON_IsTrue(v);
        }
        if ((v = cJSON_GetObjectItem(doc, "key_blink")) && cJSON_IsBool(v)) {
            scfg.key_blink = cJSON_IsTrue(v);
        }
        if ((v = cJSON_GetObjectItem(doc, "show_dps")) && cJSON_IsBool(v)) {
            scfg.show_dps = cJSON_IsTrue(v);
        }
        lcd_ctrl_set_style(&scfg);
        cJSON *resp = cJSON_CreateObject();
        cJSON_AddStringToObject(resp, "status", "ok");
        cJSON_AddStringToObject(resp, "action", "lcd_style");
        cJSON_AddNumberToObject(resp, "lcd_version", 3);
        cJSON_AddBoolToObject(resp, "persisted", true);
        reply = cJSON_PrintUnformatted(resp);
        cJSON_Delete(resp);
    } else if (strcmp(action, "combat_summary") == 0) {
        cJSON *jt = cJSON_GetObjectItem(doc, "text");
        const char *txt = (cJSON_IsString(jt) && jt->valuestring) ? jt->valuestring : "";
        char lines[4][16] = {{0}};
        uint8_t line_cnt = 0;
        cJSON *jl = cJSON_GetObjectItem(doc, "lines");
        if (cJSON_IsArray(jl)) {
            int n = cJSON_GetArraySize(jl);
            for (int i = 0; i < n && line_cnt < 4; i++) {
                cJSON *item = cJSON_GetArrayItem(jl, i);
                if (cJSON_IsString(item) && item->valuestring && item->valuestring[0]) {
                    snprintf(lines[line_cnt], sizeof(lines[line_cnt]), "%.15s", item->valuestring);
                    line_cnt++;
                }
            }
        }
        cJSON *jf = cJSON_GetObjectItem(doc, "fullscreen");
        bool fs = cJSON_IsBool(jf) ? cJSON_IsTrue(jf) : (line_cnt > 0);
        cJSON *jd = cJSON_GetObjectItem(doc, "duration_ms");
        uint32_t dur_ms = (cJSON_IsNumber(jd) && jd->valuedouble > 0) ? (uint32_t)jd->valuedouble : 6000U;
        lcd_ctrl_set_combat_summary_ex(txt, lines, line_cnt, fs, dur_ms);
        cJSON *resp = cJSON_CreateObject();
        cJSON_AddStringToObject(resp, "status", "ok");
        cJSON_AddStringToObject(resp, "action", "combat_summary");
        reply = cJSON_PrintUnformatted(resp);
        cJSON_Delete(resp);
    } else if (strcmp(action, "lcd_labels") == 0) {
        lcd_ctrl_wake(false);
        cJSON *resp = cJSON_CreateObject();
        cJSON_AddStringToObject(resp, "status", "ok");
        cJSON_AddStringToObject(resp, "action", action);
        cJSON_AddNumberToObject(resp, "lcd_version", 3);
        cJSON_AddBoolToObject(resp, "persisted", true);
        reply = cJSON_PrintUnformatted(resp);
        cJSON_Delete(resp);
    }
    // ---- UAC 音訊釣魚控制與遙測協定 ----
    else if (strcmp(action, "fish_start") == 0) {
        // 防誤觸：預設只能按實體 BOOT 鍵；手機連按兩次確認後，主控台才會帶 confirm=phone
        cJSON *jc = cJSON_GetObjectItem(doc, "confirm");
        bool confirmed = cJSON_IsString(jc) && jc->valuestring && strcmp(jc->valuestring, "phone") == 0;
        lcd_ctrl_wake(true);
        if (!confirmed) {
            reply = make_error_json("fish_start", "boot_button_required");
        } else if (!tud_mounted()) {
            reply = make_error_json("fish_start", "usb_not_ready");
        } else {
            fish_engine_set_armed(true);
            reply = build_status_json("fish_start");
        }
    } else if (strcmp(action, "fish_stop") == 0) {
        fish_engine_set_armed(false);
        lcd_ctrl_wake(true);
        reply = build_status_json("fish_stop");
    } else if (strcmp(action, "fish_reset_stats") == 0) {
        fish_engine_reset_stats();
        lcd_ctrl_wake(true);
        reply = build_status_json("fish_reset_stats");
    } else if (strcmp(action, "fish_status") == 0) {
        reply = build_status_json("fish_status");
    } else if (strcmp(action, "fish_action") == 0) {
        cJSON *jw = cJSON_GetObjectItem(doc, "what");
        if (cJSON_IsString(jw) && jw->valuestring) {
            fish_engine_trigger_maintenance(jw->valuestring);
        }
        lcd_ctrl_wake(true);
        reply = build_status_json("fish_action");
    } else if (strcmp(action, "fish_subscribe") == 0) {
        cJSON *jp = cJSON_GetObjectItem(doc, "port");
        uint16_t port = (cJSON_IsNumber(jp) && jp->valueint > 0 && jp->valueint <= 65535)
                            ? (uint16_t)jp->valueint
                            : ntohs(sender->sin_port);
        if (s_sock_mtx && xSemaphoreTake(s_sock_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
            s_sub_addr = *sender;
            s_sub_addr.sin_port = htons(port);
            s_sub_active = true;
            xSemaphoreGive(s_sock_mtx);
        }
        ESP_LOGI(TAG, "Telemetry subscriber registered -> %s:%u",
                 inet_ntoa(sender->sin_addr), (unsigned)port);
        reply = build_status_json("fish_subscribe");
    } else if (strcmp(action, "fish_config") == 0) {
        fish_config_t cfg;
        fish_engine_get_config(&cfg);
        cJSON *v;
        if ((v = cJSON_GetObjectItem(doc, "threshold")) && cJSON_IsNumber(v)) {
            int t = v->valueint;
            if (t < 10) t = 10;
            if (t > 950) t = 950;
            cfg.threshold = (uint16_t)t;
        }
        if ((v = cJSON_GetObjectItem(doc, "cast_key")) && cJSON_IsString(v) && v->valuestring[0]) {
            snprintf(cfg.cast_key, sizeof(cfg.cast_key), "%s", v->valuestring);
        }
        if ((v = cJSON_GetObjectItem(doc, "interact_key")) && cJSON_IsString(v) && v->valuestring[0]) {
            snprintf(cfg.interact_key, sizeof(cfg.interact_key), "%s", v->valuestring);
        }
        if ((v = cJSON_GetObjectItem(doc, "lure_key")) && cJSON_IsString(v) && v->valuestring[0]) {
            snprintf(cfg.lure_key, sizeof(cfg.lure_key), "%s", v->valuestring);
        }
        if ((v = cJSON_GetObjectItem(doc, "lure_interval_s")) && cJSON_IsNumber(v)) {
            cfg.lure_interval_s = (v->valueint > 0) ? (uint32_t)v->valueint : 0;
        }
        if ((v = cJSON_GetObjectItem(doc, "open_key")) && cJSON_IsString(v) && v->valuestring[0]) {
            snprintf(cfg.open_key, sizeof(cfg.open_key), "%s", v->valuestring);
        }
        if ((v = cJSON_GetObjectItem(doc, "open_every")) && cJSON_IsNumber(v)) {
            cfg.open_every = (v->valueint > 0) ? (uint16_t)v->valueint : 0;
        }
        if ((v = cJSON_GetObjectItem(doc, "trash_key")) && cJSON_IsString(v) && v->valuestring[0]) {
            snprintf(cfg.trash_key, sizeof(cfg.trash_key), "%s", v->valuestring);
        }
        if ((v = cJSON_GetObjectItem(doc, "trash_every")) && cJSON_IsNumber(v)) {
            cfg.trash_every = (v->valueint > 0) ? (uint16_t)v->valueint : 0;
        }
        if ((v = cJSON_GetObjectItem(doc, "cast_ignore_ms")) && cJSON_IsNumber(v)) {
            int ms = v->valueint;
            if (ms < 500) ms = 500;
            if (ms > 8000) ms = 8000;
            cfg.cast_ignore_ms = (uint16_t)ms;
        }
        if ((v = cJSON_GetObjectItem(doc, "max_listen_ms")) && cJSON_IsNumber(v)) {
            int ms = v->valueint;
            if (ms < 5000) ms = 5000;
            if (ms > 35000) ms = 35000;
            cfg.max_listen_ms = (uint16_t)ms;
        }
        if ((v = cJSON_GetObjectItem(doc, "max_casts")) && cJSON_IsNumber(v)) {
            cfg.max_casts = (v->valueint > 0) ? (uint32_t)v->valueint : 0;
        }
        if ((v = cJSON_GetObjectItem(doc, "max_catches")) && cJSON_IsNumber(v)) {
            cfg.max_catches = (v->valueint > 0) ? (uint32_t)v->valueint : 0;
        }
        fish_engine_set_config(&cfg);
        lcd_ctrl_wake(true);
        reply = build_status_json("fish_config");
    } else if (strcmp(action, "lcd_bitmap") == 0) {
        // Python 畫好的中文點陣圖：{"slot":"title|name|info|loot","w":N,"h":N,"data":"base64","color":"#RRGGBB"}
        cJSON *jslot = cJSON_GetObjectItem(doc, "slot");
        cJSON *jw = cJSON_GetObjectItem(doc, "w");
        cJSON *jh = cJSON_GetObjectItem(doc, "h");
        cJSON *jd = cJSON_GetObjectItem(doc, "data");
        cJSON *jc = cJSON_GetObjectItem(doc, "color");
        int slot = parse_bmp_slot(cJSON_IsString(jslot) ? jslot->valuestring : NULL);
        int w = cJSON_IsNumber(jw) ? jw->valueint : 0;
        int h = cJSON_IsNumber(jh) ? jh->valueint : 0;
        uint32_t rgb = parse_hex_rgb(cJSON_IsString(jc) ? jc->valuestring : NULL, 0xFFFFFF);
        if (slot < 0) {
            reply = make_error_json("lcd_bitmap", "bad_slot");
        } else if (w <= 0 || h <= 0) {
            lcd_ui_set_bitmap(slot, 0, 0, NULL, 0, 0);
        } else {
            static uint8_t buf[240 * 32 / 8];
            int n = (cJSON_IsString(jd) && jd->valuestring) ? b64_decode(jd->valuestring, buf, sizeof(buf)) : -1;
            if (n < 0 || !lcd_ui_set_bitmap(slot, w, h, buf, (size_t)n, rgb)) {
                reply = make_error_json("lcd_bitmap", "bad_bitmap");
            }
        }
    } else if (strcmp(action, "discover") == 0 || strcmp(action, "wifi_status") == 0) {
        reply = build_wifi_json(action);
    } else if (strcmp(action, "wifi_set") == 0) {
        cJSON *js = cJSON_GetObjectItem(doc, "ssid");
        cJSON *jp = cJSON_GetObjectItem(doc, "password");
        const char *ssid = (cJSON_IsString(js) && js->valuestring) ? js->valuestring : "";
        const char *pass = (cJSON_IsString(jp) && jp->valuestring) ? jp->valuestring : "";
        const char *err = NULL;
        if (wifi_prov_set_credentials(ssid, pass, &err)) {
            cJSON *resp = cJSON_CreateObject();
            cJSON_AddStringToObject(resp, "status", "ok");
            cJSON_AddStringToObject(resp, "action", "wifi_set");
            cJSON_AddStringToObject(resp, "ssid", ssid);
            cJSON_AddBoolToObject(resp, "restarting", true);
            reply = cJSON_PrintUnformatted(resp);
            cJSON_Delete(resp);
        } else {
            reply = make_error_json("wifi_set", err);
        }
    } else {
        reply = strdup("{\"status\":\"error\",\"msg\":\"unknown_action\"}");
    }

    if (!reply) {
        cJSON *resp = cJSON_CreateObject();
        cJSON_AddStringToObject(resp, "status", "ok");
        cJSON_AddStringToObject(resp, "action", action);
        reply = cJSON_PrintUnformatted(resp);
        cJSON_Delete(resp);
    }

    cJSON_Delete(doc);
    return reply;
}

static void udp_server_task(void *arg)
{
    (void)arg;
    static char rx_buf[1025];

    while (1) {
        if (!s_wifi_connected && !wifi_prov_ap_active()) {
            vTaskDelay(pdMS_TO_TICKS(500));
            continue;
        }

        int sock = socket(AF_INET, SOCK_DGRAM, IPPROTO_IP);
        if (sock < 0) {
            vTaskDelay(pdMS_TO_TICKS(1000));
            continue;
        }

        struct timeval tv = {.tv_sec = 0, .tv_usec = 200000};
        setsockopt(sock, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));

        struct sockaddr_in bind_addr = {0};
        bind_addr.sin_family = AF_INET;
        bind_addr.sin_port = htons(UDP_SERVER_PORT);
        bind_addr.sin_addr.s_addr = htonl(INADDR_ANY);

        if (bind(sock, (struct sockaddr *)&bind_addr, sizeof(bind_addr)) < 0) {
            close(sock);
            vTaskDelay(pdMS_TO_TICKS(1000));
            continue;
        }

        if (xSemaphoreTake(s_sock_mtx, pdMS_TO_TICKS(100)) == pdTRUE) {
            s_udp_sock = sock;
            xSemaphoreGive(s_sock_mtx);
        }

        ESP_LOGI(TAG, "UDP server listening on port %u", UDP_SERVER_PORT);

        while (s_wifi_connected || wifi_prov_ap_active()) {
            struct sockaddr_in src_addr = {0};
            socklen_t socklen = sizeof(src_addr);
            int len = recvfrom(sock, rx_buf, sizeof(rx_buf) - 1, 0,
                               (struct sockaddr *)&src_addr, &socklen);
            if (len > 0) {
                rx_buf[len] = '\0';
                char *reply = handle_udp_json(rx_buf, &src_addr);
                if (reply) {
                    if (xSemaphoreTake(s_sock_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                        sendto(sock, reply, strlen(reply), 0,
                               (struct sockaddr *)&src_addr, sizeof(src_addr));
                        xSemaphoreGive(s_sock_mtx);
                    }
                    free(reply);
                }
            }
        }

        if (xSemaphoreTake(s_sock_mtx, pdMS_TO_TICKS(100)) == pdTRUE) {
            s_udp_sock = -1;
            xSemaphoreGive(s_sock_mtx);
        }
        close(sock);
    }
}

void wifi_udp_push_event(const char *event_name, uint16_t level, uint16_t peak, uint32_t elapsed_ms)
{
    if (!s_wifi_connected || !s_sub_active || s_udp_sock < 0 || !s_sock_mtx) {
        return;
    }

    fish_config_t cfg;
    fish_stats_t st;
    fish_engine_get_config(&cfg);
    fish_engine_get_stats(&st);

    cJSON *root = cJSON_CreateObject();
    cJSON_AddStringToObject(root, "type", "fish_event");
    cJSON_AddStringToObject(root, "event", event_name ? event_name : "info");
    cJSON_AddStringToObject(root, "state", fish_state_name(st.state));
    cJSON_AddBoolToObject(root, "armed", st.armed);
    cJSON_AddNumberToObject(root, "level", level);
    cJSON_AddNumberToObject(root, "peak", peak);
    cJSON_AddNumberToObject(root, "threshold", cfg.threshold);
    cJSON_AddNumberToObject(root, "elapsed_ms", elapsed_ms);
    cJSON_AddNumberToObject(root, "casts", st.casts);
    cJSON_AddNumberToObject(root, "catches", st.catches);
    cJSON_AddNumberToObject(root, "run_casts", st.run_casts);
    cJSON_AddNumberToObject(root, "run_catches", st.run_catches);
    cJSON_AddNumberToObject(root, "max_casts", cfg.max_casts);
    cJSON_AddNumberToObject(root, "max_catches", cfg.max_catches);
    cJSON_AddNumberToObject(root, "timeouts", st.timeouts);
    cJSON_AddNumberToObject(root, "lures", st.lures);
    cJSON_AddNumberToObject(root, "opens", st.opens);
    cJSON_AddNumberToObject(root, "trashes", st.trashes);

    char *json = cJSON_PrintUnformatted(root);
    cJSON_Delete(root);
    if (!json) return;

    if (xSemaphoreTake(s_sock_mtx, pdMS_TO_TICKS(30)) == pdTRUE) {
        if (s_udp_sock >= 0 && s_sub_active) {
            sendto(s_udp_sock, json, strlen(json), 0,
                   (struct sockaddr *)&s_sub_addr, sizeof(s_sub_addr));
        }
        xSemaphoreGive(s_sock_mtx);
    }
    free(json);
}

void wifi_udp_start(void)
{
    s_sock_mtx = xSemaphoreCreateMutex();

    esp_err_t ret = nvs_flash_init();
    if (ret == ESP_ERR_NVS_NO_FREE_PAGES || ret == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        ret = nvs_flash_init();
    }
    ESP_ERROR_CHECK(ret);

    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    esp_netif_create_default_wifi_sta();

    wifi_init_config_t init_cfg = WIFI_INIT_CONFIG_DEFAULT();
    ESP_ERROR_CHECK(esp_wifi_init(&init_cfg));

    ESP_ERROR_CHECK(esp_event_handler_instance_register(WIFI_EVENT, ESP_EVENT_ANY_ID, &wifi_event_handler, NULL, NULL));
    ESP_ERROR_CHECK(esp_event_handler_instance_register(IP_EVENT, IP_EVENT_STA_GOT_IP, &wifi_event_handler, NULL, NULL));

    // 帳密（NVS 優先）、自動重連、設定熱點都由 wifi_prov 處理
    wifi_prov_start();

    xTaskCreatePinnedToCore(udp_server_task, "udp_srv", 6144, NULL, 5, NULL, 1);
}
