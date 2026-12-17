#include "usb_descriptors.h"

#include <string.h>
#include "tusb.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "xinput.h"

static const char *TAG = "usb_uac_hid";

//--------------------------------------------------------------------+
// Device Descriptor
//--------------------------------------------------------------------+
static tusb_desc_device_t const desc_device = {
    .bLength            = sizeof(tusb_desc_device_t),
    .bDescriptorType    = TUSB_DESC_DEVICE,
    .bcdUSB             = 0x0200,
    .bDeviceClass       = TUSB_CLASS_MISC,
    .bDeviceSubClass    = MISC_SUBCLASS_COMMON,
    .bDeviceProtocol    = MISC_PROTOCOL_IAD,
    .bMaxPacketSize0    = CFG_TUD_ENDPOINT0_SIZE,

    .idVendor           = 0x303A,
    // 0x4014：加入 XInput 手把介面（換 PID 讓 Windows 重新詢問 MS OS 描述）
    .idProduct          = 0x4014,
    .bcdDevice          = 0x0102,

    .iManufacturer      = 0x01,
    .iProduct           = 0x02,
    .iSerialNumber      = 0x03,

    .bNumConfigurations = 0x01
};

uint8_t const *tud_descriptor_device_cb(void)
{
    return (uint8_t const *)&desc_device;
}

//--------------------------------------------------------------------+
// HID Report Descriptor (Keyboard + Mouse via Report IDs 1 & 2)
//--------------------------------------------------------------------+
static uint8_t const desc_hid_report[] = {
    TUD_HID_REPORT_DESC_KEYBOARD(HID_REPORT_ID(REPORT_ID_KEYBOARD)),
    TUD_HID_REPORT_DESC_MOUSE(HID_REPORT_ID(REPORT_ID_MOUSE))
};

uint8_t const *tud_hid_descriptor_report_cb(uint8_t instance)
{
    (void)instance;
    return desc_hid_report;
}

//--------------------------------------------------------------------+
// Configuration Descriptor: UAC2 Mono 48kHz Speaker + HID KB/Mouse
//--------------------------------------------------------------------+
#define UAC2_SPEAKER_MONO_ADAPTIVE_DESC_LEN ( \
    TUD_AUDIO20_DESC_IAD_LEN + \
    TUD_AUDIO20_DESC_STD_AC_LEN + \
    TUD_AUDIO20_DESC_CS_AC_LEN + \
    TUD_AUDIO20_DESC_CLK_SRC_LEN + \
    TUD_AUDIO20_DESC_INPUT_TERM_LEN + \
    TUD_AUDIO20_DESC_OUTPUT_TERM_LEN + \
    TUD_AUDIO20_DESC_FEATURE_UNIT_LEN(1) + \
    TUD_AUDIO20_DESC_STD_AS_LEN + \
    TUD_AUDIO20_DESC_STD_AS_LEN + \
    TUD_AUDIO20_DESC_CS_AS_INT_LEN + \
    TUD_AUDIO20_DESC_TYPE_I_FORMAT_LEN + \
    TUD_AUDIO20_DESC_STD_AS_ISO_EP_LEN + \
    TUD_AUDIO20_DESC_CS_AS_ISO_EP_LEN)

_Static_assert(UAC2_SPEAKER_MONO_ADAPTIVE_DESC_LEN == UAC2_SPEAKER_MONO_DESC_LEN,
               "UAC2_SPEAKER_MONO_DESC_LEN mismatch with TinyUSB UAC2 macros");

#define XINPUT_DESC_LEN 40
#define CONFIG_TOTAL_LEN (TUD_CONFIG_DESC_LEN + UAC2_SPEAKER_MONO_ADAPTIVE_DESC_LEN + TUD_HID_DESC_LEN + XINPUT_DESC_LEN)

