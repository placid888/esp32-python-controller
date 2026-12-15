/**
 * @file cyd_ui.c
 * @brief CYD 320x240 分帶合成渲染（支援局部重繪）、六分頁戰術儀表板、待機時鐘、診斷頁與 Wi-Fi 觸控小鍵盤
 */

#include "cyd_ui.h"
#include "cyd_audio.h"
#include "cyd_comm.h"
#include "cyd_display.h"
#include "cyd_font.h"
#include "cyd_screensaver.h"
#include "cyd_touch.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "cJSON.h"
#include "esp_heap_caps.h"
#include "esp_random.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "nvs.h"

/* 通訊執行緒 → UI 任務的指令佇列：所有畫面狀態只在 UI 任務內修改，杜絕跨執行緒競態 */
#define UI_RX_QUEUE_LEN       24
#define UI_RX_MAX_LEN         1023

/* PC 主控台每 ≤1.2 秒至少送一筆封包（含背景保活 ka），超過 4 秒無封包即判定失聯 */
#define PC_LINK_TIMEOUT_US    (4LL * 1000000LL)
/* 失聯滿 60 秒視為主控台已離線，自動解除戰鬥／釣魚狀態 */
#define PC_LINK_STALE_US      (60LL * 1000000LL)

/* 急停／停釣等關鍵指令：每 300ms 重送一次直到 PC 回 ack，最多 10 次（約 3 秒） */
#define STOP_RETRY_US         300000LL
#define STOP_MAX_TRIES        10

/* 觸控需連續放開 3 次輪詢（約 75ms）後才重新武裝，手指按住不會連發 */
#define TOUCH_RELEASE_TICKS   3

/* 防誤觸：未戰鬥時「啟動」需按住 0.5 秒 */
#define HOLD_START_US         500000LL

#define UI_NVS_NS             "cyd_ui"

#define CYD_MAX_TILES         10
#define CYD_MAX_CD            8
#define CYD_MAX_PROFILES      8
#define CYD_CURVE_N           30
#define CYD_REPORT_HIST       5
#define CYD_LOOT_HIST         5

/* 畫面主要區域 */
#define TOP_H                 34
#define TAB_Y                 198
#define CONTENT_Y             TOP_H
#define CONTENT_H             (TAB_Y - TOP_H)
#define TAB_COUNT             6

typedef struct {
    char *json;
    bool from_usb;
} ui_rx_msg_t;

typedef enum {
    STOP_UI_NONE = 0,
    STOP_UI_SENDING,
    STOP_UI_OK,
    STOP_UI_FAIL,
} stop_ui_t;

typedef enum {
    TAB_COMBAT = 0,
    TAB_CD     = 1,
    TAB_PARTY  = 2,
    TAB_REPORT = 3,
    TAB_FISH   = 4,
    TAB_SYS    = 5,
} cyd_tab_t;

typedef enum {
    UI_MODE_MAIN = 0,
    UI_MODE_WIFI_KB,
    UI_MODE_WIFI_SCAN,
    UI_MODE_PROFILE,
    UI_MODE_DIAG,
    UI_MODE_STANDBY,
} ui_mode_t;

typedef enum {
    SS_CLOCK = 0,   /* 待機時鐘 */
    SS_ANIM  = 1,   /* 魔獸對戰動畫屏保 */
    SS_OFF   = 2,   /* 不切換畫面，只依時間調暗／關屏 */
} ss_mode_t;

typedef struct {
    /* 實戰狀態 */
    char role[32];
    char spec[32];
    char key[16];
    char skill[32];
    char scene[16];
    char kh[40];        /* 最近送出的按鍵序列（舊→新） */
    bool running;
    bool dry_run;
    bool aoe;
    uint8_t hb_state;   /* 0=關, 1=正常, 2=等待, 3=失聯 */
    uint8_t id_state;   /* 0=關, 1=吻合, 2=不符 */
    uint8_t fg_state;   /* 0=關, 1=前景, 2=暫停 */
    uint16_t apm;

    /* 戰後結算（4 格指標 + 前 4 招技能傷害條） */
    char m1[28], m2[28], m3[28], m4[28];
    char s_name[4][28];
    char s_dmg[4][20];
    uint8_t s_pct[4];

    /* 釣魚遙測 */
    bool fish_armed;
    char fish_state[28];
    uint16_t fish_lvl, fish_pk, fish_thr;
    uint16_t fish_casts, fish_catches;
    char fish_rate[16];
    char fish_loot[40];
} hud_model_t;

typedef struct {
    char m[4][28];
    char s_name[4][28];
    char s_dmg[4][20];
    uint8_t s_pct[4];
    char when[8];
} report_t;

typedef struct {
    char label[16];
    char value[40];
    char color;
} info_tile_t;

typedef struct {
    uint8_t n;
    uint8_t sb;
    char label[CYD_MAX_TILES][16];
    char color[CYD_MAX_TILES];
} tiles_nv_t;

typedef struct {
    char label[24];
    bool ready;
    uint16_t elapsed_ds;   /* 進入冷卻後經過（0.1 秒） */
    uint16_t est_ds;       /* 學習到的冷卻總長（0.1 秒，0 = 未知） */
} cd_item_t;

static QueueHandle_t s_rx_q = NULL;
static volatile uint32_t s_q_drops = 0;
static hud_model_t s_m = {0};
static cyd_tab_t s_tab = TAB_COMBAT;
static cyd_tab_t s_prev_tab_before_pop = TAB_COMBAT;
static ui_mode_t s_ui_mode = UI_MODE_MAIN;
static int64_t s_report_pop_until_us = 0;
static bool s_need_touch_cal = false;
static bool s_manual_screensaver = false;
static bool s_touch_armed = false;
static uint8_t s_release_ticks = 0;
static int64_t s_last_status_refresh_us = 0;
static int64_t s_last_link_check_us = 0;
static uint8_t s_rendered_link_sig = 0xFF;

/* 重繪管理：s_dirty = 整頁；s_rect_* = 局部矩形聯集（只傳送變動區塊，大幅節省 SPI 頻寬） */
static bool s_dirty = true;
static bool s_rect_dirty = false;
static int s_rx0, s_ry0, s_rx1, s_ry1;
static uint32_t s_render_full_ms = 0;
static uint32_t s_render_part_ms = 0;

/* PC 主控台連線看門狗 */
static int64_t s_last_pc_rx_us = 0;
static bool s_link_lost = false;

/* 急停／停釣送達確認 */
static struct {
    bool pending;
    char name[20];
    uint32_t seq;
    uint8_t tries;
    int64_t next_us;
} s_stop = {0};
static uint32_t s_stop_seq = 0;
static stop_ui_t s_stop_ui = STOP_UI_NONE;
static char s_stop_ui_name[20] = {0};
static int64_t s_stop_ui_until_us = 0;
static int64_t s_last_ss_frame_us = 0;
static uint32_t s_dim_sec = 60;
static uint32_t s_sleep_sec = 300;
static cyd_comm_status_t s_last_sys_cs = {0};

/* 長按啟動 */
static struct {
    bool active;
    int64_t start_us;
    int64_t last_draw_us;
} s_hold = {0};

/* 使用者設定（PC 主控台推送，存 NVS） */
static uint8_t s_ss_mode = SS_CLOCK;
static bool s_longpress = true;
static bool s_sound = true;
static uint8_t s_volume = 50;

/* 時間（PC 校時） */
static bool s_time_valid = false;
static uint32_t s_tod_base = 0;
static int64_t s_tod_rx_us = 0;
static char s_date_str[24] = {0};
static int s_standby_last_sec = -1;

/* Wi-Fi 觸控小鍵盤與熱點掃描狀態 */
static char s_kb_ssid[33] = {0};
static char s_kb_pass[65] = {0};
static bool s_kb_edit_pass = true;   /* false=編輯 SSID, true=編輯密碼 */
static bool s_kb_show_pass = false;  /* 密碼預設遮罩為 * */
static uint8_t s_kb_layer = 0;       /* 0=abc, 1=ABC, 2=123符號, 3=更多符號 */
static char s_kb_msg[128] = {0};
static uint16_t s_kb_msg_col = 0;
static cyd_wifi_ap_t s_scan_aps[5];
static int s_scan_count = 0;
static bool s_scan_busy = false;

/* PC 主控台自訂的「實戰頁資訊格」 */
static info_tile_t s_tiles[CYD_MAX_TILES];
static int s_tile_n = 0;
static bool s_tiles_valid = false;
static bool s_show_scene_btn = true;
static int64_t s_tiles_save_due_us = 0;

/* 技能冷卻監看 */
static cd_item_t s_cd[CYD_MAX_CD];
static int s_cd_n = 0;
static int64_t s_cd_rx_us = 0;
static int64_t s_cd_last_anim_us = 0;

/* 隊伍血量 */
static bool s_party_en = false;
static bool s_party_valid = false;
static uint8_t s_party_hp[5];
static uint8_t s_party_st[5];   /* 0=正常 1=空位 2=死亡 3=超距 */

/* 即時節奏曲線 */
static uint16_t s_curve[CYD_CURVE_N];
static int s_curve_n = 0;
static char s_curve_unit[12] = "APM";

/* 戰報歷史（index 0 = 最新） */
static report_t s_hist[CYD_REPORT_HIST];
static int s_hist_n = 0;
static int s_rep_idx = 1;   /* 0 = 即時曲線，1..n = 歷史 */

/* 角色設定檔清單 */
static char s_prof[CYD_MAX_PROFILES][24];
static int s_prof_n = 0;
static char s_prof_cur[24] = {0};

/* 釣魚統計 */
static int64_t s_fish_run_start_us = 0;
static uint16_t s_fish_run_catch0 = 0;
static char s_loot_hist[CYD_LOOT_HIST][40];
static int s_loot_n = 0;
static int64_t s_fish_last_tick_us = 0;

/* 診斷 */
static cyd_comm_diag_t s_diag_prev = {0};
static float s_rate_usb = 0, s_rate_udp = 0;
static int64_t s_diag_last_us = 0;

/* LED */
static uint8_t s_led_applied = 0xFF;

/* ---------------- 共用小工具 ---------------- */

static void copy_json_str(const cJSON *obj, const char *key, char *dst, size_t cap)
{
    const cJSON *it = cJSON_GetObjectItemCaseSensitive(obj, key);
    if (cJSON_IsString(it) && it->valuestring) {
        strncpy(dst, it->valuestring, cap - 1);
        dst[cap - 1] = '\0';
    }
}

static void copy_str(char *dst, size_t cap, const char *src)
{
    strncpy(dst, src ? src : "", cap - 1);
    dst[cap - 1] = '\0';
}

static inline int txt(uint16_t *band, int y0, int x, int y, const char *s, uint16_t c, int max_w)
{
    return cyd_font_blend_band(band, y0, CYD_BAND_H, x, y, s, c, false, max_w);
}

static inline void txt_box(uint16_t *band, int y0, int x, int y, int w, int h, const char *s, uint16_t c)
{
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, x, y, w, h, s, c, false);
}

static void mark_dirty(int x, int y, int w, int h)
{
    if (s_dirty || w <= 0 || h <= 0) return;
    int x1 = x + w, y1 = y + h;
    if (!s_rect_dirty) {
        s_rx0 = x; s_ry0 = y; s_rx1 = x1; s_ry1 = y1;
        s_rect_dirty = true;
    } else {
        if (x < s_rx0) s_rx0 = x;
        if (y < s_ry0) s_ry0 = y;
        if (x1 > s_rx1) s_rx1 = x1;
        if (y1 > s_ry1) s_ry1 = y1;
    }
}

static inline void mark_content(void)
{
    mark_dirty(0, CONTENT_Y, CYD_SCREEN_W, CONTENT_H);
}

static bool screen_shows_main(void)
{
    return !cyd_screensaver_is_active() && s_ui_mode == UI_MODE_MAIN;
}

static uint32_t tod_now(void)
{
    if (!s_time_valid) return 0;
    int64_t el = (esp_timer_get_time() - s_tod_rx_us) / 1000000LL;
    return (uint32_t)((s_tod_base + (uint32_t)el) % 86400U);
}

/* ---------------- NVS：使用者設定與資訊格版面 ---------------- */

static void load_ui_nvs(void)
{
    nvs_handle_t h;
    if (nvs_open(UI_NVS_NS, NVS_READONLY, &h) != ESP_OK) return;
    uint8_t v;
    if (nvs_get_u8(h, "ss", &v) == ESP_OK && v <= SS_OFF) s_ss_mode = v;
    if (nvs_get_u8(h, "lp", &v) == ESP_OK) s_longpress = v != 0;
    if (nvs_get_u8(h, "snd", &v) == ESP_OK) s_sound = v != 0;
    if (nvs_get_u8(h, "vol", &v) == ESP_OK && v <= 100) s_volume = v;

    tiles_nv_t t;
    size_t len = sizeof(t);
    if (nvs_get_blob(h, "tiles", &t, &len) == ESP_OK && len == sizeof(t) && t.n <= CYD_MAX_TILES) {
        /* 開機先顯示上次的版面，數值以「—」佔位，等主控台連上後即時更新 */
        memset(s_tiles, 0, sizeof(s_tiles));
        for (int i = 0; i < t.n; i++) {
            memcpy(s_tiles[i].label, t.label[i], sizeof(s_tiles[i].label));
            s_tiles[i].label[sizeof(s_tiles[i].label) - 1] = '\0';
            copy_str(s_tiles[i].value, sizeof(s_tiles[i].value), "—");
            s_tiles[i].color = 'm';
        }
        s_tile_n = t.n;
        s_show_scene_btn = t.sb != 0;
        s_tiles_valid = true;
    }
    nvs_close(h);
}

static void save_cfg_nvs(void)
{
    nvs_handle_t h;
    if (nvs_open(UI_NVS_NS, NVS_READWRITE, &h) != ESP_OK) return;
    nvs_set_u8(h, "ss", s_ss_mode);
    nvs_set_u8(h, "lp", s_longpress ? 1 : 0);
    nvs_set_u8(h, "snd", s_sound ? 1 : 0);
    nvs_set_u8(h, "vol", s_volume);
    nvs_commit(h);
    nvs_close(h);
}

