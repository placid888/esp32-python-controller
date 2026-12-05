#include "wow_screensaver.h"

#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "esp_random.h"
#include "zh_phrases.h"   // 中文點陣字（python/tools/gen_lcd_zh_phrases.py 產生）

#define RGB565_BE(r, g, b) \
    ((uint16_t)(((((uint16_t)(((r) & 0xF8) << 8) | (uint16_t)(((g) & 0xFC) << 3) | (uint16_t)((b) >> 3)) >> 8) | \
                 (((uint16_t)(((r) & 0xF8) << 8) | (uint16_t)(((g) & 0xFC) << 3) | (uint16_t)((b) >> 3)) << 8))))

#define rgb565_be(r, g, b) RGB565_BE((r), (g), (b))

// Colors
#define C_BLACK     rgb565_be(0, 0, 0)
#define C_GROUND    rgb565_be(36, 42, 56)
#define C_WHITE     rgb565_be(248, 250, 255)
#define C_GRAY      rgb565_be(130, 140, 160)
#define C_DARK      rgb565_be(34, 38, 48)
#define C_ALLY_BLUE rgb565_be(48, 130, 255)
#define C_HORDE_RED rgb565_be(235, 58, 68)
#define C_HP_BG     rgb565_be(32, 32, 42)
#define C_HP_GREEN  rgb565_be(46, 215, 105)
#define C_HP_YELLOW rgb565_be(255, 200, 48)
#define C_HP_RED    rgb565_be(245, 68, 78)
#define C_GOLD      rgb565_be(255, 215, 64)
#define C_ORANGE    rgb565_be(255, 128, 24)
#define C_FIRE_RED  rgb565_be(255, 64, 32)
#define C_CYAN      rgb565_be(72, 224, 255)
#define C_ICE       rgb565_be(165, 240, 255)
#define C_FEL       rgb565_be(80, 255, 72)
#define C_PURPLE    rgb565_be(176, 86, 255)
#define C_DARK_PURP rgb565_be(105, 42, 175)
#define C_PINK      rgb565_be(245, 140, 190)
#define C_SKIN_ALLY rgb565_be(245, 205, 168)
#define C_SKIN_HORD rgb565_be(118, 178, 92)
#define C_STEEL     rgb565_be(196, 208, 224)
#define C_BROWN     rgb565_be(150, 96, 54)
#define C_WOLF      rgb565_be(162, 168, 184)

typedef enum {
    CLS_WARRIOR = 0,
    CLS_MAGE,
    CLS_HUNTER,
    CLS_PALADIN,
    CLS_ROGUE,
    CLS_PRIEST,
    CLS_WARLOCK,
    CLS_SHAMAN,
    CLS_DRUID,
    CLS_COUNT
} wow_class_t;

typedef enum {
    FX_NONE = 0,
    FX_CHARGE,
    FX_WHIRLWIND,
    FX_PYROBLAST,
    FX_FROSTBOLT,
    FX_AIM_SHOT,
    FX_KILL_CMD,
    FX_HAMMER_SKY,
    FX_DIV_SHIELD,
    FX_SHADOWSTEP,
    FX_EVISCERATE,
    FX_MIND_BLAST,
    FX_PW_SHIELD,
    FX_CHAOS_BOLT,
    FX_SHADOWBOLT,
    FX_CHAIN_LGT,
    FX_LAVA_BURST,
    FX_MOONFIRE,
    FX_STARFIRE,
} skill_fx_t;

typedef struct {
    const char *name;       // Short HUD label (max 6 chars)
    uint16_t    color;      // Classic WoW class color
    const char *skill_a;    // Primary signature skill
    skill_fx_t  fx_a;
    const char *skill_b;    // Secondary signature skill
    skill_fx_t  fx_b;
    zh_phrase_id_t zh_name; // 中文職業名
    zh_phrase_id_t zh_a;    // 中文招式名（12.1 台服正式名稱）
    zh_phrase_id_t zh_b;
} class_info_t;

static const class_info_t s_classes[CLS_COUNT] = {
    [CLS_WARRIOR] = { "WAR", rgb565_be(199, 156, 110), "CHARGE!",    FX_CHARGE,     "WHIRLWIND!", FX_WHIRLWIND,  ZH_CLS_WARRIOR, ZH_SK_CHARGE,     ZH_SK_WHIRLWIND },
    [CLS_MAGE]    = { "MAG", rgb565_be(63,  199, 235), "PYROBLAST!", FX_PYROBLAST,  "FROSTBOLT!", FX_FROSTBOLT,  ZH_CLS_MAGE,    ZH_SK_PYROBLAST,  ZH_SK_FROSTBOLT },
    [CLS_HUNTER]  = { "HUN", rgb565_be(170, 211, 114), "AIM SHOT!",  FX_AIM_SHOT,   "KILL CMD!",  FX_KILL_CMD,   ZH_CLS_HUNTER,  ZH_SK_AIM_SHOT,   ZH_SK_KILL_CMD },
    [CLS_PALADIN] = { "PAL", rgb565_be(244, 140, 186), "HAMMER!",    FX_HAMMER_SKY, "DIV SHIELD!",FX_DIV_SHIELD, ZH_CLS_PALADIN, ZH_SK_HAMMER,     ZH_SK_DIV_SHIELD },
    [CLS_ROGUE]   = { "ROG", rgb565_be(255, 244, 104), "SHADOWSTEP!",FX_SHADOWSTEP, "EVISCERATE!",FX_EVISCERATE, ZH_CLS_ROGUE,   ZH_SK_SHADOWSTEP, ZH_SK_EVISCERATE },
    [CLS_PRIEST]  = { "PRI", rgb565_be(245, 245, 255), "MIND BLAST!",FX_MIND_BLAST, "PW:SHIELD!", FX_PW_SHIELD,  ZH_CLS_PRIEST,  ZH_SK_MIND_BLAST, ZH_SK_PW_SHIELD },
    [CLS_WARLOCK] = { "WLK", rgb565_be(148, 130, 240), "CHAOS BOLT!",FX_CHAOS_BOLT, "SHADOWBOLT!",FX_SHADOWBOLT, ZH_CLS_WARLOCK, ZH_SK_CHAOS_BOLT, ZH_SK_SHADOWBOLT },
    [CLS_SHAMAN]  = { "SHA", rgb565_be(42,  146, 255), "CHAIN LGT!", FX_CHAIN_LGT,  "LAVA BURST!",FX_LAVA_BURST, ZH_CLS_SHAMAN,  ZH_SK_CHAIN_LGT,  ZH_SK_LAVA_BURST },
    [CLS_DRUID]   = { "DRU", rgb565_be(255, 124,  10), "MOONFIRE!",  FX_MOONFIRE,   "STARFIRE!",  FX_STARFIRE,   ZH_CLS_DRUID,   ZH_SK_MOONFIRE,   ZH_SK_STARFIRE },
};

