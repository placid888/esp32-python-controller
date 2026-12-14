/**
 * @file cyd_screensaver.c
 * @brief 320x240 分帶無閃爍渲染「魔獸世界：聯盟 vs 部落 13 職業競技場對戰」螢幕保護動畫
 *
 * 設計重點：
 * - 採用 320x20 水平分帶緩衝（僅 12.8 KB BSS，零大塊動態配置，不擠壓 Wi-Fi 記憶體）。
 * - 直接呼叫 Flash mmap 抗鋸齒繁體字庫 `cyd_font_blend_band` 透明混色繪製職業、12.1 台服招式名、對話泡泡與爆擊傷害。
 */

#include "cyd_screensaver.h"
#include "cyd_display.h"
#include "cyd_font.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "esp_random.h"

#define BAND_H          20
#define GROUND_Y        184
#define MAX_PARTICLES   28

typedef enum {
    FX_SLASH = 0,
    FX_FIREBALL,
    FX_FROST,
    FX_ARROW,
    FX_HOLY,
    FX_SHADOW,
    FX_FEL_BOLT,
    FX_LIGHTNING,
    FX_STARFALL,
    FX_BREATH,
} ss_fx_t;

typedef struct {
    const char *cls_zh;
    uint16_t    color;
    const char *skill_a;
    ss_fx_t     fx_a;
    const char *skill_b;
    ss_fx_t     fx_b;
    const char *ult_name;
    ss_fx_t     fx_ult;
} wow_cls_def_t;

/* 魔獸世界 12.1 台服全 13 職業定義與官方經典色碼 */
static const wow_cls_def_t s_classes[] = {
    { "戰士",     0, "衝鋒斬擊！", FX_SLASH,     "旋風斬！",     FX_SLASH,     "★奧義·劍刃風暴！", FX_SLASH },
    { "法師",     0, "炎爆術！",   FX_FIREBALL,  "寒冰箭！",     FX_FROST,     "★奧義·隕石流星！", FX_FIREBALL },
    { "獵人",     0, "瞄準射擊！", FX_ARROW,     "擊殺命令！",   FX_ARROW,     "★奧義·百發百中！", FX_ARROW },
    { "聖騎士",   0, "憤怒之錘！", FX_HOLY,      "神聖之盾！",   FX_HOLY,      "★奧義·復仇之怒！", FX_HOLY },
    { "盜賊",     0, "暗影閃現！", FX_SHADOW,    "剔骨終結！",   FX_SHADOW,    "★奧義·暗影之舞！", FX_SHADOW },
    { "牧師",     0, "心靈震爆！", FX_SHADOW,    "真言術：盾！", FX_HOLY,      "★奧義·虛無爆發！", FX_SHADOW },
    { "術士",     0, "混沌箭！",   FX_FEL_BOLT,  "暗影箭！",     FX_SHADOW,    "★奧義·地獄火降臨！", FX_FEL_BOLT },
    { "薩滿",     0, "閃電鏈！",   FX_LIGHTNING, "熔岩爆發！",   FX_FIREBALL,  "★奧義·元素超載！", FX_LIGHTNING },
    { "德魯伊",   0, "月火術！",   FX_STARFALL,  "星湧術！",     FX_STARFALL,  "★奧義·萬靈之召！", FX_STARFALL },
    { "死亡騎士", 0, "湮滅打擊！", FX_FROST,     "凜風衝擊！",   FX_FROST,     "★奧義·冰霜巨龍！", FX_FROST },
    { "武僧",     0, "旭日東升踢！", FX_SLASH,   "怒雷破！",     FX_SLASH,     "★奧義·白虎下凡！", FX_LIGHTNING },
    { "惡魔獵人", 0, "眼稜射線！", FX_FEL_BOLT,  "刃舞連斬！",   FX_FEL_BOLT,  "★奧義·惡魔化身！", FX_FEL_BOLT },
    { "喚能師",   0, "裂解射線！", FX_BREATH,    "火焰吐息！",   FX_FIREBALL,  "★奧義·深呼吸燎原！", FX_BREATH },
};
#define NUM_CLASSES ((int)(sizeof(s_classes) / sizeof(s_classes[0])))

