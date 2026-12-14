/**
 * @file cyd_ui.c
 * @brief CYD 320x240 零閃爍分帶合成渲染、抗鋸齒繁體中文儀表板與 Wi-Fi 觸控小鍵盤
 */

#include "cyd_ui.h"
#include "cyd_comm.h"
#include "cyd_display.h"
#include "cyd_font.h"
#include "cyd_screensaver.h"
#include "cyd_touch.h"
#include <stdio.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "cJSON.h"
#include "esp_timer.h"

typedef enum {
    TAB_COMBAT = 0,
    TAB_REPORT = 1,
    TAB_FISH   = 2,
    TAB_SYS    = 3,
} cyd_tab_t;

typedef enum {
    UI_MODE_MAIN = 0,
    UI_MODE_WIFI_KB,
    UI_MODE_WIFI_SCAN,
} ui_mode_t;

typedef struct {
    /* 實戰狀態 */
    char role[32];
    char spec[32];
    char key[16];
    char skill[32];
    char scene[16];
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

static SemaphoreHandle_t s_ui_lock = NULL;
static hud_model_t s_m = {0};
static cyd_tab_t s_tab = TAB_COMBAT;
static cyd_tab_t s_prev_tab_before_pop = TAB_COMBAT;
static ui_mode_t s_ui_mode = UI_MODE_MAIN;
static int64_t s_report_pop_until_us = 0;
static bool s_dirty = true;
static bool s_need_touch_cal = false;
static bool s_manual_screensaver = false;
static int64_t s_last_touch_us = 0;
static int64_t s_last_status_refresh_us = 0;
static int64_t s_last_ss_frame_us = 0;
static uint32_t s_dim_sec = 60;
static uint32_t s_sleep_sec = 300;
static cyd_comm_status_t s_last_sys_cs = {0};

/* Wi-Fi 觸控小鍵盤與熱點掃描狀態 */
static char s_kb_ssid[33] = {0};
static char s_kb_pass[65] = {0};
static bool s_kb_edit_pass = true;   /* false=編輯 SSID, true=編輯密碼 */
static bool s_kb_show_pass = false;  /* 密碼預設遮罩為 * */
static uint8_t s_kb_layer = 0;       /* 0=abc, 1=ABC, 2=123符號 */
static char s_kb_msg[128] = {0};
static uint16_t s_kb_msg_col = 0;
static cyd_wifi_ap_t s_scan_aps[5];
static int s_scan_count = 0;

static void copy_json_str(const cJSON *obj, const char *key, char *dst, size_t cap)
{
    const cJSON *it = cJSON_GetObjectItemCaseSensitive(obj, key);
    if (cJSON_IsString(it) && it->valuestring) {
        strncpy(dst, it->valuestring, cap - 1);
        dst[cap - 1] = '\0';
    }
}

static void update_rgb_led_from_model(const hud_model_t *m)
{
    if (m->id_state == 2 || m->hb_state == 3) {
        cyd_display_set_rgb(true, false, false);
    } else if (!m->running) {
        cyd_display_set_rgb(false, false, false);
    } else if (m->aoe) {
        cyd_display_set_rgb(true, true, false);
    } else {
        cyd_display_set_rgb(false, true, false);
    }
}

void cyd_ui_init(void)
{
    s_ui_lock = xSemaphoreCreateMutex();
    strncpy(s_m.role, "等待主控台", sizeof(s_m.role) - 1);
    strncpy(s_m.spec, "USB 或 Wi-Fi 雙模就緒", sizeof(s_m.spec) - 1);
    strncpy(s_m.key, "—", sizeof(s_m.key) - 1);
    strncpy(s_m.skill, "點左側啟動循環", sizeof(s_m.skill) - 1);
    strncpy(s_m.scene, "solo", sizeof(s_m.scene) - 1);
    strncpy(s_m.m1, "秒傷 —", sizeof(s_m.m1) - 1);
    strncpy(s_m.m2, "總傷 —", sizeof(s_m.m2) - 1);
    strncpy(s_m.m3, "爆擊 —", sizeof(s_m.m3) - 1);
    strncpy(s_m.m4, "斷法 —", sizeof(s_m.m4) - 1);
    strncpy(s_m.fish_state, "待命中", sizeof(s_m.fish_state) - 1);
    s_m.fish_thr = 60;
    s_kb_msg_col = COL_CYAN;
    s_dirty = true;
}

static void wake_from_screensaver(void)
{
    if (cyd_screensaver_is_active()) {
        cyd_screensaver_stop();
    }
    s_manual_screensaver = false;
    cyd_display_notify_activity();
    s_dirty = true;
}

void cyd_ui_on_json(const char *json_str, bool from_usb)
{
    cJSON *root = cJSON_Parse(json_str);
    if (!root) return;

    const cJSON *cmd_it = cJSON_GetObjectItemCaseSensitive(root, "cmd");
    const char *cmd = (cJSON_IsString(cmd_it) && cmd_it->valuestring) ? cmd_it->valuestring : "";

    if (strcmp(cmd, "touch_cal") == 0) {
        wake_from_screensaver();
        s_need_touch_cal = true;
        cJSON_Delete(root);
        return;
    }

    if (strcmp(cmd, "screensaver") == 0) {
        cyd_display_notify_activity();
        s_ui_mode = UI_MODE_MAIN;
        s_manual_screensaver = true;
        cyd_screensaver_start();
        cJSON_Delete(root);
        return;
    }

    if (strcmp(cmd, "power") == 0) {
        const cJSON *d = cJSON_GetObjectItemCaseSensitive(root, "dim_s");
        const cJSON *sl = cJSON_GetObjectItemCaseSensitive(root, "sleep_s");
        if (cJSON_IsNumber(d) && d->valueint >= 0) s_dim_sec = (uint32_t)d->valueint;
        if (cJSON_IsNumber(sl) && sl->valueint >= 0) s_sleep_sec = (uint32_t)sl->valueint;
        cJSON_Delete(root);
        return;
    }

    if (strcmp(cmd, "wifi_set") == 0) {
        wake_from_screensaver();
        char ssid[33] = {0}, pass[65] = {0}, err[64] = {0};
        copy_json_str(root, "ssid", ssid, sizeof(ssid));
        copy_json_str(root, "pass", pass, sizeof(pass));
        bool ok = cyd_comm_set_wifi(ssid, pass, err, sizeof(err));
        if (from_usb) {
            cyd_comm_send_event("wifi_ack", ok ? "ok" : err);
        }
        s_dirty = true;
        cJSON_Delete(root);
        return;
    }

    if (strcmp(cmd, "orient") == 0) {
        wake_from_screensaver();
        const cJSON *ul = cJSON_GetObjectItemCaseSensitive(root, "usb_left");
        bool next_left = cJSON_IsBool(ul) ? cJSON_IsTrue(ul) : !cyd_display_is_usb_left();
        cyd_display_set_usb_left(next_left, true);
        s_dirty = true;
        cJSON_Delete(root);
        return;
    }

    if (strcmp(cmd, "bright") == 0) {
        wake_from_screensaver();
        const cJSON *p = cJSON_GetObjectItemCaseSensitive(root, "pct");
        if (cJSON_IsNumber(p)) {
            cyd_display_set_brightness((uint8_t)p->valueint, true);
            s_dirty = true;
        }
        cJSON_Delete(root);
        return;
    }

    xSemaphoreTake(s_ui_lock, portMAX_DELAY);

    if (strcmp(cmd, "state") == 0) {
        hud_model_t prev = s_m;
        copy_json_str(root, "role", s_m.role, sizeof(s_m.role));
        copy_json_str(root, "spec", s_m.spec, sizeof(s_m.spec));
        copy_json_str(root, "key", s_m.key, sizeof(s_m.key));
        copy_json_str(root, "skill", s_m.skill, sizeof(s_m.skill));
        copy_json_str(root, "scene", s_m.scene, sizeof(s_m.scene));

        const cJSON *it;
        if ((it = cJSON_GetObjectItemCaseSensitive(root, "run")) && cJSON_IsBool(it)) s_m.running = cJSON_IsTrue(it);
        if ((it = cJSON_GetObjectItemCaseSensitive(root, "dry")) && cJSON_IsBool(it)) s_m.dry_run = cJSON_IsTrue(it);
        if ((it = cJSON_GetObjectItemCaseSensitive(root, "aoe")) && cJSON_IsBool(it)) s_m.aoe = cJSON_IsTrue(it);
        if ((it = cJSON_GetObjectItemCaseSensitive(root, "hb")) && cJSON_IsNumber(it)) s_m.hb_state = (uint8_t)it->valueint;
        if ((it = cJSON_GetObjectItemCaseSensitive(root, "id_ok")) && cJSON_IsNumber(it)) s_m.id_state = (uint8_t)it->valueint;
        if ((it = cJSON_GetObjectItemCaseSensitive(root, "fg_ok")) && cJSON_IsNumber(it)) s_m.fg_state = (uint8_t)it->valueint;
        if ((it = cJSON_GetObjectItemCaseSensitive(root, "apm")) && cJSON_IsNumber(it)) s_m.apm = (uint16_t)it->valueint;

        bool active_combat = s_m.running || (strcmp(prev.key, s_m.key) != 0 && strcmp(s_m.key, "—") != 0);
        if (active_combat) {
            wake_from_screensaver();
        }
        if (s_m.running && s_report_pop_until_us > 0 && strcmp(s_m.key, "—") != 0) {
            s_report_pop_until_us = 0;
            s_tab = TAB_COMBAT;
        }
        update_rgb_led_from_model(&s_m);
        /* 僅在畫面資料真正變動時才重繪，徹底杜絕心跳封包造成的無效閃爍 */
        if (!cyd_screensaver_is_active() && s_ui_mode == UI_MODE_MAIN &&
            memcmp(&prev, &s_m, sizeof(hud_model_t)) != 0) {
            s_dirty = true;
        }
    } else if (strcmp(cmd, "report") == 0) {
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
        const cJSON *pop = cJSON_GetObjectItemCaseSensitive(root, "pop");
        const cJSON *dur = cJSON_GetObjectItemCaseSensitive(root, "dur_s");
        int dur_s = (cJSON_IsNumber(dur) && dur->valueint > 0) ? dur->valueint : 6;
        if (cJSON_IsBool(pop) && cJSON_IsTrue(pop) && s_tab == TAB_COMBAT) {
            s_prev_tab_before_pop = s_tab;
            s_tab = TAB_REPORT;
            s_report_pop_until_us = esp_timer_get_time() + (int64_t)dur_s * 1000000LL;
        }
        s_dirty = true;
    } else if (strcmp(cmd, "fish") == 0) {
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
        if (s_m.fish_armed) {
            wake_from_screensaver();
            if (s_tab == TAB_COMBAT && !s_m.running) {
                s_tab = TAB_FISH;
            }
        }
        if (!cyd_screensaver_is_active() && s_ui_mode == UI_MODE_MAIN &&
            memcmp(&prev, &s_m, sizeof(hud_model_t)) != 0) {
            s_dirty = true;
        }
    }

    xSemaphoreGive(s_ui_lock);
    cJSON_Delete(root);
}

/* ---------------- 零閃爍分帶合成渲染（12 條 320x20 合成後單次寫入） ---------------- */

static void draw_top_bar_band(uint16_t *band, int y0, const hud_model_t *m, const cyd_comm_status_t *cs)
{
    uint16_t hdr_bg = m->aoe ? COL_BG_AOE : COL_BG_HEADER;
    cyd_band_fill_rect(band, y0, 0, 0, 320, 34, hdr_bg);
    cyd_band_fill_rect(band, y0, 0, 33, 320, 1, COL_BORDER);

    bool linked = cs->usb_active || cs->udp_active;
    uint16_t dot_c = linked ? COL_GREEN : (cs->wifi_connected ? COL_CYAN : COL_GOLD);
    cyd_band_fill_rect(band, y0, 7, 12, 8, 8, dot_c);

    char title[128];
    const char *link_tag = cs->usb_active ? "[USB]" : (cs->udp_active ? "[WiFi]" : "");
    snprintf(title, sizeof(title), "%s · %s %s", m->role, m->spec, link_tag);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 20, 9, title, COL_WHITE, false, 190);

    uint16_t pill_bg = m->aoe ? COL_ORANGE : COL_ACCENT;
    cyd_band_draw_card(band, y0, 214, 4, 102, 26, pill_bg, COL_WHITE);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 214, 4, 102, 26,
                               m->aoe ? "★ 群怪AoE" : "● 單體ST", COL_WHITE, false);
}

