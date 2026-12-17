#include "pc_screen.h"

#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/semphr.h"
#include "freertos/queue.h"
#include "driver/jpeg_decode.h"
#include "esp_async_memcpy.h"
#include "esp_attr.h"
#include "esp_cpu.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "lwip/sockets.h"
#include "lwip/tcp.h"

#define MAX_JPEG (768 * 1024)
#define TIMEOUT_S 4

static const char *TAG = "pc-screen";

typedef struct { char magic[4]; uint32_t len, seq, flags; } frame_head_t;
typedef struct { char magic[4]; uint32_t seq; } frame_ack_t;

static jpeg_decoder_handle_t s_dec;
static uint8_t *s_buf[2];            // 一個收、一個是最新完整的 JPEG
static size_t s_len;                 // 最新一格的長度
static int s_last;
static bool s_sliced;                // 最新一格是分條的（畫質優先）
static bool s_unread;
static SemaphoreHandle_t s_lock;     // 保護上面幾項與解碼中的緩衝
static SemaphoreHandle_t s_taken;    // 顯示端解完一格時給
static volatile bool s_active, s_idle;
static volatile uint32_t s_count;
static void (*s_notify)(void);
static uint32_t s_shown, s_dec_us, s_dit_us;   // 這次連線解了幾格、共花多久

// ---------- 抖色：面板只有 RGB565，直接截掉低位元會讓漸層出現色帶 ----------
// 先解成 24 位元，再依 4×4 Bayer 表進位，平均起來就接近原本的顏色

#define DW 1024
#define DH 600
// 主控台把一格切成每 24 行一張小 JPEG，直接解進內部記憶體：解這一條的同時，另一顆核心
// 對上一條就地抖色，再用 DMA 寫上畫面。外接記憶體每格只寫一次畫面，面板才不會 underrun
#define SLICE 24
#define SLICES ((DH + SLICE - 1) / SLICE)
#define SLICE_BYTES (SLICE * DW * 3)
typedef struct { uint16_t *out; int k, rows; } job_t;
static uint8_t *s_slice[2];
static SemaphoreHandle_t s_free;             // 幾塊 s_slice 可以用
static SemaphoreHandle_t s_dma_done;
static QueueHandle_t s_jobs;
static async_memcpy_handle_t s_dma;
static volatile bool s_put_ok;

// 紅藍 ((v*249>>8) + 0~7)/8、綠 ((v*253>>8) + 0~3)/4：最大剛好 255，純黑純白不變
typedef struct {
    uint8_t t5[16], t6[16];              // 這一行的門檻，每 4 個像素重複
    uint8_t k[16];                       // dither_pie.S 用的常數
} dither_k_t;
static DRAM_ATTR dither_k_t s_k[4] __attribute__((aligned(16)));
static bool s_pie;                       // 開機比對過、結果一致才用向量版

void dither_row_pie(uint16_t *out, const uint8_t *in, const dither_k_t *k, int groups);

static void IRAM_ATTR dither_row_c(uint16_t *out, const uint8_t *in, const dither_k_t *k, int groups)
{
    for (int x = 0; x < groups * 16; x++, in += 3) {
        int b = (in[0] * 249 >> 8) + k->t5[x & 15], g = (in[1] * 253 >> 8) + k->t6[x & 15], rr = (in[2] * 249 >> 8) + k->t5[x & 15];
        out[x] = (rr & 0xF8) << 8 | (g & 0xFC) << 3 | b >> 3;
    }
}