/* 只在「版面」（標籤／格數／場景鈕）變動時寫入，數值變動不寫 Flash，避免磨損 */
static void save_tiles_layout_if_changed(void)
{
    tiles_nv_t cur;
    memset(&cur, 0, sizeof(cur));
    cur.n = (uint8_t)s_tile_n;
    cur.sb = s_show_scene_btn ? 1 : 0;
    for (int i = 0; i < s_tile_n; i++) {
        memcpy(cur.label[i], s_tiles[i].label, sizeof(cur.label[i]));
        cur.color[i] = 0; /* 顏色會隨數值變化，不存 */
    }
    nvs_handle_t h;
    if (nvs_open(UI_NVS_NS, NVS_READWRITE, &h) != ESP_OK) return;
    tiles_nv_t old;
    size_t len = sizeof(old);
    if (nvs_get_blob(h, "tiles", &old, &len) != ESP_OK || len != sizeof(old) ||
        memcmp(&old, &cur, sizeof(cur)) != 0) {
        nvs_set_blob(h, "tiles", &cur, sizeof(cur));
        nvs_commit(h);
    }
    nvs_close(h);
}

/* ---------------- LED 燈號 ---------------- */

/*
 * 燈號規則（優先序由上而下）：
 *  主控台失聯且戰鬥／釣魚中 → 紅燈快閃（4Hz）
 *  身分不符／插件心跳失聯   → 紅燈恆亮
 *  模擬模式戰鬥中           → 黃燈慢閃（1Hz）
 *  AoE 戰鬥中               → 黃燈恆亮
 *  戰鬥中                   → 綠燈恆亮
 *  自動釣魚中               → 青燈慢閃（0.5Hz）
 *  其他                     → 熄滅
 */
static void led_tick(int64_t now)
{
    const hud_model_t *m = &s_m;
    uint32_t ms = (uint32_t)(now / 1000LL);
    bool r = false, g = false, b = false;
    if (s_link_lost && (m->running || m->fish_armed)) {
        r = ((ms / 125U) % 2U) == 0;
    } else if (m->id_state == 2 || m->hb_state == 3) {
        r = true;
    } else if (m->running && m->dry_run) {
        bool on = ((ms / 500U) % 2U) == 0;
        r = on;
        g = on;
    } else if (m->running && m->aoe) {
        r = true;
        g = true;
    } else if (m->running) {
        g = true;
    } else if (m->fish_armed) {
        bool on = ((ms / 1000U) % 2U) == 0;
        g = on;
        b = on;
    }
    uint8_t code = (uint8_t)((r ? 1 : 0) | (g ? 2 : 0) | (b ? 4 : 0));
    if (code != s_led_applied) {
        s_led_applied = code;
        cyd_display_set_rgb(r, g, b);
    }
}

/* ---------------- 初始化與喚醒 ---------------- */

void cyd_ui_init(void)
{
    s_rx_q = xQueueCreate(UI_RX_QUEUE_LEN, sizeof(ui_rx_msg_t));
    /* 序號以亂數起跳，避免重開機後與 PC 端去重紀錄撞號 */
    s_stop_seq = (esp_random() & 0x00FFFFFFU) + 1U;
    copy_str(s_m.role, sizeof(s_m.role), "等待主控台");
    copy_str(s_m.spec, sizeof(s_m.spec), "USB 或 Wi-Fi 雙模就緒");
    copy_str(s_m.key, sizeof(s_m.key), "—");
    copy_str(s_m.skill, sizeof(s_m.skill), "等待主控台");
    copy_str(s_m.scene, sizeof(s_m.scene), "solo");
    copy_str(s_m.m1, sizeof(s_m.m1), "秒傷 —");
    copy_str(s_m.m2, sizeof(s_m.m2), "總傷 —");
    copy_str(s_m.m3, sizeof(s_m.m3), "爆擊 —");
    copy_str(s_m.m4, sizeof(s_m.m4), "斷法 —");
    copy_str(s_m.fish_state, sizeof(s_m.fish_state), "待命中");
    s_m.fish_thr = 60;
    s_kb_msg_col = COL_CYAN;
    load_ui_nvs();
    cyd_audio_init();
    cyd_audio_set(s_sound, s_volume);
    s_dirty = true;
}

/* 喚醒螢幕；只有真的從屏保／待機／暗屏／關屏醒來時才要求整頁重繪 */
static void wake_from_screensaver(void)
{
    bool was_hidden = cyd_screensaver_is_active() || cyd_display_is_dimmed_or_sleeping() ||
                      s_ui_mode == UI_MODE_STANDBY;
    if (cyd_screensaver_is_active()) {
        cyd_screensaver_stop();
    }
    if (s_ui_mode == UI_MODE_STANDBY) {
        s_ui_mode = UI_MODE_MAIN;
    }
    s_manual_screensaver = false;
    cyd_display_notify_activity();
    if (was_hidden) {
        s_dirty = true;
    }
}

/* ---------------- 急停送達確認 ---------------- */

static void mark_stop_buttons(void)
{
    if (!screen_shows_main()) return;
    if (s_tab == TAB_COMBAT) mark_dirty(4, 158, 112, 36);
    else if (s_tab == TAB_FISH) mark_dirty(4, 158, 100, 36);
}

static void set_stop_ui(stop_ui_t st, const char *name, int64_t hold_us)
{
    s_stop_ui = st;
    copy_str(s_stop_ui_name, sizeof(s_stop_ui_name), name);
    s_stop_ui_until_us = (hold_us > 0) ? (esp_timer_get_time() + hold_us) : 0;
    mark_stop_buttons();
}

/* 送出需確認的停止類指令（急停／停釣），未收到 ack 前由 cyd_ui_tick 自動重送 */
static void send_stop_with_ack(const char *name)
{
    s_stop.pending = true;
    copy_str(s_stop.name, sizeof(s_stop.name), name);
    s_stop.seq = s_stop_seq++;
    if (s_stop_seq == 0) s_stop_seq = 1;
    s_stop.tries = 1;
    s_stop.next_us = esp_timer_get_time() + STOP_RETRY_US;
    cyd_comm_send_event_seq(s_stop.name, NULL, s_stop.seq);
    set_stop_ui(STOP_UI_SENDING, name, 0);
}

static void stop_retry_tick(int64_t now)
{
    if (s_stop.pending && now >= s_stop.next_us) {
        if (s_stop.tries >= STOP_MAX_TRIES) {
            s_stop.pending = false;
            set_stop_ui(STOP_UI_FAIL, s_stop.name, 5000000LL);
            cyd_audio_play(CYD_SND_FAIL);
        } else {
            s_stop.tries++;
            s_stop.next_us = now + STOP_RETRY_US;
            cyd_comm_send_event_seq(s_stop.name, NULL, s_stop.seq);
        }
    }
    if (s_stop_ui != STOP_UI_NONE && s_stop_ui != STOP_UI_SENDING &&
        s_stop_ui_until_us > 0 && now >= s_stop_ui_until_us) {
        s_stop_ui = STOP_UI_NONE;
        mark_stop_buttons();
    }
}

/* ---------------- 指令接收 ---------------- */

/* 由通訊執行緒（UDP／USB）呼叫：只複製字串排入佇列，實際處理一律交給 UI 任務 */
void cyd_ui_on_json(const char *json_str, bool from_usb)
{
    if (!s_rx_q || !json_str) return;
    size_t n = strlen(json_str);
    if (n == 0 || n > UI_RX_MAX_LEN) return;
    ui_rx_msg_t msg = { .json = malloc(n + 1), .from_usb = from_usb };
    if (!msg.json) return;
    memcpy(msg.json, json_str, n + 1);
    if (xQueueSend(s_rx_q, &msg, 0) != pdTRUE) {
        free(msg.json); /* 佇列滿（例如正在觸控校正）時丟棄，下一筆狀態會補上 */
        s_q_drops++;
    }
}

/* 資訊格幾何（單欄／雙欄自動切換） */
static int tiles_area_bottom(void)
{
    return s_show_scene_btn ? 154 : 194;
}

static void tile_rect(int i, int n, int *ox, int *oy, int *ow, int *oh)
{
    const int ax = 120, aw = 196, ay = 38, gap = 3;
    const int ah = tiles_area_bottom() - ay;
    int rows_cap = (ah + gap) / (24 + gap);           /* 每格至少 24px 高 */
    int cols = (n <= rows_cap) ? 1 : 2;
    int rows = (n + cols - 1) / cols;
    if (rows < 1) rows = 1;
    int th = (ah - (rows - 1) * gap) / rows;
    if (th > 40) th = 40;
    int tw = (cols == 1) ? aw : (aw - 4) / 2;
    int c = (cols == 1) ? 0 : (i % 2);
    int r = (cols == 1) ? i : (i / 2);
    *ox = ax + c * (tw + 4);
    *oy = ay + r * (th + gap);
    *ow = tw;
    *oh = th;
}

static void handle_tiles_cmd(const cJSON *root)
{
    info_tile_t nt[CYD_MAX_TILES];
    memset(nt, 0, sizeof(nt));
    int n = 0;
    const cJSON *arr = cJSON_GetObjectItemCaseSensitive(root, "t");
    const cJSON *it = NULL;
    if (cJSON_IsArray(arr)) {
        cJSON_ArrayForEach(it, arr) {
            if (n >= CYD_MAX_TILES) break;
            if (!cJSON_IsArray(it)) continue;
            const cJSON *l = cJSON_GetArrayItem(it, 0);
            const cJSON *v = cJSON_GetArrayItem(it, 1);
            const cJSON *c = cJSON_GetArrayItem(it, 2);
            if (cJSON_IsString(l) && l->valuestring) copy_str(nt[n].label, sizeof(nt[n].label), l->valuestring);
            if (cJSON_IsString(v) && v->valuestring) copy_str(nt[n].value, sizeof(nt[n].value), v->valuestring);
            nt[n].color = (cJSON_IsString(c) && c->valuestring && c->valuestring[0]) ? c->valuestring[0] : 'w';
            n++;
        }
    }
    const cJSON *sb = cJSON_GetObjectItemCaseSensitive(root, "sb");
    bool show_sb = cJSON_IsBool(sb) ? cJSON_IsTrue(sb) : true;

    bool layout_changed = !s_tiles_valid || n != s_tile_n || show_sb != s_show_scene_btn;
    for (int i = 0; !layout_changed && i < n; i++) {
        if (strcmp(nt[i].label, s_tiles[i].label) != 0) layout_changed = true;
    }
    bool visible = screen_shows_main() && s_tab == TAB_COMBAT;
    if (layout_changed) {
        memcpy(s_tiles, nt, sizeof(nt));
        s_tile_n = n;
        s_show_scene_btn = show_sb;
        s_tiles_valid = true;
        s_tiles_save_due_us = esp_timer_get_time() + 3000000LL;
        if (visible) s_dirty = true;
        return;
    }
    for (int i = 0; i < n; i++) {
        if (memcmp(&nt[i], &s_tiles[i], sizeof(info_tile_t)) != 0) {
            s_tiles[i] = nt[i];
            if (visible) {
                int x, y, w, h;
                tile_rect(i, n, &x, &y, &w, &h);
                mark_dirty(x, y, w, h);
            }
        }
    }
}

static void handle_state_cmd(const cJSON *root)
{
    hud_model_t prev = s_m;
    copy_json_str(root, "role", s_m.role, sizeof(s_m.role));
    copy_json_str(root, "spec", s_m.spec, sizeof(s_m.spec));
    copy_json_str(root, "key", s_m.key, sizeof(s_m.key));
    copy_json_str(root, "skill", s_m.skill, sizeof(s_m.skill));
    copy_json_str(root, "scene", s_m.scene, sizeof(s_m.scene));
    copy_json_str(root, "kh", s_m.kh, sizeof(s_m.kh));

    const cJSON *it;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "run")) && cJSON_IsBool(it)) s_m.running = cJSON_IsTrue(it);
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "dry")) && cJSON_IsBool(it)) s_m.dry_run = cJSON_IsTrue(it);
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "aoe")) && cJSON_IsBool(it)) s_m.aoe = cJSON_IsTrue(it);
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "hb")) && cJSON_IsNumber(it)) s_m.hb_state = (uint8_t)it->valueint;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "id_ok")) && cJSON_IsNumber(it)) s_m.id_state = (uint8_t)it->valueint;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "fg_ok")) && cJSON_IsNumber(it)) s_m.fg_state = (uint8_t)it->valueint;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "apm")) && cJSON_IsNumber(it)) s_m.apm = (uint16_t)it->valueint;

    /* 安全警示音：身分不符／插件心跳失聯的「剛發生」那一刻響一次 */
    if ((s_m.id_state == 2 && prev.id_state != 2) || (s_m.hb_state == 3 && prev.hb_state != 3)) {
        cyd_audio_play(CYD_SND_ALERT);
    }

    bool active_combat = s_m.running || (strcmp(prev.key, s_m.key) != 0 && strcmp(s_m.key, "—") != 0);
    if (active_combat) {
        wake_from_screensaver();
    }
    if (s_m.running && s_report_pop_until_us > 0 && strcmp(s_m.key, "—") != 0) {
        s_report_pop_until_us = 0;
        if (s_tab != TAB_COMBAT) {
            s_tab = TAB_COMBAT;
            s_dirty = true;
        }
    }
    if (!screen_shows_main()) return;

    /* 局部重繪：只標記「目前畫面看得到、且真的變了」的區塊 */
    if (strcmp(prev.role, s_m.role) != 0 || strcmp(prev.spec, s_m.spec) != 0 || prev.aoe != s_m.aoe) {
        mark_dirty(0, 0, CYD_SCREEN_W, TOP_H);
    }
    if (s_tab != TAB_COMBAT) return;
    if (strcmp(prev.key, s_m.key) != 0 || strcmp(prev.skill, s_m.skill) != 0 ||
        strcmp(prev.kh, s_m.kh) != 0 || prev.running != s_m.running ||
        prev.dry_run != s_m.dry_run || prev.apm != s_m.apm) {
        mark_dirty(4, 38, 112, 116);
    }
    bool tiles_on = s_tiles_valid && s_tile_n > 0;
    if (!tiles_on && (prev.hb_state != s_m.hb_state || prev.id_state != s_m.id_state ||
                      prev.fg_state != s_m.fg_state)) {
        mark_dirty(120, 38, 196, 52);
    }
    if (s_show_scene_btn && strcmp(prev.scene, s_m.scene) != 0) {
        mark_dirty(120, 158, 196, 36);
    }
}