static void draw_bottom_tabs_band(uint16_t *band, int y0, cyd_tab_t active)
{
    static const char *labels[4] = { "實戰", "戰報", "釣魚", "系統" };
    cyd_band_fill_rect(band, y0, 0, 198, 320, 42, COL_BG_TAB);
    cyd_band_fill_rect(band, y0, 0, 198, 320, 1, COL_BORDER);

    for (int i = 0; i < 4; i++) {
        int bx = i * 80;
        bool sel = ((int)active == i);
        uint16_t bg = sel ? COL_BG_BTN : COL_BG_TAB;
        uint16_t fg = sel ? COL_WHITE : COL_MUTED;
        cyd_band_fill_rect(band, y0, bx + 1, 199, 78, 40, bg);
        if (sel) {
            cyd_band_fill_rect(band, y0, bx + 8, 199, 64, 3, COL_CYAN);
        }
        if (i > 0) {
            cyd_band_fill_rect(band, y0, bx, 204, 1, 30, COL_BORDER);
        }
        cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, bx, 201, 80, 38, labels[i], fg, true);
    }
}

static void draw_tab_combat_band(uint16_t *band, int y0, const hud_model_t *m)
{
    uint16_t left_border = m->running ? (m->dry_run ? COL_GOLD : COL_GREEN) : COL_BORDER;
    cyd_band_draw_card(band, y0, 4, 38, 112, 116, COL_BG_CARD, left_border);

    const char *run_txt = m->running ? (m->dry_run ? "● 模擬中" : "● 戰鬥監控") : "▶ 點此啟動";
    uint16_t run_col = m->running ? (m->dry_run ? COL_GOLD : COL_GREEN) : COL_CYAN;
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 6, 42, 108, 20, run_txt, run_col, false);

    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 6, 68, 108, 30, m->key, COL_GOLD, true);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 6, 104, 108, 22, m->skill, COL_WHITE, false);

    char apm_txt[28];
    snprintf(apm_txt, sizeof(apm_txt), "APM %u", (unsigned)m->apm);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 6, 128, 108, 18, apm_txt, COL_MUTED, false);

    cyd_band_draw_card(band, y0, 4, 158, 112, 36, COL_RED, COL_WHITE);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 4, 158, 112, 36, "■ 緊急停止", COL_WHITE, false);

    cyd_band_draw_card(band, y0, 120, 38, 196, 52, COL_BG_CARD, COL_BORDER);
    const char *hb_s = (m->hb_state == 1) ? "心跳:正常" : (m->hb_state == 3 ? "心跳:失聯!" : "心跳:待命");
    uint16_t hb_c = (m->hb_state == 1) ? COL_GREEN : (m->hb_state == 3 ? COL_RED : COL_MUTED);
    const char *id_s = (m->id_state == 1) ? "身分:吻合" : (m->id_state == 2 ? "身分:不符!" : "身分:未開");
    uint16_t id_c = (m->id_state == 1) ? COL_GREEN : (m->id_state == 2 ? COL_RED : COL_MUTED);
    const char *fg_s = (m->fg_state == 1) ? "前景:魔獸中" : (m->fg_state == 2 ? "前景:已暫停送鍵" : "前景守衛:關閉");
    uint16_t fg_c = (m->fg_state == 1) ? COL_CYAN : (m->fg_state == 2 ? COL_GOLD : COL_MUTED);

    cyd_font_blend_band(band, y0, CYD_BAND_H, 127, 44, hb_s, hb_c, false, 92);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 222, 44, id_s, id_c, false, 90);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 127, 66, fg_s, fg_c, false, 182);

    cyd_band_draw_card(band, y0, 120, 94, 196, 58, COL_BG_CARD, COL_BORDER);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 127, 100, m->m1, COL_GREEN, false, 92);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 222, 100, m->m3, COL_GOLD, false, 90);
    if (m->s_name[0][0]) {
        char top_sp[96];
        snprintf(top_sp, sizeof(top_sp), "主力：%s %s", m->s_name[0], m->s_dmg[0]);
        cyd_font_blend_band(band, y0, CYD_BAND_H, 127, 124, top_sp, COL_CYAN, false, 182);
    } else {
        cyd_font_blend_band(band, y0, CYD_BAND_H, 127, 124, "點此查看詳細技能傷害圖 →", COL_MUTED, false, 182);
    }

    static const char *sc_ids[3] = { "solo", "dungeon", "dummy" };
    static const char *sc_lbl[3] = { "單刷", "副本", "木樁" };
    for (int i = 0; i < 3; i++) {
        int sx = 120 + i * 66;
        int sw = (i == 2) ? 64 : 62;
        bool active = (strcmp(m->scene, sc_ids[i]) == 0);
        uint16_t bg = active ? COL_ACCENT : COL_BG_BTN;
        uint16_t bd = active ? COL_CYAN : COL_BORDER;
        cyd_band_draw_card(band, y0, sx, 158, sw, 36, bg, bd);
        cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, sx, 158, sw, 36, sc_lbl[i], COL_WHITE, false);
    }
}

