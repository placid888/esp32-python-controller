#include "usb_link.h"

#include "tusb.h"
#include "usb_itf.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "esp_timer.h"

#define TIMEOUT_US 4000000
#define REQ_MS_OS_20 1
#define REQ_OPEN     2                           // wValue＝號碼，wIndex 1 開、0 關

static TaskHandle_t s_rx;
static volatile bool s_open;
static volatile uint16_t s_nonce;
static volatile uint32_t s_gen;                  // 每次開或關加一
static uint32_t s_seen;

// ---------- 讓 Windows 自動用 WinUSB（副屏）與 Xbox 手把驅動 ----------

#define MS_LINK_LEN 0xA0
#define MS_XPAD_LEN 0x1C
#define MS_LEN (0x0A + 0x08 + MS_LINK_LEN + MS_XPAD_LEN)
#define BOS_LEN (TUD_BOS_DESC_LEN + TUD_BOS_MICROSOFT_OS_DESC_LEN)
#define C(c) c, 0

static const uint8_t desc_ms[] = {
    U16_TO_U8S_LE(0x000A), U16_TO_U8S_LE(MS_OS_20_SET_HEADER_DESCRIPTOR), U32_TO_U8S_LE(0x06030000), U16_TO_U8S_LE(MS_LEN),
    U16_TO_U8S_LE(0x0008), U16_TO_U8S_LE(MS_OS_20_SUBSET_HEADER_CONFIGURATION), 0, 0, U16_TO_U8S_LE(MS_LEN - 0x0A),
    U16_TO_U8S_LE(0x0008), U16_TO_U8S_LE(MS_OS_20_SUBSET_HEADER_FUNCTION), ITF_LINK, 0, U16_TO_U8S_LE(MS_LINK_LEN),
    U16_TO_U8S_LE(0x0014), U16_TO_U8S_LE(MS_OS_20_FEATURE_COMPATBLE_ID), 'W', 'I', 'N', 'U', 'S', 'B', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    U16_TO_U8S_LE(MS_LINK_LEN - 0x08 - 0x14), U16_TO_U8S_LE(MS_OS_20_FEATURE_REG_PROPERTY),
    U16_TO_U8S_LE(0x0007), U16_TO_U8S_LE(0x002A),
    C('D'), C('e'), C('v'), C('i'), C('c'), C('e'), C('I'), C('n'), C('t'), C('e'), C('r'), C('f'), C('a'), C('c'), C('e'),
    C('G'), C('U'), C('I'), C('D'), C('s'), 0, 0,
    U16_TO_U8S_LE(0x0050),
    // {6B3A5F0E-2C41-4D8A-9E57-53333153435E}，主控台用它找板子
    C('{'), C('6'), C('B'), C('3'), C('A'), C('5'), C('F'), C('0'), C('E'), C('-'), C('2'), C('C'), C('4'), C('1'), C('-'),
    C('4'), C('D'), C('8'), C('A'), C('-'), C('9'), C('E'), C('5'), C('7'), C('-'),
    C('5'), C('3'), C('3'), C('3'), C('3'), C('1'), C('5'), C('3'), C('4'), C('3'), C('5'), C('E'), C('}'), 0, 0, 0, 0,
    U16_TO_U8S_LE(0x0008), U16_TO_U8S_LE(MS_OS_20_SUBSET_HEADER_FUNCTION), ITF_XPAD, 0, U16_TO_U8S_LE(MS_XPAD_LEN),
    U16_TO_U8S_LE(0x0014), U16_TO_U8S_LE(MS_OS_20_FEATURE_COMPATBLE_ID), 'X', 'U', 'S', 'B', '1', '0', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
};
_Static_assert(sizeof(desc_ms) == MS_LEN, "MS OS 2.0 長度不對");

static const uint8_t desc_bos[] = {
    TUD_BOS_DESCRIPTOR(BOS_LEN, 1),
    TUD_BOS_MS_OS_20_DESCRIPTOR(MS_LEN, REQ_MS_OS_20),
};

uint8_t const *tud_descriptor_bos_cb(void) { return desc_bos; }

bool tud_vendor_control_xfer_cb(uint8_t rhport, uint8_t stage, tusb_control_request_t const *r)
{
    if (stage != CONTROL_STAGE_SETUP) return true;
    if (r->bmRequestType_bit.type != TUSB_REQ_TYPE_VENDOR) return false;
    if (r->bRequest == REQ_MS_OS_20 && r->wIndex == 7) return tud_control_xfer(rhport, r, (void *)desc_ms, MS_LEN);
    if (r->bRequest == REQ_OPEN && r->wLength == 0) {
        s_nonce = r->wValue;
        s_open = r->wIndex & 1;
        s_gen++;
        if (s_rx) xTaskNotifyGive(s_rx);
        return tud_control_status(rhport, r);
    }
    return false;
}

void tud_vendor_rx_cb(uint8_t idx, const uint8_t *buffer, uint16_t bufsize)
{
    if (s_rx) xTaskNotifyGive(s_rx);
}

// ---------- 收送 ----------

bool usb_link_alive(void) { return tud_ready() && s_open && s_gen == s_seen; }

void usb_link_wait_open(uint32_t *nonce)
{
    s_rx = xTaskGetCurrentTaskHandle();
    while (!s_open || s_gen == s_seen) ulTaskNotifyTake(pdTRUE, pdMS_TO_TICKS(200));
    s_seen = s_gen;
    *nonce = s_nonce;
    // 上一次連線留下的都丟掉；主控台收到號碼前不會送資料
    tud_vendor_read_flush();
    tud_vendor_write_clear();
}

bool usb_link_recv(void *p, size_t n)
{
    uint8_t *b = p;
    int64_t last = esp_timer_get_time();
    while (n) {
        uint32_t r = tud_vendor_read(b, n > 0x8000 ? 0x8000 : n);
        if (r) {
            b += r;
            n -= r;
            last = esp_timer_get_time();
            continue;
        }
        if (!usb_link_alive() || esp_timer_get_time() - last > TIMEOUT_US) return false;
        ulTaskNotifyTake(pdTRUE, pdMS_TO_TICKS(20));
    }
    return usb_link_alive();
}

bool usb_link_send(const void *p, size_t n)
{
    if (!usb_link_alive() || tud_vendor_write_available() < n) return false;
    tud_vendor_write(p, n);
    tud_vendor_write_flush();
    return true;
}
