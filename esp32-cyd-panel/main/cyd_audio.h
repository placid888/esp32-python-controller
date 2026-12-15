/**
 * @file cyd_audio.h
 * @brief 板載喇叭座 P4（GPIO26 → SC8002B 功放）非阻塞提示音；未接喇叭時無副作用
 */

#pragma once

#include <stdbool.h>
#include <stdint.h>

typedef enum {
    CYD_SND_CLICK = 0,     /* 長按啟動確認：短促高音 */
    CYD_SND_OK,            /* 急停／停釣送達：上揚雙音 */
    CYD_SND_FAIL,          /* 急停未確認：長低音 */
    CYD_SND_LINK_LOST,     /* 主控台失聯：兩聲低音 */
    CYD_SND_ALERT,         /* 身分不符／心跳失聯：三聲急促高音 */
    CYD_SND_CATCH,         /* 釣魚上鉤：叮 */
} cyd_sound_t;

void cyd_audio_init(void);
void cyd_audio_set(bool enabled, uint8_t volume_pct);
void cyd_audio_play(cyd_sound_t snd);
