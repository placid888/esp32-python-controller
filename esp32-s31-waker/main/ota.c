#include "ota.h"

#include <stdio.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "esp_app_desc.h"
#include "esp_app_format.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_ota_ops.h"
#include "esp_system.h"
#include "app_mode.h"
#include "fish.h"
#include "guide.h"

#define STABLE_S 20
#define GIVE_UP_S 180
#define CHUNK 4096

static const char *TAG = "ota";
static volatile ota_state_t s_state;
static volatile int s_percent;

ota_state_t ota_view(int *percent)
{
    *percent = s_percent;
    return s_state;
}

const char *ota_version(void) { return esp_app_get_description()->version; }

static bool pending(void)
{
    esp_ota_img_states_t st;
    return esp_ota_get_state_partition(esp_ota_get_running_partition(), &st) == ESP_OK && st == ESP_OTA_IMG_PENDING_VERIFY;
}

bool ota_check_boot(bool online)
{
    static int up, good;
    if (up == 0 && !pending()) return false;
    up++;
    good = online ? good + 1 : 0;
    if (good >= STABLE_S) {
        esp_err_t r = esp_ota_mark_app_valid_cancel_rollback();
        ESP_LOGI(TAG, "新程式運作正常，確認使用：%s", esp_err_to_name(r));
        return false;
    }
    if (up >= GIVE_UP_S) {
        ESP_LOGE(TAG, "新程式一直連不上 Wi-Fi，退回上一版");
        esp_ota_mark_app_invalid_rollback_and_reboot();
        return false;                // 沒有上一版可退
    }
    return true;
}

static esp_err_t reply(httpd_req_t *req, const char *status, const char *json)
{
    httpd_resp_set_status(req, status);
    httpd_resp_set_type(req, "application/json");
    return httpd_resp_sendstr(req, json);
}

static esp_err_t fail(httpd_req_t *req, const char *status, const char *msg)
{
    char b[64];
    snprintf(b, sizeof(b), "{\"status\":\"error\",\"msg\":\"%s\"}", msg);
    httpd_resp_set_hdr(req, "Connection", "close");
    reply(req, status, b);
    return ESP_FAIL;
}

static esp_err_t on_info(httpd_req_t *req)
{
    if (!guide_allowed(req)) return fail(req, "403 Forbidden", "bad_code");
    const esp_app_desc_t *d = esp_app_get_description();
    const esp_partition_t *p = esp_ota_get_running_partition(), *next = esp_ota_get_next_update_partition(NULL);
    char b[224];
    snprintf(b, sizeof(b), "{\"status\":\"ok\",\"version\":\"%s\",\"built\":\"%s %s\",\"slot\":\"%s\",\"pending\":%s,\"max_bytes\":%lu}",
             d->version, d->date, d->time, p->label, pending() ? "true" : "false", (unsigned long)(next ? next->size : 0));
    return reply(req, "200 OK", b);
}

// 是不是這塊板子的這個程式。內容完整與否由 esp_ota_end 比對雜湊
static const char *check(const uint8_t *b, size_t len)
{
    const esp_app_desc_t *me = esp_app_get_description();
    esp_image_header_t h;
    esp_app_desc_t d;
    const size_t at = sizeof(h) + sizeof(esp_image_segment_header_t);
    if (len < at + sizeof(d)) return "not_firmware";
    memcpy(&h, b, sizeof(h));
    memcpy(&d, b + at, sizeof(d));
    if (h.magic != ESP_IMAGE_HEADER_MAGIC || d.magic_word != ESP_APP_DESC_MAGIC_WORD) return "not_firmware";
    if (h.chip_id != CONFIG_IDF_FIRMWARE_CHIP_ID) return "wrong_chip";
    if (strncmp(d.project_name, me->project_name, sizeof(d.project_name)) != 0) return "wrong_project";
    return NULL;
}

