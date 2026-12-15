/**
 * @file cyd_touch.c
 * @brief XPT2046 軟體 SPI 驅動、中位數濾波、NVS 4 步含靶心驗收校正、開機重校與 180° 自動鏡像實作
 */

#include "cyd_touch.h"
#include "cyd_display.h"
#include "cyd_font.h"
#include "cyd_pins.h"
#include <stdio.h>
#include <stdlib.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "driver/gpio.h"
#include "esp_rom_sys.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "nvs_flash.h"
#include "nvs.h"

static const char *TAG = "CYD_TOUCH";

#define XPT_CMD_X           0xD0U
#define XPT_CMD_Y           0x90U
#define CYD_BOOT_BTN_GPIO   0
#define TOUCH_NVS_NS        "cyd_touch"
#define TOUCH_NVS_KEY       "cal_v3"
#define TOUCH_MAGIC         0x43594433U /* "CYD3"：含第 4 點靶心驗收之精準校正格式 */

/* 3 個取樣角 + 第 4 個左下驗收角 */
#define CAL_X1              35
#define CAL_Y1              35
#define CAL_X2              285
#define CAL_Y2              35
#define CAL_X3              285
#define CAL_Y3              205
#define CAL_VX              45
#define CAL_VY              195
#define CAL_VERIFY_TOL_PX   28
#define CAL_MIN_RAW_SPAN    800
#define CAL_STEP_TIMEOUT_US (30LL * 1000000LL) /* 已有舊校正時，任一步 30 秒未點即取消並沿用舊值 */

typedef struct {
    uint32_t magic;
    uint8_t swap_xy;
    uint8_t cal_usb_left; /* 紀錄校正當下的螢幕方向，事後切換 180° 自動同步鏡射觸控座標 */
    int32_t raw_left;
    int32_t raw_right;
    int32_t raw_top;
    int32_t raw_bottom;
} touch_cal_t;

static touch_cal_t s_cal = {0};
static bool s_calibrated = false;
static int64_t s_boot_btn_low_since_us = 0;
static bool s_boot_btn_latched = false;

static uint16_t xpt_read_ch(uint8_t cmd)
{
    uint16_t res = 0;
    gpio_set_level(CYD_TOUCH_PIN_CS, 0);
    esp_rom_delay_us(2);
    for (int i = 7; i >= 0; i--) {
        gpio_set_level(CYD_TOUCH_PIN_MOSI, (cmd >> i) & 1U);
        esp_rom_delay_us(2);
        gpio_set_level(CYD_TOUCH_PIN_CLK, 1);
        esp_rom_delay_us(2);
        gpio_set_level(CYD_TOUCH_PIN_CLK, 0);
    }
    gpio_set_level(CYD_TOUCH_PIN_MOSI, 0);
    for (int i = 0; i < 12; i++) {
        gpio_set_level(CYD_TOUCH_PIN_CLK, 1);
        esp_rom_delay_us(2);
        res = (uint16_t)((res << 1) | (gpio_get_level(CYD_TOUCH_PIN_MISO) & 1U));
        gpio_set_level(CYD_TOUCH_PIN_CLK, 0);
        esp_rom_delay_us(2);
    }
    for (int i = 0; i < 4; i++) {
        gpio_set_level(CYD_TOUCH_PIN_CLK, 1);
        esp_rom_delay_us(2);
        gpio_set_level(CYD_TOUCH_PIN_CLK, 0);
        esp_rom_delay_us(2);
    }
    gpio_set_level(CYD_TOUCH_PIN_CS, 1);
    return res;
}

static int cmp_u16(const void *a, const void *b)
{
    uint16_t va = *(const uint16_t *)a;
    uint16_t vb = *(const uint16_t *)b;
    return (va > vb) - (va < vb);
}

