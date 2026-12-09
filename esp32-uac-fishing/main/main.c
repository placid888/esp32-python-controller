#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include "driver/gpio.h"
#include "esp_log.h"
#include "esp_private/usb_phy.h"
#include "esp_random.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "nvs.h"
#include "nvs_flash.h"
#include "tusb.h"

#include "fish_engine.h"
#include "lcd_ui.h"
#include "usb_descriptors.h"
#include "wifi_udp.h"
#include "wifi_prov.h"

static const char *TAG = "uac_fishing";

#define BOOT_BTN_GPIO           GPIO_NUM_0
#define BITE_SUSTAIN_WINDOWS    2       // 2 x 20ms = 40ms sustained splash

static const uint16_t THRESHOLD_PRESETS[] = {40, 60, 80, 110, 150, 220};
#define THRESHOLD_PRESET_COUNT  (sizeof(THRESHOLD_PRESETS) / sizeof(THRESHOLD_PRESETS[0]))

//--------------------------------------------------------------------+
// Engine Config & State (Mutex-protected for UDP + Main loop)
//--------------------------------------------------------------------+
static SemaphoreHandle_t s_engine_mtx = NULL;

static fish_config_t s_cfg = {
    .threshold       = 60,
    .cast_key        = "-",
    .interact_key    = "f",
    .lure_key        = "8",
    .lure_interval_s = 0,     // 0 = off by default; set to 600 (10 min) in Python when macro ready
    .open_key        = "9",
    .open_every      = 0,     // 0 = off by default; e.g. 15 casts
    .trash_key       = "0",
    .trash_every     = 0,     // 0 = off by default; e.g. 20 casts
    .cast_ignore_ms  = 2200,
    .max_listen_ms   = 22000,
    .max_casts       = 0,     // 0 = unlimited; set in Python to auto-stop
    .max_catches     = 0,     // 0 = unlimited; set in Python to auto-stop
};

static fish_stats_t s_stats = {0};

static volatile uint16_t g_audio_level = 0;
static volatile uint16_t g_audio_peak = 0;
static volatile uint8_t  g_sustain_hits = 0;
static volatile uint16_t g_threshold_fast = 60;

// Pending one-shot maintenance triggers from UDP ("lure" / "open" / "trash")
static volatile bool s_req_lure = false;
static volatile bool s_req_open = false;
static volatile bool s_req_trash = false;

//--------------------------------------------------------------------+
// Dual-Mode LCD (Fishing / Combat) & Screensaver/Sleep State
//--------------------------------------------------------------------+
typedef enum {
    LCD_VIEW_FISHING = 0,
    LCD_VIEW_COMBAT  = 1,
} lcd_view_mode_t;

#define HID_RATE_RING_SIZE 32

static lcd_power_cfg_t s_power_cfg = {
    .screensaver_enabled = true,
    .screensaver_seconds = 60,
    .sleep_enabled       = true,
    .sleep_seconds       = 300,
};

static lcd_view_mode_t s_lcd_view = LCD_VIEW_FISHING;
static uint32_t s_last_activity_ms = 0;
static bool s_screensaver_active = false;

static char s_combat_spec[16] = "";
static char s_combat_mode[8] = "ST";
static char s_combat_state[12] = "RUN";
static char s_combat_action[16] = "IDLE";
static char s_combat_key[16] = "-";
#define KEY_HIST_CAP 5
static char s_key_hist[KEY_HIST_CAP][6];
static uint8_t s_key_hist_len = 0;
static uint32_t s_last_key_ms = 0;
static char s_combat_summary[28] = "";
static char s_summary_lines[4][16] = {{0}};
static uint8_t s_summary_line_count = 0;
static bool s_summary_fullscreen = false;
static uint32_t s_summary_until_ms = 0;

static lcd_style_cfg_t s_lcd_style = {
    .title         = "",
    .key_prefix    = "KEY:",
    .icon_id       = LCD_ICON_DAGGER,
    .bg_rgb        = 0x0A0D14,
    .hdr_st_rgb    = 0x1E3A8A,
    .hdr_aoe_rgb   = 0xD97706,
    .hdr_pause_rgb = 0x4B5563,
    .key_rgb       = 0xFACC15,
    .stat_rgb      = 0x38BDF8,
    .icon_rgb      = 0xF59E0B,
    .hdr_scale     = 2,
    .key_scale     = 0,
    .show_rate     = true,
    .show_counts   = true,
    .show_footer   = true,
    .key_history   = true,
    .keep_combat   = true,
    .key_blink     = true,
    .show_dps      = true,
};
static uint32_t s_combat_key_count = 0;
static uint32_t s_combat_hid_count = 0;
static uint32_t s_combat_udp_count = 0;
static uint32_t s_hid_ts_ring[HID_RATE_RING_SIZE] = {0};
static uint8_t  s_hid_ts_head = 0;
static uint8_t  s_hid_ts_len = 0;

static usb_phy_handle_t s_phy_hdl = NULL;

static uint32_t rand_range(uint32_t min_ms, uint32_t max_ms)
{
    if (max_ms <= min_ms) return min_ms;
    return min_ms + (esp_random() % (max_ms - min_ms + 1));
}

static uint32_t now_ms(void)
{
    return (uint32_t)(esp_timer_get_time() / 1000ULL);
}

