/**
 * @file cyd_display.c
 * @brief ST7789 320x240 BGR 顯示驅動、180° 旋轉記憶、LEDC PWM 背光與 RGB 燈實作
 */

#include "cyd_display.h"
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/semphr.h"
#include "driver/gpio.h"
#include "driver/ledc.h"
#include "driver/spi_master.h"
#include "esp_heap_caps.h"
#include "esp_lcd_panel_io.h"
#include "esp_lcd_panel_ops.h"
#include "esp_lcd_panel_vendor.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "nvs_flash.h"
#include "nvs.h"

static const char *TAG = "CYD_DISP";

#define BL_TIMER        LEDC_TIMER_0
#define BL_MODE         LEDC_LOW_SPEED_MODE
#define BL_CHANNEL      LEDC_CHANNEL_0
#define BL_FREQ_HZ      5000
#define DMA_BUF_LINES   20
#define DMA_BUF_PIXELS  (CYD_SCREEN_W * DMA_BUF_LINES)
#define DISP_NVS_NS     "cyd_disp"

static esp_lcd_panel_handle_t s_panel = NULL;
static uint16_t *s_dma_buf = NULL;
static uint16_t s_shared_band[CYD_SCREEN_W * CYD_BAND_H];
static SemaphoreHandle_t s_dma_sem = NULL;
static SemaphoreHandle_t s_spi_lock = NULL;

static bool s_usb_left = true;          /* 預設 USB 朝左 */
static uint8_t s_user_brightness = 85;  /* 使用者設定亮度 % */
static uint8_t s_applied_duty_pct = 0;
static int64_t s_last_active_us = 0;

/* 5x7 備援 ASCII 字型（當字庫分區尚未燒錄時仍可顯示提示） */
static const uint8_t s_ascii5x7[95][5] = {
    {0x00,0x00,0x00,0x00,0x00},{0x00,0x00,0x5F,0x00,0x00},{0x00,0x07,0x00,0x07,0x00},{0x14,0x7F,0x14,0x7F,0x14},
    {0x24,0x2A,0x7F,0x2A,0x12},{0x23,0x13,0x08,0x64,0x62},{0x36,0x49,0x55,0x22,0x50},{0x00,0x05,0x03,0x00,0x00},
    {0x00,0x1C,0x22,0x41,0x00},{0x00,0x41,0x22,0x1C,0x00},{0x14,0x08,0x3E,0x08,0x14},{0x08,0x08,0x3E,0x08,0x08},
    {0x00,0x50,0x30,0x00,0x00},{0x08,0x08,0x08,0x08,0x08},{0x00,0x60,0x60,0x00,0x00},{0x20,0x10,0x08,0x04,0x02},
    {0x3E,0x51,0x49,0x45,0x3E},{0x00,0x42,0x7F,0x40,0x00},{0x42,0x61,0x51,0x49,0x46},{0x21,0x41,0x45,0x4B,0x31},
    {0x18,0x14,0x12,0x7F,0x10},{0x27,0x45,0x45,0x45,0x39},{0x3C,0x4A,0x49,0x49,0x30},{0x01,0x71,0x09,0x05,0x03},
    {0x36,0x49,0x49,0x49,0x36},{0x06,0x49,0x49,0x29,0x1E},{0x00,0x36,0x36,0x00,0x00},{0x00,0x56,0x36,0x00,0x00},
    {0x08,0x14,0x22,0x41,0x00},{0x14,0x14,0x14,0x14,0x14},{0x00,0x41,0x22,0x14,0x08},{0x02,0x01,0x51,0x09,0x06},
    {0x32,0x49,0x79,0x41,0x3E},{0x7E,0x11,0x11,0x11,0x7E},{0x7F,0x49,0x49,0x49,0x36},{0x3E,0x41,0x41,0x41,0x22},
    {0x7F,0x41,0x41,0x22,0x1C},{0x7F,0x49,0x49,0x49,0x41},{0x7F,0x09,0x09,0x09,0x01},{0x3E,0x41,0x49,0x49,0x7A},
    {0x7F,0x08,0x08,0x08,0x7F},{0x00,0x41,0x7F,0x41,0x00},{0x20,0x40,0x41,0x3F,0x01},{0x7F,0x08,0x14,0x22,0x41},
    {0x7F,0x40,0x40,0x40,0x40},{0x7F,0x02,0x0C,0x02,0x7F},{0x7F,0x04,0x08,0x10,0x7F},{0x3E,0x41,0x41,0x41,0x3E},
    {0x7F,0x09,0x09,0x09,0x06},{0x3E,0x41,0x51,0x21,0x5E},{0x7F,0x09,0x19,0x29,0x46},{0x46,0x49,0x49,0x49,0x31},
    {0x01,0x01,0x7F,0x01,0x01},{0x3F,0x40,0x40,0x40,0x3F},{0x1F,0x20,0x40,0x20,0x1F},{0x3F,0x40,0x38,0x40,0x3F},
    {0x63,0x14,0x08,0x14,0x63},{0x07,0x08,0x70,0x08,0x07},{0x61,0x51,0x49,0x45,0x43},{0x00,0x7F,0x41,0x41,0x00},
    {0x02,0x04,0x08,0x10,0x20},{0x00,0x41,0x41,0x7F,0x00},{0x04,0x02,0x01,0x02,0x04},{0x40,0x40,0x40,0x40,0x40},
    {0x00,0x01,0x02,0x04,0x00},{0x20,0x54,0x54,0x54,0x78},{0x7F,0x48,0x44,0x44,0x38},{0x38,0x44,0x44,0x44,0x20},
    {0x38,0x44,0x44,0x48,0x7F},{0x38,0x54,0x54,0x54,0x18},{0x08,0x7E,0x09,0x01,0x02},{0x0C,0x52,0x52,0x52,0x3E},
    {0x7F,0x08,0x04,0x04,0x78},{0x00,0x44,0x7D,0x40,0x00},{0x20,0x40,0x44,0x3D,0x00},{0x7F,0x10,0x28,0x44,0x00},
    {0x00,0x41,0x7F,0x40,0x00},{0x7C,0x04,0x18,0x04,0x78},{0x7C,0x08,0x04,0x04,0x78},{0x38,0x44,0x44,0x44,0x38},
    {0x7C,0x14,0x14,0x14,0x08},{0x08,0x14,0x14,0x18,0x7C},{0x7C,0x08,0x04,0x04,0x08},{0x48,0x54,0x54,0x54,0x20},
    {0x04,0x3F,0x44,0x40,0x20},{0x3C,0x40,0x40,0x20,0x7C},{0x1C,0x20,0x40,0x20,0x1C},{0x3C,0x40,0x30,0x40,0x3C},
    {0x44,0x28,0x10,0x28,0x44},{0x0C,0x50,0x50,0x50,0x3C},{0x44,0x64,0x54,0x4C,0x44},{0x00,0x08,0x36,0x41,0x00},
    {0x00,0x00,0x7F,0x00,0x00},{0x00,0x41,0x36,0x08,0x00},{0x10,0x08,0x08,0x10,0x08}
};