/* 讀取 7 次樣本取中位數並檢查離散度，濾除剛按下或放開瞬間的電阻漂移雜訊 */
static bool read_raw_median(uint16_t *rx, uint16_t *ry)
{
    if (gpio_get_level(CYD_TOUCH_PIN_IRQ) != 0) return false;
    uint16_t xs[7], ys[7];
    for (int i = 0; i < 7; i++) {
        xs[i] = xpt_read_ch(XPT_CMD_X);
        ys[i] = xpt_read_ch(XPT_CMD_Y);
    }
    if (gpio_get_level(CYD_TOUCH_PIN_IRQ) != 0) return false;
    qsort(xs, 7, sizeof(uint16_t), cmp_u16);
    qsort(ys, 7, sizeof(uint16_t), cmp_u16);

    /* 中間 3 點抖動過大時視為手指尚未壓穩 */
    if ((xs[4] - xs[2]) > 90 || (ys[4] - ys[2]) > 90) {
        return false;
    }
    *rx = xs[3];
    *ry = ys[3];
    return (*rx > 60 && *rx < 4035 && *ry > 60 && *ry < 4035);
}

esp_err_t cyd_touch_init(void)
{
    gpio_config_t out_cfg = {
        .pin_bit_mask = (1ULL << CYD_TOUCH_PIN_CLK) | (1ULL << CYD_TOUCH_PIN_MOSI) | (1ULL << CYD_TOUCH_PIN_CS),
        .mode = GPIO_MODE_OUTPUT,
        .pull_up_en = GPIO_PULLUP_DISABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_DISABLE,
    };
    ESP_ERROR_CHECK(gpio_config(&out_cfg));
    gpio_set_level(CYD_TOUCH_PIN_CS, 1);
    gpio_set_level(CYD_TOUCH_PIN_CLK, 0);
    gpio_set_level(CYD_TOUCH_PIN_MOSI, 0);

    gpio_config_t in_cfg = {
        .pin_bit_mask = (1ULL << CYD_TOUCH_PIN_MISO) | (1ULL << CYD_TOUCH_PIN_IRQ),
        .mode = GPIO_MODE_INPUT,
        .pull_up_en = GPIO_PULLUP_DISABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_DISABLE,
    };
    ESP_ERROR_CHECK(gpio_config(&in_cfg));

    /* 板載 BOOT 實體按鍵 (GPIO 0)：啟用內建上拉，方便隨時按鍵啟動觸控校正 */
    gpio_config_t boot_cfg = {
        .pin_bit_mask = (1ULL << CYD_BOOT_BTN_GPIO),
        .mode = GPIO_MODE_INPUT,
        .pull_up_en = GPIO_PULLUP_ENABLE,
        .pull_down_en = GPIO_PULLDOWN_DISABLE,
        .intr_type = GPIO_INTR_DISABLE,
    };
    ESP_ERROR_CHECK(gpio_config(&boot_cfg));

    s_calibrated = false;
    nvs_handle_t h;
    if (nvs_open(TOUCH_NVS_NS, NVS_READONLY, &h) == ESP_OK) {
        touch_cal_t tmp = {0};
        size_t len = sizeof(tmp);
        if (nvs_get_blob(h, TOUCH_NVS_KEY, &tmp, &len) == ESP_OK &&
            len == sizeof(tmp) &&
            tmp.magic == TOUCH_MAGIC &&
            abs(tmp.raw_right - tmp.raw_left) >= CAL_MIN_RAW_SPAN &&
            abs(tmp.raw_bottom - tmp.raw_top) >= CAL_MIN_RAW_SPAN) {
            s_cal = tmp;
            s_calibrated = true;
            ESP_LOGI(TAG, "已載入觸控校正資料 (swap=%u, usb_left=%u, L=%ld R=%ld T=%ld B=%ld)",
                     s_cal.swap_xy, s_cal.cal_usb_left,
                     (long)s_cal.raw_left, (long)s_cal.raw_right,
                     (long)s_cal.raw_top, (long)s_cal.raw_bottom);
        }
        nvs_close(h);
    }
    return ESP_OK;
}

bool cyd_touch_is_calibrated(void)
{
    return s_calibrated;
}

bool cyd_touch_is_pressed(void)
{
    return gpio_get_level(CYD_TOUCH_PIN_IRQ) == 0;
}

