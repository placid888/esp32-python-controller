/**
 * @file cyd_audio.c
 * @brief GPIO26 LEDC 方波提示音：以 esp_timer 依序播放音符，不阻塞 UI 任務
 */

#include "cyd_audio.h"
#include "driver/gpio.h"
#include "driver/ledc.h"
#include "esp_timer.h"

#define SPK_GPIO        GPIO_NUM_26
#define SPK_TIMER       LEDC_TIMER_1      /* 背光使用 TIMER_0 / CHANNEL_0 */
#define SPK_MODE        LEDC_LOW_SPEED_MODE
#define SPK_CHANNEL     LEDC_CHANNEL_1
#define SPK_RES         LEDC_TIMER_10_BIT
#define MAX_NOTES       6

typedef struct {
    uint16_t hz;   /* 0 = 休止 */
    uint16_t ms;
} note_t;

static const note_t SEQ_CLICK[]     = { {2093, 35} };
static const note_t SEQ_OK[]        = { {1319, 70}, {0, 25}, {1976, 110} };
static const note_t SEQ_FAIL[]      = { {330, 420} };
static const note_t SEQ_LINK_LOST[] = { {440, 160}, {0, 90}, {330, 260} };
static const note_t SEQ_ALERT[]     = { {1760, 70}, {0, 50}, {1760, 70}, {0, 50}, {1760, 70} };
static const note_t SEQ_CATCH[]     = { {1568, 60}, {2093, 140} };

static esp_timer_handle_t s_timer = NULL;
static bool s_ready = false;
static bool s_enabled = true;
static uint8_t s_volume = 50;
static note_t s_seq[MAX_NOTES];
static int s_seq_len = 0;
static int s_seq_idx = 0;

static void tone_off(void)
{
    ledc_set_duty(SPK_MODE, SPK_CHANNEL, 0);
    ledc_update_duty(SPK_MODE, SPK_CHANNEL);
}

static void tone_on(uint16_t hz)
{
    if (hz == 0) {
        tone_off();
        return;
    }
    ledc_set_freq(SPK_MODE, SPK_TIMER, hz);
    /* 10-bit 解析度：50% 佔空比（512）最大聲；音量 0~100% 對應 0~512 */
    uint32_t duty = (512U * s_volume) / 100U;
    ledc_set_duty(SPK_MODE, SPK_CHANNEL, duty);
    ledc_update_duty(SPK_MODE, SPK_CHANNEL);
}

static void step_cb(void *arg)
{
    (void)arg;
    if (s_seq_idx >= s_seq_len) {
        tone_off();
        s_seq_len = 0;
        return;
    }
    const note_t n = s_seq[s_seq_idx++];
    tone_on(n.hz);
    esp_timer_start_once(s_timer, (uint64_t)n.ms * 1000ULL);
}

void cyd_audio_init(void)
{
    ledc_timer_config_t t = {
        .speed_mode = SPK_MODE,
        .duty_resolution = SPK_RES,
        .timer_num = SPK_TIMER,
        .freq_hz = 2000,
        .clk_cfg = LEDC_AUTO_CLK,
    };
    if (ledc_timer_config(&t) != ESP_OK) return;
    ledc_channel_config_t c = {
        .gpio_num = SPK_GPIO,
        .speed_mode = SPK_MODE,
        .channel = SPK_CHANNEL,
        .intr_type = LEDC_INTR_DISABLE,
        .timer_sel = SPK_TIMER,
        .duty = 0,
        .hpoint = 0,
    };
    if (ledc_channel_config(&c) != ESP_OK) return;
    const esp_timer_create_args_t args = { .callback = step_cb, .name = "cyd_snd" };
    if (esp_timer_create(&args, &s_timer) != ESP_OK) return;
    s_ready = true;
}

void cyd_audio_set(bool enabled, uint8_t volume_pct)
{
    s_enabled = enabled;
    s_volume = (volume_pct > 100) ? 100 : volume_pct;
}

void cyd_audio_play(cyd_sound_t snd)
{
    if (!s_ready || !s_enabled || s_volume == 0) return;
    const note_t *src = SEQ_CLICK;
    int n = 1;
    switch (snd) {
        case CYD_SND_CLICK:     src = SEQ_CLICK;     n = 1; break;
        case CYD_SND_OK:        src = SEQ_OK;        n = 3; break;
        case CYD_SND_FAIL:      src = SEQ_FAIL;      n = 1; break;
        case CYD_SND_LINK_LOST: src = SEQ_LINK_LOST; n = 3; break;
        case CYD_SND_ALERT:     src = SEQ_ALERT;     n = 5; break;
        case CYD_SND_CATCH:     src = SEQ_CATCH;     n = 2; break;
    }
    esp_timer_stop(s_timer);
    for (int i = 0; i < n && i < MAX_NOTES; i++) s_seq[i] = src[i];
    s_seq_len = n;
    s_seq_idx = 0;
    step_cb(NULL);
}
