#pragma once
// 電腦聲音：TCP 8894 收主控台送來的 48 kHz、16 位元、單聲道 PCM，從板上喇叭接頭（單聲道功放）播出。
//
// 主控台 → 板子，約每 10 ms 一包，沒有回覆：
//   "S31P" + 取樣數 u16（0~960）+ 音量 u16（0~100，0＝功放關掉）+ 取樣
//   取樣數 0 是保持連線用，沒聲音時每 0.5 秒一次
// 數字都是 little-endian。4 秒沒收到東西就當斷線。

#include "driver/i2c_master.h"
#include "esp_err.h"

#define PC_AUDIO_PORT 8894

// bus：和觸控共用的 I2C（編解碼器 ES8389 也在上面）
esp_err_t pc_audio_start(i2c_master_bus_handle_t bus);
// USB 喇叭收到的聲音也從這裡播；TCP 連著時以 TCP 為準，這裡的會丟掉。只能由同一個工作呼叫
void pc_audio_push(const int16_t *pcm, int n, int volume);
void pc_audio_push_end(void);