static uint8_t const desc_configuration[] = {
    // 宣告支援遠端喚醒：電腦睡眠時可由手機經 ESP32 叫醒（Windows 需允許此裝置喚醒電腦）
    TUD_CONFIG_DESCRIPTOR(1, ITF_NUM_TOTAL, 0, CONFIG_TOTAL_LEN, TUSB_DESC_CONFIG_ATT_REMOTE_WAKEUP, 200),

    // ---- UAC2 Mono Speaker (ITF 0 = AC, ITF 1 = AS) ----
    TUD_AUDIO20_DESC_IAD(ITF_NUM_AUDIO_CONTROL, 0x02, 0x04),
    TUD_AUDIO20_DESC_STD_AC(ITF_NUM_AUDIO_CONTROL, 0x00, 0x04),
    TUD_AUDIO20_DESC_CS_AC(
        0x0200,
        AUDIO20_FUNC_DESKTOP_SPEAKER,
        TUD_AUDIO20_DESC_CLK_SRC_LEN + TUD_AUDIO20_DESC_INPUT_TERM_LEN +
        TUD_AUDIO20_DESC_OUTPUT_TERM_LEN + TUD_AUDIO20_DESC_FEATURE_UNIT_LEN(1),
        AUDIO20_CS_AS_INTERFACE_CTRL_LATENCY_POS),
    TUD_AUDIO20_DESC_CLK_SRC(
        UAC2_ENTITY_CLOCK_SOURCE,
        AUDIO20_CLOCK_SOURCE_ATT_INT_FIX_CLK,
        (AUDIO20_CTRL_R << AUDIO20_CLOCK_SOURCE_CTRL_CLK_FRQ_POS),
        UAC2_ENTITY_INPUT_TERMINAL,
        0x00),
    TUD_AUDIO20_DESC_INPUT_TERM(
        UAC2_ENTITY_INPUT_TERMINAL,
        AUDIO_TERM_TYPE_USB_STREAMING,
        0x00,
        UAC2_ENTITY_CLOCK_SOURCE,
        0x01,
        AUDIO20_CHANNEL_CONFIG_NON_PREDEFINED,
        0x00,
        0x0000,
        0x00),
    TUD_AUDIO20_DESC_OUTPUT_TERM(
        UAC2_ENTITY_OUTPUT_TERMINAL,
        AUDIO_TERM_TYPE_OUT_DESKTOP_SPEAKER,
        UAC2_ENTITY_INPUT_TERMINAL,
        UAC2_ENTITY_FEATURE_UNIT,
        UAC2_ENTITY_CLOCK_SOURCE,
        0x0000,
        0x00),
    TUD_AUDIO20_DESC_FEATURE_UNIT(
        UAC2_ENTITY_FEATURE_UNIT,
        UAC2_ENTITY_INPUT_TERMINAL,
        0x00,
        (AUDIO20_CTRL_RW << AUDIO20_FEATURE_UNIT_CTRL_MUTE_POS) |
        (AUDIO20_CTRL_RW << AUDIO20_FEATURE_UNIT_CTRL_VOLUME_POS),
        (AUDIO20_CTRL_RW << AUDIO20_FEATURE_UNIT_CTRL_MUTE_POS) |
        (AUDIO20_CTRL_RW << AUDIO20_FEATURE_UNIT_CTRL_VOLUME_POS)),
    TUD_AUDIO20_DESC_STD_AS_INT(ITF_NUM_AUDIO_STREAMING, 0x00, 0x00, 0x00),
    TUD_AUDIO20_DESC_STD_AS_INT(ITF_NUM_AUDIO_STREAMING, 0x01, 0x01, 0x00),
    TUD_AUDIO20_DESC_CS_AS_INT(
        UAC2_ENTITY_INPUT_TERMINAL,
        AUDIO20_CTRL_NONE,
        AUDIO20_FORMAT_TYPE_I,
        AUDIO20_DATA_FORMAT_TYPE_I_PCM,
        0x01,
        AUDIO20_CHANNEL_CONFIG_NON_PREDEFINED,
        0x00),
    TUD_AUDIO20_DESC_TYPE_I_FORMAT(UAC_BYTES_PER_SAMPLE, UAC_BITS_USED_PER_SAMPLE),
    TUD_AUDIO20_DESC_STD_AS_ISO_EP(
        EPNUM_AUDIO_OUT,
        (uint8_t)((uint8_t)TUSB_XFER_ISOCHRONOUS | (uint8_t)TUSB_ISO_EP_ATT_ADAPTIVE | (uint8_t)TUSB_ISO_EP_ATT_DATA),
        UAC_EP_OUT_MAX_SZ,
        0x01),
    TUD_AUDIO20_DESC_CS_AS_ISO_EP(
        AUDIO20_CS_AS_ISO_DATA_EP_ATT_NON_MAX_PACKETS_OK,
        AUDIO20_CTRL_NONE,
        AUDIO20_CS_AS_ISO_DATA_EP_LOCK_DELAY_UNIT_UNDEFINED,
        0x0000),

    // ---- HID Keyboard + Mouse Composite Interface (ITF 2) ----
    TUD_HID_DESCRIPTOR(
        ITF_NUM_HID,
        0x05,
        HID_ITF_PROTOCOL_NONE,
        sizeof(desc_hid_report),
        EPNUM_HID_IN,
        CFG_TUD_HID_EP_BUFSIZE,
        5),

    // ---- Xbox 360 有線手把（ITF 3）：與原廠相同的介面與廠商描述 ----
    0x09, TUSB_DESC_INTERFACE, ITF_NUM_XINPUT, 0x00, 0x02, 0xFF, 0x5D, 0x01, 0x00,
    0x11, 0x21, 0x00, 0x01, 0x01, 0x25, EPNUM_XINPUT_IN, 0x14, 0x00, 0x00, 0x00, 0x00, 0x13, EPNUM_XINPUT_OUT, 0x08, 0x00, 0x00,
    0x07, TUSB_DESC_ENDPOINT, EPNUM_XINPUT_IN, TUSB_XFER_INTERRUPT, 0x20, 0x00, 0x01,
    0x07, TUSB_DESC_ENDPOINT, EPNUM_XINPUT_OUT, TUSB_XFER_INTERRUPT, 0x20, 0x00, 0x08,
};

uint8_t const *tud_descriptor_configuration_cb(uint8_t index)
{
    (void)index;
    return desc_configuration;
}

//--------------------------------------------------------------------+
// String Descriptors
//--------------------------------------------------------------------+
static char const *string_desc_arr[] = {
    (const char[]){0x09, 0x04},       // 0: English (US)
    "ESP32-S3 DIY",                   // 1: Manufacturer
    "ESP32 Audio Fishing HID",        // 2: Product
    "ESP32-UAC-HID-002",              // 3: Serial
    "ESP32 Fishing Speaker",          // 4: UAC2 Audio Interface
    "ESP32 Fishing KB+Mouse",         // 5: HID Interface
};

