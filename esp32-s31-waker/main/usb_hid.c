#include "usb_hid.h"
#include "usb_audio.h"
#include "usb_itf.h"
#include "xinput.h"

#include <stdio.h>
#include <string.h>
#include "tusb.h"
#include "soc/usb_utmi_struct.h"
#include "portable/synopsys/dwc2/dwc2_common.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "esp_log.h"
#include "esp_mac.h"
#include "esp_private/usb_phy.h"
#include "esp_timer.h"

static const char *TAG = "usb_hid";
static bool s_started;

#define REPORT_ID_KEYBOARD  1
#define REPORT_ID_MOUSE     2

// ---------- 描述檔 ----------
// 高速與全速的輪詢單位不同，兩份設定都要備妥：高速 2^(4-1)×125 us、全速 1 ms，都是 1 ms 一次

static tusb_desc_device_t const desc_device = {
    .bLength = sizeof(tusb_desc_device_t),
    .bDescriptorType = TUSB_DESC_DEVICE,
    .bcdUSB = 0x0210,                // 2.1 以上 Windows 才會來問免驅動的描述
    .bDeviceClass = TUSB_CLASS_MISC,
    .bDeviceSubClass = MISC_SUBCLASS_COMMON,
    .bDeviceProtocol = MISC_PROTOCOL_IAD,
    .bMaxPacketSize0 = CFG_TUD_ENDPOINT0_SIZE,
    .idVendor = 0x303A,
    .idProduct = 0x4018,             // 主按鍵器（S3）是 0x4014；0x4015、0x4016 是介面較少的舊版，換號 Windows 才會重新辨識
    .bcdDevice = 0x0100,
    .iManufacturer = 1,
    .iProduct = 2,
    .iSerialNumber = 3,
    .bNumConfigurations = 1,
};

static tusb_desc_device_qualifier_t const desc_qualifier = {
    .bLength = sizeof(tusb_desc_device_qualifier_t),
    .bDescriptorType = TUSB_DESC_DEVICE_QUALIFIER,
    .bcdUSB = 0x0210,
    .bDeviceClass = TUSB_CLASS_MISC,
    .bDeviceSubClass = MISC_SUBCLASS_COMMON,
    .bDeviceProtocol = MISC_PROTOCOL_IAD,
    .bMaxPacketSize0 = CFG_TUD_ENDPOINT0_SIZE,
    .bNumConfigurations = 1,
};

static uint8_t const desc_hid_report[] = {
    TUD_HID_REPORT_DESC_KEYBOARD(HID_REPORT_ID(REPORT_ID_KEYBOARD)),
    TUD_HID_REPORT_DESC_MOUSE(HID_REPORT_ID(REPORT_ID_MOUSE)),
};

#define CONFIG_LEN (TUD_CONFIG_DESC_LEN + TUD_HID_DESC_LEN + TUD_VENDOR_DESC_LEN + CFG_TUD_AUDIO_FUNC_1_DESC_LEN + XINPUT_DESC_LEN)
#define CONFIG(ms1, ms8, bulk) { \
    TUD_CONFIG_DESCRIPTOR(1, ITF_COUNT, 0, CONFIG_LEN, TUSB_DESC_CONFIG_ATT_REMOTE_WAKEUP, 500), \
    TUD_HID_DESCRIPTOR(ITF_HID, 0, HID_ITF_PROTOCOL_NONE, sizeof(desc_hid_report), EP_HID_IN, CFG_TUD_HID_EP_BUFSIZE, ms1), \
    TUD_VENDOR_DESCRIPTOR(ITF_LINK, 4, EP_LINK_OUT, EP_LINK_IN, bulk), \
    USB_AUDIO_DESC(5, ms1), \
    XINPUT_DESC(ITF_XPAD, EP_XPAD_IN, EP_XPAD_OUT, ms1, ms8), \
}
static uint8_t const desc_config_hs[] = CONFIG(4, 7, 512);
static uint8_t const desc_config_fs[] = CONFIG(1, 8, 64);
_Static_assert(sizeof(desc_config_hs) == CONFIG_LEN, "設定描述長度不對");

uint8_t const *tud_descriptor_device_cb(void) { return (uint8_t const *)&desc_device; }
uint8_t const *tud_descriptor_device_qualifier_cb(void) { return (uint8_t const *)&desc_qualifier; }
uint8_t const *tud_hid_descriptor_report_cb(uint8_t instance) { return desc_hid_report; }

uint8_t const *tud_descriptor_configuration_cb(uint8_t index)
{
    return tud_speed_get() == TUSB_SPEED_HIGH ? desc_config_hs : desc_config_fs;
}

