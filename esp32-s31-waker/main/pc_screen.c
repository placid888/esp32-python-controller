#include "pc_screen.h"

#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/semphr.h"
#include "driver/jpeg_decode.h"
#include "esp_async_memcpy.h"
#include "esp_attr.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "lwip/sockets.h"
#include "lwip/tcp.h"

#define MAX_JPEG (768 * 1024)
#define TIMEOUT_S 4
#define RGB_BYTES (1024 * 608 * 3)          // 解碼器以整個 MCU 為單位寫入，多留 8 行

static const char *TAG = "pc-screen";

typedef struct { char magic[4]; uint32_t len, seq, flags; } frame_head_t;
typedef struct { char magic[4]; uint32_t seq; } frame_ack_t;

static jpeg_decoder_handle_t s_dec;
static uint8_t *s_buf;               // 收到的 JPEG
static SemaphoreHandle_t s_lock;     // 保護 s_last、s_busy、s_unread
static SemaphoreHandle_t s_mem;      // 解碼與抖色輪流用外接記憶體：同時跑頻寬不夠，面板會 underrun（閃動）
static SemaphoreHandle_t s_taken;    // 顯示端取走一格時給
static int s_last = -1, s_busy = -1; // 最新解好的、正在抖色的是哪一塊
static bool s_unread;
static volatile bool s_active, s_idle;
static volatile uint32_t s_count;
static void (*s_notify)(void);
static uint32_t s_shown, s_dec_us, s_dit_us;   // 這次連線解了幾格、共花多久

// ---------- 抖色：面板只有 RGB565，直接截掉低位元會讓漸層出現色帶 ----------
// 先解成 24 位元，再依 4×4 Bayer 表進位，平均起來就接近原本的顏色

#define DW 1024
#define DH 600
static uint8_t *s_rgb[3];                    // 24 位元解碼結果，記憶體順序 B G R：解碼中、最新、抖色中
static const uint8_t *s_dit_in;

// CPU 直接讀寫外接記憶體每格要 150 ms 以上，所以用 DMA 分條搬進內部記憶體處理；
// 兩顆核心各做半張，各有自己的 DMA 與緩衝，搬下一條的同時計算這一條
#define STRIP 4
typedef struct {
    async_memcpy_handle_t dma;
    SemaphoreHandle_t rd, wr;
    uint8_t *in[2];
    uint16_t *out[2];
    bool ok;
} lane_t;
static lane_t s_lane[2];
static TaskHandle_t s_helper;
static SemaphoreHandle_t s_half_done;
static uint16_t *s_dit_out;

// 內部記憶體裡的一條。一次算 4 個像素（3 個字組：B0G0R0B1 G1R1B2G2 R2B3G3R3）：
// 紅藍 (v - v/32 + 0~7)/8、綠 (v - v/64 + 0~3)/4，最大剛好 255 不會進位到隔壁，純黑純白也不變
static void IRAM_ATTR __attribute__((optimize("O3"))) dither_strip(uint16_t *out, const uint8_t *rgb)
{
    static const DRAM_ATTR uint8_t BAYER[4][4] = { { 0, 8, 2, 10 }, { 12, 4, 14, 6 }, { 3, 11, 1, 9 }, { 15, 7, 13, 5 } };
    const uint32_t *in = (const uint32_t *)rgb;
    uint32_t *o = (uint32_t *)out;
    for (int y = 0; y < STRIP; y++) {
        const uint8_t *m = BAYER[y & 3];
        uint32_t t5[4], t6[4];
        for (int i = 0; i < 4; i++) {
            t5[i] = m[i] >> 1;
            t6[i] = m[i] >> 2;
        }
        const uint32_t ta = t5[0] | t6[0] << 8 | t5[0] << 16 | t5[1] << 24;
        const uint32_t tb = t6[1] | t5[1] << 8 | t5[2] << 16 | t6[2] << 24;
        const uint32_t tc = t5[2] | t5[3] << 8 | t6[3] << 16 | t5[3] << 24;
        for (const uint32_t *end = in + DW * 3 / 4; in < end; in += 3, o += 2) {
            uint32_t a = in[0], b = in[1], c = in[2];
            a = a - ((a >> 5 & 0x07070007) | (a >> 6 & 0x00000300)) + ta;
            b = b - ((b >> 5 & 0x00070700) | (b >> 6 & 0x03000003)) + tb;
            c = c - ((c >> 5 & 0x07000707) | (c >> 6 & 0x00030000)) + tc;
            uint32_t p0 = (a >> 3 & 0x1F) | (a >> 5 & 0x7E0) | (a >> 8 & 0xF800);
            uint32_t p1 = a >> 27 | (b << 3 & 0x7E0) | (b & 0xF800);
            uint32_t p2 = (b >> 19 & 0x1F) | (b >> 21 & 0x7E0) | (c << 8 & 0xF800);
            uint32_t p3 = (c >> 11 & 0x1F) | (c >> 13 & 0x7E0) | (c >> 16 & 0xF800);
            o[0] = p0 | p1 << 16;
            o[1] = p2 | p3 << 16;
        }
    }
}