bool cyd_touch_check_boot_trigger(void)
{
    /* 開機瞬間觀察 650ms：若壓住螢幕或按住背面 BOOT 鍵，立即進入重校模式 */
    int held_ticks = 0;
    for (int i = 0; i < 13; i++) {
        bool scr_down = cyd_touch_is_pressed();
        bool btn_down = (gpio_get_level(CYD_BOOT_BTN_GPIO) == 0);
        if (scr_down || btn_down) {
            held_ticks++;
            if (held_ticks >= 8) {
                return true;
            }
        } else if (held_ticks == 0 && i >= 3) {
            /* 若開機前 150ms 完全沒按螢幕也沒按 BOOT，直接快速放行不拖慢開機 */
            break;
        }
        vTaskDelay(pdMS_TO_TICKS(50));
    }
    return false;
}

bool cyd_touch_poll_boot_button(void)
{
    int64_t now = esp_timer_get_time();
    if (gpio_get_level(CYD_BOOT_BTN_GPIO) == 0) {
        if (s_boot_btn_low_since_us == 0) {
            s_boot_btn_low_since_us = now;
        } else if (!s_boot_btn_latched && (now - s_boot_btn_low_since_us) >= 350000LL) {
            s_boot_btn_latched = true;
            return true;
        }
    } else {
        s_boot_btn_low_since_us = 0;
        s_boot_btn_latched = false;
    }
    return false;
}

static void draw_target_crosshair(int cx, int cy, uint16_t ring_col, uint16_t center_col)
{
    cyd_draw_rect(cx - 10, cy - 10, 21, 21, ring_col);
    cyd_draw_crosshair(cx, cy, 15, ring_col);
    cyd_fill_rect(cx - 2, cy - 2, 5, 5, center_col);
}

/* 取得 need 次連續穩定的中位數樣本並平均；deadline_us > 0 時逾時回傳 false */
static bool sample_stable_press(int need, int64_t deadline_us, uint16_t *ox, uint16_t *oy)
{
    uint32_t sx = 0, sy = 0;
    int cnt = 0;
    while (cnt < need) {
        if (deadline_us > 0 && esp_timer_get_time() > deadline_us) return false;
        uint16_t rx = 0, ry = 0;
        if (read_raw_median(&rx, &ry)) {
            sx += rx;
            sy += ry;
            cnt++;
            vTaskDelay(pdMS_TO_TICKS(25));
        } else {
            sx = sy = 0;
            cnt = 0;
            vTaskDelay(pdMS_TO_TICKS(20));
        }
    }
    *ox = (uint16_t)(sx / (uint32_t)need);
    *oy = (uint16_t)(sy / (uint32_t)need);
    return true;
}

static void wait_release(void)
{
    while (cyd_touch_is_pressed()) {
        vTaskDelay(pdMS_TO_TICKS(20));
    }
}

/* 回傳 false 代表逾時取消（僅在 allow_cancel 時可能發生） */
static bool wait_cal_tap(int tx, int ty, const char *step_txt, bool allow_cancel, uint16_t *ox, uint16_t *oy)
{
    cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
    cyd_font_draw_in_box(0, 68, CYD_SCREEN_W, 24, "觸控螢幕精準校正", COL_CYAN, COL_BG_APP, true);
    cyd_font_draw_in_box(0, 98, CYD_SCREEN_W, 20, step_txt, COL_WHITE, COL_BG_APP, false);
    cyd_font_draw_in_box(0, 122, CYD_SCREEN_W, 20, "請用指尖或觸控筆輕壓準星正中心", COL_GOLD, COL_BG_APP, false);
    cyd_font_draw_in_box(0, 146, CYD_SCREEN_W, 18,
                         allow_cancel ? "（30 秒不點自動取消，沿用原校正）" : "（日後按板子背面 BOOT 鍵可隨時重校）",
                         COL_MUTED, COL_BG_APP, false);
    draw_target_crosshair(tx, ty, COL_ORANGE, COL_WHITE);

    /* 確保前一次按壓已完全放開 */
    wait_release();
    vTaskDelay(pdMS_TO_TICKS(140));

    int64_t deadline = allow_cancel ? (esp_timer_get_time() + CAL_STEP_TIMEOUT_US) : 0;
    if (!sample_stable_press(5, deadline, ox, oy)) return false;
    draw_target_crosshair(tx, ty, COL_GREEN, COL_GREEN);

    wait_release();
    vTaskDelay(pdMS_TO_TICKS(180));
    return true;
}

