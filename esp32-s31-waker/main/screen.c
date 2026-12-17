#include "screen.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "freertos/semphr.h"
#include "driver/i2c_master.h"
#include "driver/ledc.h"
#include "esp_attr.h"
#include "esp_lcd_panel_ops.h"
#include "esp_lcd_panel_rgb.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_random.h"
#include "esp_timer.h"
#include "nvs.h"
#include "pc_screen.h"
#include "pc_audio.h"
#include "ui_font.h"

#define W 1024
#define H 600
#define PIN_BL 52
#define SAVER_MOVE_MS 20000
#define NVS_NS "screen"

#define RGB(r, g, b) (uint16_t)((((r) & 0xF8) << 8) | (((g) & 0xFC) << 3) | ((b) >> 3))
#define C_BG RGB(11, 13, 16)
#define C_LINE RGB(40, 46, 56)
#define C_TEXT RGB(236, 240, 245)
#define C_SUB RGB(150, 160, 174)
#define C_BLUE RGB(79, 179, 255)
#define C_GREEN RGB(88, 214, 141)
#define C_YELLOW RGB(255, 200, 72)

static const char *TAG = "screen";
static const screen_cfg_t CFG_DEFAULT = { .saver_s = 60, .off_s = 600, .bright = 70, .dim = 12 };

static esp_lcd_panel_handle_t s_panel;
#define NFB 3
static uint16_t *s_fb[NFB];
static int s_back;                       // 下一張要畫的緩衝，前一張就是目前顯示的
static TaskHandle_t s_ui;
static SemaphoreHandle_t s_fb_lock;      // 畫面內容：換頁與截圖互斥
static SemaphoreHandle_t s_switched;     // 面板真的換到新畫面時給
static i2c_master_dev_handle_t s_touch;
static screen_info_fn s_info;

static portMUX_TYPE s_mux = portMUX_INITIALIZER_UNLOCKED;
static screen_cfg_t s_cfg;
static int s_request = -1;               // 外部要求切換到的模式
static char s_notice[64];
static int64_t s_notice_until;
static volatile screen_mode_t s_mode = SCREEN_STATUS;
static int s_bl_now;                     // 目前背光（千分比）

// ---------- 繪圖 ----------

static void fill(uint16_t *fb, int x, int y, int w, int h, uint16_t c)
{
    for (int j = y < 0 ? 0 : y; j < y + h && j < H; j++) {
        uint16_t *p = fb + j * W;
        for (int i = x < 0 ? 0 : x; i < x + w && i < W; i++) p[i] = c;
    }
}

static inline uint16_t blend(uint16_t bg, uint16_t fg, int a)   // a 0~15
{
    int r = ((bg >> 11) * (15 - a) + (fg >> 11) * a) / 15;
    int g = (((bg >> 5) & 63) * (15 - a) + ((fg >> 5) & 63) * a) / 15;
    int b = ((bg & 31) * (15 - a) + (fg & 31) * a) / 15;
    return (uint16_t)(r << 11 | g << 5 | b);
}

static uint32_t next_cp(const char **s)
{
    const uint8_t *p = (const uint8_t *)*s;
    uint32_t c = *p++;
    int more = c >= 0xF0 ? 3 : c >= 0xE0 ? 2 : c >= 0xC0 ? 1 : 0;
    if (more) c &= 0x3F >> more;
    while (more-- && (*p & 0xC0) == 0x80) c = c << 6 | (*p++ & 0x3F);
    *s = (const char *)p;
    return c;
}

static const ui_glyph_t *glyph(const ui_font_t *f, uint32_t cp)
{
    int lo = 0, hi = f->count - 1;
    while (lo <= hi) {
        int m = (lo + hi) / 2;
        if (f->glyphs[m].cp == cp) return &f->glyphs[m];
        if (f->glyphs[m].cp < cp) lo = m + 1; else hi = m - 1;
    }
    return NULL;
}

static int text_w(const ui_font_t *f, const char *s)
{
    int w = 0;
    while (*s) {
        const ui_glyph_t *g = glyph(f, next_cp(&s));
        if (g) w += g->adv;
    }
    return w;
}