const char *fish_state_name(fish_state_t st)
{
    switch (st) {
        case FISH_IDLE:         return "IDLE (SAFE)";
        case FISH_LURE:         return "LURE";
        case FISH_OPEN_ITEMS:   return "OPEN";
        case FISH_TRASH:        return "TRASH";
        case FISH_CASTING:      return "CASTING";
        case FISH_COOLDOWN:     return "SETTLING";
        case FISH_LISTENING:    return "LISTENING";
        case FISH_BITE_DELAY:   return "BITE!";
        case FISH_RECAST_PAUSE: return "LOOT WAIT";
        default:                return "UNKNOWN";
    }
}

void fish_engine_get_config(fish_config_t *out)
{
    if (!out) return;
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        *out = s_cfg;
        xSemaphoreGive(s_engine_mtx);
    } else {
        *out = s_cfg;
    }
}

void fish_engine_set_config(const fish_config_t *cfg)
{
    if (!cfg) return;
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_cfg = *cfg;
        g_threshold_fast = s_cfg.threshold;
        xSemaphoreGive(s_engine_mtx);
    }
}

void fish_engine_get_stats(fish_stats_t *out)
{
    if (!out) return;
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        *out = s_stats;
        out->level = g_audio_level;
        out->peak = g_audio_peak;
        xSemaphoreGive(s_engine_mtx);
    }
}

void fish_engine_set_armed(bool armed)
{
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_stats.armed = armed;
        if (!armed) {
            s_stats.state = FISH_IDLE;
        } else if (s_stats.state == FISH_IDLE) {
            s_stats.run_casts = 0;
            s_stats.run_catches = 0;
            s_stats.state = FISH_CASTING;
        }
        xSemaphoreGive(s_engine_mtx);
    }
    if (!armed) {
        usb_hid_release_all();
    }
    wifi_udp_push_event(armed ? "armed" : "disarmed", g_audio_level, g_audio_peak, 0);
}

void fish_engine_reset_stats(void)
{
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_stats.casts = 0;
        s_stats.catches = 0;
        s_stats.run_casts = 0;
        s_stats.run_catches = 0;
        s_stats.timeouts = 0;
        s_stats.lures = 0;
        s_stats.opens = 0;
        s_stats.trashes = 0;
        xSemaphoreGive(s_engine_mtx);
    }
    wifi_udp_push_event("reset_stats", g_audio_level, g_audio_peak, 0);
}

void fish_engine_trigger_maintenance(const char *what)
{
    if (!what) return;
    if (strcmp(what, "lure") == 0) s_req_lure = true;
    else if (strcmp(what, "open") == 0) s_req_open = true;
    else if (strcmp(what, "trash") == 0) s_req_trash = true;
}

static void load_lcd_power_nvs(void)
{
    nvs_handle_t h;
    if (nvs_open("lcd_pwr", NVS_READONLY, &h) != ESP_OK) {
        return;
    }
    uint8_t u8 = 0;
    uint32_t u32 = 0;
    if (nvs_get_u8(h, "saver_en", &u8) == ESP_OK) s_power_cfg.screensaver_enabled = (u8 != 0);
    if (nvs_get_u8(h, "sleep_en", &u8) == ESP_OK) s_power_cfg.sleep_enabled = (u8 != 0);
    if (nvs_get_u32(h, "saver_s", &u32) == ESP_OK && u32 >= 5 && u32 <= 86400) {
        s_power_cfg.screensaver_seconds = u32;
    }
    if (nvs_get_u32(h, "sleep_s", &u32) == ESP_OK && u32 >= 5 && u32 <= 86400) {
        s_power_cfg.sleep_seconds = u32;
    }
    nvs_close(h);
}

static void save_lcd_power_nvs(const lcd_power_cfg_t *cfg)
{
    nvs_handle_t h;
    if (nvs_open("lcd_pwr", NVS_READWRITE, &h) != ESP_OK) {
        return;
    }
    nvs_set_u8(h, "saver_en", cfg->screensaver_enabled ? 1 : 0);
    nvs_set_u8(h, "sleep_en", cfg->sleep_enabled ? 1 : 0);
    nvs_set_u32(h, "saver_s", cfg->screensaver_seconds);
    nvs_set_u32(h, "sleep_s", cfg->sleep_seconds);
    nvs_commit(h);
    nvs_close(h);
}

static void load_lcd_style_nvs(void)
{
    nvs_handle_t h;
    if (nvs_open("lcd_sty", NVS_READONLY, &h) != ESP_OK) {
        return;
    }
    lcd_style_cfg_t loaded;
    size_t sz = sizeof(loaded);
    if (nvs_get_blob(h, "cfg_v1", &loaded, &sz) == ESP_OK && sz == sizeof(loaded)) {
        loaded.title[sizeof(loaded.title) - 1] = '\0';
        loaded.key_prefix[sizeof(loaded.key_prefix) - 1] = '\0';
        if (loaded.icon_id > LCD_ICON_FISH) loaded.icon_id = LCD_ICON_NONE;
        if (loaded.hdr_scale < 1 || loaded.hdr_scale > 2) loaded.hdr_scale = 2;
        if (loaded.key_scale != 0 && (loaded.key_scale < 2 || loaded.key_scale > 4)) loaded.key_scale = 0;
        s_lcd_style = loaded;
    }
    nvs_close(h);
}

static void save_lcd_style_nvs(const lcd_style_cfg_t *cfg)
{
    if (!cfg) return;
    nvs_handle_t h;
    if (nvs_open("lcd_sty", NVS_READWRITE, &h) != ESP_OK) {
        return;
    }
    nvs_set_blob(h, "cfg_v1", cfg, sizeof(*cfg));
    nvs_commit(h);
    nvs_close(h);
}