static const char *s_ally_quotes[] = {
    "為了聯盟！", "聖光與我同在！", "暴風城永不陷落！", "榮耀歸於聯盟！", "吃我這招！"
};
static const char *s_horde_quotes[] = {
    "為了部落！", "洛克塔·奧卡！", "鮮血與雷鳴！", "奧格瑪的怒火！", "勝利或死亡！"
};
static const char *s_lowhp_quotes[] = {
    "還沒結束呢！", "極限爆發！", "別小看我的奧義！", "背水一戰！"
};

typedef struct {
    int cls_idx;
    int hp;
    int max_hp;
    int base_x;
    int cur_x;
    int cur_y;
    int hit_flash;
    int shield_ticks;
    int frost_ticks;
    bool stealth;
    bool ult_used;
    bool ko;
} ss_fighter_t;

typedef struct {
    bool active;
    float x, y, vx, vy;
    int life;
    uint16_t color;
    int size;
} ss_particle_t;

static uint16_t *s_band = NULL;
static uint16_t s_cls_colors[NUM_CLASSES];
static bool s_colors_ready = false;
static bool s_active = false;

static ss_fighter_t s_ally;
static ss_fighter_t s_horde;
static uint16_t s_ally_wins = 0;
static uint16_t s_horde_wins = 0;

static uint32_t s_tick = 0;
static int s_cooldown = 18;
static int s_next_turn = 0; /* 0=聯盟先手, 1=部落 */
static bool s_atk_active = false;
static int s_atk_who = 0;
static int s_atk_frame = 0;
static int s_atk_total = 22;
static ss_fx_t s_atk_fx = FX_SLASH;
static bool s_atk_is_ult = false;
static char s_banner_txt[64] = {0};
static uint16_t s_banner_col = 0;
static int s_banner_ticks = 0;

static char s_bubble_txt[48] = {0};
static int s_bubble_who = 0;
static int s_bubble_ticks = 0;

static char s_dmg_txt[32] = {0};
static int s_dmg_x = 160;
static int s_dmg_y = 110;
static int s_dmg_ticks = 0;
static bool s_dmg_crit = false;

static int s_shake_x = 0;
static int s_shake_y = 0;
static int s_ko_pause_ticks = 0;
static ss_particle_t s_parts[MAX_PARTICLES];

static int rnd_range(int lo, int hi)
{
    if (hi <= lo) return lo;
    return lo + (int)(esp_random() % (uint32_t)(hi - lo + 1));
}

static void init_class_colors_once(void)
{
    if (s_colors_ready) return;
    s_cls_colors[0]  = cyd_rgb565(199, 156, 110); /* 戰士 */
    s_cls_colors[1]  = cyd_rgb565(63,  199, 235); /* 法師 */
    s_cls_colors[2]  = cyd_rgb565(170, 211, 114); /* 獵人 */
    s_cls_colors[3]  = cyd_rgb565(244, 140, 186); /* 聖騎士 */
    s_cls_colors[4]  = cyd_rgb565(255, 244, 104); /* 盜賊 */
    s_cls_colors[5]  = cyd_rgb565(242, 245, 255); /* 牧師 */
    s_cls_colors[6]  = cyd_rgb565(148, 130, 240); /* 術士 */
    s_cls_colors[7]  = cyd_rgb565(42,  146, 255); /* 薩滿 */
    s_cls_colors[8]  = cyd_rgb565(255, 124, 10);  /* 德魯伊 */
    s_cls_colors[9]  = cyd_rgb565(196, 30,  58);  /* 死亡騎士 */
    s_cls_colors[10] = cyd_rgb565(0,   255, 152); /* 武僧 */
    s_cls_colors[11] = cyd_rgb565(163, 48,  201); /* 惡魔獵人 */
    s_cls_colors[12] = cyd_rgb565(51,  147, 127); /* 喚能師 */
    s_colors_ready = true;
}