// y 是行的上緣
static int text(uint16_t *fb, const ui_font_t *f, int x, int y, const char *s, uint16_t color)
{
    while (*s) {
        const ui_glyph_t *g = glyph(f, next_cp(&s));
        if (!g) continue;
        const uint8_t *d = f->bits + g->off;
        for (int j = 0; j < g->h; j++) {
            int py = y + g->dy + j;
            for (int i = 0; i < g->w; i++) {
                int n = j * g->w + i;
                int a = n & 1 ? d[n >> 1] & 15 : d[n >> 1] >> 4;
                int px = x + g->dx + i;
                if (a && px >= 0 && px < W && py >= 0 && py < H) {
                    uint16_t *p = fb + py * W + px;
                    *p = blend(*p, color, a);
                }
            }
        }
        x += g->adv;
    }
    return x;
}

static bool IRAM_ATTR on_switched(esp_lcd_panel_handle_t p, const esp_lcd_rgb_panel_event_data_t *e, void *ctx)
{
    BaseType_t hp = pdFALSE;
    xSemaphoreGiveFromISR(s_switched, &hp);
    return hp == pdTRUE;
}

// 取得可以畫的緩衝（三張輪流）。present() 保證前一次已經換完，面板只會在掃最近兩張，這張一定空著
static uint16_t *back_fb(void)
{
    return s_fb[s_back];
}

static void present(void)
{
    if (xSemaphoreTake(s_switched, pdMS_TO_TICKS(100)) != pdTRUE) ESP_LOGW(TAG, "沒等到換頁完成");
    esp_lcd_panel_draw_bitmap(s_panel, 0, 0, W, H, s_fb[s_back]);
    s_back = (s_back + 1) % NFB;
}

// ---------- 背光 ----------

static void bl_write(int permille)
{
    s_bl_now = permille;
    ledc_set_duty(LEDC_LOW_SPEED_MODE, LEDC_CHANNEL_1, permille * 1023 / 1000);
    ledc_update_duty(LEDC_LOW_SPEED_MODE, LEDC_CHANNEL_1);
}

static void bl_fade(int permille, int ms)
{
    int from = s_bl_now, steps = ms / 15;
    for (int i = 1; i <= steps; i++) {
        bl_write(from + (permille - from) * i / steps);
        vTaskDelay(pdMS_TO_TICKS(15));
    }
    bl_write(permille);
}

// ---------- 觸控（GT911） ----------

static i2c_master_bus_handle_t s_i2c;    // 觸控與音效晶片共用

static bool touch_init(void)
{
    i2c_master_bus_config_t bc = {
        .i2c_port = I2C_NUM_0, .sda_io_num = 2, .scl_io_num = 3,
        .clk_source = I2C_CLK_SRC_DEFAULT, .glitch_ignore_cnt = 7,
        .flags.enable_internal_pullup = true,
    };
    if (i2c_new_master_bus(&bc, &s_i2c) != ESP_OK) return false;
    const uint8_t addrs[] = { 0x5D, 0x14 };
    for (int i = 0; i < 2; i++) {
        if (i2c_master_probe(s_i2c, addrs[i], 50) != ESP_OK) continue;
        i2c_device_config_t dc = { .device_address = addrs[i], .scl_speed_hz = 400000 };
        if (i2c_master_bus_add_device(s_i2c, &dc, &s_touch) == ESP_OK) {
            ESP_LOGI(TAG, "觸控 GT911 位址 0x%02X", addrs[i]);
            return true;
        }
    }
    return false;
}

static volatile bool s_touch_now;        // 手指正按著
static volatile bool s_touch_seen;       // 上次主迴圈之後有按過（很快的一下也不漏）
static void ui_wake(void);

// 每 10 ms 讀一次第一根手指。副屏顯示中按下才送給電腦；其他頁面按下只用來喚醒，放開前都不送
static void touch_task(void *arg)
{
    const uint8_t reg[2] = { 0x81, 0x4E }, clr[3] = { 0x81, 0x4E, 0 };
    bool down = false, to_pc = false;
    int x = 0, y = 0;
    int64_t seen = 0;
    for (;;) {
        vTaskDelay(pdMS_TO_TICKS(10));
        uint8_t d[6];                    // 狀態、編號、X 低高、Y 低高
        int64_t now = esp_timer_get_time();
        bool fresh = i2c_master_transmit_receive(s_touch, reg, 2, d, sizeof(d), 20) == ESP_OK && (d[0] & 0x80);
        bool press = down;
        int nx = x, ny = y;
        if (fresh) {
            i2c_master_transmit(s_touch, clr, 3, 20);
            seen = now;
            press = (d[0] & 0x0F) > 0;
            if (press) {
                nx = d[2] | d[3] << 8;
                ny = d[4] | d[5] << 8;
                nx = nx >= W ? W - 1 : nx;
                ny = ny >= H ? H - 1 : ny;
            }
        } else if (down && now - seen > 200000) {
            press = false;               // 按著時晶片會一直回報，沒消息就當作放開
        }
        if (press && !down) {
            to_pc = s_mode == SCREEN_PC;
            s_touch_seen = true;
        }
        if (to_pc && (press != down || (press && (nx != x || ny != y)))) pc_screen_touch(nx, ny, press);
        if (press != down) ui_wake();
        x = nx;
        y = ny;
        down = s_touch_now = press;
    }
}