static void map_raw_with_cal(const touch_cal_t *cal, uint16_t rx, uint16_t ry, int *out_x, int *out_y)
{
    int32_t ax = cal->swap_xy ? (int32_t)ry : (int32_t)rx;
    int32_t ay = cal->swap_xy ? (int32_t)rx : (int32_t)ry;

    int32_t dx_raw = cal->raw_right - cal->raw_left;
    int32_t dy_raw = cal->raw_bottom - cal->raw_top;
    if (dx_raw == 0 || dy_raw == 0) {
        *out_x = 0;
        *out_y = 0;
        return;
    }

    int32_t sx = CAL_X1 + ((ax - cal->raw_left) * (CAL_X2 - CAL_X1)) / dx_raw;
    int32_t sy = CAL_Y2 + ((ay - cal->raw_top) * (CAL_Y3 - CAL_Y2)) / dy_raw;

    bool cur_left = cyd_display_is_usb_left();
    if (cur_left != (cal->cal_usb_left != 0)) {
        sx = (CYD_SCREEN_W - 1) - sx;
        sy = (CYD_SCREEN_H - 1) - sy;
    }

    if (sx < 0) sx = 0;
    if (sx >= CYD_SCREEN_W) sx = CYD_SCREEN_W - 1;
    if (sy < 0) sy = 0;
    if (sy >= CYD_SCREEN_H) sy = CYD_SCREEN_H - 1;
    *out_x = (int)sx;
    *out_y = (int)sy;
}

