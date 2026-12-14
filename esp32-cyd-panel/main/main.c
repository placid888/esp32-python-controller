/**
 * @file main.c
 * @brief ESP32-2432S028 (CYD Guition 2USB) 雙模觸控戰術副螢幕主程式入口
 */

#include "cyd_comm.h"
#include "cyd_display.h"
#include "cyd_font.h"
#include "cyd_touch.h"
#include "cyd_ui.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "esp_log.h"
#include "nvs_flash.h"

static const char *TAG = "CYD_MAIN";

void app_main(void)
{
    esp_err_t ret = nvs_flash_init();
    if (ret == ESP_ERR_NVS_NO_FREE_PAGES || ret == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        ret = nvs_flash_init();
    }
    ESP_ERROR_CHECK(ret);

    ESP_LOGI(TAG, "初始化 ST7789 320x240 顯示器與 PWM 背光...");
    ESP_ERROR_CHECK(cyd_display_init());

    ESP_LOGI(TAG, "掛載 Flash 抗鋸齒繁體中文字庫...");
    cyd_font_init();

    ESP_LOGI(TAG, "初始化 XPT2046 電阻觸控...");
    ESP_ERROR_CHECK(cyd_touch_init());

    if (!cyd_touch_is_calibrated() || cyd_touch_check_boot_trigger()) {
        ESP_LOGI(TAG, "開機啟動 4 步含驗收之觸控螢幕精準校正...");
        cyd_touch_run_calibration();
    }

    cyd_ui_init();

    ESP_LOGI(TAG, "啟動 USB UART0 + Wi-Fi UDP :%d 雙模通訊...", CYD_UDP_PORT);
    ESP_ERROR_CHECK(cyd_comm_init(cyd_ui_on_json));

    while (1) {
        cyd_ui_tick();
        vTaskDelay(pdMS_TO_TICKS(25));
    }
}
