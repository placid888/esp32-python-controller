#include "guide.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "cJSON.h"
#include "driver/jpeg_decode.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_partition.h"
#include "esp_random.h"
#include "esp_rom_crc.h"
#include "nvs.h"
#include "pc_screen.h"

#define SLOT 0x40000                 // 每頁一格：第一個 4 KB 是開頭，後面是 JPEG
#define SECTOR 0x1000
#define MAX_PAGES 31
#define JH 608
#define LIVE_MAX 6
#define LIVE_BYTES (1024 * 1024)

static const char *TAG = "guide";

typedef struct {
    char magic[4];                   // "S31G"，最後才寫，寫到一半斷電就當沒有這頁
    uint32_t id, len, crc;           // id 一直往上加，也是排列順序
    char title[96];
} head_t;

static const esp_partition_t *s_part;
static SemaphoreHandle_t s_lock;     // 保護下面的目錄與 Flash 內容
static struct { head_t h; int slot; } s_page[MAX_PAGES];   // 依 id 排好
static int s_n;
static uint32_t s_next_id = 1;
static volatile uint32_t s_ver;
static volatile uint32_t s_show_id;
static char s_code[7];
static void (*s_notify)(void);
static uint8_t *s_live;              // 即時頁：一頁頁的「長度 + JPEG」，由 s_lock 保護
static size_t s_live_at[LIVE_MAX];
static int s_live_n;
static volatile int s_live_show;     // 要翻到第幾頁，1 起算
static volatile bool s_live_list;
static uint8_t *s_pnl;               // 控制台頁面的 JPEG，由 s_lock 保護
static size_t s_pnl_len;
static volatile int s_pnl_v;
static uint8_t *s_in, *s_out;        // 讀檔與解碼用
static size_t s_out_len;

static bool jpeg_ok(const uint8_t *p, size_t n)
{
    jpeg_decode_picture_info_t i;
    return n > 100 && jpeg_decoder_get_info(p, n, &i) == ESP_OK && i.width == 1024 && i.height == JH;
}

static void changed(void)
{
    s_ver++;
    s_notify();
}

// ---------- 儲存 ----------

static void scan(void)
{
    int slots = s_part->size / SLOT;
    for (int s = 0; s < slots && s < MAX_PAGES; s++) {
        head_t h;
        if (esp_partition_read(s_part, s * SLOT, &h, sizeof(h)) != ESP_OK) continue;
        if (memcmp(h.magic, "S31G", 4) != 0 || h.len > GUIDE_MAX_BYTES) continue;
        h.title[sizeof(h.title) - 1] = '\0';
        int i = s_n++;
        for (; i > 0 && s_page[i - 1].h.id > h.id; i--) s_page[i] = s_page[i - 1];
        s_page[i].h = h;
        s_page[i].slot = s;
        if (h.id >= s_next_id) s_next_id = h.id + 1;
    }
}

static int free_slot(void)
{
    int slots = s_part->size / SLOT;
    for (int s = 0; s < slots && s < MAX_PAGES; s++) {
        bool used = false;
        for (int i = 0; i < s_n; i++) used |= s_page[i].slot == s;
        if (!used) return s;
    }
    return -1;
}

// 清除與寫入時整顆 CPU 會停一下，分小段做，中間讓出來給按鍵與畫面
static esp_err_t store(int slot, const head_t *h, const uint8_t *jpg)
{
    uint32_t base = slot * SLOT, end = SECTOR + ((h->len + SECTOR - 1) & ~(SECTOR - 1));
    esp_err_t r = ESP_OK;
    for (uint32_t o = 0; r == ESP_OK && o < end; o += SECTOR) {
        r = esp_partition_erase_range(s_part, base + o, SECTOR);
        vTaskDelay(1);
        if (r == ESP_OK && o >= SECTOR) {
            uint32_t at = o - SECTOR, n = h->len - at < SECTOR ? h->len - at : SECTOR;
            r = esp_partition_write(s_part, base + o, jpg + at, n);
            vTaskDelay(1);
        }
    }
    return r == ESP_OK ? esp_partition_write(s_part, base, h, sizeof(*h)) : r;
}