typedef struct {
    wow_class_t cls;
    int         hp;
    int         max_hp;
    int         base_x;
    int         cur_x;
    int         cur_y;
    int         hit_flash;     // frames remaining
    int         shield_frames; // golden/white bubble remaining
    int         frozen_frames; // cyan frost tint remaining
    bool        hidden;        // rogue vanish
    bool        ko;
    bool        ult_used;      // 每場最多一次奧義
    bool        said_low;      // 低血量台詞只說一次
} fighter_t;

typedef struct {
    bool        active;
    int         attacker;      // 0 = Alliance (left), 1 = Horde (right)
    skill_fx_t  fx;
    const char *label;
    int         tick;
    int         duration;
    bool        impact_done;
    bool        ultimate;      // 奧義：蓄力、全螢幕閃光、大量粒子、加倍傷害
    zh_phrase_id_t zh_label;
} attack_anim_t;

typedef struct {
    bool     active;
    int      x;
    int      y;
    int      ticks;
    uint16_t color;
    char     text[14];
    int      zh;               // 前面加中文（例如「爆擊」），-1 表示沒有
} float_text_t;

// 粒子（座標 1/16 像素）
typedef struct {
    int16_t  x, y, vx, vy;
    uint8_t  life;
    uint16_t col;
} particle_t;
#define MAX_PARTICLES 48

// 對話泡泡
typedef struct {
    bool active;
    int  who;
    int  zh;
    int  ticks;
} speech_t;

static bool          s_inited = false;
static uint32_t      s_last_step_ms = 0;
static uint32_t      s_frame = 0;
static int           s_turn = 0;
static int           s_turn_cooldown = 16;
static int           s_ko_timer = 0;
static int           s_arena_shift = 0;
static uint16_t      s_ally_wins = 0;
static uint16_t      s_horde_wins = 0;
static fighter_t     s_f[2];
static attack_anim_t s_atk;
static float_text_t  s_ft[3];
static char          s_banner[32] = "ALLIANCE VS HORDE";
static uint16_t      s_banner_col = 0;
static int           s_banner_zh = -1;     // 下方大標題（中文）
static int           s_banner_zh2 = -1;    // 大標題後的小字（例如職業名）
static particle_t    s_pt[MAX_PARTICLES];
static speech_t      s_say[2];
static int           s_shake = 0;          // 震動剩餘格數
static int           s_flash = 0;          // 全螢幕閃光剩餘格數
static uint16_t      s_flash_col = 0;
static int           g_ox = 0, g_oy = 0;   // 鏡頭偏移（震動）

// Framebuffer primitives
static uint16_t *g_fb = NULL;
static int g_w = 240, g_h = 135;

static inline void px(int x, int y, uint16_t col)
{
    x += g_ox;
    y += g_oy;
    if (x >= 0 && x < g_w && y >= 0 && y < g_h) {
        g_fb[y * g_w + x] = col;
    }
}

static void rect(int x, int y, int w, int h, uint16_t col)
{
    x += g_ox;
    y += g_oy;
    if (x < 0) { w += x; x = 0; }
    if (y < 0) { h += y; y = 0; }
    if (x + w > g_w) w = g_w - x;
    if (y + h > g_h) h = g_h - y;
    if (w <= 0 || h <= 0) return;
    for (int r = y; r < y + h; r++) {
        uint16_t *dst = &g_fb[r * g_w + x];
        for (int c = 0; c < w; c++) dst[c] = col;
    }
}

static void circle_fill(int cx, int cy, int r, uint16_t col)
{
    for (int dy = -r; dy <= r; dy++) {
        for (int dx = -r; dx <= r; dx++) {
            if (dx * dx + dy * dy <= r * r) px(cx + dx, cy + dy, col);
        }
    }
}

static void circle_ring(int cx, int cy, int r, uint16_t col)
{
    int r_in = (r > 2) ? (r - 2) : 0;
    for (int dy = -r; dy <= r; dy++) {
        for (int dx = -r; dx <= r; dx++) {
            int d2 = dx * dx + dy * dy;
            if (d2 <= r * r && d2 >= r_in * r_in) px(cx + dx, cy + dy, col);
        }
    }
}

static void draw_line(int x0, int y0, int x1, int y1, int thick, uint16_t col)
{
    int dx = abs(x1 - x0), sx = x0 < x1 ? 1 : -1;
    int dy = -abs(y1 - y0), sy = y0 < y1 ? 1 : -1;
    int err = dx + dy;
    while (1) {
        rect(x0 - thick / 2, y0 - thick / 2, thick, thick, col);
        if (x0 == x1 && y0 == y1) break;
        int e2 = 2 * err;
        if (e2 >= dy) { err += dy; x0 += sx; }
        if (e2 <= dx) { err += dx; y0 += sy; }
    }
}

// Draw a 2x2 pixel block relative to character origin (ox, oy), mirrored if flip=true (16x16 grid -> 32x32 px)
static inline void spx(int ox, int oy, int gx, int gy, int gw, int gh, bool flip, uint16_t col)
{
    int rx = flip ? (16 - gx - gw) : gx;
    rect(ox + rx * 2, oy + gy * 2, gw * 2, gh * 2, col);
}

// ---------------------------------------------------------------- 中文點陣字
static int zh_w(int id) { return (id >= 0 && id < ZH_COUNT) ? ZH_PHRASES[id].w : 0; }
static int zh_h(int id) { return (id >= 0 && id < ZH_COUNT) ? ZH_PHRASES[id].h : 0; }