static uint16_t desc_str_buf[32];

uint16_t const *tud_descriptor_string_cb(uint8_t index, uint16_t langid)
{
    (void)langid;
    size_t chr_count = 0;

    if (index == 0) {
        memcpy(&desc_str_buf[1], string_desc_arr[0], 2);
        chr_count = 1;
    } else if (index == 0xEE) {
        // MS OS 1.0 字串描述：「MSFT100」＋廠商請求代碼
        const char *sig = "MSFT100";
        for (size_t i = 0; i < 7; i++) desc_str_buf[1 + i] = (uint16_t)sig[i];
        desc_str_buf[8] = MS_OS_VENDOR_CODE;
        chr_count = 8;
    } else {
        if (index >= sizeof(string_desc_arr) / sizeof(string_desc_arr[0])) {
            return NULL;
        }
        const char *str = string_desc_arr[index];
        chr_count = strlen(str);
        if (chr_count > 31) chr_count = 31;
        for (size_t i = 0; i < chr_count; i++) {
            desc_str_buf[1 + i] = (uint16_t)str[i];
        }
    }

    desc_str_buf[0] = (uint16_t)((TUSB_DESC_STRING << 8) | (2 * chr_count + 2));
    return desc_str_buf;
}

//--------------------------------------------------------------------+
// UAC2 Audio Control Callbacks
//--------------------------------------------------------------------+
static volatile bool s_audio_streaming = false;
static bool s_mute[2] = {false, false};
static int16_t s_volume[2] = {0, 0};
static uint32_t s_sample_rate = UAC_SAMPLE_RATE;

bool usb_audio_is_streaming(void) { return s_audio_streaming; }
bool usb_audio_is_muted(void) { return s_mute[0] || s_mute[1]; }
int16_t usb_audio_get_volume_db256(void) { return s_volume[0]; }

bool tud_audio_set_itf_cb(uint8_t rhport, tusb_control_request_t const *p_request)
{
    (void)rhport;
    uint8_t const itf = tu_u16_low(tu_le16toh(p_request->wIndex));
    uint8_t const alt = tu_u16_low(tu_le16toh(p_request->wValue));
    if (itf == ITF_NUM_AUDIO_STREAMING) {
        s_audio_streaming = (alt != 0);
        ESP_LOGI(TAG, "Audio streaming alt=%u (%s)", alt, s_audio_streaming ? "ON" : "OFF");
    }
    return true;
}

bool tud_audio_set_itf_close_ep_cb(uint8_t rhport, tusb_control_request_t const *p_request)
{
    (void)rhport;
    uint8_t const itf = tu_u16_low(tu_le16toh(p_request->wIndex));
    if (itf == ITF_NUM_AUDIO_STREAMING) {
        s_audio_streaming = false;
    }
    return true;
}

bool tud_audio_get_req_entity_cb(uint8_t rhport, tusb_control_request_t const *p_request)
{
    audio_control_request_t const *request = (audio_control_request_t const *)p_request;

    if (request->bEntityID == UAC2_ENTITY_CLOCK_SOURCE) {
        if (request->bControlSelector == AUDIO20_CS_CTRL_SAM_FREQ) {
            if (request->bRequest == AUDIO20_CS_REQ_CUR) {
                audio20_control_cur_4_t curf = {(int32_t)tu_htole32(s_sample_rate)};
                return tud_audio_buffer_and_schedule_control_xfer(rhport, p_request, &curf, sizeof(curf));
            } else if (request->bRequest == AUDIO20_CS_REQ_RANGE) {
                audio20_control_range_4_n_t(1) rangef = {
                    .wNumSubRanges = tu_htole16(1),
                    .subrange[0] = {
                        .bMin = (int32_t)tu_htole32(UAC_SAMPLE_RATE),
                        .bMax = (int32_t)tu_htole32(UAC_SAMPLE_RATE),
                        .bRes = 0
                    }
                };
                return tud_audio_buffer_and_schedule_control_xfer(rhport, p_request, &rangef, sizeof(rangef));
            }
        } else if (request->bControlSelector == AUDIO20_CS_CTRL_CLK_VALID &&
                   request->bRequest == AUDIO20_CS_REQ_CUR) {
            audio20_control_cur_1_t cur_valid = {.bCur = 1};
            return tud_audio_buffer_and_schedule_control_xfer(rhport, p_request, &cur_valid, sizeof(cur_valid));
        }
    }

    if (request->bEntityID == UAC2_ENTITY_FEATURE_UNIT) {
        uint8_t ch = request->bChannelNumber;
        if (ch > 1) ch = 0;

        if (request->bControlSelector == AUDIO20_FU_CTRL_MUTE &&
            request->bRequest == AUDIO20_CS_REQ_CUR) {
            audio20_control_cur_1_t mute1 = {.bCur = s_mute[ch] ? 1 : 0};
            return tud_audio_buffer_and_schedule_control_xfer(rhport, p_request, &mute1, sizeof(mute1));
        } else if (request->bControlSelector == AUDIO20_FU_CTRL_VOLUME) {
            if (request->bRequest == AUDIO20_CS_REQ_CUR) {
                audio20_control_cur_2_t vol = {.bCur = (int16_t)tu_htole16((uint16_t)s_volume[ch])};
                return tud_audio_buffer_and_schedule_control_xfer(rhport, p_request, &vol, sizeof(vol));
            } else if (request->bRequest == AUDIO20_CS_REQ_RANGE) {
                audio20_control_range_2_n_t(1) vol_range = {
                    .wNumSubRanges = tu_htole16(1),
                    .subrange[0] = {
                        .bMin = (int16_t)tu_htole16((uint16_t)(-90 * 256)),
                        .bMax = (int16_t)tu_htole16(0),
                        .bRes = (int16_t)tu_htole16(256)
                    }
                };
                return tud_audio_buffer_and_schedule_control_xfer(rhport, p_request, &vol_range, sizeof(vol_range));
            }
        }
    }

    return false;
}