static void handle_report_cmd(const cJSON *root)
{
    wake_from_screensaver();
    s_ui_mode = UI_MODE_MAIN;
    copy_json_str(root, "m1", s_m.m1, sizeof(s_m.m1));
    copy_json_str(root, "m2", s_m.m2, sizeof(s_m.m2));
    copy_json_str(root, "m3", s_m.m3, sizeof(s_m.m3));
    copy_json_str(root, "m4", s_m.m4, sizeof(s_m.m4));
    for (int i = 0; i < 4; i++) {
        char kn[4], kd[4], kp[4];
        snprintf(kn, sizeof(kn), "s%d", i + 1);
        snprintf(kd, sizeof(kd), "d%d", i + 1);
        snprintf(kp, sizeof(kp), "p%d", i + 1);
        s_m.s_name[i][0] = '\0';
        s_m.s_dmg[i][0] = '\0';
        s_m.s_pct[i] = 0;
        copy_json_str(root, kn, s_m.s_name[i], sizeof(s_m.s_name[i]));
        copy_json_str(root, kd, s_m.s_dmg[i], sizeof(s_m.s_dmg[i]));
        const cJSON *pit = cJSON_GetObjectItemCaseSensitive(root, kp);
        if (cJSON_IsNumber(pit)) {
            int pv = pit->valueint;
            if (pv < 0) pv = 0;
            if (pv > 100) pv = 100;
            s_m.s_pct[i] = (uint8_t)pv;
        }
    }

    /* 推入戰報歷史（最多 5 場，最新在前） */
    if (s_hist_n < CYD_REPORT_HIST) s_hist_n++;
    memmove(&s_hist[1], &s_hist[0], sizeof(report_t) * (CYD_REPORT_HIST - 1));
    report_t *r = &s_hist[0];
    memset(r, 0, sizeof(*r));
    copy_str(r->m[0], sizeof(r->m[0]), s_m.m1);
    copy_str(r->m[1], sizeof(r->m[1]), s_m.m2);
    copy_str(r->m[2], sizeof(r->m[2]), s_m.m3);
    copy_str(r->m[3], sizeof(r->m[3]), s_m.m4);
    for (int i = 0; i < 4; i++) {
        copy_str(r->s_name[i], sizeof(r->s_name[i]), s_m.s_name[i]);
        copy_str(r->s_dmg[i], sizeof(r->s_dmg[i]), s_m.s_dmg[i]);
        r->s_pct[i] = s_m.s_pct[i];
    }
    if (s_time_valid) {
        uint32_t t = tod_now();
        unsigned hh = (unsigned)((t / 3600U) % 24U), mm = (unsigned)((t / 60U) % 60U);
        r->when[0] = (char)('0' + hh / 10U);
        r->when[1] = (char)('0' + hh % 10U);
        r->when[2] = ':';
        r->when[3] = (char)('0' + mm / 10U);
        r->when[4] = (char)('0' + mm % 10U);
        r->when[5] = 0;
    } else {
        copy_str(r->when, sizeof(r->when), "--:--");
    }
    s_rep_idx = 1;

    const cJSON *pop = cJSON_GetObjectItemCaseSensitive(root, "pop");
    const cJSON *dur = cJSON_GetObjectItemCaseSensitive(root, "dur_s");
    int dur_s = (cJSON_IsNumber(dur) && dur->valueint > 0) ? dur->valueint : 6;
    if (cJSON_IsBool(pop) && cJSON_IsTrue(pop) && s_tab == TAB_COMBAT) {
        s_prev_tab_before_pop = s_tab;
        s_tab = TAB_REPORT;
        s_report_pop_until_us = esp_timer_get_time() + (int64_t)dur_s * 1000000LL;
    }
    s_dirty = true;
}

static void handle_fish_cmd(const cJSON *root)
{
    hud_model_t prev = s_m;
    const cJSON *it;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "armed")) && cJSON_IsBool(it)) s_m.fish_armed = cJSON_IsTrue(it);
    copy_json_str(root, "st", s_m.fish_state, sizeof(s_m.fish_state));
    copy_json_str(root, "rate", s_m.fish_rate, sizeof(s_m.fish_rate));
    copy_json_str(root, "loot", s_m.fish_loot, sizeof(s_m.fish_loot));
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "lvl")) && cJSON_IsNumber(it)) s_m.fish_lvl = (uint16_t)it->valueint;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "pk")) && cJSON_IsNumber(it)) s_m.fish_pk = (uint16_t)it->valueint;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "thr")) && cJSON_IsNumber(it)) s_m.fish_thr = (uint16_t)it->valueint;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "casts")) && cJSON_IsNumber(it)) s_m.fish_casts = (uint16_t)it->valueint;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "catches")) && cJSON_IsNumber(it)) s_m.fish_catches = (uint16_t)it->valueint;

    if (s_m.fish_armed && !prev.fish_armed) {
        s_fish_run_start_us = esp_timer_get_time();
        s_fish_run_catch0 = s_m.fish_catches;
    }
    if (s_m.fish_catches > prev.fish_catches) {
        cyd_audio_play(CYD_SND_CATCH);
    }
    if (s_m.fish_loot[0] && strcmp(prev.fish_loot, s_m.fish_loot) != 0) {
        if (s_loot_n < CYD_LOOT_HIST) s_loot_n++;
        memmove(&s_loot_hist[1], &s_loot_hist[0], sizeof(s_loot_hist[0]) * (CYD_LOOT_HIST - 1));
        copy_str(s_loot_hist[0], sizeof(s_loot_hist[0]), s_m.fish_loot);
    }
    if (s_m.fish_armed) {
        wake_from_screensaver();
        if (s_tab == TAB_COMBAT && !s_m.running) {
            s_tab = TAB_FISH;
            s_dirty = true;
        }
    }
    /* 釣魚欄位只在釣魚分頁可見，其他分頁收到水花更新不重繪 */
    if (screen_shows_main() && s_tab == TAB_FISH && memcmp(&prev, &s_m, sizeof(hud_model_t)) != 0) {
        mark_dirty(0, CONTENT_Y, CYD_SCREEN_W, 158 - CONTENT_Y);
    }
}

static void handle_cd_cmd(const cJSON *root)
{
    const cJSON *arr = cJSON_GetObjectItemCaseSensitive(root, "l");
    cd_item_t nc[CYD_MAX_CD];
    memset(nc, 0, sizeof(nc));
    int n = 0;
    const cJSON *it = NULL;
    if (cJSON_IsArray(arr)) {
        cJSON_ArrayForEach(it, arr) {
            if (n >= CYD_MAX_CD) break;
            if (!cJSON_IsArray(it)) continue;
            const cJSON *l = cJSON_GetArrayItem(it, 0);
            const cJSON *r = cJSON_GetArrayItem(it, 1);
            const cJSON *e = cJSON_GetArrayItem(it, 2);
            const cJSON *t = cJSON_GetArrayItem(it, 3);
            if (cJSON_IsString(l) && l->valuestring) copy_str(nc[n].label, sizeof(nc[n].label), l->valuestring);
            nc[n].ready = cJSON_IsTrue(r) || (cJSON_IsNumber(r) && r->valueint != 0);
            nc[n].elapsed_ds = cJSON_IsNumber(e) ? (uint16_t)e->valueint : 0;
            nc[n].est_ds = cJSON_IsNumber(t) ? (uint16_t)t->valueint : 0;
            n++;
        }
    }
    bool changed = (n != s_cd_n) || memcmp(nc, s_cd, sizeof(nc)) != 0;
    memcpy(s_cd, nc, sizeof(nc));
    s_cd_n = n;
    s_cd_rx_us = esp_timer_get_time();
    if (changed && screen_shows_main() && s_tab == TAB_CD) mark_content();
}

static void handle_party_cmd(const cJSON *root)
{
    const cJSON *en = cJSON_GetObjectItemCaseSensitive(root, "en");
    const cJSON *arr = cJSON_GetObjectItemCaseSensitive(root, "p");
    bool new_en = cJSON_IsTrue(en);
    uint8_t hp[5] = {0}, st[5] = {1, 1, 1, 1, 1};
    int i = 0;
    const cJSON *it = NULL;
    if (cJSON_IsArray(arr)) {
        cJSON_ArrayForEach(it, arr) {
            if (i >= 5) break;
            if (cJSON_IsArray(it)) {
                const cJSON *h = cJSON_GetArrayItem(it, 0);
                const cJSON *s = cJSON_GetArrayItem(it, 1);
                int hv = cJSON_IsNumber(h) ? h->valueint : 0;
                hp[i] = (uint8_t)(hv < 0 ? 0 : (hv > 100 ? 100 : hv));
                st[i] = cJSON_IsNumber(s) ? (uint8_t)s->valueint : 1;
            }
            i++;
        }
    }
    bool changed = !s_party_valid || new_en != s_party_en ||
                   memcmp(hp, s_party_hp, 5) != 0 || memcmp(st, s_party_st, 5) != 0;
    s_party_en = new_en;
    memcpy(s_party_hp, hp, 5);
    memcpy(s_party_st, st, 5);
    s_party_valid = true;
    if (changed && screen_shows_main() && s_tab == TAB_PARTY) mark_content();
}

static void handle_curve_cmd(const cJSON *root)
{
    const cJSON *arr = cJSON_GetObjectItemCaseSensitive(root, "v");
    uint16_t v[CYD_CURVE_N] = {0};
    int n = 0;
    const cJSON *it = NULL;
    if (cJSON_IsArray(arr)) {
        cJSON_ArrayForEach(it, arr) {
            if (n >= CYD_CURVE_N) break;
            int x = cJSON_IsNumber(it) ? it->valueint : 0;
            v[n++] = (uint16_t)(x < 0 ? 0 : (x > 65535 ? 65535 : x));
        }
    }
    copy_json_str(root, "unit", s_curve_unit, sizeof(s_curve_unit));
    bool changed = n != s_curve_n || memcmp(v, s_curve, sizeof(v)) != 0;
    memcpy(s_curve, v, sizeof(v));
    s_curve_n = n;
    if (changed && screen_shows_main() && s_tab == TAB_REPORT && s_rep_idx == 0) mark_content();
}

static void handle_profiles_cmd(const cJSON *root)
{
    const cJSON *arr = cJSON_GetObjectItemCaseSensitive(root, "l");
    int n = 0;
    const cJSON *it = NULL;
    if (cJSON_IsArray(arr)) {
        cJSON_ArrayForEach(it, arr) {
            if (n >= CYD_MAX_PROFILES) break;
            if (cJSON_IsString(it) && it->valuestring) {
                copy_str(s_prof[n], sizeof(s_prof[n]), it->valuestring);
                n++;
            }
        }
    }
    s_prof_n = n;
    copy_json_str(root, "cur", s_prof_cur, sizeof(s_prof_cur));
    if (s_ui_mode == UI_MODE_PROFILE) s_dirty = true;
}

static void handle_cfg_cmd(const cJSON *root)
{
    uint8_t ss = s_ss_mode, vol = s_volume;
    bool lp = s_longpress, snd = s_sound;
    const cJSON *it;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "ss")) && cJSON_IsNumber(it) &&
        it->valueint >= 0 && it->valueint <= SS_OFF) ss = (uint8_t)it->valueint;
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "lp")) && cJSON_IsBool(it)) lp = cJSON_IsTrue(it);
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "snd")) && cJSON_IsBool(it)) snd = cJSON_IsTrue(it);
    if ((it = cJSON_GetObjectItemCaseSensitive(root, "vol")) && cJSON_IsNumber(it) &&
        it->valueint >= 0 && it->valueint <= 100) vol = (uint8_t)it->valueint;
    if (ss != s_ss_mode || lp != s_longpress || snd != s_sound || vol != s_volume) {
        bool snd_on = snd && !s_sound;
        s_ss_mode = ss;
        s_longpress = lp;
        s_sound = snd;
        s_volume = vol;
        cyd_audio_set(s_sound, s_volume);
        save_cfg_nvs();
        if (snd_on) cyd_audio_play(CYD_SND_CLICK);
        if (screen_shows_main() && s_tab == TAB_COMBAT) mark_dirty(4, 38, 112, 116);
    }
}

static void handle_time_cmd(const cJSON *root)
{
    const cJSON *sod = cJSON_GetObjectItemCaseSensitive(root, "sod");
    if (cJSON_IsNumber(sod) && sod->valuedouble >= 0 && sod->valuedouble < 86400) {
        s_tod_base = (uint32_t)sod->valuedouble;
        s_tod_rx_us = esp_timer_get_time();
        if (!s_time_valid && s_ui_mode == UI_MODE_STANDBY) s_dirty = true;
        s_time_valid = true;
    }
    char old_date[24];
    copy_str(old_date, sizeof(old_date), s_date_str);
    copy_json_str(root, "date", s_date_str, sizeof(s_date_str));
    if (strcmp(old_date, s_date_str) != 0 && s_ui_mode == UI_MODE_STANDBY) s_dirty = true;
}