static bool IRAM_ATTR dma_done(async_memcpy_handle_t h, async_memcpy_event_t *e, void *sem)
{
    BaseType_t hp = pdFALSE;
    xSemaphoreGiveFromISR((SemaphoreHandle_t)sem, &hp);
    return hp == pdTRUE;
}

#define IN_BYTES (STRIP * DW * 3)
#define OUT_BYTES (STRIP * DW * 2)

static bool dither_half(lane_t *n, uint16_t *out, int y0, int y1)
{
    bool ok = esp_async_memcpy(n->dma, n->in[0], (void *)(s_dit_in + y0 * DW * 3), IN_BYTES, dma_done, n->rd) == ESP_OK;
    int k = 0, writing = 0;
    for (int y = y0; ok && y < y1; y += STRIP, k ^= 1) {
        ok = xSemaphoreTake(n->rd, pdMS_TO_TICKS(100)) == pdTRUE;
        if (ok && y + STRIP < y1)
            ok = esp_async_memcpy(n->dma, n->in[k ^ 1], (void *)(s_dit_in + (y + STRIP) * DW * 3), IN_BYTES, dma_done, n->rd) == ESP_OK;
        // 同一塊輸出緩衝要等上次寫完才能再用
        if (ok && writing == 2) {
            ok = xSemaphoreTake(n->wr, pdMS_TO_TICKS(100)) == pdTRUE;
            writing--;
        }
        if (!ok) break;
        dither_strip(n->out[k], n->in[k]);
        ok = esp_async_memcpy(n->dma, out + y * DW, n->out[k], OUT_BYTES, dma_done, n->wr) == ESP_OK;
        if (ok) writing++;
    }
    while (writing--) ok &= xSemaphoreTake(n->wr, pdMS_TO_TICKS(100)) == pdTRUE;
    return ok;
}

