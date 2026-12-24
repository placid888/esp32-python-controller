#pragma once

// S31 的 USB OTG 只有高速（UTMI）接收器，接到支援的主機一定跑高速；接舊式全速集線器時才會降速
#define CFG_TUSB_OS                 OPT_OS_FREERTOS
#define CFG_TUSB_RHPORT0_MODE       (OPT_MODE_DEVICE | OPT_MODE_HIGH_SPEED)
#define CFG_TUD_ENABLED             1
#define CFG_TUD_MAX_SPEED           OPT_MODE_HIGH_SPEED
#define CFG_TUD_DWC2_SLAVE_ENABLE   1
#define CFG_TUD_ENDPOINT0_SIZE      64
#define CFG_TUSB_DEBUG              0

#define CFG_TUD_HID                 1
#define CFG_TUD_CDC                 0
#define CFG_TUD_MSC                 0
#define CFG_TUD_MIDI                0
#define CFG_TUD_VENDOR              1
#define CFG_TUD_AUDIO               1

// 喇叭：48 kHz 16 位元單聲道，每 1 ms 一包，最多 49 個取樣
#define USB_AUDIO_EP_SZ                            98
#define CFG_TUD_AUDIO_FUNC_1_DESC_LEN              132
#define CFG_TUD_AUDIO_FUNC_1_N_AS_INT              1
#define CFG_TUD_AUDIO_FUNC_1_CTRL_BUF_SZ           64
#define CFG_TUD_AUDIO_ENABLE_EP_OUT                1
#define CFG_TUD_AUDIO_ENABLE_EP_IN                 0
#define CFG_TUD_AUDIO_ENABLE_FEEDBACK_EP           0
#define CFG_TUD_AUDIO_FUNC_1_N_CHANNELS_RX         1
#define CFG_TUD_AUDIO_FUNC_1_MAX_SAMPLE_RATE       48000
#define CFG_TUD_AUDIO_FUNC_1_N_BYTES_PER_SAMPLE_RX 2
#define CFG_TUD_AUDIO_FUNC_1_EP_OUT_SZ_MAX         USB_AUDIO_EP_SZ
#define CFG_TUD_AUDIO_FUNC_1_EP_OUT_SW_BUF_SZ      (24 * USB_AUDIO_EP_SZ)

#define CFG_TUD_HID_EP_BUFSIZE      16

// 副屏畫面：一次傳輸最多 8 KB 才通知一次，主控台每筆都以短封包結尾
#define CFG_TUD_VENDOR_RX_BUFSIZE   16384
#define CFG_TUD_VENDOR_RX_EPSIZE    8192
#define CFG_TUD_VENDOR_RX_NEED_ZLP  1
#define CFG_TUD_VENDOR_TX_BUFSIZE   512
#define CFG_TUD_VENDOR_TX_EPSIZE    512