static uint32_t compute_hid_rate_locked(uint32_t t_ms)
{
    uint32_t rate = 0;
    for (uint8_t i = 0; i < s_hid_ts_len; i++) {
        if ((t_ms - s_hid_ts_ring[i]) <= 1000U) {
            rate++;
        }
    }
    return rate;
}

static uint32_t s_last_cmd_ms = 0;   // 最近一次送鍵／測試指令時間（身分畫面判斷用）

static void format_key_short(const char *kl, char *out, size_t sz)
{
    if (!kl || !kl[0]) {
        snprintf(out, sz, "-");
        return;
    }
    if (strncmp(kl, "SHIFT+", 6) == 0 || strncmp(kl, "shift+", 6) == 0) {
        snprintf(out, sz, "S%.3s", kl + 6);
    } else if (strncmp(kl, "CTRL+", 5) == 0 || strncmp(kl, "ctrl+", 5) == 0) {
        snprintf(out, sz, "C%.3s", kl + 5);
    } else if (strncmp(kl, "ALT+", 4) == 0 || strncmp(kl, "alt+", 4) == 0) {
        snprintf(out, sz, "A%.3s", kl + 4);
    } else {
        snprintf(out, sz, "%.4s", kl);
    }
}

static void push_key_history_locked(const char *kl)
{
    char short_k[6];
    format_key_short(kl, short_k, sizeof(short_k));
    if (s_key_hist_len < KEY_HIST_CAP) {
        snprintf(s_key_hist[s_key_hist_len], sizeof(s_key_hist[0]), "%s", short_k);
        s_key_hist_len++;
    } else {
        memmove(s_key_hist[0], s_key_hist[1], (KEY_HIST_CAP - 1) * sizeof(s_key_hist[0]));
        snprintf(s_key_hist[KEY_HIST_CAP - 1], sizeof(s_key_hist[0]), "%s", short_k);
    }
}

static void format_key_history_locked(char *out, size_t sz)
{
    out[0] = '\0';
    size_t pos = 0;
    for (uint8_t i = 0; i < s_key_hist_len; i++) {
        int n = snprintf(out + pos, sz - pos, "%s%s", (i > 0) ? ">" : "", s_key_hist[i]);
        if (n <= 0 || pos + (size_t)n >= sz) break;
        pos += (size_t)n;
    }
}

void lcd_ctrl_note_hid_action(const char *action, const char *key_label, bool count_hid)
{
    uint32_t t = now_ms();
    s_last_cmd_ms = t;
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_last_activity_ms = t;
        s_screensaver_active = false;
        if (!s_stats.armed) {
            s_lcd_view = LCD_VIEW_COMBAT;
        }
        s_combat_udp_count++;

        const char *act = (action && action[0]) ? action : "HID";
        const char *kl  = (key_label && key_label[0]) ? key_label : "-";
        snprintf(s_combat_action, sizeof(s_combat_action), "%s", act);

        if (count_hid) {
            s_combat_hid_count++;
            s_last_key_ms = t;
            s_combat_summary[0] = '\0';
            s_summary_fullscreen = false;
            s_summary_line_count = 0;
            push_key_history_locked(kl);
            if (strcmp(s_combat_key, kl) == 0) {
                s_combat_key_count++;
            } else {
                snprintf(s_combat_key, sizeof(s_combat_key), "%s", kl);
                s_combat_key_count = 1;
            }
            s_hid_ts_ring[s_hid_ts_head] = t;
            s_hid_ts_head = (uint8_t)((s_hid_ts_head + 1U) % HID_RATE_RING_SIZE);
            if (s_hid_ts_len < HID_RATE_RING_SIZE) s_hid_ts_len++;
        } else {
            snprintf(s_combat_key, sizeof(s_combat_key), "%s", kl);
        }
        xSemaphoreGive(s_engine_mtx);
    }
}

void lcd_ctrl_set_combat_summary_ex(const char *summary, const char lines[4][16], uint8_t count, bool fullscreen, uint32_t duration_ms)
{
    uint32_t t = now_ms();
    s_last_cmd_ms = t;
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_last_activity_ms = t;
        s_screensaver_active = false;
        if (!s_stats.armed) {
            s_lcd_view = LCD_VIEW_COMBAT;
        }
        s_combat_udp_count++;
        // 戰鬥結束後清零技能歷程與單場按鍵計數，讓下一場戰鬥從頭累計
        s_key_hist_len = 0;
        s_combat_key_count = 0;
        s_combat_hid_count = 0;
        snprintf(s_combat_key, sizeof(s_combat_key), "-");
        if (summary && summary[0]) {
            snprintf(s_combat_summary, sizeof(s_combat_summary), "%.27s", summary);
        } else {
            s_combat_summary[0] = '\0';
        }
        uint8_t n = (count > 4) ? 4 : count;
        s_summary_line_count = n;
        for (uint8_t i = 0; i < 4; i++) {
            if (i < n && lines && lines[i][0]) {
                snprintf(s_summary_lines[i], sizeof(s_summary_lines[i]), "%.15s", lines[i]);
            } else {
                s_summary_lines[i][0] = '\0';
            }
        }
        s_summary_fullscreen = (fullscreen && n > 0);
        uint32_t dur = duration_ms;
        if (dur < 1000U) dur = 6000U;
        if (dur > 30000U) dur = 30000U;
        s_summary_until_ms = t + dur;
        xSemaphoreGive(s_engine_mtx);
    }
}

