#pragma once

#include <stdbool.h>
#include <stdint.h>

typedef struct {
    bool usb_mounted;
    bool audio_streaming;
    bool armed;
    const char *state_label;
    const char *ip_str;   // Empty string if Wi-Fi not connected
    uint16_t level;       // 0..1000 current RMS level
    uint16_t peak;        // 0..1000 peak hold
    uint16_t threshold;   // 0..1000 trigger threshold
    uint32_t casts;
    uint32_t catches;
} lcd_ui_state_t;

typedef enum {
    LCD_ICON_NONE   = 0,
    LCD_ICON_DAGGER = 1,
    LCD_ICON_SWORDS = 2,
    LCD_ICON_SHIELD = 3,
    LCD_ICON_FLAME  = 4,
    LCD_ICON_SKULL  = 5,
    LCD_ICON_STAR   = 6,
    LCD_ICON_FISH   = 7,
} lcd_icon_id_t;

typedef struct {
    char     title[16];       // Custom header title (empty = use spec)
    char     key_prefix[8];   // Custom key prefix (e.g. "KEY:", "ATK:", or "")
    uint8_t  icon_id;         // lcd_icon_id_t (0..7)
    uint32_t bg_rgb;          // 0xRRGGBB
    uint32_t hdr_st_rgb;      // 0xRRGGBB
    uint32_t hdr_aoe_rgb;     // 0xRRGGBB
    uint32_t hdr_pause_rgb;   // 0xRRGGBB
    uint32_t key_rgb;         // 0xRRGGBB
    uint32_t stat_rgb;        // 0xRRGGBB
    uint32_t icon_rgb;        // 0xRRGGBB
    uint8_t  hdr_scale;       // 1 or 2
    uint8_t  key_scale;       // 0=auto, 2, 3, 4
    bool     show_rate;
    bool     show_counts;
    bool     show_footer;
} lcd_style_cfg_t;

typedef struct {
    bool usb_mounted;
    const char *ip_str;
    char spec[16];        // e.g. "OUTLAW", "ASSA", "SUBTLETY"
    char mode[8];         // "ST" or "AOE"
    char state[12];       // "RUN" or "PAUSED"
    char last_action[16]; // e.g. "TAP", "CLICK", "TEST", "CFG"
    char last_key[16];    // e.g. "1", "2", "RIGHT", "ALL UP"
    uint32_t key_count;   // cumulative count for current key
    uint32_t hid_count;   // total HID actions executed
    uint32_t udp_count;   // total UDP control packets received
    uint32_t rate_per_sec;// HID actions in the last 1000 ms
    lcd_style_cfg_t style;
} lcd_combat_state_t;

void lcd_ui_init(void);
void lcd_ui_set_sleep(bool sleeping);
bool lcd_ui_is_sleeping(void);
void lcd_ui_render(const lcd_ui_state_t *st);
void lcd_ui_render_combat(const lcd_combat_state_t *st);
void lcd_ui_render_screensaver(uint32_t now_ms, const char *ip_str);
