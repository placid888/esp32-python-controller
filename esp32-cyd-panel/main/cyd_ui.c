/**
 * @file cyd_ui.c
 * @brief CYD 320x240 抗鋸齒繁體中文全螢幕觸控戰術儀表板實作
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
static int64_t s_report_pop_until_us = 0;
static bool s_dirty = true;
static bool s_need_touch_cal = false;
static bool s_manual_screensaver = false;
static int64_t s_last_touch_us = 0;
static int64_t s_last_status_refresh_us = 0;
static int64_t s_last_ss_frame_us = 0;
static uint32_t s_dim_sec = 60;
static uint32_t s_sleep_sec = 300;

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
        cyd_display_set_rgb(true, false, false);  /* 異常／職業不符：紅燈 */
    } else if (!m->running) {
        cyd_display_set_rgb(false, false, false); /* 待命：關燈不刺眼 */
    } else if (m->aoe) {
        cyd_display_set_rgb(true, true, false);   /* AoE 群怪：琥珀黃橘燈 */
    } else {
        cyd_display_set_rgb(false, true, false);  /* 單體戰鬥中：綠燈 */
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
            char ack[160];
            if (ok) snprintf(ack, sizeof(ack), "{\"cyd_ack\":\"wifi_saved\",\"ok\":true,\"ssid\":\"%s\"}", ssid);
            else snprintf(ack, sizeof(ack), "{\"cyd_ack\":\"wifi_saved\",\"ok\":false,\"err\":\"%s\"}", err);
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
        char prev_key[16];
        strncpy(prev_key, s_m.key, sizeof(prev_key));
        prev_key[sizeof(prev_key) - 1] = '\0';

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

        bool active_combat = s_m.running || (strcmp(prev_key, s_m.key) != 0 && strcmp(s_m.key, "—") != 0);
        if (active_combat) {
            wake_from_screensaver();
        }
        /* 新一波開打時，若原本處於戰報自動彈出頁，自動切回實戰頁 */
        if (s_m.running && s_report_pop_until_us > 0 && strcmp(s_m.key, "—") != 0) {
            s_report_pop_until_us = 0;
            s_tab = TAB_COMBAT;
        }
        update_rgb_led_from_model(&s_m);
        if (!cyd_screensaver_is_active()) {
            s_dirty = true;
        }
    } else if (strcmp(cmd, "report") == 0) {
        wake_from_screensaver();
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
        if (!cyd_screensaver_is_active()) {
            s_dirty = true;
        }
    }

    xSemaphoreGive(s_ui_lock);
    cJSON_Delete(root);
}

/* ---------------- 畫面渲染（320x240 全彩抗鋸齒繁體中文） ---------------- */

static void draw_top_bar(const hud_model_t *m, const cyd_comm_status_t *cs)
{
    uint16_t hdr_bg = m->aoe ? COL_BG_AOE : COL_BG_HEADER;
    cyd_fill_rect(0, 0, 320, 34, hdr_bg);
    cyd_fill_rect(0, 33, 320, 1, COL_BORDER);

    /* 左側連線燈 + 角色與專精 */
    bool linked = cs->usb_active || cs->udp_active;
    uint16_t dot_c = linked ? COL_GREEN : (cs->wifi_connected ? COL_CYAN : COL_GOLD);
    cyd_fill_rect(7, 12, 8, 8, dot_c);

    char title[128];
    const char *link_tag = cs->usb_active ? "[USB]" : (cs->udp_active ? "[WiFi]" : "");
    snprintf(title, sizeof(title), "%s · %s %s", m->role, m->spec, link_tag);
    cyd_font_draw_utf8(20, 9, title, COL_WHITE, hdr_bg, false, 190);

    /* 右上角可點擊「單體 / 群怪 AoE」切換膠囊 (x=214..316, y=4..30) */
    uint16_t pill_bg = m->aoe ? COL_ORANGE : COL_ACCENT;
    cyd_draw_card(214, 4, 102, 26, pill_bg, COL_WHITE);
    cyd_font_draw_in_box(214, 4, 102, 26, m->aoe ? "★ 群怪AoE" : "● 單體ST", COL_WHITE, pill_bg, false);
}

