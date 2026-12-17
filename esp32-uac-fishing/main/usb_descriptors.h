#pragma once

#include <stdbool.h>
#include <stdint.h>

enum {
    ITF_NUM_AUDIO_CONTROL = 0,
    ITF_NUM_AUDIO_STREAMING,
    ITF_NUM_HID,
    ITF_NUM_XINPUT,     // Xbox 360 手把（XInput），魔獸內建手把支援用
    ITF_NUM_TOTAL
};

#define EPNUM_AUDIO_OUT     0x01
#define EPNUM_HID_IN        0x82
#define EPNUM_XINPUT_IN     0x83
#define EPNUM_XINPUT_OUT    0x03

// Windows 用 MS OS 1.0 描述把 XInput 介面配給內建 Xbox 驅動（相容 ID「XUSB10」）
#define MS_OS_VENDOR_CODE   0x90

// HID Report IDs (shared on single HID interface)
#define REPORT_ID_KEYBOARD  1
#define REPORT_ID_MOUSE     2

// UAC2 Entity IDs
#define UAC2_ENTITY_INPUT_TERMINAL   0x01
#define UAC2_ENTITY_FEATURE_UNIT     0x02
#define UAC2_ENTITY_OUTPUT_TERMINAL  0x03
#define UAC2_ENTITY_CLOCK_SOURCE     0x04

bool usb_audio_is_streaming(void);
bool usb_audio_is_muted(void);
int16_t usb_audio_get_volume_db256(void);

typedef enum {
    USB_HID_OK = 0,
    USB_HID_ERR_INVALID = 1,
    USB_HID_ERR_BUSY = 2,
    USB_HID_ERR_NOT_READY = 3,
    USB_HID_ERR_RELEASE_PENDING = 4,
} usb_hid_err_t;

void usb_hid_init(void);
usb_hid_err_t usb_hid_last_error(void);
bool usb_hid_has_pending_release(void);
void usb_hid_request_release_all(void);
void usb_hid_service(uint32_t now_ms);
bool usb_hid_parse_key_spec(const char *spec, uint8_t *mod_out, uint8_t *kc_out);

bool usb_hid_is_ready(void);
uint8_t usb_hid_ascii_to_keycode(char c, uint8_t *modifier_out);
bool usb_hid_tap_keycode(uint8_t keycode, uint32_t hold_ms);
bool usb_hid_tap_ascii(char c, uint32_t hold_ms);
bool usb_hid_tap_combo(const char *spec, uint32_t hold_ms);
bool usb_hid_press_ascii(char c);
bool usb_hid_release_ascii(char c);

// Mouse helpers (buttons bitmask: bit0=left, bit1=right, bit2=middle)
bool usb_hid_mouse_click(uint8_t btn_mask, uint32_t hold_ms);
bool usb_hid_mouse_press(uint8_t btn_mask);
bool usb_hid_mouse_release(uint8_t btn_mask);
bool usb_hid_mouse_move(int8_t dx, int8_t dy, int8_t wheel);

typedef enum {
    USB_WAKE_REMOTE = 0,      // 已送出 USB 遠端喚醒
    USB_WAKE_NUDGE,           // 電腦沒睡（USB 未掛起），已輕推滑鼠
    USB_WAKE_NOT_ALLOWED,     // USB 已掛起，但電腦沒開放此裝置喚醒
    USB_WAKE_NOT_MOUNTED,     // 沒接上電腦或電腦關機
    USB_WAKE_FAILED,
} usb_wake_result_t;

// 喚醒電腦：USB 掛起時送遠端喚醒，否則輕推滑鼠
usb_wake_result_t usb_hid_wake_host(void);

void usb_hid_release_all(void);