// ---------- 頁面 ----------

static bool now_text(char *hm, size_t n1, char *date, size_t n2)
{
    static const char *WD[] = { "日", "一", "二", "三", "四", "五", "六" };
    time_t t = time(NULL);
    struct tm tm;
    localtime_r(&t, &tm);
    if (tm.tm_year < 125) {      // 還沒對時
        snprintf(hm, n1, "--:--");
        snprintf(date, n2, "等待網路對時");
        return false;
    }
    snprintf(hm, n1, "%02d:%02d", tm.tm_hour, tm.tm_min);
    snprintf(date, n2, "%d月%d日 週%s", tm.tm_mon + 1, tm.tm_mday, WD[tm.tm_wday]);
    return true;
}

static void row(uint16_t *fb, int y, const char *name, const char *value, bool ok)
{
    text(fb, &FONT_TEXT, 64, y, name, C_SUB);
    text(fb, &FONT_TEXT, 250, y, ok ? "✓" : "！", ok ? C_GREEN : C_YELLOW);
    text(fb, &FONT_TEXT, 300, y, value, C_TEXT);
}

static void draw_status(uint16_t *fb, const screen_info_t *in, const char *hm, const char *date, const char *notice)
{
    char v[96];
    fill(fb, 0, 0, W, H, C_BG);
    text(fb, &FONT_CLOCK, 56, 24, hm, C_TEXT);
    text(fb, &FONT_TEXT, W - 64 - text_w(&FONT_TEXT, "開機板"), 64, "開機板", C_BLUE);
    text(fb, &FONT_TEXT, W - 64 - text_w(&FONT_TEXT, date), 116, date, C_SUB);
    fill(fb, 64, 254, W - 128, 2, C_LINE);

    if (in->setup_ap) snprintf(v, sizeof(v), "連熱點 S31-Waker 後開 192.168.4.1");
    else if (in->wifi_up) snprintf(v, sizeof(v), "已連線 %s", in->ip);
    else snprintf(v, sizeof(v), "連線中…");
    row(fb, 286, "Wi-Fi", v, in->wifi_up);
    row(fb, 350, "網孔", !in->eth_ok ? "網路晶片無法使用" : in->eth_link ? "已接上基座" : "沒有接網路線", in->eth_link);
    if (in->target_set) snprintf(v, sizeof(v), "%s", in->target);
    else snprintf(v, sizeof(v), "還不知道，電腦開著接上基座就會自動記住");
    row(fb, 414, "喚醒目標", v, in->target_set);

    if (notice[0]) text(fb, &FONT_TEXT, 64, 514, notice, C_BLUE);
    else text(fb, &FONT_TEXT, 64, 514, "沒有操作會自動變暗，碰一下螢幕就亮", C_SUB);
}

// 全黑底，只有時鐘和日期；每次位置不同，沒有任何固定不動的圖案
static void draw_saver(uint16_t *fb, const screen_info_t *in, const char *hm, const char *date, int x, int y)
{
    fill(fb, 0, 0, W, H, 0);
    text(fb, &FONT_CLOCK, x, y, hm, C_SUB);
    const char *warn = in->setup_ap ? "還沒設定 Wi-Fi" : !in->wifi_up ? "Wi-Fi 連線中…" : "";
    text(fb, &FONT_TEXT, x + 8, y + FONT_CLOCK.line, warn[0] ? warn : date, warn[0] ? C_YELLOW : RGB(90, 98, 110));
}

static void pick_pos(int block_w, int *x, int *y)
{
    int ox = *x, oy = *y, mx = W - block_w - 24, my = H - FONT_CLOCK.line - FONT_TEXT.line - 24;
    for (int i = 0; i < 20; i++) {
        *x = 24 + esp_random() % (mx - 24);
        *y = 24 + esp_random() % (my - 24);
        if (abs(*x - ox) > 120 || abs(*y - oy) > 120) return;   // 至少移開一段距離
    }
}

