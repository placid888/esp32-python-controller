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
#include "app_mode.h"
#include "usb_hid.h"
#include "fish.h"
#include "guide.h"
#include "ota.h"
#include "ui_font.h"

#define W 1024
#define H 600
#define PIN_BL 52
#define SAVER_MOVE_MS 20000
#define NVS_NS "screen"
#define GUIDE_IDLE_S 1800                // 看攻略時手不在這塊螢幕上，晚一點才進螢幕保護
#define SWIPE_PX 80
#define HOLD3_US 800000                  // 副屏顯示中三指按住這麼久就進遊戲模式

#define RGB(r, g, b) (uint16_t)((((r) & 0xF8) << 8) | (((g) & 0xFC) << 3) | ((b) >> 3))
#define C_BG RGB(11, 13, 16)
#define C_LINE RGB(40, 46, 56)
#define C_CARD RGB(35, 41, 50)           // 顏色和主控台畫的控制台一樣
#define C_RAISED RGB(54, 63, 75)
#define C_WELL RGB(24, 28, 32)           // 面板是 565，這個值才不會偏綠
#define C_SOFT RGB(24, 52, 40)           // 開著的
#define C_DIM RGB(124, 134, 150)
#define C_KEY RGB(30, 35, 43)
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
static void (*s_wake_pc)(void);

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