static void process_json(const char *json_str, bool from_usb)
{
    cJSON *root = cJSON_Parse(json_str);
    if (!root) return;

    /* 任何合法 JSON 都視為 PC 主控台仍在線（UDP 已在通訊層驗證過配對碼） */
    s_last_pc_rx_us = esp_timer_get_time();

    const cJSON *cmd_it = cJSON_GetObjectItemCaseSensitive(root, "cmd");
    const char *cmd = (cJSON_IsString(cmd_it) && cmd_it->valuestring) ? cmd_it->valuestring : "";

    if (strcmp(cmd, "ack") == 0) {
        const cJSON *seq_it = cJSON_GetObjectItemCaseSensitive(root, "seq");
        if (s_stop.pending && cJSON_IsNumber(seq_it) && (uint32_t)seq_it->valuedouble == s_stop.seq) {
            s_stop.pending = false;
            set_stop_ui(STOP_UI_OK, s_stop.name, 3000000LL);
            cyd_audio_play(CYD_SND_OK);
        }
    } else if (strcmp(cmd, "touch_cal") == 0) {
        wake_from_screensaver();
        s_need_touch_cal = true;
    } else if (strcmp(cmd, "screensaver") == 0) {
        cyd_display_notify_activity();
        s_ui_mode = UI_MODE_MAIN;
        s_manual_screensaver = true;
        cyd_screensaver_start();
    } else if (strcmp(cmd, "power") == 0) {
        const cJSON *d = cJSON_GetObjectItemCaseSensitive(root, "dim_s");
        const cJSON *sl = cJSON_GetObjectItemCaseSensitive(root, "sleep_s");
        if (cJSON_IsNumber(d) && d->valueint >= 0) s_dim_sec = (uint32_t)d->valueint;
        if (cJSON_IsNumber(sl) && sl->valueint >= 0) s_sleep_sec = (uint32_t)sl->valueint;
    } else if (strcmp(cmd, "wifi_set") == 0) {
        /* 安全：Wi-Fi 帳密只接受 USB 有線寫入，區網 UDP 封包一律忽略 */
        if (from_usb) {
            wake_from_screensaver();
            char ssid[33] = {0}, pass[65] = {0}, err[64] = {0};
            copy_json_str(root, "ssid", ssid, sizeof(ssid));
            copy_json_str(root, "pass", pass, sizeof(pass));
            bool ok = cyd_comm_set_wifi(ssid, pass, err, sizeof(err));
            cyd_comm_send_event("wifi_ack", ok ? "ok" : err);
            s_dirty = true;
        }
    } else if (strcmp(cmd, "wifi_clear") == 0) {
        if (from_usb) {
            cyd_comm_clear_wifi();
            cyd_comm_send_event("wifi_ack", "cleared");
            s_dirty = true;
        }
    } else if (strcmp(cmd, "tiles") == 0) {
        handle_tiles_cmd(root);
    } else if (strcmp(cmd, "cd") == 0) {
        handle_cd_cmd(root);
    } else if (strcmp(cmd, "party") == 0) {
        handle_party_cmd(root);
    } else if (strcmp(cmd, "curve") == 0) {
        handle_curve_cmd(root);
    } else if (strcmp(cmd, "profiles") == 0) {
        handle_profiles_cmd(root);
    } else if (strcmp(cmd, "cfg") == 0) {
        handle_cfg_cmd(root);
    } else if (strcmp(cmd, "time") == 0) {
        handle_time_cmd(root);
    } else if (strcmp(cmd, "orient") == 0) {
        wake_from_screensaver();
        const cJSON *ul = cJSON_GetObjectItemCaseSensitive(root, "usb_left");
        bool next_left = cJSON_IsBool(ul) ? cJSON_IsTrue(ul) : !cyd_display_is_usb_left();
        cyd_display_set_usb_left(next_left, true);
        s_dirty = true;
    } else if (strcmp(cmd, "gamma") == 0) {
        const cJSON *m = cJSON_GetObjectItemCaseSensitive(root, "mode");
        if (cJSON_IsNumber(m) && m->valueint >= 0 && m->valueint < CYD_GAMMA_MODES &&
            m->valueint != cyd_display_get_gamma()) {
            wake_from_screensaver();
            cyd_display_set_gamma((uint8_t)m->valueint, true);
            s_dirty = true;
        }
    } else if (strcmp(cmd, "bright") == 0) {
        const cJSON *p = cJSON_GetObjectItemCaseSensitive(root, "pct");
        if (cJSON_IsNumber(p)) {
            wake_from_screensaver();
            cyd_display_set_brightness((uint8_t)p->valueint, true);
            if (screen_shows_main() && s_tab == TAB_SYS) s_dirty = true;
        }
    } else if (strcmp(cmd, "state") == 0) {
        handle_state_cmd(root);
    } else if (strcmp(cmd, "report") == 0) {
        handle_report_cmd(root);
    } else if (strcmp(cmd, "fish") == 0) {
        handle_fish_cmd(root);
    }

    cJSON_Delete(root);
}

static void drain_rx_queue(void)
{
    if (!s_rx_q) return;
    ui_rx_msg_t msg;
    while (xQueueReceive(s_rx_q, &msg, 0) == pdTRUE) {
        process_json(msg.json, msg.from_usb);
        free(msg.json);
    }
}

/* 連線狀態簽章（頂部燈號用），任何分頁只要它變了就重繪頂部列 */
static uint8_t link_signature(const cyd_comm_status_t *cs)
{
    return (uint8_t)((cs->usb_active ? 1 : 0) | (cs->udp_active ? 2 : 0) |
                     (cs->wifi_connected ? 4 : 0) | (cs->ap_mode ? 8 : 0) |
                     (s_link_lost ? 16 : 0));
}

static void link_watchdog_tick(int64_t now)
{
    bool lost = (s_last_pc_rx_us > 0) && ((now - s_last_pc_rx_us) > PC_LINK_TIMEOUT_US);
    if (lost != s_link_lost) {
        s_link_lost = lost;
        if (lost && (s_m.running || s_m.fish_armed)) {
            wake_from_screensaver(); /* 戰鬥／釣魚中失聯：立刻亮屏警示 */
            cyd_audio_play(CYD_SND_LINK_LOST);
        }
        s_dirty = true;
    }
    /* 失聯超過 60 秒：主控台已關閉或當機，不可能還在戰鬥／釣魚，清掉旗標讓紅燈熄滅、可進入待機 */
    if (lost && (s_m.running || s_m.fish_armed) && (now - s_last_pc_rx_us) > PC_LINK_STALE_US) {
        s_m.running = false;
        s_m.fish_armed = false;
        s_hold.active = false;
        copy_str(s_m.key, sizeof(s_m.key), "—");
        copy_str(s_m.skill, sizeof(s_m.skill), "主控台已離線");
        s_m.kh[0] = '\0';
        s_dirty = true;
    }
}

/* ---------------- 共用元件渲染 ---------------- */

static void draw_top_bar_band(uint16_t *band, int y0, const hud_model_t *m, const cyd_comm_status_t *cs)
{
    uint16_t hdr_bg = m->aoe ? COL_BG_AOE : COL_BG_HEADER;
    cyd_band_fill_rect(band, y0, 0, 0, 320, TOP_H, hdr_bg);
    cyd_band_fill_rect(band, y0, 0, TOP_H - 1, 320, 1, COL_BORDER);

    bool linked = !s_link_lost && (cs->usb_active || cs->udp_active);
    uint16_t dot_c = s_link_lost ? COL_RED
                   : (linked ? COL_GREEN : (cs->wifi_connected ? COL_CYAN : COL_GOLD));
    cyd_band_fill_rect(band, y0, 7, 12, 8, 8, dot_c);

    char title[128];
    const char *link_tag = s_link_lost ? "[失聯]"
                         : (cs->usb_active ? "[USB]" : (cs->udp_active ? "[WiFi]" : ""));
    snprintf(title, sizeof(title), "%s · %s %s%s", m->role, m->spec, link_tag, s_prof_n > 0 ? " ▾" : "");
    txt(band, y0, 20, 9, title, COL_WHITE, 190);

    uint16_t pill_bg = m->aoe ? COL_ORANGE : COL_ACCENT;
    cyd_band_draw_card(band, y0, 214, 4, 102, 26, pill_bg, COL_WHITE);
    txt_box(band, y0, 214, 4, 102, 26, m->aoe ? "★ 群怪AoE" : "● 單體ST", COL_WHITE);
}

static void draw_bottom_tabs_band(uint16_t *band, int y0, cyd_tab_t active)
{
    static const char *labels[TAB_COUNT] = { "實戰", "冷卻", "隊伍", "戰報", "釣魚", "系統" };
    cyd_band_fill_rect(band, y0, 0, TAB_Y, 320, 42, COL_BG_TAB);
    cyd_band_fill_rect(band, y0, 0, TAB_Y, 320, 1, COL_BORDER);

    for (int i = 0; i < TAB_COUNT; i++) {
        int bx = (i * 320) / TAB_COUNT;
        int bw = ((i + 1) * 320) / TAB_COUNT - bx;
        bool sel = ((int)active == i);
        uint16_t bg = sel ? COL_BG_BTN : COL_BG_TAB;
        uint16_t fg = sel ? COL_WHITE : COL_MUTED;
        cyd_band_fill_rect(band, y0, bx + 1, TAB_Y + 1, bw - 2, 40, bg);
        if (sel) {
            cyd_band_fill_rect(band, y0, bx + 6, TAB_Y + 1, bw - 12, 3, COL_CYAN);
        }
        if (i > 0) {
            cyd_band_fill_rect(band, y0, bx, TAB_Y + 6, 1, 30, COL_BORDER);
        }
        cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, bx, TAB_Y + 3, bw, 38, labels[i], fg, false);
    }
}

/* 依急停送達狀態決定停止按鈕的底色與文字 */
static void draw_stop_button_band(uint16_t *band, int y0, int x, int y, int w, int h,
                                  const char *event_name, const char *idle_txt,
                                  const char *ok_txt)
{
    uint16_t bg = COL_RED;
    const char *t = idle_txt;
    if (s_stop_ui != STOP_UI_NONE && strcmp(s_stop_ui_name, event_name) == 0) {
        switch (s_stop_ui) {
            case STOP_UI_SENDING: bg = COL_ORANGE; t = "… 送出中"; break;
            case STOP_UI_OK:      bg = COL_GREEN;  t = ok_txt;     break;
            case STOP_UI_FAIL:    bg = COL_RED;    t = "⚠ 未確認!再按"; break;
            default: break;
        }
    }
    cyd_band_draw_card(band, y0, x, y, w, h, bg, COL_WHITE);
    txt_box(band, y0, x, y, w, h, t, COL_WHITE);
}

static void draw_page_header_band(uint16_t *band, int y0, const char *title, bool back_btn)
{
    cyd_band_fill_rect(band, y0, 0, 0, 320, 32, COL_BG_HEADER);
    cyd_band_fill_rect(band, y0, 0, 31, 320, 1, COL_BORDER);
    txt(band, y0, 10, 8, title, COL_WHITE, 220);
    if (back_btn) {
        cyd_band_draw_card(band, y0, 250, 4, 64, 24, COL_BG_BTN, COL_BORDER);
        txt_box(band, y0, 250, 4, 64, 24, "返回", COL_WHITE);
    }
}

static uint16_t tile_color(char c)
{
    switch (c) {
        case 'g': return COL_GREEN;
        case 'r': return COL_RED;
        case 'y': return COL_GOLD;
        case 'o': return COL_ORANGE;
        case 'c': return COL_CYAN;
        case 'p': return COL_PINK;
        case 'm': return COL_MUTED;
        default:  return COL_WHITE;
    }
}

/* ---------------- 實戰分頁 ---------------- */

static void draw_info_tiles_band(uint16_t *band, int y0)
{
    for (int i = 0; i < s_tile_n; i++) {
        int tx, ty, tw, th;
        tile_rect(i, s_tile_n, &tx, &ty, &tw, &th);
        if (ty > y0 + CYD_BAND_H || ty + th < y0) continue;
        const info_tile_t *t = &s_tiles[i];
        uint16_t vc = tile_color(t->color);
        cyd_band_draw_card(band, y0, tx, ty, tw, th, COL_BG_CARD,
                           (t->color == 'r') ? COL_RED : COL_BORDER);
        int text_y = ty + (th - 16) / 2;
        int vx = tx + 6;
        if (t->label[0]) {
            vx = txt(band, y0, tx + 6, text_y, t->label, COL_MUTED, tw / 2) + 5;
        }
        int vmax = tx + tw - 4 - vx;
        if (vmax > 8) {
            txt(band, y0, vx, text_y, t->value, vc, vmax);
        }
    }
}

static void draw_default_status_cards_band(uint16_t *band, int y0, const hud_model_t *m)
{
    cyd_band_draw_card(band, y0, 120, 38, 196, 52, COL_BG_CARD, COL_BORDER);
    const char *hb_s = s_link_lost ? "主控台:失聯!"
                     : ((m->hb_state == 1) ? "心跳:正常" : (m->hb_state == 3 ? "心跳:失聯!" : "心跳:待命"));
    uint16_t hb_c = (s_link_lost || m->hb_state == 3) ? COL_RED
                  : ((m->hb_state == 1) ? COL_GREEN : COL_MUTED);
    const char *id_s = (m->id_state == 1) ? "身分:吻合" : (m->id_state == 2 ? "身分:不符!" : "身分:未開");
    uint16_t id_c = (m->id_state == 1) ? COL_GREEN : (m->id_state == 2 ? COL_RED : COL_MUTED);
    const char *fg_s = (m->fg_state == 1) ? "前景:魔獸中" : (m->fg_state == 2 ? "前景:已暫停送鍵" : "前景守衛:關閉");
    uint16_t fg_c = (m->fg_state == 1) ? COL_CYAN : (m->fg_state == 2 ? COL_GOLD : COL_MUTED);

    txt(band, y0, 127, 44, hb_s, hb_c, 92);
    txt(band, y0, 222, 44, id_s, id_c, 90);
    txt(band, y0, 127, 66, fg_s, fg_c, 182);

    cyd_band_draw_card(band, y0, 120, 94, 196, 58, COL_BG_CARD, COL_BORDER);
    txt(band, y0, 127, 100, m->m1, COL_GREEN, 92);
    txt(band, y0, 222, 100, m->m3, COL_GOLD, 90);
    if (m->s_name[0][0]) {
        char top_sp[96];
        snprintf(top_sp, sizeof(top_sp), "主力：%s %s", m->s_name[0], m->s_dmg[0]);
        txt(band, y0, 127, 124, top_sp, COL_CYAN, 182);
    } else {
        txt(band, y0, 127, 124, "點此查看詳細技能傷害圖 →", COL_MUTED, 182);
    }
}

static void draw_scene_buttons_band(uint16_t *band, int y0, const hud_model_t *m)
{
    static const char *sc_ids[3] = { "solo", "dungeon", "dummy" };
    static const char *sc_lbl[3] = { "單刷", "副本", "木樁" };
    for (int i = 0; i < 3; i++) {
        int sx = 120 + i * 66;
        int sw = (i == 2) ? 64 : 62;
        bool active = (strcmp(m->scene, sc_ids[i]) == 0);
        uint16_t bg = active ? COL_ACCENT : COL_BG_BTN;
        uint16_t bd = active ? COL_CYAN : COL_BORDER;
        cyd_band_draw_card(band, y0, sx, 158, sw, 36, bg, bd);
        txt_box(band, y0, sx, 158, sw, 36, sc_lbl[i], COL_WHITE);
    }
}

static void draw_tab_combat_band(uint16_t *band, int y0, const hud_model_t *m)
{
    uint16_t left_border = s_link_lost ? COL_RED
                         : (m->running ? (m->dry_run ? COL_GOLD : COL_GREEN)
                                       : (s_hold.active ? COL_CYAN : COL_BORDER));
    cyd_band_draw_card(band, y0, 4, 38, 112, 116, COL_BG_CARD, left_border);

    const char *run_txt;
    uint16_t run_col;
    if (s_link_lost) {
        run_txt = "⚠ 主控台失聯";
        run_col = COL_RED;
    } else if (m->running) {
        run_txt = m->dry_run ? "● 模擬中" : "● 戰鬥監控";
        run_col = m->dry_run ? COL_GOLD : COL_GREEN;
    } else if (s_hold.active) {
        run_txt = "按住…啟動中";
        run_col = COL_CYAN;
    } else {
        run_txt = s_longpress ? "▶ 長按啟動" : "▶ 點此啟動";
        run_col = COL_CYAN;
    }
    txt_box(band, y0, 6, 42, 108, 20, run_txt, run_col);

    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 6, 68, 108, 30, m->key, COL_GOLD, true);
    txt_box(band, y0, 6, 102, 108, 22, m->skill, COL_WHITE);

    /* 送鍵歷史（舊→新），沒有資料時顯示 APM */
    if (m->kh[0]) {
        txt_box(band, y0, 6, 126, 108, 18, m->kh, COL_CYAN);
    } else {
        char apm_txt[28];
        snprintf(apm_txt, sizeof(apm_txt), "APM %u", (unsigned)m->apm);
        txt_box(band, y0, 6, 126, 108, 18, apm_txt, COL_MUTED);
    }

    /* 長按進度條 */
    if (s_hold.active) {
        int64_t el = esp_timer_get_time() - s_hold.start_us;
        int w = (int)((104LL * el) / HOLD_START_US);
        if (w > 104) w = 104;
        cyd_band_fill_rect(band, y0, 8, 146, 104, 5, COL_BG_APP);
        cyd_band_fill_rect(band, y0, 8, 146, w, 5, COL_CYAN);
    }

    draw_stop_button_band(band, y0, 4, 158, 112, 36, "emergency_stop", "■ 緊急停止", "✓ 已急停");

    if (s_tiles_valid && s_tile_n > 0) {
        draw_info_tiles_band(band, y0);
    } else {
        draw_default_status_cards_band(band, y0, m);
    }

    if (s_show_scene_btn) {
        draw_scene_buttons_band(band, y0, m);
    }
}