uint8_t const *tud_descriptor_other_speed_configuration_cb(uint8_t index)
{
    static uint8_t other[CONFIG_LEN];
    memcpy(other, tud_speed_get() == TUSB_SPEED_HIGH ? desc_config_fs : desc_config_hs, CONFIG_LEN);
    other[1] = TUSB_DESC_OTHER_SPEED_CONFIG;
    return other;
}

static char s_serial[13];

uint16_t const *tud_descriptor_string_cb(uint8_t index, uint16_t langid)
{
    static uint16_t buf[32];
    const char *const str[] = { NULL, "ESP32-S31 DIY", "S31 Game Panel", s_serial, "S31 Side Screen", "S31 Speaker" };
    size_t n = 0;
    if (index == 0) {
        buf[1] = 0x0409;
        n = 1;
    } else if (index < sizeof(str) / sizeof(str[0])) {
        for (; str[index][n] && n < 31; n++) buf[1 + n] = (uint8_t)str[index][n];
    } else {
        return NULL;
    }
    buf[0] = (uint16_t)(TUSB_DESC_STRING << 8 | (2 * n + 2));
    return buf;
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

static volatile bool s_enabled = false;
static volatile uint32_t s_actions = 0;

static uint8_t s_mouse_buttons = 0;
static bool s_kb_pressed = false;
static uint32_t s_kb_press_since_ms = 0;
static bool s_mouse_pressed = false;
static uint32_t s_mouse_press_since_ms = 0;

static uint32_t hid_now_ms(void)
{
    return (uint32_t)(esp_timer_get_time() / 1000ULL);
}

static void usb_hid_init(void)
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

// 按鍵類動作用：拿到鎖之後才檢查，停用後不可能再有新的按鍵漏出去
static bool hid_lock_input(void)
{
    if (!hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return false;
    if (s_enabled) return true;
    hid_unlock();
    s_last_err = USB_HID_ERR_DISABLED;
    return false;
}

// 按住一段時間；中途被停用就提早結束，讓呼叫端馬上放開
static void hold(uint32_t ms)
{
    for (uint32_t t = 0; t < ms && s_enabled; t += 5) vTaskDelay(pdMS_TO_TICKS(ms - t < 5 ? ms - t : 5));
}

static void note_ok(void)
{
    s_last_err = USB_HID_OK;
    s_actions++;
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
    hold(hold_ms);

    if (mod != 0) {
        if (wait_hid_ready(50) && tud_hid_keyboard_report(REPORT_ID_KEYBOARD, mod, NULL)) {
            vTaskDelay(pdMS_TO_TICKS(12));
        }
    }

    if (!ensure_kb_release_locked()) {
        return false;
    }
    note_ok();
    return true;
}

bool usb_hid_tap_keycode(uint8_t keycode, uint32_t hold_ms)
{
    if (keycode == 0) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock_input()) return false;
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
    if (!hid_lock_input()) return false;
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
    if (!hid_lock_input()) return false;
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
    if (!hid_lock_input()) return false;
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
        note_ok();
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
    if (ok) note_ok();
    hid_unlock();
    return ok;
}

bool usb_hid_mouse_click(uint8_t btn_mask, uint32_t hold_ms)
{
    if (btn_mask == 0) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock_input()) return false;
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
    hold(hold_ms);
    bool ok = ensure_mouse_release_locked();
    if (ok) note_ok();
    hid_unlock();
    return ok;
}

bool usb_hid_mouse_press(uint8_t btn_mask)
{
    if (btn_mask == 0) {
        s_last_err = USB_HID_ERR_INVALID;
        return false;
    }
    if (!hid_lock_input()) return false;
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
        note_ok();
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
        note_ok();
        ok = true;
    } else {
        s_pending_release = true;
        s_last_err = USB_HID_ERR_RELEASE_PENDING;
    }
    hid_unlock();
    return ok;
}

bool usb_hid_mouse_move(int8_t dx, int8_t dy, int8_t wheel)
{
    if (!hid_lock_input()) return false;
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
    if (ok) note_ok(); else s_last_err = USB_HID_ERR_NOT_READY;
    hid_unlock();
    return ok;
}

bool usb_hid_release_all(void)
{
    // 與其他 HID 函式共用同一把鎖；拿不到鎖則設待放開旗標交由背景工作補送
    s_pending_release = true;
    if (!hid_lock(30)) return false;
    bool ok = drain_pending_release_locked(25);
    hid_unlock();
    return ok;
}