static bool lane_init(lane_t *n)
{
    async_memcpy_config_t c = ASYNC_MEMCPY_DEFAULT_CONFIG();
    c.dma_burst_size = 64;
    if (esp_async_memcpy_install_gdma_axi(&c, &n->dma) != ESP_OK) return false;
    n->rd = xSemaphoreCreateBinary();
    n->wr = xSemaphoreCreateCounting(2, 0);
    for (int i = 0; i < 2; i++) {
        n->in[i] = heap_caps_aligned_alloc(64, IN_BYTES, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
        n->out[i] = heap_caps_aligned_alloc(64, OUT_BYTES, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
        if (!n->in[i] || !n->out[i]) return false;
    }
    return n->rd && n->wr;
}

static void helper_task(void *arg)
{
    for (;;) {
        ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
        s_lane[1].ok = dither_half(&s_lane[1], s_dit_out, DH / 2, DH);
        xSemaphoreGive(s_half_done);
    }
}

static bool dither(uint16_t *out, const uint8_t *in)
{
    s_dit_in = in;
    s_dit_out = out;
    xTaskNotifyGive(s_helper);
    bool ok = dither_half(&s_lane[0], out, 0, DH / 2);
    xSemaphoreTake(s_half_done, portMAX_DELAY);
    return ok && s_lane[1].ok;
}

static bool recv_all(int fd, void *p, size_t n)
{
    uint8_t *b = p;
    while (n) {
        int r = recv(fd, b, n, 0);
        if (r <= 0) return false;
        b += r;
        n -= r;
    }
    return true;
}

static bool valid_jpeg(const uint8_t *p, size_t n)
{
    jpeg_decode_picture_info_t i;
    return jpeg_decoder_get_info(p, n, &i) == ESP_OK && i.width == 1024 && i.height == 600;
}

static bool decode(size_t len, uint8_t *out)
{
    const jpeg_decode_cfg_t dc = {
        .output_format = JPEG_DECODE_OUT_FORMAT_RGB888,
        .rgb_order = JPEG_DEC_RGB_ELEMENT_ORDER_BGR,
        .conv_std = JPEG_YUV_RGB_CONV_STD_BT601,      // 以 16~235 範圍還原，主控台照這個範圍壓縮
    };
    uint32_t n = 0;
    xSemaphoreTake(s_mem, portMAX_DELAY);
    int64_t t = esp_timer_get_time();
    esp_err_t r = jpeg_decoder_process(s_dec, &dc, s_buf, len, out, RGB_BYTES, &n);
    s_dec_us += esp_timer_get_time() - t;
    xSemaphoreGive(s_mem);
    if (r != ESP_OK) ESP_LOGW(TAG, "解碼失敗：%s", esp_err_to_name(r));
    return r == ESP_OK;
}

// 解好的一格交給顯示端；上一格還沒被取走就等一下，送的一方才不會跑太快（螢幕保護時沒人取，最多等 100 ms）
static void publish(int w)
{
    xSemaphoreTake(s_taken, 0);
    xSemaphoreTake(s_lock, portMAX_DELAY);
    bool wait = s_unread;
    xSemaphoreGive(s_lock);
    if (wait) xSemaphoreTake(s_taken, pdMS_TO_TICKS(100));
    xSemaphoreTake(s_lock, portMAX_DELAY);
    s_last = w;
    s_unread = true;
    xSemaphoreGive(s_lock);
    s_count++;
    s_active = true;
    s_notify();
}

static int free_rgb(void)
{
    int w = 0;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    while (w == s_last || w == s_busy) w++;
    xSemaphoreGive(s_lock);
    return w;
}

static void serve(int fd)
{
    struct timeval tv = { .tv_sec = TIMEOUT_S };
    int yes = 1;
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
    setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
    setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &yes, sizeof(yes));
    frame_head_t h;
    uint32_t got = 0;
    int64_t rx_us = 0, t0 = esp_timer_get_time();
    s_shown = s_dec_us = s_dit_us = 0;
    while (recv_all(fd, &h, sizeof(h))) {
        if (memcmp(h.magic, "S31F", 4) != 0 || h.len > MAX_JPEG) {
            ESP_LOGW(TAG, "收到格式不對的資料，中斷連線");
            return;
        }
        s_idle = h.flags & 1;
        if (h.len == 0) {
            s_notify();
            continue;
        }
        int64_t t = esp_timer_get_time();
        if (!recv_all(fd, s_buf, h.len)) return;
        rx_us += esp_timer_get_time() - t;
        if (++got % 300 == 0) {
            int64_t all = esp_timer_get_time() - t0;
            ESP_LOGI(TAG, "300 格 %lld ms，每格接收 %lld ms，顯示 %lu 格，每格解碼 %lu ms、抖色 %lu ms", all / 1000, rx_us / 300000,
                     (unsigned long)s_shown, (unsigned long)(s_dec_us / 300000),
                     (unsigned long)(s_shown ? s_dit_us / s_shown / 1000 : 0));
            rx_us = 0;
            s_shown = s_dec_us = s_dit_us = 0;
            t0 = esp_timer_get_time();
        }
        if (!valid_jpeg(s_buf, h.len)) {
            ESP_LOGW(TAG, "不是 1024×600 的 JPEG，中斷連線");
            return;
        }
        int w = free_rgb();
        if (decode(h.len, s_rgb[w])) publish(w);
        frame_ack_t a = { .magic = { 'S', '3', '1', 'A' }, .seq = h.seq };
        if (send(fd, &a, sizeof(a), 0) != sizeof(a)) return;
    }
}

static void net_task(void *arg)
{
    int ls = socket(AF_INET, SOCK_STREAM, 0);
    int yes = 1;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, &yes, sizeof(yes));
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons(PC_SCREEN_PORT), .sin_addr.s_addr = htonl(INADDR_ANY) };
    if (bind(ls, (struct sockaddr *)&a, sizeof(a)) != 0 || listen(ls, 1) != 0) {
        ESP_LOGE(TAG, "TCP %d 無法使用", PC_SCREEN_PORT);
        close(ls);
        vTaskDelete(NULL);
        return;
    }
    for (;;) {
        int fd = accept(ls, NULL, NULL);
        if (fd < 0) {
            vTaskDelay(pdMS_TO_TICKS(200));
            continue;
        }
        ESP_LOGI(TAG, "電腦副屏已連線，內部記憶體剩 %u KB", (unsigned)(heap_caps_get_free_size(MALLOC_CAP_INTERNAL) / 1024));
        s_idle = false;
        serve(fd);
        close(fd);
        s_active = false;
        s_notify();
        ESP_LOGI(TAG, "電腦副屏已中斷");
    }
}

