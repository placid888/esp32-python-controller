/**
 * @file cyd_touch.c
 * @brief XPT2046 軟體 SPI 驅動、中位數濾波、NVS 3 點校正與 180° 自動鏡像實作
 */

#include "cyd_touch.h"
#include "cyd_display.h"
#include "cyd_font.h"
#include "cyd_pins.h"
#include <stdlib.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "driver/gpio.h"
#include "esp_rom_sys.h"
#include "esp_log.h"
#include "nvs_flash.h"
#include "nvs.h"

static const char *TAG = "CYD_TOUCH";

#define XPT_CMD_X       0xD0U
#define XPT_CMD_Y       0x90U
#define TOUCH_NVS_NS    "cyd_touch"
#define TOUCH_NVS_KEY   "cal_v2"
#define TOUCH_MAGIC     0x43594454U /* "CYDT" */

#define CAL_X1          35
#define CAL_Y1          35
#define CAL_X2          285
#define CAL_Y2          35
#define CAL_X3          285
#define CAL_Y3          205

typedef struct {
    uint32_t magic;
    uint8_t swap_xy;
    uint8_t cal_usb_left; /* 紀錄校正當下的螢幕方向，之後若切換 180° 自動同步翻轉觸控座標 */
    int32_t raw_left;
    int32_t raw_right;
    int32_t raw_top;
    int32_t raw_bottom;
} touch_cal_t;

/* 預載 CYD 2.8" XPT2046 典型橫向預設值（即使尚未跑 3 點校正也能直接點選操作！） */
static touch_cal_t s_cal = {
    .magic = TOUCH_MAGIC,
    .swap_xy = 1,
    .cal_usb_left = 1,
    .raw_left = 3650,
    .raw_right = 420,
    .raw_top = 3580,
    .raw_bottom = 460,
};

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

static bool read_raw_median(uint16_t *rx, uint16_t *ry)
{
    if (gpio_get_level(CYD_TOUCH_PIN_IRQ) != 0) return false;
    uint16_t xs[5], ys[5];
    for (int i = 0; i < 5; i++) {
        xs[i] = xpt_read_ch(XPT_CMD_X);
        ys[i] = xpt_read_ch(XPT_CMD_Y);
    }
    qsort(xs, 5, sizeof(uint16_t), cmp_u16);
    qsort(ys, 5, sizeof(uint16_t), cmp_u16);
    *rx = xs[2];
    *ry = ys[2];
    return (*rx > 50 && *rx < 4050 && *ry > 50 && *ry < 4050);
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

    /* 同時嘗試讀取新命名空間或既有烤箱專案 touch_cal 的校正資料 */
    nvs_handle_t h;
    if (nvs_open(TOUCH_NVS_NS, NVS_READONLY, &h) == ESP_OK) {
        touch_cal_t tmp;
        size_t len = sizeof(tmp);
        if (nvs_get_blob(h, TOUCH_NVS_KEY, &tmp, &len) == ESP_OK &&
            tmp.magic == TOUCH_MAGIC && tmp.raw_right != tmp.raw_left && tmp.raw_bottom != tmp.raw_top) {
            s_cal = tmp;
            ESP_LOGI(TAG, "已載入 CYD 觸控校正資料 (usb_left=%u)", s_cal.cal_usb_left);
        }
        nvs_close(h);
    }
    return ESP_OK;
}

bool cyd_touch_is_pressed(void)
{
    return gpio_get_level(CYD_TOUCH_PIN_IRQ) == 0;
}

static void wait_cal_tap(int tx, int ty, const char *step_txt, uint16_t *ox, uint16_t *oy)
{
    cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
    cyd_font_draw_in_box(0, 76, CYD_SCREEN_W, 24, "觸控螢幕 3 點校正", COL_CYAN, COL_BG_APP, true);
    cyd_font_draw_in_box(0, 108, CYD_SCREEN_W, 20, step_txt, COL_WHITE, COL_BG_APP, false);
    cyd_font_draw_in_box(0, 134, CYD_SCREEN_W, 20, "請點擊橘色十字準星中心", COL_MUTED, COL_BG_APP, false);
    cyd_draw_crosshair(tx, ty, 14, COL_ORANGE);

    while (cyd_touch_is_pressed()) vTaskDelay(pdMS_TO_TICKS(20));
    vTaskDelay(pdMS_TO_TICKS(120));

    uint32_t sx = 0, sy = 0;
    int cnt = 0;
    while (cnt < 3) {
        uint16_t rx = 0, ry = 0;
        if (read_raw_median(&rx, &ry)) {
            sx += rx;
            sy += ry;
            cnt++;
            vTaskDelay(pdMS_TO_TICKS(30));
        } else {
            sx = sy = 0;
            cnt = 0;
            vTaskDelay(pdMS_TO_TICKS(20));
        }
    }
    *ox = (uint16_t)(sx / 3);
    *oy = (uint16_t)(sy / 3);
    cyd_draw_crosshair(tx, ty, 14, COL_GREEN);
    while (cyd_touch_is_pressed()) vTaskDelay(pdMS_TO_TICKS(20));
    vTaskDelay(pdMS_TO_TICKS(180));
}