static void draw_bottom_tabs(cyd_tab_t active)
{
    static const char *labels[4] = { "實戰", "戰報", "釣魚", "系統" };
    cyd_fill_rect(0, 198, 320, 42, COL_BG_TAB);
    cyd_fill_rect(0, 198, 320, 1, COL_BORDER);

    for (int i = 0; i < 4; i++) {
        int bx = i * 80;
        bool sel = ((int)active == i);
        uint16_t bg = sel ? COL_BG_BTN : COL_BG_TAB;
        uint16_t fg = sel ? COL_WHITE : COL_MUTED;
        cyd_fill_rect(bx + 1, 199, 78, 40, bg);
        if (sel) {
            cyd_fill_rect(bx + 8, 199, 64, 3, COL_CYAN);
        }
        if (i > 0) {
            cyd_fill_rect(bx, 204, 1, 30, COL_BORDER);
        }
        cyd_font_draw_in_box(bx, 201, 80, 38, labels[i], fg, bg, true);
    }
}

static void draw_tab_combat(const hud_model_t *m)
{
    /* 左側大按鍵與啟動觸控卡 (x=4..116, y=38..154) */
    uint16_t left_border = m->running ? (m->dry_run ? COL_GOLD : COL_GREEN) : COL_BORDER;
    cyd_draw_card(4, 38, 112, 116, COL_BG_CARD, left_border);

    const char *run_txt = m->running ? (m->dry_run ? "● 模擬中" : "● 戰鬥監控") : "▶ 點此啟動";
    uint16_t run_col = m->running ? (m->dry_run ? COL_GOLD : COL_GREEN) : COL_CYAN;
    cyd_font_draw_in_box(6, 42, 108, 20, run_txt, run_col, COL_BG_CARD, false);

    /* 中央放大顯示目前送出按鍵 */
    cyd_font_draw_in_box(6, 68, 108, 30, m->key, COL_GOLD, COL_BG_CARD, true);
    cyd_font_draw_in_box(6, 104, 108, 22, m->skill, COL_WHITE, COL_BG_CARD, false);

    char apm_txt[28];
    snprintf(apm_txt, sizeof(apm_txt), "APM %u", (unsigned)m->apm);
    cyd_font_draw_in_box(6, 128, 108, 18, apm_txt, COL_MUTED, COL_BG_CARD, false);

    /* 左下獨立急停大按鈕 (x=4..116, y=158..194) */
    cyd_draw_card(4, 158, 112, 36, COL_RED, COL_WHITE);
    cyd_font_draw_in_box(4, 158, 112, 36, "■ 緊急停止", COL_WHITE, COL_RED, false);

    /* 右上：三大安全防護燈號卡 (x=120..316, y=38..90) */
    cyd_draw_card(120, 38, 196, 52, COL_BG_CARD, COL_BORDER);
    const char *hb_s = (m->hb_state == 1) ? "心跳:正常" : (m->hb_state == 3 ? "心跳:失聯!" : "心跳:待命");
    uint16_t hb_c = (m->hb_state == 1) ? COL_GREEN : (m->hb_state == 3 ? COL_RED : COL_MUTED);
    const char *id_s = (m->id_state == 1) ? "身分:吻合" : (m->id_state == 2 ? "身分:不符!" : "身分:未開");
    uint16_t id_c = (m->id_state == 1) ? COL_GREEN : (m->id_state == 2 ? COL_RED : COL_MUTED);
    const char *fg_s = (m->fg_state == 1) ? "前景:魔獸中" : (m->fg_state == 2 ? "前景:已暫停送鍵" : "前景守衛:關閉");
    uint16_t fg_c = (m->fg_state == 1) ? COL_CYAN : (m->fg_state == 2 ? COL_GOLD : COL_MUTED);

    cyd_font_draw_utf8(127, 44, hb_s, hb_c, COL_BG_CARD, false, 92);
    cyd_font_draw_utf8(222, 44, id_s, id_c, COL_BG_CARD, false, 90);
    cyd_font_draw_utf8(127, 66, fg_s, fg_c, COL_BG_CARD, false, 182);

    /* 右中：同屏戰報摘要卡（點擊可切至完整戰報頁）(x=120..316, y=94..152) */
    cyd_draw_card(120, 94, 196, 58, COL_BG_CARD, COL_BORDER);
    cyd_font_draw_utf8(127, 100, m->m1, COL_GREEN, COL_BG_CARD, false, 92);
    cyd_font_draw_utf8(222, 100, m->m3, COL_GOLD, COL_BG_CARD, false, 90);
    if (m->s_name[0][0]) {
        char top_sp[96];
        snprintf(top_sp, sizeof(top_sp), "主力：%s %s", m->s_name[0], m->s_dmg[0]);
        cyd_font_draw_utf8(127, 124, top_sp, COL_CYAN, COL_BG_CARD, false, 182);
    } else {
        cyd_font_draw_utf8(127, 124, "點此查看詳細技能傷害圖 →", COL_MUTED, COL_BG_CARD, false, 182);
    }

    /* 右下：3 顆一鍵場景觸控按鈕 (x=120..316, y=158..194) */
    static const char *sc_ids[3] = { "solo", "dungeon", "dummy" };
    static const char *sc_lbl[3] = { "單刷", "副本", "木樁" };
    for (int i = 0; i < 3; i++) {
        int sx = 120 + i * 66;
        int sw = (i == 2) ? 64 : 62;
        bool active = (strcmp(m->scene, sc_ids[i]) == 0);
        uint16_t bg = active ? COL_ACCENT : COL_BG_BTN;
        uint16_t bd = active ? COL_CYAN : COL_BORDER;
        cyd_draw_card(sx, 158, sw, 36, bg, bd);
        cyd_font_draw_in_box(sx, 158, sw, 36, sc_lbl[i], COL_WHITE, bg, false);
    }
}

