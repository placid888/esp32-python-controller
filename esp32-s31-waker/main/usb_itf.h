#pragma once
// USB 複合裝置的介面與端點編號。改了介面組合，usb_hid.c 的 PID 也要換，Windows 才會重新辨識。

#define ITF_HID    0
#define ITF_LINK   1        // 副屏畫面（WinUSB）
#define ITF_AC     2        // 喇叭：控制
#define ITF_AS     3        // 喇叭：聲音
#define ITF_XPAD   4        // Xbox 360 手把
#define ITF_COUNT  5

#define EP_HID_IN   0x81
#define EP_LINK_OUT 0x02
#define EP_LINK_IN  0x82
#define EP_AUDIO    0x03
#define EP_XPAD_IN  0x84
#define EP_XPAD_OUT 0x04