/* ---------------- 冷卻分頁 ---------------- */

static void draw_tab_cd_band(uint16_t *band, int y0)
{
    if (s_cd_n == 0) {
        cyd_band_draw_card(band, y0, 4, 38, 312, 156, COL_BG_CARD, COL_BORDER);
        txt_box(band, y0, 4, 90, 312, 24, "尚無技能監看資料", COL_MUTED);
        txt_box(band, y0, 4, 116, 312, 24, "啟動戰鬥循環後自動顯示各技能就緒狀態", COL_MUTED);
        return;
    }
    int64_t since_ms = (esp_timer_get_time() - s_cd_rx_us) / 1000LL;
    int rows = (s_cd_n + 1) / 2;
    if (rows < 1) rows = 1;
    int th = (156 - (rows - 1) * 4) / rows;
    if (th > 44) th = 44;
    for (int i = 0; i < s_cd_n; i++) {
        int tx = 4 + (i % 2) * 158;
        int ty = 38 + (i / 2) * (th + 4);
        if (ty > y0 + CYD_BAND_H || ty + th < y0) continue;
        const cd_item_t *c = &s_cd[i];
        cyd_band_draw_card(band, y0, tx, ty, 154, th, COL_BG_CARD, c->ready ? COL_GREEN : COL_BORDER);
        txt(band, y0, tx + 6, ty + 4, c->label, c->ready ? COL_WHITE : COL_MUTED, 92);

        char st[24];
        uint16_t sc;
        int bar_w = 0;
        uint16_t bar_c = COL_GOLD;
        if (c->ready) {
            copy_str(st, sizeof(st), "就緒");
            sc = COL_GREEN;
            bar_w = 142;
            bar_c = COL_GREEN;
        } else {
            int64_t el_ms = (int64_t)c->elapsed_ds * 100LL + since_ms;
            if (c->est_ds > 0) {
                int64_t rem = (int64_t)c->est_ds * 100LL - el_ms;
                if (rem > 0) {
                    snprintf(st, sizeof(st), "%ld.%lds", (long)(rem / 1000), (long)((rem % 1000) / 100));
                    sc = COL_GOLD;
                } else {
                    copy_str(st, sizeof(st), "即將就緒");
                    sc = COL_CYAN;
                }
                int64_t p = (142LL * el_ms) / ((int64_t)c->est_ds * 100LL);
                bar_w = (int)(p > 142 ? 142 : p);
            } else {
                snprintf(st, sizeof(st), "冷卻 %lds", (long)(el_ms / 1000));
                sc = COL_MUTED;
            }
        }
        int sw = cyd_font_measure_utf8(st, false);
        txt(band, y0, tx + 150 - sw, ty + 4, st, sc, 70);
        int by = ty + th - 9;
        cyd_band_fill_rect(band, y0, tx + 6, by, 142, 5, COL_BG_APP);
        if (bar_w > 0) cyd_band_fill_rect(band, y0, tx + 6, by, bar_w, 5, bar_c);
    }
}

static bool cd_needs_animation(void)
{
    for (int i = 0; i < s_cd_n; i++) {
        if (!s_cd[i].ready) return true;
    }
    return false;
}

/* ---------------- 隊伍分頁 ---------------- */

static void draw_tab_party_band(uint16_t *band, int y0)
{
    if (!s_party_valid || !s_party_en) {
        cyd_band_draw_card(band, y0, 4, 38, 312, 156, COL_BG_CARD, COL_BORDER);
        txt_box(band, y0, 4, 90, 312, 24, "團隊治療輔助未啟用", COL_MUTED);
        txt_box(band, y0, 4, 116, 312, 24, "在主控台開啟團補後，這裡會顯示 5 人血量", COL_MUTED);
        return;
    }
    for (int i = 0; i < 5; i++) {
        int ry = 38 + i * 31;
        if (ry > y0 + CYD_BAND_H || ry + 28 < y0) continue;
        uint8_t st = s_party_st[i];
        uint8_t hp = s_party_hp[i];
        uint16_t bd = (st == 0 && hp < 35) ? COL_RED : COL_BORDER;
        cyd_band_draw_card(band, y0, 4, ry, 312, 28, COL_BG_CARD, bd);
        char lbl[8];
        snprintf(lbl, sizeof(lbl), "P%d", i + 1);
        txt(band, y0, 12, ry + 6, lbl, COL_MUTED, 30);

        const int bx = 44, bw = 200;
        cyd_band_fill_rect(band, y0, bx, ry + 8, bw, 12, COL_BG_APP);
        char vt[16];
        uint16_t vc;
        if (st == 0) {
            uint16_t c = (hp >= 70) ? COL_GREEN : (hp >= 35 ? COL_GOLD : COL_RED);
            cyd_band_fill_rect(band, y0, bx, ry + 8, (bw * hp) / 100, 12, c);
            snprintf(vt, sizeof(vt), "%u%%", (unsigned)hp);
            vc = c;
        } else if (st == 2) {
            copy_str(vt, sizeof(vt), "死亡");
            vc = COL_RED;
        } else if (st == 3) {
            copy_str(vt, sizeof(vt), "超距");
            vc = COL_MUTED;
        } else {
            copy_str(vt, sizeof(vt), "空位");
            vc = COL_MUTED;
        }
        txt(band, y0, 256, ry + 6, vt, vc, 56);
    }
}

/* ---------------- 戰報分頁（即時曲線＋最近 5 場） ---------------- */

static void draw_curve_band(uint16_t *band, int y0)
{
    cyd_band_draw_card(band, y0, 4, 66, 312, 128, COL_BG_CARD, COL_BORDER);
    if (s_curve_n < 2) {
        txt_box(band, y0, 4, 110, 312, 24, "戰鬥中每 2 秒更新最近 60 秒的送鍵節奏", COL_MUTED);
        return;
    }
    uint16_t vmax = 1, cur = s_curve[s_curve_n - 1];
    for (int i = 0; i < s_curve_n; i++) {
        if (s_curve[i] > vmax) vmax = s_curve[i];
    }
    char hdr[48];
    snprintf(hdr, sizeof(hdr), "目前 %u %s · 最高 %u", (unsigned)cur, s_curve_unit, (unsigned)vmax);
    txt(band, y0, 12, 70, hdr, COL_CYAN, 296);

    const int gx = 12, gy = 92, gw = 296, gh = 96;
    /* 格線 */
    for (int k = 1; k < 4; k++) {
        cyd_band_fill_rect(band, y0, gx, gy + (gh * k) / 4, gw, 1, COL_BG_BTN);
    }
    cyd_band_fill_rect(band, y0, gx, gy + gh, gw, 1, COL_BORDER);
    /* 面積長條：每個取樣一根柱，最新的一根亮色 */
    int n = s_curve_n;
    int step = gw / CYD_CURVE_N;
    int start_x = gx + gw - n * step;
    for (int i = 0; i < n; i++) {
        int h = (int)((uint32_t)gh * s_curve[i] / vmax);
        if (h < 1 && s_curve[i] > 0) h = 1;
        uint16_t c = (i == n - 1) ? COL_CYAN : COL_ACCENT;
        cyd_band_fill_rect(band, y0, start_x + i * step + 1, gy + gh - h, step - 2, h, c);
    }
}

static void draw_report_detail_band(uint16_t *band, int y0, const report_t *r)
{
    const uint16_t mcols[4] = { COL_GREEN, COL_CYAN, COL_GOLD, COL_PINK };
    for (int i = 0; i < 4; i++) {
        int bx = 4 + (i % 2) * 158;
        int by = 66 + (i / 2) * 25;
        cyd_band_draw_card(band, y0, bx, by, 154, 22, COL_BG_CARD, COL_BORDER);
        txt(band, y0, bx + 7, by + 3, r->m[i], mcols[i], 140);
    }
    cyd_band_draw_card(band, y0, 4, 116, 312, 78, COL_BG_CARD, COL_BORDER);
    if (!r->s_name[0][0]) {
        txt_box(band, y0, 4, 140, 312, 24, "這場沒有技能傷害統計", COL_MUTED);
        return;
    }
    for (int i = 0; i < 4; i++) {
        if (!r->s_name[i][0]) break;
        int ry = 119 + i * 18;
        txt(band, y0, 10, ry, r->s_name[i], COL_WHITE, 84);
        cyd_band_fill_rect(band, y0, 98, ry + 4, 144, 10, COL_BG_APP);
        int fill_w = (144 * r->s_pct[i]) / 100;
        if (fill_w < 3 && r->s_pct[i] > 0) fill_w = 3;
        cyd_band_fill_rect(band, y0, 98, ry + 4, fill_w, 10, mcols[i]);
        txt(band, y0, 248, ry, r->s_dmg[i], mcols[i], 64);
    }
}

static void draw_tab_report_band(uint16_t *band, int y0)
{
    int max_idx = s_hist_n;
    if (s_rep_idx > max_idx) s_rep_idx = max_idx;
    if (s_rep_idx < 0) s_rep_idx = 0;

    bool can_older = s_rep_idx < max_idx;
    bool can_newer = s_rep_idx > 0;
    cyd_band_draw_card(band, y0, 4, 38, 44, 24, COL_BG_BTN, can_older ? COL_CYAN : COL_BORDER);
    txt_box(band, y0, 4, 38, 44, 24, "◀", can_older ? COL_WHITE : COL_MUTED);
    cyd_band_draw_card(band, y0, 272, 38, 44, 24, COL_BG_BTN, can_newer ? COL_CYAN : COL_BORDER);
    txt_box(band, y0, 272, 38, 44, 24, "▶", can_newer ? COL_WHITE : COL_MUTED);

    char title[48];
    if (s_rep_idx == 0) {
        snprintf(title, sizeof(title), "即時節奏曲線（%s）", s_curve_unit);
    } else {
        const report_t *r = &s_hist[s_rep_idx - 1];
        snprintf(title, sizeof(title), "%s第 %d 場 · %s", s_rep_idx == 1 ? "最新 " : "", s_rep_idx, r->when);
    }
    txt_box(band, y0, 50, 38, 220, 24, title, COL_WHITE);

    if (s_rep_idx == 0) {
        draw_curve_band(band, y0);
    } else {
        draw_report_detail_band(band, y0, &s_hist[s_rep_idx - 1]);
    }
}

/* ---------------- 釣魚分頁 ---------------- */

static void draw_tab_fish_band(uint16_t *band, int y0, const hud_model_t *m)
{
    cyd_band_draw_card(band, y0, 4, 38, 312, 44, COL_BG_CARD, m->fish_armed ? COL_GREEN : COL_BORDER);
    char hdr[128];
    snprintf(hdr, sizeof(hdr), "狀態：%s   音量 %u / 峰值 %u (門檻 %u)",
             m->fish_state, (unsigned)m->fish_lvl, (unsigned)m->fish_pk, (unsigned)m->fish_thr);
    txt(band, y0, 10, 41, hdr, m->fish_armed ? COL_GREEN : COL_CYAN, 298);

    uint32_t max_v = m->fish_thr > 0 ? (uint32_t)m->fish_thr * 2U : 120U;
    if (m->fish_pk > max_v) max_v = m->fish_pk;
    cyd_band_fill_rect(band, y0, 10, 63, 298, 12, COL_BG_APP);
    int pk_w = (int)((298ULL * m->fish_pk) / max_v);
    int thr_x = 10 + (int)((298ULL * m->fish_thr) / max_v);
    if (pk_w > 298) pk_w = 298;
    cyd_band_fill_rect(band, y0, 10, 63, pk_w, 12, (m->fish_pk >= m->fish_thr) ? COL_GOLD : COL_CYAN);
    if (thr_x >= 10 && thr_x <= 306) {
        cyd_band_fill_rect(band, y0, thr_x, 61, 2, 16, COL_RED);
    }

    cyd_band_draw_card(band, y0, 4, 86, 312, 68, COL_BG_CARD, COL_BORDER);
    char l1[128];
    snprintf(l1, sizeof(l1), "甩竿 %u ｜ 上鉤 %u ｜ 成功率 %s",
             (unsigned)m->fish_casts, (unsigned)m->fish_catches,
             m->fish_rate[0] ? m->fish_rate : "—");
    txt(band, y0, 10, 89, l1, COL_WHITE, 298);

    char l2[96];
    if (m->fish_armed && s_fish_run_start_us > 0) {
        int64_t secs = (esp_timer_get_time() - s_fish_run_start_us) / 1000000LL;
        uint16_t got = (m->fish_catches >= s_fish_run_catch0) ? (uint16_t)(m->fish_catches - s_fish_run_catch0) : 0;
        unsigned per_h = (secs >= 60) ? (unsigned)((int64_t)got * 3600LL / secs) : 0;
        snprintf(l2, sizeof(l2), "本輪 %ld:%02ld:%02ld · 上鉤 %u · 每小時 %s%u",
                 (long)(secs / 3600), (long)((secs / 60) % 60), (long)(secs % 60),
                 (unsigned)got, secs >= 60 ? "" : "≈", per_h);
    } else {
        copy_str(l2, sizeof(l2), "本輪：未開始（啟動自動釣魚後計時）");
    }
    txt(band, y0, 10, 110, l2, COL_CYAN, 298);

    char l3[220];
    if (s_loot_n == 0) {
        copy_str(l3, sizeof(l3), "拾取：（尚無紀錄）");
    } else {
        int pos = snprintf(l3, sizeof(l3), "拾取：");
        for (int i = 0; i < s_loot_n && pos < (int)sizeof(l3) - 1; i++) {
            pos += snprintf(l3 + pos, sizeof(l3) - (size_t)pos, "%s%s", i ? "、" : "", s_loot_hist[i]);
        }
    }
    txt(band, y0, 10, 131, l3, COL_GOLD, 298);

    draw_stop_button_band(band, y0, 4, 158, 100, 36, "fish_stop", "■ 遠端停釣", "✓ 已停釣");

    cyd_band_draw_card(band, y0, 110, 158, 100, 36, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 110, 158, 100, 36, "測試上釣餌", COL_WHITE);

    cyd_band_draw_card(band, y0, 216, 158, 100, 36, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 216, 158, 100, 36, "測試開箱子", COL_WHITE);
}