static void spawn_burst(int cx, int cy, uint16_t col, int count, int size)
{
    for (int n = 0; n < count; n++) {
        for (int i = 0; i < MAX_PARTICLES; i++) {
            if (!s_parts[i].active) {
                s_parts[i].active = true;
                s_parts[i].x = (float)cx;
                s_parts[i].y = (float)cy;
                s_parts[i].vx = (float)rnd_range(-42, 42) / 10.0f;
                s_parts[i].vy = (float)rnd_range(-48, 14) / 10.0f;
                s_parts[i].life = rnd_range(8, 18);
                s_parts[i].color = col;
                s_parts[i].size = size;
                break;
            }
        }
    }
}

static void start_new_round(void)
{
    init_class_colors_once();
    memset(s_parts, 0, sizeof(s_parts));
    int a_cls = rnd_range(0, NUM_CLASSES - 1);
    int h_cls = rnd_range(0, NUM_CLASSES - 1);
    if (h_cls == a_cls) h_cls = (a_cls + rnd_range(1, NUM_CLASSES - 1)) % NUM_CLASSES;

    s_ally = (ss_fighter_t){
        .cls_idx = a_cls, .hp = 1000, .max_hp = 1000,
        .base_x = 74, .cur_x = 74, .cur_y = GROUND_Y,
    };
    s_horde = (ss_fighter_t){
        .cls_idx = h_cls, .hp = 1000, .max_hp = 1000,
        .base_x = 246, .cur_x = 246, .cur_y = GROUND_Y,
    };
    s_atk_active = false;
    s_ko_pause_ticks = 0;
    s_cooldown = 16;
    s_next_turn = rnd_range(0, 1);
    s_dmg_ticks = 0;

    s_bubble_who = s_next_turn;
    const char *q = (s_next_turn == 0)
        ? s_ally_quotes[rnd_range(0, 4)]
        : s_horde_quotes[rnd_range(0, 4)];
    snprintf(s_bubble_txt, sizeof(s_bubble_txt), "%s", q);
    s_bubble_ticks = 32;

    snprintf(s_banner_txt, sizeof(s_banner_txt), "聯盟【%s】 VS 【%s】部落",
             s_classes[a_cls].cls_zh, s_classes[h_cls].cls_zh);
    s_banner_col = COL_GOLD;
    s_banner_ticks = 36;
}

void cyd_screensaver_start(void)
{
    s_band = cyd_display_band_buf();
    s_active = true;
    s_tick = 0;
    start_new_round();
}

void cyd_screensaver_stop(void)
{
    s_active = false;
}

bool cyd_screensaver_is_active(void)
{
    return s_active;
}

/* ---------------- 分帶無閃爍幾何繪圖輔助 ---------------- */

static inline void band_fill_rect(int band_y0, int x, int y, int w, int h, uint16_t col)
{
    int y0 = (y < band_y0) ? band_y0 : y;
    int y1 = (y + h > band_y0 + BAND_H) ? (band_y0 + BAND_H) : (y + h);
    if (y0 >= y1) return;
    int x0 = (x < 0) ? 0 : x;
    int x1 = (x + w > CYD_SCREEN_W) ? CYD_SCREEN_W : (x + w);
    if (x0 >= x1) return;

    for (int py = y0; py < y1; py++) {
        uint16_t *row = s_band + (py - band_y0) * CYD_SCREEN_W;
        for (int px = x0; px < x1; px++) {
            row[px] = col;
        }
    }
}

static inline void band_draw_box(int band_y0, int x, int y, int w, int h, uint16_t fill, uint16_t border)
{
    band_fill_rect(band_y0, x, y, w, h, fill);
    band_fill_rect(band_y0, x, y, w, 1, border);
    band_fill_rect(band_y0, x, y + h - 1, w, 1, border);
    band_fill_rect(band_y0, x, y, 1, h, border);
    band_fill_rect(band_y0, x + w - 1, y, 1, h, border);
}