// 畫中文；outline=true 時先畫一圈黑邊，疊在特效上也看得清楚
static void draw_zh(int id, int x, int y, uint16_t col, bool outline)
{
    if (id < 0 || id >= ZH_COUNT) return;
    const zh_phrase_t *p = &ZH_PHRASES[id];
    int stride = (p->w + 7) / 8;
    const uint8_t *bits = &ZH_BITS[p->off];
    for (int pass = outline ? 0 : 1; pass < 2; pass++) {
        for (int r = 0; r < p->h; r++) {
            for (int c = 0; c < p->w; c++) {
                if (!(bits[r * stride + (c >> 3)] & (0x80 >> (c & 7)))) continue;
                if (pass == 0) {
                    px(x + c - 1, y + r, C_BLACK); px(x + c + 1, y + r, C_BLACK);
                    px(x + c, y + r - 1, C_BLACK); px(x + c, y + r + 1, C_BLACK);
                } else {
                    px(x + c, y + r, col);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- 粒子與震動
static void spawn_particle(int x, int y, int vx, int vy, int life, uint16_t col)
{
    for (int i = 0; i < MAX_PARTICLES; i++) {
        if (s_pt[i].life == 0) {
            s_pt[i] = (particle_t){ (int16_t)(x * 16), (int16_t)(y * 16), (int16_t)vx, (int16_t)vy, (uint8_t)life, col };
            return;
        }
    }
}

// 由中心向外噴發；speed 為 1/16 像素／格
static void spawn_burst(int x, int y, uint16_t col, uint16_t col2, int count, int speed)
{
    static const int8_t dirs[16][2] = {
        {16, 0}, {15, 6}, {11, 11}, {6, 15}, {0, 16}, {-6, 15}, {-11, 11}, {-15, 6},
        {-16, 0}, {-15, -6}, {-11, -11}, {-6, -15}, {0, -16}, {6, -15}, {11, -11}, {15, -6},
    };
    for (int i = 0; i < count; i++) {
        int d = (int)(esp_random() % 16);
        int sp = speed / 2 + (int)(esp_random() % (unsigned)(speed + 1));
        spawn_particle(x, y, dirs[d][0] * sp / 16, dirs[d][1] * sp / 16 - 8, 10 + (int)(esp_random() % 10),
                       (esp_random() & 1) ? col : col2);
    }
}

static void step_particles(void)
{
    for (int i = 0; i < MAX_PARTICLES; i++) {
        particle_t *p = &s_pt[i];
        if (!p->life) continue;
        p->x += p->vx;
        p->y += p->vy;
        p->vy += 3;                   // 重力
        p->vx = (int16_t)(p->vx * 15 / 16);
        p->life--;
    }
}

static void draw_particles(void)
{
    for (int i = 0; i < MAX_PARTICLES; i++) {
        const particle_t *p = &s_pt[i];
        if (!p->life) continue;
        int sz = (p->life > 12) ? 3 : 2;
        rect(p->x / 16, p->y / 16, sz, sz, p->col);
    }
}

static void say(int who, int zh, int ticks)
{
    s_say[who].active = true;
    s_say[who].zh = zh;
    s_say[who].ticks = ticks;
    s_say[who].who = who;
}

static void shake(int frames) { if (frames > s_shake) s_shake = frames; }

static uint16_t fx_color(skill_fx_t fx)
{
    switch (fx) {
        case FX_PYROBLAST: case FX_LAVA_BURST: return C_ORANGE;
        case FX_FROSTBOLT: case FX_MOONFIRE:   return C_ICE;
        case FX_CHAOS_BOLT:                    return C_FEL;
        case FX_SHADOWBOLT: case FX_MIND_BLAST:return C_PURPLE;
        case FX_CHAIN_LGT:                     return C_CYAN;
        case FX_STARFIRE: case FX_HAMMER_SKY: case FX_AIM_SHOT: return C_GOLD;
        case FX_KILL_CMD: case FX_EVISCERATE: case FX_SHADOWSTEP: return C_FIRE_RED;
        default:                               return C_WHITE;
    }
}

static void spawn_float_text(int x, int y, const char *txt, uint16_t col)
{
    for (int i = 0; i < 3; i++) {
        if (!s_ft[i].active) {
            s_ft[i].active = true;
            s_ft[i].x = x;
            s_ft[i].y = y;
            s_ft[i].ticks = 22;
            s_ft[i].color = col;
            s_ft[i].zh = -1;
            snprintf(s_ft[i].text, sizeof(s_ft[i].text), "%s", txt);
            return;
        }
    }
    s_ft[0].active = true;
    s_ft[0].x = x;
    s_ft[0].y = y;
    s_ft[0].ticks = 22;
    s_ft[0].color = col;
    s_ft[0].zh = -1;
    snprintf(s_ft[0].text, sizeof(s_ft[0].text), "%s", txt);
}

// 中文＋數字的浮動文字（例如「爆擊 42」）
static void spawn_float_zh(int x, int y, int zh, const char *num, uint16_t col)
{
    spawn_float_text(x, y, num, col);
    for (int i = 0; i < 3; i++) {
        if (s_ft[i].active && s_ft[i].x == x && s_ft[i].y == y && s_ft[i].zh < 0) {
            s_ft[i].zh = zh;
            s_ft[i].ticks = 26;
            return;
        }
    }
}

static void start_new_match(void)
{
    static int s_next_a = 0;
    static int s_next_h = 4;

    // Cycle/randomize so all 9 classes appear frequently on both sides
    wow_class_t ca = (wow_class_t)((s_next_a + (esp_random() % 3)) % CLS_COUNT);
    wow_class_t ch = (wow_class_t)((s_next_h + 1 + (esp_random() % 4)) % CLS_COUNT);
    if (ch == ca) ch = (wow_class_t)((ca + 1) % CLS_COUNT);
    s_next_a = (ca + 1) % CLS_COUNT;
    s_next_h = (ch + 2) % CLS_COUNT;

    // Subtle anti-burn-in horizontal shift (-8..+8 px) each match
    s_arena_shift = (int)(esp_random() % 17) - 8;

    memset(s_f, 0, sizeof(s_f));
    s_f[0].cls = ca;
    s_f[0].hp = s_f[0].max_hp = 100;
    s_f[0].base_x = 34 + s_arena_shift;
    s_f[0].cur_x = s_f[0].base_x;
    s_f[0].cur_y = 74;

    s_f[1].cls = ch;
    s_f[1].hp = s_f[1].max_hp = 100;
    s_f[1].base_x = 174 + s_arena_shift;
    s_f[1].cur_x = s_f[1].base_x;
    s_f[1].cur_y = 74;

    memset(&s_atk, 0, sizeof(s_atk));
    memset(s_ft, 0, sizeof(s_ft));
    s_turn = (int)(esp_random() & 1U);
    s_turn_cooldown = 14;
    s_ko_timer = 0;

    snprintf(s_banner, sizeof(s_banner), "A:%s VS H:%s", s_classes[ca].name, s_classes[ch].name);
    s_banner_col = C_GOLD;
    s_banner_zh = ZH_BN_FIGHT;
    s_banner_zh2 = -1;
    memset(s_pt, 0, sizeof(s_pt));
    memset(s_say, 0, sizeof(s_say));
    say(0, ZH_SAY_FOR_ALLIANCE, 22);
    s_turn_cooldown = 24;   // 先讓雙方喊完口號
}

static void apply_skill_impact(int atk_idx, int def_idx, skill_fx_t fx)
{
    fighter_t *att = &s_f[atk_idx];
    fighter_t *def = &s_f[def_idx];

    if (fx == FX_DIV_SHIELD || fx == FX_PW_SHIELD) {
        int heal = 16 + (int)(esp_random() % 12);
        att->hp += heal;
        if (att->hp > att->max_hp) att->hp = att->max_hp;
        att->shield_frames = 36;
        char buf[12];
        snprintf(buf, sizeof(buf), "+%d", heal);
        spawn_float_zh(att->cur_x - 6, att->cur_y - 10, ZH_FT_HEAL, buf, C_HP_GREEN);
        spawn_burst(att->cur_x + 16, att->cur_y + 16, C_GOLD, C_WHITE, 14, 30);
        if (att->hp < 60) say(atk_idx, ZH_SAY_HEAL_UP, 18);
        return;
    }

    int base_dmg = 19 + (int)(esp_random() % 15); // 19..33
    bool crit = s_atk.ultimate || ((esp_random() % 100) < 28);
    if (crit) base_dmg = (base_dmg * 14) / 10;
    if (s_atk.ultimate) base_dmg = (base_dmg * 15) / 10;

    int tx = def->cur_x + 16, ty = def->cur_y + 16;
    uint16_t fc = fx_color(fx);
    if (def->shield_frames > 0) {
        base_dmg /= 3;
        if (base_dmg < 4) base_dmg = 4;
        spawn_float_zh(def->cur_x - 2, def->cur_y - 14, ZH_FT_ABSORB, "", C_GOLD);
        spawn_burst(tx, ty, C_GOLD, C_WHITE, 10, 24);
        shake(2);
    } else {
        char buf[24];
        if (crit) {
            snprintf(buf, sizeof(buf), "%d!", base_dmg);
            spawn_float_zh(def->cur_x - 12, def->cur_y - 12, ZH_FT_CRIT, buf, C_GOLD);
        } else {
            snprintf(buf, sizeof(buf), "-%d", base_dmg);
            spawn_float_text(def->cur_x, def->cur_y - 10, buf, C_FIRE_RED);
        }
        spawn_burst(tx, ty, fc, crit ? C_GOLD : C_WHITE, s_atk.ultimate ? 40 : (crit ? 22 : 12), s_atk.ultimate ? 70 : (crit ? 46 : 30));
        shake(s_atk.ultimate ? 10 : (crit ? 5 : 2));
        if (crit) { s_flash = s_atk.ultimate ? 3 : 1; s_flash_col = s_atk.ultimate ? C_WHITE : fc; }
    }

    if (fx == FX_FROSTBOLT) {
        def->frozen_frames = 26;
    }
    if (fx == FX_STARFIRE) {
        // Druid rejuvenation tick
        att->hp = (att->hp + 8 > att->max_hp) ? att->max_hp : (att->hp + 8);
        spawn_float_text(att->cur_x + 6, att->cur_y - 8, "+8", C_HP_GREEN);
    }

    def->hp -= base_dmg;
    def->hit_flash = 8;
    if (def->hp > 0 && def->hp < 35 && !def->said_low) {
        def->said_low = true;
        say(def_idx, ZH_SAY_NOT_OVER, 22);
    }
    if (def->hp <= 0) {
        def->hp = 0;
        def->ko = true;
        s_ko_timer = 46;
        s_banner_zh2 = s_classes[att->cls].zh_name;
        say(atk_idx, ZH_SAY_VICTORY, 40);
        spawn_burst(tx, ty, fc, C_GOLD, 30, 60);
        shake(8);
        if (atk_idx == 0) {
            s_ally_wins++;
            snprintf(s_banner, sizeof(s_banner), "ALLIANCE %s WIN!", s_classes[att->cls].name);
            s_banner_col = C_ALLY_BLUE;
            s_banner_zh = ZH_BN_ALLIANCE_WIN;
        } else {
            s_horde_wins++;
            snprintf(s_banner, sizeof(s_banner), "HORDE %s WIN!", s_classes[att->cls].name);
            s_banner_col = C_HORDE_RED;
            s_banner_zh = ZH_BN_HORDE_WIN;
        }
    }
}

static void step_simulation(void)
{
    s_frame++;

    for (int i = 0; i < 2; i++) {
        if (s_f[i].hit_flash > 0) s_f[i].hit_flash--;
        if (s_f[i].shield_frames > 0) s_f[i].shield_frames--;
        if (s_f[i].frozen_frames > 0) s_f[i].frozen_frames--;
    }
    for (int i = 0; i < 3; i++) {
        if (s_ft[i].active) {
            s_ft[i].y -= 1;
            if (--s_ft[i].ticks <= 0) s_ft[i].active = false;
        }
    }
    step_particles();
    if (s_shake > 0) s_shake--;
    if (s_flash > 0) s_flash--;
    for (int i = 0; i < 2; i++) {
        if (s_say[i].active && --s_say[i].ticks <= 0) {
            s_say[i].active = false;
            // 開場：聯盟喊完換部落
            if (i == 0 && s_say[0].zh == ZH_SAY_FOR_ALLIANCE && !s_atk.active && s_ko_timer == 0) {
                say(1, ZH_SAY_FOR_HORDE, 22);
            }
        }
    }

    if (s_ko_timer > 0) {
        if (--s_ko_timer == 0) {
            start_new_match();
        }
        return;
    }

    if (s_atk.active) {
        int a = s_atk.attacker;
        int d = 1 - a;
        int t = s_atk.tick;
        int dur = s_atk.duration;
        int dir = (a == 0) ? 1 : -1;

        // Movement for melee/teleport skills
        if (s_atk.fx == FX_CHARGE || s_atk.fx == FX_WHIRLWIND || s_atk.fx == FX_EVISCERATE) {
            int half = dur / 2;
            int target_x = s_f[d].base_x - dir * 28;
            if (t <= half) {
                s_f[a].cur_x = s_f[a].base_x + ((target_x - s_f[a].base_x) * t) / half;
            } else {
                s_f[a].cur_x = target_x + ((s_f[a].base_x - target_x) * (t - half)) / (dur - half);
            }
        } else if (s_atk.fx == FX_SHADOWSTEP) {
            if (t < 6) {
                s_f[a].hidden = true;
            } else if (t < dur - 5) {
                s_f[a].hidden = false;
                // Appear BEHIND the enemy!
                s_f[a].cur_x = s_f[d].base_x + dir * 24;
            } else {
                s_f[a].hidden = false;
                s_f[a].cur_x = s_f[a].base_x;
            }
        } else {
            s_f[a].cur_x = s_f[a].base_x;
            s_f[a].hidden = false;
        }

        // 投射物拖尾粒子
        int impact_tick = (dur * 6) / 10;
        if (t < impact_tick && s_atk.fx != FX_DIV_SHIELD && s_atk.fx != FX_PW_SHIELD) {
            int sx = s_f[a].base_x + (a == 0 ? 30 : 2), tx = s_f[d].base_x + 16;
            int pxp = sx + ((tx - sx) * t) / (impact_tick ? impact_tick : 1);
            spawn_particle(pxp, s_f[a].cur_y + 14 + (int)(esp_random() % 7) - 3, -dir * 6, -4 - (int)(esp_random() % 6), 8,
                           (t & 1) ? fx_color(s_atk.fx) : C_WHITE);
        }
        // 奧義蓄力：腳下聚氣
        if (s_atk.ultimate && t < impact_tick && (t & 1)) {
            spawn_particle(s_f[a].cur_x + 16 + (int)(esp_random() % 25) - 12, s_f[a].cur_y + 32, 0, -30, 12, fx_color(s_atk.fx));
        }

        // Trigger impact at midpoint
        if (!s_atk.impact_done && t >= impact_tick) {
            s_atk.impact_done = true;
            apply_skill_impact(a, d, s_atk.fx);
        }

        s_atk.tick++;
        if (s_atk.tick >= dur) {
            s_atk.active = false;
            s_f[a].cur_x = s_f[a].base_x;
            s_f[a].hidden = false;
            s_turn = 1 - s_turn;
            s_turn_cooldown = 10 + (int)(esp_random() % 8);
        }
    } else {
        if (s_turn_cooldown > 0) {
            s_turn_cooldown--;
        } else {
            int a = s_turn;
            const class_info_t *ci = &s_classes[s_f[a].cls];
            bool use_b = ((esp_random() & 1U) != 0);
            // Paladin/Priest prefer heal-shield more often when below 60% HP
            if ((s_f[a].cls == CLS_PALADIN || s_f[a].cls == CLS_PRIEST) && s_f[a].hp < 60) {
                use_b = ((esp_random() % 100) < 60);
            }
            s_atk.active = true;
            s_atk.attacker = a;
            s_atk.fx = use_b ? ci->fx_b : ci->fx_a;
            s_atk.label = use_b ? ci->skill_b : ci->skill_a;
            s_atk.tick = 0;
            s_atk.duration = 22;
            s_atk.impact_done = false;
            s_atk.zh_label = use_b ? ci->zh_b : ci->zh_a;
            // 奧義：血量低於 40% 時每場一次機會（治療招式除外）
            s_atk.ultimate = false;
            if (!s_f[a].ult_used && s_f[a].hp < 40 && s_atk.fx != FX_DIV_SHIELD && s_atk.fx != FX_PW_SHIELD &&
                (esp_random() % 100) < 70) {
                s_atk.ultimate = true;
                s_f[a].ult_used = true;
                s_atk.duration = 34;
                say(a, ZH_SAY_ULTIMATE, 24);
            } else if ((esp_random() % 100) < 30) {
                say(a, ((esp_random() & 1) ? ZH_SAY_TAKE_THIS : ZH_SAY_HERE_I_COME), 16);
            }

            snprintf(s_banner, sizeof(s_banner), "%c:%s", (a == 0) ? 'A' : 'H', s_atk.label);
            s_banner_col = ci->color;
            s_banner_zh = s_atk.zh_label;
            s_banner_zh2 = s_atk.ultimate ? ZH_BN_ULTIMATE : -1;
        }
    }
}

static void draw_chibi_fighter(int idx)
{
    const fighter_t *f = &s_f[idx];
    if (f->hidden) return;

    bool flip = (idx == 1);
    const class_info_t *ci = &s_classes[f->cls];
    uint16_t armor = ci->color;
    uint16_t skin = (idx == 0) ? C_SKIN_ALLY : C_SKIN_HORD;
    if (f->hit_flash > 0 && (f->hit_flash & 1)) {
        armor = C_WHITE;
        skin = C_WHITE;
    } else if (f->frozen_frames > 0) {
        armor = C_ICE;
    }

    int ox = f->cur_x;
    int oy = f->cur_y;

    // Idle bounce or knockback or KO fall
    if (f->ko) {
        // Lying knocked-out silhouette on ground
        rect(ox + 2, oy + 22, 28, 10, armor);
        rect(ox + (flip ? 20 : 2), oy + 18, 10, 10, skin);
        // Dizzy X eyes
        px(ox + (flip ? 23 : 5), oy + 21, C_FIRE_RED);
        px(ox + (flip ? 25 : 7), oy + 23, C_FIRE_RED);
        px(ox + (flip ? 25 : 7), oy + 21, C_FIRE_RED);
        px(ox + (flip ? 23 : 5), oy + 23, C_FIRE_RED);
        return;
    }

    int bob = ((s_frame / 5 + idx) & 1) ? -2 : 0;
    if (s_ko_timer > 0 && !f->ko) {
        // Winner celebration jump!
        bob = ((s_frame / 3) & 1) ? -8 : 0;
    }
    if (f->hit_flash > 0) {
        ox += flip ? 4 : -4;
    }
    oy += bob;

    // Ground shadow
    rect(f->cur_x + 4, f->cur_y + 30, 24, 3, C_DARK);

    // Chibi Head (gx=4..11, gy=2..7)
    spx(ox, oy, 4, 2, 8, 6, flip, skin);
    // Cute expressive eyes
    spx(ox, oy, 9, 4, 1, 2, flip, C_BLACK);
    spx(ox, oy, 6, 4, 1, 2, flip, C_BLACK);
    // Faction shoulder accent
    uint16_t fac_col = (idx == 0) ? C_ALLY_BLUE : C_HORDE_RED;

    // Body / Armor (gx=4..11, gy=8..12)
    spx(ox, oy, 4, 8, 8, 5, flip, armor);
    spx(ox, oy, 4, 8, 2, 2, flip, fac_col); // Faction pauldron
    // Legs (animated step)
    int step = ((s_frame / 5 + idx) & 1);
    spx(ox, oy, 5, 13, 2, 3 - step, flip, C_DARK);
    spx(ox, oy, 9, 13, 2, 2 + step, flip, C_DARK);

    // Class-specific Headgear + Iconic Weapon!
    bool casting = (s_atk.active && s_atk.attacker == idx && s_atk.tick < 12);
    int wy = casting ? -1 : 0;

    switch (f->cls) {
        case CLS_WARRIOR:
            // Horned steel helm
            spx(ox, oy, 4, 1, 8, 2, flip, C_STEEL);
            spx(ox, oy, 3, 0, 1, 2, flip, C_WHITE);
            spx(ox, oy, 12, 0, 1, 2, flip, C_WHITE);
            // Greatsword
            spx(ox, oy, 12, 4 + wy, 2, 7, flip, C_STEEL);
            spx(ox, oy, 11, 10 + wy, 4, 1, flip, C_GOLD);
            break;
        case CLS_MAGE:
            // Pointed wizard hat
            spx(ox, oy, 3, 2, 10, 1, flip, C_ALLY_BLUE);
            spx(ox, oy, 5, 0, 6, 2, flip, C_ALLY_BLUE);
            spx(ox, oy, 7, -1, 2, 1, flip, C_CYAN);
            // Arcane staff with glowing orb
            spx(ox, oy, 12, 4 + wy, 1, 10, flip, C_BROWN);
            spx(ox, oy, 11, 2 + wy, 3, 2, flip, casting ? C_ORANGE : C_CYAN);
            break;
        case CLS_HUNTER:
            // Ranger hood + green visor
            spx(ox, oy, 3, 1, 10, 2, flip, rgb565_be(72, 130, 56));
            // Bow
            spx(ox, oy, 12, 5 + wy, 1, 7, flip, C_BROWN);
            spx(ox, oy, 13, 6 + wy, 1, 5, flip, C_GOLD);
            break;
        case CLS_PALADIN:
            // Golden winged crown/helm
            spx(ox, oy, 4, 1, 8, 2, flip, C_GOLD);
            spx(ox, oy, 6, 0, 4, 1, flip, C_WHITE);
            // Golden War Hammer
            spx(ox, oy, 12, 5 + wy, 1, 8, flip, C_BROWN);
            spx(ox, oy, 11, 3 + wy, 4, 3, flip, C_GOLD);
            break;
        case CLS_ROGUE:
            // Dark stealth hood + headband
            spx(ox, oy, 4, 1, 8, 2, flip, C_DARK);
            spx(ox, oy, 4, 3, 8, 1, flip, C_HORDE_RED);
            // Dual glowing daggers
            spx(ox, oy, 12, 8 + wy, 3, 1, flip, C_FEL);
            spx(ox, oy, 1, 9 - wy, 3, 1, flip, C_GOLD);
            break;
        case CLS_PRIEST:
            // Golden Halo above white hood
            spx(ox, oy, 5, -1, 6, 1, flip, C_GOLD);
            spx(ox, oy, 4, 1, 8, 2, flip, C_WHITE);
            // Holy Staff
            spx(ox, oy, 12, 4 + wy, 1, 10, flip, C_GOLD);
            spx(ox, oy, 11, 2 + wy, 3, 2, flip, C_WHITE);
            break;
        case CLS_WARLOCK:
            // Demon horns + dark purple hood
            spx(ox, oy, 4, 1, 8, 2, flip, C_DARK_PURP);
            spx(ox, oy, 3, -1, 2, 2, flip, C_FEL);
            spx(ox, oy, 11, -1, 2, 2, flip, C_FEL);
            // Fel Staff
            spx(ox, oy, 12, 4 + wy, 1, 10, flip, C_DARK_PURP);
            spx(ox, oy, 11, 2 + wy, 3, 2, flip, C_FEL);
            break;
        case CLS_SHAMAN:
            // Spirit Wolf Helm
            spx(ox, oy, 4, 1, 8, 2, flip, C_WOLF);
            spx(ox, oy, 4, -1, 2, 2, flip, C_CYAN);
            spx(ox, oy, 10, -1, 2, 2, flip, C_CYAN);
            // Lightning Totem
            spx(ox, oy, 12, 6 + wy, 2, 7, flip, C_BROWN);
            spx(ox, oy, 12, 5 + wy, 2, 2, flip, C_CYAN);
            break;
        case CLS_DRUID:
            // Antlers!
            spx(ox, oy, 3, -1, 2, 2, flip, C_BROWN);
            spx(ox, oy, 11, -1, 2, 2, flip, C_BROWN);
            spx(ox, oy, 4, 1, 8, 2, flip, C_ORANGE);
            // Nature Staff
            spx(ox, oy, 12, 4 + wy, 1, 10, flip, C_BROWN);
            spx(ox, oy, 11, 2 + wy, 3, 2, flip, C_HP_GREEN);
            break;
        default:
            break;
    }

    // Hunter's mini pet wolf sitting beside them (or dashing during KILL CMD!)
    if (f->cls == CLS_HUNTER) {
        int pet_x = flip ? (ox - 18) : (ox + 34);
        int pet_y = f->cur_y + 18 + (((s_frame / 4) & 1) ? -1 : 0);
        if (s_atk.active && s_atk.attacker == idx && s_atk.fx == FX_KILL_CMD) {
            int d = 1 - idx;
            int t = s_atk.tick, dur = s_atk.duration, half = dur / 2;
            int tx = s_f[d].base_x + (flip ? 16 : 0);
            if (t <= half) pet_x = pet_x + ((tx - pet_x) * t) / half;
            else pet_x = tx + ((pet_x - tx) * (t - half)) / (dur - half);
        }
        rect(pet_x, pet_y + 4, 12, 7, C_WOLF);           // wolf body
        rect(pet_x + (flip ? -2 : 10), pet_y, 6, 6, C_WOLF); // wolf head
        px(pet_x + (flip ? -1 : 14), pet_y + 2, C_GOLD); // glowing eye
        rect(pet_x + 1, pet_y + 11, 2, 3, C_GRAY);
        rect(pet_x + 9, pet_y + 11, 2, 3, C_GRAY);
    }

    // Active Shield Bubble (Paladin Divine Shield / Priest PW:Shield)
    if (f->shield_frames > 0) {
        uint16_t scol = (f->cls == CLS_PALADIN) ? C_GOLD : C_WHITE;
        circle_ring(ox + 16, oy + 16, 20, scol);
    }
}

static void draw_skill_fx(void)
{
    if (!s_atk.active) return;
    int a = s_atk.attacker;
    int d = 1 - a;
    int t = s_atk.tick;
    int dur = s_atk.duration;
    int sx = s_f[a].base_x + (a == 0 ? 30 : 2);
    int sy = s_f[a].cur_y + 14;
    int tx = s_f[d].base_x + 16;
    int ty = s_f[d].cur_y + 16;

    int proj_end = (dur * 6) / 10;
    int prog_x = (t < proj_end) ? (sx + ((tx - sx) * t) / proj_end) : tx;

    // 奧義：蓄力時身上光環＋集中線，命中後三重衝擊波
    if (s_atk.ultimate) {
        uint16_t uc = fx_color(s_atk.fx);
        int cx = s_f[a].cur_x + 16, cy = s_f[a].cur_y + 16;
        if (t < proj_end) {
            int r = 22 - (t * 14) / (proj_end ? proj_end : 1);
            circle_ring(cx, cy, r, (t & 1) ? uc : C_WHITE);
            for (int k = 0; k < 8; k++) {
                static const int8_t ex[8] = {30, 22, 0, -22, -30, -22, 0, 22};
                static const int8_t ey[8] = {0, 22, 30, 22, 0, -22, -30, -22};
                int len = 6 + ((t + k) % 4) * 3;
                draw_line(cx + ex[k], cy + ey[k], cx + ex[k] * (30 - len) / 30, cy + ey[k] * (30 - len) / 30, 1, uc);
            }
        } else {
            int k = t - proj_end;
            circle_ring(tx, ty, 8 + k * 4, uc);
            if (k > 2) circle_ring(tx, ty, 4 + (k - 2) * 4, C_WHITE);
            if (k > 4) circle_ring(tx, ty, 2 + (k - 4) * 3, C_GOLD);
            draw_line(tx - 40, ty, tx + 40, ty, 1, C_WHITE);
            draw_line(tx, ty - 40, tx, ty + 40, 1, C_WHITE);
        }
    }

    switch (s_atk.fx) {
        case FX_PYROBLAST:
            if (t < proj_end) {
                circle_fill(prog_x, sy, 8, C_FIRE_RED);
                circle_fill(prog_x, sy, 5, C_ORANGE);
                circle_fill(prog_x, sy, 2, C_GOLD);
                // Trailing sparks
                int dir = (a == 0) ? -1 : 1;
                circle_fill(prog_x + dir * 10, sy - 3, 2, C_ORANGE);
                circle_fill(prog_x + dir * 16, sy + 2, 2, C_FIRE_RED);
            } else {
                int r = 6 + (t - proj_end) * 2;
                circle_ring(tx, ty, r, C_FIRE_RED);
                circle_ring(tx, ty, r > 3 ? r - 3 : 1, C_GOLD);
            }
            break;

        case FX_FROSTBOLT:
            if (t < proj_end) {
                rect(prog_x - 8, sy - 2, 16, 4, C_CYAN);
                rect(prog_x - 4, sy - 4, 8, 8, C_ICE);
            } else {
                circle_ring(tx, ty, 10 + (t - proj_end), C_ICE);
            }
            break;

        case FX_AIM_SHOT:
            if (t < proj_end) {
                draw_line(prog_x - 10, sy, prog_x + 10, sy, 2, C_GOLD);
                rect(prog_x + (a == 0 ? 8 : -10), sy - 2, 4, 5, C_WHITE);
            } else {
                circle_ring(tx, ty, 8 + (t - proj_end), C_GOLD);
            }
            break;

        case FX_KILL_CMD:
            if (t >= proj_end - 2 && t <= proj_end + 5) {
                // Red beast claw slashes on target
                draw_line(tx - 10, ty - 10, tx + 10, ty + 10, 2, C_FIRE_RED);
                draw_line(tx - 6,  ty - 12, tx + 12, ty + 6,  2, C_ORANGE);
            }
            break;

        case FX_CHARGE:
            if (t < proj_end) {
                // Blue-white speed lines behind charging warrior
                int cx = s_f[a].cur_x + (a == 0 ? -6 : 36);
                rect(cx, sy - 6, 12, 2, C_CYAN);
                rect(cx, sy,     16, 2, C_WHITE);
                rect(cx, sy + 6, 10, 2, C_CYAN);
            } else {
                circle_ring(tx, ty, 8 + (t - proj_end) * 2, C_GOLD);
            }
            break;

        case FX_WHIRLWIND:
            if (t >= 4 && t <= dur - 4) {
                int cx = s_f[a].cur_x + 16;
                int cy = s_f[a].cur_y + 16;
                circle_ring(cx, cy, 18, (t & 1) ? C_STEEL : C_WHITE);
                draw_line(cx - 20, cy, cx + 20, cy, 2, C_CYAN);
            }
            break;

        case FX_HAMMER_SKY:
            if (t < proj_end) {
                int hy = 28 + ((ty - 34) * t) / proj_end;
                rect(tx - 8, hy, 16, 10, C_GOLD);
                rect(tx - 2, hy + 10, 4, 12, C_BROWN);
            } else {
                circle_ring(tx, ty, 8 + (t - proj_end) * 2, C_GOLD);
                rect(tx - 18, ty + 12, 36, 3, C_WHITE);
            }
            break;

        case FX_SHADOWSTEP:
        case FX_EVISCERATE:
            if (t >= proj_end - 2 && t <= proj_end + 6) {
                draw_line(tx - 12, ty - 12, tx + 12, ty + 12, 2, C_GOLD);
                draw_line(tx + 12, ty - 12, tx - 12, ty + 12, 2, C_FIRE_RED);
            }
            break;

        case FX_MIND_BLAST:
            if (t >= 3 && t < dur - 2) {
                int r = 4 + t;
                if (r > 22) r = 22;
                circle_ring(tx, ty, r, C_PURPLE);
                circle_ring(tx, ty, r / 2, C_WHITE);
            }
            break;

        case FX_CHAOS_BOLT:
            if (t < proj_end) {
                int wave = ((t & 2) ? 6 : -6);
                circle_fill(prog_x, sy + wave, 7, C_FEL);
                circle_fill(prog_x, sy + wave, 3, C_WHITE);
            } else {
                circle_ring(tx, ty, 6 + (t - proj_end) * 2, C_FEL);
            }
            break;

        case FX_SHADOWBOLT:
            if (t < proj_end) {
                circle_fill(prog_x, sy, 6, C_DARK_PURP);
                circle_fill(prog_x, sy, 3, C_PURPLE);
            } else {
                circle_ring(tx, ty, 6 + (t - proj_end) * 2, C_PURPLE);
            }
            break;

        case FX_CHAIN_LGT:
            if (t >= 4 && t <= proj_end + 5) {
                int segs = 6;
                int px0 = sx, py0 = sy;
                for (int s = 1; s <= segs; s++) {
                    int px1 = sx + ((tx - sx) * s) / segs;
                    int py1 = (s == segs) ? ty : (sy + ((s & 1) ? -10 : 10) + ((t & 1) ? 3 : -3));
                    draw_line(px0, py0, px1, py1, 2, (t & 1) ? C_CYAN : C_WHITE);
                    px0 = px1; py0 = py1;
                }
            }
            break;

        case FX_LAVA_BURST:
            if (t < proj_end) {
                circle_fill(prog_x, sy, 7, C_FIRE_RED);
                circle_fill(prog_x, sy, 4, C_GOLD);
            } else {
                circle_fill(tx, ty, 12 - (t - proj_end), C_ORANGE);
            }
            break;

        case FX_MOONFIRE:
            if (t >= 4 && t <= proj_end + 5) {
                int bw = (t & 1) ? 14 : 10;
                rect(tx - bw / 2, 28, bw, ty - 14, C_CYAN);
                rect(tx - 3, 28, 6, ty - 14, C_WHITE);
                circle_ring(tx, ty, 12, C_ICE);
            }
            break;

        case FX_STARFIRE:
            if (t < proj_end) {
                int sy_drop = 28 + ((ty - 28) * t) / proj_end;
                circle_fill(tx, sy_drop, 6, C_PURPLE);
                circle_fill(tx, sy_drop, 3, C_GOLD);
            } else {
                circle_ring(tx, ty, 8 + (t - proj_end) * 2, C_GOLD);
            }
            break;

        case FX_DIV_SHIELD:
        case FX_PW_SHIELD:
        default:
            break;
    }
}

void wow_screensaver_render(uint16_t *fb, int w, int h, uint32_t now_ms, wow_draw_text_fn draw_text)
{
    if (!fb || !draw_text) return;
    g_fb = fb;
    g_w = w;
    g_h = h;

    if (!s_inited) {
        s_inited = true;
        start_new_match();
        s_last_step_ms = now_ms;
    }

    if ((now_ms - s_last_step_ms) >= 50) {
        s_last_step_ms = now_ms;
        step_simulation();
    }

    // 全螢幕閃光（爆擊／奧義命中瞬間）
    if (s_flash > 0) {
        g_ox = g_oy = 0;
        rect(0, 0, w, h, s_flash_col ? s_flash_col : C_WHITE);
        return;
    }

    // Pure black background (anti-burn-in & high contrast)
    g_ox = g_oy = 0;
    rect(0, 0, w, h, C_BLACK);

    // 奧義期間背景暗紅＋集中線
    if (s_atk.active && s_atk.ultimate) {
        uint16_t bg = (s_atk.attacker == 0) ? rgb565_be(8, 16, 40) : rgb565_be(40, 8, 12);
        rect(0, 28, w, 82, bg);
        for (int k = 0; k < 6; k++) {
            int yy = 32 + ((s_frame * 7 + k * 13) % 74);
            rect(0, yy, w, 1, rgb565_be(60, 60, 80));
        }
    }

    // ---- Top HUD: Alliance (left) vs Horde (right) ----
    const class_info_t *ca = &s_classes[s_f[0].cls];
    const class_info_t *ch = &s_classes[s_f[1].cls];

    // 左：[A] 中文職業名 勝場
    rect(4, 3, 12, 11, C_ALLY_BLUE);
    draw_text(7, 5, "A", 1, C_WHITE);
    draw_zh(ca->zh_name, 19, 2, ca->color, false);
    char score_l[10];
    snprintf(score_l, sizeof(score_l), "W%u", (unsigned)s_ally_wins);
    draw_text(19 + zh_w(ca->zh_name) + 4, 5, score_l, 1, C_GRAY);

    // 右：勝場 中文職業名 [H]
    rect(w - 16, 3, 12, 11, C_HORDE_RED);
    draw_text(w - 13, 5, "H", 1, C_WHITE);
    int rx = w - 19 - zh_w(ch->zh_name);
    draw_zh(ch->zh_name, rx, 2, ch->color, false);
    char score_r[10];
    snprintf(score_r, sizeof(score_r), "W%u", (unsigned)s_horde_wins);
    draw_text(rx - 4 - (int)strlen(score_r) * 6, 5, score_r, 1, C_GRAY);

    // Center VS / KO
    draw_text(w / 2 - 6, 5, (s_ko_timer > 0) ? "KO" : "VS", 1, (s_ko_timer > 0) ? C_GOLD : C_GRAY);

    // HP Bars (y=17..24)，殘血時閃爍
    const int hp_w = 96;
    for (int i = 0; i < 2; i++) {
        int bx = (i == 0) ? 4 : (w - 4 - hp_w);
        rect(bx, 17, hp_w, 7, C_HP_BG);
        int fw = (s_f[i].hp * hp_w) / s_f[i].max_hp;
        uint16_t hc = (s_f[i].hp > 50) ? C_HP_GREEN : ((s_f[i].hp > 25) ? C_HP_YELLOW : C_HP_RED);
        if (s_f[i].hp <= 25 && (s_frame & 2)) hc = C_WHITE;
        if (fw > 0) rect(i == 0 ? bx : (bx + hp_w - fw), 17, fw, 7, hc);
        rect(bx, 24, hp_w, 1, C_DARK);
    }

    // ---- 競技場（套用震動）----
    if (s_shake > 0) {
        g_ox = (int)(esp_random() % 5) - 2;
        g_oy = (int)(esp_random() % 3) - 1;
        if (s_shake > 6) { g_ox *= 2; g_oy *= 2; }
    }

    // 地面＋陣營光暈
    rect(8, 108, w - 16, 2, C_GROUND);
    rect(s_f[0].base_x + 4, 108, 24, 2, C_ALLY_BLUE);
    rect(s_f[1].base_x + 4, 108, 24, 2, C_HORDE_RED);

    draw_chibi_fighter(0);
    draw_chibi_fighter(1);
    draw_skill_fx();
    draw_particles();

    // ---- 浮動數字（中文＋數字）----
    for (int i = 0; i < 3; i++) {
        if (!s_ft[i].active) continue;
        int fx = s_ft[i].x;
        if (s_ft[i].zh >= 0) {
            draw_zh(s_ft[i].zh, fx, s_ft[i].y - 3, s_ft[i].color, true);
            fx += zh_w(s_ft[i].zh) + 2;
        }
        if (s_ft[i].text[0]) draw_text(fx, s_ft[i].y, s_ft[i].text, 1, s_ft[i].color);
    }

    // ---- 對話泡泡 ----
    for (int i = 0; i < 2; i++) {
        if (!s_say[i].active || s_f[i].hidden) continue;
        int tw = zh_w(s_say[i].zh), th = zh_h(s_say[i].zh);
        int bw = tw + 8, bh = th + 6;
        int bx = s_f[i].cur_x + 16 - bw / 2;
        if (bx < 2) bx = 2;
        if (bx + bw > w - 2) bx = w - 2 - bw;
        int by = s_f[i].cur_y - bh - 6;
        if (by < 27) by = 27;
        uint16_t edge = (i == 0) ? C_ALLY_BLUE : C_HORDE_RED;
        rect(bx, by, bw, bh, edge);
        rect(bx + 1, by + 1, bw - 2, bh - 2, C_DARK);
        int tail_x = s_f[i].cur_x + 14;
        rect(tail_x, by + bh, 4, 2, edge);
        rect(tail_x + 1, by + bh + 2, 2, 2, edge);
        draw_zh(s_say[i].zh, bx + 4, by + 3, C_WHITE, false);
    }

    g_ox = g_oy = 0;

    // ---- 下方招式名稱（中文 16px，置中）----
    if (s_banner_zh >= 0) {
        int w1 = zh_w(s_banner_zh), w2 = zh_w(s_banner_zh2);
        int total = w1 + (w2 ? (w2 + 6) : 0);
        int bx = (w - total) / 2;
        if (bx < 2) bx = 2;
        uint16_t col = s_banner_col ? s_banner_col : C_WHITE;
        // 奧義時標題閃爍金色
        if (s_atk.active && s_atk.ultimate && (s_frame & 1)) col = C_GOLD;
        draw_zh(s_banner_zh, bx, 116, col, true);
        if (w2) draw_zh(s_banner_zh2, bx + w1 + 6, 116 + (16 - zh_h(s_banner_zh2)), s_banner_zh2 == ZH_BN_ULTIMATE ? C_FIRE_RED : C_WHITE, true);
    } else {
        int blen = (int)strlen(s_banner);
        int bscale = (blen <= 18) ? 2 : 1;
        int bw = blen * 6 * bscale;
        int bx = (w - bw) / 2;
        if (bx < 4) bx = 4;
        draw_text(bx, (bscale == 2) ? 116 : 120, s_banner, bscale, s_banner_col ? s_banner_col : C_WHITE);
    }
}
