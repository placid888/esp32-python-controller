/**
 * @file cyd_touch.h
 * @brief XPT2046 電阻式觸控驅動（支援開機自動 4 步驗收校正、BOOT 實體鍵重校與 180° 翻轉鏡像）
 */

#pragma once

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"

typedef struct {
    int x;
    int y;
    uint16_t raw_x;
    uint16_t raw_y;
} cyd_touch_point_t;

esp_err_t cyd_touch_init(void);
bool cyd_touch_is_calibrated(void);
bool cyd_touch_is_pressed(void);

/* 開機檢查：若手指按住螢幕 600ms 或按住板載 BOOT 鍵 (GPIO 0)，回傳 true 強制進入重校 */
bool cyd_touch_check_boot_trigger(void);

/* 執行中輪詢板載 BOOT 實體鍵 (GPIO 0)：按一下即可隨時進入觸控校正 */
bool cyd_touch_poll_boot_button(void);

bool cyd_touch_read(cyd_touch_point_t *out);
esp_err_t cyd_touch_run_calibration(void);