static void dither_init(void)
{
    static const uint8_t BAYER[4][4] = { { 0, 8, 2, 10 }, { 12, 4, 14, 6 }, { 3, 11, 1, 9 }, { 15, 7, 13, 5 } };
    static const uint8_t K[6] = { 249, 253, 0xF8, 8, 0x1C, 32 };
    for (int y = 0; y < 4; y++) {
        for (int x = 0; x < 16; x++) {
            s_k[y].t5[x] = BAYER[y][x & 3] >> 1;
            s_k[y].t6[x] = BAYER[y][x & 3] >> 2;
        }
        memcpy(s_k[y].k, K, sizeof(K));
    }
    // 每個顏色的 256 種值都走過四行門檻
    uint8_t *in = s_slice[0];
    uint16_t *c = (uint16_t *)s_slice[1], *v = c + DW;
    bool same = true;
    uint32_t cc = 0, cv = 0;
    for (int y = 0; y < 4; y++) {
        for (int x = 0; x < DW * 3; x++) in[x] = x / 12 + (x % 3) * 85;
        uint32_t t = esp_cpu_get_cycle_count();
        dither_row_c(c, in, &s_k[y], DW / 16);
        cc = esp_cpu_get_cycle_count() - t;
        t = esp_cpu_get_cycle_count();
        dither_row_pie(v, in, &s_k[y], DW / 16);
        cv = esp_cpu_get_cycle_count() - t;
        if (memcmp(c, v, DW * 2) != 0) {
            same = false;
            for (int x = 0; x < 4; x++) ESP_LOGW(TAG, "抖色比對 行%d 點%d：%04x 應為 %04x", y, x, v[x], c[x]);
        }
    }
    s_pie = same;
    ESP_LOGI(TAG, "抖色向量版%s：每行 %lu 週期，一般版 %lu", same ? "可用" : "結果不符，停用", (unsigned long)cv, (unsigned long)cc);
}

static bool IRAM_ATTR dma_done(async_memcpy_handle_t h, async_memcpy_event_t *e, void *sem)
{
    BaseType_t hp = pdFALSE;
    xSemaphoreGiveFromISR((SemaphoreHandle_t)sem, &hp);
    return hp == pdTRUE;
}

// 就地抖色（輸出比輸入短，從頭往後不會蓋到還沒讀的）再寫上畫面
static void put_task(void *arg)
{
    job_t j;
    for (;;) {
        xQueueReceive(s_jobs, &j, portMAX_DELAY);
        int64_t t = esp_timer_get_time();
        uint8_t *b = s_slice[j.k];
        for (int y = 0; y < j.rows; y++)
            (s_pie ? dither_row_pie : dither_row_c)((uint16_t *)b + y * DW, b + y * DW * 3, &s_k[y & 3], DW / 16);
        if (esp_async_memcpy(s_dma, j.out, b, j.rows * DW * 2, dma_done, s_dma_done) != ESP_OK ||
            xSemaphoreTake(s_dma_done, pdMS_TO_TICKS(100)) != pdTRUE) s_put_ok = false;
        s_dit_us += esp_timer_get_time() - t;
        xSemaphoreGive(s_free);
    }
}

// 分條格式：每條 16 位元組開頭（前 4 個是長度）＋ JPEG，補到 16 的倍數。回傳這條 JPEG，並前進到下一條
static const uint8_t *next_slice(const uint8_t **p, const uint8_t *end, uint32_t *len)
{
    if (end - *p < 16) return NULL;
    memcpy(len, *p, 4);
    const uint8_t *j = *p + 16;
    if (*len == 0 || *len > (uint32_t)(end - j)) return NULL;
    uint32_t step = (*len + 15) & ~15u;
    *p = step > (uint32_t)(end - j) ? end : j + step;
    return j;
}