static bool IRAM_ATTR on_color_trans_done(esp_lcd_panel_io_handle_t io,
                                          esp_lcd_panel_io_event_data_t *edata,
                                          void *ctx)
{
    (void)io; (void)edata; (void)ctx;
    BaseType_t wake = pdFALSE;
    if (s_dma_sem) {
        xSemaphoreGiveFromISR(s_dma_sem, &wake);
    }
    return wake == pdTRUE;
}

static void apply_pwm_pct(uint8_t pct)
{
    if (pct > 100) pct = 100;
    s_applied_duty_pct = pct;
    uint32_t duty = (pct * 255U) / 100U;
    ledc_set_duty(BL_MODE, BL_CHANNEL, duty);
    ledc_update_duty(BL_MODE, BL_CHANNEL);
}

static void apply_panel_orientation(bool usb_left)
{
    if (!s_panel) return;
    esp_lcd_panel_swap_xy(s_panel, true);
    /* 實測：USB 在右為 mirror(true, true)；USB 在左即 180° 旋轉 mirror(false, false) */
    if (usb_left) {
        esp_lcd_panel_mirror(s_panel, false, false);
    } else {
        esp_lcd_panel_mirror(s_panel, true, true);
    }
}

static void load_disp_nvs(void)
{
    nvs_handle_t h;
    if (nvs_open(DISP_NVS_NS, NVS_READONLY, &h) == ESP_OK) {
        uint8_t ul = 1, br = 85;
        if (nvs_get_u8(h, "usb_left", &ul) == ESP_OK) s_usb_left = (ul != 0);
        if (nvs_get_u8(h, "bright", &br) == ESP_OK && br >= 5 && br <= 100) s_user_brightness = br;
        nvs_close(h);
    }
}