static const char *add(const uint8_t *jpg, size_t len, const char *title, bool show, uint32_t *id)
{
    if (!jpeg_ok(jpg, len)) return "bad_image";
    head_t h = { .len = len, .crc = esp_rom_crc32_le(0, jpg, len) };
    memcpy(h.magic, "S31G", 4);
    strlcpy(h.title, title, sizeof(h.title));
    const char *err = NULL;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    int slot = free_slot();
    if (slot < 0) {
        err = "full";
    } else {
        h.id = *id = s_next_id++;
        if (store(slot, &h, jpg) != ESP_OK) {
            err = "flash_failed";
        } else {
            s_page[s_n].h = h;
            s_page[s_n].slot = slot;
            s_n++;
        }
    }
    xSemaphoreGive(s_lock);
    if (err) return err;
    if (show) s_show_id = h.id;
    changed();
    return NULL;
}

static bool del(uint32_t id, bool all)
{
    bool hit = all;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    for (int i = s_n - 1; i >= 0; i--) {
        if (!all && s_page[i].h.id != id) continue;
        if (esp_partition_erase_range(s_part, s_page[i].slot * SLOT, SECTOR) != ESP_OK) {
            hit = false;
            break;
        }
        memmove(&s_page[i], &s_page[i + 1], (s_n - 1 - i) * sizeof(s_page[0]));
        s_n--;
        hit = true;
        vTaskDelay(1);
    }
    xSemaphoreGive(s_lock);
    changed();
    return hit;
}

// ---------- 顯示 ----------

uint8_t *guide_scratch(size_t *len)
{
    *len = s_out_len;
    return s_out;
}

int guide_count(void) { return s_live_n + s_n; }
int guide_live_count(void) { return s_live_n; }
bool guide_live_list(void) { return s_live_n && s_live_list; }
uint32_t guide_version(void) { return s_ver; }
const char *guide_code(void) { return s_code; }

int guide_take_show(void)
{
    int live = s_live_show;
    if (live) {
        s_live_show = 0;
        return live <= s_live_n ? live - 1 : s_live_n - 1;
    }
    uint32_t id = s_show_id;
    if (!id) return -1;
    s_show_id = 0;
    int r = -1;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    for (int i = 0; i < s_n; i++) if (s_page[i].h.id == id) r = s_live_n + i;
    xSemaphoreGive(s_lock);
    return r;
}

bool guide_draw(int i, uint16_t *out)
{
    xSemaphoreTake(s_lock, portMAX_DELAY);
    uint32_t len = 0;
    const int page = i;
    bool live = i >= 0 && i < s_live_n, ok = live;
    if (live) {
        const uint8_t *p = s_live + s_live_at[i];
        memcpy(&len, p, 4);
        memcpy(s_in, p + 4, len);
    } else {
        i -= s_live_n;
        ok = i >= 0 && i < s_n;
    }
    if (ok && !live) {
        len = s_page[i].h.len;
        ok = esp_partition_read(s_part, s_page[i].slot * SLOT + SECTOR, s_in, len) == ESP_OK &&
             esp_rom_crc32_le(0, s_in, len) == s_page[i].h.crc;
    }
    xSemaphoreGive(s_lock);
    if (ok) ok = pc_screen_decode_still(s_in, len, s_out, s_out_len, out);
    if (!ok) ESP_LOGW(TAG, "第 %d 頁讀不出來", page + 1);
    return ok;
}

int guide_panel(void) { return s_pnl_v; }

static void set_panel(uint8_t *jpg, size_t len, int v)
{
    xSemaphoreTake(s_lock, portMAX_DELAY);
    uint8_t *old = s_pnl;
    s_pnl = jpg;
    s_pnl_len = len;
    s_pnl_v = v;
    xSemaphoreGive(s_lock);
    free(old);
}

void guide_panel_clear(void)
{
    if (s_part && s_pnl_v) set_panel(NULL, 0, 0);
}

bool guide_panel_draw(uint16_t *out)
{
    if (!s_pnl_v) return false;
    xSemaphoreTake(s_lock, portMAX_DELAY);
    size_t len = s_pnl_len;
    if (len) memcpy(s_in, s_pnl, len);
    xSemaphoreGive(s_lock);
    return len && pc_screen_decode_still(s_in, len, s_out, s_out_len, out);
}

// ---------- 手機介面 ----------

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
    return ESP_FAIL;                 // 沒收完的內容不要了，關掉連線
}

bool guide_allowed(httpd_req_t *req)
{
    char c[8] = "";
    if (httpd_req_get_hdr_value_str(req, "X-Code", c, sizeof(c)) == ESP_OK && strcmp(c, s_code) == 0) return true;
    vTaskDelay(pdMS_TO_TICKS(1000));  // 一秒只能猜一次
    return false;
}

static bool query(httpd_req_t *req, const char *key, char *v, size_t n)
{
    char q[48];
    return httpd_req_get_url_query_str(req, q, sizeof(q)) == ESP_OK && httpd_query_key_value(q, key, v, n) == ESP_OK;
}