static void draw_tab_report_band(uint16_t *band, int y0, const hud_model_t *m)
{
    const char *metrics[4] = { m->m1, m->m2, m->m3, m->m4 };
    const uint16_t mcols[4] = { COL_GREEN, COL_CYAN, COL_GOLD, COL_PINK };
    for (int i = 0; i < 4; i++) {
        int bx = 4 + (i % 2) * 158;
        int by = 38 + (i / 2) * 27;
        cyd_band_draw_card(band, y0, bx, by, 154, 24, COL_BG_CARD, COL_BORDER);
        cyd_font_blend_band(band, y0, CYD_BAND_H, bx + 7, by + 4, metrics[i], mcols[i], false, 140);
    }

    cyd_band_draw_card(band, y0, 4, 94, 312, 100, COL_BG_CARD, COL_BORDER);
    if (!m->s_name[0][0]) {
        cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 4, 130, 312, 24,
                                   "尚無戰後技能統計（打完一場自動更新）", COL_MUTED, false);
        return;
    }
    for (int i = 0; i < 4; i++) {
        if (!m->s_name[i][0]) break;
        int ry = 99 + i * 23;
        cyd_font_blend_band(band, y0, CYD_BAND_H, 10, ry, m->s_name[i], COL_WHITE, false, 84);
        cyd_band_fill_rect(band, y0, 98, ry + 3, 144, 12, COL_BG_APP);
        int fill_w = (144 * m->s_pct[i]) / 100;
        if (fill_w < 3 && m->s_pct[i] > 0) fill_w = 3;
        cyd_band_fill_rect(band, y0, 98, ry + 3, fill_w, 12, mcols[i]);
        cyd_font_blend_band(band, y0, CYD_BAND_H, 248, ry, m->s_dmg[i], mcols[i], false, 64);
    }
}