// 圓角方塊；角落用 4×4 取樣讓邊緣平滑
static void round_rect(uint16_t *fb, int x, int y, int w, int h, int r, uint16_t c)
{
    if (r > w / 2) r = w / 2;
    if (r > h / 2) r = h / 2;
    fill(fb, x + r, y, w - 2 * r, h, c);
    fill(fb, x, y + r, r, h - 2 * r, c);
    fill(fb, x + w - r, y + r, r, h - 2 * r, c);
    for (int j = 0; j < r; j++) {
        for (int i = 0; i < r; i++) {
            int in = 0;
            for (int k = 0; k < 16; k++) {
                int dx = 8 * (r - i) - 2 * (k & 3) - 1, dy = 8 * (r - j) - 2 * (k >> 2) - 1;
                in += dx * dx + dy * dy <= 64 * r * r;
            }
            if (!in) continue;
            const int px[4] = { x + i, x + w - 1 - i, x + i, x + w - 1 - i }, py[4] = { y + j, y + j, y + h - 1 - j, y + h - 1 - j };
            for (int k = 0; k < 4; k++) {
                if (px[k] < 0 || px[k] >= W || py[k] < 0 || py[k] >= H) continue;
                uint16_t *p = fb + py[k] * W + px[k];
                *p = blend(*p, c, in > 15 ? 15 : in);
            }
        }
    }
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
static volatile uint32_t s_tap;           // 有按鈕的頁面按下的位置：bit0~11 X、12~23 Y、24~27 頁面、28~29 滑動（1 往右＝上一頁、2 往左＝下一頁）、31 有效
static volatile uint32_t s_press;        // 手指目前的位置（同上的 X、Y、有效），畫按下的樣子用
static void ui_wake(void);
#define FLOW_S 5                         // 連續這麼多秒，平均每秒有 FLOW_FPS 格新畫面，就當作在看影片
#define FLOW_FPS 5
#define HANDLE_MS 4000                   // 副屏上碰一下，選單圓鈕出現這麼久
#define MENU_MS 12000                    // 選單沒人碰就自己收起來
static volatile uint32_t s_handle_at;    // 最近一次碰副屏的時間（ms），0＝還沒碰過
static volatile bool s_menu;             // 副屏上的選單開著
static bool on_handle(int x, int y);
static uint32_t now_ms(void) { return (uint32_t)(esp_timer_get_time() / 1000) | 1; }
static bool handle_shown(void) { return s_handle_at && now_ms() - s_handle_at < HANDLE_MS; }

// 每 10 ms 讀一次第一根手指。副屏顯示中按下才送給電腦；其他頁面按下只用來喚醒，放開前都不送
static void touch_task(void *arg)
{
    const uint8_t reg[2] = { 0x81, 0x4E }, clr[3] = { 0x81, 0x4E, 0 };
    bool down = false, to_pc = false;
    int x = 0, y = 0, x0 = 0, y0 = 0;
    bool guide = false;                  // 這次按下是在攻略頁，放開時才判斷滑動或點
    int64_t seen = 0, hold3 = 0;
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
            screen_mode_t m = s_mode;
            if (to_pc) {
                bool mine = s_menu || (handle_shown() && on_handle(nx, ny));     // 點在我們的選單或圓鈕上，不送給電腦
                if (mine) {
                    to_pc = false;
                    s_tap = (uint32_t)nx | (uint32_t)ny << 12 | (uint32_t)m << 24 | 1u << 31;
                }
                s_handle_at = now_ms();
            }
            if (m == SCREEN_STATUS || m == SCREEN_GAME || m == SCREEN_SETTINGS || m == SCREEN_PHONE || m == SCREEN_PANEL) s_tap = (uint32_t)nx | (uint32_t)ny << 12 | (uint32_t)m << 24 | 1u << 31;
            guide = m == SCREEN_GUIDE;
            x0 = nx;
            y0 = ny;
        }
        if (!press && down && guide) {
            int dx = x - x0, dy = y - y0;
            uint32_t how = abs(dx) < SWIPE_PX || abs(dx) < abs(dy) ? 0 : dx > 0 ? 1 : 2;
            guide = false;
            if (how || (abs(dx) < SWIPE_PX && abs(dy) < SWIPE_PX))
                s_tap = (uint32_t)x0 | (uint32_t)y0 << 12 | (uint32_t)SCREEN_GUIDE << 24 | how << 28 | 1u << 31;
        }
        // 副屏整面都是電腦的觸控區，沒地方放按鈕，用三指按住切換
        int fingers = fresh ? d[0] & 0x0F : -1;
        if (to_pc && fingers >= 3) {
            if (down) pc_screen_touch(x, y, false);
            to_pc = false;
            hold3 = now;
        }
        if (hold3 && (!press || (fingers >= 0 && fingers < 3))) hold3 = 0;
        if (hold3 && now - hold3 > HOLD3_US) {
            hold3 = 0;
            app_mode_set(APP_MODE_GAME);
        }
        if (to_pc && (press != down || (press && (nx != x || ny != y)))) pc_screen_touch(nx, ny, press);
        s_press = press ? (uint32_t)nx | (uint32_t)ny << 12 | 1u << 31 : 0;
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

typedef struct { int x, y, w, h; } rect_t;

#define PTR_KEEP_US 700000               // 電腦這麼久沒再回報就收掉游標
static uint32_t s_ptr;                   // 電腦滑鼠的位置，最高位＝顯示中
static int s_ptr_wheel;
static int64_t s_ptr_at;
#define PC_KEEP_US 3000000               // 主控台這麼久沒來問，就當它沒開
static int s_ev_n, s_ev_page, s_ev_y;    // 任務清單上最近一次點選，由 s_mux 保護
static int64_t s_ev_at, s_ev_poll = -PC_KEEP_US;
static int64_t s_pc_at = -PC_KEEP_US;    // 主控台最近一次回報，由 s_mux 保護
static int s_pc_spk, s_spk_n;            // 電腦目前的喇叭：1 原本的、2 S31；在這裡按了幾次「切喇叭」
static panel_event_t s_pev;              // 控制台上最近一次點選，由 s_mux 保護
static int64_t s_pev_at, s_pev_poll = -PC_KEEP_US;
static bool s_pc_fight, s_want_guide;    // 主控台說戰鬥循環在跑；戰鬥畫面上按了「任務攻略」，由 s_mux 保護
static uint16_t *s_guide_base;           // 畫好的攻略頁或控制台，移動游標時不用重新解碼

static void draw_cursor(uint16_t *fb, int x, int y)
{
    static const char *A[] = { "X", "XX", "XoX", "XooX", "XoooX", "XooooX", "XoooooX", "XooooooX", "XoooooooX", "XooooooooX", "XoooooXXXX",
                               "XooXooX", "XoX XooX", "XX  XooX", "X    XooX", "     XooX", "      XX" };
    for (int j = 0; j < sizeof(A) / sizeof(A[0]); j++)
        for (int i = 0; A[j][i]; i++)
            if (A[j][i] != ' ' && x + i * 2 + 2 <= W && y + j * 2 + 2 <= H) fill(fb, x + i * 2, y + j * 2, 2, 2, A[j][i] == 'X' ? C_BG : C_TEXT);
}

static bool hit(rect_t r, int x, int y) { return x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h; }

static uint32_t s_draw_press;            // 這次重畫時手指的位置

#define RADIUS 14

static uint16_t pressed(rect_t r, uint16_t bg)
{
    return s_draw_press && hit(r, s_draw_press & 0xFFF, (s_draw_press >> 12) & 0xFFF) ? blend(bg, C_TEXT, 4) : bg;
}

static void button(uint16_t *fb, rect_t r, const char *s, uint16_t bg, uint16_t fg)
{
    round_rect(fb, r.x, r.y, r.w, r.h, RADIUS, pressed(r, bg));
    text(fb, &FONT_TEXT, r.x + (r.w - text_w(&FONT_TEXT, s)) / 2, r.y + (r.h - FONT_TEXT.line) / 2, s, fg);
}

// 告訴主控台：點了清單第 page 頁高度 y 的地方；page -1＝要看清單
static void tell_pc(int page, int y)
{
    portENTER_CRITICAL(&s_mux);
    s_ev_n++;
    s_ev_page = page;
    s_ev_y = y;
    s_ev_at = esp_timer_get_time();
    portEXIT_CRITICAL(&s_mux);
}

void screen_guide_event(int *n, int *page, int *y, int *age_ms)
{
    int64_t now = esp_timer_get_time();
    portENTER_CRITICAL(&s_mux);
    s_ev_poll = now;
    *n = s_ev_n;
    *page = s_ev_page;
    *y = s_ev_y;
    int64_t age = (now - s_ev_at) / 1000;
    portEXIT_CRITICAL(&s_mux);
    *age_ms = age > 600000 ? 600000 : age;
}

static void tell_panel(int x, int y)
{
    int v = guide_panel();
    portENTER_CRITICAL(&s_mux);
    s_pev.n++;
    s_pev.x = x;
    s_pev.y = y;
    s_pev.v = v;
    s_pev_at = esp_timer_get_time();
    portEXIT_CRITICAL(&s_mux);
}

void screen_panel_event(bool fight, bool guide, panel_event_t *e)
{
    int64_t now = esp_timer_get_time();
    portENTER_CRITICAL(&s_mux);
    s_pev_poll = now;
    s_pc_fight = fight;
    if (guide) s_want_guide = true;
    *e = s_pev;
    int64_t age = (now - s_pev_at) / 1000;
    portEXIT_CRITICAL(&s_mux);
    e->age_ms = age > 600000 ? 600000 : age;
    e->open = s_mode == SCREEN_PANEL;
}

void screen_note_pc(int spk)
{
    portENTER_CRITICAL(&s_mux);
    s_pc_at = esp_timer_get_time();
    s_pc_spk = spk;
    portEXIT_CRITICAL(&s_mux);
}

int screen_spk_taps(void) { return s_spk_n; }

// ---------- 主頁：副屏與遊戲模式同一個版面，按鈕位置不變 ----------

static const rect_t BTN_SCREEN = { 596, 18, 190, 72 };
static const rect_t BTN_GAME = { 794, 18, 190, 72 };
#define CELL(c, r) { 40 + (c) * 239, 336 + (r) * 128, 227, 116 }
static const rect_t BTN_FISH = CELL(0, 0), BTN_GUIDE = CELL(1, 0), BTN_PHONE = CELL(2, 0), BTN_RELEASE = CELL(3, 0);
static const rect_t BTN_WAKE = CELL(0, 1), BTN_SPK = CELL(1, 1), BTN_PANEL = CELL(2, 1), BTN_SET = CELL(3, 1);
static const rect_t BTN_LEAVE = { 812, 16, 172, 68 };      // 控制台右上角；頁面其他地方都是主控台畫的
static const rect_t BTN_MODE = { 776, 520, 232, 68 };      // 攻略頁右下角：一鍵切換模式
static const rect_t BTN_SIDE = { 528, 520, 232, 68 };      // 它的左邊：攻略頁是「任務清單」，清單頁是「離開」
static const rect_t BTN_PREV = { 40, 520, 146, 68 }, BTN_NEXT = { 370, 520, 146, 68 };     // 清單頁翻頁，中間是主控台畫的頁碼
static const rect_t BTN_HANDLE = { 10, 462, 68, 68 };      // 副屏上的選單圓鈕
#define MENU_CELL(c, r) { 232 + (c) * 286, 180 + (r) * 126, 274, 114 }
static const rect_t MENU_PANEL = MENU_CELL(0, 0), MENU_GAME = MENU_CELL(1, 0), MENU_SPK = MENU_CELL(0, 1), MENU_BACK = MENU_CELL(1, 1);
static const rect_t ROW_LINK = { 0, 234, W, 46 };          // 點這一行換傳輸方式

static void home_row(uint16_t *fb, int y, const char *name, const char *value, bool ok)
{
    text(fb, &FONT_TEXT, 60, y, name, C_SUB);
    text(fb, &FONT_TEXT, 216, y, ok ? "✓" : "！", ok ? C_GREEN : C_YELLOW);
    text(fb, &FONT_TEXT, 258, y, value, C_TEXT);
}

// 圖示，順序見 tools/gen_font.py 的 icons()
#define I_FISH "\uE001"
#define I_LIST "\uE002"
#define I_PHONE "\uE003"
#define I_RELEASE "\uE004"
#define I_POWER "\uE005"
#define I_SPEAKER "\uE006"
#define I_PANEL "\uE007"
#define I_GEAR "\uE008"
#define I_GAME "\uE009"
#define I_BACK "\uE00A"

typedef enum { TILE_OFF, TILE_READY, TILE_WARN, TILE_ON, TILE_ASK } tile_t;      // 現在用不到、可以按、要注意、開著、等第二下

// 主頁的大按鈕：圖示、名稱，下面一行小字寫用途或目前狀態
static void tile(uint16_t *fb, rect_t r, const char *icon, const char *name, const char *sub, tile_t t)
{
    uint16_t bg = t == TILE_ASK ? C_YELLOW : t == TILE_ON ? C_SOFT : t == TILE_OFF ? C_WELL : C_CARD;
    uint16_t mark = t == TILE_ASK ? C_BG : t == TILE_ON ? C_GREEN : t == TILE_WARN ? C_YELLOW : t == TILE_OFF ? C_DIM : C_BLUE;
    uint16_t fg = t == TILE_ASK ? C_BG : t == TILE_OFF ? C_SUB : C_TEXT;
    round_rect(fb, r.x, r.y, r.w, r.h, RADIUS, pressed(r, bg));
    text(fb, &FONT_ICON, r.x + 18, r.y + 18, icon, mark);
    text(fb, &FONT_TEXT, r.x + 66, r.y + 14, name, fg);
    text(fb, &FONT_SMALL, r.x + 20, r.y + 68, sub, t == TILE_ASK ? C_BG : t == TILE_ON ? C_GREEN : C_SUB);
}

typedef struct {
    screen_info_t in;
    bool game, usb, ask, phone, pc_app, wait, panel;
    fish_view_t fish;
    pc_link_t pref;
    uint32_t guide, press, ptr;
    int page, pages, percent, spk;           // spk 0＝主控台沒開
    bool badge;
    ota_state_t ota;
    screen_cfg_t cfg;
    char hm[8], date[40], notice[64];
} view_t;

static void draw_home(uint16_t *fb, const view_t *v)
{
    char s[112];
    fill(fb, 0, 0, W, H, C_BG);
    int x = text(fb, &FONT_MID, 40, 14, v->hm, C_TEXT);
    text(fb, &FONT_TEXT, x + 24, 34, v->date, C_SUB);
    round_rect(fb, 590, 12, 400, 84, RADIUS + 6, C_WELL);
    button(fb, BTN_SCREEN, v->game ? "副屏模式" : "✓ 副屏模式", v->game ? C_WELL : C_BLUE, v->game ? C_SUB : C_BG);
    button(fb, BTN_GAME, v->game ? "✓ 遊戲模式" : "遊戲模式", v->game ? C_GREEN : C_WELL, v->game ? C_BG : C_SUB);
    round_rect(fb, 40, 106, W - 80, 176, RADIUS, C_WELL);

    if (v->in.setup_ap) snprintf(s, sizeof(s), "連熱點 S31-Waker 後開 192.168.4.1");
    else if (v->in.wifi_up) snprintf(s, sizeof(s), "已連線 %s", v->in.ip);
    else snprintf(s, sizeof(s), "連線中…");
    home_row(fb, 112, "Wi-Fi", s, v->in.wifi_up);
    home_row(fb, 154, "電腦 USB", !v->usb ? "沒接上，請接 High-Speed 孔" : v->game ? "已接上，可以送按鍵" : "已接上，切到遊戲模式才會送按鍵", v->usb);
    home_row(fb, 196, "主控台", !v->spk ? "沒有連上，請在電腦打開主控台" : v->spk == 2 ? "已連上，電腦聲音送到 S31" : "已連上", v->spk);
    const char *how = v->pref == PC_LINK_USB ? (v->usb ? "只用 USB" : "只用 USB，沒接上電腦")
                    : v->pref == PC_LINK_WIFI ? "只用 Wi-Fi"
                    : v->usb ? "自動，目前用 USB" : "自動，目前用 Wi-Fi";
    int hw = text_w(&FONT_SMALL, "點這行更換") + 28;
    round_rect(fb, W - 52 - hw, 240, hw, 36, RADIUS, C_RAISED);
    text(fb, &FONT_SMALL, W - 52 - hw + 14, 240 + (36 - FONT_SMALL.line) / 2, "點這行更換", C_TEXT);
    home_row(fb, 238, "副屏傳輸", how, v->pref == PC_LINK_USB ? v->usb : v->pref == PC_LINK_WIFI ? v->in.wifi_up : v->usb || v->in.wifi_up);

    uint16_t c = C_SUB;
    if (v->fish.armed && !v->fish.hearing) {
        snprintf(s, sizeof(s), v->spk == 2 ? "還沒聽到聲音，請確認遊戲有開音效" : v->spk ? "聽不到電腦的聲音，請按「換喇叭」" : "聽不到電腦的聲音，請把 Windows 喇叭改成 S31 Speaker");
        c = C_YELLOW;
    } else if (v->fish.armed) {
        snprintf(s, sizeof(s), "釣魚中　甩竿 %lu　上鉤 %lu　音量 %u / %u", (unsigned long)v->fish.casts, (unsigned long)v->fish.catches, v->fish.level, v->fish.threshold);
        c = C_GREEN;
    } else if (v->ask) {
        snprintf(s, sizeof(s), "再按一次就會切到遊戲模式並開始釣魚");
        c = C_BLUE;
    } else if (v->notice[0]) {
        snprintf(s, sizeof(s), "%s", v->notice);
        c = C_BLUE;
    } else {
        snprintf(s, sizeof(s), "%s手機配對碼 %s", v->game ? "" : "等電腦畫面中　", guide_code());
    }
    text(fb, &FONT_TEXT, 40, 288, s, c);

    tile(fb, BTN_FISH, I_FISH, v->fish.armed ? "停止釣魚" : v->ask ? "再按開始" : "釣魚", v->fish.armed ? "正在釣魚" : v->ask && !v->game ? "會切到遊戲模式" : "按兩下開始",
         v->fish.armed ? TILE_ON : v->ask ? TILE_ASK : TILE_READY);
    int n = guide_count();
    bool quests = v->pc_app && !guide_live_count();          // 按下去會跟主控台要清單
    if (quests || guide_live_list()) snprintf(s, sizeof(s), "任務清單");
    else if (n) snprintf(s, sizeof(s), "攻略 %d 頁", n);
    else snprintf(s, sizeof(s), "攻略");
    tile(fb, BTN_GUIDE, I_LIST, s, quests || guide_live_list() ? "點任務看攻略" : n ? "點一下打開" : "還沒有內容", n || quests ? TILE_READY : TILE_OFF);
    tile(fb, BTN_PHONE, I_PHONE, "手機畫面", v->phone ? "手機正在傳" : "手機沒有在傳", v->phone ? TILE_READY : TILE_OFF);
    tile(fb, BTN_RELEASE, I_RELEASE, "全部放開", "按鍵卡住時用", v->game ? TILE_WARN : TILE_READY);
    tile(fb, BTN_WAKE, I_POWER, "喚醒電腦", v->usb ? "USB 已接上" : v->in.eth_link ? "網路線已接上" : "還沒有接線", v->usb || v->in.eth_link ? TILE_READY : TILE_OFF);
    tile(fb, BTN_SPK, I_SPEAKER, "換喇叭", v->spk == 2 ? "現在用 S31" : v->spk ? "現在用電腦" : "主控台沒開", v->spk == 2 ? TILE_ON : v->spk ? TILE_READY : TILE_OFF);
    tile(fb, BTN_PANEL, I_PANEL, "控制台", v->panel ? "改設定、看戰鬥" : "主控台沒開", v->panel ? TILE_READY : TILE_OFF);
    tile(fb, BTN_SET, I_GEAR, "設定", "亮度、螢幕保護", TILE_READY);
}

static bool on_handle(int x, int y) { return hit(BTN_HANDLE, x, y); }

// 蓋在電腦畫面上：碰過之後出現的圓鈕，點了展開成選單
static void draw_menu(uint16_t *fb, const view_t *v, bool open)
{
    if (!open) {
        rect_t r = BTN_HANDLE;
        round_rect(fb, r.x, r.y, r.w, r.h, r.w / 2, C_SUB);
        round_rect(fb, r.x + 2, r.y + 2, r.w - 4, r.h - 4, r.w / 2 - 2, pressed(r, C_CARD));
        for (int i = 0; i < 3; i++) round_rect(fb, r.x + 20, r.y + 21 + i * 11, 28, 4, 2, C_TEXT);
        return;
    }
    round_rect(fb, 212, 160, 600, 280, RADIUS + 8, C_LINE);
    round_rect(fb, 214, 162, 596, 276, RADIUS + 6, C_WELL);
    tile(fb, MENU_PANEL, I_PANEL, "控制台", v->panel ? "改設定，影片照播" : "主控台沒開", v->panel ? TILE_READY : TILE_OFF);
    tile(fb, MENU_GAME, I_GAME, "遊戲模式", "回主頁，影片會停", TILE_READY);
    tile(fb, MENU_SPK, I_SPEAKER, "換喇叭", v->spk == 2 ? "現在用 S31" : v->spk ? "現在用電腦" : "主控台沒開", v->spk == 2 ? TILE_ON : v->spk ? TILE_READY : TILE_OFF);
    tile(fb, MENU_BACK, I_BACK, "回到畫面", "關掉這個選單", TILE_READY);
}

// ---------- 設定頁 ----------

static const rect_t BTN_BACK = { 40, 18, 190, 72 }, BTN_OFF = { 794, 18, 190, 72 };
#define SET_ROWS 4
#define SET_Y(i) (122 + (i) * 82)
static rect_t set_btn(int i, bool plus) { return (rect_t){ plus ? 868 : 594, SET_Y(i), 110, 70 }; }

static void time_text(char *s, size_t n, uint32_t sec)
{
    if (!sec) snprintf(s, n, "不關");
    else if (sec < 60) snprintf(s, n, "%lu 秒", (unsigned long)sec);
    else snprintf(s, n, "%lu 分鐘", (unsigned long)(sec / 60));
}

static void draw_settings(uint16_t *fb, const view_t *v)
{
    static const char *NAME[SET_ROWS] = { "螢幕亮度", "沒操作多久進螢幕保護", "螢幕保護亮度", "沒操作多久關掉螢幕" };
    char s[112];
    fill(fb, 0, 0, W, H, C_BG);
    button(fb, BTN_BACK, "返回", C_CARD, C_TEXT);
    text(fb, &FONT_TEXT, 260, 34, "設定", C_TEXT);
    button(fb, BTN_OFF, "關掉螢幕", C_CARD, C_TEXT);
    for (int i = 0; i < SET_ROWS; i++) {
        int y = SET_Y(i) + (70 - FONT_TEXT.line) / 2;
        if (i == 0) snprintf(s, sizeof(s), "%d%%", v->cfg.bright);
        else if (i == 1) time_text(s, sizeof(s), v->cfg.saver_s);
        else if (i == 2) snprintf(s, sizeof(s), "%d%%", v->cfg.dim);
        else time_text(s, sizeof(s), v->cfg.off_s);
        round_rect(fb, 40, SET_Y(i) - 3, W - 80, 76, RADIUS, C_WELL);
        text(fb, &FONT_TEXT, 60, y, NAME[i], C_TEXT);
        text(fb, &FONT_TEXT, 786 - text_w(&FONT_TEXT, s) / 2, y, s, C_BLUE);
        for (int plus = 0; plus < 2; plus++) {
            rect_t r = set_btn(i, plus);
            button(fb, r, "", C_RAISED, C_TEXT);
            fill(fb, r.x + r.w / 2 - 13, r.y + r.h / 2 - 2, 26, 4, C_BLUE);
            if (plus) fill(fb, r.x + r.w / 2 - 2, r.y + r.h / 2 - 13, 4, 26, C_BLUE);
        }
    }
    snprintf(s, sizeof(s), "網路喚醒　%s　%s", !v->in.eth_ok ? "網路晶片無法使用" : v->in.eth_link ? "已接上基座" : "沒有接網路線", v->in.target_set ? v->in.target : "還不知道要叫醒哪一台");
    text(fb, &FONT_TEXT, 40, 478, s, C_SUB);
    snprintf(s, sizeof(s), "韌體版本 %s　手機配對碼 %s", ota_version(), guide_code());
    text(fb, &FONT_TEXT, 40, 530, s, C_SUB);
}

// 往上或往下找下一格；0 當作最大（不關）
static uint32_t step(const uint32_t *list, int n, uint32_t v, bool up)
{
    uint32_t cur = v ? v : UINT32_MAX;
    for (int k = 0; k < n; k++) {
        uint32_t e = list[up ? k : n - 1 - k], x = e ? e : UINT32_MAX;
        if (up ? x > cur : x < cur) return e;
    }
    return v;
}

static void change_setting(int i, bool up)
{
    static const uint32_t BRIGHT[] = { 5, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100 }, DIM[] = { 1, 4, 8, 12, 16, 20, 30, 40 },
                          SAVER[] = { 30, 60, 120, 300, 600, 1800 }, OFF[] = { 60, 300, 600, 1800, 3600, 7200, 0 };
#define STEP(list, v) step(list, sizeof(list) / sizeof(list[0]), v, up)
    screen_cfg_t c = screen_get_cfg();
    if (i == 0) c.bright = STEP(BRIGHT, c.bright);
    else if (i == 1) c.saver_s = STEP(SAVER, c.saver_s);
    else if (i == 2) c.dim = STEP(DIM, c.dim);
    else c.off_s = STEP(OFF, c.off_s);
#undef STEP
    screen_set_cfg(c);
}

static void draw_update(uint16_t *fb, const view_t *v)
{
    char s[48];
    fill(fb, 0, 0, W, H, C_BG);
    const char *t = v->ota == OTA_RECEIVING ? "正在接收新韌體" : v->ota == OTA_WRITING ? "正在寫入，請不要拔電" : "更新完成，重新開機中";
    text(fb, &FONT_TEXT, (W - text_w(&FONT_TEXT, t)) / 2, 210, t, v->ota == OTA_DONE ? C_GREEN : C_TEXT);
    round_rect(fb, 212, 280, 600, 24, 12, C_WELL);
    if (v->percent > 0) round_rect(fb, 212, 280, v->percent < 4 ? 24 : 600 * v->percent / 100, 24, 12, C_BLUE);
    snprintf(s, sizeof(s), "%d%%", v->percent);
    text(fb, &FONT_TEXT, (W - text_w(&FONT_TEXT, s)) / 2, 326, s, C_SUB);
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
    pc_link_t via = PC_LINK_NONE;            // 剛接上副屏時，角落短暫顯示走哪一條
    int64_t tag_until = 0;
    bool guide_open = false;                 // 在遊戲模式翻看攻略；切去副屏再回來會停在同一頁
    int page = 0, had_live = 0;
    int64_t badge_until = 0;
    uint32_t actions = 0;
    bool was_game = false;
    int64_t wait_until = 0;                  // 等主控台把清單或任務送來
    int64_t ask_until = 0, fish_at = 0;      // 釣魚要按兩下才開始；音量半秒更新一次
    fish_view_t fish = { 0 };
    bool settings = false, phone_hide = false, had_phone = false, off_after = false;
    bool updating = false, guide_top = false;
    int64_t flow_at = 0;                    // 每 FLOW_S 秒數一次電腦送來幾格，看是不是在播影片
    uint32_t flow_seq = 0;
    bool flowing = false;
    bool panel_top = false;                  // 從副屏選單打開的控制台：蓋在電腦畫面上，離開就回去看
    uint32_t pc_look = 0;                    // 副屏上選單與圓鈕目前的樣子
    bool panel_open = false, fighting = false, fight_page = false;   // fight_page：戰鬥畫面自己跳出來的，停止後要自己收掉
    int64_t panel_since = 0, mark_until = 0;   // 打開控制台的時間；剛點的地方短暫標出來
    int mark = 0;
    static view_t shown, cur, base;
    bool base_ok = false;

    for (;;) {
        int64_t now = esp_timer_get_time();
        portENTER_CRITICAL(&s_mux);
        uint32_t ptr = now - s_ptr_at < PTR_KEEP_US ? s_ptr : 0;
        bool pc_app = now - s_ev_poll < PC_KEEP_US;
        bool pc_panel = now - s_pev_poll < PC_KEEP_US, fight = pc_panel && s_pc_fight, open_guide = s_want_guide;
        s_want_guide = false;
        int spk = now - s_pc_at < PC_KEEP_US ? s_pc_spk : 0;
        int wheel = s_ptr_wheel;
        s_ptr_wheel = 0;
        screen_cfg_t c = s_cfg;
        int req = s_request;
        s_request = -1;
        portEXIT_CRITICAL(&s_mux);

        bool t = s_touch_now || s_touch_seen;
        s_touch_seen = false;
        // 按鈕：只認還停在同一頁時按下的
        uint32_t tap = s_tap;
        s_tap = 0;
        int turn = s_mode == SCREEN_GUIDE ? wheel : 0;
        if (tap >> 31 && ((tap >> 24) & 15) == s_mode) {
            int x = tap & 0xFFF, y = (tap >> 12) & 0xFFF;
            if (s_mode == SCREEN_GUIDE) {
                int how = (tap >> 28) & 3;
                bool mine = page < had_live, list = mine && guide_live_list();
                if (!how && (page < had_live || now < badge_until) && hit(BTN_MODE, x, y))
                    app_mode_set(app_mode_get() == APP_MODE_GAME ? APP_MODE_SCREEN : APP_MODE_GAME);
                else if (!how && list && hit(BTN_SIDE, x, y)) guide_open = false;
                else if (!how && mine && !list && pc_app && hit(BTN_SIDE, x, y)) {
                    tell_pc(-1, 0);
                    wait_until = now + 3000000;
                }
                else if (!how && list && y >= BTN_PREV.y) turn = hit(BTN_PREV, x, y) ? -1 : hit(BTN_NEXT, x, y) ? 1 : 0;
                else if (!how && list) {
                    if (pc_app) {
                        tell_pc(page, y);
                        wait_until = now + 3000000;
                    } else {
                        guide_open = false;
                        screen_notice("主控台沒有開，拿不到任務內容");
                    }
                }
                else if (how == 1 || (!how && x < W / 4)) turn = -1;
                else if (how == 2 || (!how && x >= W * 3 / 4)) turn = 1;
                else guide_open = false;
            } else if (s_mode == SCREEN_PANEL) {
                if (hit(BTN_LEAVE, x, y)) panel_open = fight_page = panel_top = false;
                else if (pc_panel && guide_panel()) {
                    tell_panel(x, y);
                    mark = x | y << 12;
                    mark_until = now + 400000;
                }
            } else if (s_mode == SCREEN_PC) {
                if (!s_menu) s_menu = handle_shown() && on_handle(x, y);
                else if (hit(MENU_PANEL, x, y)) {
                    if (pc_panel) {
                        panel_open = panel_top = true;
                        panel_since = now;
                        s_menu = false;
                    }
                } else if (hit(MENU_GAME, x, y)) app_mode_set(APP_MODE_GAME);
                else if (hit(MENU_SPK, x, y)) s_spk_n += spk && usb_hid_is_mounted();
                else if (hit(MENU_BACK, x, y) || !hit((rect_t){ 212, 160, 600, 280 }, x, y)) {
                    s_menu = false;
                    s_handle_at = 0;
                }
            } else if (s_mode == SCREEN_PHONE) phone_hide = true;
            else if (s_mode == SCREEN_SETTINGS) {
                if (hit(BTN_BACK, x, y)) settings = false;
                if (hit(BTN_OFF, x, y)) off_after = true;
                for (int i = 0; i < SET_ROWS; i++)
                    for (int up = 0; up < 2; up++)
                        if (hit(set_btn(i, up), x, y)) change_setting(i, up);
                c = screen_get_cfg();
            }
            else if (hit(BTN_GAME, x, y)) app_mode_set(APP_MODE_GAME);
            else if (hit(BTN_SCREEN, x, y)) {
                if (s_mode == SCREEN_STATUS) screen_notice("請在主控台勾選送畫面到 S31");
                app_mode_set(APP_MODE_SCREEN);
            }
            else if (hit(ROW_LINK, x, y)) pc_screen_pref_next();
            else if (hit(BTN_SPK, x, y)) {
                if (!spk) screen_notice("主控台沒有開，不能換喇叭");
                else if (!usb_hid_is_mounted()) screen_notice("沒接上電腦 USB，不能換喇叭");
                else {
                    s_spk_n++;
                    screen_notice("正在換喇叭");
                }
            }
            else if (hit(BTN_GUIDE, x, y)) open_guide = true;
            else if (hit(BTN_PHONE, x, y)) {
                if (phone_screen_active()) phone_hide = false;
                else screen_notice("請在手機 App 的遠端頁按傳手機畫面");
            }
            else if (hit(BTN_FISH, x, y)) {
                if (fish_armed()) {
                    fish_disarm();
                    screen_notice("已停止釣魚");
                } else if (now < ask_until) {
                    ask_until = 0;
                    if (fish_arm()) screen_notice("沒接上電腦，不能釣魚");
                } else ask_until = now + 5000000;
                fish_at = 0;
            }
            else if (hit(BTN_RELEASE, x, y)) {
                fish_disarm();
                screen_notice(usb_hid_release_all() ? "已全部放開" : usb_hid_is_mounted() ? "正在放開，請稍候" : "沒接上電腦，沒有按著的鍵");
            }
            else if (hit(BTN_WAKE, x, y)) s_wake_pc();
            else if (hit(BTN_PANEL, x, y)) {
                if (pc_panel) {
                    panel_open = true;
                    panel_since = now;
                } else screen_notice(spk ? "主控台是舊版，請關掉再重新打開" : "主控台沒有開，請先在電腦打開");
            }
            else if (hit(BTN_SET, x, y)) settings = true;
        }
        if (open_guide) {
            if (pc_app && !guide_live_count()) {
                tell_pc(-1, 0);
                wait_until = now + 3000000;
                screen_notice("正在向主控台拿任務清單");
            } else if (guide_count()) {
                guide_open = true;
                badge_until = now + 3000000;
            } else screen_notice("還沒有攻略，請用手機分享圖片或文字過來");
        }
        if (off_after && !s_touch_now) {     // 手放開才關，不然馬上又被自己喚醒
            off_after = false;
            req = SCREEN_OFF;
            t = false;
        }

        bool game = app_mode_get() == APP_MODE_GAME;
        int show = guide_take_show();
        if (show >= 0) {
            page = show;
            guide_open = guide_top = true;       // 剛要求看的攻略蓋在電腦副屏上面，點中間就回副屏
            badge_until = now + 3000000;
            last_input = now;
            wait_until = 0;
        }
        int pages = guide_count(), live = guide_live_count();
        if (wait_until && now >= wait_until) {   // 主控台沒有送來；有手機傳的攻略就先看那些
            wait_until = 0;
            if (s_mode != SCREEN_GUIDE) {
                if (pages) {
                    guide_open = true;
                    badge_until = now + 3000000;
                } else screen_notice("主控台沒有回應，請在電腦上看一下");
            }
        }
        if (show < 0 && live != had_live) {      // 前面的即時頁變多或變少，停在原本那一頁
            if (page >= had_live) page += live - had_live;
            else if (!live) guide_open = false;
            else if (page >= live) page = live - 1;
        }
        had_live = live;
        if (!pages) guide_open = false;
        if (!guide_open || (was_game && !game)) guide_top = false;     // 切回副屏模式就是要看副屏
        if (turn) {
            page += turn;
            badge_until = now + 3000000;
        }
        if (page >= pages) page = pages - 1;
        if (page < 0) page = 0;
        bool pc = pc_screen_active(), phone = phone_screen_active();
        if (phone && !had_phone) {
            phone_hide = false;              // 手機剛接上就直接顯示
            last_input = now;
            tag_until = now + 4000000;
        }
        had_phone = phone;
        bool show_phone = phone && !phone_hide;
        if (fight != fighting) {
            fighting = fight;
            if (fight) {                     // 戰鬥循環一開始就換成戰鬥畫面；離開後同一場不再跳出來
                fight_page = true;
                guide_open = settings = false;
                last_input = now;
            } else {
                if (fight_page) panel_open = false;
                fight_page = false;
            }
        }
        if (fight_page && !panel_open && (game || !pc)) {
            panel_open = true;
            panel_since = now;
        }
        bool guide = guide_open && (game || !pc || guide_top);
        if (!panel_open || game || !pc) panel_top = false;
        if (!game && pc && !panel_top) panel_open = false;            // 副屏模式就是要看電腦畫面，除非是從選單打開的
        if (s_mode != SCREEN_PC || (s_menu && now_ms() - s_handle_at > MENU_MS)) s_menu = false;
        if (s_mode != SCREEN_PANEL) panel_since = now;                // 被攻略或手機畫面蓋住時不算等
        if (panel_open && !guide_panel() && now - panel_since > 5000000) {
            panel_open = fight_page = false;
            screen_notice("主控台沒有把控制台送來，請在電腦上看一下");
        }
        if (!panel_open) guide_panel_clear();
        if ((guide || show_phone || panel_open) && c.saver_s < GUIDE_IDLE_S) {
            if (c.off_s) c.off_s += GUIDE_IDLE_S - c.saver_s;
            c.saver_s = GUIDE_IDLE_S;
        }
        uint32_t act = usb_hid_action_count();
        if (game != was_game || act != actions) last_input = now;    // 切換模式或有在送鍵就保持亮著
        was_game = game;
        actions = act;
        if (show_phone && pc_screen_seq() != pc_seq) last_input = now;
        // 沒人動鍵盤滑鼠，但畫面一直在動（看影片）也要保持亮著。主控台只在畫面有變時才送，
        // 時鐘跳秒、游標閃爍一秒只有一兩格，不會算進來，靜止畫面照樣進螢幕保護
        if (now - flow_at >= FLOW_S * 1000000LL) {
            uint32_t n = pc_screen_seq();
            flowing = pc && n - flow_seq >= FLOW_S * FLOW_FPS;
            flow_seq = n;
            flow_at = now;
        }
        if (t || (pc && (!pc_screen_idle() || flowing))) last_input = now;

        // 決定模式：只由「多久沒操作」算出來，指令則是把時間撥到對應的位置
        if (req == SCREEN_STATUS) last_input = now;
        else if (req == SCREEN_SAVER) last_input = now - c.saver_s * 1000000LL;
        else if (req == SCREEN_OFF) last_input = now - (c.off_s ? c.off_s : 86400) * 1000000LL;
        int64_t idle = (now - last_input) / 1000000;
        screen_mode_t want = req == SCREEN_OFF || (c.off_s && idle >= c.off_s) ? SCREEN_OFF
                           : s_mode == SCREEN_OFF && !c.off_s && idle >= 86400 ? SCREEN_OFF
                           : idle >= c.saver_s ? SCREEN_SAVER : show_phone ? SCREEN_PHONE : guide ? SCREEN_GUIDE : panel_open ? SCREEN_PANEL : pc ? SCREEN_PC : settings ? SCREEN_SETTINGS : game ? SCREEN_GAME : SCREEN_STATUS;
        int percent;
        ota_state_t ota = ota_view(&percent);
        if (ota != OTA_IDLE) {
            want = SCREEN_UPDATE;
            last_input = now;
        } else if (updating) screen_notice("更新沒有完成，繼續用原本的韌體");
        updating = ota != OTA_IDLE;
        if (want == SCREEN_SAVER || want == SCREEN_OFF) settings = false;

        if (want != s_mode) {
            static const char *NAME[] = { "狀態頁", "螢幕保護", "關背光", "電腦副屏", "遊戲主頁", "攻略", "手機畫面", "設定", "更新韌體", "控制台" };
            bl_fade(0, want == SCREEN_SAVER || want == SCREEN_OFF ? 400 : 0);
            ESP_LOGI(TAG, "螢幕：%s → %s", NAME[s_mode], NAME[want]);
            s_mode = want;
            force = true;
            moved = 0;
        }

        memset(&cur, 0, sizeof(cur));
        s_info(&cur.in);
        cur.game = game;
        cur.phone = phone;
        cur.pc_app = pc_app;
        cur.spk = spk;
        cur.panel = pc_panel;
        cur.press = s_press;
        cur.cfg = c;
        cur.ota = ota;
        cur.percent = percent;
        cur.usb = usb_hid_is_mounted();
        cur.pref = pc_screen_pref();
        if (now >= fish_at || fish.armed != fish_armed()) {
            fish_view(&fish);
            fish_at = now + 500000;
            if (!fish.armed) memset(&fish, 0, sizeof(fish));     // 沒在釣就不用一直重畫
        }
        memcpy(&cur.fish, &fish, sizeof(fish));
        cur.ask = now < ask_until;
        now_text(cur.hm, sizeof(cur.hm), cur.date, sizeof(cur.date));
        cur.guide = guide_version();
        if (s_mode == SCREEN_GUIDE) {        // 只有換頁、內容改變和頁碼標籤需要重畫
            memset(&cur, 0, sizeof(cur));
            cur.guide = guide_version();
            cur.page = page;
            cur.pages = pages;
            cur.badge = now < badge_until;
            cur.pc_app = pc_app;
            cur.wait = now < wait_until;
            cur.game = game;
            cur.ptr = ptr;
        } else if (s_mode == SCREEN_PANEL) {
            uint32_t p = s_press;
            memset(&cur, 0, sizeof(cur));
            cur.guide = guide_panel();
            cur.wait = !pc_panel;
            cur.ptr = ptr;
            cur.page = now < mark_until ? mark : -1;
            cur.press = p && hit(BTN_LEAVE, p & 0xFFF, (p >> 12) & 0xFFF) ? p : 0;
        } else if (s_mode == SCREEN_SAVER) cur.press = 0;
        s_draw_press = cur.press;
        portENTER_CRITICAL(&s_mux);
        if (s_mode != SCREEN_GUIDE && now < s_notice_until) memcpy(cur.notice, s_notice, sizeof(cur.notice));
        portEXIT_CRITICAL(&s_mux);

        if (s_mode == SCREEN_PC || s_mode == SCREEN_PHONE) {
            bool from_phone = s_mode == SCREEN_PHONE;
            uint32_t seq = pc_screen_seq();
            pc_link_t l = pc_screen_link();
            if (!from_phone && l && (l != via || force)) tag_until = now + 3000000;
            if (!from_phone && l) via = l;
            bool tag = now < tag_until;
            if (!tag && tag_until) {
                tag_until = 0;
                force = true;                // 畫面沒在動也要把標籤清掉
            }
            // 選單、圓鈕、按下的樣子變了，電腦畫面沒動也要重畫
            bool knob = !from_phone && handle_shown();
            uint32_t look = from_phone ? 0 : s_menu ? 1u | (uint32_t)spk << 1 | (uint32_t)pc_panel << 3 | (s_press & 0x00FFFFFF) << 8 : knob ? 2u << 4 : 0;
            if (look != pc_look) force = true;
            pc_look = look;
            if (force || seq != pc_seq) {
                xSemaphoreTake(s_fb_lock, portMAX_DELAY);
                if (pc_screen_decode(back_fb())) {
                    if (tag) button(back_fb(), (rect_t){ W - 280, 16, 264, 60 }, from_phone ? "點一下回主頁" : via == PC_LINK_USB ? "USB 傳輸" : "Wi-Fi 傳輸", C_BG, C_GREEN);
                    if (look) draw_menu(back_fb(), &cur, s_menu);
                    present();
                }
                xSemaphoreGive(s_fb_lock);
                pc_seq = seq;
            }
            if (s_bl_now != c.bright * 10) bl_fade(c.bright * 10, 150);
        } else if (s_mode == SCREEN_STATUS || s_mode == SCREEN_GAME || s_mode == SCREEN_SETTINGS || s_mode == SCREEN_UPDATE) {
            if (force || memcmp(&cur, &shown, sizeof(cur)) != 0) {
                xSemaphoreTake(s_fb_lock, portMAX_DELAY);
                if (s_mode == SCREEN_UPDATE) draw_update(back_fb(), &cur);
                else if (s_mode == SCREEN_SETTINGS) draw_settings(back_fb(), &cur);
                else draw_home(back_fb(), &cur);
                present();
                xSemaphoreGive(s_fb_lock);
            }
            if (s_bl_now != c.bright * 10) bl_fade(c.bright * 10, 150);
        } else if (s_mode == SCREEN_GUIDE) {
            if (force || memcmp(&cur, &shown, sizeof(cur)) != 0) {
                xSemaphoreTake(s_fb_lock, portMAX_DELAY);
                uint16_t *out = back_fb(), *fb = s_guide_base ? s_guide_base : out;
                cur.ptr = 0;
                bool redraw = !s_guide_base || !base_ok || force || memcmp(&cur, &base, sizeof(cur)) != 0;
                if (redraw && !guide_draw(page, fb)) {
                    fill(fb, 0, 0, W, H, C_BG);
                    text(fb, &FONT_TEXT, 64, 280, "這一頁讀不出來，請用手機刪掉再傳一次", C_YELLOW);
                }
                bool mine = page < live, list = mine && guide_live_list();
                if (redraw && cur.badge && !list) {
                    char v[64];
                    snprintf(v, sizeof(v), "%d / %d　點中間離開", page + 1, pages);
                    button(fb, mine ? (rect_t){ 40, 518, 456, 80 } : (rect_t){ W / 2 - 220, H - 76, 440, 60 }, v, C_BG, C_TEXT);
                }
                if (redraw && mine && (list || pc_app)) button(fb, BTN_SIDE, cur.wait ? "開啟中…" : list ? "離開" : "任務清單", C_LINE, C_TEXT);
                if (redraw && list && pages > 1) {
                    button(fb, BTN_PREV, "上一頁", C_KEY, page ? C_TEXT : C_SUB);
                    button(fb, BTN_NEXT, "下一頁", C_KEY, page < pages - 1 ? C_TEXT : C_SUB);
                }
                // 任務攻略的右下角留了位置，一直顯示；手機傳來的圖只跟著頁碼出現，免得擋住內容
                if (redraw && (page < live || cur.badge)) button(fb, BTN_MODE, game ? "切到副屏" : "切遊戲模式", game ? C_BLUE : C_GREEN, C_BG);
                base = cur;
                base_ok = true;
                cur.ptr = ptr;
                if (fb != out) memcpy(out, fb, W * H * 2);
                if (ptr) draw_cursor(out, ptr & 0xFFF, (ptr >> 12) & 0xFFF);
                present();
                xSemaphoreGive(s_fb_lock);
            }
            if (s_bl_now != c.bright * 10) bl_fade(c.bright * 10, 150);
        } else if (s_mode == SCREEN_PANEL) {
            if (force || memcmp(&cur, &shown, sizeof(cur)) != 0) {
                xSemaphoreTake(s_fb_lock, portMAX_DELAY);
                uint16_t *out = back_fb(), *fb = s_guide_base ? s_guide_base : out;
                if (!s_guide_base || force || cur.guide != shown.guide) {
                    base_ok = false;         // 和攻略頁共用底圖
                    if (!guide_panel_draw(fb)) {
                        fill(fb, 0, 0, W, H, C_BG);
                        text(fb, &FONT_TEXT, 40, 280, "正在向主控台拿畫面…", C_SUB);
                    }
                }
                if (fb != out) memcpy(out, fb, W * H * 2);
                button(out, BTN_LEAVE, "離開", C_KEY, C_TEXT);
                if (cur.wait) button(out, (rect_t){ 40, 92, W - 80, 52 }, "主控台沒有回應，現在按了沒有作用", C_YELLOW, C_BG);
                else if (cur.notice[0]) button(out, (rect_t){ 40, 92, W - 80, 52 }, cur.notice, C_BLUE, C_BG);
                if (cur.page >= 0) {         // 剛點的地方：主控台還沒回應前先讓人知道有按到
                    int mx = cur.page & 0xFFF, my = cur.page >> 12;
                    fill(out, mx - 26, my - 26, 52, 4, C_TEXT);
                    fill(out, mx - 26, my + 22, 52, 4, C_TEXT);
                    fill(out, mx - 26, my - 26, 4, 52, C_TEXT);
                    fill(out, mx + 22, my - 26, 4, 52, C_TEXT);
                }
                if (ptr) draw_cursor(out, ptr & 0xFFF, (ptr >> 12) & 0xFFF);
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
    static const char *N[] = { "status", "saver", "off", "pc", "game", "guide", "phone", "settings", "update", "panel" };
    return N[s_mode];
}

void screen_show(screen_mode_t m)
{
    portENTER_CRITICAL(&s_mux);
    s_request = m;
    portEXIT_CRITICAL(&s_mux);
}

void screen_tap(int x, int y)
{
    s_touch_seen = true;
    s_tap = (uint32_t)x | (uint32_t)y << 12 | (uint32_t)s_mode << 24 | 1u << 31;
    ui_wake();
}

void screen_pointer(int x, int y, bool on, int wheel, bool click)
{
    if (s_mode != SCREEN_GUIDE && s_mode != SCREEN_PANEL) on = false;
    uint32_t p = on ? (uint32_t)x | (uint32_t)y << 12 | 1u << 31 : 0;
    portENTER_CRITICAL(&s_mux);
    bool moved = p != s_ptr;
    s_ptr = p;
    s_ptr_at = esp_timer_get_time();
    if (on) s_ptr_wheel += wheel;
    portEXIT_CRITICAL(&s_mux);
    if (on && click) screen_tap(x, y);
    else if (moved || (on && wheel)) {
        if (on) s_touch_seen = true;
        ui_wake();
    }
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
    // 副屏顯示的是電腦畫面，不能讓同網路的人隨便看
    if (!guide_allowed(req)) return httpd_resp_send_err(req, HTTPD_403_FORBIDDEN, "bad_code");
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

esp_err_t screen_start(screen_info_fn info, void (*wake)(void))
{
    s_info = info;
    s_wake_pc = wake;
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
        if (!s_guide_base) s_guide_base = heap_caps_aligned_calloc(128, 1, PC_SCREEN_FB_BYTES, MALLOC_CAP_SPIRAM | MALLOC_CAP_DMA);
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
    if (has_touch && xTaskCreatePinnedToCore(touch_task, "touch", 4096, NULL, 6, NULL, 0) != pdPASS) return ESP_ERR_NO_MEM;
    esp_err_t ar = pc_audio_start(s_i2c);
    if (ar != ESP_OK) ESP_LOGW(TAG, "音效無法使用：%s", esp_err_to_name(ar));
    esp_err_t gr = guide_start(ui_wake);
    if (gr != ESP_OK) ESP_LOGW(TAG, "攻略無法使用：%s", esp_err_to_name(gr));
    if (r != ESP_OK) ESP_LOGE(TAG, "電腦副屏無法使用：%s", esp_err_to_name(r));
    return ESP_OK;
}
