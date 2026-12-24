#include "pc_audio.h"

#include <stdatomic.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "driver/gpio.h"
#include "driver/i2s_std.h"
#include "es8389_codec.h"
#include "esp_codec_dev.h"
#include "esp_codec_dev_defaults.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "lwip/sockets.h"
#include "lwip/tcp.h"

// 腳位照廠商出廠程式
#define PIN_BCLK 54
#define PIN_WS 47
#define PIN_DOUT 56
#define PIN_AMP 42                   // NS4150 開關，高電位＝開

#define RATE 48000
#define CHUNK 480                    // 10 ms
#define TARGET (CHUNK * 12)          // 平常留 120 ms，吸收 Wi-Fi 的忽快忽慢；80 ms 在畫面很複雜時偶爾會斷
#define TOO_MUCH (CHUNK * 25)        // 積到 250 ms 就跳到最新，聲音才不會越來越慢
#define RING 16384                   // 2 的次方
#define QUIET 16                     // 比這小當作沒聲音
#define AMP_HOLD_US 5000000          // 安靜 5 秒後關功放，免得有底噪

static const char *TAG = "pc-audio";

typedef struct { char magic[4]; uint16_t count, volume; } head_t;

static int16_t *s_ring;
static atomic_uint s_in, s_out;      // 只增不減，取餘數才是位置；各只有一個工作會改
static atomic_int s_volume;
enum { SRC_NONE, SRC_NET, SRC_USB };
static atomic_int s_on;              // 現在播誰的，0＝沒有
static TaskHandle_t s_play;
static esp_codec_dev_handle_t s_dev;

static bool recv_all(int fd, void *buf, size_t n)
{
    for (uint8_t *p = buf; n;) {
        int r = recv(fd, p, n, 0);
        if (r <= 0) return false;
        p += r;
        n -= r;
    }
    return true;
}

// 從環形緩衝取 n 個取樣，線性內插成 CHUNK 個，左右聲道放一樣的
static int take(int16_t *out, int n)
{
    unsigned o = atomic_load(&s_out);
    int peak = 0;
    uint32_t step = ((uint32_t)(n - 1) << 16) / (CHUNK - 1), pos = 0;
    for (int i = 0; i < CHUNK; i++, pos += step) {
        int k = pos >> 16, f = (pos & 0xFFFF) >> 1;
        int a = s_ring[(o + k) % RING], b = k + 1 < n ? s_ring[(o + k + 1) % RING] : a;
        int v = a + (((b - a) * f) >> 15);
        out[i * 2] = out[i * 2 + 1] = v;
        peak = abs(v) > peak ? abs(v) : peak;
    }
    atomic_store(&s_out, o + n);
    return peak;
}

static void play_task(void *arg)
{
    static int16_t pcm[CHUNK * 2];
    const esp_codec_dev_sample_info_t fs = { .bits_per_sample = 16, .channel = 2, .sample_rate = RATE };
    for (;;) {
        ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
        if (!atomic_load(&s_on)) continue;
        if (esp_codec_dev_open(s_dev, (esp_codec_dev_sample_info_t *)&fs) != ESP_CODEC_DEV_OK) {
            ESP_LOGE(TAG, "編解碼器打不開");
            continue;
        }
        bool filling = true, amp = false;
        int vol = -1, avg = TARGET, peak = 0, low = RING, gaps = 0, skips = 0, played = 0, fails = 0;
        int64_t loud = 0, report = esp_timer_get_time();
        while (atomic_load(&s_on)) {
            int v = atomic_load(&s_volume);
            if (v != vol) esp_codec_dev_set_out_vol(s_dev, vol = v);
            int fill = atomic_load(&s_in) - atomic_load(&s_out);
            if (fill > TOO_MUCH) {
                atomic_fetch_add(&s_out, fill - TARGET);
                avg = fill = TARGET;
                skips++;
            }
            if (filling && fill >= TARGET) {
                filling = false;
                avg = fill;
            } else if (!filling && fill < CHUNK + 1) {
                filling = true;
                gaps++;
            }
            int64_t now = esp_timer_get_time();
            if (filling) {
                memset(pcm, 0, sizeof(pcm));
            } else {
                low = fill < low ? fill : low;
                avg += (fill - avg) / 32;
                // 電腦和板子的時脈差一點點：每 10 ms 多吃或少吃一個取樣，聽不出來
                int p = take(pcm, CHUNK + (avg > TARGET + CHUNK) - (avg < TARGET - CHUNK));
                if (p > QUIET) loud = now;
                peak = p > peak ? p : peak;
                played++;
            }
            bool want = vol > 0 && loud && now - loud < AMP_HOLD_US;
            if (want != amp) gpio_set_level(PIN_AMP, amp = want);
            if (esp_codec_dev_write(s_dev, pcm, sizeof(pcm)) != ESP_CODEC_DEV_OK) {
                fails++;
                vTaskDelay(pdMS_TO_TICKS(10));
            }
            if (now - report > 10000000) {
                if (played) {
                    ESP_LOGI(TAG, "10 秒：播 %d ms，緩衝平均 %d 最低 %d ms，斷 %d 次、跳 %d 次、寫入失敗 %d 次，最大音 %d，音量 %d，功放%s",
                             played * 10, avg / 48, low / 48, gaps, skips, fails, peak, vol, amp ? "開" : "關");
                }
                report = now;
                low = RING;
                peak = gaps = skips = fails = played = 0;
            }
        }
        gpio_set_level(PIN_AMP, 0);
        esp_codec_dev_close(s_dev);
    }
}