static int hex(char c) { return c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : -1; }

static void percent_decode(char *s)
{
    char *o = s;
    for (; *s; s++) {
        if (*s == '%' && hex(s[1]) >= 0 && hex(s[2]) >= 0) {
            *o++ = hex(s[1]) << 4 | hex(s[2]);
            s += 2;
        } else {
            *o++ = *s == '+' ? ' ' : *s;
        }
    }
    *o = '\0';
}

static esp_err_t on_list(httpd_req_t *req)
{
    if (!guide_allowed(req)) return fail(req, "403 Forbidden", "bad_code");
    cJSON *o = cJSON_CreateObject(), *a;
    cJSON_AddStringToObject(o, "status", "ok");
    cJSON_AddNumberToObject(o, "max", MAX_PAGES);
    cJSON_AddNumberToObject(o, "max_bytes", GUIDE_MAX_BYTES);
    a = cJSON_AddArrayToObject(o, "pages");
    xSemaphoreTake(s_lock, portMAX_DELAY);
    for (int i = 0; i < s_n; i++) {
        cJSON *p = cJSON_CreateObject();
        cJSON_AddNumberToObject(p, "id", s_page[i].h.id);
        cJSON_AddStringToObject(p, "title", s_page[i].h.title);
        cJSON_AddNumberToObject(p, "bytes", s_page[i].h.len);
        cJSON_AddItemToArray(a, p);
    }
    xSemaphoreGive(s_lock);
    char *s = cJSON_PrintUnformatted(o);
    cJSON_Delete(o);
    if (!s) return httpd_resp_send_500(req);
    esp_err_t r = reply(req, "200 OK", s);
    free(s);
    return r;
}

// 收完整份內容；沒收完回 NULL
static uint8_t *read_body(httpd_req_t *req)
{
    uint8_t *b = heap_caps_malloc(req->content_len, MALLOC_CAP_SPIRAM);
    size_t got = 0;
    int waits = 0;
    while (b && got < req->content_len) {
        int n = httpd_req_recv(req, (char *)b + got, req->content_len - got);
        if (n == HTTPD_SOCK_ERR_TIMEOUT && ++waits < 3) continue;
        if (n <= 0) {
            free(b);
            return NULL;
        }
        got += n;
    }
    return b;
}

static esp_err_t on_live(httpd_req_t *req)
{
    if (!guide_allowed(req)) return fail(req, "403 Forbidden", "bad_code");
    if (req->content_len > LIVE_BYTES) return fail(req, "413 Content Too Large", "too_big");
    uint8_t *b = NULL;
    size_t at[LIVE_MAX], o = 0;
    int n = 0;
    if (req->content_len) {
        if (!(b = read_body(req))) return ESP_FAIL;
        while (o < req->content_len) {
            uint32_t len = 0;
            if (req->content_len - o > 4) memcpy(&len, b + o, 4);
            if (n == LIVE_MAX || len == 0 || len > GUIDE_MAX_BYTES || len > req->content_len - o - 4 || !jpeg_ok(b + o + 4, len)) {
                free(b);
                return fail(req, "400 Bad Request", "bad_image");
            }
            at[n++] = o;
            o += 4 + len;
        }
    }
    char v[4] = "";
    int show = query(req, "show", v, sizeof(v)) ? atoi(v) : 0;
    bool list = query(req, "list", v, sizeof(v)) && v[0] == '1';
    xSemaphoreTake(s_lock, portMAX_DELAY);
    uint8_t *old = s_live;
    s_live_list = list;
    s_live = b;
    s_live_n = n;
    memcpy(s_live_at, at, n * sizeof(at[0]));
    xSemaphoreGive(s_lock);
    free(old);
    if (show > 0 && n) s_live_show = show;
    changed();
    return reply(req, "200 OK", "{\"status\":\"ok\"}");
}

static esp_err_t on_panel(httpd_req_t *req)
{
    if (!guide_allowed(req)) return fail(req, "403 Forbidden", "bad_code");
    if (req->content_len == 0 || req->content_len > GUIDE_MAX_BYTES) return fail(req, "413 Content Too Large", "too_big");
    char q[8] = "";
    int v = query(req, "v", q, sizeof(q)) ? atoi(q) : 0;
    if (v < 1 || v > 9999) return fail(req, "400 Bad Request", "no_v");
    uint8_t *b = read_body(req);
    if (!b) return ESP_FAIL;
    if (!jpeg_ok(b, req->content_len)) {
        free(b);
        return fail(req, "400 Bad Request", "bad_image");
    }
    set_panel(b, req->content_len, v);
    s_notify();
    return reply(req, "200 OK", "{\"status\":\"ok\"}");
}