void lcd_ctrl_set_combat_summary(const char *summary)
{
    char empty[4][16] = {{0}};
    lcd_ctrl_set_combat_summary_ex(summary, empty, 0, false, 0);
}

void lcd_ctrl_set_combat_status(const char *spec, const char *mode, const char *state)
{
    uint32_t t = now_ms();
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_last_activity_ms = t;
        s_screensaver_active = false;
        if (!s_stats.armed) {
            s_lcd_view = LCD_VIEW_COMBAT;
        }
        s_combat_udp_count++;
        if (spec && spec[0]) {
            snprintf(s_combat_spec, sizeof(s_combat_spec), "%.12s", spec);
        }
        if (mode && mode[0]) {
            snprintf(s_combat_mode, sizeof(s_combat_mode), "%.6s", mode);
        }
        if (state && state[0]) {
            snprintf(s_combat_state, sizeof(s_combat_state), "%.10s", state);
        }
        xSemaphoreGive(s_engine_mtx);
    }
}

void lcd_ctrl_set_style(const lcd_style_cfg_t *style)
{
    if (!style) return;
    uint32_t t = now_ms();
    lcd_style_cfg_t clean = *style;
    clean.title[sizeof(clean.title) - 1] = '\0';
    clean.key_prefix[sizeof(clean.key_prefix) - 1] = '\0';
    if (clean.icon_id > LCD_ICON_FISH) clean.icon_id = LCD_ICON_NONE;
    if (clean.hdr_scale < 1 || clean.hdr_scale > 2) clean.hdr_scale = 2;
    if (clean.key_scale != 0 && (clean.key_scale < 2 || clean.key_scale > 4)) clean.key_scale = 0;

    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_lcd_style = clean;
        s_last_activity_ms = t;
        s_screensaver_active = false;
        if (!s_stats.armed) {
            s_lcd_view = LCD_VIEW_COMBAT;
        }
        s_combat_udp_count++;
        xSemaphoreGive(s_engine_mtx);
    }
    save_lcd_style_nvs(&clean);
}

void lcd_ctrl_get_style(lcd_style_cfg_t *out)
{
    if (!out) return;
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        *out = s_lcd_style;
        xSemaphoreGive(s_engine_mtx);
    } else {
        *out = s_lcd_style;
    }
}

void lcd_ctrl_note_lcd_test(const char *msg)
{
    uint32_t t = now_ms();
    s_last_cmd_ms = t;
    // Extract printable ASCII from msg, or fall back to "LCD OK" if non-ASCII (e.g. Chinese)
    char ascii[16] = "";
    size_t out_i = 0;
    if (msg) {
        for (const char *p = msg; *p && out_i < sizeof(ascii) - 1; p++) {
            unsigned char c = (unsigned char)*p;
            if (c >= 32 && c <= 126) {
                ascii[out_i++] = (char)c;
            }
        }
        ascii[out_i] = '\0';
    }
    // Trim leading spaces
    const char *shown = ascii;
    while (*shown == ' ') shown++;
    if (!shown[0]) shown = "LCD OK";

    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_last_activity_ms = t;
        s_screensaver_active = false;
        if (!s_stats.armed) {
            s_lcd_view = LCD_VIEW_COMBAT;
        }
        s_combat_udp_count++;
        snprintf(s_combat_action, sizeof(s_combat_action), "TEST");
        snprintf(s_combat_key, sizeof(s_combat_key), "%s", shown);
        xSemaphoreGive(s_engine_mtx);
    }
}

void lcd_ctrl_set_power_cfg(bool saver_en, uint32_t saver_s, bool sleep_en, uint32_t sleep_s)
{
    if (saver_s < 5) saver_s = 5;
    if (saver_s > 86400) saver_s = 86400;
    if (sleep_s < 5) sleep_s = 5;
    if (sleep_s > 86400) sleep_s = 86400;

    lcd_power_cfg_t cfg = {
        .screensaver_enabled = saver_en,
        .screensaver_seconds = saver_s,
        .sleep_enabled       = sleep_en,
        .sleep_seconds       = sleep_s,
    };

    uint32_t t = now_ms();
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_power_cfg = cfg;
        s_last_activity_ms = t;
        s_screensaver_active = false;
        if (!s_stats.armed) {
            s_lcd_view = LCD_VIEW_COMBAT;
            snprintf(s_combat_action, sizeof(s_combat_action), "CFG");
            snprintf(s_combat_key, sizeof(s_combat_key), "SAVED");
        }
        s_combat_udp_count++;
        xSemaphoreGive(s_engine_mtx);
    }
    save_lcd_power_nvs(&cfg);
    ESP_LOGI(TAG, "LCD power cfg: saver=%d(%lus) sleep=%d(%lus)",
             (int)saver_en, (unsigned long)saver_s, (int)sleep_en, (unsigned long)sleep_s);
}

void lcd_ctrl_get_power_cfg(lcd_power_cfg_t *out)
{
    if (!out) return;
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        *out = s_power_cfg;
        xSemaphoreGive(s_engine_mtx);
    } else {
        *out = s_power_cfg;
    }
}

void lcd_ctrl_wake(bool switch_to_fishing)
{
    uint32_t t = now_ms();
    if (s_engine_mtx && xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_last_activity_ms = t;
        s_screensaver_active = false;
        if (switch_to_fishing) {
            s_lcd_view = LCD_VIEW_FISHING;
        }
        xSemaphoreGive(s_engine_mtx);
    }
}