static void ui_task(void *arg)
{
    int64_t last_input = esp_timer_get_time(), moved = 0;
    int sx = 0, sy = 0;
    bool force = true;
    uint32_t pc_seq = 0;
    struct { screen_info_t in; char hm[8]; char date[40]; char notice[64]; } shown = { 0 }, cur;

    for (;;) {
        int64_t now = esp_timer_get_time();
        portENTER_CRITICAL(&s_mux);
        screen_cfg_t c = s_cfg;
        int req = s_request;
        s_request = -1;
        portEXIT_CRITICAL(&s_mux);

        bool t = s_touch_now || s_touch_seen;
        s_touch_seen = false;
        bool pc = pc_screen_active();
        if (t || (pc && !pc_screen_idle())) last_input = now;

        // 決定模式：只由「多久沒操作」算出來，指令則是把時間撥到對應的位置
        if (req == SCREEN_STATUS) last_input = now;
        else if (req == SCREEN_SAVER) last_input = now - c.saver_s * 1000000LL;
        else if (req == SCREEN_OFF) last_input = now - (c.off_s ? c.off_s : 86400) * 1000000LL;
        int64_t idle = (now - last_input) / 1000000;
        screen_mode_t want = req == SCREEN_OFF || (c.off_s && idle >= c.off_s) ? SCREEN_OFF
                           : s_mode == SCREEN_OFF && !c.off_s && idle >= 86400 ? SCREEN_OFF
                           : idle >= c.saver_s ? SCREEN_SAVER : pc ? SCREEN_PC : SCREEN_STATUS;

        if (want != s_mode) {
            static const char *NAME[] = { "狀態頁", "螢幕保護", "關背光", "電腦副屏" };
            bl_fade(0, want == SCREEN_STATUS || want == SCREEN_PC ? 0 : 400);
            ESP_LOGI(TAG, "螢幕：%s → %s", NAME[s_mode], NAME[want]);
            s_mode = want;
            force = true;
            moved = 0;
        }

        memset(&cur, 0, sizeof(cur));
        s_info(&cur.in);
        now_text(cur.hm, sizeof(cur.hm), cur.date, sizeof(cur.date));
        portENTER_CRITICAL(&s_mux);
        if (now < s_notice_until) memcpy(cur.notice, s_notice, sizeof(cur.notice));
        portEXIT_CRITICAL(&s_mux);

        if (s_mode == SCREEN_PC) {
            uint32_t seq = pc_screen_seq();
            if (force || seq != pc_seq) {
                xSemaphoreTake(s_fb_lock, portMAX_DELAY);
                if (pc_screen_decode(back_fb())) present();
                xSemaphoreGive(s_fb_lock);
                pc_seq = seq;
            }
            if (s_bl_now != c.bright * 10) bl_fade(c.bright * 10, 150);
        } else if (s_mode == SCREEN_STATUS) {
            if (force || memcmp(&cur, &shown, sizeof(cur)) != 0) {
                xSemaphoreTake(s_fb_lock, portMAX_DELAY);
                draw_status(back_fb(), &cur.in, cur.hm, cur.date, cur.notice);
                present();
                xSemaphoreGive(s_fb_lock);
            }
            if (s_bl_now != c.bright * 10) bl_fade(c.bright * 10, 150);
        } else if (s_mode == SCREEN_SAVER) {
            bool move = now - moved > SAVER_MOVE_MS * 1000LL;
            if (force || move || memcmp(&cur, &shown, sizeof(cur)) != 0) {
                if (move) {
                    bl_fade(0, 500);
                    int tw = text_w(&FONT_CLOCK, cur.hm), dw = text_w(&FONT_TEXT, "12月31日 週三") + 8;
                    pick_pos(tw > dw ? tw : dw, &sx, &sy);
                    moved = now;
                    ESP_LOGI(TAG, "時鐘移到 (%d, %d)", sx, sy);
                }
                xSemaphoreTake(s_fb_lock, portMAX_DELAY);
                draw_saver(back_fb(), &cur.in, cur.hm, cur.date, sx, sy);
                present();
                xSemaphoreGive(s_fb_lock);
            }
            if (s_bl_now != c.dim * 10) bl_fade(c.dim * 10, 500);
        } else if (force) {
            xSemaphoreTake(s_fb_lock, portMAX_DELAY);
            fill(back_fb(), 0, 0, W, H, 0);
            present();
            xSemaphoreGive(s_fb_lock);
        }
        shown = cur;
        force = false;
        ulTaskNotifyTake(pdTRUE, pdMS_TO_TICKS(40));    // 電腦有新畫面時立刻醒來
    }
}

