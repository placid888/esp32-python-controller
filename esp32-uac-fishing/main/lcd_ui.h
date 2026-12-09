#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct {
    bool usb_mounted;
    bool audio_streaming;
    bool armed;
    const char *state_label;
    const char *ip_str;   // Empty string if Wi-Fi not connected
    const char *wifi_note;// Wi-Fi 狀態短字（未連線時顯示在最下行），可為 NULL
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
    bool     key_history;     // true: 顯示最近 5 鍵歷程 (如 6>6>6>3)
    bool     keep_combat;     // true: 持續顯示戰鬥/結算畫面，不因 3 秒無操作跳回待機
    bool     key_blink;       // true: 每次新按鍵閃爍亮顯最新一顆按鍵
    bool     show_dps;        // true: 戰鬥結束顯示單場 DPS 與總傷害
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
    bool idle_identity;   // 超過 3 秒沒有新指令 → 顯示角色身分畫面（有中文點陣圖時）
    char key_history[28]; // 最近 5 鍵歷程字串，如 "6>6>6>3"
    uint16_t key_age_ms;  // 距離上次送鍵的毫秒數（供最新按鍵閃爍效果判斷）
    char dps_summary[28]; // 戰鬥結束單場結算，如 "DPS:1.2K TOT:18.4K"
    bool summary_fullscreen;       // true: 戰鬥結束全螢幕 4 格結算中
    char summary_lines[4][16];     // 最多 4 格結算文字
    uint8_t summary_line_count;    // 有效格數 0..4
    uint8_t summary_rem_sec;       // 剩餘全螢幕停留秒數
    lcd_style_cfg_t style;
} lcd_combat_state_t;

// Python 傳來的中文點陣圖（1 bit/像素，每列補滿 8 的倍數，MSB 在左）
typedef enum {
    LCD_BMP_TITLE = 0,   // 戰鬥標題列（最大 200x16）
    LCD_BMP_NAME  = 1,   // 身分畫面角色名稱（最大 240x32）
    LCD_BMP_INFO  = 2,   // 身分畫面職業／專精／英雄天賦（最大 240x16）
    LCD_BMP_LOOT  = 3,   // 釣魚畫面最新拾取（最大 240x16）
    LCD_BMP_LOOT_BIG = 4,// 拾取瞬間大字（最大 116x32，畫面上放大 2 倍顯示 4 秒）
    LCD_BMP_SUM_HDR = 5, // 全螢幕結算標題（最大 160x16）
    LCD_BMP_SUM_0   = 6, // 全螢幕結算第 1 格（最大 220x24）
    LCD_BMP_SUM_1   = 7, // 全螢幕結算第 2 格（最大 220x24）
    LCD_BMP_SUM_2   = 8, // 全螢幕結算第 3 格（最大 220x24）
    LCD_BMP_SUM_3   = 9, // 全螢幕結算第 4 格（最大 220x24）
    LCD_BMP_COUNT
} lcd_bmp_slot_t;
// w 或 h 為 0 表示清除。成功回傳 true。
bool lcd_ui_set_bitmap(int slot, int w, int h, const uint8_t *bits, size_t len, uint32_t rgb);
bool lcd_ui_has_bitmap(int slot);

void lcd_ui_init(void);
void lcd_ui_set_sleep(bool sleeping);
bool lcd_ui_is_sleeping(void);
void lcd_ui_render(const lcd_ui_state_t *st);
void lcd_ui_render_combat(const lcd_combat_state_t *st);
// Wi-Fi 設定熱點畫面：熱點名稱、密碼、網址與失敗原因
void lcd_ui_render_setup(const char *ap_ssid, const char *ap_pass, const char *reason);
void lcd_ui_render_screensaver(uint32_t now_ms, const char *ip_str);