//--------------------------------------------------------------------+
// USB PHY & TinyUSB Device Task
//--------------------------------------------------------------------+
static void init_usb_phy(void)
{
    usb_phy_config_t phy_conf = {
        .controller = USB_PHY_CTRL_OTG,
        .target = USB_PHY_TARGET_INT,
        .otg_mode = USB_OTG_MODE_DEVICE,
    };
    ESP_ERROR_CHECK(usb_new_phy(&phy_conf, &s_phy_hdl));
}

static void usb_device_task(void *arg)
{
    (void)arg;
    while (1) {
        tud_task();
    }
}

//--------------------------------------------------------------------+
// PCM Audio Energy & Splash Detector Task
//--------------------------------------------------------------------+
static void audio_dsp_task(void *arg)
{
    (void)arg;
    static int16_t pcm_buf[256];

    uint64_t sum_sq = 0;
    uint32_t sample_count = 0;
    const uint32_t window_samples = UAC_SAMPLE_RATE / 50; // 20 ms = 960 samples
    uint32_t last_rx_ms = now_ms();

    while (1) {
        uint32_t avail = tud_audio_available();
        if (avail > 0) {
            uint32_t to_read = avail;
            if (to_read > sizeof(pcm_buf)) to_read = sizeof(pcm_buf);
            to_read &= ~1U;
            uint32_t got = tud_audio_read(pcm_buf, to_read);
            uint32_t n = got / sizeof(int16_t);
            last_rx_ms = now_ms();

            for (uint32_t i = 0; i < n; i++) {
                int32_t s = pcm_buf[i];
                sum_sq += (uint64_t)(s * s);
            }
            sample_count += n;

            if (sample_count >= window_samples) {
                double rms = sqrt((double)sum_sq / (double)sample_count);
                double norm = (rms / 23170.0) * 1000.0;
                if (norm > 1000.0) norm = 1000.0;
                uint16_t lvl = (uint16_t)norm;

                g_audio_level = lvl;
                if (lvl > g_audio_peak) {
                    g_audio_peak = lvl;
                } else if (g_audio_peak > 6) {
                    g_audio_peak -= 6;
                } else {
                    g_audio_peak = 0;
                }

                if (lvl >= g_threshold_fast) {
                    if (g_sustain_hits < 250) g_sustain_hits++;
                } else {
                    g_sustain_hits = 0;
                }

                sum_sq = 0;
                sample_count = 0;
            }
            if (tud_audio_available() < 96) {
                vTaskDelay(pdMS_TO_TICKS(4));
            }
        } else {
            if ((now_ms() - last_rx_ms) > 100) {
                g_audio_level = 0;
                g_sustain_hits = 0;
                if (g_audio_peak > 10) g_audio_peak -= 10;
                else g_audio_peak = 0;
            }
            vTaskDelay(pdMS_TO_TICKS(4));
        }
    }
}

//--------------------------------------------------------------------+
// BOOT Button Polling (Short Press = Arm/Disarm, Long Press = Threshold)
//--------------------------------------------------------------------+
static void poll_boot_button(void)
{
    static bool prev_down = false;
    static uint32_t down_since = 0;
    static bool long_handled = false;
    static size_t thr_idx = 1; // default 60

    bool down = (gpio_get_level(BOOT_BTN_GPIO) == 0);
    uint32_t t = now_ms();

    if (down && !prev_down) {
        down_since = t;
        long_handled = false;
    } else if (down && !long_handled && (t - down_since) >= 1000) {
        long_handled = true;
        lcd_ctrl_wake(true);
        thr_idx = (thr_idx + 1) % THRESHOLD_PRESET_COUNT;
        fish_config_t cfg;
        fish_engine_get_config(&cfg);
        cfg.threshold = THRESHOLD_PRESETS[thr_idx];
        fish_engine_set_config(&cfg);
        ESP_LOGI(TAG, "Threshold changed -> %u", (unsigned)cfg.threshold);
        wifi_udp_push_event("threshold", g_audio_level, g_audio_peak, 0);
    } else if (!down && prev_down && !long_handled && (t - down_since) >= 40) {
        // If LCD was sleeping/screensaver or in Combat view, first short press wakes/returns to Fishing UI safely
        bool was_idle_or_combat = lcd_ui_is_sleeping() || s_screensaver_active || (s_lcd_view == LCD_VIEW_COMBAT);
        lcd_ctrl_wake(true);
        if (!was_idle_or_combat) {
            fish_stats_t st;
            fish_engine_get_stats(&st);
            fish_engine_set_armed(!st.armed);
            ESP_LOGI(TAG, "%s", !st.armed ? "ARMED" : "DISARMED");
        } else {
            ESP_LOGI(TAG, "LCD woken to Fishing view (press BOOT again to arm)");
        }
    }

    prev_down = down;
}

static void set_state(fish_state_t next)
{
    if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
        s_stats.state = next;
        xSemaphoreGive(s_engine_mtx);
    }
}