bool tud_audio_set_req_entity_cb(uint8_t rhport, tusb_control_request_t const *p_request, uint8_t *pBuff)
{
    (void)rhport;
    audio_control_request_t const *request = (audio_control_request_t const *)p_request;

    if (request->bEntityID == UAC2_ENTITY_FEATURE_UNIT) {
        uint8_t ch = request->bChannelNumber;
        if (ch > 1) ch = 0;

        if (request->bControlSelector == AUDIO20_FU_CTRL_MUTE &&
            request->bRequest == AUDIO20_CS_REQ_CUR) {
            s_mute[ch] = (((audio20_control_cur_1_t const *)pBuff)->bCur != 0);
            return true;
        } else if (request->bControlSelector == AUDIO20_FU_CTRL_VOLUME &&
                   request->bRequest == AUDIO20_CS_REQ_CUR) {
            s_volume[ch] = (int16_t)tu_le16toh((uint16_t)((audio20_control_cur_2_t const *)pBuff)->bCur);
            return true;
        }
    }

    if (request->bEntityID == UAC2_ENTITY_CLOCK_SOURCE &&
        request->bControlSelector == AUDIO20_CS_CTRL_SAM_FREQ &&
        request->bRequest == AUDIO20_CS_REQ_CUR) {
        s_sample_rate = (uint32_t)tu_le32toh((uint32_t)((audio20_control_cur_4_t const *)pBuff)->bCur);
        return true;
    }

    return false;
}

//--------------------------------------------------------------------+
// HID Callbacks & Thread-Safe Keyboard/Mouse Helpers
//--------------------------------------------------------------------+
#define USB_HID_LOCK_TIMEOUT_MS      60U
#define USB_HID_RELEASE_WAIT_MS      250U
#define USB_HID_PRESS_MAX_MS         2000U

static SemaphoreHandle_t s_hid_mtx = NULL;
static volatile bool s_pending_release = false;
static volatile usb_hid_err_t s_last_err = USB_HID_OK;

static uint8_t s_mouse_buttons = 0;
static bool s_kb_pressed = false;
static uint32_t s_kb_press_since_ms = 0;
static bool s_mouse_pressed = false;
static uint32_t s_mouse_press_since_ms = 0;

static uint32_t hid_now_ms(void)
{
    return (uint32_t)(esp_timer_get_time() / 1000ULL);
}

void usb_hid_init(void)
{
    if (!s_hid_mtx) {
        s_hid_mtx = xSemaphoreCreateMutex();
    }
    s_pending_release = false;
    s_last_err = USB_HID_OK;
    s_mouse_buttons = 0;
    s_kb_pressed = false;
    s_mouse_pressed = false;
}

usb_hid_err_t usb_hid_last_error(void)
{
    return s_last_err;
}

bool usb_hid_has_pending_release(void)
{
    return s_pending_release;
}

void usb_hid_request_release_all(void)
{
    // 僅設旗標，不在 Wi-Fi 事件或中斷內呼叫 HID 或取鎖
    s_pending_release = true;
}

uint16_t tud_hid_get_report_cb(uint8_t instance, uint8_t report_id,
                               hid_report_type_t report_type, uint8_t *buffer, uint16_t reqlen)
{
    (void)instance; (void)report_id; (void)report_type; (void)buffer; (void)reqlen;
    return 0;
}

void tud_hid_set_report_cb(uint8_t instance, uint8_t report_id,
                           hid_report_type_t report_type, uint8_t const *buffer, uint16_t bufsize)
{
    (void)instance; (void)report_id; (void)report_type; (void)buffer; (void)bufsize;
}

static bool hid_lock(uint32_t timeout_ms)
{
    if (!s_hid_mtx) {
        s_hid_mtx = xSemaphoreCreateMutex();
    }
    if (!s_hid_mtx) {
        s_last_err = USB_HID_ERR_BUSY;
        return false;
    }
    if (xSemaphoreTake(s_hid_mtx, pdMS_TO_TICKS(timeout_ms)) != pdTRUE) {
        s_last_err = USB_HID_ERR_BUSY;
        return false;
    }
    return true;
}

static void hid_unlock(void)
{
    if (s_hid_mtx) {
        xSemaphoreGive(s_hid_mtx);
    }
}

static bool wait_hid_ready(uint32_t timeout_ms)
{
    if (!tud_mounted()) return false;
    uint32_t waited = 0;
    while (!tud_hid_ready() && waited < timeout_ms) {
        vTaskDelay(pdMS_TO_TICKS(2));
        waited += 2;
    }
    return tud_mounted() && tud_hid_ready();
}