esp_err_t pc_screen_start(void (*notify)(void))
{
    s_notify = notify;
    s_lock = xSemaphoreCreateMutex();
    s_mem = xSemaphoreCreateMutex();
    s_taken = xSemaphoreCreateBinary();
    s_half_done = xSemaphoreCreateBinary();
    if (!s_lock || !s_mem || !s_taken || !s_half_done || !lane_init(&s_lane[0]) || !lane_init(&s_lane[1])) return ESP_ERR_NO_MEM;
    size_t got = 0;
    jpeg_decode_memory_alloc_cfg_t mc = { .buffer_direction = JPEG_DEC_ALLOC_INPUT_BUFFER };
    s_buf = jpeg_alloc_decoder_mem(MAX_JPEG, &mc, &got);
    if (!s_buf || got < MAX_JPEG) return ESP_ERR_NO_MEM;
    mc.buffer_direction = JPEG_DEC_ALLOC_OUTPUT_BUFFER;
    for (int i = 0; i < 3; i++) {
        s_rgb[i] = jpeg_alloc_decoder_mem(RGB_BYTES, &mc, &got);
        if (!s_rgb[i] || got < RGB_BYTES) return ESP_ERR_NO_MEM;
    }
    if (xTaskCreatePinnedToCore(helper_task, "dither", 3072, NULL, 4, &s_helper, 0) != pdPASS) return ESP_ERR_NO_MEM;
    jpeg_decode_engine_cfg_t ec = { .timeout_ms = 200 };
    esp_err_t r = jpeg_new_decoder_engine(&ec, &s_dec);
    if (r != ESP_OK) return r;
    return xTaskCreatePinnedToCore(net_task, "pc_screen", 6144, NULL, 5, NULL, 0) == pdPASS ? ESP_OK : ESP_ERR_NO_MEM;
}

bool pc_screen_active(void) { return s_active; }
bool pc_screen_idle(void) { return s_idle; }
uint32_t pc_screen_seq(void) { return s_count; }

bool pc_screen_decode(uint16_t *out)
{
    xSemaphoreTake(s_lock, portMAX_DELAY);
    int r = s_busy = s_last;
    s_unread = false;
    xSemaphoreGive(s_lock);
    if (r < 0) return false;
    xSemaphoreGive(s_taken);
    xSemaphoreTake(s_mem, portMAX_DELAY);
    int64_t t = esp_timer_get_time();
    bool ok = dither(out, s_rgb[r]);
    s_dit_us += esp_timer_get_time() - t;
    xSemaphoreGive(s_mem);
    s_shown++;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    s_busy = -1;
    xSemaphoreGive(s_lock);
    if (!ok) ESP_LOGW(TAG, "抖色失敗");
    return ok;
}
