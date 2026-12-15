/**
 * @file cyd_display.h
 * @brief ST7789 320x240 BGR 顯示驅動、180° 方向切換、LEDC PWM 背光與 5050 RGB 狀態燈
 */

#pragma once

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"
#include "cyd_pins.h"

/* 大端序 RGB565 巨集（直接送入 SPI ST7789 DMA） */
static inline uint16_t cyd_rgb565(uint8_t r, uint8_t g, uint8_t b)
{
    uint16_t native = (uint16_t)(((r & 0xF8U) << 8) | ((g & 0xFCU) << 3) | (b >> 3));
    return (uint16_t)((native >> 8) | (native << 8));
}

/* 將兩個大端序 RGB565 依 4-bit alpha (0..15) 混色，供抗鋸齒字體渲染 */
static inline uint16_t cyd_blend565(uint16_t fg_be, uint16_t bg_be, uint8_t alpha15)
{
    if (alpha15 == 0) return bg_be;
    if (alpha15 >= 15) return fg_be;
    uint16_t fg = (uint16_t)((fg_be >> 8) | (fg_be << 8));
    uint16_t bg = (uint16_t)((bg_be >> 8) | (bg_be << 8));
    uint32_t fr = (fg >> 11) & 0x1FU, fg_g = (fg >> 5) & 0x3FU, fb = fg & 0x1FU;
    uint32_t br = (bg >> 11) & 0x1FU, bg_g = (bg >> 5) & 0x3FU, bb = bg & 0x1FU;
    uint32_t inv = 15U - alpha15;
    uint32_t r = (fr * alpha15 + br * inv + 7U) / 15U;
    uint32_t g = (fg_g * alpha15 + bg_g * inv + 7U) / 15U;
    uint32_t b = (fb * alpha15 + bb * inv + 7U) / 15U;
    uint16_t out = (uint16_t)((r << 11) | (g << 5) | b);
    return (uint16_t)((out >> 8) | (out << 8));
}

#define COL_BG_APP      cyd_rgb565(11, 15, 23)
#define COL_BG_HEADER   cyd_rgb565(18, 28, 48)
#define COL_BG_AOE      cyd_rgb565(154, 52, 18)
#define COL_BG_CARD     cyd_rgb565(22, 28, 42)
#define COL_BG_BTN      cyd_rgb565(36, 46, 68)
#define COL_BG_TAB      cyd_rgb565(15, 20, 32)
#define COL_ACCENT      cyd_rgb565(59, 130, 246)
#define COL_BORDER      cyd_rgb565(58, 74, 104)
#define COL_CYAN        cyd_rgb565(56, 189, 248)
#define COL_GREEN       cyd_rgb565(34, 197, 94)
#define COL_GOLD        cyd_rgb565(250, 204, 21)
#define COL_ORANGE      cyd_rgb565(249, 115, 22)
#define COL_PINK        cyd_rgb565(244, 114, 182)
#define COL_RED         cyd_rgb565(239, 68, 68)
#define COL_WHITE       cyd_rgb565(242, 246, 255)
#define COL_MUTED       cyd_rgb565(139, 152, 175)

esp_err_t cyd_display_init(void);

/* 螢幕方向：true = USB 接口朝左（使用者預設），false = USB 接口朝右 */
bool cyd_display_is_usb_left(void);
void cyd_display_set_usb_left(bool usb_left, bool save_nvs);

/* ST7789 色階模式 0..CYD_GAMMA_MODES-1（0=面板預設，1=洗白修正，2/3=校正表），自動記憶於 NVS */
#define CYD_GAMMA_MODES 4
uint8_t cyd_display_get_gamma(void);
void cyd_display_set_gamma(uint8_t mode, bool save_nvs);

/* 背光亮度 (5..100%) 與閒置省電管理 */
uint8_t cyd_display_get_brightness(void);
void cyd_display_set_brightness(uint8_t pct, bool save_nvs);
void cyd_display_notify_activity(void);
uint32_t cyd_display_idle_seconds(void);
bool cyd_display_is_sleeping(void);
bool cyd_display_is_dimmed_or_sleeping(void);
void cyd_display_power_tick(uint32_t dim_sec, uint32_t sleep_sec);

/* 背面 5050 RGB 狀態燈 */
void cyd_display_set_rgb(bool r_on, bool g_on, bool b_on);

#define CYD_BAND_H      20

/* 基礎繪圖 API */
void cyd_fill_rect(int x, int y, int w, int h, uint16_t color);
void cyd_draw_rect(int x, int y, int w, int h, uint16_t color);
void cyd_draw_card(int x, int y, int w, int h, uint16_t fill, uint16_t border);
void cyd_draw_crosshair(int cx, int cy, int r, uint16_t color);
void cyd_blit_pixels(int x, int y, int w, int h, const uint16_t *pixels);
void cyd_draw_ascii_fallback(int x, int y, const char *str, uint16_t fg, uint16_t bg, uint8_t scale);
int cyd_band_draw_ascii(uint16_t *band, int band_y0, int x, int y, const char *str,
                        uint16_t fg, uint8_t scale, int max_w);

/* 共用 320x20 零閃爍分帶合成緩衝區（主介面與螢幕保護共用，零額外記憶體浪費） */
uint16_t *cyd_display_band_buf(void);
void cyd_blit_band_rect(const uint16_t *band, int band_y0, int x, int y, int w, int h);
void cyd_band_fill_rect(uint16_t *band, int band_y0, int x, int y, int w, int h, uint16_t color);
void cyd_band_draw_card(uint16_t *band, int band_y0, int x, int y, int w, int h, uint16_t fill, uint16_t border);