static void draw_tab_report(const hud_model_t *m)
{
    /* 上半部：4 格自訂戰鬥結算指標 */
    const char *metrics[4] = { m->m1, m->m2, m->m3, m->m4 };
    const uint16_t mcols[4] = { COL_GREEN, COL_CYAN, COL_GOLD, COL_PINK };
    for (int i = 0; i < 4; i++) {
        int bx = 4 + (i % 2) * 158;
        int by = 38 + (i / 2) * 27;
        cyd_draw_card(bx, by, 154, 24, COL_BG_CARD, COL_BORDER);
        cyd_font_draw_utf8(bx + 7, by + 4, metrics[i], mcols[i], COL_BG_CARD, false, 140);
    }

    /* 下半部：前 4 招技能傷害彩色長條圖 (y=94..194) */
    cyd_draw_card(4, 94, 312, 100, COL_BG_CARD, COL_BORDER);
    if (!m->s_name[0][0]) {
        cyd_font_draw_in_box(4, 130, 312, 24, "尚無戰後技能統計（打完一場自動更新）", COL_MUTED, COL_BG_CARD, false);
        return;
    }
    for (int i = 0; i < 4; i++) {
        if (!m->s_name[i][0]) break;
        int ry = 99 + i * 23;
        cyd_font_draw_utf8(10, ry, m->s_name[i], COL_WHITE, COL_BG_CARD, false, 84);

        /* 比例底槽 + 彩色進度條 (x=98..242, w=144) */
        cyd_fill_rect(98, ry + 3, 144, 12, COL_BG_APP);
        int fill_w = (144 * m->s_pct[i]) / 100;
        if (fill_w < 3 && m->s_pct[i] > 0) fill_w = 3;
        cyd_fill_rect(98, ry + 3, fill_w, 12, mcols[i]);

        cyd_font_draw_utf8(248, ry, m->s_dmg[i], mcols[i], COL_BG_CARD, false, 64);
    }
}