usb_wake_t usb_hid_wake_host(void)
{
    if (!s_started) return USB_WAKE_NONE;
    if (tud_suspended()) return tud_remote_wakeup() ? USB_WAKE_REMOTE : USB_WAKE_NONE;
    if (!tud_mounted() || !hid_lock(USB_HID_LOCK_TIMEOUT_MS)) return USB_WAKE_NONE;
    bool ok = wait_hid_ready(50) && tud_hid_mouse_report(REPORT_ID_MOUSE, s_mouse_buttons, 1, 0, 0, 0);
    vTaskDelay(pdMS_TO_TICKS(30));
    if (ok && wait_hid_ready(50)) tud_hid_mouse_report(REPORT_ID_MOUSE, s_mouse_buttons, -1, 0, 0, 0);
    hid_unlock();
    return ok ? USB_WAKE_NUDGE : USB_WAKE_NONE;
}

void usb_hid_set_enabled(bool on)
{
    s_enabled = on;
    if (!on) usb_hid_release_all();
}

bool usb_hid_is_mounted(void)
{
    return s_started && tud_ready();
}

uint32_t usb_hid_action_count(void)
{
    return s_actions;
}

static void usb_hid_service(uint32_t now_ms)
{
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

// ---------- 啟動 ----------

static volatile unsigned s_drops;    // 開機以來電腦端中斷幾次，查連線穩不穩用

unsigned usb_hid_drops(void) { return s_drops; }

// 拔線、電腦重開或睡眠時，電腦端的按鍵狀態不明，接回來先全部放開
void tud_mount_cb(void)
{
    s_pending_release = true;
    ESP_LOGI(TAG, "電腦已接上（%s）", tud_speed_get() == TUSB_SPEED_HIGH ? "高速" : "全速");
}

void tud_umount_cb(void)
{
    s_pending_release = true;
    ESP_LOGW(TAG, "電腦已中斷");
}

void tud_suspend_cb(bool remote_wakeup_en)
{
    s_pending_release = true;
    s_drops++;
    ESP_LOGI(TAG, "電腦睡眠、關機或重設連線（第 %u 次，訊框 %lu，%s USB 喚醒）", s_drops,
             (unsigned long)(DWC2_REG(0)->dsts >> 11 & 0x7ff), remote_wakeup_en ? "可以" : "不允許");
}

static void usb_task(void *arg)
{
    // 在這裡初始化，USB 中斷才會落在同一顆核心
    tusb_rhport_init_t cfg = { .role = TUSB_ROLE_DEVICE, .speed = TUSB_SPEED_HIGH };
    if (!tusb_init(0, &cfg)) {
        ESP_LOGE(TAG, "TinyUSB 初始化失敗");
        vTaskDelete(NULL);
        return;
    }
    s_started = true;
    for (;;) tud_task();
}

static void service_task(void *arg)
{
    for (;;) {
        if (s_started) {
            usb_hid_service(hid_now_ms());
            xinput_service(xTaskGetTickCount() * portTICK_PERIOD_MS);
        }
        vTaskDelay(pdMS_TO_TICKS(10));
    }
}

esp_err_t usb_hid_start(void)
{
    usb_hid_init();
    if (!s_hid_mtx) return ESP_ERR_NO_MEM;
    uint8_t mac[6] = { 0 };
    esp_read_mac(mac, ESP_MAC_WIFI_STA);
    snprintf(s_serial, sizeof(s_serial), "%02X%02X%02X%02X%02X%02X", mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]);

    static usb_phy_handle_t phy;
    usb_phy_config_t pc = { .controller = USB_PHY_CTRL_OTG, .target = USB_PHY_TARGET_UTMI, .otg_mode = USB_OTG_MODE_DEVICE };
    esp_err_t r = usb_new_phy(&pc, &phy);
    if (r != ESP_OK) return r;
    // 終端電阻用最低的 40 歐姆。預設 45 時，WD19TB 的集線器偶爾把訊號誤判成拔線：
    // 壞的時候約每秒重連一次，且都停在同幾個 SOF 號碼（970、820）；交替實測只有 40 完全不斷，次一段就不行
    USB_UTMI.fc_00.adj_res_hs = 0;
    // 優先權高於副屏解碼（19）：平常幾乎不佔時間，但要即時回應電腦
    if (xTaskCreatePinnedToCore(usb_task, "usbd", 4096, NULL, 20, NULL, 0) != pdPASS) return ESP_ERR_NO_MEM;
    if (xTaskCreatePinnedToCore(service_task, "hid_svc", 3072, NULL, 6, NULL, 0) != pdPASS) return ESP_ERR_NO_MEM;
    return ESP_OK;
}