static void draw_background_band(int band_y0)
{
    static const int stars[18][2] = {
        {18,44},{52,58},{88,42},{124,64},{158,48},{196,55},{234,43},{274,60},{304,47},
        {34,78},{72,72},{110,84},{146,70},{182,82},{216,74},{252,85},{288,73},{164,60}
    };
    for (int dy = 0; dy < BAND_H; dy++) {
        int y = band_y0 + dy;
        uint16_t c;
        if (y < 36) {
            c = cyd_rgb565(12, 16, 28);
        } else if (y < 142) {
            /* 夜空漸層 */
            int t = y - 36;
            uint8_t r = (uint8_t)(10 + (t * 14) / 106);
            uint8_t g = (uint8_t)(14 + (t * 20) / 106);
            uint8_t b = (uint8_t)(30 + (t * 36) / 106);
            c = cyd_rgb565(r, g, b);
        } else if (y < GROUND_Y) {
            /* 遠景競技場城牆剪影區 */
            c = cyd_rgb565(22, 26, 40);
        } else if (y == GROUND_Y) {
            c = cyd_rgb565(92, 108, 138);
        } else if (y < 216) {
            c = ((y / 6) & 1) ? cyd_rgb565(34, 40, 54) : cyd_rgb565(29, 35, 48);
        } else {
            c = cyd_rgb565(12, 16, 26);
        }
        uint16_t *row = s_band + dy * CYD_SCREEN_W;
        for (int x = 0; x < CYD_SCREEN_W; x++) row[x] = c;
    }

    /* 閃爍星光 */
    for (int i = 0; i < 18; i++) {
        int sx = stars[i][0], sy = stars[i][1];
        if (sy >= band_y0 && sy < band_y0 + BAND_H) {
            bool bright = (((s_tick >> 2) + (uint32_t)i) % 5U) != 0;
            uint16_t sc = bright ? COL_WHITE : cyd_rgb565(90, 110, 150);
            band_fill_rect(band_y0, sx, sy, 2, 2, sc);
        }
    }

    /* 兩側燃燒戰火火把 (x=20 與 x=296) */
    int torch_xs[2] = { 20, 296 };
    for (int t = 0; t < 2; t++) {
        int tx = torch_xs[t];
        band_fill_rect(band_y0, tx, 152, 4, 32, cyd_rgb565(110, 72, 38));
        int flick = (int)((s_tick + (uint32_t)(t * 3)) % 4U);
        band_fill_rect(band_y0, tx - 2, 143 - flick, 8, 9 + flick, COL_ORANGE);
        band_fill_rect(band_y0, tx - 1, 146 - flick, 6, 5, COL_GOLD);
    }
}

static void draw_fighter_band(int band_y0, const ss_fighter_t *f, bool is_ally)
{
    if (f->stealth) return;
    int cx = f->cur_x + s_shake_x;
    int fy = f->cur_y + s_shake_y;

    uint16_t armor = s_cls_colors[f->cls_idx];
    uint16_t skin = is_ally ? cyd_rgb565(245, 205, 168) : cyd_rgb565(118, 182, 92);
    uint16_t trim = is_ally ? cyd_rgb565(48, 130, 255) : cyd_rgb565(235, 58, 68);
    if (f->hit_flash > 0) {
        armor = COL_WHITE;
        trim = COL_WHITE;
    } else if (f->frost_ticks > 0) {
        armor = cyd_rgb565(140, 235, 255);
    }

    if (f->ko) {
        /* 倒地姿態 */
        band_fill_rect(band_y0, cx - 18, fy - 10, 36, 10, armor);
        band_fill_rect(band_y0, is_ally ? (cx - 26) : (cx + 16), fy - 12, 10, 10, skin);
        return;
    }

    int bob = ((s_tick >> 2) & 1) ? -2 : 0;
    int dir = is_ally ? 1 : -1;

    /* 雙腿與戰靴 */
    band_fill_rect(band_y0, cx - 9, fy - 12, 7, 12, cyd_rgb565(55, 62, 78));
    band_fill_rect(band_y0, cx + 3, fy - 12, 7, 12, cyd_rgb565(55, 62, 78));
    /* 披風 */
    band_fill_rect(band_y0, cx - dir * 15, fy - 34 + bob, 6, 22, trim);
    /* 胸甲與肩甲 */
    band_fill_rect(band_y0, cx - 11, fy - 34 + bob, 22, 22, armor);
    band_fill_rect(band_y0, cx - 15, fy - 36 + bob, 8, 9, trim);
    band_fill_rect(band_y0, cx + 7,  fy - 36 + bob, 8, 9, trim);
    /* 頭部與頭盔護額 */
    band_fill_rect(band_y0, cx - 8, fy - 50 + bob, 16, 15, skin);
    band_fill_rect(band_y0, cx - 9, fy - 53 + bob, 18, 6, armor);
    band_fill_rect(band_y0, cx + dir * 3, fy - 45 + bob, 3, 3, cyd_rgb565(20, 24, 32));

    /* 武器（劍／法杖） */
    int wx = cx + dir * 15;
    band_fill_rect(band_y0, wx, fy - 48 + bob, 4, 28, cyd_rgb565(210, 222, 240));
    band_fill_rect(band_y0, wx - 3, fy - 24 + bob, 10, 3, COL_GOLD);

    /* 護盾光環特效 */
    if (f->shield_ticks > 0) {
        band_draw_box(band_y0, cx - 21, fy - 58, 42, 60,
                      cyd_blend565(COL_GOLD, cyd_rgb565(22, 28, 42), 3), COL_GOLD);
    }
}

