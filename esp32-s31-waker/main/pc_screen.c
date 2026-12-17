#include "pc_screen.h"

#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/semphr.h"
#include "driver/jpeg_decode.h"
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
static uint8_t *s_buf[2];            // 一個收、一個是最新完整的一格
static size_t s_len;                 // 最新一格長度
static int s_last;
static SemaphoreHandle_t s_lock;     // 保護 s_last／s_len 與解碼中的緩衝
static volatile bool s_active, s_idle;
static volatile uint32_t s_count;
static void (*s_notify)(void);
static uint32_t s_shown, s_dec_us;   // 這次連線解了幾格、共花多久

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
    s_shown = s_dec_us = 0;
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
        int rx = s_last ^ 1;         // 只有這個工作會改 s_last
        int64_t t = esp_timer_get_time();
        if (!recv_all(fd, s_buf[rx], h.len)) return;
        rx_us += esp_timer_get_time() - t;
        if (++got % 300 == 0) {
            int64_t all = esp_timer_get_time() - t0;
            ESP_LOGI(TAG, "300 格 %lld ms，每格接收 %lld ms，顯示 %lu 格，每格解碼 %lu ms", all / 1000, rx_us / 300000,
                     (unsigned long)s_shown, (unsigned long)(s_shown ? s_dec_us / s_shown / 1000 : 0));
            rx_us = 0;
            s_shown = s_dec_us = 0;
            t0 = esp_timer_get_time();
        }
        if (!valid_jpeg(s_buf[rx], h.len)) {
            ESP_LOGW(TAG, "不是 1024×600 的 JPEG，中斷連線");
            return;
        }
        // 正在解上一格時會等它解完，送的一方就不會跑太快
        xSemaphoreTake(s_lock, portMAX_DELAY);
        s_last = rx;
        s_len = h.len;
        xSemaphoreGive(s_lock);
        s_count++;
        s_active = true;
        s_notify();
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
        ESP_LOGI(TAG, "電腦副屏已連線");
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
    jpeg_decode_memory_alloc_cfg_t mc = { .buffer_direction = JPEG_DEC_ALLOC_INPUT_BUFFER };
    for (int i = 0; i < 2; i++) {
        size_t got = 0;
        s_buf[i] = jpeg_alloc_decoder_mem(MAX_JPEG, &mc, &got);
        if (!s_buf[i] || got < MAX_JPEG) return ESP_ERR_NO_MEM;
    }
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
    const jpeg_decode_cfg_t dc = {
        .output_format = JPEG_DECODE_OUT_FORMAT_RGB565,
        .rgb_order = JPEG_DEC_RGB_ELEMENT_ORDER_BGR,
        .conv_std = JPEG_YUV_RGB_CONV_STD_BT601,
    };
    uint32_t n = 0;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    int64_t t = esp_timer_get_time();
    esp_err_t r = s_len ? jpeg_decoder_process(s_dec, &dc, s_buf[s_last], s_len, (uint8_t *)out, PC_SCREEN_FB_BYTES, &n)
                        : ESP_ERR_INVALID_STATE;
    s_dec_us += esp_timer_get_time() - t;
    s_shown++;
    xSemaphoreGive(s_lock);
    if (r != ESP_OK) ESP_LOGW(TAG, "解碼失敗：%s", esp_err_to_name(r));
    return r == ESP_OK;
}
