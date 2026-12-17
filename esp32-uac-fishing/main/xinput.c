// Xbox 360 有線手把（XInput）的 TinyUSB 自訂類別驅動
#include "xinput.h"

#include <string.h>
#include "tusb.h"
#include "device/usbd_pvt.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "usb_descriptors.h"

#define XINPUT_WATCHDOG_MS 400

typedef struct __attribute__((packed)) {
    uint8_t type;      // 0x00
    uint8_t len;       // 0x14
    uint16_t buttons;
    uint8_t lt;
    uint8_t rt;
    int16_t lx;
    int16_t ly;
    int16_t rx;
    int16_t ry;
    uint8_t reserved[6];
} xinput_report_t;

static uint8_t s_ep_in = 0, s_ep_out = 0;
static CFG_TUSB_MEM_ALIGN uint8_t s_out_buf[32];
static CFG_TUSB_MEM_ALIGN xinput_report_t s_tx;
static xinput_report_t s_state = {.type = 0x00, .len = 0x14};
static volatile bool s_dirty = false;
static volatile uint32_t s_last_set_ms = 0;
static portMUX_TYPE s_mux = portMUX_INITIALIZER_UNLOCKED;

static uint32_t ms_now(void) { return (uint32_t)(xTaskGetTickCount() * portTICK_PERIOD_MS); }

static bool is_neutral(const xinput_report_t *r)
{
    return r->buttons == 0 && r->lt == 0 && r->rt == 0 && r->lx == 0 && r->ly == 0 && r->rx == 0 && r->ry == 0;
}

void xinput_set(uint16_t buttons, int16_t lx, int16_t ly, int16_t rx, int16_t ry, uint8_t lt, uint8_t rt)
{
    portENTER_CRITICAL(&s_mux);
    s_state.buttons = buttons;
    s_state.lx = lx;
    s_state.ly = ly;
    s_state.rx = rx;
    s_state.ry = ry;
    s_state.lt = lt;
    s_state.rt = rt;
    s_dirty = true;
    s_last_set_ms = ms_now();
    portEXIT_CRITICAL(&s_mux);
}

void xinput_neutral(void)
{
    xinput_set(0, 0, 0, 0, 0, 0, 0);
}

bool xinput_ready(void)
{
    return tud_mounted() && s_ep_in != 0;
}

void xinput_service(uint32_t now_ms)
{
    if (!xinput_ready()) return;
    bool expire = false;
    portENTER_CRITICAL(&s_mux);
    if (!is_neutral(&s_state) && (now_ms - s_last_set_ms) > XINPUT_WATCHDOG_MS) {
        expire = true;
    }
    portEXIT_CRITICAL(&s_mux);
    if (expire) xinput_neutral();
    if (!s_dirty) return;
    if (!usbd_edpt_claim(0, s_ep_in)) return;
    portENTER_CRITICAL(&s_mux);
    s_tx = s_state;
    s_dirty = false;
    portEXIT_CRITICAL(&s_mux);
    if (!usbd_edpt_xfer(0, s_ep_in, (uint8_t *)&s_tx, sizeof(s_tx), false)) {
        usbd_edpt_release(0, s_ep_in);
        s_dirty = true;
    }
}

//--------------------------------------------------------------------+
// 類別驅動
//--------------------------------------------------------------------+
static void xi_init(void) {}
static bool xi_deinit(void) { return true; }
static void xi_reset(uint8_t rhport)
{
    (void)rhport;
    s_ep_in = s_ep_out = 0;
}

static uint16_t xi_open(uint8_t rhport, tusb_desc_interface_t const *itf, uint16_t max_len)
{
    if (itf->bInterfaceClass != 0xFF || itf->bInterfaceSubClass != 0x5D || itf->bInterfaceProtocol != 0x01) {
        return 0;
    }
    uint8_t const *p = (uint8_t const *)itf;
    uint8_t const *end = p + max_len;
    uint16_t len = tu_desc_len(p);
    p = tu_desc_next(p);
    int found = 0;
    while (p < end && found < itf->bNumEndpoints) {
        if (tu_desc_type(p) == TUSB_DESC_INTERFACE) break;
        if (tu_desc_type(p) == TUSB_DESC_ENDPOINT) {
            tusb_desc_endpoint_t const *ep = (tusb_desc_endpoint_t const *)p;
            TU_ASSERT(usbd_edpt_open(rhport, ep), 0);
            if (tu_edpt_dir(ep->bEndpointAddress) == TUSB_DIR_IN) {
                s_ep_in = ep->bEndpointAddress;
            } else {
                s_ep_out = ep->bEndpointAddress;
            }
            found++;
        }
        len += tu_desc_len(p);
        p = tu_desc_next(p);
    }
    if (s_ep_out) {
        usbd_edpt_xfer(rhport, s_ep_out, s_out_buf, sizeof(s_out_buf), false);
    }
    s_dirty = true;  // 一接上就送一次中立狀態
    return len;
}

static bool xi_control(uint8_t rhport, uint8_t stage, tusb_control_request_t const *req)
{
    (void)rhport;
    (void)stage;
    (void)req;
    // Windows 驅動會詢問序號等廠商請求，沒有回應也能正常運作
    return false;
}

static bool xi_xfer(uint8_t rhport, uint8_t ep_addr, xfer_result_t result, uint32_t n)
{
    (void)result;
    (void)n;
    if (ep_addr == s_ep_out) {
        // 震動、燈號指令：不處理，繼續收
        usbd_edpt_xfer(rhport, s_ep_out, s_out_buf, sizeof(s_out_buf), false);
    }
    return true;
}

static usbd_class_driver_t const s_xinput_driver = {
    .name = "XINPUT",
    .init = xi_init,
    .deinit = xi_deinit,
    .reset = xi_reset,
    .open = xi_open,
    .control_xfer_cb = xi_control,
    .xfer_cb = xi_xfer,
    .xfer_isr = NULL,
    .sof = NULL,
};

usbd_class_driver_t const *usbd_app_driver_get_cb(uint8_t *driver_count)
{
    *driver_count = 1;
    return &s_xinput_driver;
}