static void draw_fx_band(int band_y0)
{
    if (!s_atk_active) return;
    const ss_fighter_t *src = (s_atk_who == 0) ? &s_ally : &s_horde;
    const ss_fighter_t *dst = (s_atk_who == 0) ? &s_horde : &s_ally;
    float t = (float)s_atk_frame / (float)s_atk_total;
    if (t > 1.0f) t = 1.0f;

    int sx = src->cur_x + ((s_atk_who == 0) ? 18 : -18);
    int sy = src->cur_y - 30;
    int dx = dst->cur_x;
    int dy = dst->cur_y - 30;
    int px = sx + (int)((float)(dx - sx) * t);
    int py = sy + (int)((float)(dy - sy) * t);

    switch (s_atk_fx) {
        case FX_FIREBALL:
            band_fill_rect(band_y0, px - 10, py - 8, 20, 16, COL_ORANGE);
            band_fill_rect(band_y0, px - 6,  py - 5, 12, 10, COL_GOLD);
            break;
        case FX_FROST:
            band_fill_rect(band_y0, px - 9, py - 6, 18, 12, COL_CYAN);
            band_fill_rect(band_y0, px - 4, py - 3, 8,  6,  COL_WHITE);
            break;
        case FX_ARROW:
            band_fill_rect(band_y0, px - 12, py - 2, 24, 4, COL_GOLD);
            break;
        case FX_HOLY:
            band_fill_rect(band_y0, dx - 10, 44, 20, (int)((float)(dy - 20) * t), COL_GOLD);
            band_fill_rect(band_y0, dx - 4,  44, 8,  (int)((float)(dy - 20) * t), COL_WHITE);
            break;
        case FX_FEL_BOLT:
        case FX_BREATH:
            band_fill_rect(band_y0, px - 11, py - 7, 22, 14, cyd_rgb565(72, 250, 82));
            band_fill_rect(band_y0, px - 5,  py - 4, 10, 8,  COL_WHITE);
            break;
        case FX_LIGHTNING: {
            int min_x = (sx < dx) ? sx : dx;
            int max_x = (sx < dx) ? dx : sx;
            for (int lx = min_x; lx < max_x; lx += 12) {
                int jit = ((lx / 12 + (int)s_tick) & 1) ? -6 : 6;
                band_fill_rect(band_y0, lx, py + jit, 12, 3, COL_CYAN);
            }
            break;
        }
        case FX_STARFALL:
            band_fill_rect(band_y0, dx - 8, 42, 16, dy - 18, cyd_rgb565(176, 110, 255));
            band_fill_rect(band_y0, dx - 3, 42, 6,  dy - 18, COL_WHITE);
            break;
        case FX_SHADOW:
        case FX_SLASH:
        default:
            band_fill_rect(band_y0, px - 8, py - 10, 16, 20, s_atk_is_ult ? COL_PINK : COL_WHITE);
            break;
    }
}