esp_err_t cyd_touch_run_calibration(void)
{
    cyd_display_notify_activity();
    uint16_t rx1 = 0, ry1 = 0, rx2 = 0, ry2 = 0, rx3 = 0, ry3 = 0;
    wait_cal_tap(CAL_X1, CAL_Y1, "步驟 1 / 3：左上角", &rx1, &ry1);
    wait_cal_tap(CAL_X2, CAL_Y2, "步驟 2 / 3：右上角", &rx2, &ry2);
    wait_cal_tap(CAL_X3, CAL_Y3, "步驟 3 / 3：右下角", &rx3, &ry3);

    int32_t dx = abs((int32_t)rx2 - (int32_t)rx1);
    int32_t dy = abs((int32_t)ry2 - (int32_t)ry1);
    touch_cal_t nc = {
        .magic = TOUCH_MAGIC,
        .cal_usb_left = cyd_display_is_usb_left() ? 1 : 0,
    };
    if (dx >= dy) {
        nc.swap_xy = 0;
        nc.raw_left = rx1; nc.raw_right = rx2;
        nc.raw_top = ry2;  nc.raw_bottom = ry3;
    } else {
        nc.swap_xy = 1;
        nc.raw_left = ry1; nc.raw_right = ry2;
        nc.raw_top = rx2;  nc.raw_bottom = rx3;
    }
    if (nc.raw_right == nc.raw_left || nc.raw_bottom == nc.raw_top) {
        return ESP_ERR_INVALID_STATE;
    }
    s_cal = nc;
    nvs_handle_t h;
    if (nvs_open(TOUCH_NVS_NS, NVS_READWRITE, &h) == ESP_OK) {
        nvs_set_blob(h, TOUCH_NVS_KEY, &s_cal, sizeof(s_cal));
        nvs_commit(h);
        nvs_close(h);
    }
    cyd_fill_rect(0, 0, CYD_SCREEN_W, CYD_SCREEN_H, COL_BG_APP);
    cyd_font_draw_in_box(0, 106, CYD_SCREEN_W, 24, "✓ 觸控校正完成並已儲存！", COL_GREEN, COL_BG_APP, true);
    vTaskDelay(pdMS_TO_TICKS(550));
    return ESP_OK;
}

bool cyd_touch_read(cyd_touch_point_t *out)
{
    if (!out) return false;
    uint16_t rx = 0, ry = 0;
    if (!read_raw_median(&rx, &ry)) return false;

    out->raw_x = rx;
    out->raw_y = ry;
    int32_t ax = s_cal.swap_xy ? (int32_t)ry : (int32_t)rx;
    int32_t ay = s_cal.swap_xy ? (int32_t)rx : (int32_t)ry;

    int32_t sx = CAL_X1 + ((ax - s_cal.raw_left) * (CAL_X2 - CAL_X1)) / (s_cal.raw_right - s_cal.raw_left);
    int32_t sy = CAL_Y2 + ((ay - s_cal.raw_top) * (CAL_Y3 - CAL_Y2)) / (s_cal.raw_bottom - s_cal.raw_top);

    /* 若使用者事後將螢幕旋轉了 180°，觸控座標自動鏡像補償，免重做校正！ */
    bool cur_left = cyd_display_is_usb_left();
    if (cur_left != (s_cal.cal_usb_left != 0)) {
        sx = (CYD_SCREEN_W - 1) - sx;
        sy = (CYD_SCREEN_H - 1) - sy;
    }

    if (sx < 0) sx = 0;
    if (sx >= CYD_SCREEN_W) sx = CYD_SCREEN_W - 1;
    if (sy < 0) sy = 0;
    if (sy >= CYD_SCREEN_H) sy = CYD_SCREEN_H - 1;
    out->x = (int)sx;
    out->y = (int)sy;
    return true;
}
