#pragma once

#include <stdbool.h>
#include <stdint.h>
#include "lcd_ui.h"

typedef enum {
    FISH_IDLE = 0,
    FISH_LURE,
    FISH_OPEN_ITEMS,
    FISH_TRASH,
    FISH_CASTING,
    FISH_COOLDOWN,
    FISH_LISTENING,
    FISH_BITE_DELAY,
    FISH_RECAST_PAUSE,
} fish_state_t;

typedef struct {
    uint16_t threshold;        // 0..1000 splash trigger threshold (default 60)
    char     cast_key[16];     // default "-"
    char     interact_key[16]; // default "f"
    char     lure_key[16];     // default "8" (supports combos: ctrl+8, shift+1, alt+2, c8, f9)
    uint32_t lure_interval_s;  // 0 = disabled, default 600 (10 min)
    char     open_key[16];     // default "9"
    uint16_t open_every;       // 0 = disabled, default 15 casts
    char     trash_key[16];    // default "0"
    uint16_t trash_every;      // 0 = disabled, default 20 casts
    uint16_t cast_ignore_ms;   // default 2200 ms
    uint16_t max_listen_ms;    // default 22000 ms
    uint32_t max_casts;        // 0 = unlimited; auto-stop when run_casts reaches this
    uint32_t max_catches;      // 0 = unlimited; auto-stop when run_catches reaches this
} fish_config_t;

typedef struct {
    bool     armed;
    fish_state_t state;
    uint16_t level;
    uint16_t peak;
    uint32_t casts;
    uint32_t catches;
    uint32_t run_casts;        // casts in current BOOT-armed run
    uint32_t run_catches;      // catches in current BOOT-armed run
    uint32_t timeouts;
    uint32_t lures;
    uint32_t opens;
    uint32_t trashes;
} fish_stats_t;

// Thread-safe engine accessors implemented in main.c
void fish_engine_get_config(fish_config_t *out);
void fish_engine_set_config(const fish_config_t *cfg);
void fish_engine_get_stats(fish_stats_t *out);
void fish_engine_set_armed(bool armed);
void fish_engine_reset_stats(void);
void fish_engine_trigger_maintenance(const char *what); // "lure", "open", "trash"
const char *fish_state_name(fish_state_t st);

// LCD dual-mode (Fishing / Combat) and power (Screensaver / Sleep) control
typedef struct {
    bool     screensaver_enabled;
    uint32_t screensaver_seconds;
    bool     sleep_enabled;
    uint32_t sleep_seconds;
} lcd_power_cfg_t;

void lcd_ctrl_note_hid_action(const char *action, const char *key_label, bool count_hid);
void lcd_ctrl_set_combat_status(const char *spec, const char *mode, const char *state);
void lcd_ctrl_set_combat_summary(const char *summary);
void lcd_ctrl_set_combat_summary_ex(const char *summary, const char lines[4][16], uint8_t count, bool fullscreen, uint32_t duration_ms);
void lcd_ctrl_set_style(const lcd_style_cfg_t *style);
void lcd_ctrl_get_style(lcd_style_cfg_t *out);
void lcd_ctrl_note_lcd_test(const char *msg);
void lcd_ctrl_set_power_cfg(bool saver_en, uint32_t saver_s, bool sleep_en, uint32_t sleep_s);
void lcd_ctrl_get_power_cfg(lcd_power_cfg_t *out);
void lcd_ctrl_wake(bool switch_to_fishing);