static void draw_hud_and_text_band(int band_y0)
{
    /* 頂部聯盟／部落雙血條面板 (y=0..36) */
    if (band_y0 < 40) {
        band_draw_box(band_y0, 4, 3, 134, 30, cyd_rgb565(18, 28, 52), cyd_rgb565(56, 136, 255));
        band_draw_box(band_y0, 182, 3, 134, 30, cyd_rgb565(48, 18, 24), cyd_rgb565(239, 68, 68));

        char a_lbl[48], h_lbl[48], score_lbl[32];
        snprintf(a_lbl, sizeof(a_lbl), "聯盟·%s", s_classes[s_ally.cls_idx].cls_zh);
        snprintf(h_lbl, sizeof(h_lbl), "%s·部落", s_classes[s_horde.cls_idx].cls_zh);
        snprintf(score_lbl, sizeof(score_lbl), "%u:%u", (unsigned)s_ally_wins, (unsigned)s_horde_wins);

        cyd_font_blend_band(s_band, band_y0, BAND_H, 10, 5, a_lbl, s_cls_colors[s_ally.cls_idx], false, 122);
        int hw = cyd_font_measure_utf8(h_lbl, false);
        cyd_font_blend_band(s_band, band_y0, BAND_H, 310 - hw, 5, h_lbl, s_cls_colors[s_horde.cls_idx], false, 124);

        int sw = cyd_font_measure_utf8(score_lbl, false);
        cyd_font_blend_band(s_band, band_y0, BAND_H, 160 - sw / 2, 10, score_lbl, COL_GOLD, false, 44);

        /* 血量條 */
        band_fill_rect(band_y0, 10, 23, 122, 6, cyd_rgb565(10, 14, 22));
        int aw = (122 * s_ally.hp) / s_ally.max_hp;
        uint16_t acol = (s_ally.hp > 500) ? COL_GREEN : (s_ally.hp > 250 ? COL_GOLD : COL_RED);
        band_fill_rect(band_y0, 10, 23, aw, 6, acol);

        band_fill_rect(band_y0, 188, 23, 122, 6, cyd_rgb565(10, 14, 22));
        int hpw = (122 * s_horde.hp) / s_horde.max_hp;
        uint16_t hcol = (s_horde.hp > 500) ? COL_GREEN : (s_horde.hp > 250 ? COL_GOLD : COL_RED);
        band_fill_rect(band_y0, 188 + (122 - hpw), 23, hpw, 6, hcol);
    }

    /* 中央招式名稱橫幅 (y=42..68) */
    if (s_banner_ticks > 0 && s_banner_txt[0]) {
        int bw = cyd_font_measure_utf8(s_banner_txt, true) + 20;
        if (bw > 304) bw = 304;
        int bx = (CYD_SCREEN_W - bw) / 2;
        band_draw_box(band_y0, bx, 42, bw, 26, cyd_rgb565(16, 22, 38), s_banner_col);
        int tw = cyd_font_measure_utf8(s_banner_txt, true);
        int tx = bx + ((tw < bw) ? (bw - tw) / 2 : 4);
        cyd_font_blend_band(s_band, band_y0, BAND_H, tx, 45, s_banner_txt, s_banner_col, true, bw - 6);
    }

    /* 角色頭頂對話泡泡 (y=96..120) */
    if (s_bubble_ticks > 0 && s_bubble_txt[0]) {
        int bw = cyd_font_measure_utf8(s_bubble_txt, false) + 14;
        if (bw > 148) bw = 148;
        int cx = (s_bubble_who == 0) ? s_ally.cur_x : s_horde.cur_x;
        int bx = cx - bw / 2;
        if (bx < 6) bx = 6;
        if (bx + bw > 314) bx = 314 - bw;
        band_draw_box(band_y0, bx, 96, bw, 22, COL_WHITE, COL_BORDER);
        cyd_font_blend_band(s_band, band_y0, BAND_H, bx + 7, 99, s_bubble_txt, cyd_rgb565(15, 20, 32), false, bw - 10);
    }

    /* 漂浮爆擊傷害數字 */
    if (s_dmg_ticks > 0 && s_dmg_txt[0]) {
        uint16_t dc = s_dmg_crit ? COL_GOLD : COL_WHITE;
        cyd_font_blend_band(s_band, band_y0, BAND_H, s_dmg_x, s_dmg_y, s_dmg_txt, dc, s_dmg_crit, 120);
    }

    /* 底部喚醒提示列 (y=216..240) */
    if (band_y0 + BAND_H > 216) {
        band_fill_rect(band_y0, 0, 216, CYD_SCREEN_W, 1, COL_BORDER);
        const char *footer = "★ 艾澤拉斯競技場屏保  ｜  輕觸螢幕或進入戰鬥立即喚醒";
        int fw = cyd_font_measure_utf8(footer, false);
        int fx = (fw < CYD_SCREEN_W) ? (CYD_SCREEN_W - fw) / 2 : 6;
        cyd_font_blend_band(s_band, band_y0, BAND_H, fx, 220, footer, COL_CYAN, false, 310);
    }
}

