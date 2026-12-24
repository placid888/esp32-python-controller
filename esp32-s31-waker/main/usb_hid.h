#pragma once
// USB 鍵盤／滑鼠（High-Speed Type-C 孔）。送鍵與防卡鍵邏輯取自 esp32-uac-fishing。
// 預設停用：只有遊戲模式才能按鍵，放開則隨時可用。

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"

typedef enum {
    USB_HID_OK = 0,
    USB_HID_ERR_INVALID,
    USB_HID_ERR_BUSY,
    USB_HID_ERR_NOT_READY,
    USB_HID_ERR_RELEASE_PENDING,
    USB_HID_ERR_DISABLED,           // 不在遊戲模式
} usb_hid_err_t;

esp_err_t usb_hid_start(void);
// false：立刻中止正在按的鍵、全部放開，之後的按鍵都拒絕
void usb_hid_set_enabled(bool on);
bool usb_hid_is_mounted(void);
unsigned usb_hid_drops(void);
usb_hid_err_t usb_hid_last_error(void);
uint32_t usb_hid_action_count(void);    // 每次成功送出就加一

bool usb_hid_tap_combo(const char *spec, uint32_t hold_ms);
bool usb_hid_press_ascii(char c);
bool usb_hid_release_ascii(char c);
// 按鍵位元：bit0 左、bit1 右、bit2 中
bool usb_hid_mouse_click(uint8_t btn_mask, uint32_t hold_ms);
bool usb_hid_mouse_press(uint8_t btn_mask);
bool usb_hid_mouse_release(uint8_t btn_mask);
bool usb_hid_mouse_move(int8_t dx, int8_t dy, int8_t wheel);

typedef enum { USB_WAKE_NONE = 0, USB_WAKE_REMOTE, USB_WAKE_NUDGE } usb_wake_t;
// 電腦睡著就送 USB 喚醒訊號，醒著就把滑鼠推一下再推回來（關螢幕時有用）。
// 沒接上，或電腦不准這個裝置喚醒，回 NONE。副屏模式也能用
usb_wake_t usb_hid_wake_host(void);

bool usb_hid_release_all(void);         // false：還沒送出，背景會一直補送
void usb_hid_request_release_all(void); // 只設旗標，可在事件回呼中用