static void store(const int16_t *pcm, int n)
{
    unsigned in = atomic_load(&s_in);
    if (in - atomic_load(&s_out) + n > RING) return;     // 放不下就丟掉，播放端會跳到最新
    for (int i = 0; i < n; i++) s_ring[(in + i) % RING] = pcm[i];
    atomic_store(&s_in, in + n);
}

void pc_audio_push(const int16_t *pcm, int n, int volume)
{
    if (!s_play) return;                                 // 沒有喇叭硬體
    int none = SRC_NONE;
    if (atomic_compare_exchange_strong(&s_on, &none, SRC_USB)) {
        atomic_store(&s_out, atomic_load(&s_in));
        xTaskNotifyGive(s_play);
    } else if (none != SRC_USB) {
        return;
    }
    atomic_store(&s_volume, volume);
    store(pcm, n);
}

void pc_audio_push_end(void)
{
    int usb = SRC_USB;
    atomic_compare_exchange_strong(&s_on, &usb, SRC_NONE);
}

static void serve(int fd)
{
    struct timeval tv = { .tv_sec = 4 };
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
    static int16_t buf[960];
    head_t h;
    while (recv_all(fd, &h, sizeof(h))) {
        if (memcmp(h.magic, "S31P", 4) != 0 || h.count > 960 || h.volume > 100) {
            ESP_LOGW(TAG, "收到格式不對的資料，中斷連線");
            return;
        }
        atomic_store(&s_volume, h.volume);
        if (!h.count) continue;
        if (!recv_all(fd, buf, h.count * 2)) return;
        store(buf, h.count);
    }
}

static void net_task(void *arg)
{
    int ls = socket(AF_INET, SOCK_STREAM, 0), yes = 1;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, &yes, sizeof(yes));
    struct sockaddr_in a = { .sin_family = AF_INET, .sin_port = htons(PC_AUDIO_PORT), .sin_addr.s_addr = htonl(INADDR_ANY) };
    if (bind(ls, (struct sockaddr *)&a, sizeof(a)) != 0 || listen(ls, 1) != 0) {
        ESP_LOGE(TAG, "TCP %d 無法使用", PC_AUDIO_PORT);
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
        ESP_LOGI(TAG, "電腦聲音已連線");
        atomic_store(&s_out, atomic_load(&s_in));
        atomic_store(&s_on, SRC_NET);
        xTaskNotifyGive(s_play);
        serve(fd);
        atomic_store(&s_on, SRC_NONE);
        close(fd);
        ESP_LOGI(TAG, "電腦聲音已中斷");
    }
}

esp_err_t pc_audio_start(i2c_master_bus_handle_t bus)
{
    gpio_config_t gc = { .pin_bit_mask = BIT64(PIN_AMP), .mode = GPIO_MODE_OUTPUT };
    esp_err_t r = gpio_config(&gc);
    gpio_set_level(PIN_AMP, 0);
    if (r != ESP_OK) return r;
    if (!bus || i2c_master_probe(bus, ES8389_CODEC_DEFAULT_ADDR >> 1, 50) != ESP_OK) return ESP_ERR_NOT_FOUND;

    i2s_chan_handle_t tx;
    i2s_chan_config_t cc = I2S_CHANNEL_DEFAULT_CONFIG(I2S_NUM_0, I2S_ROLE_MASTER);
    cc.dma_desc_num = 4;
    cc.dma_frame_num = CHUNK / 2;
    cc.auto_clear = true;            // 來不及補資料時送靜音，不重播舊的
    if ((r = i2s_new_channel(&cc, &tx, NULL)) != ESP_OK) return r;
    i2s_std_config_t sc = {
        .clk_cfg = I2S_STD_CLK_DEFAULT_CONFIG(RATE),
        .slot_cfg = I2S_STD_PHILIPS_SLOT_DEFAULT_CONFIG(I2S_DATA_BIT_WIDTH_16BIT, I2S_SLOT_MODE_STEREO),
        .gpio_cfg = { .mclk = I2S_GPIO_UNUSED, .bclk = PIN_BCLK, .ws = PIN_WS, .dout = PIN_DOUT, .din = I2S_GPIO_UNUSED },
    };
    if ((r = i2s_channel_init_std_mode(tx, &sc)) != ESP_OK) return r;

    audio_codec_i2s_cfg_t dc = { .port = I2S_NUM_0, .tx_handle = tx };
    audio_codec_i2c_cfg_t ic = { .port = I2C_NUM_0, .addr = ES8389_CODEC_DEFAULT_ADDR, .bus_handle = bus };
    es8389_codec_cfg_t ec = {
        .ctrl_if = audio_codec_new_i2c_ctrl(&ic),
        .gpio_if = audio_codec_new_gpio(),
        .codec_mode = ESP_CODEC_DEV_WORK_MODE_DAC,
        .pa_pin = -1,                // 功放自己管：安靜時關掉
        .use_mclk = false,
    };
    esp_codec_dev_cfg_t vc = {
        .dev_type = ESP_CODEC_DEV_TYPE_OUT,
        .codec_if = es8389_codec_new(&ec),
        .data_if = audio_codec_new_i2s_data(&dc),
    };
    if (!vc.codec_if || !vc.data_if || !(s_dev = esp_codec_dev_new(&vc))) return ESP_FAIL;
    s_ring = heap_caps_calloc(RING, sizeof(int16_t), MALLOC_CAP_SPIRAM);
    if (!s_ring) return ESP_ERR_NO_MEM;
    // 播放要準時，但每 10 ms 只做一點點事，不會拖慢解碼
    if (xTaskCreatePinnedToCore(play_task, "audio", 4096, NULL, 20, &s_play, 1) != pdPASS ||
        xTaskCreatePinnedToCore(net_task, "audio_net", 4096, NULL, 17, NULL, 0) != pdPASS) return ESP_ERR_NO_MEM;
    return ESP_OK;
}
