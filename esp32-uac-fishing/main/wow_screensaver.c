#include "wow_screensaver.h"

#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "esp_random.h"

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
} class_info_t;

static const class_info_t s_classes[CLS_COUNT] = {
    [CLS_WARRIOR] = { "WAR", rgb565_be(199, 156, 110), "CHARGE!",    FX_CHARGE,     "WHIRLWIND!", FX_WHIRLWIND },
    [CLS_MAGE]    = { "MAG", rgb565_be(63,  199, 235), "PYROBLAST!", FX_PYROBLAST,  "FROSTBOLT!", FX_FROSTBOLT },
    [CLS_HUNTER]  = { "HUN", rgb565_be(170, 211, 114), "AIM SHOT!",  FX_AIM_SHOT,   "KILL CMD!",  FX_KILL_CMD  },
    [CLS_PALADIN] = { "PAL", rgb565_be(244, 140, 186), "HAMMER!",    FX_HAMMER_SKY, "DIV SHIELD!",FX_DIV_SHIELD },
    [CLS_ROGUE]   = { "ROG", rgb565_be(255, 244, 104), "SHADOWSTEP!",FX_SHADOWSTEP, "EVISCERATE!",FX_EVISCERATE },
    [CLS_PRIEST]  = { "PRI", rgb565_be(245, 245, 255), "MIND BLAST!",FX_MIND_BLAST, "PW:SHIELD!", FX_PW_SHIELD },
    [CLS_WARLOCK] = { "WLK", rgb565_be(148, 130, 240), "CHAOS BOLT!",FX_CHAOS_BOLT, "SHADOWBOLT!",FX_SHADOWBOLT },
    [CLS_SHAMAN]  = { "SHA", rgb565_be(42,  146, 255), "CHAIN LGT!", FX_CHAIN_LGT,  "LAVA BURST!",FX_LAVA_BURST },
    [CLS_DRUID]   = { "DRU", rgb565_be(255, 124,  10), "MOONFIRE!",  FX_MOONFIRE,   "STARFIRE!",  FX_STARFIRE  },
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
} fighter_t;

typedef struct {
    bool        active;
    int         attacker;      // 0 = Alliance (left), 1 = Horde (right)
    skill_fx_t  fx;
    const char *label;
    int         tick;
    int         duration;
    bool        impact_done;
} attack_anim_t;

typedef struct {
    bool     active;
    int      x;
    int      y;
    int      ticks;
    uint16_t color;
    char     text[14];
} float_text_t;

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

// Framebuffer primitives
static uint16_t *g_fb = NULL;
static int g_w = 240, g_h = 135;

static inline void px(int x, int y, uint16_t col)
{
    if (x >= 0 && x < g_w && y >= 0 && y < g_h) {
        g_fb[y * g_w + x] = col;
    }
}

