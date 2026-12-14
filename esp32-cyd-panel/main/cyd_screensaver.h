/**
 * @file cyd_screensaver.h
 * @brief 320x240 全彩抗鋸齒繁體中文「魔獸世界：聯盟 vs 部落 13 職業對戰」無閃爍螢幕保護動畫
 */

#pragma once

#include <stdbool.h>
#include <stdint.h>

void cyd_screensaver_start(void);
void cyd_screensaver_stop(void);
bool cyd_screensaver_is_active(void);

/* 每 ~50ms (20 FPS) 推進並以 320x20 水平分帶無撕裂渲染一幀 */
void cyd_screensaver_tick_and_draw(void);
