#pragma once
// 模擬 Xbox 360 有線手把（XInput）：魔獸內建手把支援只認 XInput，
// 這樣搖桿是真正的類比移動（力道、方向連續），不再是 W/A/S/D 開或關。
#include <stdbool.h>
#include <stdint.h>

// 按鍵位元（與 XInput wButtons 相同）
#define XPAD_UP     0x0001
#define XPAD_DOWN   0x0002
#define XPAD_LEFT   0x0004
#define XPAD_RIGHT  0x0008
#define XPAD_START  0x0010
#define XPAD_BACK   0x0020
#define XPAD_LS     0x0040
#define XPAD_RS     0x0080
#define XPAD_LB     0x0100
#define XPAD_RB     0x0200
#define XPAD_GUIDE  0x0400
#define XPAD_A      0x1000
#define XPAD_B      0x2000
#define XPAD_X      0x4000
#define XPAD_Y      0x8000

// 設定手把狀態（搖桿 -32768~32767，往上為正；扳機 0~255）
void xinput_set(uint16_t buttons, int16_t lx, int16_t ly, int16_t rx, int16_t ry, uint8_t lt, uint8_t rt);
// 全部放開、搖桿回中
void xinput_neutral(void);
// 主迴圈定期呼叫：送出報告；超過 400 ms 沒更新自動回中（手機斷線保護）
void xinput_service(uint32_t now_ms);
bool xinput_ready(void);

// 介面描述，和原廠手把相同（40 bytes）；高速與全速的輪詢單位不同
#define XINPUT_DESC_LEN 40
#define XINPUT_DESC(itf, ep_in, ep_out, in_interval, out_interval) \
    0x09, TUSB_DESC_INTERFACE, itf, 0x00, 0x02, 0xFF, 0x5D, 0x01, 0x00, \
    0x11, 0x21, 0x00, 0x01, 0x01, 0x25, ep_in, 0x14, 0x00, 0x00, 0x00, 0x00, 0x13, ep_out, 0x08, 0x00, 0x00, \
    0x07, TUSB_DESC_ENDPOINT, ep_in, TUSB_XFER_INTERRUPT, 0x20, 0x00, in_interval, \
    0x07, TUSB_DESC_ENDPOINT, ep_out, TUSB_XFER_INTERRUPT, 0x20, 0x00, out_interval
