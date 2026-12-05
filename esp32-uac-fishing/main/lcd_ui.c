#include "lcd_ui.h"
#include "wow_screensaver.h"

#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/spi_master.h"
#include "esp_heap_caps.h"
#include "esp_lcd_panel_io.h"
#include "esp_lcd_panel_ops.h"
#include "esp_lcd_panel_vendor.h"
#include "esp_log.h"

static const char *TAG = "lcd_ui";

// Exact pins matching esp32/platformio.ini
#define LCD_PIN_MOSI   11
#define LCD_PIN_SCLK   12
#define LCD_PIN_CS     10
#define LCD_PIN_DC      8
#define LCD_PIN_RST     9
#define LCD_PIN_BL      7

#define LCD_W          240
#define LCD_H          135
#define LCD_SPI_HOST   SPI2_HOST

static esp_lcd_panel_handle_t s_panel = NULL;
static uint16_t *s_fb = NULL;
static bool s_sleeping = false;

static inline uint16_t rgb565_be(uint8_t r, uint8_t g, uint8_t b)
{
    uint16_t c = (uint16_t)(((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3));
    return (uint16_t)((c >> 8) | (c << 8)); // SPI ST7789 big-endian byte order
}

#define COL_BG      rgb565_be(12, 16, 26)
#define COL_BAR_BG  rgb565_be(32, 38, 54)
#define COL_WHITE   rgb565_be(245, 248, 255)
#define COL_GRAY    rgb565_be(140, 150, 170)
#define COL_GREEN   rgb565_be(46, 213, 115)
#define COL_YELLOW  rgb565_be(255, 200, 55)
#define COL_RED     rgb565_be(255, 75, 92)
#define COL_CYAN    rgb565_be(56, 220, 255)
#define COL_BLUE    rgb565_be(52, 120, 246)

// Compact 5x7 uppercase/digits/symbols font (ASCII 32..95)
static const uint8_t s_font5x7[64][5] = {
    {0x00,0x00,0x00,0x00,0x00}, // ' ' 32
    {0x00,0x00,0x5F,0x00,0x00}, // '!' 33
    {0x00,0x07,0x00,0x07,0x00}, // '"' 34
    {0x14,0x7F,0x14,0x7F,0x14}, // '#' 35
    {0x24,0x2A,0x7F,0x2A,0x12}, // '$' 36
    {0x23,0x13,0x08,0x64,0x62}, // '%' 37
    {0x36,0x49,0x55,0x22,0x50}, // '&' 38
    {0x00,0x05,0x03,0x00,0x00}, // ''' 39
    {0x00,0x1C,0x22,0x41,0x00}, // '(' 40
    {0x00,0x41,0x22,0x1C,0x00}, // ')' 41
    {0x14,0x08,0x3E,0x08,0x14}, // '*' 42
    {0x08,0x08,0x3E,0x08,0x08}, // '+' 43
    {0x00,0x50,0x30,0x00,0x00}, // ',' 44
    {0x08,0x08,0x08,0x08,0x08}, // '-' 45
    {0x00,0x60,0x60,0x00,0x00}, // '.' 46
    {0x20,0x10,0x08,0x04,0x02}, // '/' 47
    {0x3E,0x51,0x49,0x45,0x3E}, // '0' 48
    {0x00,0x42,0x7F,0x40,0x00}, // '1' 49
    {0x42,0x61,0x51,0x49,0x46}, // '2' 50
    {0x21,0x41,0x45,0x4B,0x31}, // '3' 51
    {0x18,0x14,0x12,0x7F,0x10}, // '4' 52
    {0x27,0x45,0x45,0x45,0x39}, // '5' 53
    {0x3C,0x4A,0x49,0x49,0x30}, // '6' 54
    {0x01,0x71,0x09,0x05,0x03}, // '7' 55
    {0x36,0x49,0x49,0x49,0x36}, // '8' 56
    {0x06,0x49,0x49,0x29,0x1E}, // '9' 57
    {0x00,0x36,0x36,0x00,0x00}, // ':' 58
    {0x00,0x56,0x36,0x00,0x00}, // ';' 59
    {0x08,0x14,0x22,0x41,0x00}, // '<' 60
    {0x14,0x14,0x14,0x14,0x14}, // '=' 61
    {0x00,0x41,0x22,0x14,0x08}, // '>' 62
    {0x02,0x01,0x51,0x09,0x06}, // '?' 63
    {0x32,0x49,0x79,0x41,0x3E}, // '@' 64
    {0x7E,0x11,0x11,0x11,0x7E}, // 'A' 65
    {0x7F,0x49,0x49,0x49,0x36}, // 'B' 66
    {0x3E,0x41,0x41,0x41,0x22}, // 'C' 67
    {0x7F,0x41,0x41,0x22,0x1C}, // 'D' 68
    {0x7F,0x49,0x49,0x49,0x41}, // 'E' 69
    {0x7F,0x09,0x09,0x09,0x01}, // 'F' 70
    {0x3E,0x41,0x49,0x49,0x7A}, // 'G' 71
    {0x7F,0x08,0x08,0x08,0x7F}, // 'H' 72
    {0x00,0x41,0x7F,0x41,0x00}, // 'I' 73
    {0x20,0x40,0x41,0x3F,0x01}, // 'J' 74
    {0x7F,0x08,0x14,0x22,0x41}, // 'K' 75
    {0x7F,0x40,0x40,0x40,0x40}, // 'L' 76
    {0x7F,0x02,0x0C,0x02,0x7F}, // 'M' 77
    {0x7F,0x04,0x08,0x10,0x7F}, // 'N' 78
    {0x3E,0x41,0x41,0x41,0x3E}, // 'O' 79
    {0x7F,0x09,0x09,0x09,0x06}, // 'P' 80
    {0x3E,0x41,0x51,0x21,0x5E}, // 'Q' 81
    {0x7F,0x09,0x19,0x29,0x46}, // 'R' 82
    {0x46,0x49,0x49,0x49,0x31}, // 'S' 83
    {0x01,0x01,0x7F,0x01,0x01}, // 'T' 84
    {0x3F,0x40,0x40,0x40,0x3F}, // 'U' 85
    {0x1F,0x20,0x40,0x20,0x1F}, // 'V' 86
    {0x3F,0x40,0x38,0x40,0x3F}, // 'W' 87
    {0x63,0x14,0x08,0x14,0x63}, // 'X' 88
    {0x07,0x08,0x70,0x08,0x07}, // 'Y' 89
    {0x61,0x51,0x49,0x45,0x43}, // 'Z' 90
    {0x00,0x7F,0x41,0x41,0x00}, // '[' 91
    {0x02,0x04,0x08,0x10,0x20}, // '\' 92
    {0x00,0x41,0x41,0x7F,0x00}, // ']' 93
    {0x04,0x02,0x01,0x02,0x04}, // '^' 94
    {0x40,0x40,0x40,0x40,0x40}, // '_' 95
};

static void fb_fill_rect(int x, int y, int w, int h, uint16_t color)
{
    if (!s_fb) return;
    if (x < 0) { w += x; x = 0; }
    if (y < 0) { h += y; y = 0; }
    if (x + w > LCD_W) w = LCD_W - x;
    if (y + h > LCD_H) h = LCD_H - y;
    if (w <= 0 || h <= 0) return;

    for (int row = y; row < y + h; row++) {
        uint16_t *dst = &s_fb[row * LCD_W + x];
        for (int col = 0; col < w; col++) {
            dst[col] = color;
        }
    }
}

static void fb_draw_char(int x, int y, char c, int scale, uint16_t color)
{
    if (c >= 'a' && c <= 'z') c = (char)(c - 'a' + 'A');
    if (c < 32 || c > 95) c = '?';
    const uint8_t *glyph = s_font5x7[c - 32];
    for (int col = 0; col < 5; col++) {
        uint8_t bits = glyph[col];
        for (int row = 0; row < 7; row++) {
            if (bits & (1U << row)) {
                fb_fill_rect(x + col * scale, y + row * scale, scale, scale, color);
            }
        }
    }
}

static void fb_draw_text(int x, int y, const char *s, int scale, uint16_t color)
{
    while (*s) {
        fb_draw_char(x, y, *s++, scale, color);
        x += 6 * scale;
    }
}

void lcd_ui_init(void)
{
    gpio_config_t bl_cfg = {
        .pin_bit_mask = (1ULL << LCD_PIN_BL),
        .mode = GPIO_MODE_OUTPUT,
    };
    gpio_config(&bl_cfg);
    gpio_set_level(LCD_PIN_BL, 1);

    spi_bus_config_t buscfg = {
        .sclk_io_num = LCD_PIN_SCLK,
        .mosi_io_num = LCD_PIN_MOSI,
        .miso_io_num = -1,
        .quadwp_io_num = -1,
        .quadhd_io_num = -1,
        .max_transfer_sz = LCD_W * LCD_H * sizeof(uint16_t),
    };
    ESP_ERROR_CHECK(spi_bus_initialize(LCD_SPI_HOST, &buscfg, SPI_DMA_CH_AUTO));

    esp_lcd_panel_io_handle_t io_handle = NULL;
    esp_lcd_panel_io_spi_config_t io_config = {
        .dc_gpio_num = LCD_PIN_DC,
        .cs_gpio_num = LCD_PIN_CS,
        .pclk_hz = 27 * 1000 * 1000,
        .lcd_cmd_bits = 8,
        .lcd_param_bits = 8,
        .spi_mode = 0,
        .trans_queue_depth = 4,
    };
    ESP_ERROR_CHECK(esp_lcd_new_panel_io_spi((esp_lcd_spi_bus_handle_t)LCD_SPI_HOST, &io_config, &io_handle));

    esp_lcd_panel_dev_config_t panel_config = {
        .reset_gpio_num = LCD_PIN_RST,
        .rgb_ele_order = LCD_RGB_ELEMENT_ORDER_RGB,
        .bits_per_pixel = 16,
    };
    ESP_ERROR_CHECK(esp_lcd_new_panel_st7789(io_handle, &panel_config, &s_panel));
    ESP_ERROR_CHECK(esp_lcd_panel_reset(s_panel));
    ESP_ERROR_CHECK(esp_lcd_panel_init(s_panel));
    ESP_ERROR_CHECK(esp_lcd_panel_invert_color(s_panel, true));
    ESP_ERROR_CHECK(esp_lcd_panel_swap_xy(s_panel, true));
    ESP_ERROR_CHECK(esp_lcd_panel_mirror(s_panel, true, false));
    ESP_ERROR_CHECK(esp_lcd_panel_set_gap(s_panel, 40, 53));
    ESP_ERROR_CHECK(esp_lcd_panel_disp_on_off(s_panel, true));

    s_fb = heap_caps_malloc(LCD_W * LCD_H * sizeof(uint16_t), MALLOC_CAP_DMA);
    if (!s_fb) {
        ESP_LOGE(TAG, "Failed to allocate LCD framebuffer");
    } else {
        ESP_LOGI(TAG, "ST7789 LCD initialized (240x135)");
    }
}

void lcd_ui_set_sleep(bool sleeping)
{
    if (!s_panel) return;
    if (sleeping && !s_sleeping) {
        gpio_set_level(LCD_PIN_BL, 0);
        esp_lcd_panel_disp_on_off(s_panel, false);
        s_sleeping = true;
    } else if (!sleeping && s_sleeping) {
        esp_lcd_panel_disp_on_off(s_panel, true);
        gpio_set_level(LCD_PIN_BL, 1);
        s_sleeping = false;
    }
}

bool lcd_ui_is_sleeping(void)
{
    return s_sleeping;
}

void lcd_ui_render(const lcd_ui_state_t *st)
{
    if (!s_panel || !s_fb || !st || s_sleeping) return;

    fb_fill_rect(0, 0, LCD_W, LCD_H, COL_BG);

    // Row 1 (y=0..24): Big state badge + AUD status (all scale=2, 12x14px per char)
    uint16_t badge_col = st->armed ? COL_BLUE : rgb565_be(48, 56, 74);
    if (st->armed && strcmp(st->state_label, "BITE!") == 0) {
        badge_col = COL_RED;
    }
    fb_fill_rect(0, 0, LCD_W, 24, badge_col);

    const char *short_state = "IDLE";
    if (strcmp(st->state_label, "CASTING") == 0) short_state = "CAST";
    else if (strcmp(st->state_label, "SETTLING") == 0) short_state = "WAIT";
    else if (strcmp(st->state_label, "LISTENING") == 0) short_state = "FISH";
    else if (strcmp(st->state_label, "BITE!") == 0) short_state = "BITE!";
    else if (strcmp(st->state_label, "LOOT WAIT") == 0) short_state = "LOOT";
    else if (strcmp(st->state_label, "LURE") == 0) short_state = "LURE";
    else if (strcmp(st->state_label, "OPEN") == 0) short_state = "OPEN";
    else if (strcmp(st->state_label, "TRASH") == 0) short_state = "TRASH";

    fb_draw_text(6, 5, short_state, 2, COL_WHITE);

    if (!st->usb_mounted) {
        fb_draw_text(144, 5, "NO USB", 2, COL_GRAY);
    } else if (st->audio_streaming) {
        fb_draw_text(156, 5, "AUD:ON", 2, COL_CYAN);
    } else {
        fb_draw_text(144, 5, "NO AUD", 2, COL_YELLOW);
    }

    // Row 2 (y=30..56): Tall VU Meter bar (w=228, h=26)
    const int bar_x = 6, bar_y = 30, bar_w = 228, bar_h = 26;
    fb_fill_rect(bar_x, bar_y, bar_w, bar_h, COL_BAR_BG);

    uint16_t lvl = st->level > 1000 ? 1000 : st->level;
    uint16_t pk  = st->peak > 1000 ? 1000 : st->peak;
    uint16_t thr = st->threshold > 1000 ? 1000 : st->threshold;

    int fill_w = (lvl * bar_w) / 1000;
    uint16_t fill_col = COL_GREEN;
    if (lvl >= thr) {
        fill_col = COL_RED;
    } else if (lvl >= (thr * 7) / 10) {
        fill_col = COL_YELLOW;
    }
    if (fill_w > 0) {
        fb_fill_rect(bar_x, bar_y + 2, fill_w, bar_h - 4, fill_col);
    }

    // Thick Peak hold marker (3px)
    int pk_x = bar_x + (pk * (bar_w - 3)) / 1000;
    fb_fill_rect(pk_x, bar_y + 1, 3, bar_h - 2, COL_WHITE);

    // Thick Threshold marker line (4px)
    int thr_x = bar_x + (thr * (bar_w - 4)) / 1000;
    fb_fill_rect(thr_x, bar_y - 3, 4, bar_h + 6, COL_CYAN);

    // Row 3 (y=64..85): HUGE scale=3 live Level & Peak (18x21px per char)
    char lvl_str[12], pk_str[12];
    snprintf(lvl_str, sizeof(lvl_str), "L:%3u", (unsigned)lvl);
    snprintf(pk_str, sizeof(pk_str), "P:%3u", (unsigned)pk);
    fb_draw_text(8, 64, lvl_str, 3, (lvl >= thr) ? COL_RED : COL_WHITE);
    fb_draw_text(124, 64, pk_str, 3, COL_YELLOW);

    // Row 4 (y=94..108): scale=2 Threshold + Catches/Casts
    char thr_str[16], cnt_str[16];
    snprintf(thr_str, sizeof(thr_str), "THR:%3u", (unsigned)thr);
    snprintf(cnt_str, sizeof(cnt_str), "OK:%lu/%lu",
             (unsigned long)st->catches, (unsigned long)st->casts);
    fb_draw_text(8, 94, thr_str, 2, COL_CYAN);
    fb_draw_text(116, 94, cnt_str, 2, COL_GREEN);

    // Row 5 (y=116..130): scale=2 Wi-Fi IP when connected, otherwise button hint
    if (st->ip_str && st->ip_str[0] != '\0') {
        fb_draw_text(8, 116, st->ip_str, 2, COL_GRAY);
    } else {
        fb_draw_text(8, 116, st->armed ? "BOOT:STOP" : "BOOT:GO  HLD:T", 2, COL_GRAY);
    }

    esp_lcd_panel_draw_bitmap(s_panel, 0, 0, LCD_W, LCD_H, s_fb);
}

static inline uint16_t rgb24_to_565(uint32_t rgb)
{
    return rgb565_be((uint8_t)((rgb >> 16) & 0xFFU),
                     (uint8_t)((rgb >> 8) & 0xFFU),
                     (uint8_t)(rgb & 0xFFU));
}

// 16x16 像素圖案點陣（與 Python lcd_settings.py 即時預覽 1:1 對應）
static const uint16_t s_icons16[7][16] = {
    // 1: dagger
    {0x0006,0x000E,0x001C,0x0038,0x0070,0x00E0,0x01C0,0x0380,0x0700,0x3E00,0x1C00,0x3A00,0x7000,0xE000,0xC000,0x0000},
    // 2: swords
    {0x6006,0x700E,0x381C,0x1C38,0x0E70,0x07E0,0x03C0,0x07E0,0x0E70,0x3C3C,0x1818,0x381C,0x700E,0x6006,0x0000,0x0000},
    // 3: shield
    {0x03C0,0x1FF8,0x3FFC,0x399C,0x399C,0x399C,0x3FFC,0x399C,0x1DB8,0x1DB8,0x0FF0,0x07E0,0x03C0,0x0180,0x0000,0x0000},
    // 4: flame
    {0x0180,0x0380,0x03C0,0x07C0,0x0EE0,0x1C70,0x1930,0x3BB8,0x3BB8,0x3BB8,0x3C78,0x1FF0,0x0FE0,0x07C0,0x0000,0x0000},
    // 5: skull
    {0x0FF0,0x3FFC,0x7FFE,0x7FFE,0x718E,0x718E,0x7FFE,0x3E7C,0x3FFC,0x1FF8,0x0DB0,0x0DB0,0x0FF0,0x0000,0x0000,0x0000},
    // 6: star
    {0x0180,0x0180,0x03C0,0x03C0,0x7FFE,0x3FFC,0x1FF8,0x0FF0,0x0FF0,0x1E78,0x1C38,0x381C,0x300C,0x0000,0x0000,0x0000},
    // 7: fish
    {0x0000,0x03E0,0x0FF8,0x1FFC,0x5FDE,0x6FC6,0x7FFE,0x7FFE,0x6FFE,0x5FFC,0x1FFC,0x0FF8,0x03E0,0x0000,0x0000,0x0000},
};

static void fb_draw_icon16(int x, int y, uint8_t icon_id, uint16_t col)
{
    if (icon_id < 1 || icon_id > 7) return;
    const uint16_t *rows = s_icons16[icon_id - 1];
    for (int ry = 0; ry < 16; ry++) {
        uint16_t bits = rows[ry];
        int py = y + ry;
        if (py < 0 || py >= LCD_H) continue;
        for (int rx = 0; rx < 16; rx++) {
            if (bits & (uint16_t)(0x8000U >> rx)) {
                int px = x + rx;
                if (px >= 0 && px < LCD_W) {
                    s_fb[py * LCD_W + px] = col;
                }
            }
        }
    }
}

void lcd_ui_render_combat(const lcd_combat_state_t *st)
{
    if (!s_panel || !s_fb || !st || s_sleeping) return;

    const lcd_style_cfg_t *sty = &st->style;
    uint16_t bg_col   = rgb24_to_565(sty->bg_rgb);
    uint16_t key_col  = rgb24_to_565(sty->key_rgb);
    uint16_t stat_col = rgb24_to_565(sty->stat_rgb);
    uint16_t icon_col = rgb24_to_565(sty->icon_rgb);

    fb_fill_rect(0, 0, LCD_W, LCD_H, bg_col);

    // Row 1 (y=0..24): Mode badge (ST / AOE / PAUSED custom colors) + 16x16 icon + live rate
    uint16_t hdr_col = rgb24_to_565(sty->hdr_st_rgb);
    const char *base_name = (sty->title[0] != '\0') ? sty->title : (st->spec[0] ? st->spec : "COMBAT");
    char title_buf[24] = "COMBAT";
    if (strcmp(st->last_action, "TEST") == 0 || strcmp(st->last_action, "CFG") == 0) {
        hdr_col = rgb565_be(24, 130, 82);
        snprintf(title_buf, sizeof(title_buf), "%s", (strcmp(st->last_action, "TEST") == 0) ? "LCD TEST" : "LCD CFG");
    } else if (strcmp(st->last_action, "REL ALL") == 0) {
        hdr_col = COL_RED;
        snprintf(title_buf, sizeof(title_buf), "REL ALL");
    } else if (strcmp(st->state, "PAUSED") == 0) {
        hdr_col = rgb24_to_565(sty->hdr_pause_rgb);
        snprintf(title_buf, sizeof(title_buf), "%.7s PAUSE", base_name);
    } else if (strcmp(st->mode, "AOE") == 0) {
        hdr_col = rgb24_to_565(sty->hdr_aoe_rgb);
        snprintf(title_buf, sizeof(title_buf), "%.8s AOE", base_name);
    } else {
        hdr_col = rgb24_to_565(sty->hdr_st_rgb);
        if (sty->title[0] || st->spec[0]) {
            snprintf(title_buf, sizeof(title_buf), "%.9s ST", base_name);
        } else {
            snprintf(title_buf, sizeof(title_buf), "COMBAT");
        }
    }
    fb_fill_rect(0, 0, LCD_W, 24, hdr_col);

    int tx = 6;
    if (sty->icon_id >= 1 && sty->icon_id <= 7) {
        fb_draw_icon16(tx, 4, sty->icon_id, icon_col);
        tx += 20;
    }
    int hscale = (sty->hdr_scale == 1) ? 1 : 2;
    int hy = (hscale == 1) ? 8 : 5;
    fb_draw_text(tx, hy, title_buf, hscale, COL_WHITE);

    if (!st->usb_mounted) {
        fb_draw_text(168, 5, "NO USB", 2, COL_YELLOW);
    } else if (sty->show_rate) {
        char rate_str[16];
        snprintf(rate_str, sizeof(rate_str), "%lu/S", (unsigned long)st->rate_per_sec);
        int rw = (int)strlen(rate_str) * 12;
        fb_draw_text(LCD_W - rw - 6, 5, rate_str, 2, COL_CYAN);
    }

    // Row 2 (y=32..64): HUGE active key / action display (custom prefix, scale & color)
    char big_str[24];
    if (strcmp(st->last_action, "TEST") == 0 || strcmp(st->last_action, "CFG") == 0 ||
        strcmp(st->last_action, "REL ALL") == 0) {
        snprintf(big_str, sizeof(big_str), "%s", st->last_key[0] ? st->last_key : st->last_action);
    } else if (strcmp(st->last_action, "CLICK") == 0 || strcmp(st->last_action, "M-DN") == 0 ||
               strcmp(st->last_action, "M-UP") == 0) {
        snprintf(big_str, sizeof(big_str), "CLK:%s", st->last_key[0] ? st->last_key : "L");
    } else if (strcmp(st->last_action, "MOVE") == 0 || strcmp(st->last_action, "SCROLL") == 0) {
        snprintf(big_str, sizeof(big_str), "%s", st->last_key[0] ? st->last_key : st->last_action);
    } else if (sty->key_prefix[0] != '\0') {
        snprintf(big_str, sizeof(big_str), "%s%s", sty->key_prefix, st->last_key[0] ? st->last_key : "-");
    } else {
        snprintf(big_str, sizeof(big_str), "%s", st->last_key[0] ? st->last_key : "-");
    }

    int len = (int)strlen(big_str);
    int scale = (int)sty->key_scale;
    if (scale < 2 || scale > 4) {
        scale = 4; // auto
        if (len > 12) scale = 2;
        else if (len > 9) scale = 3;
    }
    int text_w = len * 6 * scale;
    int text_h = 7 * scale;
    int bx = (LCD_W - text_w) / 2;
    if (bx < 4) bx = 4;
    int by = 30 + (36 - text_h) / 2;
    fb_draw_text(bx, by, big_str, scale, key_col);

    // Subtle divider bar
    fb_fill_rect(6, 70, LCD_W - 12, 2, COL_BAR_BG);

    // Row 3 (y=76..90): scale=2 Key count & total HID count
    if (sty->show_counts) {
        char cnt_str[16], hid_str[16];
        snprintf(cnt_str, sizeof(cnt_str), "CNT:%lu", (unsigned long)st->key_count);
        snprintf(hid_str, sizeof(hid_str), "HID:%lu", (unsigned long)st->hid_count);
        fb_draw_text(8, 76, cnt_str, 2, stat_col);
        fb_draw_text(122, 76, hid_str, 2, COL_GREEN);
    }

    // Row 4 & 5: UDP count + last action + Wi-Fi IP
    if (sty->show_footer) {
        char udp_str[16];
        snprintf(udp_str, sizeof(udp_str), "UDP:%lu", (unsigned long)st->udp_count);
        fb_draw_text(8, 96, udp_str, 2, COL_WHITE);
        fb_draw_text(122, 96, st->last_action[0] ? st->last_action : "IDLE", 2, COL_GRAY);

        if (st->ip_str && st->ip_str[0] != '\0') {
            fb_draw_text(8, 116, st->ip_str, 2, COL_GRAY);
        } else {
            fb_draw_text(8, 116, "BOOT:FISHING", 2, COL_GRAY);
        }
    }

    esp_lcd_panel_draw_bitmap(s_panel, 0, 0, LCD_W, LCD_H, s_fb);
}

void lcd_ui_render_screensaver(uint32_t now_ms, const char *ip_str)
{
    if (!s_panel || !s_fb || s_sleeping) return;
    (void)ip_str;
    wow_screensaver_render(s_fb, LCD_W, LCD_H, now_ms, fb_draw_text);
    esp_lcd_panel_draw_bitmap(s_panel, 0, 0, LCD_W, LCD_H, s_fb);
}
