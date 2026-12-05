#pragma once

#ifdef __cplusplus
extern "C" {
#endif

//--------------------------------------------------------------------+
// Common Configuration
//--------------------------------------------------------------------+
#define CFG_TUSB_OS                 OPT_OS_FREERTOS
#define CFG_TUSB_RHPORT0_MODE       (OPT_MODE_DEVICE | OPT_MODE_FULL_SPEED)
#define CFG_TUD_ENABLED             1
#define CFG_TUD_MAX_SPEED           OPT_MODE_FULL_SPEED
#define CFG_TUD_DWC2_SLAVE_ENABLE   1
#define CFG_TUD_ENDPOINT0_SIZE      64

#ifndef CFG_TUSB_MEM_SECTION
#define CFG_TUSB_MEM_SECTION
#endif
#ifndef CFG_TUSB_MEM_ALIGN
#define CFG_TUSB_MEM_ALIGN          __attribute__((aligned(4)))
#endif

#define CFG_TUSB_DEBUG              0

//--------------------------------------------------------------------+
// Enabled USB Device Classes: UAC2 Speaker + HID Keyboard
//--------------------------------------------------------------------+
#define CFG_TUD_CDC                 0
#define CFG_TUD_MSC                 0
#define CFG_TUD_MIDI                0
#define CFG_TUD_VENDOR              0
#define CFG_TUD_HID                 1
#define CFG_TUD_AUDIO               1

//--------------------------------------------------------------------+
// HID Configuration
//--------------------------------------------------------------------+
#define CFG_TUD_HID_EP_BUFSIZE      16

//--------------------------------------------------------------------+
// UAC2 Audio Speaker Configuration (Mono, 16-bit, 48 kHz, Adaptive)
//--------------------------------------------------------------------+
#define UAC_SAMPLE_RATE             48000
#define UAC_N_CHANNELS              1
#define UAC_BYTES_PER_SAMPLE        2
#define UAC_BITS_USED_PER_SAMPLE    16

// 48 samples/ms * 2 bytes + 1 extra sample margin = 98 bytes max packet
#define UAC_EP_OUT_MAX_SZ           (((UAC_SAMPLE_RATE / 1000) + 1) * UAC_BYTES_PER_SAMPLE * UAC_N_CHANNELS)

// Total length of our UAC2 Mono Speaker (no FB EP) descriptor block:
// IAD(8) + STD_AC(9) + CS_AC(9) + CLK_SRC(8) + IN_TERM(17) + OUT_TERM(12)
// + FEATURE_UNIT_1CH(14) + STD_AS_ALT0(9) + STD_AS_ALT1(9) + CS_AS_INT(16)
// + TYPE_I_FMT(6) + STD_AS_ISO_EP(7) + CS_AS_ISO_EP(8) = 132 bytes
#define UAC2_SPEAKER_MONO_DESC_LEN  (8 + 9 + 9 + 8 + 17 + 12 + 14 + 9 + 9 + 16 + 6 + 7 + 8)

#define CFG_TUD_AUDIO_FUNC_1_DESC_LEN                   UAC2_SPEAKER_MONO_DESC_LEN
#define CFG_TUD_AUDIO_FUNC_1_N_AS_INT                   1
#define CFG_TUD_AUDIO_FUNC_1_CTRL_BUF_SZ                64

#define CFG_TUD_AUDIO_ENABLE_EP_OUT                     1
#define CFG_TUD_AUDIO_ENABLE_EP_IN                      0
#define CFG_TUD_AUDIO_ENABLE_FEEDBACK_EP                0

#define CFG_TUD_AUDIO_FUNC_1_N_CHANNELS_RX              UAC_N_CHANNELS
#define CFG_TUD_AUDIO_FUNC_1_MAX_SAMPLE_RATE            UAC_SAMPLE_RATE
#define CFG_TUD_AUDIO_FUNC_1_N_BYTES_PER_SAMPLE_RX      UAC_BYTES_PER_SAMPLE
#define CFG_TUD_AUDIO_FUNC_1_EP_OUT_SZ_MAX              UAC_EP_OUT_MAX_SZ
#define CFG_TUD_AUDIO_FUNC_1_EP_OUT_SW_BUF_SZ           (8 * UAC_EP_OUT_MAX_SZ)

#ifdef __cplusplus
}
#endif