static void draw_tab_fish_band(uint16_t *band, int y0, const hud_model_t *m)
{
    cyd_band_draw_card(band, y0, 4, 38, 312, 52, COL_BG_CARD, m->fish_armed ? COL_GREEN : COL_BORDER);
    char hdr[128];
    snprintf(hdr, sizeof(hdr), "狀態：%s   音量 %u / 峰值 %u (門檻 %u)",
             m->fish_state, (unsigned)m->fish_lvl, (unsigned)m->fish_pk, (unsigned)m->fish_thr);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 10, 43, hdr, m->fish_armed ? COL_GREEN : COL_CYAN, false, 298);

    uint32_t max_v = m->fish_thr > 0 ? (uint32_t)m->fish_thr * 2U : 120U;
    if (m->fish_pk > max_v) max_v = m->fish_pk;
    cyd_band_fill_rect(band, y0, 10, 66, 298, 16, COL_BG_APP);
    int pk_w = (int)((298ULL * m->fish_pk) / max_v);
    int thr_x = 10 + (int)((298ULL * m->fish_thr) / max_v);
    if (pk_w > 298) pk_w = 298;
    cyd_band_fill_rect(band, y0, 10, 66, pk_w, 16, (m->fish_pk >= m->fish_thr) ? COL_GOLD : COL_CYAN);
    if (thr_x >= 10 && thr_x <= 306) {
        cyd_band_fill_rect(band, y0, thr_x, 64, 2, 20, COL_RED);
    }

    cyd_band_draw_card(band, y0, 4, 94, 312, 58, COL_BG_CARD, COL_BORDER);
    char st_line[128];
    snprintf(st_line, sizeof(st_line), "甩竿：%u 次  ｜  上鉤：%u 次  ｜  成功率：%s",
             (unsigned)m->fish_casts, (unsigned)m->fish_catches,
             m->fish_rate[0] ? m->fish_rate : "—");
    cyd_font_blend_band(band, y0, CYD_BAND_H, 10, 101, st_line, COL_WHITE, false, 298);

    char loot_line[128];
    snprintf(loot_line, sizeof(loot_line), "最新拾取：%s", m->fish_loot[0] ? m->fish_loot : "（尚無拾取紀錄）");
    cyd_font_blend_band(band, y0, CYD_BAND_H, 10, 126, loot_line, COL_GOLD, false, 298);

    cyd_band_draw_card(band, y0, 4, 158, 100, 36, COL_RED, COL_WHITE);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 4, 158, 100, 36, "■ 遠端停釣", COL_WHITE, false);

    cyd_band_draw_card(band, y0, 110, 158, 100, 36, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 110, 158, 100, 36, "測試上釣餌", COL_WHITE, false);

    cyd_band_draw_card(band, y0, 216, 158, 100, 36, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 216, 158, 100, 36, "測試開箱子", COL_WHITE, false);
}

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
        snprintf(l2, sizeof(l2), "熱點 %s (192.168.4.1)", cs->ap_ssid);
    } else {
        snprintf(l2, sizeof(l2), "點右側按鈕用小鍵盤連 Wi-Fi");
    }
    cyd_font_blend_band(band, y0, CYD_BAND_H, 10, 45, l1, COL_CYAN, false, 212);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 10, 69, l2, COL_WHITE, false, 212);

    /* 右側專屬「Wi-Fi 設定 (含小鍵盤)」大按鈕 (x=232..316, y=38..94) */
    cyd_band_draw_card(band, y0, 232, 38, 84, 56, COL_BG_BTN, COL_CYAN);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 232, 42, 84, 24, "Wi-Fi", COL_CYAN, false);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 232, 65, 84, 22, "鍵盤設定", COL_WHITE, false);

    /* 螢幕方向一鍵 180° 切換大按鈕 (y=98..142) */
    bool ul = cyd_display_is_usb_left();
    const char *dir_txt = ul ? "↔ 螢幕方向：目前【USB 線朝左】（點此翻轉朝右）"
                             : "↔ 螢幕方向：目前【USB 線朝右】（點此翻轉朝左）";
    cyd_band_draw_card(band, y0, 4, 98, 312, 44, COL_ACCENT, COL_CYAN);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 4, 98, 312, 44, dir_txt, COL_WHITE, false);

    /* 背光亮度調整、魔獸屏保預覽與觸控校正按鈕 (y=148..192) */
    cyd_band_draw_card(band, y0, 4, 148, 42, 44, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 4, 148, 42, 44, "－暗", COL_WHITE, false);

    char br_txt[32];
    snprintf(br_txt, sizeof(br_txt), "%u%%", (unsigned)cyd_display_get_brightness());
    cyd_band_draw_card(band, y0, 49, 148, 54, 44, COL_BG_CARD, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 49, 148, 54, 44, br_txt, COL_GOLD, false);

    cyd_band_draw_card(band, y0, 106, 148, 42, 44, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 106, 148, 42, 44, "＋亮", COL_WHITE, false);

    cyd_band_draw_card(band, y0, 152, 148, 78, 44, COL_BG_BTN, COL_CYAN);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 152, 148, 78, 44, "★屏保", COL_CYAN, false);

    cyd_band_draw_card(band, y0, 234, 148, 82, 44, COL_BG_BTN, COL_GOLD);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 234, 148, 82, 44, "觸控校正", COL_GOLD, false);
}