static void draw_tab_fish(const hud_model_t *m)
{
    /* 水花音訊條卡片 */
    cyd_draw_card(4, 38, 312, 52, COL_BG_CARD, m->fish_armed ? COL_GREEN : COL_BORDER);
    char hdr[128];
    snprintf(hdr, sizeof(hdr), "狀態：%s   音量 %u / 峰值 %u (門檻 %u)",
             m->fish_state, (unsigned)m->fish_lvl, (unsigned)m->fish_pk, (unsigned)m->fish_thr);
    cyd_font_draw_utf8(10, 43, hdr, m->fish_armed ? COL_GREEN : COL_CYAN, COL_BG_CARD, false, 298);

    uint32_t max_v = m->fish_thr > 0 ? (uint32_t)m->fish_thr * 2U : 120U;
    if (m->fish_pk > max_v) max_v = m->fish_pk;
    cyd_fill_rect(10, 66, 298, 16, COL_BG_APP);
    int pk_w = (int)((298ULL * m->fish_pk) / max_v);
    int thr_x = 10 + (int)((298ULL * m->fish_thr) / max_v);
    if (pk_w > 298) pk_w = 298;
    cyd_fill_rect(10, 66, pk_w, 16, (m->fish_pk >= m->fish_thr) ? COL_GOLD : COL_CYAN);
    if (thr_x >= 10 && thr_x <= 306) {
        cyd_fill_rect(thr_x, 64, 2, 20, COL_RED);
    }

    /* 釣魚統計與最新拾取 */
    cyd_draw_card(4, 94, 312, 58, COL_BG_CARD, COL_BORDER);
    char st_line[128];
    snprintf(st_line, sizeof(st_line), "甩竿：%u 次  ｜  上鉤：%u 次  ｜  成功率：%s",
             (unsigned)m->fish_casts, (unsigned)m->fish_catches,
             m->fish_rate[0] ? m->fish_rate : "—");
    cyd_font_draw_utf8(10, 101, st_line, COL_WHITE, COL_BG_CARD, false, 298);

    char loot_line[128];
    snprintf(loot_line, sizeof(loot_line), "最新拾取：%s", m->fish_loot[0] ? m->fish_loot : "（尚無拾取紀錄）");
    cyd_font_draw_utf8(10, 126, loot_line, COL_GOLD, COL_BG_CARD, false, 298);

    /* 3 顆釣魚遠端觸控按鈕 */
    cyd_draw_card(4, 158, 100, 36, COL_RED, COL_WHITE);
    cyd_font_draw_in_box(4, 158, 100, 36, "■ 遠端停釣", COL_WHITE, COL_RED, false);

    cyd_draw_card(110, 158, 100, 36, COL_BG_BTN, COL_BORDER);
    cyd_font_draw_in_box(110, 158, 100, 36, "測試上釣餌", COL_WHITE, COL_BG_BTN, false);

    cyd_draw_card(216, 158, 100, 36, COL_BG_BTN, COL_BORDER);
    cyd_font_draw_in_box(216, 158, 100, 36, "測試開箱子", COL_WHITE, COL_BG_BTN, false);
}

static void draw_tab_sys(const cyd_comm_status_t *cs)
{
    cyd_draw_card(4, 38, 312, 56, COL_BG_CARD, COL_BORDER);
    char l1[160], l2[160];
    snprintf(l1, sizeof(l1), "USB 有線：%s   ｜   Wi-Fi：%s",
             cs->usb_active ? "已連線 (115200)" : "待命 (插PC即通)",
             cs->wifi_connected ? cs->ssid : (cs->ap_mode ? cs->ap_ssid : "未連線"));
    if (cs->wifi_connected) {
        snprintf(l2, sizeof(l2), "UDP 位址：%s : %d  (訊號 %d dBm)", cs->ip, CYD_UDP_PORT, (int)cs->rssi);
    } else if (cs->ap_mode) {
        snprintf(l2, sizeof(l2), "配網熱點：%s -> 瀏覽器開 192.168.4.1（或由USB寫入）", cs->ap_ssid);
    } else {
        snprintf(l2, sizeof(l2), "可於電腦主控台透過 USB 一鍵寫入家裡 Wi-Fi");
    }
    cyd_font_draw_utf8(10, 45, l1, COL_CYAN, COL_BG_CARD, false, 298);
    cyd_font_draw_utf8(10, 69, l2, COL_WHITE, COL_BG_CARD, false, 298);

    /* 螢幕方向一鍵 180° 切換大按鈕 (y=98..142) */
    bool ul = cyd_display_is_usb_left();
    const char *dir_txt = ul ? "↔ 螢幕方向：目前【USB 線朝左】（點此翻轉朝右）"
                             : "↔ 螢幕方向：目前【USB 線朝右】（點此翻轉朝左）";
    cyd_draw_card(4, 98, 312, 44, COL_ACCENT, COL_CYAN);
    cyd_font_draw_in_box(4, 98, 312, 44, dir_txt, COL_WHITE, COL_ACCENT, false);

    /* 背光亮度調整、魔獸屏保預覽與 4 步觸控校正按鈕 (y=148..194) */
    cyd_draw_card(4, 148, 42, 44, COL_BG_BTN, COL_BORDER);
    cyd_font_draw_in_box(4, 148, 42, 44, "－暗", COL_WHITE, COL_BG_BTN, false);

    char br_txt[32];
    snprintf(br_txt, sizeof(br_txt), "%u%%", (unsigned)cyd_display_get_brightness());
    cyd_draw_card(49, 148, 54, 44, COL_BG_CARD, COL_BORDER);
    cyd_font_draw_in_box(49, 148, 54, 44, br_txt, COL_GOLD, COL_BG_CARD, false);

    cyd_draw_card(106, 148, 42, 44, COL_BG_BTN, COL_BORDER);
    cyd_font_draw_in_box(106, 148, 42, 44, "＋亮", COL_WHITE, COL_BG_BTN, false);

    cyd_draw_card(152, 148, 78, 44, COL_BG_BTN, COL_CYAN);
    cyd_font_draw_in_box(152, 148, 78, 44, "★屏保", COL_CYAN, COL_BG_BTN, false);

    cyd_draw_card(234, 148, 82, 44, COL_BG_BTN, COL_GOLD);
    cyd_font_draw_in_box(234, 148, 82, 44, "觸控校正", COL_GOLD, COL_BG_BTN, false);
}

