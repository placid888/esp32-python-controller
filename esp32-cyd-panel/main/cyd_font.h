/**
 * @file cyd_font.h
 * @brief Flash 分區 mmap 零 RAM 佔用雙字號（16px + 20px）4-bit 抗鋸齒繁體中文渲染引擎
 */

#pragma once

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"

esp_err_t cyd_font_init(void);
bool cyd_font_is_ready(void);

/* 量測 UTF-8 字串像素寬度（large=false 為 16px，large=true 為 20px） */
int cyd_font_measure_utf8(const char *utf8, bool large);

/* 繪製抗鋸齒 UTF-8 字串（max_w <= 0 代表不限寬度，否則超過自動安全截斷不破框） */
int cyd_font_draw_utf8(int x, int y, const char *utf8, uint16_t fg, uint16_t bg, bool large, int max_w);

/* 於指定區塊 [box_x, box_x + box_w) 內水平置中繪製 UTF-8 字串 */
void cyd_font_draw_in_box(int box_x, int box_y, int box_w, int box_h,
                          const char *utf8, uint16_t fg, uint16_t bg, bool large);

/* 將透明背景的抗鋸齒 UTF-8 字串直接混色疊繪至水平分帶緩衝區 (320 x band_h)，供零閃爍渲染使用 */
int cyd_font_blend_band(uint16_t *band_buf, int band_y0, int band_h,
                        int x, int y, const char *utf8, uint16_t fg, bool large, int max_w);

/* 於分帶緩衝區內水平＋垂直置中繪製抗鋸齒 UTF-8 字串 */
void cyd_font_blend_in_box_band(uint16_t *band_buf, int band_y0, int band_h,
                                int box_x, int box_y, int box_w, int box_h,
                                const char *utf8, uint16_t fg, bool large);