static void ui_wake(void)
{
    if (s_ui) xTaskNotifyGive(s_ui);
}

// ---------- 設定與對外介面 ----------

static screen_cfg_t clamp_cfg(screen_cfg_t c)
{
    if (c.saver_s < 10) c.saver_s = 10;
    if (c.saver_s > 3600) c.saver_s = 3600;
    if (c.off_s > 86400) c.off_s = 86400;
    if (c.off_s && c.off_s <= c.saver_s) c.off_s = c.saver_s + 10;
    if (c.bright < 5) c.bright = 5;
    if (c.bright > 100) c.bright = 100;
    if (c.dim < 1) c.dim = 1;
    if (c.dim > 40) c.dim = 40;
    return c;
}

static void load_cfg(void)
{
    s_cfg = CFG_DEFAULT;
    nvs_handle_t h;
    if (nvs_open(NVS_NS, NVS_READONLY, &h) != ESP_OK) return;
    nvs_get_u16(h, "saver_s", &s_cfg.saver_s);
    nvs_get_u32(h, "off_s", &s_cfg.off_s);
    nvs_get_u8(h, "bright", &s_cfg.bright);
    nvs_get_u8(h, "dim", &s_cfg.dim);
    nvs_close(h);
    s_cfg = clamp_cfg(s_cfg);
}

screen_cfg_t screen_get_cfg(void)
{
    portENTER_CRITICAL(&s_mux);
    screen_cfg_t c = s_cfg;
    portEXIT_CRITICAL(&s_mux);
    return c;
}

