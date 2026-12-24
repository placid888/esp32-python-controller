#include "usb_audio.h"

#include <math.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "pc_audio.h"
#include "device/dcd.h"
#include "portable/synopsys/dwc2/dwc2_common.h"

#define RATE 48000
#define WINDOW (RATE / 50)            // 20 ms
#define FULL 23170.0f                 // 最大音量正弦波的均方根，算 1000
#define DB_MIN (-50)

static const char *TAG = "usb_audio";
static volatile bool s_stream;
static volatile uint16_t s_level, s_peak, s_threshold = 60;
static volatile unsigned s_hits;
static bool s_mute[2];
static int16_t s_db256[2] = { -20 * 256, 0 };    // 主音量、聲道音量；一開始先小聲

// ---------- 高速模式的收包時機 ----------
// 每 8 個微框才有一包，奇偶固定；TinyUSB 卻一律預備「下一個」微框（剛好相反），第二包起就再也收不到。
// 這裡記住收得到的那一邊；串流中一段時間沒資料，就換另一邊。

static portMUX_TYPE s_mux = portMUX_INITIALIZER_UNLOCKED;
static bool s_odd;

bool __real_usbd_edpt_xfer_fifo(uint8_t rhport, uint8_t ep, tu_fifo_t *ff, uint16_t n, bool isr);

static void IRAM_ATTR set_parity(void)
{
    dwc2_dep_t *d = &DWC2_REG(0)->epout[EP_AUDIO];
    dwc2_depctl_t c = { .value = d->ctl };
    if (!c.enable) return;            // 沒在等資料就不能動它
    c.enable = 0;                     // 寫 1 會重新啟用；剛好收完一包時不能又把它打開
    if (s_odd) c.set_data1_iso_odd = 1;
    else c.set_data0_iso_even = 1;
    d->ctl = c.value;
}

bool IRAM_ATTR __wrap_usbd_edpt_xfer_fifo(uint8_t rhport, uint8_t ep, tu_fifo_t *ff, uint16_t n, bool isr)
{
    bool ok = __real_usbd_edpt_xfer_fifo(rhport, ep, ff, n, isr);
    if (ok && ep == EP_AUDIO && tud_speed_get() == TUSB_SPEED_HIGH) {
        portENTER_CRITICAL_SAFE(&s_mux);
        set_parity();
        portEXIT_CRITICAL_SAFE(&s_mux);
    }
    return ok;
}

static void flip_parity(void)
{
    portENTER_CRITICAL(&s_mux);
    s_odd = !s_odd;
    if (s_stream && tud_speed_get() == TUSB_SPEED_HIGH) set_parity();
    portEXIT_CRITICAL(&s_mux);
}

// ---------- 音量 ----------

bool usb_audio_streaming(void) { return s_stream; }
uint16_t usb_audio_level(void) { return s_level; }
uint16_t usb_audio_peak(void) { return s_peak; }
unsigned usb_audio_hits(void) { return s_hits; }
void usb_audio_reset_hits(void) { s_hits = 0; }
void usb_audio_set_threshold(uint16_t v) { s_threshold = v; }

// 編解碼器的音量 0~100，每格 0.5 dB
static int volume(void)
{
    if (s_mute[0] || s_mute[1]) return 0;
    int v = 100 + (s_db256[0] + s_db256[1]) / 128;
    return v < 0 ? 0 : v > 100 ? 100 : v;
}

static void window_done(float rms)
{
    float n = rms / FULL * 1000;
    uint16_t v = n > 1000 ? 1000 : n;
    s_level = v;
    s_peak = v > s_peak ? v : s_peak > 6 ? s_peak - 6 : 0;
    s_hits = v >= s_threshold ? s_hits + 1 : 0;
}

static void audio_task(void *arg)
{
    static int16_t buf[256];
    uint64_t sum = 0;
    int n = 0;
    int64_t last = 0, flip = 0;
    bool open = false;
    for (;;) {
        int got = tud_inited() ? tud_audio_read(buf, sizeof(buf)) / 2 : 0;
        int64_t now = esp_timer_get_time();
        if (got || !s_stream) flip = now;
        else if (now - flip > 20000) {
            flip = now;
            flip_parity();
        }
        if (got) {
            last = now;
            open = true;
            pc_audio_push(buf, got, volume());
            for (int i = 0; i < got; i++) {
                sum += (int32_t)buf[i] * buf[i];
                if (++n == WINDOW) {
                    window_done(sqrtf((float)sum / WINDOW));
                    sum = n = 0;
                }
            }
            if (got == sizeof(buf) / 2) continue;
        } else if (open && now - last > 100000) {
            open = false;
            sum = n = 0;
            s_level = s_peak = s_hits = 0;
            pc_audio_push_end();
        }
        vTaskDelay(pdMS_TO_TICKS(4));
    }
}