/* ---------------- Wi-Fi 觸控小鍵盤與熱點選擇渲染 ---------------- */

static const char *s_kb_rows[3][3] = {
    { "qwertyuiop", "asdfghjkl\b", "^zxcvbnm.-" }, /* Layer 0: 小寫 */
    { "QWERTYUIOP", "ASDFGHJKL\b", "vZXCVBNM,_" }, /* Layer 1: 大寫 */
    { "1234567890", "!@#$%^&*()", "-_=+[];:\b" }, /* Layer 2: 數字與符號（註：第3列第10鍵為退格） */
};

static void draw_wifi_kb_band(uint16_t *band, int y0)
{
    /* 頂部標題列 (y=0..30) */
    cyd_band_fill_rect(band, y0, 0, 0, 320, 30, COL_BG_HEADER);
    cyd_band_fill_rect(band, y0, 0, 29, 320, 1, COL_BORDER);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 8, 7, "Wi-Fi 鍵盤配網", COL_WHITE, false, 130);

    cyd_band_draw_card(band, y0, 144, 3, 94, 24, COL_BG_BTN, COL_CYAN);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 144, 3, 94, 24, "掃描熱點", COL_CYAN, false);

    cyd_band_draw_card(band, y0, 244, 3, 70, 24, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 244, 3, 70, 24, "返回", COL_WHITE, false);

    /* SSID 輸入框 (y=33..59) */
    cyd_band_draw_card(band, y0, 4, 33, 312, 26, COL_BG_CARD, !s_kb_edit_pass ? COL_CYAN : COL_BORDER);
    char ssid_disp[64];
    snprintf(ssid_disp, sizeof(ssid_disp), "名稱: %s%s",
             s_kb_ssid[0] ? s_kb_ssid : "(點此輸入或掃描熱點)",
             !s_kb_edit_pass ? "_" : "");
    cyd_font_blend_band(band, y0, CYD_BAND_H, 10, 38, ssid_disp,
                        s_kb_ssid[0] ? COL_WHITE : COL_MUTED, false, 298);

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
    cyd_font_blend_band(band, y0, CYD_BAND_H, 10, 67, pass_disp,
                        s_kb_pass[0] ? COL_GOLD : COL_MUTED, false, 178);

    cyd_band_draw_card(band, y0, 198, 62, 38, 26, s_kb_show_pass ? COL_ACCENT : COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 198, 62, 38, 26, s_kb_show_pass ? "隱" : "顯", COL_WHITE, false);

    cyd_band_draw_card(band, y0, 240, 62, 76, 26, COL_GREEN, COL_WHITE);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 240, 62, 76, 26, "✓ 連線", COL_WHITE, false);

    /* 狀態提示列 (y=90..107) */
    if (s_kb_msg[0]) {
        cyd_font_blend_band(band, y0, CYD_BAND_H, 8, 90, s_kb_msg, s_kb_msg_col, false, 304);
    } else {
        cyd_font_blend_band(band, y0, CYD_BAND_H, 8, 90,
                            "點上方框切換「名稱／密碼」，輸入完按右上綠色連線", COL_MUTED, false, 304);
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
            uint16_t kfg = COL_WHITE;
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
            cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, kx, ky, 30, 29, lbl, kfg, false);
        }
    }

    /* 第 4 排功能鍵 (y=206..237) */
    const char *mode_lbl = (s_kb_layer == 2) ? "abc" : "123";
    cyd_band_draw_card(band, y0, 3, 206, 52, 31, COL_ACCENT, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 3, 206, 52, 31, mode_lbl, COL_WHITE, false);

    const char *sym1 = (s_kb_layer == 2) ? "/" : "_";
    cyd_band_draw_card(band, y0, 58, 206, 34, 31, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 58, 206, 34, 31, sym1, COL_WHITE, false);

    cyd_band_draw_card(band, y0, 95, 206, 94, 31, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 95, 206, 94, 31, "空白鍵", COL_MUTED, false);

    const char *sym2 = (s_kb_layer == 2) ? "?" : "@";
    cyd_band_draw_card(band, y0, 192, 206, 34, 31, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 192, 206, 34, 31, sym2, COL_WHITE, false);

    cyd_band_draw_card(band, y0, 229, 206, 42, 31, COL_BG_BTN, COL_GOLD);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 229, 206, 42, 31, "清空", COL_GOLD, false);

    cyd_band_draw_card(band, y0, 274, 206, 43, 31, COL_GREEN, COL_WHITE);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 274, 206, 43, 31, "連", COL_WHITE, false);
}