/* ---------------- 系統分頁 ---------------- */

static void draw_tab_sys_band(uint16_t *band, int y0, const cyd_comm_status_t *cs)
{
    cyd_band_draw_card(band, y0, 4, 38, 224, 56, COL_BG_CARD, COL_BORDER);
    char l1[160], l2[160];
    snprintf(l1, sizeof(l1), "USB:%s  Wi-Fi:%s",
             cs->usb_active ? "已連線" : "待命",
             cs->wifi_connected ? cs->ssid : (cs->ap_mode ? cs->ap_ssid : "未連線"));
    if (cs->wifi_connected) {
        snprintf(l2, sizeof(l2), "IP %s:%d (%d dBm)", cs->ip, CYD_UDP_PORT, (int)cs->rssi);
    } else if (cs->ap_mode) {
        snprintf(l2, sizeof(l2), "熱點 %s 密碼 %s", cs->ap_ssid, cs->ap_pass);
    } else {
        snprintf(l2, sizeof(l2), "點右側按鈕用小鍵盤連 Wi-Fi");
    }
    txt(band, y0, 10, 45, l1, COL_CYAN, 212);
    txt(band, y0, 10, 69, l2, COL_WHITE, 212);

    /* 右側「Wi-Fi 設定」與「診斷」按鈕 (x=232..316, y=38..94) */
    cyd_band_draw_card(band, y0, 232, 38, 84, 27, COL_BG_BTN, COL_CYAN);
    txt_box(band, y0, 232, 38, 84, 27, "Wi-Fi 設定", COL_CYAN);
    cyd_band_draw_card(band, y0, 232, 67, 84, 27, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 232, 67, 84, 27, "診斷資訊", COL_WHITE);

    /* 螢幕方向一鍵 180° 切換 (x=4..208) ＋ 色階模式循環切換 (x=212..316)，y=98..142 */
    bool ul = cyd_display_is_usb_left();
    const char *dir_txt = ul ? "↔ 方向：USB 朝左（點此翻轉）" : "↔ 方向：USB 朝右（點此翻轉）";
    cyd_band_draw_card(band, y0, 4, 98, 204, 44, COL_ACCENT, COL_CYAN);
    txt_box(band, y0, 4, 98, 204, 44, dir_txt, COL_WHITE);

    char gm_txt[24];
    snprintf(gm_txt, sizeof(gm_txt), "色階 %u/%u", (unsigned)cyd_display_get_gamma(),
             (unsigned)(CYD_GAMMA_MODES - 1));
    cyd_band_draw_card(band, y0, 212, 98, 104, 44, COL_BG_BTN, COL_GOLD);
    txt_box(band, y0, 212, 98, 104, 44, gm_txt, COL_GOLD);

    /* 背光亮度調整、魔獸屏保預覽與觸控校正按鈕 (y=148..192) */
    cyd_band_draw_card(band, y0, 4, 148, 42, 44, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 4, 148, 42, 44, "－暗", COL_WHITE);

    char br_txt[32];
    snprintf(br_txt, sizeof(br_txt), "%u%%", (unsigned)cyd_display_get_brightness());
    cyd_band_draw_card(band, y0, 49, 148, 54, 44, COL_BG_CARD, COL_BORDER);
    txt_box(band, y0, 49, 148, 54, 44, br_txt, COL_GOLD);

    cyd_band_draw_card(band, y0, 106, 148, 42, 44, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 106, 148, 42, 44, "＋亮", COL_WHITE);

    cyd_band_draw_card(band, y0, 152, 148, 78, 44, COL_BG_BTN, COL_CYAN);
    txt_box(band, y0, 152, 148, 78, 44, "★屏保", COL_CYAN);

    cyd_band_draw_card(band, y0, 234, 148, 82, 44, COL_BG_BTN, COL_GOLD);
    txt_box(band, y0, 234, 148, 82, 44, "觸控校正", COL_GOLD);
}

/* ---------------- 角色設定檔選單 ---------------- */

static void draw_profile_band(uint16_t *band, int y0)
{
    draw_page_header_band(band, y0, "切換角色設定檔", true);
    if (s_prof_n == 0) {
        txt_box(band, y0, 0, 100, 320, 24, "主控台尚未提供設定檔清單", COL_MUTED);
        return;
    }
    for (int i = 0; i < s_prof_n; i++) {
        int bx = 4 + (i % 2) * 158;
        int by = 38 + (i / 2) * 50;
        bool cur = strcmp(s_prof[i], s_prof_cur) == 0;
        cyd_band_draw_card(band, y0, bx, by, 154, 46, cur ? COL_ACCENT : COL_BG_BTN, cur ? COL_CYAN : COL_BORDER);
        char lbl[40];
        snprintf(lbl, sizeof(lbl), "%s%s", cur ? "✓ " : "", s_prof[i]);
        txt_box(band, y0, bx + 2, by, 150, 46, lbl, COL_WHITE);
    }
}

/* ---------------- 診斷頁 ---------------- */

static void diag_tick(int64_t now)
{
    if (now - s_diag_last_us < 1000000LL) return;
    float dt = (s_diag_last_us > 0) ? (float)(now - s_diag_last_us) / 1e6f : 1.0f;
    cyd_comm_diag_t d;
    cyd_comm_get_diag(&d);
    if (s_diag_last_us > 0) {
        s_rate_usb = (float)(d.usb_rx - s_diag_prev.usb_rx) / dt;
        s_rate_udp = (float)(d.udp_rx - s_diag_prev.udp_rx) / dt;
    }
    s_diag_prev = d;
    s_diag_last_us = now;
    if (s_ui_mode == UI_MODE_DIAG) mark_dirty(0, 32, 320, 170);
}

static void draw_diag_band(uint16_t *band, int y0)
{
    draw_page_header_band(band, y0, "系統診斷", true);
    cyd_comm_status_t cs = {0};
    cyd_comm_get_status(&cs);
    cyd_comm_diag_t d;
    cyd_comm_get_diag(&d);
    char pair[8];
    cyd_comm_get_pair(pair, sizeof(pair));

    int64_t up = esp_timer_get_time() / 1000000LL;
    char l[8][96];
    snprintf(l[0], sizeof(l[0]), "韌體 v%s · 已運行 %ldh%02ldm%02lds", CYD_FW_VERSION,
             (long)(up / 3600), (long)((up / 60) % 60), (long)(up % 60));
    snprintf(l[1], sizeof(l[1]), "記憶體 剩餘 %luKB · 最低 %luKB",
             (unsigned long)(esp_get_free_heap_size() / 1024U),
             (unsigned long)(esp_get_minimum_free_heap_size() / 1024U));
    snprintf(l[2], sizeof(l[2]), "收包 USB %.1f 行/秒 · UDP %.1f 包/秒", (double)s_rate_usb, (double)s_rate_udp);
    snprintf(l[3], sizeof(l[3]), "配對碼錯誤丟棄 %lu · 佇列滿丟棄 %lu",
             (unsigned long)d.udp_reject, (unsigned long)s_q_drops);
    if (cs.wifi_connected) {
        snprintf(l[4], sizeof(l[4]), "Wi-Fi %s %d dBm · %s", cs.ssid, (int)cs.rssi, cs.ip);
    } else {
        snprintf(l[4], sizeof(l[4]), "Wi-Fi 未連線%s", cs.ap_mode ? "（配網熱點開啟中）" : "");
    }
    snprintf(l[5], sizeof(l[5]), "繪圖 整頁 %lums · 局部 %lums",
             (unsigned long)s_render_full_ms, (unsigned long)s_render_part_ms);
    snprintf(l[6], sizeof(l[6]), "主控台：%s",
             s_link_lost ? "失聯" : (s_last_pc_rx_us > 0 ? "在線" : "尚未連線"));
    const uint16_t cols[7] = { COL_WHITE, COL_WHITE, COL_CYAN, COL_GOLD, COL_CYAN, COL_MUTED, COL_WHITE };
    for (int i = 0; i < 7; i++) {
        txt(band, y0, 10, 36 + i * 21, l[i], cols[i], 300);
    }

    cyd_band_draw_card(band, y0, 4, 190, 200, 44, COL_BG_CARD, COL_GOLD);
    char pl[40];
    snprintf(pl, sizeof(pl), "UDP 配對碼 %s", pair);
    txt_box(band, y0, 4, 190, 200, 44, pl, COL_GOLD);
    cyd_band_draw_card(band, y0, 210, 190, 106, 44, COL_BG_BTN, COL_RED);
    txt_box(band, y0, 210, 190, 106, 44, "重設配對碼", COL_WHITE);
}

/* ---------------- 待機時鐘 ---------------- */

static void draw_7seg_band(uint16_t *band, int y0, int x, int y, int w, int h, int t, int digit, uint16_t on)
{
    static const uint8_t masks[11] = { 0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F, 0x40 };
    uint8_t m = masks[(digit >= 0 && digit <= 10) ? digit : 10];
    const uint16_t off = COL_BG_CARD;
    int hh = h / 2;
    struct { int x, y, w, h; } seg[7] = {
        { x + t, y, w - 2 * t, t },                 /* a */
        { x + w - t, y + t, t, hh - t },            /* b */
        { x + w - t, y + hh, t, hh - t },           /* c */
        { x + t, y + h - t, w - 2 * t, t },         /* d */
        { x, y + hh, t, hh - t },                   /* e */
        { x, y + t, t, hh - t },                    /* f */
        { x + t, y + hh - t / 2, w - 2 * t, t },    /* g */
    };
    for (int i = 0; i < 7; i++) {
        cyd_band_fill_rect(band, y0, seg[i].x, seg[i].y, seg[i].w, seg[i].h, (m & (1 << i)) ? on : off);
    }
}

static void draw_standby_band(uint16_t *band, int y0, const hud_model_t *m)
{
    cyd_comm_status_t cs = {0};
    cyd_comm_get_status(&cs);

    const char *date = (s_time_valid && s_date_str[0]) ? s_date_str : "等待主控台校時";
    cyd_font_blend_band(band, y0, CYD_BAND_H, 14, 10, date, COL_WHITE, true, 180);
    bool linked = !s_link_lost && (cs.usb_active || cs.udp_active);
    cyd_band_fill_rect(band, y0, 206, 16, 8, 8, linked ? COL_GREEN : (s_link_lost ? COL_RED : COL_GOLD));
    txt(band, y0, 220, 12, linked ? "主控台在線" : (s_link_lost ? "主控台失聯" : "等待連線"),
        linked ? COL_GREEN : COL_MUTED, 96);

    int hh = -1, mm = -1;
    bool colon = true;
    if (s_time_valid) {
        uint32_t t = tod_now();
        hh = (int)(t / 3600U);
        mm = (int)((t / 60U) % 60U);
        colon = (t % 2U) == 0;
    }
    const int dy = 42, dh = 88, dw = 52, th = 11;
    uint16_t dc = COL_CYAN;
    draw_7seg_band(band, y0, 26, dy, dw, dh, th, hh < 0 ? 10 : hh / 10, dc);
    draw_7seg_band(band, y0, 88, dy, dw, dh, th, hh < 0 ? 10 : hh % 10, dc);
    uint16_t cc = colon ? dc : COL_BG_CARD;
    cyd_band_fill_rect(band, y0, 154, dy + 24, 12, 12, cc);
    cyd_band_fill_rect(band, y0, 154, dy + 54, 12, 12, cc);
    draw_7seg_band(band, y0, 180, dy, dw, dh, th, mm < 0 ? 10 : mm / 10, dc);
    draw_7seg_band(band, y0, 242, dy, dw, dh, th, mm < 0 ? 10 : mm % 10, dc);

    cyd_band_draw_card(band, y0, 8, 142, 304, 92, COL_BG_CARD, COL_BORDER);
    txt(band, y0, 16, 146, s_hist_n > 0 ? "上一場戰報" : "上一場戰報：尚無紀錄", COL_MUTED, 290);
    txt(band, y0, 16, 167, m->m1, COL_GREEN, 140);
    txt(band, y0, 164, 167, m->m2, COL_CYAN, 140);
    txt(band, y0, 16, 188, m->m3, COL_GOLD, 140);
    txt(band, y0, 164, 188, m->m4, COL_PINK, 140);
    char foot[96];
    snprintf(foot, sizeof(foot), "%s · %s", m->role, m->spec);
    txt(band, y0, 16, 211, foot, COL_MUTED, 190);
    txt(band, y0, 222, 211, "點螢幕返回", COL_MUTED, 86);
}

/* ---------------- Wi-Fi 觸控小鍵盤與熱點選擇渲染 ---------------- */

static const char *s_kb_rows[4][3] = {
    { "qwertyuiop", "asdfghjkl\b", "^zxcvbnm.-" },    /* Layer 0: 小寫 */
    { "QWERTYUIOP", "ASDFGHJKL\b", "vZXCVBNM,_" },    /* Layer 1: 大寫 */
    { "1234567890", "!@#$%^&*()", "-_=+[];:'\b" },   /* Layer 2: 數字與符號（第 3 列第 10 鍵為退格） */
    { "{}<>|\\~`\"'", ",.?/!@#$%^", "&*()=+-_:\b" }, /* Layer 3: 更多符號 */
};