// 持有 s_hid_mtx 時呼叫：強制送出鍵盤與滑鼠全放開，雙雙成功才清除待放開旗標
static bool drain_pending_release_locked(uint32_t wait_ms)
{
    if (!s_pending_release) return true;
    bool kb_ok = false;
    bool ms_ok = false;
    if (wait_hid_ready(wait_ms)) {
        kb_ok = tud_hid_keyboard_report(REPORT_ID_KEYBOARD, 0, NULL);
    }
    if (wait_hid_ready(wait_ms)) {
        ms_ok = tud_hid_mouse_report(REPORT_ID_MOUSE, 0, 0, 0, 0, 0);
    }
    if (kb_ok && ms_ok) {
        s_pending_release = false;
        s_kb_pressed = false;
        s_mouse_pressed = false;
        s_mouse_buttons = 0;
        return true;
    }
    s_pending_release = true;
    return false;
}

// 持有 s_hid_mtx 時呼叫：確保鍵盤已放開，失敗時立刻設待放開旗標
static bool ensure_kb_release_locked(void)
{
    if (wait_hid_ready(USB_HID_RELEASE_WAIT_MS) &&
        tud_hid_keyboard_report(REPORT_ID_KEYBOARD, 0, NULL)) {
        s_kb_pressed = false;
        return true;
    }
    s_pending_release = true;
    s_last_err = USB_HID_ERR_RELEASE_PENDING;
    return false;
}

// 持有 s_hid_mtx 時呼叫：確保滑鼠已放開，失敗時立刻設待放開旗標
static bool ensure_mouse_release_locked(void)
{
    if (wait_hid_ready(USB_HID_RELEASE_WAIT_MS) &&
        tud_hid_mouse_report(REPORT_ID_MOUSE, 0, 0, 0, 0, 0)) {
        s_mouse_buttons = 0;
        s_mouse_pressed = false;
        return true;
    }
    s_pending_release = true;
    s_last_err = USB_HID_ERR_RELEASE_PENDING;
    return false;
}

bool usb_hid_is_ready(void)
{
    return tud_mounted() && tud_hid_ready();
}

uint8_t usb_hid_ascii_to_keycode(char c, uint8_t *modifier_out)
{
    if (modifier_out) *modifier_out = 0;
    if (c >= 'a' && c <= 'z') return (uint8_t)(HID_KEY_A + (c - 'a'));
    if (c >= 'A' && c <= 'Z') {
        if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT;
        return (uint8_t)(HID_KEY_A + (c - 'A'));
    }
    if (c >= '1' && c <= '9') return (uint8_t)(HID_KEY_1 + (c - '1'));
    if (c == '0') return HID_KEY_0;
    switch (c) {
        case '!': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_1;
        case '@': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_2;
        case '#': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_3;
        case '$': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_4;
        case '%': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_5;
        case '^': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_6;
        case '&': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_7;
        case '*': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_8;
        case '(': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_9;
        case ')': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_0;
        case '_': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_MINUS;
        case '+': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_EQUAL;
        // 美式鍵盤其餘需要 Shift 的符號（對照 TinyUSB HID_ASCII_TO_KEYCODE 表）
        case '"': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_APOSTROPHE;
        case ':': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_SEMICOLON;
        case '<': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_COMMA;
        case '>': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_PERIOD;
        case '?': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_SLASH;
        case '{': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_BRACKET_LEFT;
        case '|': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_BACKSLASH;
        case '}': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_BRACKET_RIGHT;
        case '~': if (modifier_out) *modifier_out = KEYBOARD_MODIFIER_LEFTSHIFT; return HID_KEY_GRAVE;
        case '-':  return HID_KEY_MINUS;
        case '=':  return HID_KEY_EQUAL;
        case '[':  return HID_KEY_BRACKET_LEFT;
        case ']':  return HID_KEY_BRACKET_RIGHT;
        case ';':  return HID_KEY_SEMICOLON;
        case '\'': return HID_KEY_APOSTROPHE;
        case '`':  return HID_KEY_GRAVE;
        case ',':  return HID_KEY_COMMA;
        case '.':  return HID_KEY_PERIOD;
        case '/':  return HID_KEY_SLASH;
        case '\\': return HID_KEY_BACKSLASH;
        case ' ':  return HID_KEY_SPACE;
        case '\n':
        case '\r': return HID_KEY_ENTER;
        case '\t': return HID_KEY_TAB;
        default:   return 0;
    }
}

static uint8_t parse_fkey(const char *s)
{
    if (!s || (s[0] != 'f' && s[0] != 'F') || s[1] == '\0') return 0;
    int num = 0;
    for (int i = 1; s[i]; i++) {
        if (s[i] < '0' || s[i] > '9') return 0;
        num = num * 10 + (s[i] - '0');
        if (num > 24) return 0;
    }
    if (num >= 1 && num <= 12) return (uint8_t)(HID_KEY_F1 + (num - 1));
    if (num >= 13 && num <= 24) return (uint8_t)(HID_KEY_F13 + (num - 13));
    return 0;
}