static void draw_wifi_scan_band(uint16_t *band, int y0)
{
    cyd_band_fill_rect(band, y0, 0, 0, 320, 32, COL_BG_HEADER);
    cyd_band_fill_rect(band, y0, 0, 31, 320, 1, COL_BORDER);
    cyd_font_blend_band(band, y0, CYD_BAND_H, 8, 8, "選擇附近的 2.4G Wi-Fi", COL_WHITE, false, 168);

    cyd_band_draw_card(band, y0, 180, 4, 66, 24, COL_BG_BTN, COL_CYAN);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 180, 4, 66, 24, "重掃", COL_CYAN, false);

    cyd_band_draw_card(band, y0, 250, 4, 64, 24, COL_BG_BTN, COL_BORDER);
    cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 250, 4, 64, 24, "返回", COL_WHITE, false);

    if (s_scan_count <= 0) {
        cyd_font_blend_in_box_band(band, y0, CYD_BAND_H, 10, 110, 300, 24,
                                   "未掃描到 2.4GHz 熱點，請按重掃或返回手輸", COL_GOLD, false);
        return;
    }

    for (int i = 0; i < s_scan_count && i < 5; i++) {
        int ry = 38 + i * 39;
        cyd_band_draw_card(band, y0, 6, ry, 308, 35, COL_BG_CARD, COL_BORDER);
        cyd_font_blend_band(band, y0, CYD_BAND_H, 14, ry + 9, s_scan_aps[i].ssid, COL_WHITE, false, 210);
        char info[32];
        snprintf(info, sizeof(info), "%s %ddBm", s_scan_aps[i].open ? "開放" : "鎖定", (int)s_scan_aps[i].rssi);
        cyd_font_blend_band(band, y0, CYD_BAND_H, 232, ry + 9, info,
                            s_scan_aps[i].open ? COL_GREEN : COL_CYAN, false, 78);
    }
}