esp_err_t cyd_touch_run_calibration(void)
{
    cyd_display_notify_activity();
    /* 已有可用校正時（執行中由 BOOT 鍵／PC 觸發），允許逾時取消，避免主畫面無限期停擺 */
    const bool allow_cancel = s_calibrated;

    while (1) {
        uint16_t rx1 = 0, ry1 = 0, rx2 = 0, ry2 = 0, rx3 = 0, ry3 = 0;
        if (!wait_cal_tap(CAL_X1, CAL_Y1, "步驟 1 / 4：請點【左上角】橘色準星", allow_cancel, &rx1, &ry1) ||
            !wait_cal_tap(CAL_X2, CAL_Y2, "步驟 2 / 4：請點【右上角】橘色準星", allow_cancel, &rx2, &ry2) ||
            !wait_cal_tap(CAL_X3, CAL_Y3, "步驟 3 / 4：請點【右下角】橘色準星", allow_cancel, &rx3, &ry3)) {
            goto cancelled;
        }

        int32_t dx = abs((int32_t)rx2 - (int32_t)rx1);
        int32_t dy = abs((int32_t)ry2 - (int32_t)ry1);
        touch_cal_t nc = {
            .magic = TOUCH_MAGIC,
            .cal_usb_left = cyd_display_is_usb_left() ? 1 : 0,
        };
        if (dx >= dy) {
            nc.swap_xy = 0;
            nc.raw_left = (int32_t)rx1;
            nc.raw_right = (int32_t)rx2;
            nc.raw_top = ((int32_t)ry1 + (int32_t)ry2) / 2;
            nc.raw_bottom = (int32_t)ry3;
        } else {
            nc.swap_xy = 1;
            nc.raw_left = (int32_t)ry1;
            nc.raw_right = (int32_t)ry2;
            nc.raw_top = ((int32_t)rx1 + (int32_t)rx2) / 2;
            nc.raw_bottom = (int32_t)rx3;
        }

        if (abs(nc.raw_right - nc.raw_left) < CAL_MIN_RAW_SPAN ||
            abs(nc.raw_bottom - nc.raw_top) < CAL_MIN_RAW_SPAN) {
            cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
            cyd_font_draw_in_box(0, 96, CYD_SCREEN_W, 24, "⚠ 取樣點距離過近", COL_GOLD, COL_BG_APP, true);
            cyd_font_draw_in_box(0, 126, CYD_SCREEN_W, 20, "請依序點擊三個不同角落，重新開始...", COL_WHITE, COL_BG_APP, false);
            vTaskDelay(pdMS_TO_TICKS(1100));
            continue;
        }

        /* 步驟 4 / 4：左下角獨立第 4 點實測驗收，確保 4 角皆準確才存入 NVS */
        uint16_t rvx = 0, rvy = 0;
        cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
        cyd_font_draw_in_box(0, 68, CYD_SCREEN_W, 24, "步驟 4 / 4：準度驗收測試", COL_GREEN, COL_BG_APP, true);
        cyd_font_draw_in_box(0, 98, CYD_SCREEN_W, 20, "請點【左下角】青色準星完成驗證", COL_WHITE, COL_BG_APP, false);
        draw_target_crosshair(CAL_VX, CAL_VY, COL_CYAN, COL_GOLD);

        wait_release();
        vTaskDelay(pdMS_TO_TICKS(140));

        int64_t vdeadline = allow_cancel ? (esp_timer_get_time() + CAL_STEP_TIMEOUT_US) : 0;
        if (!sample_stable_press(4, vdeadline, &rvx, &rvy)) {
            goto cancelled;
        }
        wait_release();

        int test_x = 0, test_y = 0;
        map_raw_with_cal(&nc, rvx, rvy, &test_x, &test_y);
        cyd_fill_rect(test_x - 3, test_y - 3, 7, 7, COL_PINK);

        if (abs(test_x - CAL_VX) <= CAL_VERIFY_TOL_PX && abs(test_y - CAL_VY) <= CAL_VERIFY_TOL_PX) {
            s_cal = nc;
            s_calibrated = true;
            nvs_handle_t h;
            if (nvs_open(TOUCH_NVS_NS, NVS_READWRITE, &h) == ESP_OK) {
                nvs_set_blob(h, TOUCH_NVS_KEY, &s_cal, sizeof(s_cal));
                nvs_commit(h);
                nvs_close(h);
            }
            cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
            cyd_font_draw_in_box(0, 96, CYD_SCREEN_W, 24, "✓ 觸控校正精準通過！", COL_GREEN, COL_BG_APP, true);
            char info[96];
            snprintf(info, sizeof(info), "驗收落點 (%d, %d) · 已寫入晶片記憶", test_x, test_y);
            cyd_font_draw_in_box(0, 126, CYD_SCREEN_W, 20, info, COL_CYAN, COL_BG_APP, false);
            vTaskDelay(pdMS_TO_TICKS(750));
            cyd_display_notify_activity();
            return ESP_OK;
        }

        cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
        cyd_font_draw_in_box(0, 94, CYD_SCREEN_W, 24, "⚠ 驗收誤差偏大，自動重校", COL_RED, COL_BG_APP, true);
        char err_msg[96];
        snprintf(err_msg, sizeof(err_msg), "偵測落點 (%d, %d) 偏離目標 (%d, %d)", test_x, test_y, CAL_VX, CAL_VY);
        cyd_font_draw_in_box(0, 124, CYD_SCREEN_W, 20, err_msg, COL_GOLD, COL_BG_APP, false);
        vTaskDelay(pdMS_TO_TICKS(1200));
    }

cancelled:
    /* 逾時取消：s_cal 未被改動，沿用原校正 */
    cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
    cyd_font_draw_in_box(0, 100, CYD_SCREEN_W, 24, "已取消校正，沿用原本設定", COL_GOLD, COL_BG_APP, true);
    vTaskDelay(pdMS_TO_TICKS(900));
    cyd_display_notify_activity();
    return ESP_ERR_TIMEOUT;
}

bool cyd_touch_read(cyd_touch_point_t *out)
{
    if (!out || !s_calibrated) return false;
    uint16_t rx = 0, ry = 0;
    if (!read_raw_median(&rx, &ry)) return false;

    out->raw_x = rx;
    out->raw_y = ry;
    map_raw_with_cal(&s_cal, rx, ry, &out->x, &out->y);
    return true;
}