// 解析常用具名特殊鍵（支援 tab/enter/space/esc/backspace/delete/insert/home/end/pageup/pagedown/方向鍵）
static uint8_t parse_named_key(const char *s)
{
    if (!s || s[0] == '\0') return 0;
    if (strcmp(s, "tab") == 0) return HID_KEY_TAB;
    if (strcmp(s, "enter") == 0 || strcmp(s, "return") == 0) return HID_KEY_ENTER;
    if (strcmp(s, "space") == 0) return HID_KEY_SPACE;
    if (strcmp(s, "esc") == 0 || strcmp(s, "escape") == 0) return HID_KEY_ESCAPE;
    if (strcmp(s, "backspace") == 0 || strcmp(s, "bs") == 0) return HID_KEY_BACKSPACE;
    if (strcmp(s, "delete") == 0 || strcmp(s, "del") == 0) return HID_KEY_DELETE;
    if (strcmp(s, "insert") == 0 || strcmp(s, "ins") == 0) return HID_KEY_INSERT;
    if (strcmp(s, "home") == 0) return HID_KEY_HOME;
    if (strcmp(s, "end") == 0) return HID_KEY_END;
    if (strcmp(s, "pageup") == 0 || strcmp(s, "pgup") == 0) return HID_KEY_PAGE_UP;
    if (strcmp(s, "pagedown") == 0 || strcmp(s, "pgdn") == 0) return HID_KEY_PAGE_DOWN;
    if (strcmp(s, "up") == 0) return HID_KEY_ARROW_UP;
    if (strcmp(s, "down") == 0) return HID_KEY_ARROW_DOWN;
    if (strcmp(s, "left") == 0) return HID_KEY_ARROW_LEFT;
    if (strcmp(s, "right") == 0) return HID_KEY_ARROW_RIGHT;
    return 0;
}

bool usb_hid_parse_key_spec(const char *spec, uint8_t *mod_out, uint8_t *kc_out)
{
    if (mod_out) *mod_out = 0;
    if (kc_out) *kc_out = 0;
    if (!spec || spec[0] == '\0') return false;

    // 單一 Tab 或單一空白字元直接對應
    if (spec[0] == '\t' && spec[1] == '\0') {
        if (kc_out) *kc_out = HID_KEY_TAB;
        return true;
    }
    if (spec[0] == ' ' && spec[1] == '\0') {
        if (kc_out) *kc_out = HID_KEY_SPACE;
        return true;
    }

    char buf[24];
    size_t n = 0;
    for (size_t i = 0; spec[i]; i++) {
        if (spec[i] != ' ' && spec[i] != '\t') {
            if (n >= sizeof(buf) - 1) return false; // 過長字串視為非法鍵名
            char ch = spec[i];
            if (ch >= 'A' && ch <= 'Z') ch = (char)(ch - 'A' + 'a');
            buf[n++] = ch;
        }
    }
    buf[n] = '\0';
    if (n == 0) return false;

    uint8_t mod = 0;
    const char *p = buf;

    // 支援前綴修飾鍵（ctrl+/ctl+/shift+/alt+/c+/s+/a+）
    while (1) {
        if (strncmp(p, "ctrl+", 5) == 0) { mod |= KEYBOARD_MODIFIER_LEFTCTRL; p += 5; }
        else if (strncmp(p, "ctl+", 4) == 0) { mod |= KEYBOARD_MODIFIER_LEFTCTRL; p += 4; }
        else if (strncmp(p, "shift+", 6) == 0) { mod |= KEYBOARD_MODIFIER_LEFTSHIFT; p += 6; }
        else if (strncmp(p, "alt+", 4) == 0) { mod |= KEYBOARD_MODIFIER_LEFTALT; p += 4; }
        else if (strncmp(p, "c+", 2) == 0) { mod |= KEYBOARD_MODIFIER_LEFTCTRL; p += 2; }
        else if (strncmp(p, "s+", 2) == 0) { mod |= KEYBOARD_MODIFIER_LEFTSHIFT; p += 2; }
        else if (strncmp(p, "a+", 2) == 0) { mod |= KEYBOARD_MODIFIER_LEFTALT; p += 2; }
        else break;
    }

    // ElvUI 精簡寫法：無 '+' 且剛好 2 字元（如 c8, s1, a2；排除 f1..f9）
    if (mod == 0 && strlen(p) == 2 && p[0] != 'f') {
        if (p[0] == 'c') { mod |= KEYBOARD_MODIFIER_LEFTCTRL; p += 1; }
        else if (p[0] == 's') { mod |= KEYBOARD_MODIFIER_LEFTSHIFT; p += 1; }
        else if (p[0] == 'a') { mod |= KEYBOARD_MODIFIER_LEFTALT; p += 1; }
    }

    uint8_t kc = parse_fkey(p);
    if (kc == 0) {
        kc = parse_named_key(p);
    }
    // 僅允許單一字元退回 ASCII 鍵碼，不認識的多字元名稱嚴格拒絕（避免誤按首字母）
    if (kc == 0 && p[0] != '\0' && p[1] == '\0') {
        uint8_t extra_mod = 0;
        kc = usb_hid_ascii_to_keycode(p[0], &extra_mod);
        mod |= extra_mod;
    }
    if (kc == 0) return false;

    if (mod_out) *mod_out = mod;
    if (kc_out) *kc_out = kc;
    return true;
}