static void draw_wifi_kb_band(uint16_t *band, int y0)
{
    /* 頂部標題列 (y=0..30) */
    cyd_band_fill_rect(band, y0, 0, 0, 320, 30, COL_BG_HEADER);
    cyd_band_fill_rect(band, y0, 0, 29, 320, 1, COL_BORDER);
    txt(band, y0, 8, 7, "Wi-Fi 鍵盤配網", COL_WHITE, 130);

    cyd_band_draw_card(band, y0, 144, 3, 94, 24, COL_BG_BTN, COL_CYAN);
    txt_box(band, y0, 144, 3, 94, 24, "掃描熱點", COL_CYAN);

    cyd_band_draw_card(band, y0, 244, 3, 70, 24, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 244, 3, 70, 24, "返回", COL_WHITE);

    /* SSID 輸入框 (y=33..59) */
    cyd_band_draw_card(band, y0, 4, 33, 312, 26, COL_BG_CARD, !s_kb_edit_pass ? COL_CYAN : COL_BORDER);
    char ssid_disp[64];
    snprintf(ssid_disp, sizeof(ssid_disp), "名稱: %s%s",
             s_kb_ssid[0] ? s_kb_ssid : "(點此輸入或掃描熱點)",
             !s_kb_edit_pass ? "_" : "");
    txt(band, y0, 10, 38, ssid_disp, s_kb_ssid[0] ? COL_WHITE : COL_MUTED, 298);

    /* 密碼輸入框 + 顯示明碼鈕 + 連線按鈕 (y=62..88) */
    cyd_band_draw_card(band, y0, 4, 62, 190, 26, COL_BG_CARD, s_kb_edit_pass ? COL_CYAN : COL_BORDER);
    char masked[66];
    if (s_kb_show_pass) {
        snprintf(masked, sizeof(masked), "%s", s_kb_pass);
    } else {
        size_t plen = strlen(s_kb_pass);
        if (plen > 20) plen = 20;
        memset(masked, '*', plen);
        masked[plen] = '\0';
    }
    char pass_disp[80];
    snprintf(pass_disp, sizeof(pass_disp), "密碼: %s%s",
             s_kb_pass[0] ? masked : "(可留空)",
             s_kb_edit_pass ? "_" : "");
    txt(band, y0, 10, 67, pass_disp, s_kb_pass[0] ? COL_GOLD : COL_MUTED, 178);

    cyd_band_draw_card(band, y0, 198, 62, 38, 26, s_kb_show_pass ? COL_ACCENT : COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 198, 62, 38, 26, s_kb_show_pass ? "隱" : "顯", COL_WHITE);

    cyd_band_draw_card(band, y0, 240, 62, 76, 26, COL_GREEN, COL_WHITE);
    txt_box(band, y0, 240, 62, 76, 26, "✓ 連線", COL_WHITE);

    /* 狀態提示列 (y=90..107) */
    if (s_kb_msg[0]) {
        txt(band, y0, 8, 90, s_kb_msg, s_kb_msg_col, 304);
    } else {
        txt(band, y0, 8, 90, "點上方框切換「名稱／密碼」，輸入完按右上綠色連線", COL_MUTED, 304);
    }

    /* 前 3 排按鍵 (y=110..204, 每排 10 鍵, 寬 30px, 高 29px) */
    for (int r = 0; r < 3; r++) {
        int ky = 110 + r * 32;
        const char *row_str = s_kb_rows[s_kb_layer][r];
        for (int c = 0; c < 10; c++) {
            int kx = 3 + c * 31 + (c >= 5 ? 4 : 0);
            char ch = row_str[c];
            char lbl[8];
            uint16_t kbg = COL_BG_BTN;
            if (ch == '\b') {
                snprintf(lbl, sizeof(lbl), "←");
                kbg = COL_RED;
            } else if ((r == 2 && c == 0) && (ch == '^' || ch == 'v')) {
                snprintf(lbl, sizeof(lbl), ch == '^' ? "大寫" : "小寫");
                kbg = COL_ACCENT;
            } else {
                lbl[0] = ch;
                lbl[1] = '\0';
            }
            cyd_band_draw_card(band, y0, kx, ky, 30, 29, kbg, COL_BORDER);
            txt_box(band, y0, kx, ky, 30, 29, lbl, COL_WHITE);
        }
    }

    /* 第 4 排功能鍵 (y=206..237)；左下切換鍵循環：abc/ABC → 123 → #+= → abc */
    const char *mode_lbl = (s_kb_layer == 2) ? "#+=" : ((s_kb_layer == 3) ? "abc" : "123");
    cyd_band_draw_card(band, y0, 3, 206, 52, 31, COL_ACCENT, COL_BORDER);
    txt_box(band, y0, 3, 206, 52, 31, mode_lbl, COL_WHITE);

    const char *sym1 = (s_kb_layer >= 2) ? "/" : "_";
    cyd_band_draw_card(band, y0, 58, 206, 34, 31, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 58, 206, 34, 31, sym1, COL_WHITE);

    cyd_band_draw_card(band, y0, 95, 206, 94, 31, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 95, 206, 94, 31, "空白鍵", COL_MUTED);

    const char *sym2 = (s_kb_layer >= 2) ? "?" : "@";
    cyd_band_draw_card(band, y0, 192, 206, 34, 31, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 192, 206, 34, 31, sym2, COL_WHITE);

    cyd_band_draw_card(band, y0, 229, 206, 42, 31, COL_BG_BTN, COL_GOLD);
    txt_box(band, y0, 229, 206, 42, 31, "清空", COL_GOLD);

    cyd_band_draw_card(band, y0, 274, 206, 43, 31, COL_GREEN, COL_WHITE);
    txt_box(band, y0, 274, 206, 43, 31, "連", COL_WHITE);
}

static void draw_wifi_scan_band(uint16_t *band, int y0)
{
    cyd_band_fill_rect(band, y0, 0, 0, 320, 32, COL_BG_HEADER);
    cyd_band_fill_rect(band, y0, 0, 31, 320, 1, COL_BORDER);
    txt(band, y0, 8, 8, "選擇附近的 2.4G Wi-Fi", COL_WHITE, 168);

    cyd_band_draw_card(band, y0, 180, 4, 66, 24, COL_BG_BTN, COL_CYAN);
    txt_box(band, y0, 180, 4, 66, 24, "重掃", COL_CYAN);

    cyd_band_draw_card(band, y0, 250, 4, 64, 24, COL_BG_BTN, COL_BORDER);
    txt_box(band, y0, 250, 4, 64, 24, "返回", COL_WHITE);

    if (s_scan_busy) {
        txt_box(band, y0, 10, 110, 300, 24, "掃描附近 Wi-Fi 中…", COL_CYAN);
        return;
    }
    if (s_scan_count <= 0) {
        txt_box(band, y0, 10, 110, 300, 24, "未掃描到 2.4GHz 熱點，請按重掃或返回手輸", COL_GOLD);
        return;
    }

    for (int i = 0; i < s_scan_count && i < 5; i++) {
        int ry = 38 + i * 39;
        cyd_band_draw_card(band, y0, 6, ry, 308, 35, COL_BG_CARD, COL_BORDER);
        txt(band, y0, 14, ry + 9, s_scan_aps[i].ssid, COL_WHITE, 210);
        char info[32];
        snprintf(info, sizeof(info), "%s %ddBm", s_scan_aps[i].open ? "開放" : "鎖定", (int)s_scan_aps[i].rssi);
        txt(band, y0, 232, ry + 9, info, s_scan_aps[i].open ? COL_GREEN : COL_CYAN, 78);
    }
}

/* ---------------- 整頁／局部渲染 ---------------- */

static void render_ui(void)
{
    bool full = s_dirty;
    if (!full && !s_rect_dirty) return;
    int rx0 = 0, ry0 = 0, rx1 = CYD_SCREEN_W, ry1 = CYD_SCREEN_H;
    if (!full) {
        rx0 = s_rx0 < 0 ? 0 : s_rx0;
        ry0 = s_ry0 < 0 ? 0 : s_ry0;
        rx1 = s_rx1 > CYD_SCREEN_W ? CYD_SCREEN_W : s_rx1;
        ry1 = s_ry1 > CYD_SCREEN_H ? CYD_SCREEN_H : s_ry1;
    }
    s_dirty = false;
    s_rect_dirty = false;
    if (rx0 >= rx1 || ry0 >= ry1) return;

    int64_t t0 = esp_timer_get_time();
    uint16_t *band = cyd_display_band_buf();
    /* 所有狀態只在 UI 任務內修改，這裡直接取快照即可 */
    const hud_model_t *snap = &s_m;
    const ui_mode_t mode = s_ui_mode;
    const cyd_tab_t tab = s_tab;

    cyd_comm_status_t cs = {0};
    if (mode == UI_MODE_MAIN) {
        cyd_comm_get_status(&cs);
        s_last_sys_cs = cs;
        s_rendered_link_sig = link_signature(&cs);
    }

    for (int y0 = 0; y0 < CYD_SCREEN_H; y0 += CYD_BAND_H) {
        if (y0 + CYD_BAND_H <= ry0 || y0 >= ry1) continue;
        for (int i = 0; i < CYD_SCREEN_W * CYD_BAND_H; i++) {
            band[i] = COL_BG_APP;
        }
        switch (mode) {
            case UI_MODE_WIFI_KB:   draw_wifi_kb_band(band, y0); break;
            case UI_MODE_WIFI_SCAN: draw_wifi_scan_band(band, y0); break;
            case UI_MODE_PROFILE:   draw_profile_band(band, y0); break;
            case UI_MODE_DIAG:      draw_diag_band(band, y0); break;
            case UI_MODE_STANDBY:   draw_standby_band(band, y0, snap); break;
            default:
                draw_top_bar_band(band, y0, snap, &cs);
                switch (tab) {
                    case TAB_COMBAT: draw_tab_combat_band(band, y0, snap); break;
                    case TAB_CD:     draw_tab_cd_band(band, y0); break;
                    case TAB_PARTY:  draw_tab_party_band(band, y0); break;
                    case TAB_REPORT: draw_tab_report_band(band, y0); break;
                    case TAB_FISH:   draw_tab_fish_band(band, y0, snap); break;
                    case TAB_SYS:    draw_tab_sys_band(band, y0, &cs); break;
                }
                draw_bottom_tabs_band(band, y0, tab);
                break;
        }
        if (full) {
            cyd_blit_pixels(0, y0, CYD_SCREEN_W, CYD_BAND_H, band);
        } else {
            cyd_blit_band_rect(band, y0, rx0, ry0, rx1 - rx0, ry1 - ry0);
        }
    }
    uint32_t ms = (uint32_t)((esp_timer_get_time() - t0) / 1000LL);
    if (full) s_render_full_ms = ms;
    else s_render_part_ms = ms;
}

/* ---------------- 觸控處理 ---------------- */

static bool hit_box(int px, int py, int x, int y, int w, int h)
{
    return px >= x && px < (x + w) && py >= y && py < (y + h);
}

static void kb_append_char(char ch)
{
    char *dst = s_kb_edit_pass ? s_kb_pass : s_kb_ssid;
    size_t max_len = s_kb_edit_pass ? 63 : 32;
    size_t cur = strlen(dst);
    if (cur < max_len) {
        dst[cur] = ch;
        dst[cur + 1] = '\0';
        s_kb_msg[0] = '\0';
    }
}

static void kb_backspace(void)
{
    char *dst = s_kb_edit_pass ? s_kb_pass : s_kb_ssid;
    size_t cur = strlen(dst);
    if (cur > 0) {
        dst[cur - 1] = '\0';
        s_kb_msg[0] = '\0';
    }
}

static void kb_submit_wifi(void)
{
    char err[64] = {0};
    if (cyd_comm_set_wifi(s_kb_ssid, s_kb_pass, err, sizeof(err))) {
        snprintf(s_kb_msg, sizeof(s_kb_msg), "✓ 已儲存「%s」並開始連線！", s_kb_ssid);
        s_kb_msg_col = COL_GREEN;
        s_ui_mode = UI_MODE_MAIN;
        s_tab = TAB_SYS;
    } else {
        snprintf(s_kb_msg, sizeof(s_kb_msg), "⚠ %s", err);
        s_kb_msg_col = COL_RED;
    }
    s_dirty = true;
}

static void open_wifi_keyboard(void)
{
    cyd_comm_get_saved_ssid(s_kb_ssid, sizeof(s_kb_ssid));
    s_kb_pass[0] = '\0';
    s_kb_edit_pass = (s_kb_ssid[0] != '\0');
    s_kb_show_pass = false;
    s_kb_msg[0] = '\0';
    s_ui_mode = UI_MODE_WIFI_KB;
    s_dirty = true;
}

static void run_wifi_scan_page(void)
{
    s_ui_mode = UI_MODE_WIFI_SCAN;
    s_scan_count = 0;
    s_scan_busy = cyd_comm_scan_start();
    s_dirty = true; /* 先畫出「掃描中…」，結果由 cyd_ui_tick 非阻塞輪詢 */
}

static void handle_touch_wifi_kb(int x, int y)
{
    if (hit_box(x, y, 144, 0, 94, 30)) {
        run_wifi_scan_page();
        return;
    }
    if (hit_box(x, y, 244, 0, 76, 30)) {
        s_ui_mode = UI_MODE_MAIN;
        s_dirty = true;
        return;
    }
    if (hit_box(x, y, 4, 33, 312, 26)) {
        s_kb_edit_pass = false;
        s_dirty = true;
        return;
    }
    if (hit_box(x, y, 4, 62, 190, 26)) {
        s_kb_edit_pass = true;
        s_dirty = true;
        return;
    }
    if (hit_box(x, y, 198, 62, 38, 26)) {
        s_kb_show_pass = !s_kb_show_pass;
        s_dirty = true;
        return;
    }
    if (hit_box(x, y, 240, 62, 76, 26)) {
        kb_submit_wifi();
        return;
    }

    /* 前 3 排按鍵 (y=110..204) */
    for (int r = 0; r < 3; r++) {
        int ky = 110 + r * 32;
        if (y >= ky && y < ky + 30) {
            const char *row_str = s_kb_rows[s_kb_layer][r];
            for (int c = 0; c < 10; c++) {
                int kx = 3 + c * 31 + (c >= 5 ? 4 : 0);
                if (x >= kx && x < kx + 30) {
                    char ch = row_str[c];
                    if (ch == '\b') {
                        kb_backspace();
                    } else if (r == 2 && c == 0 && (ch == '^' || ch == 'v')) {
                        s_kb_layer = (s_kb_layer == 0) ? 1 : 0;
                    } else {
                        kb_append_char(ch);
                    }
                    s_dirty = true;
                    return;
                }
            }
        }
    }

    /* 第 4 排功能鍵 (y=206..238) */
    if (y >= 206) {
        if (hit_box(x, y, 3, 206, 52, 32)) {
            s_kb_layer = (s_kb_layer == 2) ? 3 : ((s_kb_layer == 3) ? 0 : 2);
        } else if (hit_box(x, y, 58, 206, 34, 32)) {
            kb_append_char((s_kb_layer >= 2) ? '/' : '_');
        } else if (hit_box(x, y, 95, 206, 94, 32)) {
            kb_append_char(' ');
        } else if (hit_box(x, y, 192, 206, 34, 32)) {
            kb_append_char((s_kb_layer >= 2) ? '?' : '@');
        } else if (hit_box(x, y, 229, 206, 42, 32)) {
            if (s_kb_edit_pass) s_kb_pass[0] = '\0';
            else s_kb_ssid[0] = '\0';
            s_kb_msg[0] = '\0';
        } else if (hit_box(x, y, 274, 206, 43, 32)) {
            kb_submit_wifi();
            return;
        }
        s_dirty = true;
    }
}