static void render_full_ui(void)
{
    uint16_t *band = cyd_display_band_buf();
    hud_model_t snap;
    ui_mode_t mode;
    cyd_tab_t tab;

    xSemaphoreTake(s_ui_lock, portMAX_DELAY);
    snap = s_m;
    mode = s_ui_mode;
    tab = s_tab;
    xSemaphoreGive(s_ui_lock);

    cyd_comm_status_t cs = {0};
    if (mode == UI_MODE_MAIN) {
        cyd_comm_get_status(&cs);
        s_last_sys_cs = cs;
    }

    for (int y0 = 0; y0 < CYD_SCREEN_H; y0 += CYD_BAND_H) {
        for (int i = 0; i < CYD_SCREEN_W * CYD_BAND_H; i++) {
            band[i] = COL_BG_APP;
        }
        if (mode == UI_MODE_WIFI_KB) {
            draw_wifi_kb_band(band, y0);
        } else if (mode == UI_MODE_WIFI_SCAN) {
            draw_wifi_scan_band(band, y0);
        } else {
            draw_top_bar_band(band, y0, &snap, &cs);
            switch (tab) {
                case TAB_COMBAT: draw_tab_combat_band(band, y0, &snap); break;
                case TAB_REPORT: draw_tab_report_band(band, y0, &snap); break;
                case TAB_FISH:   draw_tab_fish_band(band, y0, &snap);   break;
                case TAB_SYS:    draw_tab_sys_band(band, y0, &cs);      break;
            }
            draw_bottom_tabs_band(band, y0, tab);
        }
        cyd_blit_pixels(0, y0, CYD_SCREEN_W, CYD_BAND_H, band);
    }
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
    render_full_ui();
    s_scan_count = cyd_comm_scan_wifi(s_scan_aps, 5);
    s_dirty = true;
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
            s_kb_layer = (s_kb_layer == 2) ? 0 : 2;
        } else if (hit_box(x, y, 58, 206, 34, 32)) {
            kb_append_char((s_kb_layer == 2) ? '/' : '_');
        } else if (hit_box(x, y, 95, 206, 94, 32)) {
            kb_append_char(' ');
        } else if (hit_box(x, y, 192, 206, 34, 32)) {
            kb_append_char((s_kb_layer == 2) ? '?' : '@');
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
            strncpy(s_kb_ssid, s_scan_aps[i].ssid, sizeof(s_kb_ssid) - 1);
            s_kb_ssid[sizeof(s_kb_ssid) - 1] = '\0';
            s_kb_pass[0] = '\0';
            s_kb_edit_pass = true;
            s_kb_msg[0] = '\0';
            s_ui_mode = UI_MODE_WIFI_KB;
            s_dirty = true;
            return;
        }
    }
}

