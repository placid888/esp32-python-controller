#include "app_mode.h"

#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "esp_log.h"
#include "pc_screen.h"
#include "usb_hid.h"
#include "xinput.h"

static SemaphoreHandle_t s_lock;
static volatile app_mode_t s_mode = APP_MODE_SCREEN;
static bool s_hold;

void app_mode_init(void)
{
    s_lock = xSemaphoreCreateMutex();
    configASSERT(s_lock);
}

app_mode_t app_mode_get(void) { return s_mode; }

const char *app_mode_name(void) { return s_mode == APP_MODE_GAME ? "game" : "screen"; }

static void change(app_mode_t m)
{
    if (m != s_mode) {
        usb_hid_set_enabled(false);
        xinput_neutral();
        s_mode = m;
        pc_screen_set_enabled(m == APP_MODE_SCREEN);
        if (m == APP_MODE_GAME) usb_hid_set_enabled(true);
        ESP_LOGI("mode", "切換到%s", m == APP_MODE_GAME ? "遊戲模式" : "副屏模式");
    }
}

void app_mode_set(app_mode_t m)
{
    xSemaphoreTake(s_lock, portMAX_DELAY);
    if (!s_hold) change(m);
    xSemaphoreGive(s_lock);
}

void app_mode_hold(bool on)
{
    xSemaphoreTake(s_lock, portMAX_DELAY);
    if (on) change(APP_MODE_SCREEN);
    s_hold = on;
    pc_screen_halt(on);
    xSemaphoreGive(s_lock);
}