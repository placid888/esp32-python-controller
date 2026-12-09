#include "lcd_ui.h"
#include "lcd_zh_font.h"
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
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"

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

static void fb_draw_rect(int x, int y, int w, int h, uint16_t color)
{
    if (w <= 0 || h <= 0) return;
    fb_fill_rect(x, y, w, 1, color);
    fb_fill_rect(x, y + h - 1, w, 1, color);
    fb_fill_rect(x, y, 1, h, color);
    fb_fill_rect(x + w - 1, y, 1, h, color);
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

static const zh_glyph14_t *find_zh_glyph14(uint32_t cp)
{
    int lo = 0, hi = (int)(sizeof(s_zh_font14) / sizeof(s_zh_font14[0])) - 1;
    while (lo <= hi) {
        int mid = (lo + hi) / 2;
        if (s_zh_font14[mid].codepoint == cp) return &s_zh_font14[mid];
        if (s_zh_font14[mid].codepoint < cp) lo = mid + 1;
        else hi = mid - 1;
    }
    return NULL;
}

static int fb_zh_text_width(const char *s)
{
    if (!s) return 0;
    int w = 0;
    const unsigned char *p = (const unsigned char *)s;
    while (*p) {
        if (*p < 0x80) {
            w += 12;
            p++;
        } else if ((*p & 0xE0) == 0xC0 && p[1]) {
            w += 12;
            p += 2;
        } else if ((*p & 0xF0) == 0xE0 && p[1] && p[2]) {
            w += 15;
            p += 3;
        } else {
            p++;
        }
    }
    return w;
}

static void fb_draw_zh_text(int x, int y, const char *s, uint16_t color)
{
    if (!s || !s_fb) return;
    int cx = x;
    const unsigned char *p = (const unsigned char *)s;
    while (*p) {
        if (*p < 0x80) {
            fb_draw_char(cx, y, (char)*p, 2, color);
            cx += 12;
            p++;
        } else if ((*p & 0xE0) == 0xC0 && p[1]) {
            fb_draw_char(cx, y, '?', 2, color);
            cx += 12;
            p += 2;
        } else if ((*p & 0xF0) == 0xE0 && p[1] && p[2]) {
            uint32_t cp = ((uint32_t)(p[0] & 0x0F) << 12) |
                          ((uint32_t)(p[1] & 0x3F) << 6) |
                          ((uint32_t)(p[2] & 0x3F));
            const zh_glyph14_t *g = find_zh_glyph14(cp);
            if (g) {
                for (int r = 0; r < 14; r++) {
                    int py = y + r;
                    if (py < 0 || py >= LCD_H) continue;
                    uint16_t bits = g->rows[r];
                    for (int c = 0; c < 14; c++) {
                        if (bits & (uint16_t)(0x8000U >> c)) {
                            int px = cx + c;
                            if (px >= 0 && px < LCD_W) s_fb[py * LCD_W + px] = color;
                        }
                    }
                }
            } else {
                fb_draw_char(cx, y, '?', 2, color);
            }
            cx += 15;
            p += 3;
        } else {
            p++;
        }
    }
}

// ---------------------------------------------------------------- 中文點陣圖
#define BMP_MAX_BYTES (240 * 32 / 8)
static const uint16_t s_bmp_max_w[LCD_BMP_COUNT] = {200, 240, 240, 240, 116, 160, 220, 220, 220, 220};
static const uint16_t s_bmp_max_h[LCD_BMP_COUNT] = {16, 32, 16, 16, 32, 16, 24, 24, 24, 24};
static int64_t s_bmp_set_us[LCD_BMP_COUNT];
#define LOOT_BIG_SHOW_US (4LL * 1000000LL)
static uint8_t  s_bmp_bits[LCD_BMP_COUNT][BMP_MAX_BYTES];
static uint16_t s_bmp_w[LCD_BMP_COUNT], s_bmp_h[LCD_BMP_COUNT];
static uint32_t s_bmp_rgb[LCD_BMP_COUNT];
static SemaphoreHandle_t s_bmp_mtx = NULL;

bool lcd_ui_set_bitmap(int slot, int w, int h, const uint8_t *bits, size_t len, uint32_t rgb)
{
    if (slot < 0 || slot >= LCD_BMP_COUNT) return false;
    if (!s_bmp_mtx) s_bmp_mtx = xSemaphoreCreateMutex();
    if (!s_bmp_mtx) return false;
    bool clear = (w <= 0 || h <= 0);
    if (!clear) {
        if (w > s_bmp_max_w[slot] || h > s_bmp_max_h[slot]) return false;
        size_t need = (size_t)((w + 7) / 8) * (size_t)h;
        if (!bits || len < need) return false;
    }
    if (xSemaphoreTake(s_bmp_mtx, pdMS_TO_TICKS(50)) != pdTRUE) return false;
    if (clear) {
        s_bmp_w[slot] = s_bmp_h[slot] = 0;
    } else {
        memcpy(s_bmp_bits[slot], bits, (size_t)((w + 7) / 8) * (size_t)h);
        s_bmp_w[slot] = (uint16_t)w;
        s_bmp_h[slot] = (uint16_t)h;
        s_bmp_rgb[slot] = rgb;
        s_bmp_set_us[slot] = esp_timer_get_time();
    }
    xSemaphoreGive(s_bmp_mtx);
    return true;
}

bool lcd_ui_has_bitmap(int slot)
{
    return slot >= 0 && slot < LCD_BMP_COUNT && s_bmp_w[slot] > 0 && s_bmp_h[slot] > 0;
}

static inline uint16_t rgb24_to_565(uint32_t rgb);

// 在 (x,y) 畫點陣圖，最多畫到 max_w 寬；回傳實際寬度
static int fb_draw_bitmap(int slot, int x, int y, int max_w)
{
    if (!lcd_ui_has_bitmap(slot) || !s_bmp_mtx) return 0;
    if (xSemaphoreTake(s_bmp_mtx, pdMS_TO_TICKS(10)) != pdTRUE) return 0;
    int w = s_bmp_w[slot], h = s_bmp_h[slot];
    int stride = (w + 7) / 8;
    int dw = (max_w > 0 && w > max_w) ? max_w : w;
    uint16_t col = rgb24_to_565(s_bmp_rgb[slot]);
    for (int row = 0; row < h; row++) {
        int py = y + row;
        if (py < 0 || py >= LCD_H) continue;
        const uint8_t *line = &s_bmp_bits[slot][row * stride];
        for (int c = 0; c < dw; c++) {
            if (line[c >> 3] & (0x80 >> (c & 7))) {
                int px = x + c;
                if (px >= 0 && px < LCD_W && s_fb) s_fb[py * LCD_W + px] = col;
            }
        }
    }
    xSemaphoreGive(s_bmp_mtx);
    return dw;
}

// 2 倍放大畫點陣圖（拾取瞬間大字用）
static void fb_draw_bitmap_x2(int slot, int x, int y)
{
    if (!lcd_ui_has_bitmap(slot) || !s_bmp_mtx) return;
    if (xSemaphoreTake(s_bmp_mtx, pdMS_TO_TICKS(10)) != pdTRUE) return;
    int w = s_bmp_w[slot], h = s_bmp_h[slot];
    int stride = (w + 7) / 8;
    uint16_t col = rgb24_to_565(s_bmp_rgb[slot]);
    for (int row = 0; row < h; row++) {
        const uint8_t *line = &s_bmp_bits[slot][row * stride];
        for (int c = 0; c < w; c++) {
            if (line[c >> 3] & (0x80 >> (c & 7))) fb_fill_rect(x + c * 2, y + row * 2, 2, 2, col);
        }
    }
    xSemaphoreGive(s_bmp_mtx);
}

static int bitmap_w(int slot) { return lcd_ui_has_bitmap(slot) ? s_bmp_w[slot] : 0; }
static int bitmap_h(int slot) { return lcd_ui_has_bitmap(slot) ? s_bmp_h[slot] : 0; }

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

    // 剛拾取的 4 秒內：整個畫面顯示大字物品名稱
    if (lcd_ui_has_bitmap(LCD_BMP_LOOT_BIG) &&
        (esp_timer_get_time() - s_bmp_set_us[LCD_BMP_LOOT_BIG]) < LOOT_BIG_SHOW_US) {
        uint16_t qcol = rgb24_to_565(s_bmp_rgb[LCD_BMP_LOOT_BIG]);
        fb_fill_rect(0, 0, LCD_W, 24, qcol);
        fb_draw_zh_text(6, 5, "拾取!", 2 ? COL_BG : COL_BG);
        char cnt_str[20];
        snprintf(cnt_str, sizeof(cnt_str), "上鉤:%lu", (unsigned long)st->catches);
        fb_draw_zh_text(LCD_W - 6 - fb_zh_text_width(cnt_str), 5, cnt_str, COL_BG);
        int bw = bitmap_w(LCD_BMP_LOOT_BIG) * 2, bh = bitmap_h(LCD_BMP_LOOT_BIG) * 2;
        int bx = (LCD_W - bw) / 2, by = 24 + (LCD_H - 24 - bh) / 2;
        fb_draw_bitmap_x2(LCD_BMP_LOOT_BIG, bx < 4 ? 4 : bx, by);
        esp_lcd_panel_draw_bitmap(s_panel, 0, 0, LCD_W, LCD_H, s_fb);
        return;
    }

    // Row 1 (y=0..24): Big state badge + AUD status (all scale=2, 12x14px per char)
    uint16_t badge_col = st->armed ? COL_BLUE : rgb565_be(48, 56, 74);
    if (st->armed && strcmp(st->state_label, "BITE!") == 0) {
        badge_col = COL_RED;
    }
    fb_fill_rect(0, 0, LCD_W, 24, badge_col);

    const char *short_state = "待命";
    if (strcmp(st->state_label, "CASTING") == 0) short_state = "拋竿";
    else if (strcmp(st->state_label, "SETTLING") == 0) short_state = "等候";
    else if (strcmp(st->state_label, "LISTENING") == 0) short_state = "監聽";
    else if (strcmp(st->state_label, "BITE!") == 0) short_state = "上鉤!";
    else if (strcmp(st->state_label, "LOOT WAIT") == 0) short_state = "拾取";
    else if (strcmp(st->state_label, "LURE") == 0) short_state = "補餌";
    else if (strcmp(st->state_label, "OPEN") == 0) short_state = "開箱";
    else if (strcmp(st->state_label, "TRASH") == 0) short_state = "清雜";

    fb_draw_zh_text(6, 5, short_state, COL_WHITE);

    if (!st->usb_mounted) {
        const char *u = "未接USB";
        fb_draw_zh_text(LCD_W - 6 - fb_zh_text_width(u), 5, u, COL_GRAY);
    } else if (st->audio_streaming) {
        const char *u = "音訊正常";
        fb_draw_zh_text(LCD_W - 6 - fb_zh_text_width(u), 5, u, COL_CYAN);
    } else {
        const char *u = "無音訊";
        fb_draw_zh_text(LCD_W - 6 - fb_zh_text_width(u), 5, u, COL_YELLOW);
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

    // Row 3: 即時音量與峰值；有最新拾取時縮小一級，下方多一行中文物品名稱
    char lvl_str[16], pk_str[16];
    if (lcd_ui_has_bitmap(LCD_BMP_LOOT)) {
        snprintf(lvl_str, sizeof(lvl_str), "音量:%u", (unsigned)lvl);
        snprintf(pk_str, sizeof(pk_str), "峰值:%u", (unsigned)pk);
        fb_draw_zh_text(8, 61, lvl_str, (lvl >= thr) ? COL_RED : COL_WHITE);
        fb_draw_zh_text(124, 61, pk_str, COL_YELLOW);
        fb_draw_bitmap(LCD_BMP_LOOT, 8, 77, LCD_W - 16);
    } else {
        snprintf(lvl_str, sizeof(lvl_str), "%u", (unsigned)lvl);
        snprintf(pk_str, sizeof(pk_str), "%u", (unsigned)pk);
        fb_draw_zh_text(8, 68, "音量:", (lvl >= thr) ? COL_RED : COL_WHITE);
        fb_draw_text(52, 64, lvl_str, 3, (lvl >= thr) ? COL_RED : COL_WHITE);
        fb_draw_zh_text(124, 68, "峰值:", COL_YELLOW);
        fb_draw_text(168, 64, pk_str, 3, COL_YELLOW);
    }

    // Row 4 (y=94..108): 門檻與上鉤次數
    char thr_str[20], cnt_str[20];
    snprintf(thr_str, sizeof(thr_str), "門檻:%u", (unsigned)thr);
    snprintf(cnt_str, sizeof(cnt_str), "上鉤:%lu/%lu",
             (unsigned long)st->catches, (unsigned long)st->casts);
    fb_draw_zh_text(8, 94, thr_str, COL_CYAN);
    fb_draw_zh_text(114, 94, cnt_str, COL_GREEN);

    // Row 5 (y=116..130): IP 位址或按鍵提示
    if (st->ip_str && st->ip_str[0] != '\0') {
        fb_draw_text(8, 116, st->ip_str, 2, COL_GRAY);
    } else if (st->wifi_note && st->wifi_note[0] != '\0') {
        fb_draw_text(8, 116, st->wifi_note, 2, COL_YELLOW);
    } else {
        fb_draw_zh_text(8, 116, st->armed ? "按BOOT停止" : "按BOOT開始", COL_GRAY);
    }

    esp_lcd_panel_draw_bitmap(s_panel, 0, 0, LCD_W, LCD_H, s_fb);
}

void lcd_ui_render_setup(const char *ap_ssid, const char *ap_pass, const char *reason)
{
    if (!s_panel || !s_fb || s_sleeping) return;
    fb_fill_rect(0, 0, LCD_W, LCD_H, COL_BG);
    fb_fill_rect(0, 0, LCD_W, 24, COL_YELLOW);
    fb_draw_zh_text(6, 5, "WIFI 設定", COL_BG);

    char line[32];
    snprintf(line, sizeof(line), "%s", ap_ssid ? ap_ssid : "");
    fb_draw_text(6, 32, line, 2, COL_WHITE);
    snprintf(line, sizeof(line), "密碼:%s", ap_pass ? ap_pass : "");
    fb_draw_zh_text(6, 54, line, COL_CYAN);
    fb_draw_zh_text(6, 76, "手機連192.168.4.1", COL_GREEN);
    if (reason && reason[0]) {
        fb_draw_text(6, 104, reason, 2, COL_RED);
    } else {
        fb_draw_zh_text(6, 104, "尚未設定網路", COL_RED);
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

    // 戰鬥結束全螢幕 4 格結算卡片（停留 N 秒後自動切回；開怪按鍵立即切回）
    if (st->summary_fullscreen && sty->show_dps && st->summary_line_count > 0) {
        uint16_t hdr_col = rgb24_to_565(sty->hdr_st_rgb);
        uint16_t card_bg = rgb565_be(22, 27, 34);
        uint16_t card_bd = rgb565_be(51, 65, 85);
        uint16_t colors[4] = {COL_GREEN, COL_CYAN, COL_YELLOW, stat_col};

        fb_fill_rect(0, 0, LCD_W, 24, hdr_col);
        if (lcd_ui_has_bitmap(LCD_BMP_SUM_HDR)) {
            int hh = bitmap_h(LCD_BMP_SUM_HDR);
            fb_draw_bitmap(LCD_BMP_SUM_HDR, 6, (24 - hh) / 2, LCD_W - 48);
        } else {
            fb_draw_zh_text(6, 5, "戰鬥結算", COL_WHITE);
        }
        char rem_buf[8];
        snprintf(rem_buf, sizeof(rem_buf), "%us", (unsigned)st->summary_rem_sec);
        int rw = (int)strlen(rem_buf) * 12;
        fb_draw_text(LCD_W - rw - 6, 5, rem_buf, 2, COL_CYAN);

        uint8_t cnt = st->summary_line_count;
        if (cnt == 1) {
            fb_fill_rect(10, 34, LCD_W - 20, LCD_H - 44, card_bg);
            fb_draw_rect(10, 34, LCD_W - 20, LCD_H - 44, card_bd);
            if (lcd_ui_has_bitmap(LCD_BMP_SUM_0)) {
                int bw = bitmap_w(LCD_BMP_SUM_0), bh = bitmap_h(LCD_BMP_SUM_0);
                int cw = LCD_W - 24;
                int dw = (bw > cw) ? cw : bw;
                fb_draw_bitmap(LCD_BMP_SUM_0, 12 + (cw - dw) / 2, 34 + (LCD_H - 44 - bh) / 2, cw);
            } else {
                const char *s0 = st->summary_lines[0];
                int sc = ((int)strlen(s0) <= 12) ? 3 : 2;
                int tw = (int)strlen(s0) * 6 * sc;
                int th = 7 * sc;
                fb_draw_text((LCD_W - tw) / 2, 34 + (LCD_H - 44 - th) / 2, s0, sc, colors[0]);
            }
        } else if (cnt == 2) {
            for (int i = 0; i < 2; i++) {
                int y = 30 + i * 51;
                fb_fill_rect(8, y, LCD_W - 16, 46, card_bg);
                fb_draw_rect(8, y, LCD_W - 16, 46, card_bd);
                int bslot = LCD_BMP_SUM_0 + i;
                if (lcd_ui_has_bitmap(bslot)) {
                    int bw = bitmap_w(bslot), bh = bitmap_h(bslot);
                    int cw = LCD_W - 20;
                    int dw = (bw > cw) ? cw : bw;
                    fb_draw_bitmap(bslot, 10 + (cw - dw) / 2, y + (46 - bh) / 2, cw);
                } else {
                    const char *s = st->summary_lines[i];
                    int sc = ((int)strlen(s) <= 12) ? 3 : 2;
                    int tw = (int)strlen(s) * 6 * sc;
                    int th = 7 * sc;
                    fb_draw_text((LCD_W - tw) / 2, y + (46 - th) / 2, s, sc, colors[i]);
                }
            }
        } else {
            for (uint8_t i = 0; i < cnt && i < 4; i++) {
                int row = i / 2;
                int col = i % 2;
                int x = 6 + col * 116;
                int y = 30 + row * 51;
                int w = 112;
                int h = 46;
                fb_fill_rect(x, y, w, h, card_bg);
                fb_draw_rect(x, y, w, h, card_bd);
                int bslot = LCD_BMP_SUM_0 + i;
                if (lcd_ui_has_bitmap(bslot)) {
                    int bw = bitmap_w(bslot), bh = bitmap_h(bslot);
                    int cw = w - 6;
                    int dw = (bw > cw) ? cw : bw;
                    fb_draw_bitmap(bslot, x + 3 + (cw - dw) / 2, y + (h - bh) / 2, cw);
                } else {
                    const char *s = st->summary_lines[i];
                    int len = (int)strlen(s);
                    int sc = (len <= 9) ? 2 : 1;
                    int tw = len * 6 * sc;
                    int th = 7 * sc;
                    int tx = x + (w - tw) / 2;
                    if (tx < x + 3) tx = x + 3;
                    fb_draw_text(tx, y + (h - th) / 2, s, sc, colors[i]);
                }
            }
        }
        esp_lcd_panel_draw_bitmap(s_panel, 0, 0, LCD_W, LCD_H, s_fb);
        return;
    }

    // Row 1 (y=0..24): Mode badge + 16x16 icon + live rate
    uint16_t hdr_col = rgb24_to_565(sty->hdr_st_rgb);
    const char *base_name = (sty->title[0] != '\0') ? sty->title : (st->spec[0] ? st->spec : "戰鬥");
    char title_buf[32] = "戰鬥中";
    bool title_is_zh = true;
    // 身分畫面（停手 3 秒後）不再顯示 TEST／CFG／REL ALL 這類短暫提示
    bool transient = !(st->idle_identity && lcd_ui_has_bitmap(LCD_BMP_NAME));
    if (strcmp(st->state, "MISMATCH") != 0 && transient &&
        (strcmp(st->last_action, "TEST") == 0 || strcmp(st->last_action, "CFG") == 0)) {
        hdr_col = rgb565_be(24, 130, 82);
        snprintf(title_buf, sizeof(title_buf), "%s", (strcmp(st->last_action, "TEST") == 0) ? "螢幕測試" : "設定同步");
    } else if (transient && strcmp(st->state, "MISMATCH") != 0 && strcmp(st->last_action, "REL ALL") == 0) {
        hdr_col = COL_RED;
        snprintf(title_buf, sizeof(title_buf), "全部放開");
    } else if (strcmp(st->state, "MISMATCH") == 0) {
        hdr_col = COL_RED;
        snprintf(title_buf, sizeof(title_buf), "職業不符");
    } else if (strcmp(st->state, "PAUSED") == 0) {
        hdr_col = rgb24_to_565(sty->hdr_pause_rgb);
        snprintf(title_buf, sizeof(title_buf), "暫停");
    } else if (strcmp(st->mode, "AOE") == 0) {
        hdr_col = rgb24_to_565(sty->hdr_aoe_rgb);
        if (sty->title[0] || st->spec[0]) {
            snprintf(title_buf, sizeof(title_buf), "%.7s 群怪", base_name);
        } else {
            snprintf(title_buf, sizeof(title_buf), "群怪戰鬥");
        }
    } else {
        hdr_col = rgb24_to_565(sty->hdr_st_rgb);
        if (sty->title[0] || st->spec[0]) {
            snprintf(title_buf, sizeof(title_buf), "%.7s 單體", base_name);
        } else {
            snprintf(title_buf, sizeof(title_buf), "戰鬥中");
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
    bool special_hdr = (strcmp(st->state, "MISMATCH") == 0) ||
                       (transient && (strcmp(st->last_action, "TEST") == 0 || strcmp(st->last_action, "CFG") == 0 ||
                                      strcmp(st->last_action, "REL ALL") == 0));
    if (!special_hdr && lcd_ui_has_bitmap(LCD_BMP_TITLE)) {
        // 中文標題（例如「烏答答·刺殺」）＋中文模式
        const char *suffix = (strcmp(st->state, "PAUSED") == 0) ? "暫停" : (strcmp(st->mode, "AOE") == 0 ? "群怪" : "單體");
        int right_limit = (sty->show_rate || !st->usb_mounted) ? (LCD_W - 66) : (LCD_W - 6);
        int max_bw = right_limit - tx - fb_zh_text_width(suffix) - 4;
        int bw = fb_draw_bitmap(LCD_BMP_TITLE, tx, 4 + (16 - bitmap_h(LCD_BMP_TITLE)) / 2, max_bw);
        fb_draw_zh_text(tx + bw + 4, 5, suffix, COL_WHITE);
    } else if (title_is_zh) {
        fb_draw_zh_text(tx, 5, title_buf, COL_WHITE);
    } else {
        fb_draw_text(tx, hy, title_buf, hscale, COL_WHITE);
    }

    if (!st->usb_mounted) {
        const char *u = "未接USB";
        fb_draw_zh_text(LCD_W - 6 - fb_zh_text_width(u), 5, u, COL_YELLOW);
    } else if (sty->show_rate) {
        char rate_str[20];
        snprintf(rate_str, sizeof(rate_str), "%lu/秒", (unsigned long)st->rate_per_sec);
        int rw = fb_zh_text_width(rate_str);
        fb_draw_zh_text(LCD_W - rw - 6, 5, rate_str, COL_CYAN);
    }

    // 超過 3 秒沒有新指令：若未勾選持續顯示戰鬥畫面，才切換回角色身分畫面
    if (!sty->keep_combat && st->idle_identity && lcd_ui_has_bitmap(LCD_BMP_NAME)) {
        int nh = bitmap_h(LCD_BMP_NAME);
        int nx = (LCD_W - bitmap_w(LCD_BMP_NAME)) / 2;
        fb_draw_bitmap(LCD_BMP_NAME, nx < 4 ? 4 : nx, 30 + (32 - nh) / 2, LCD_W - 8);
        if (lcd_ui_has_bitmap(LCD_BMP_INFO)) {
            int ix = (LCD_W - bitmap_w(LCD_BMP_INFO)) / 2;
            fb_draw_bitmap(LCD_BMP_INFO, ix < 4 ? 4 : ix, 68, LCD_W - 8);
        }
        char ms[32];
        const char *m_zh = (strcmp(st->mode, "AOE") == 0) ? "群怪" : "單體";
        const char *s_zh = (strcmp(st->state, "PAUSED") == 0) ? "暫停" : "待命";
        snprintf(ms, sizeof(ms), "%s  %s", m_zh, s_zh);
        fb_draw_zh_text(8, 94, ms, stat_col);
        if (st->ip_str && st->ip_str[0] != '\0') {
            fb_draw_text(8, 116, st->ip_str, 2, COL_GRAY);
        }
        esp_lcd_panel_draw_bitmap(s_panel, 0, 0, LCD_W, LCD_H, s_fb);
        return;
    }

    // Row 2 (y=30..66): 戰鬥結算 DPS/TOT 或最近按鍵歷程 (6>6>6>3)＋最新鍵閃爍
    bool show_dps_now = (sty->show_dps && st->dps_summary[0] != '\0');
    bool is_key_hist = (!show_dps_now && sty->key_history && st->key_history[0] != '\0' &&
                        (strcmp(st->last_action, "TAP") == 0 || strcmp(st->last_action, "KEY") == 0));

    if (show_dps_now) {
        char dps_str[28];
        snprintf(dps_str, sizeof(dps_str), "%s", st->dps_summary);
        int dlen = (int)strlen(dps_str);
        int dscale = (dlen > 13) ? 2 : 3;
        int dw = dlen * 6 * dscale;
        int dh = 7 * dscale;
        int dx = (LCD_W - dw) / 2;
        if (dx < 4) dx = 4;
        int dy = 30 + (36 - dh) / 2;
        fb_draw_text(dx, dy, dps_str, dscale, COL_GREEN);
    } else if (is_key_hist) {
        char hist_buf[28];
        snprintf(hist_buf, sizeof(hist_buf), "%s", st->key_history);
        int len = (int)strlen(hist_buf);
        int scale = (int)sty->key_scale;
        if (scale < 2 || scale > 4) {
            scale = 3; // 歷程顯示優先用 3x，最多 13 字元不截斷
            if (len > 12) scale = 2;
            else if (len <= 5) scale = 4;
        }
        int text_w = len * 6 * scale;
        int text_h = 7 * scale;
        int bx = (LCD_W - text_w) / 2;
        if (bx < 4) bx = 4;
        int by = 30 + (36 - text_h) / 2;

        bool blink_on = (sty->key_blink && st->key_age_ms < 220);
        const char *last_sep = strrchr(hist_buf, '>');
        if (blink_on && last_sep != NULL) {
            int prefix_len = (int)(last_sep - hist_buf) + 1;
            char prefix[28];
            if (prefix_len >= (int)sizeof(prefix)) prefix_len = (int)sizeof(prefix) - 1;
            memcpy(prefix, hist_buf, prefix_len);
            prefix[prefix_len] = '\0';
            const char *newest = last_sep + 1;
            int nlen = (int)strlen(newest);
            int nx = bx + prefix_len * 6 * scale;
            fb_draw_text(bx, by, prefix, scale, key_col);
            fb_fill_rect(nx - 2, by - 3, nlen * 6 * scale + 3, text_h + 6, COL_WHITE);
            fb_draw_text(nx, by, newest, scale, bg_col);
        } else if (blink_on) {
            fb_fill_rect(bx - 3, by - 3, text_w + 6, text_h + 6, COL_WHITE);
            fb_draw_text(bx, by, hist_buf, scale, bg_col);
        } else {
            fb_draw_text(bx, by, hist_buf, scale, key_col);
        }
    } else {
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
        bool blink_on = (sty->key_blink && st->key_age_ms < 220 &&
                         (strcmp(st->last_action, "TAP") == 0 || strcmp(st->last_action, "KEY") == 0));
        if (blink_on) {
            fb_fill_rect(bx - 3, by - 3, text_w + 6, text_h + 6, COL_WHITE);
            fb_draw_text(bx, by, big_str, scale, bg_col);
        } else {
            fb_draw_text(bx, by, big_str, scale, key_col);
        }
    }

    // Subtle divider bar
    fb_fill_rect(6, 70, LCD_W - 12, 2, COL_BAR_BG);

    // Row 3 (y=76..90): 次數與總送鍵數
    if (sty->show_counts) {
        char cnt_str[20], hid_str[20];
        snprintf(cnt_str, sizeof(cnt_str), "次數:%lu", (unsigned long)st->key_count);
        snprintf(hid_str, sizeof(hid_str), "送鍵:%lu", (unsigned long)st->hid_count);
        fb_draw_zh_text(8, 76, cnt_str, stat_col);
        fb_draw_zh_text(122, 76, hid_str, COL_GREEN);
    }

    // Row 4 & 5: 封包數 + 動作 + Wi-Fi IP
    if (sty->show_footer) {
        char udp_str[20];
        snprintf(udp_str, sizeof(udp_str), "封包:%lu", (unsigned long)st->udp_count);
        fb_draw_zh_text(8, 96, udp_str, COL_WHITE);
        const char *act_zh = "待命";
        if (strcmp(st->last_action, "TAP") == 0 || strcmp(st->last_action, "KEY") == 0) act_zh = "點按";
        else if (strcmp(st->last_action, "CLICK") == 0 || strcmp(st->last_action, "M-DN") == 0 || strcmp(st->last_action, "M-UP") == 0) act_zh = "點擊";
        else if (strcmp(st->last_action, "MOVE") == 0) act_zh = "移動";
        else if (strcmp(st->last_action, "SCROLL") == 0) act_zh = "滾輪";
        else if (strcmp(st->last_action, "TEST") == 0) act_zh = "測試";
        else if (strcmp(st->last_action, "CFG") == 0) act_zh = "設定";
        else if (strcmp(st->last_action, "REL ALL") == 0) act_zh = "放開";
        fb_draw_zh_text(122, 96, act_zh, COL_GRAY);

        if (st->ip_str && st->ip_str[0] != '\0') {
            fb_draw_text(8, 116, st->ip_str, 2, COL_GRAY);
        } else {
            fb_draw_zh_text(8, 116, "按BOOT切釣魚", COL_GRAY);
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
