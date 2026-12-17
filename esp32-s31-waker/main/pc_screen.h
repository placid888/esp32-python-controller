#pragma once
// 電腦副屏：TCP 8893 收主控台送來的 JPEG（1024×600），交給 screen.c 顯示。
//
// 主控台 → 板子，每格：
//   "S31F" + 長度 u32 + 序號 u32 + 旗標 u32 + JPEG
//   旗標 bit0＝電腦閒置，可進螢幕保護；bit2＝分條（畫質優先，會抖色）；bit3＝接受觸控
//   分條：每 24 行一張 JPEG，共 25 張，各加 16 位元組開頭（前 4 個是長度），補到 16 的倍數
//   長度 0 是保持連線用，畫面沒變時每秒一次
// 板子 → 主控台，每格收下後回：
//   "S31A" + 序號 u32
// 板子 → 主控台，手指按下、移動、放開時（主控台有設 bit3 才送）：
//   "S31T" + u32：bit0~11＝X、bit12~23＝Y、bit31＝按著
// JPEG 的顏色要用 BT.601 縮限範圍（Y 16~235），不是一般 JPEG 的 0~255，因為硬體解碼器固定這樣還原。
// 數字都是 little-endian。4 秒沒收到東西就當斷線，回到狀態頁。

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"

#define PC_SCREEN_PORT 8893

// notify：有新畫面或連線狀態改變時呼叫
esp_err_t pc_screen_start(void (*notify)(void));
bool pc_screen_active(void);     // 已連線而且至少收到一格
bool pc_screen_idle(void);       // 主控台回報電腦閒置中
void pc_screen_touch(int x, int y, bool down);
uint32_t pc_screen_seq(void);    // 最新一格的編號（0＝沒有）
// 把最新一格解到 out（RGB565，1024×600，已抖色）
bool pc_screen_decode(uint16_t *out);

// 顯示緩衝大小
#define PC_SCREEN_FB_BYTES (1024 * 600 * 2)