static esp_err_t on_add(httpd_req_t *req)
{
    if (!guide_allowed(req)) return fail(req, "403 Forbidden", "bad_code");
    if (req->content_len == 0 || req->content_len > GUIDE_MAX_BYTES) return fail(req, "413 Content Too Large", "too_big");
    const size_t got = req->content_len;
    uint8_t *b = read_body(req);
    char *title = heap_caps_calloc(1, 400, MALLOC_CAP_SPIRAM);
    if (!b || !title) {
        free(b);
        free(title);
        return ESP_FAIL;
    }
    httpd_req_get_hdr_value_str(req, "X-Title", title, 400);
    percent_decode(title);
    char v[4] = "";
    bool show = query(req, "show", v, sizeof(v)) && v[0] == '1';
    uint32_t id = 0;
    const char *err = add(b, got, title, show, &id);
    free(b);
    free(title);
    if (err) return fail(req, strcmp(err, "full") == 0 ? "507 Insufficient Storage" : "400 Bad Request", err);
    ESP_LOGI(TAG, "收到第 %d 頁，%u KB", s_n, (unsigned)(got / 1024));
    char j[48];
    snprintf(j, sizeof(j), "{\"status\":\"ok\",\"id\":%lu}", (unsigned long)id);
    return reply(req, "200 OK", j);
}

static esp_err_t on_delete(httpd_req_t *req)
{
    if (!guide_allowed(req)) return fail(req, "403 Forbidden", "bad_code");
    char v[12] = "";
    if (!query(req, "id", v, sizeof(v))) return fail(req, "400 Bad Request", "no_id");
    if (!del(strtoul(v, NULL, 10), strcmp(v, "all") == 0)) return fail(req, "404 Not Found", "not_found");
    return reply(req, "200 OK", "{\"status\":\"ok\"}");
}

void guide_register(httpd_handle_t srv)
{
    if (!s_part) return;
    const httpd_uri_t u[] = {
        { .uri = "/guide", .method = HTTP_GET, .handler = on_list },
        { .uri = "/guide", .method = HTTP_POST, .handler = on_add },
        { .uri = "/guide/delete", .method = HTTP_POST, .handler = on_delete },
        { .uri = "/guide/live", .method = HTTP_POST, .handler = on_live },
        { .uri = "/guide/panel", .method = HTTP_POST, .handler = on_panel },
    };
    for (int i = 0; i < 5; i++) httpd_register_uri_handler(srv, &u[i]);
}

static void load_code(void)
{
    nvs_handle_t h;
    size_t n = sizeof(s_code);
    if (nvs_open("guide", NVS_READWRITE, &h) != ESP_OK) {
        snprintf(s_code, sizeof(s_code), "%06lu", (unsigned long)(esp_random() % 1000000));
        return;
    }
    if (nvs_get_str(h, "code", s_code, &n) != ESP_OK || strlen(s_code) != 6) {
        snprintf(s_code, sizeof(s_code), "%06lu", (unsigned long)(esp_random() % 1000000));
        nvs_set_str(h, "code", s_code);
        nvs_commit(h);
    }
    nvs_close(h);
}

esp_err_t guide_start(void (*notify)(void))
{
    s_notify = notify;
    load_code();
    s_lock = xSemaphoreCreateMutex();
    const esp_partition_t *p = esp_partition_find_first(ESP_PARTITION_TYPE_DATA, ESP_PARTITION_SUBTYPE_ANY, "guide");
    if (!s_lock || !p) return ESP_ERR_NOT_FOUND;
    jpeg_decode_memory_alloc_cfg_t in = { .buffer_direction = JPEG_DEC_ALLOC_INPUT_BUFFER };
    jpeg_decode_memory_alloc_cfg_t out = { .buffer_direction = JPEG_DEC_ALLOC_OUTPUT_BUFFER };
    size_t got = 0;
    s_in = jpeg_alloc_decoder_mem(GUIDE_MAX_BYTES, &in, &got);
    s_out = jpeg_alloc_decoder_mem(1024 * JH * 3, &out, &s_out_len);
    if (!s_in || !s_out) return ESP_ERR_NO_MEM;
    s_part = p;
    scan();
    ESP_LOGI(TAG, "攻略 %d 頁", s_n);
    return ESP_OK;
}