static void rect(int x, int y, int w, int h, uint16_t col)
{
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

static void spawn_float_text(int x, int y, const char *txt, uint16_t col)
{
    for (int i = 0; i < 3; i++) {
        if (!s_ft[i].active) {
            s_ft[i].active = true;
            s_ft[i].x = x;
            s_ft[i].y = y;
            s_ft[i].ticks = 22;
            s_ft[i].color = col;
            snprintf(s_ft[i].text, sizeof(s_ft[i].text), "%s", txt);
            return;
        }
    }
    s_ft[0].active = true;
    s_ft[0].x = x;
    s_ft[0].y = y;
    s_ft[0].ticks = 22;
    s_ft[0].color = col;
    snprintf(s_ft[0].text, sizeof(s_ft[0].text), "%s", txt);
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
    s_banner_col = C_WHITE;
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
        spawn_float_text(att->cur_x + 4, att->cur_y - 10, buf, C_HP_GREEN);
        return;
    }

    int base_dmg = 19 + (int)(esp_random() % 15); // 19..33
    bool crit = ((esp_random() % 100) < 28);
    if (crit) base_dmg = (base_dmg * 14) / 10;

    if (def->shield_frames > 0) {
        base_dmg /= 3;
        if (base_dmg < 4) base_dmg = 4;
        spawn_float_text(def->cur_x - 2, def->cur_y - 14, "ABSORB", C_GOLD);
    } else {
        char buf[24];
        if (crit) snprintf(buf, sizeof(buf), "CRIT %d!", base_dmg);
        else snprintf(buf, sizeof(buf), "-%d", base_dmg);
        spawn_float_text(def->cur_x - (crit ? 10 : 0), def->cur_y - 10, buf, crit ? C_GOLD : C_FIRE_RED);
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
    if (def->hp <= 0) {
        def->hp = 0;
        def->ko = true;
        s_ko_timer = 38;
        if (atk_idx == 0) {
            s_ally_wins++;
            snprintf(s_banner, sizeof(s_banner), "ALLIANCE %s WIN!", s_classes[att->cls].name);
            s_banner_col = C_ALLY_BLUE;
        } else {
            s_horde_wins++;
            snprintf(s_banner, sizeof(s_banner), "HORDE %s WIN!", s_classes[att->cls].name);
            s_banner_col = C_HORDE_RED;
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

        // Trigger impact at midpoint
        int impact_tick = (dur * 6) / 10;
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

            snprintf(s_banner, sizeof(s_banner), "%c:%s", (a == 0) ? 'A' : 'H', s_atk.label);
            s_banner_col = ci->color;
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

    // Pure black background (anti-burn-in & high contrast)
    rect(0, 0, w, h, C_BLACK);

    // ---- Top HUD: Alliance (left) vs Horde (right) ----
    const class_info_t *ca = &s_classes[s_f[0].cls];
    const class_info_t *ch = &s_classes[s_f[1].cls];

    // Left: [A] + Class + Win count
    rect(4, 3, 14, 11, C_ALLY_BLUE);
    draw_text(8, 5, "A", 1, C_WHITE);
    draw_text(21, 5, ca->name, 1, ca->color);
    char score_l[10];
    snprintf(score_l, sizeof(score_l), "W:%u", (unsigned)s_ally_wins);
    draw_text(44, 5, score_l, 1, C_GRAY);

    // Right: Win count + Class + [H]
    rect(w - 18, 3, 14, 11, C_HORDE_RED);
    draw_text(w - 14, 5, "H", 1, C_WHITE);
    draw_text(w - 40, 5, ch->name, 1, ch->color);
    char score_r[10];
    snprintf(score_r, sizeof(score_r), "W:%u", (unsigned)s_horde_wins);
    draw_text(w - 72, 5, score_r, 1, C_GRAY);

    // Center VS / KO
    draw_text(w / 2 - 6, 5, (s_ko_timer > 0) ? "KO" : "VS", 1, (s_ko_timer > 0) ? C_GOLD : C_GRAY);

    // HP Bars (y=17..24)
    const int hp_w = 96;
    rect(4, 17, hp_w, 7, C_HP_BG);
    int w0 = (s_f[0].hp * hp_w) / s_f[0].max_hp;
    uint16_t hc0 = (s_f[0].hp > 50) ? C_HP_GREEN : ((s_f[0].hp > 25) ? C_HP_YELLOW : C_HP_RED);
    if (w0 > 0) rect(4, 17, w0, 7, hc0);

    rect(w - 4 - hp_w, 17, hp_w, 7, C_HP_BG);
    int w1 = (s_f[1].hp * hp_w) / s_f[1].max_hp;
    uint16_t hc1 = (s_f[1].hp > 50) ? C_HP_GREEN : ((s_f[1].hp > 25) ? C_HP_YELLOW : C_HP_RED);
    if (w1 > 0) rect(w - 4 - w1, 17, w1, 7, hc1);

    // Subtle arena floor line
    rect(8, 108, w - 16, 2, C_GROUND);

    // ---- Draw Chibi Fighters & Skill Effects ----
    draw_chibi_fighter(0);
    draw_chibi_fighter(1);
    draw_skill_fx();

    // ---- Floating Combat Numbers ----
    for (int i = 0; i < 3; i++) {
        if (s_ft[i].active) {
            draw_text(s_ft[i].x, s_ft[i].y, s_ft[i].text, 1, s_ft[i].color);
        }
    }

    // ---- Bottom Skill Banner (y=116..130, scale=2 centered if short else scale=1) ----
    int blen = (int)strlen(s_banner);
    int bscale = (blen <= 18) ? 2 : 1;
    int bw = blen * 6 * bscale;
    int bx = (w - bw) / 2;
    if (bx < 4) bx = 4;
    int by = (bscale == 2) ? 116 : 120;
    draw_text(bx, by, s_banner, bscale, s_banner_col ? s_banner_col : C_WHITE);
}