static void handle_touch_wifi_scan(int x, int y)
{
    if (hit_box(x, y, 180, 0, 66, 32)) {
        run_wifi_scan_page();
        return;
    }
    if (hit_box(x, y, 250, 0, 70, 32)) {
        s_ui_mode = UI_MODE_WIFI_KB;
        s_dirty = true;
        return;
    }
    for (int i = 0; i < s_scan_count && i < 5; i++) {
        int ry = 38 + i * 39;
        if (hit_box(x, y, 6, ry, 308, 35)) {
            copy_str(s_kb_ssid, sizeof(s_kb_ssid), s_scan_aps[i].ssid);
            s_kb_pass[0] = '\0';
            s_kb_edit_pass = true;
            s_kb_msg[0] = '\0';
            s_ui_mode = UI_MODE_WIFI_KB;
            s_dirty = true;
            return;
        }
    }
}

static void handle_touch_profile(int x, int y)
{
    if (hit_box(x, y, 250, 0, 70, 32)) {
        s_ui_mode = UI_MODE_MAIN;
        s_dirty = true;
        return;
    }
    for (int i = 0; i < s_prof_n; i++) {
        int bx = 4 + (i % 2) * 158;
        int by = 38 + (i / 2) * 50;
        if (hit_box(x, y, bx, by, 154, 46)) {
            if (strcmp(s_prof[i], s_prof_cur) != 0) {
                cyd_comm_send_event("set_profile", s_prof[i]);
            }
            s_ui_mode = UI_MODE_MAIN;
            s_dirty = true;
            return;
        }
    }
}

static void handle_touch_diag(int x, int y)
{
    if (hit_box(x, y, 250, 0, 70, 32)) {
        s_ui_mode = UI_MODE_MAIN;
        s_dirty = true;
    } else if (hit_box(x, y, 210, 190, 106, 44)) {
        cyd_comm_reset_pair();
        s_dirty = true;
    }
}

static void handle_touch(int x, int y)
{
    /* 待機時鐘：任何觸控直接回主畫面 */
    if (s_ui_mode == UI_MODE_STANDBY) {
        wake_from_screensaver();
        return;
    }
    if (cyd_display_is_dimmed_or_sleeping()) {
        cyd_display_notify_activity();
        return;
    }
    cyd_display_notify_activity();

    switch (s_ui_mode) {
        case UI_MODE_WIFI_KB:   handle_touch_wifi_kb(x, y); return;
        case UI_MODE_WIFI_SCAN: handle_touch_wifi_scan(x, y); return;
        case UI_MODE_PROFILE:   handle_touch_profile(x, y); return;
        case UI_MODE_DIAG:      handle_touch_diag(x, y); return;
        default: break;
    }

    if (y >= TAB_Y) {
        int idx = (x * TAB_COUNT) / 320;
        if (idx >= 0 && idx < TAB_COUNT) {
            s_report_pop_until_us = 0;
            if ((int)s_tab != idx) {
                s_tab = (cyd_tab_t)idx;
                s_dirty = true;
            }
        }
        return;
    }

    if (hit_box(x, y, 210, 0, 110, TOP_H)) {
        cyd_comm_send_event("toggle_aoe", NULL);
        return;
    }
    if (hit_box(x, y, 0, 0, 208, TOP_H)) {
        if (s_prof_n > 0) {
            s_ui_mode = UI_MODE_PROFILE;
            s_dirty = true;
        }
        return;
    }

    if (s_tab == TAB_COMBAT) {
        bool tiles_on = s_tiles_valid && s_tile_n > 0;
        /* 「監控」資訊格：與左側卡片相同，可啟動／停止戰鬥循環 */
        bool mon_tile_hit = false;
        if (tiles_on) {
            for (int i = 0; i < s_tile_n; i++) {
                int tx, ty, tw, th;
                tile_rect(i, s_tile_n, &tx, &ty, &tw, &th);
                if (hit_box(x, y, tx, ty, tw, th) && strcmp(s_tiles[i].label, "監控") == 0) {
                    mon_tile_hit = true;
                    break;
                }
            }
        }
        if (mon_tile_hit || hit_box(x, y, 4, 38, 112, 116)) {
            if (!s_m.running && s_longpress && !s_link_lost) {
                /* 防誤觸：開始長按計時，放開前未滿 0.5 秒則取消 */
                s_hold.active = true;
                s_hold.start_us = esp_timer_get_time();
                s_hold.last_draw_us = 0;
                mark_dirty(4, 38, 112, 116);
            } else {
                cyd_comm_send_event("toggle_combat", NULL);
            }
        } else if (hit_box(x, y, 4, 158, 112, 36)) {
            send_stop_with_ack("emergency_stop");
        } else if (tiles_on && hit_box(x, y, 120, 38, 196, tiles_area_bottom() - 38)) {
            s_tab = TAB_REPORT;
            s_dirty = true;
        } else if (!tiles_on && hit_box(x, y, 120, 94, 196, 58)) {
            s_tab = TAB_REPORT;
            s_dirty = true;
        } else if (!s_show_scene_btn) {
            /* 場景鈕已隱藏 */
        } else if (hit_box(x, y, 120, 158, 62, 36)) {
            cyd_comm_send_event("set_scene", "solo");
        } else if (hit_box(x, y, 186, 158, 62, 36)) {
            cyd_comm_send_event("set_scene", "dungeon");
        } else if (hit_box(x, y, 252, 158, 64, 36)) {
            cyd_comm_send_event("set_scene", "dummy");
        }
    } else if (s_tab == TAB_REPORT) {
        if (hit_box(x, y, 4, 38, 48, 28) && s_rep_idx < s_hist_n) {
            s_rep_idx++;
            mark_content();
        } else if (hit_box(x, y, 268, 38, 48, 28) && s_rep_idx > 0) {
            s_rep_idx--;
            mark_content();
        }
    } else if (s_tab == TAB_FISH) {
        if (hit_box(x, y, 4, 158, 100, 36)) {
            send_stop_with_ack("fish_stop");
        } else if (hit_box(x, y, 110, 158, 100, 36)) {
            cyd_comm_send_event("fish_lure", NULL);
        } else if (hit_box(x, y, 216, 158, 100, 36)) {
            cyd_comm_send_event("fish_open", NULL);
        }
    } else if (s_tab == TAB_SYS) {
        if (hit_box(x, y, 232, 38, 84, 27)) {
            open_wifi_keyboard();
        } else if (hit_box(x, y, 232, 67, 84, 27)) {
            s_ui_mode = UI_MODE_DIAG;
            s_diag_last_us = 0;
            s_dirty = true;
        } else if (hit_box(x, y, 4, 98, 204, 44)) {
            cyd_display_set_usb_left(!cyd_display_is_usb_left(), true);
            s_dirty = true;
        } else if (hit_box(x, y, 212, 98, 104, 44)) {
            cyd_display_set_gamma((uint8_t)((cyd_display_get_gamma() + 1) % CYD_GAMMA_MODES), true);
            s_dirty = true;
        } else if (hit_box(x, y, 4, 148, 42, 44)) {
            int b = (int)cyd_display_get_brightness() - 15;
            if (b < 10) b = 10;
            cyd_display_set_brightness((uint8_t)b, true);
            mark_dirty(49, 148, 54, 44);
        } else if (hit_box(x, y, 106, 148, 42, 44)) {
            int b = (int)cyd_display_get_brightness() + 15;
            if (b > 100) b = 100;
            cyd_display_set_brightness((uint8_t)b, true);
            mark_dirty(49, 148, 54, 44);
        } else if (hit_box(x, y, 152, 148, 78, 44)) {
            s_manual_screensaver = true;
            cyd_screensaver_start();
        } else if (hit_box(x, y, 234, 148, 82, 44)) {
            s_need_touch_cal = true;
        }
    }
}

/*
 * 觸控「按下邊緣」偵測：手指按住期間只觸發一次，需連續放開 TOUCH_RELEASE_TICKS 次輪詢才重新武裝。
 * pt 為 NULL 時只判斷是否有新的按下（用於屏保／關屏喚醒，不需座標）。
 */
static bool touch_new_press(cyd_touch_point_t *pt)
{
    if (!cyd_touch_is_pressed()) {
        if (s_release_ticks < TOUCH_RELEASE_TICKS) s_release_ticks++;
        if (s_release_ticks >= TOUCH_RELEASE_TICKS) s_touch_armed = true;
        return false;
    }
    s_release_ticks = 0;
    if (!s_touch_armed) return false;
    if (pt && !cyd_touch_read(pt)) {
        return false; /* 尚未壓穩，維持武裝下一輪再讀 */
    }
    s_touch_armed = false;
    return true;
}

static void hold_tick(int64_t now)
{
    if (!s_hold.active) return;
    bool still_ok = s_ui_mode == UI_MODE_MAIN && s_tab == TAB_COMBAT && !s_m.running &&
                    !cyd_screensaver_is_active();
    if (!still_ok || s_release_ticks >= TOUCH_RELEASE_TICKS) {
        s_hold.active = false; /* 放開太早：取消，不送出 */
        mark_dirty(4, 38, 112, 116);
        return;
    }
    if (now - s_hold.start_us >= HOLD_START_US) {
        s_hold.active = false;
        cyd_comm_send_event("toggle_combat", NULL);
        cyd_audio_play(CYD_SND_CLICK);
        mark_dirty(4, 38, 112, 116);
    } else if (now - s_hold.last_draw_us >= 50000LL) {
        s_hold.last_draw_us = now;
        mark_dirty(4, 38, 112, 116);
    }
}

static void periodic_refresh_tick(int64_t now)
{
    if (s_tiles_save_due_us > 0 && now >= s_tiles_save_due_us) {
        s_tiles_save_due_us = 0;
        save_tiles_layout_if_changed();
    }

    diag_tick(now);

    if (s_ui_mode == UI_MODE_STANDBY) {
        int sec = s_time_valid ? (int)tod_now() : -1;
        if (sec != s_standby_last_sec) {
            s_standby_last_sec = sec;
            if (s_time_valid && sec % 60 == 0) {
                mark_dirty(0, 0, CYD_SCREEN_W, 134);
            } else {
                mark_dirty(150, 60, 20, 60); /* 只閃冒號 */
            }
        }
        return;
    }
    if (!screen_shows_main()) return;

    /* 冷卻倒數動畫（5Hz） */
    if (s_tab == TAB_CD && s_cd_n > 0 && cd_needs_animation() && now - s_cd_last_anim_us >= 200000LL) {
        s_cd_last_anim_us = now;
        mark_content();
    }
    /* 釣魚本輪計時（1Hz） */
    if (s_tab == TAB_FISH && s_m.fish_armed && now - s_fish_last_tick_us >= 1000000LL) {
        s_fish_last_tick_us = now;
        mark_dirty(4, 106, 312, 22);
    }
}

void cyd_ui_tick(void)
{
    int64_t now = esp_timer_get_time();

    drain_rx_queue();
    link_watchdog_tick(now);
    stop_retry_tick(now);
    led_tick(now);

    if (cyd_touch_poll_boot_button()) {
        s_need_touch_cal = true;
    }

    if (s_need_touch_cal) {
        s_need_touch_cal = false;
        s_ui_mode = UI_MODE_MAIN;
        s_hold.active = false;
        wake_from_screensaver();
        cyd_touch_run_calibration();
        s_touch_armed = false; /* 校正最後一點的手指放開後才接受新觸控 */
        s_release_ticks = 0;
        s_dirty = true;
        return;
    }

    cyd_display_power_tick(s_dim_sec, s_sleep_sec);

    if (cyd_screensaver_is_active() || cyd_display_is_sleeping()) {
        if (touch_new_press(NULL)) {
            wake_from_screensaver();
            s_dirty = true;
            render_ui();
            return;
        }
        if (!cyd_display_is_sleeping() && cyd_screensaver_is_active()) {
            if ((now - s_last_ss_frame_us) >= 50000LL) {
                s_last_ss_frame_us = now;
                cyd_screensaver_tick_and_draw();
            }
        }
        return;
    }

    /* 閒置：依設定進入待機時鐘／動畫屏保／只調暗。輸入 Wi-Fi 密碼等子頁面時不跳轉 */
    if (s_ui_mode == UI_MODE_MAIN && s_dim_sec > 0 && !s_m.running && !s_m.fish_armed &&
        !s_hold.active && cyd_display_idle_seconds() >= s_dim_sec) {
        if (s_ss_mode == SS_ANIM) {
            cyd_screensaver_start();
            s_last_ss_frame_us = now;
            cyd_screensaver_tick_and_draw();
            return;
        } else if (s_ss_mode == SS_CLOCK) {
            s_ui_mode = UI_MODE_STANDBY;
            s_standby_last_sec = -1;
            s_dirty = true;
        }
    }

    if (s_report_pop_until_us > 0 && now >= s_report_pop_until_us) {
        s_report_pop_until_us = 0;
        if (s_tab == TAB_REPORT && s_ui_mode == UI_MODE_MAIN) {
            s_tab = s_prev_tab_before_pop;
            s_dirty = true;
        }
    }

    if (s_ui_mode == UI_MODE_WIFI_SCAN && s_scan_busy) {
        int r = cyd_comm_scan_poll(s_scan_aps, 5);
        if (r >= 0) {
            s_scan_count = r;
            s_scan_busy = false;
            s_dirty = true;
        }
    }

    cyd_touch_point_t pt;
    if (touch_new_press(&pt)) {
        handle_touch(pt.x, pt.y);
    }
    hold_tick(now);
    periodic_refresh_tick(now);

    if (s_ui_mode == UI_MODE_MAIN && (now - s_last_link_check_us) >= 1000000LL) {
        s_last_link_check_us = now;
        cyd_comm_status_t cur_cs = {0};
        cyd_comm_get_status(&cur_cs);
        if (s_tab == TAB_SYS) {
            /* 系統分頁顯示 IP／RSSI 等細節，每 2 秒比對整份狀態 */
            if ((now - s_last_status_refresh_us) >= 2000000LL) {
                s_last_status_refresh_us = now;
                if (memcmp(&cur_cs, &s_last_sys_cs, sizeof(cur_cs)) != 0) {
                    s_dirty = true;
                }
            }
        } else if (link_signature(&cur_cs) != s_rendered_link_sig) {
            /* 其他分頁只要頂部連線燈號會變就重繪頂部列 */
            mark_dirty(0, 0, CYD_SCREEN_W, TOP_H);
        }
    }

    if ((s_dirty || s_rect_dirty) && !cyd_screensaver_is_active()) {
        render_ui();
    }
}