esp_err_t usb_audio_start(void)
{
    // 每 4 ms 只做一點點事；要比副屏收圖優先，聲音才不會斷
    return xTaskCreatePinnedToCore(audio_task, "usb_audio", 3072, NULL, 18, NULL, 0) == pdPASS ? ESP_OK : ESP_ERR_NO_MEM;
}

// ---------- 電腦的控制要求 ----------

// TinyUSB 停止播放時不會關掉聲音端點，它會一直停在「等資料」，連匯流排重設也不清掉。
// 重新設定一次就會先停用；下次開始播放時 TinyUSB 會自己再預備
static void close_ep(uint8_t rhport)
{
    static const tusb_desc_endpoint_t ep = {
        .bLength = sizeof(ep), .bDescriptorType = TUSB_DESC_ENDPOINT, .bEndpointAddress = EP_AUDIO,
        .bmAttributes = { .xfer = TUSB_XFER_ISOCHRONOUS, .sync = 2 }, .wMaxPacketSize = USB_AUDIO_EP_SZ, .bInterval = 1,
    };
    if (DWC2_REG(0)->epout[EP_AUDIO].ctl & EPCTL_EPENA) dcd_edpt_iso_activate(rhport, &ep);
}

bool tud_audio_set_itf_cb(uint8_t rhport, tusb_control_request_t const *r)
{
    if (tu_u16_low(r->wIndex) == ITF_AS) {
        s_stream = tu_u16_low(r->wValue) != 0;
        if (!s_stream) close_ep(rhport);
        ESP_LOGI(TAG, "電腦%s", s_stream ? "開始送聲音" : "停止送聲音");
    }
    return true;
}

bool tud_audio_set_itf_close_ep_cb(uint8_t rhport, tusb_control_request_t const *r)
{
    if (tu_u16_low(r->wIndex) == ITF_AS) s_stream = false;
    return true;
}

bool tud_audio_get_req_entity_cb(uint8_t rhport, tusb_control_request_t const *p)
{
    audio_control_request_t const *r = (audio_control_request_t const *)p;
    bool cur = r->bRequest == AUDIO20_CS_REQ_CUR, range = r->bRequest == AUDIO20_CS_REQ_RANGE;
#define REPLY(type, ...) do { type v = __VA_ARGS__; return tud_audio_buffer_and_schedule_control_xfer(rhport, p, &v, sizeof(v)); } while (0)
    if (r->bEntityID == UAC_CLOCK) {
        if (r->bControlSelector == AUDIO20_CS_CTRL_SAM_FREQ) {
            if (cur) REPLY(audio20_control_cur_4_t, { .bCur = RATE });
            if (range) REPLY(audio20_control_range_4_n_t(1), { .wNumSubRanges = 1, .subrange[0] = { RATE, RATE, 0 } });
        } else if (r->bControlSelector == AUDIO20_CS_CTRL_CLK_VALID && cur) {
            REPLY(audio20_control_cur_1_t, { .bCur = 1 });
        }
    } else if (r->bEntityID == UAC_FEATURE && r->bChannelNumber < 2) {
        if (r->bControlSelector == AUDIO20_FU_CTRL_MUTE && cur) {
            REPLY(audio20_control_cur_1_t, { .bCur = s_mute[r->bChannelNumber] });
        } else if (r->bControlSelector == AUDIO20_FU_CTRL_VOLUME) {
            if (cur) REPLY(audio20_control_cur_2_t, { .bCur = s_db256[r->bChannelNumber] });
            if (range) REPLY(audio20_control_range_2_n_t(1), { .wNumSubRanges = 1, .subrange[0] = { DB_MIN * 256, 0, 128 } });
        }
    }
#undef REPLY
    return false;
}

bool tud_audio_set_req_entity_cb(uint8_t rhport, tusb_control_request_t const *p, uint8_t *buf)
{
    audio_control_request_t const *r = (audio_control_request_t const *)p;
    if (r->bRequest != AUDIO20_CS_REQ_CUR) return false;
    if (r->bEntityID == UAC_FEATURE && r->bChannelNumber < 2) {
        if (r->bControlSelector == AUDIO20_FU_CTRL_MUTE) {
            s_mute[r->bChannelNumber] = buf[0] != 0;
            return true;
        }
        if (r->bControlSelector == AUDIO20_FU_CTRL_VOLUME) {
            s_db256[r->bChannelNumber] = (int16_t)(buf[0] | buf[1] << 8);
            return true;
        }
    }
    // 只有一種取樣率
    return r->bEntityID == UAC_CLOCK && r->bControlSelector == AUDIO20_CS_CTRL_SAM_FREQ;
}
