/**
 * @file cyd_touch.h
 * @brief XPT2046 電阻式觸控驅動（支援 NVS 3 點校正與 180° 螢幕翻轉自動座標映射）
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
bool cyd_touch_is_pressed(void);
bool cyd_touch_read(cyd_touch_point_t *out);
esp_err_t cyd_touch_run_calibration(void);