screen_cfg_t screen_set_cfg(screen_cfg_t c)
{
    c = clamp_cfg(c);
    portENTER_CRITICAL(&s_mux);
    s_cfg = c;
    portEXIT_CRITICAL(&s_mux);
    nvs_handle_t h;
    if (nvs_open(NVS_NS, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_u16(h, "saver_s", c.saver_s);
        nvs_set_u32(h, "off_s", c.off_s);
        nvs_set_u8(h, "bright", c.bright);
        nvs_set_u8(h, "dim", c.dim);
        nvs_commit(h);
        nvs_close(h);
    }
    return c;
}

screen_mode_t screen_mode(void) { return s_mode; }

const char *screen_mode_name(void)
{
    static const char *N[] = { "status", "saver", "off", "pc" };
    return N[s_mode];
}

void screen_show(screen_mode_t m)
{
    portENTER_CRITICAL(&s_mux);
    s_request = m;
    portEXIT_CRITICAL(&s_mux);
}

void screen_notice(const char *msg)
{
    portENTER_CRITICAL(&s_mux);
    strlcpy(s_notice, msg, sizeof(s_notice));
    s_notice_until = esp_timer_get_time() + 20 * 1000000LL;
    s_request = SCREEN_STATUS;
    portEXIT_CRITICAL(&s_mux);
}

esp_err_t screen_bmp_handler(httpd_req_t *req)
{
    if (!s_fb_lock) return httpd_resp_send_500(req);
    uint8_t head[66] = { 'B', 'M' };
    uint32_t v[] = { 66 + W * H * 2, 0, 66, 40, W, (uint32_t)-H, 1 | 16 << 16, 3, W * H * 2, 0, 0, 0, 0, 0xF800, 0x07E0, 0x001F };
    memcpy(head + 2, v, sizeof(v));
    httpd_resp_set_type(req, "image/bmp");
    // 先複製再慢慢傳，網路慢也不會卡住換頁與螢幕保護
    char *p = heap_caps_malloc(W * H * 2, MALLOC_CAP_SPIRAM);
    if (!p) return httpd_resp_send_500(req);
    xSemaphoreTake(s_fb_lock, portMAX_DELAY);
    memcpy(p, s_fb[(s_back + NFB - 1) % NFB], W * H * 2);
    xSemaphoreGive(s_fb_lock);
    esp_err_t r = httpd_resp_send_chunk(req, (char *)head, sizeof(head));
    for (int off = 0; r == ESP_OK && off < W * H * 2; off += 8192) {
        int n = W * H * 2 - off;
        r = httpd_resp_send_chunk(req, p + off, n > 8192 ? 8192 : n);
    }
    free(p);
    return r == ESP_OK ? httpd_resp_send_chunk(req, NULL, 0) : r;
}

esp_err_t screen_start(screen_info_fn info)
{
    s_info = info;
    load_cfg();

    // 先把背光關著，畫好第一張再亮，避免開機閃雜訊
    ledc_timer_config_t lt = { .speed_mode = LEDC_LOW_SPEED_MODE, .duty_resolution = LEDC_TIMER_10_BIT,
                               .timer_num = LEDC_TIMER_1, .freq_hz = 20000, .clk_cfg = LEDC_AUTO_CLK };
    ledc_channel_config_t lc = { .gpio_num = PIN_BL, .speed_mode = LEDC_LOW_SPEED_MODE,
                                 .channel = LEDC_CHANNEL_1, .timer_sel = LEDC_TIMER_1, .duty = 0 };
    esp_err_t r = ledc_timer_config(&lt);
    if (r == ESP_OK) r = ledc_channel_config(&lc);
    if (r != ESP_OK) return r;

    // 接腳與時序照廠商出廠程式（JC1060F570C_I_W_Y）
    esp_lcd_rgb_panel_config_t pc = {
        .clk_src = LCD_CLK_SRC_DEFAULT,
        .timings = {
            .pclk_hz = 34000000, .h_res = W, .v_res = H,
            .hsync_pulse_width = 24, .hsync_back_porch = 160, .hsync_front_porch = 136,
            .vsync_pulse_width = 1, .vsync_back_porch = 23, .vsync_front_porch = 11,
            .flags.pclk_active_neg = true,
        },
        .data_width = 16,
        .in_color_format = LCD_COLOR_FMT_RGB565,
        .out_color_format = LCD_COLOR_FMT_RGB565,
        .num_fbs = NFB,
        .dma_burst_size = 64,
        .hsync_gpio_num = 44, .vsync_gpio_num = 45, .de_gpio_num = 43, .pclk_gpio_num = 40, .disp_gpio_num = -1,
        .data_gpio_nums = { 36, 37, 38, 39, 46, 7, 35, 48, 49, 50, 51, 4, 5, 0, 1, 6 },
        .flags.fb_in_psram = true,
    };
    for (int i = 0; i < NFB; i++) {
        s_fb[i] = heap_caps_aligned_calloc(128, 1, PC_SCREEN_FB_BYTES, MALLOC_CAP_SPIRAM | MALLOC_CAP_DMA);
        if (!s_fb[i]) return ESP_ERR_NO_MEM;
        pc.user_fbs[i] = s_fb[i];
    }
    s_switched = xSemaphoreCreateBinary();
    if (!s_switched) return ESP_ERR_NO_MEM;
    xSemaphoreGive(s_switched);
    r = esp_lcd_new_rgb_panel(&pc, &s_panel);
    if (r != ESP_OK) return r;
    esp_lcd_rgb_panel_event_callbacks_t cb = { .on_frame_buf_complete = on_switched };
    esp_lcd_rgb_panel_register_event_callbacks(s_panel, &cb, NULL);
    esp_lcd_panel_reset(s_panel);
    r = esp_lcd_panel_init(s_panel);
    if (r != ESP_OK) return r;
    s_back = 1;
    s_fb_lock = xSemaphoreCreateMutex();

    bool has_touch = touch_init();
    if (!has_touch) ESP_LOGW(TAG, "找不到觸控晶片，只能用指令喚醒螢幕");
    if (xTaskCreatePinnedToCore(ui_task, "ui", 6144, NULL, 19, &s_ui, 1) != pdPASS) return ESP_ERR_NO_MEM;
    r = pc_screen_start(ui_wake);
    if (has_touch && xTaskCreatePinnedToCore(touch_task, "touch", 3072, NULL, 6, NULL, 0) != pdPASS) return ESP_ERR_NO_MEM;
    esp_err_t ar = pc_audio_start(s_i2c);
    if (ar != ESP_OK) ESP_LOGW(TAG, "音效無法使用：%s", esp_err_to_name(ar));
    if (r != ESP_OK) ESP_LOGE(TAG, "電腦副屏無法使用：%s", esp_err_to_name(r));
    return ESP_OK;
}