static void render_full_ui(void)
{
    hud_model_t snap;
    xSemaphoreTake(s_ui_lock, portMAX_DELAY);
    snap = s_m;
    cyd_tab_t tab = s_tab;
    xSemaphoreGive(s_ui_lock);

    cyd_comm_status_t cs;
    cyd_comm_get_status(&cs);

    cyd_fill_rect(0, 34, 320, 164, COL_BG_APP);
    draw_top_bar(&snap, &cs);
    switch (tab) {
        case TAB_COMBAT: draw_tab_combat(&snap); break;
        case TAB_REPORT: draw_tab_report(&snap); break;
        case TAB_FISH:   draw_tab_fish(&snap);   break;
        case TAB_SYS:    draw_tab_sys(&cs);      break;
    }
    draw_bottom_tabs(tab);
}

static bool hit_box(int px, int py, int x, int y, int w, int h)
{
    return px >= x && px < (x + w) && py >= y && py < (y + h);
}

static void handle_touch(int x, int y)
{
    /* 若螢幕正處於省電暗屏／休眠，第一下點擊僅喚醒背光，防止盲點誤觸！ */
    if (cyd_display_is_dimmed_or_sleeping()) {
        cyd_display_notify_activity();
        return;
    }
    cyd_display_notify_activity();

    /* 1. 底部 4 大分頁導覽列 (y = 198..240) */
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

    /* 2. 頂部右上角「單體 / AoE」全域快捷切換徽章 */
    if (hit_box(x, y, 210, 0, 110, 34)) {
        cyd_comm_send_event("toggle_aoe", NULL);
        return;
    }

    /* 3. 各分頁內部全畫面卡片互動 */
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
        if (hit_box(x, y, 4, 98, 312, 44)) {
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

    /* 隨時按一下板載 BOOT 實體鍵 (GPIO 0) 即可免進選單直接校正觸控 */
    if (cyd_touch_poll_boot_button()) {
        s_need_touch_cal = true;
    }

    if (s_need_touch_cal) {
        s_need_touch_cal = false;
        wake_from_screensaver();
        cyd_touch_run_calibration();
        s_last_touch_us = esp_timer_get_time();
        s_dirty = true;
        return;
    }

    cyd_display_power_tick(s_dim_sec, s_sleep_sec);

    /* 若正在播放螢幕保護或處於休眠黑屏，任何輕觸螢幕只負責喚醒回儀表板（不誤觸按鈕） */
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

    /* 閒置達門檻且非戰鬥／非釣魚中：自動啟動魔獸 13 職業對戰螢幕保護 */
    if (s_dim_sec > 0 && !s_m.running && !s_m.fish_armed &&
        cyd_display_idle_seconds() >= s_dim_sec) {
        cyd_screensaver_start();
        s_last_ss_frame_us = now;
        cyd_screensaver_tick_and_draw();
        return;
    }

    /* 戰後自動彈出戰報頁到期時，自動切回實戰頁 */
    if (s_report_pop_until_us > 0 && now >= s_report_pop_until_us) {
        s_report_pop_until_us = 0;
        if (s_tab == TAB_REPORT) {
            s_tab = s_prev_tab_before_pop;
            s_dirty = true;
        }
    }

    /* 觸控偵測（260ms 防彈跳） */
    cyd_touch_point_t pt;
    if ((now - s_last_touch_us) >= 260000LL && cyd_touch_read(&pt)) {
        s_last_touch_us = now;
        handle_touch(pt.x, pt.y);
    }

    /* 系統分頁每 2 秒自動刷新一次 Wi-Fi / USB 狀態 */
    if (s_tab == TAB_SYS && !cyd_screensaver_is_active() &&
        (now - s_last_status_refresh_us) >= 2000000LL) {
        s_last_status_refresh_us = now;
        s_dirty = true;
    }

    if (s_dirty && !cyd_screensaver_is_active()) {
        s_dirty = false;
        render_full_ui();
    }
}