static void save_disp_nvs(void)
{
    nvs_handle_t h;
    if (nvs_open(DISP_NVS_NS, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u8(h, "usb_left", s_usb_left ? 1 : 0);
        nvs_set_u8(h, "bright", s_user_brightness);
        nvs_commit(h);
        nvs_close(h);
    }
}

esp_err_t cyd_display_init(void)
{
    load_disp_nvs();
    s_last_active_us = esp_timer_get_time();

    /* 背面 5050 RGB LED（Active-LOW，預設全滅 HIGH） */
    gpio_config_t rgb_cfg = {
        .pin_bit_mask = (1ULL << CYD_RGB_PIN_R) | (1ULL << CYD_RGB_PIN_G) | (1ULL << CYD_RGB_PIN_B),
        .mode = GPIO_MODE_OUTPUT,
        .pull_up_en = GPIO_PULLUP_DISABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_DISABLE,
    };
    gpio_config(&rgb_cfg);
    cyd_display_set_rgb(false, false, false);

    /* LEDC PWM 背光（初始 0% 防白閃） */
    ledc_timer_config_t tcfg = {
        .speed_mode = BL_MODE,
        .duty_resolution = LEDC_TIMER_8_BIT,
        .timer_num = BL_TIMER,
        .freq_hz = BL_FREQ_HZ,
        .clk_cfg = LEDC_AUTO_CLK,
    };
    ESP_ERROR_CHECK(ledc_timer_config(&tcfg));

    ledc_channel_config_t ccfg = {
        .gpio_num = CYD_TFT_PIN_BL,
        .speed_mode = BL_MODE,
        .channel = BL_CHANNEL,
        .intr_type = LEDC_INTR_DISABLE,
        .timer_sel = BL_TIMER,
        .duty = 0,
        .hpoint = 0,
    };
    ESP_ERROR_CHECK(ledc_channel_config(&ccfg));

    s_dma_sem = xSemaphoreCreateBinary();
    s_spi_lock = xSemaphoreCreateMutex();
    s_dma_buf = heap_caps_malloc(DMA_BUF_PIXELS * sizeof(uint16_t), MALLOC_CAP_DMA);
    if (!s_dma_sem || !s_spi_lock || !s_dma_buf) {
        ESP_LOGE(TAG, "DMA 緩衝配置失敗");
        return ESP_ERR_NO_MEM;
    }

    spi_bus_config_t buscfg = {
        .mosi_io_num = CYD_TFT_PIN_MOSI,
        .miso_io_num = CYD_TFT_PIN_MISO,
        .sclk_io_num = CYD_TFT_PIN_SCLK,
        .quadwp_io_num = -1,
        .quadhd_io_num = -1,
        .max_transfer_sz = DMA_BUF_PIXELS * sizeof(uint16_t),
    };
    ESP_ERROR_CHECK(spi_bus_initialize(CYD_TFT_SPI_HOST, &buscfg, SPI_DMA_CH_AUTO));

    esp_lcd_panel_io_handle_t io_handle = NULL;
    esp_lcd_panel_io_spi_config_t iocfg = {
        .dc_gpio_num = CYD_TFT_PIN_DC,
        .cs_gpio_num = CYD_TFT_PIN_CS,
        .pclk_hz = 26 * 1000 * 1000,
        .lcd_cmd_bits = 8,
        .lcd_param_bits = 8,
        .spi_mode = 0,
        .trans_queue_depth = 10,
        .on_color_trans_done = on_color_trans_done,
    };
    ESP_ERROR_CHECK(esp_lcd_new_panel_io_spi((esp_lcd_spi_bus_handle_t)CYD_TFT_SPI_HOST, &iocfg, &io_handle));

    esp_lcd_panel_dev_config_t pcfg = {
        .reset_gpio_num = CYD_TFT_PIN_RST,
        .rgb_ele_order = LCD_RGB_ELEMENT_ORDER_BGR,
        .bits_per_pixel = 16,
    };
    ESP_ERROR_CHECK(esp_lcd_new_panel_st7789(io_handle, &pcfg, &s_panel));
    ESP_ERROR_CHECK(esp_lcd_panel_reset(s_panel));
    ESP_ERROR_CHECK(esp_lcd_panel_init(s_panel));
    ESP_ERROR_CHECK(esp_lcd_panel_invert_color(s_panel, false));

    apply_panel_orientation(s_usb_left);
    ESP_ERROR_CHECK(esp_lcd_panel_disp_on_off(s_panel, true));

    cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
    apply_pwm_pct(s_user_brightness);
    return ESP_OK;
}

bool cyd_display_is_usb_left(void)
{
    return s_usb_left;
}

void cyd_display_set_usb_left(bool usb_left, bool save_nvs)
{
    s_usb_left = usb_left;
    if (s_spi_lock) xSemaphoreTake(s_spi_lock, portMAX_DELAY);
    apply_panel_orientation(usb_left);
    if (s_spi_lock) xSemaphoreGive(s_spi_lock);
    if (save_nvs) save_disp_nvs();
}

uint8_t cyd_display_get_brightness(void)
{
    return s_user_brightness;
}

void cyd_display_set_brightness(uint8_t pct, bool save_nvs)
{
    if (pct < 5) pct = 5;
    if (pct > 100) pct = 100;
    s_user_brightness = pct;
    s_last_active_us = esp_timer_get_time();
    apply_pwm_pct(pct);
    if (save_nvs) save_disp_nvs();
}

void cyd_display_notify_activity(void)
{
    s_last_active_us = esp_timer_get_time();
    if (s_applied_duty_pct != s_user_brightness) {
        apply_pwm_pct(s_user_brightness);
    }
}

uint32_t cyd_display_idle_seconds(void)
{
    int64_t diff = esp_timer_get_time() - s_last_active_us;
    if (diff <= 0) return 0;
    return (uint32_t)(diff / 1000000LL);
}

bool cyd_display_is_sleeping(void)
{
    return s_applied_duty_pct == 0;
}

bool cyd_display_is_dimmed_or_sleeping(void)
{
    return s_applied_duty_pct < s_user_brightness;
}

void cyd_display_power_tick(uint32_t dim_sec, uint32_t sleep_sec)
{
    int64_t idle_s = (esp_timer_get_time() - s_last_active_us) / 1000000LL;
    uint8_t target = s_user_brightness;
    if (sleep_sec > 0 && idle_s >= (int64_t)sleep_sec) {
        target = 0;
    } else if (dim_sec > 0 && idle_s >= (int64_t)dim_sec + 90) {
        /* 螢幕保護播放滿 90 秒後溫和降為 45% 亮度，兼顧觀賞與省電 */
        target = (s_user_brightness > 45) ? 45 : s_user_brightness;
    }
    if (target != s_applied_duty_pct) {
        apply_pwm_pct(target);
    }
}

void cyd_display_set_rgb(bool r_on, bool g_on, bool b_on)
{
    gpio_set_level(CYD_RGB_PIN_R, r_on ? 0 : 1);
    gpio_set_level(CYD_RGB_PIN_G, g_on ? 0 : 1);
    gpio_set_level(CYD_RGB_PIN_B, b_on ? 0 : 1);
}

static void draw_sync_locked(int x0, int y0, int x1, int y1, const uint16_t *data)
{
    esp_lcd_panel_draw_bitmap(s_panel, x0, y0, x1, y1, data);
    xSemaphoreTake(s_dma_sem, pdMS_TO_TICKS(100));
}

void cyd_fill_rect(int x, int y, int w, int h, uint16_t color)
{
    if (!s_panel || !s_dma_buf || w <= 0 || h <= 0) return;
    int x0 = (x < 0) ? 0 : x;
    int y0 = (y < 0) ? 0 : y;
    int x1 = (x + w > CYD_SCREEN_W) ? CYD_SCREEN_W : (x + w);
    int y1 = (y + h > CYD_SCREEN_H) ? CYD_SCREEN_H : (y + h);
    if (x0 >= x1 || y0 >= y1) return;

    int rw = x1 - x0;
    int max_lines = DMA_BUF_PIXELS / rw;
    if (max_lines < 1) max_lines = 1;
    int chunk_h = (y1 - y0 < max_lines) ? (y1 - y0) : max_lines;

    xSemaphoreTake(s_spi_lock, portMAX_DELAY);
    int count = rw * chunk_h;
    for (int i = 0; i < count; i++) s_dma_buf[i] = color;
    for (int cy = y0; cy < y1; cy += max_lines) {
        int cy_end = (cy + max_lines < y1) ? (cy + max_lines) : y1;
        draw_sync_locked(x0, cy, x1, cy_end, s_dma_buf);
    }
    xSemaphoreGive(s_spi_lock);
}

void cyd_draw_rect(int x, int y, int w, int h, uint16_t color)
{
    cyd_fill_rect(x, y, w, 1, color);
    cyd_fill_rect(x, y + h - 1, w, 1, color);
    cyd_fill_rect(x, y, 1, h, color);
    cyd_fill_rect(x + w - 1, y, 1, h, color);
}

void cyd_draw_card(int x, int y, int w, int h, uint16_t fill, uint16_t border)
{
    cyd_fill_rect(x, y, w, h, fill);
    cyd_draw_rect(x, y, w, h, border);
}

void cyd_draw_crosshair(int cx, int cy, int r, uint16_t color)
{
    cyd_fill_rect(cx - r, cy, r * 2 + 1, 1, color);
    cyd_fill_rect(cx, cy - r, 1, r * 2 + 1, color);
}

void cyd_blit_pixels(int x, int y, int w, int h, const uint16_t *pixels)
{
    if (!s_panel || !s_dma_buf || !pixels || w <= 0 || h <= 0) return;
    if (x < 0 || y < 0 || x + w > CYD_SCREEN_W || y + h > CYD_SCREEN_H) return;
    int total = w * h;
    if (total > DMA_BUF_PIXELS) return;

    xSemaphoreTake(s_spi_lock, portMAX_DELAY);
    memcpy(s_dma_buf, pixels, (size_t)total * sizeof(uint16_t));
    draw_sync_locked(x, y, x + w, y + h, s_dma_buf);
    xSemaphoreGive(s_spi_lock);
}

uint16_t *cyd_display_band_buf(void)
{
    return s_shared_band;
}

void cyd_band_fill_rect(uint16_t *band, int band_y0, int x, int y, int w, int h, uint16_t color)
{
    if (!band || w <= 0 || h <= 0) return;
    int y0 = (y < band_y0) ? band_y0 : y;
    int y1 = (y + h > band_y0 + CYD_BAND_H) ? (band_y0 + CYD_BAND_H) : (y + h);
    if (y0 >= y1) return;
    int x0 = (x < 0) ? 0 : x;
    int x1 = (x + w > CYD_SCREEN_W) ? CYD_SCREEN_W : (x + w);
    if (x0 >= x1) return;

    for (int py = y0; py < y1; py++) {
        uint16_t *row = band + (py - band_y0) * CYD_SCREEN_W;
        for (int px = x0; px < x1; px++) {
            row[px] = color;
        }
    }
}

void cyd_band_draw_card(uint16_t *band, int band_y0, int x, int y, int w, int h, uint16_t fill, uint16_t border)
{
    cyd_band_fill_rect(band, band_y0, x, y, w, h, fill);
    cyd_band_fill_rect(band, band_y0, x, y, w, 1, border);
    cyd_band_fill_rect(band, band_y0, x, y + h - 1, w, 1, border);
    cyd_band_fill_rect(band, band_y0, x, y, 1, h, border);
    cyd_band_fill_rect(band, band_y0, x + w - 1, y, 1, h, border);
}

void cyd_draw_ascii_fallback(int x, int y, const char *str, uint16_t fg, uint16_t bg, uint8_t scale)
{
    if (!str || scale == 0) return;
    int cx = x;
    while (*str) {
        unsigned char ch = (unsigned char)*str++;
        if (ch < 0x20 || ch > 0x7E) ch = '?';
        const uint8_t *glyph = s_ascii5x7[ch - 0x20];
        int gw = 6 * scale, gh = 8 * scale;
        if (cx + gw > CYD_SCREEN_W) break;
        if (gw * gh <= 512) {
            uint16_t buf[512];
            for (int i = 0; i < gw * gh; i++) buf[i] = bg;
            for (int col = 0; col < 5; col++) {
                uint8_t bits = glyph[col];
                for (int row = 0; row < 7; row++) {
                    if (bits & (1U << row)) {
                        for (int dy = 0; dy < scale; dy++) {
                            for (int dx = 0; dx < scale; dx++) {
                                buf[(row * scale + dy) * gw + (col * scale + dx)] = fg;
                            }
                        }
                    }
                }
            }
            if (cx >= 0 && y >= 0 && y + gh <= CYD_SCREEN_H) {
                cyd_blit_pixels(cx, y, gw, gh, buf);
            }
        }
        cx += gw;
    }
}