static uint8_t *receive(httpd_req_t *req)
{
    uint8_t *b = heap_caps_malloc(req->content_len, MALLOC_CAP_SPIRAM);
    size_t got = 0;
    int waits = 0;
    while (b && got < req->content_len) {
        size_t left = req->content_len - got;
        int n = httpd_req_recv(req, (char *)b + got, left < 16384 ? left : 16384);
        if (n == HTTPD_SOCK_ERR_TIMEOUT && ++waits < 3) continue;
        if (n <= 0) {
            free(b);
            return NULL;
        }
        waits = 0;
        got += n;
        s_percent = (uint64_t)got * 100 / req->content_len;
    }
    return b;
}

// 一次一小段，中間讓出來給畫面
static const char *write_app(const uint8_t *b, size_t len)
{
    const esp_partition_t *p = esp_ota_get_next_update_partition(NULL);
    esp_ota_handle_t h;
    if (!p) return "no_slot";
    esp_err_t r = esp_ota_begin(p, OTA_WITH_SEQUENTIAL_WRITES, &h);
    if (r != ESP_OK) return "flash_failed";
    for (size_t o = 0; r == ESP_OK && o < len; o += CHUNK) {
        r = esp_ota_write(h, b + o, len - o < CHUNK ? len - o : CHUNK);
        s_percent = (uint64_t)o * 100 / len;
        vTaskDelay(1);
    }
    if (r != ESP_OK) {
        esp_ota_abort(h);
        return "flash_failed";
    }
    r = esp_ota_end(h);
    if (r != ESP_OK) return r == ESP_ERR_OTA_VALIDATE_FAILED ? "bad_image" : "flash_failed";
    return esp_ota_set_boot_partition(p) == ESP_OK ? NULL : "flash_failed";
}

static esp_err_t on_update(httpd_req_t *req)
{
    if (!guide_allowed(req)) return fail(req, "403 Forbidden", "bad_code");
    const esp_partition_t *p = esp_ota_get_next_update_partition(NULL);
    if (req->content_len == 0 || !p || req->content_len > p->size) return fail(req, "413 Content Too Large", "too_big");
    if (pending()) return fail(req, "409 Conflict", "verifying");    // 剛更新完還沒確認，先別蓋掉可以退回的那一版
    s_percent = 0;
    s_state = OTA_RECEIVING;
    ESP_LOGI(TAG, "開始接收 %u KB", (unsigned)(req->content_len / 1024));
    uint8_t *b = receive(req);
    if (!b) {
        s_state = OTA_IDLE;
        ESP_LOGW(TAG, "沒收完，不更新");
        return ESP_FAIL;
    }
    const char *err = check(b, req->content_len);
    if (!err) {
        // 從這裡開始不送按鍵、不收畫面
        fish_disarm();
        app_mode_hold(true);
        s_percent = 0;
        s_state = OTA_WRITING;
        err = write_app(b, req->content_len);
        if (err) app_mode_hold(false);
    }
    free(b);
    if (err) {
        s_state = OTA_IDLE;
        ESP_LOGE(TAG, "更新失敗：%s", err);
        return fail(req, "400 Bad Request", err);
    }
    s_percent = 100;
    s_state = OTA_DONE;
    ESP_LOGI(TAG, "更新完成，重新開機；這個工作的堆疊最少剩 %u", (unsigned)uxTaskGetStackHighWaterMark(NULL));
    reply(req, "200 OK", "{\"status\":\"ok\"}");
    vTaskDelay(pdMS_TO_TICKS(1200));
    esp_restart();
    return ESP_OK;
}

void ota_register(httpd_handle_t srv)
{
    const httpd_uri_t u[] = {
        { .uri = "/update", .method = HTTP_GET, .handler = on_info },
        { .uri = "/update", .method = HTTP_POST, .handler = on_update },
    };
    for (int i = 0; i < 2; i++) httpd_register_uri_handler(srv, &u[i]);
}
