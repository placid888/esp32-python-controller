/**
 * @file cyd_ui.h
 * @brief CYD 320x240 全畫面觸控戰術面板 ＋ 4 大分頁（實戰／戰報／釣魚／系統）
 */

#pragma once

#include <stdbool.h>
#include <stdint.h>

void cyd_ui_init(void);
void cyd_ui_on_json(const char *json_str, bool from_usb);
void cyd_ui_tick(void);