static bool decode_slices(const uint8_t *p, size_t len, uint16_t *out, const jpeg_decode_cfg_t *dc)
{
    const uint8_t *end = p + len;
    bool ok = true;
    s_put_ok = true;
    for (int i = 0; ok && i < SLICES; i++) {
        uint32_t n, got;
        const uint8_t *j = next_slice(&p, end, &n);
        xSemaphoreTake(s_free, portMAX_DELAY);
        ok = j && jpeg_decoder_process(s_dec, dc, j, n, s_slice[i & 1], SLICE_BYTES, &got) == ESP_OK;
        job_t job = { out + i * SLICE * DW, i & 1, i == SLICES - 1 ? DH - i * SLICE : SLICE };
        if (ok) xQueueSend(s_jobs, &job, portMAX_DELAY);
        else xSemaphoreGive(s_free);
    }
    // 兩塊都拿得回來，代表全部寫完
    for (int i = 0; i < 2; i++) xSemaphoreTake(s_free, portMAX_DELAY);
    for (int i = 0; i < 2; i++) xSemaphoreGive(s_free);
    return ok && s_put_ok;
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

static bool jpeg_is(const uint8_t *p, size_t n, int h)
{
    jpeg_decode_picture_info_t i;
    return jpeg_decoder_get_info(p, n, &i) == ESP_OK && i.width == DW && i.height == h;
}

static bool valid_frame(const uint8_t *p, size_t len, bool sliced)
{
    if (!sliced) return jpeg_is(p, len, DH);
    const uint8_t *end = p + len;
    for (int i = 0; i < SLICES; i++) {
        uint32_t n;
        const uint8_t *j = next_slice(&p, end, &n);
        if (!j || !jpeg_is(j, n, i == SLICES - 1 ? DH - i * SLICE : SLICE)) return false;
    }
    return p == end;
}

// 收好的一格交給顯示端。上一格還沒解就等一下，送的一方才不會跑太快（螢幕保護時沒人取，最多等 100 ms）
static void publish(int b, size_t len, bool sliced)
{
    xSemaphoreTake(s_taken, 0);
    xSemaphoreTake(s_lock, portMAX_DELAY);
    bool wait = s_unread;
    xSemaphoreGive(s_lock);
    if (wait) xSemaphoreTake(s_taken, pdMS_TO_TICKS(100));
    xSemaphoreTake(s_lock, portMAX_DELAY);
    s_last = b;
    s_len = len;
    s_sliced = sliced;
    s_unread = true;
    xSemaphoreGive(s_lock);
    s_count++;
    s_active = true;
    s_notify();
}

static SemaphoreHandle_t s_tx;       // 保護下面兩項；回覆與觸控由不同工作送出
static int s_fd = -1;
static bool s_want_touch;

static bool send_msg(const char *magic, uint32_t v, int flags)
{
    frame_ack_t a = { .seq = v };
    memcpy(a.magic, magic, 4);
    xSemaphoreTake(s_tx, portMAX_DELAY);
    bool ok = s_fd >= 0 && send(s_fd, &a, sizeof(a), flags) == sizeof(a);
    xSemaphoreGive(s_tx);
    return ok;
}

void pc_screen_touch(int x, int y, bool down)
{
    if (s_want_touch) send_msg("S31T", (uint32_t)x | (uint32_t)y << 12 | (uint32_t)down << 31, MSG_DONTWAIT);
}

static void set_conn(int fd)
{
    xSemaphoreTake(s_tx, portMAX_DELAY);
    s_fd = fd;
    s_want_touch = false;
    xSemaphoreGive(s_tx);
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
        s_want_touch = h.flags & 8;
        if (h.len == 0) {
            s_notify();
            continue;
        }
        uint8_t *rx = s_buf[s_last ^ 1];         // 只有這個工作會改 s_last
        int64_t t = esp_timer_get_time();
        if (!recv_all(fd, rx, h.len)) return;
        rx_us += esp_timer_get_time() - t;
        if (++got % 300 == 0) {
            int64_t all = esp_timer_get_time() - t0;
            ESP_LOGI(TAG, "300 格 %lld ms，每格接收 %lld ms，顯示 %lu 格，每格解碼上屏 %lu ms（其中抖色與寫入 %lu ms，同時進行）", all / 1000, rx_us / 300000,
                     (unsigned long)s_shown, (unsigned long)(s_shown ? s_dec_us / s_shown / 1000 : 0),
                     (unsigned long)(s_shown ? s_dit_us / s_shown / 1000 : 0));
            rx_us = 0;
            s_shown = s_dec_us = s_dit_us = 0;
            t0 = esp_timer_get_time();
        }
        if (!valid_frame(rx, h.len, h.flags & 4)) {
            ESP_LOGW(TAG, "不是 1024×600 的 JPEG，中斷連線");
            return;
        }
        publish(s_last ^ 1, h.len, h.flags & 4);
        if (!send_msg("S31A", h.seq, 0)) return;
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
        set_conn(fd);
        serve(fd);
        set_conn(-1);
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
    s_taken = xSemaphoreCreateBinary();
    s_tx = xSemaphoreCreateMutex();
    s_free = xSemaphoreCreateCounting(2, 2);
    s_dma_done = xSemaphoreCreateBinary();
    s_jobs = xQueueCreate(2, sizeof(job_t));
    if (!s_lock || !s_taken || !s_tx || !s_free || !s_dma_done || !s_jobs) return ESP_ERR_NO_MEM;
    for (int i = 0; i < 2; i++) {
        s_slice[i] = heap_caps_aligned_alloc(64, SLICE_BYTES, MALLOC_CAP_INTERNAL | MALLOC_CAP_DMA);
        if (!s_slice[i]) return ESP_ERR_NO_MEM;
    }
    async_memcpy_config_t ac = ASYNC_MEMCPY_DEFAULT_CONFIG();
    ac.dma_burst_size = 16;              // 用 64 速度一樣，但複雜畫面時會擠到面板，造成 underrun
    esp_err_t r = esp_async_memcpy_install_gdma_axi(&ac, &s_dma);
    if (r != ESP_OK) return r;
    dither_init();
    size_t got = 0;
    jpeg_decode_memory_alloc_cfg_t mc = { .buffer_direction = JPEG_DEC_ALLOC_INPUT_BUFFER };
    for (int i = 0; i < 2; i++) {
        s_buf[i] = jpeg_alloc_decoder_mem(MAX_JPEG, &mc, &got);
        if (!s_buf[i] || got < MAX_JPEG) return ESP_ERR_NO_MEM;
    }
    if (xTaskCreatePinnedToCore(put_task, "dither", 3072, NULL, 19, NULL, 0) != pdPASS) return ESP_ERR_NO_MEM;
    jpeg_decode_engine_cfg_t ec = { .timeout_ms = 200 };
    r = jpeg_new_decoder_engine(&ec, &s_dec);
    if (r != ESP_OK) return r;
    return xTaskCreatePinnedToCore(net_task, "pc_screen", 6144, NULL, 5, NULL, 0) == pdPASS ? ESP_OK : ESP_ERR_NO_MEM;
}

bool pc_screen_active(void) { return s_active; }
bool pc_screen_idle(void) { return s_idle; }
uint32_t pc_screen_seq(void) { return s_count; }

// 速度優先整張直接解到畫面緩衝；畫質優先一條一條解、抖色
bool pc_screen_decode(uint16_t *out)
{
    uint32_t n = 0;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    const jpeg_decode_cfg_t dc = {
        .output_format = s_sliced ? JPEG_DECODE_OUT_FORMAT_RGB888 : JPEG_DECODE_OUT_FORMAT_RGB565,
        .rgb_order = JPEG_DEC_RGB_ELEMENT_ORDER_BGR,
        .conv_std = JPEG_YUV_RGB_CONV_STD_BT601,      // 以 16~235 範圍還原，主控台照這個範圍壓縮
    };
    int64_t t = esp_timer_get_time();
    bool ok = s_len && (s_sliced ? decode_slices(s_buf[s_last], s_len, out, &dc)
                                 : jpeg_decoder_process(s_dec, &dc, s_buf[s_last], s_len, (uint8_t *)out, PC_SCREEN_FB_BYTES, &n) == ESP_OK);
    s_unread = false;
    xSemaphoreGive(s_lock);
    xSemaphoreGive(s_taken);
    s_dec_us += esp_timer_get_time() - t;
    s_shown++;
    if (!ok) ESP_LOGW(TAG, "這一格解碼失敗");
    return ok;
}