static void step_simulation(void)
{
    s_tick++;
    s_shake_x = 0;
    s_shake_y = 0;

    if (s_ally.hit_flash > 0) s_ally.hit_flash--;
    if (s_horde.hit_flash > 0) s_horde.hit_flash--;
    if (s_ally.shield_ticks > 0) s_ally.shield_ticks--;
    if (s_horde.shield_ticks > 0) s_horde.shield_ticks--;
    if (s_ally.frost_ticks > 0) s_ally.frost_ticks--;
    if (s_horde.frost_ticks > 0) s_horde.frost_ticks--;
    if (s_banner_ticks > 0) s_banner_ticks--;
    if (s_bubble_ticks > 0) s_bubble_ticks--;
    if (s_dmg_ticks > 0) {
        s_dmg_ticks--;
        s_dmg_y -= 1;
    }

    for (int i = 0; i < MAX_PARTICLES; i++) {
        if (s_parts[i].active) {
            s_parts[i].x += s_parts[i].vx;
            s_parts[i].y += s_parts[i].vy;
            s_parts[i].vy += 0.35f;
            if (--s_parts[i].life <= 0) s_parts[i].active = false;
        }
    }

    if (s_ko_pause_ticks > 0) {
        if (--s_ko_pause_ticks == 0) {
            start_new_round();
        }
        return;
    }

    if (s_atk_active) {
        s_atk_frame++;
        ss_fighter_t *src = (s_atk_who == 0) ? &s_ally : &s_horde;
        ss_fighter_t *dst = (s_atk_who == 0) ? &s_horde : &s_ally;

        /* 近戰衝刺位移 */
        if (s_atk_fx == FX_SLASH || s_atk_fx == FX_SHADOW) {
            if (s_atk_frame < 10) {
                src->cur_x = src->base_x + ((dst->base_x - src->base_x) * s_atk_frame) / 13;
                if (s_atk_fx == FX_SHADOW && s_atk_frame < 6) src->stealth = true;
                else src->stealth = false;
            } else {
                src->stealth = false;
                src->cur_x = src->base_x;
            }
        }

        /* 命中結算幀 */
        if (s_atk_frame == (s_atk_total * 2) / 3) {
            bool crit = s_atk_is_ult || (rnd_range(0, 99) < 35);
            int dmg = s_atk_is_ult ? rnd_range(290, 410) : rnd_range(135, 225);
            if (crit && !s_atk_is_ult) dmg = (dmg * 14) / 10;
            if (dst->shield_ticks > 0) dmg /= 2;

            dst->hp -= dmg;
            if (dst->hp < 0) dst->hp = 0;
            dst->hit_flash = 5;
            if (s_atk_fx == FX_FROST) dst->frost_ticks = 24;
            if (s_atk_fx == FX_HOLY && !s_atk_is_ult) src->shield_ticks = 30;

            if (crit) {
                s_shake_x = rnd_range(-4, 4);
                s_shake_y = rnd_range(-3, 3);
                snprintf(s_dmg_txt, sizeof(s_dmg_txt), "-%d 爆擊!", dmg);
            } else {
                snprintf(s_dmg_txt, sizeof(s_dmg_txt), "-%d", dmg);
            }
            s_dmg_crit = crit;
            s_dmg_x = dst->cur_x - 24;
            s_dmg_y = dst->cur_y - 66;
            s_dmg_ticks = 18;
            spawn_burst(dst->cur_x, dst->cur_y - 28,
                        s_atk_is_ult ? COL_GOLD : s_cls_colors[src->cls_idx],
                        s_atk_is_ult ? 18 : 10, s_atk_is_ult ? 4 : 3);
        }

        if (s_atk_frame >= s_atk_total) {
            s_atk_active = false;
            src->cur_x = src->base_x;
            src->stealth = false;
            if (dst->hp <= 0) {
                dst->ko = true;
                if (s_atk_who == 0) {
                    s_ally_wins++;
                    snprintf(s_banner_txt, sizeof(s_banner_txt), "★ 聯盟【%s】獲勝！", s_classes[src->cls_idx].cls_zh);
                    s_banner_col = cyd_rgb565(64, 156, 255);
                } else {
                    s_horde_wins++;
                    snprintf(s_banner_txt, sizeof(s_banner_txt), "★ 部落【%s】獲勝！", s_classes[src->cls_idx].cls_zh);
                    s_banner_col = COL_RED;
                }
                s_banner_ticks = 50;
                s_ko_pause_ticks = 52;
            } else {
                s_cooldown = rnd_range(10, 18);
                s_next_turn = 1 - s_atk_who;
            }
        }
        return;
    }

    if (s_cooldown > 0) {
        s_cooldown--;
        return;
    }

    /* 發動下一回合招式 */
    s_atk_who = s_next_turn;
    ss_fighter_t *src = (s_atk_who == 0) ? &s_ally : &s_horde;
    const wow_cls_def_t *cd = &s_classes[src->cls_idx];

    s_atk_active = true;
    s_atk_frame = 0;
    s_atk_total = 18;

    if (!src->ult_used && src->hp <= 380) {
        src->ult_used = true;
        s_atk_is_ult = true;
        s_atk_fx = cd->fx_ult;
        s_atk_total = 24;
        snprintf(s_banner_txt, sizeof(s_banner_txt), "%s %s", cd->cls_zh, cd->ult_name);
        s_banner_col = COL_GOLD;
        s_bubble_who = s_atk_who;
        snprintf(s_bubble_txt, sizeof(s_bubble_txt), "%s", s_lowhp_quotes[rnd_range(0, 3)]);
        s_bubble_ticks = 26;
    } else {
        s_atk_is_ult = false;
        bool pick_a = (rnd_range(0, 99) < 58);
        s_atk_fx = pick_a ? cd->fx_a : cd->fx_b;
        snprintf(s_banner_txt, sizeof(s_banner_txt), "%s · %s",
                 cd->cls_zh, pick_a ? cd->skill_a : cd->skill_b);
        s_banner_col = s_cls_colors[src->cls_idx];
    }
    s_banner_ticks = 24;
}

void cyd_screensaver_tick_and_draw(void)
{
    if (!s_active) return;
    if (!s_band) s_band = cyd_display_band_buf();
    step_simulation();

    for (int band_y0 = 0; band_y0 < CYD_SCREEN_H; band_y0 += BAND_H) {
        draw_background_band(band_y0);
        draw_fighter_band(band_y0, &s_ally, true);
        draw_fighter_band(band_y0, &s_horde, false);
        draw_fx_band(band_y0);

        for (int i = 0; i < MAX_PARTICLES; i++) {
            if (s_parts[i].active) {
                band_fill_rect(band_y0, (int)s_parts[i].x, (int)s_parts[i].y,
                               s_parts[i].size, s_parts[i].size, s_parts[i].color);
            }
        }
        draw_hud_and_text_band(band_y0);
        cyd_blit_pixels(0, band_y0, CYD_SCREEN_W, BAND_H, s_band);
    }
}