static void handle_touch(int x, int y)
{
    if (cyd_display_is_dimmed_or_sleeping()) {
        cyd_display_notify_activity();
        return;
    }
    cyd_display_notify_activity();

    if (s_ui_mode == UI_MODE_WIFI_KB) {
        handle_touch_wifi_kb(x, y);
        return;
    }
    if (s_ui_mode == UI_MODE_WIFI_SCAN) {
        handle_touch_wifi_scan(x, y);
        return;
    }

    if (y >= 198) {
        int idx = x / 80;
        if (idx >= 0 && idx < 4) {
            s_report_pop_until_us = 0;
            if ((int)s_tab != idx) {
                s_tab = (cyd_tab_t)idx;
                s_dirty = true;
            }
        }
        return;
    }

    if (hit_box(x, y, 210, 0, 110, 34)) {
        cyd_comm_send_event("toggle_aoe", NULL);
        return;
    }

    if (s_tab == TAB_COMBAT) {
        if (hit_box(x, y, 4, 38, 112, 116)) {
            cyd_comm_send_event("toggle_combat", NULL);
        } else if (hit_box(x, y, 4, 158, 112, 36)) {
            cyd_comm_send_event("emergency_stop", NULL);
        } else if (hit_box(x, y, 120, 94, 196, 58)) {
            s_tab = TAB_REPORT;
            s_dirty = true;
        } else if (hit_box(x, y, 120, 158, 62, 36)) {
            cyd_comm_send_event("set_scene", "solo");
        } else if (hit_box(x, y, 186, 158, 62, 36)) {
            cyd_comm_send_event("set_scene", "dungeon");
        } else if (hit_box(x, y, 252, 158, 64, 36)) {
            cyd_comm_send_event("set_scene", "dummy");
        }
    } else if (s_tab == TAB_FISH) {
        if (hit_box(x, y, 4, 158, 100, 36)) {
            cyd_comm_send_event("fish_stop", NULL);
        } else if (hit_box(x, y, 110, 158, 100, 36)) {
            cyd_comm_send_event("fish_lure", NULL);
        } else if (hit_box(x, y, 216, 158, 100, 36)) {
            cyd_comm_send_event("fish_open", NULL);
        }
    } else if (s_tab == TAB_SYS) {
        if (hit_box(x, y, 232, 38, 84, 56)) {
            open_wifi_keyboard();
        } else if (hit_box(x, y, 4, 98, 312, 44)) {
            cyd_display_set_usb_left(!cyd_display_is_usb_left(), true);
            s_dirty = true;
        } else if (hit_box(x, y, 4, 148, 42, 44)) {
            int b = (int)cyd_display_get_brightness() - 15;
            if (b < 10) b = 10;
            cyd_display_set_brightness((uint8_t)b, true);
            s_dirty = true;
        } else if (hit_box(x, y, 106, 148, 42, 44)) {
            int b = (int)cyd_display_get_brightness() + 15;
            if (b > 100) b = 100;
            cyd_display_set_brightness((uint8_t)b, true);
            s_dirty = true;
        } else if (hit_box(x, y, 152, 148, 78, 44)) {
            s_manual_screensaver = true;
            cyd_screensaver_start();
        } else if (hit_box(x, y, 234, 148, 82, 44)) {
            s_need_touch_cal = true;
        }
    }
}

void cyd_ui_tick(void)
{
    int64_t now = esp_timer_get_time();

    if (cyd_touch_poll_boot_button()) {
        s_need_touch_cal = true;
    }

    if (s_need_touch_cal) {
        s_need_touch_cal = false;
        s_ui_mode = UI_MODE_MAIN;
        wake_from_screensaver();
        cyd_touch_run_calibration();
        s_last_touch_us = esp_timer_get_time();
        s_dirty = true;
        return;
    }

    cyd_display_power_tick(s_dim_sec, s_sleep_sec);

    if (cyd_screensaver_is_active() || cyd_display_is_sleeping()) {
        if ((now - s_last_touch_us) >= 320000LL && cyd_touch_is_pressed()) {
            s_last_touch_us = now;
            wake_from_screensaver();
            render_full_ui();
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

    /* 使用者正在觸控小鍵盤輸入 Wi-Fi 密碼時，不自動跳轉螢幕保護 */
    if (s_ui_mode == UI_MODE_MAIN && s_dim_sec > 0 && !s_m.running && !s_m.fish_armed &&
        cyd_display_idle_seconds() >= s_dim_sec) {
        cyd_screensaver_start();
        s_last_ss_frame_us = now;
        cyd_screensaver_tick_and_draw();
        return;
    }

    if (s_report_pop_until_us > 0 && now >= s_report_pop_until_us) {
        s_report_pop_until_us = 0;
        if (s_tab == TAB_REPORT && s_ui_mode == UI_MODE_MAIN) {
            s_tab = s_prev_tab_before_pop;
            s_dirty = true;
        }
    }

    cyd_touch_point_t pt;
    if ((now - s_last_touch_us) >= 240000LL && cyd_touch_read(&pt)) {
        s_last_touch_us = now;
        handle_touch(pt.x, pt.y);
    }

    /* 系統分頁每 2 秒僅在網路／USB 狀態真正改變時才重繪 */
    if (s_ui_mode == UI_MODE_MAIN && s_tab == TAB_SYS && !cyd_screensaver_is_active() &&
        (now - s_last_status_refresh_us) >= 2000000LL) {
        s_last_status_refresh_us = now;
        cyd_comm_status_t cur_cs = {0};
        cyd_comm_get_status(&cur_cs);
        if (memcmp(&cur_cs, &s_last_sys_cs, sizeof(cur_cs)) != 0) {
            s_dirty = true;
        }
    }

    if (s_dirty && !cyd_screensaver_is_active()) {
        s_dirty = false;
        render_full_ui();
    }
}