//--------------------------------------------------------------------+
// Main Application
//--------------------------------------------------------------------+
void app_main(void)
{
    ESP_LOGI(TAG, "Starting ESP32-S3 UAC2 + HID KB/Mouse + Wi-Fi UDP Fishing Controller");
    s_engine_mtx = xSemaphoreCreateMutex();

    // Initialize NVS early so LCD power settings load even when Wi-Fi is disabled
    esp_err_t nvs_ret = nvs_flash_init();
    if (nvs_ret == ESP_ERR_NVS_NO_FREE_PAGES || nvs_ret == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        nvs_ret = nvs_flash_init();
    }
    ESP_ERROR_CHECK(nvs_ret);
    load_lcd_power_nvs();
    load_lcd_style_nvs();
    s_last_activity_ms = now_ms();

    gpio_config_t btn_cfg = {
        .pin_bit_mask = (1ULL << BOOT_BTN_GPIO),
        .mode = GPIO_MODE_INPUT,
        .pull_up_en = GPIO_PULLUP_ENABLE,
    };
    gpio_config(&btn_cfg);

    lcd_ui_init();

    // Native USB OTG: UAC2 Speaker + HID Keyboard + HID Mouse
    usb_hid_init();
    init_usb_phy();
    tusb_init();

    xTaskCreatePinnedToCore(usb_device_task, "usbd", 4096, NULL, 6, NULL, 0);
    xTaskCreatePinnedToCore(audio_dsp_task, "audio_dsp", 4096, NULL, 5, NULL, 1);

    // Optional Wi-Fi + UDP 8888 (runs cleanly alongside USB; skipped if SSID empty)
    wifi_udp_start();

    uint32_t state_ts = now_ms();
    uint32_t cast_start_ms = 0;
    uint32_t target_wait_ms = 0;
    uint32_t last_lure_ms = 0;
    uint32_t last_open_cast = 0;
    uint32_t last_trash_cast = 0;
    uint32_t last_lcd_ms = 0;
    uint32_t last_hb_ms = 0;

    while (1) {
        poll_boot_button();
        // 主迴圈定期檢查待放開旗標（含 Wi-Fi 斷線／USB 恢復補放）與 2 秒 press 自動放開（不持有 s_engine_mtx）
        usb_hid_service(now_ms());

        fish_config_t cfg;
        fish_stats_t st;
        fish_engine_get_config(&cfg);
        fish_engine_get_stats(&st);

        uint32_t t = now_ms();

        // Handle manual one-shot maintenance requests even while IDLE
        if (tud_mounted() && !st.armed) {
            if (s_req_lure) {
                s_req_lure = false;
                if (usb_hid_tap_combo(cfg.lure_key, rand_range(35, 65))) {
                    if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                        s_stats.lures++;
                        xSemaphoreGive(s_engine_mtx);
                    }
                    last_lure_ms = t;
                    wifi_udp_push_event("lure", g_audio_level, g_audio_peak, 0);
                }
            } else if (s_req_open) {
                s_req_open = false;
                if (usb_hid_tap_combo(cfg.open_key, rand_range(35, 65))) {
                    if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                        s_stats.opens++;
                        xSemaphoreGive(s_engine_mtx);
                    }
                    wifi_udp_push_event("open", g_audio_level, g_audio_peak, 0);
                }
            } else if (s_req_trash) {
                s_req_trash = false;
                if (usb_hid_tap_combo(cfg.trash_key, rand_range(35, 65))) {
                    if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                        s_stats.trashes++;
                        xSemaphoreGive(s_engine_mtx);
                    }
                    wifi_udp_push_event("trash", g_audio_level, g_audio_peak, 0);
                }
            }
        }

        if (!st.armed || !tud_mounted()) {
            set_state(FISH_IDLE);
        } else {
            switch (st.state) {
                case FISH_CASTING: {
                    // Check if cast or catch goal already reached -> auto-stop
                    if ((cfg.max_casts > 0 && st.run_casts >= cfg.max_casts) ||
                        (cfg.max_catches > 0 && st.run_catches >= cfg.max_catches)) {
                        ESP_LOGI(TAG, "Goal reached (casts=%lu/%lu catches=%lu/%lu), auto-stopping!",
                                 (unsigned long)st.run_casts, (unsigned long)cfg.max_casts,
                                 (unsigned long)st.run_catches, (unsigned long)cfg.max_catches);
                        fish_engine_set_armed(false);
                        wifi_udp_push_event("goal_reached", g_audio_level, g_audio_peak, 0);
                        break;
                    }

                    // Check scheduled or requested maintenance before casting
                    bool lure_due = s_req_lure ||
                        (cfg.lure_interval_s > 0 &&
                         (last_lure_ms == 0 || (t - last_lure_ms) >= (cfg.lure_interval_s * 1000UL)));
                    bool open_due = s_req_open ||
                        (cfg.open_every > 0 && st.casts > 0 && (st.casts - last_open_cast) >= cfg.open_every);
                    bool trash_due = s_req_trash ||
                        (cfg.trash_every > 0 && st.casts > 0 && (st.casts - last_trash_cast) >= cfg.trash_every);

                    if (lure_due) {
                        s_req_lure = false;
                        last_lure_ms = now_ms();
                        set_state(FISH_LURE);
                        if (usb_hid_tap_combo(cfg.lure_key, rand_range(35, 65))) {
                            if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                                s_stats.lures++;
                                xSemaphoreGive(s_engine_mtx);
                            }
                            wifi_udp_push_event("lure", g_audio_level, g_audio_peak, 0);
                        }
                        target_wait_ms = rand_range(5400, 6200); // Wait for 5s lure cast bar
                        state_ts = now_ms();
                        break;
                    }
                    if (open_due) {
                        s_req_open = false;
                        last_open_cast = st.casts;
                        set_state(FISH_OPEN_ITEMS);
                        if (usb_hid_tap_combo(cfg.open_key, rand_range(35, 65))) {
                            if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                                s_stats.opens++;
                                xSemaphoreGive(s_engine_mtx);
                            }
                            wifi_udp_push_event("open", g_audio_level, g_audio_peak, 0);
                        }
                        target_wait_ms = rand_range(1200, 1800);
                        state_ts = now_ms();
                        break;
                    }
                    if (trash_due) {
                        s_req_trash = false;
                        last_trash_cast = st.casts;
                        set_state(FISH_TRASH);
                        if (usb_hid_tap_combo(cfg.trash_key, rand_range(35, 65))) {
                            if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                                s_stats.trashes++;
                                xSemaphoreGive(s_engine_mtx);
                            }
                            wifi_udp_push_event("trash", g_audio_level, g_audio_peak, 0);
                        }
                        target_wait_ms = rand_range(900, 1400);
                        state_ts = now_ms();
                        break;
                    }

                    uint32_t hold = rand_range(30, 65);
                    if (usb_hid_tap_combo(cfg.cast_key, hold)) {
                        if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                            s_stats.casts++;
                            s_stats.run_casts++;
                            s_stats.state = FISH_COOLDOWN;
                            xSemaphoreGive(s_engine_mtx);
                        }
                        g_sustain_hits = 0;
                        cast_start_ms = now_ms();
                        state_ts = cast_start_ms;
                        wifi_udp_push_event("cast", g_audio_level, g_audio_peak, 0);
                    }
                    break;
                }
                case FISH_LURE:
                case FISH_OPEN_ITEMS:
                case FISH_TRASH: {
                    if ((t - state_ts) >= target_wait_ms) {
                        set_state(FISH_CASTING);
                        state_ts = t;
                    }
                    break;
                }
                case FISH_COOLDOWN: {
                    if ((t - state_ts) >= cfg.cast_ignore_ms) {
                        g_sustain_hits = 0;
                        set_state(FISH_LISTENING);
                        state_ts = t;
                    }
                    break;
                }
                case FISH_LISTENING: {
                    if (g_sustain_hits >= BITE_SUSTAIN_WINDOWS) {
                        uint32_t elapsed = t - cast_start_ms;
                        target_wait_ms = rand_range(240, 520);
                        set_state(FISH_BITE_DELAY);
                        state_ts = t;
                        wifi_udp_push_event("bite", g_audio_level, g_audio_peak, elapsed);
                    } else if ((t - state_ts) >= cfg.max_listen_ms) {
                        uint32_t elapsed = t - cast_start_ms;
                        if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                            s_stats.timeouts++;
                            s_stats.state = FISH_RECAST_PAUSE;
                            xSemaphoreGive(s_engine_mtx);
                        }
                        target_wait_ms = rand_range(800, 1500);
                        state_ts = t;
                        wifi_udp_push_event("timeout", g_audio_level, g_audio_peak, elapsed);
                    }
                    break;
                }
                case FISH_BITE_DELAY: {
                    if ((t - state_ts) >= target_wait_ms) {
                        uint32_t hold = rand_range(30, 65);
                        uint32_t elapsed = now_ms() - cast_start_ms;
                        if (usb_hid_tap_combo(cfg.interact_key, hold)) {
                            if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(50)) == pdTRUE) {
                                s_stats.catches++;
                                s_stats.run_catches++;
                                xSemaphoreGive(s_engine_mtx);
                            }
                            wifi_udp_push_event("reel", g_audio_level, g_audio_peak, elapsed);
                        }
                        target_wait_ms = rand_range(1300, 2500);
                        set_state(FISH_RECAST_PAUSE);
                        state_ts = now_ms();
                    }
                    break;
                }
                case FISH_RECAST_PAUSE: {
                    if ((t - state_ts) >= target_wait_ms) {
                        set_state(FISH_CASTING);
                        state_ts = t;
                    }
                    break;
                }
                default:
                    set_state(FISH_CASTING);
                    break;
            }
        }

        // Update LCD (~20 FPS) with Fishing / Combat auto-switch + Screensaver & Sleep
        if ((t - last_lcd_ms) >= 50) {
            last_lcd_ms = t;
            char ip_buf[20] = "";
            wifi_udp_get_ip(ip_buf, sizeof(ip_buf));
            wifi_prov_status_t wst;
            wifi_prov_get_status(&wst);
            // 失敗時附上 ESP-IDF 斷線代碼（例如 201 找不到、202 密碼、210 加密不相容）
            char wifi_note_buf[20] = "";
            const char *wifi_note = NULL;
            switch (wst.state) {
                case WIFI_PROV_NO_CONFIG:  wifi_note = "WIFI:NOT SET"; break;
                case WIFI_PROV_CONNECTING: wifi_note = "WIFI:CONNECT.."; break;
                case WIFI_PROV_FAIL_NO_AP:
                    snprintf(wifi_note_buf, sizeof(wifi_note_buf), "WIFI:NO AP %u", wst.last_reason);
                    wifi_note = wifi_note_buf; break;
                case WIFI_PROV_FAIL_AUTH:
                    snprintf(wifi_note_buf, sizeof(wifi_note_buf), "WIFI:BAD PW %u", wst.last_reason);
                    wifi_note = wifi_note_buf; break;
                case WIFI_PROV_FAIL_OTHER:
                    snprintf(wifi_note_buf, sizeof(wifi_note_buf), "WIFI:FAIL %u", wst.last_reason);
                    wifi_note = wifi_note_buf; break;
                default: break;
            }
            const char *setup_reason = "NO WIFI CONFIG";
            if (wst.state == WIFI_PROV_FAIL_NO_AP) setup_reason = "ERR:NO AP FOUND";
            else if (wst.state == WIFI_PROV_FAIL_AUTH) setup_reason = "ERR:WRONG PASS";
            else if (wst.state == WIFI_PROV_FAIL_OTHER || wst.state == WIFI_PROV_CONNECTING) setup_reason = "ERR:CONNECT FAIL";
            fish_engine_get_stats(&st);

            lcd_power_cfg_t pcfg;
            lcd_view_mode_t view_mode = LCD_VIEW_FISHING;
            uint32_t last_act = t;
            lcd_combat_state_t cst = {0};

            if (xSemaphoreTake(s_engine_mtx, pdMS_TO_TICKS(30)) == pdTRUE) {
                if (st.armed) {
                    s_last_activity_ms = t;
                    s_screensaver_active = false;
                    s_lcd_view = LCD_VIEW_FISHING;
                }
                pcfg = s_power_cfg;
                view_mode = s_lcd_view;
                last_act = s_last_activity_ms;
                if (view_mode == LCD_VIEW_COMBAT) {
                    cst.usb_mounted = tud_mounted();
                    cst.ip_str = ip_buf;
                    snprintf(cst.spec, sizeof(cst.spec), "%s", s_combat_spec);
                    snprintf(cst.mode, sizeof(cst.mode), "%s", s_combat_mode);
                    snprintf(cst.state, sizeof(cst.state), "%s", s_combat_state);
                    snprintf(cst.last_action, sizeof(cst.last_action), "%s", s_combat_action);
                    snprintf(cst.last_key, sizeof(cst.last_key), "%s", s_combat_key);
                    cst.key_count = s_combat_key_count;
                    cst.hid_count = s_combat_hid_count;
                    cst.udp_count = s_combat_udp_count;
                    cst.rate_per_sec = compute_hid_rate_locked(t);
                    cst.idle_identity = (t - s_last_cmd_ms) >= 3000U;
                    format_key_history_locked(cst.key_history, sizeof(cst.key_history));
                    uint32_t age = (s_last_key_ms > 0 && t >= s_last_key_ms) ? (t - s_last_key_ms) : 9999U;
                    cst.key_age_ms = (age > 60000U) ? 60000U : (uint16_t)age;
                    snprintf(cst.dps_summary, sizeof(cst.dps_summary), "%s", s_combat_summary);
                    if (s_summary_fullscreen && s_summary_line_count > 0) {
                        int32_t rem = (int32_t)(s_summary_until_ms - t);
                        if (rem > 0) {
                            cst.summary_fullscreen = true;
                            cst.summary_line_count = s_summary_line_count;
                            for (uint8_t i = 0; i < 4; i++) {
                                snprintf(cst.summary_lines[i], sizeof(cst.summary_lines[i]), "%s", s_summary_lines[i]);
                            }
                            cst.summary_rem_sec = (uint8_t)(((uint32_t)rem + 999U) / 1000U);
                        } else {
                            s_summary_fullscreen = false;
                        }
                    }
                    cst.style = s_lcd_style;
                }
                xSemaphoreGive(s_engine_mtx);
            } else {
                pcfg = s_power_cfg;
            }

            uint32_t idle_ms = t - last_act;
            // 設定熱點開著時固定顯示設定畫面（不進螢保／睡眠），方便看熱點密碼
            bool show_setup = wst.ap_active && !st.armed && view_mode == LCD_VIEW_FISHING;
            bool should_sleep = !show_setup && !st.armed && pcfg.sleep_enabled && pcfg.sleep_seconds > 0 &&
                                idle_ms >= (pcfg.sleep_seconds * 1000UL);
            bool should_saver = !show_setup && !st.armed && !should_sleep && pcfg.screensaver_enabled &&
                                pcfg.screensaver_seconds > 0 &&
                                idle_ms >= (pcfg.screensaver_seconds * 1000UL);

            if (show_setup) {
                lcd_ui_set_sleep(false);
                s_screensaver_active = false;
                lcd_ui_render_setup(wst.ap_ssid, wst.ap_pass, setup_reason);
            } else if (should_sleep) {
                s_screensaver_active = false;
                lcd_ui_set_sleep(true);
            } else if (should_saver) {
                lcd_ui_set_sleep(false);
                s_screensaver_active = true;
                lcd_ui_render_screensaver(t, ip_buf);
            } else {
                lcd_ui_set_sleep(false);
                s_screensaver_active = false;
                if (view_mode == LCD_VIEW_COMBAT) {
                    lcd_ui_render_combat(&cst);
                } else {
                    lcd_ui_state_t ui = {
                        .usb_mounted = tud_mounted(),
                        .audio_streaming = usb_audio_is_streaming(),
                        .armed = st.armed,
                        .state_label = fish_state_name(st.state),
                        .ip_str = ip_buf,
                        .wifi_note = wifi_note,
                        .level = st.level,
                        .peak = st.peak,
                        .threshold = cfg.threshold,
                        .casts = st.casts,
                        .catches = st.catches,
                    };
                    lcd_ui_render(&ui);
                }
            }
        }

        // Periodic heartbeat to Python every 2s so VU/stats stay live even in IDLE
        if ((t - last_hb_ms) >= 2000) {
            last_hb_ms = t;
            wifi_udp_push_event("heartbeat", g_audio_level, g_audio_peak, 0);
        }

        vTaskDelay(pdMS_TO_TICKS(15));
    }
}