static bool tap_mod_key_locked(uint8_t mod, uint8_t kc, uint32_t hold_ms)
{
    if (s_pending_release && !drain_pending_release_locked(25)) {
        s_last_err = USB_HID_ERR_RELEASE_PENDING;
        return false;
    }
    if (!wait_hid_ready(50)) {
        s_last_err = USB_HID_ERR_NOT_READY;
        return false;
    }

    bool any_down = false;
    uint8_t keys[6] = {kc, 0, 0, 0, 0, 0};

    if (mod != 0) {
        if (!tud_hid_keyboard_report(REPORT_ID_KEYBOARD, mod, NULL)) {
            s_last_err = USB_HID_ERR_NOT_READY;
            return false;
        }
        any_down = true;
        vTaskDelay(pdMS_TO_TICKS(15));
        if (!wait_hid_ready(50)) {
            ensure_kb_release_locked();
            s_last_err = USB_HID_ERR_NOT_READY;
            return false;
        }
    }

    if (!tud_hid_keyboard_report(REPORT_ID_KEYBOARD, mod, keys)) {
        if (any_down) ensure_kb_release_locked();
        s_last_err = USB_HID_ERR_NOT_READY;
        return false;
    }
    any_down = true;
    vTaskDelay(pdMS_TO_TICKS(hold_ms));

    if (mod != 0) {
        if (wait_hid_ready(50) && tud_hid_keyboard_report(REPORT_ID_KEYBOARD, mod, NULL)) {
            vTaskDelay(pdMS_TO_TICKS(12));
        }
    }

    if (!ensure_kb_release_locked()) {
        return false;
    }
    s_last_err = USB_HID_OK;
    return true;
}

bool usb_hid_tap_keycode(uint8_t keycode, uint32_t hold_ms)
{
    if (keycode == 0) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return false;
    bool ok = tap_mod_key_locked(0, keycode, hold_ms);
    hid_unlock();
    return ok;
}

bool usb_hid_tap_ascii(char c, uint32_t hold_ms)
{
    uint8_t mod = 0;
    uint8_t kc = usb_hid_ascii_to_keycode(c, &mod);
    if (kc == 0) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return false;
    bool ok = tap_mod_key_locked(mod, kc, hold_ms);
    hid_unlock();
    return ok;
}

bool usb_hid_tap_combo(const char *spec, uint32_t hold_ms)
{
    uint8_t mod = 0;
    uint8_t kc = 0;
    if (!usb_hid_parse_key_spec(spec, &mod, &kc)) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return false;
    bool ok = tap_mod_key_locked(mod, kc, hold_ms);
    hid_unlock();
    return ok;
}

bool usb_hid_press_ascii(char c)
{
    uint8_t mod = 0;
    uint8_t kc = usb_hid_ascii_to_keycode(c, &mod);
    if (kc == 0) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return false;
    if (s_pending_release && !drain_pending_release_locked(25)) {
        s_last_err = USB_HID_ERR_RELEASE_PENDING;
        hid_unlock();
        return false;
    }
    if (!wait_hid_ready(50)) {
        s_last_err = USB_HID_ERR_NOT_READY;
        hid_unlock();
        return false;
    }
    uint8_t keys[6] = {kc, 0, 0, 0, 0, 0};
    bool ok = tud_hid_keyboard_report(REPORT_ID_KEYBOARD, mod, keys);
    if (ok) {
        // 重複 press 不延長最長 2 秒自動放開計時器
        if (!s_kb_pressed) {
            s_kb_pressed = true;
            s_kb_press_since_ms = hid_now_ms();
        }
        s_last_err = USB_HID_OK;
    } else {
        s_last_err = USB_HID_ERR_NOT_READY;
    }
    hid_unlock();
    return ok;
}

bool usb_hid_release_ascii(char c)
{
    (void)c;
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) {
        s_pending_release = true;
        return false;
    }
    bool ok = ensure_kb_release_locked();
    if (ok) s_last_err = USB_HID_OK;
    hid_unlock();
    return ok;
}

bool usb_hid_mouse_click(uint8_t btn_mask, uint32_t hold_ms)
{
    if (btn_mask == 0) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return false;
    if (s_pending_release && !drain_pending_release_locked(25)) {
        s_last_err = USB_HID_ERR_RELEASE_PENDING;
        hid_unlock();
        return false;
    }
    if (!wait_hid_ready(50)) {
        s_last_err = USB_HID_ERR_NOT_READY;
        hid_unlock();
        return false;
    }
    s_mouse_buttons = btn_mask;
    if (!tud_hid_mouse_report(REPORT_ID_MOUSE, s_mouse_buttons, 0, 0, 0, 0)) {
        s_mouse_buttons = 0;
        s_last_err = USB_HID_ERR_NOT_READY;
        hid_unlock();
        return false;
    }
    vTaskDelay(pdMS_TO_TICKS(hold_ms));
    bool ok = ensure_mouse_release_locked();
    if (ok) s_last_err = USB_HID_OK;
    hid_unlock();
    return ok;
}

bool usb_hid_mouse_press(uint8_t btn_mask)
{
    if (btn_mask == 0) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return false;
    if (s_pending_release && !drain_pending_release_locked(25)) {
        s_last_err = USB_HID_ERR_RELEASE_PENDING;
        hid_unlock();
        return false;
    }
    if (!wait_hid_ready(50)) {
        s_last_err = USB_HID_ERR_NOT_READY;
        hid_unlock();
        return false;
    }
    uint8_t next_mask = (uint8_t)(s_mouse_buttons | btn_mask);
    bool ok = tud_hid_mouse_report(REPORT_ID_MOUSE, next_mask, 0, 0, 0, 0);
    if (ok) {
        s_mouse_buttons = next_mask;
        // 重複 press 不延長最長 2 秒自動放開計時器
        if (!s_mouse_pressed) {
            s_mouse_pressed = true;
            s_mouse_press_since_ms = hid_now_ms();
        }
        s_last_err = USB_HID_OK;
    } else {
        s_last_err = USB_HID_ERR_NOT_READY;
    }
    hid_unlock();
    return ok;
}

bool usb_hid_mouse_release(uint8_t btn_mask)
{
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) {
        s_pending_release = true;
        return false;
    }
    uint8_t next_mask = (uint8_t)(s_mouse_buttons & (uint8_t)(~btn_mask));
    bool ok = false;
    if (wait_hid_ready(USB_HID_RELEASE_WAIT_MS) &&
        tud_hid_mouse_report(REPORT_ID_MOUSE, next_mask, 0, 0, 0, 0)) {
        s_mouse_buttons = next_mask;
        if (s_mouse_buttons == 0) {
            s_mouse_pressed = false;
        }
        s_last_err = USB_HID_OK;
        ok = true;
    } else {
        s_pending_release = true;
        s_last_err = USB_HID_ERR_RELEASE_PENDING;
    }
    hid_unlock();
    return ok;
}

usb_wake_result_t usb_hid_wake_host(void)
{
    if (tud_suspended()) {
        // 電腦睡眠、USB 已掛起：送 USB 遠端喚醒訊號（主機沒開放喚醒時會失敗）
        return tud_remote_wakeup() ? USB_WAKE_REMOTE : USB_WAKE_NOT_ALLOWED;
    }
    if (!tud_mounted()) {
        return USB_WAKE_NOT_MOUNTED;
    }
    // 沒掛起（新式待命常見）：滑鼠輕推 1 像素再推回，等同碰一下滑鼠
    bool a = usb_hid_mouse_move(1, 0, 0);
    vTaskDelay(pdMS_TO_TICKS(30));
    bool b = usb_hid_mouse_move(-1, 0, 0);
    return (a || b) ? USB_WAKE_NUDGE : USB_WAKE_FAILED;
}

bool usb_hid_mouse_move(int8_t dx, int8_t dy, int8_t wheel)
{
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return false;
    if (s_pending_release && !drain_pending_release_locked(25)) {
        s_last_err = USB_HID_ERR_RELEASE_PENDING;
        hid_unlock();
        return false;
    }
    if (!wait_hid_ready(50)) {
        s_last_err = USB_HID_ERR_NOT_READY;
        hid_unlock();
        return false;
    }
    bool ok = tud_hid_mouse_report(REPORT_ID_MOUSE, s_mouse_buttons, dx, dy, wheel, 0);
    s_last_err = ok ? USB_HID_OK : USB_HID_ERR_NOT_READY;
    hid_unlock();
    return ok;
}

void usb_hid_release_all(void)
{
    // 與其他 HID 函式共用同一把鎖；拿不到鎖則設待放開旗標交由主迴圈補送
    if (!hid_lock(30)) {
        s_pending_release = true;
        return;
    }
    s_pending_release = true;
    drain_pending_release_locked(25);
    hid_unlock();
}

// MS OS 1.0 Extended Compat ID：XInput 介面相容 ID「XUSB10」→ Windows 內建 Xbox 手把驅動
static uint8_t const s_compat_id[40] = {
    40, 0, 0, 0,             // dwLength
    0x00, 0x01,              // bcdVersion 1.0
    0x04, 0x00,              // wIndex = 4（Compat ID）
    1,                       // bCount
    0, 0, 0, 0, 0, 0, 0,     // 保留
    ITF_NUM_XINPUT, 0x01,    // 介面、保留
    'X', 'U', 'S', 'B', '1', '0', 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0,  // subCompatibleID
    0, 0, 0, 0, 0, 0,        // 保留
};

bool tud_vendor_control_xfer_cb(uint8_t rhport, uint8_t stage, tusb_control_request_t const *request)
{
    if (stage != CONTROL_STAGE_SETUP) return true;
    if (request->bRequest == MS_OS_VENDOR_CODE && request->wIndex == 0x0004) {
        uint16_t n = request->wLength < sizeof(s_compat_id) ? request->wLength : sizeof(s_compat_id);
        return tud_control_xfer(rhport, request, (void *)(uintptr_t)s_compat_id, n);
    }
    return false;
}

void usb_hid_service(uint32_t now_ms)
{
    xinput_service(now_ms);
    bool kb_expired = s_kb_pressed && ((now_ms - s_kb_press_since_ms) >= USB_HID_PRESS_MAX_MS);
    bool ms_expired = s_mouse_pressed && ((now_ms - s_mouse_press_since_ms) >= USB_HID_PRESS_MAX_MS);
    if (!s_pending_release && !kb_expired && !ms_expired) {
        return;
    }
    if (!hid_lock(15)) {
        s_pending_release = true;
        return;
    }
    if (s_pending_release) {
        drain_pending_release_locked(20);
    }
    if (s_kb_pressed && ((now_ms - s_kb_press_since_ms) >= USB_HID_PRESS_MAX_MS)) {
        if (!ensure_kb_release_locked()) {
            s_pending_release = true;
        }
    }
    if (s_mouse_pressed && ((now_ms - s_mouse_press_since_ms) >= USB_HID_PRESS_MAX_MS)) {
        if (!ensure_mouse_release_locked()) {
            s_pending_release = true;
        }
    }
    hid_unlock();
}
