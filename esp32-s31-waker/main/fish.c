#include "fish.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/idf_additions.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "app_mode.h"
#include "usb_audio.h"
#include "usb_hid.h"

#define BITE_HITS 2                 // 連續 40 ms 超過門檻才算水聲
#define HOLD_MS 50
#define BITE_WAIT_MS 350            // 聽到水聲到收竿
#define LOOT_WAIT_MS 1800
#define LURE_WAIT_MS 5800           // 上餌要讀條
#define OPEN_WAIT_MS 1500
#define TRASH_WAIT_MS 1200

static const char *TAG = "fish";

typedef enum { IDLE, LURE, OPEN, TRASH, CASTING, COOLDOWN, LISTENING, BITE, RECAST } state_t;
static const char *const STATE[] = { "IDLE (SAFE)", "LURE", "OPEN", "TRASH", "CASTING", "SETTLING", "LISTENING", "BITE!", "LOOT WAIT" };

typedef struct {
    uint32_t threshold;
    char cast_key[16], interact_key[16], lure_key[16], open_key[16], trash_key[16];
    uint32_t lure_interval_s, open_every, trash_every;      // 0＝不用
    uint32_t cast_ignore_ms, max_listen_ms;
    uint32_t max_casts, max_catches;                        // 0＝不限
} config_t;

static config_t s_cfg = {
    .threshold = 60, .cast_key = "-", .interact_key = "f", .lure_key = "8", .open_key = "9", .trash_key = "0",
    .cast_ignore_ms = 2200, .max_listen_ms = 22000,
};
static struct { uint32_t casts, catches, run_casts, run_catches, timeouts, lures, opens, trashes; } s_n;
static state_t s_state;
static volatile bool s_armed;
static uint32_t s_run;                                      // 每次開始加一，讓狀態機知道要重來
static bool s_want_lure, s_want_open, s_want_trash;
static SemaphoreHandle_t s_lock;                            // 以上全部與訂閱者
static int s_sock = -1;
static struct sockaddr_in s_sub;

static void lock(void) { xSemaphoreTake(s_lock, portMAX_DELAY); }
static void unlock(void) { xSemaphoreGive(s_lock); }
static uint32_t ms_now(void) { return esp_timer_get_time() / 1000; }

// ---------- 回報 ----------

// 要持有鎖
static void add_counts(cJSON *o)
{
#define N(k) cJSON_AddNumberToObject(o, #k, s_n.k)
    N(casts); N(catches); N(run_casts); N(run_catches); N(timeouts); N(lures); N(opens); N(trashes);
#undef N
    cJSON_AddStringToObject(o, "state", STATE[s_state]);
    cJSON_AddBoolToObject(o, "armed", s_armed);
    cJSON_AddNumberToObject(o, "level", usb_audio_level());
    cJSON_AddNumberToObject(o, "peak", usb_audio_peak());
    cJSON_AddNumberToObject(o, "threshold", s_cfg.threshold);
}

static char *print(cJSON *o)
{
    char *s = cJSON_PrintUnformatted(o);
    cJSON_Delete(o);
    return s;
}

static void push(const char *event, uint32_t elapsed)
{
    lock();
    int sock = s_sock;
    struct sockaddr_in to = s_sub;
    char *s = NULL;
    if (sock >= 0) {
        cJSON *o = cJSON_CreateObject();
        cJSON_AddStringToObject(o, "type", "fish_event");
        cJSON_AddStringToObject(o, "event", event);
        cJSON_AddNumberToObject(o, "elapsed_ms", elapsed);
        add_counts(o);
        cJSON_AddNumberToObject(o, "max_casts", s_cfg.max_casts);
        cJSON_AddNumberToObject(o, "max_catches", s_cfg.max_catches);
        s = print(o);
    }
    unlock();
    if (s) sendto(sock, s, strlen(s), 0, (struct sockaddr *)&to, sizeof(to));
    free(s);
}

static char *status(const char *action)
{
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "ok");
    cJSON_AddStringToObject(o, "action", action);
    cJSON_AddBoolToObject(o, "usb_mounted", usb_hid_is_mounted());
    cJSON_AddBoolToObject(o, "audio_streaming", usb_audio_streaming());
    lock();
    add_counts(o);
    cJSON *c = cJSON_AddObjectToObject(o, "config");
#define S(k) cJSON_AddStringToObject(c, #k, s_cfg.k)
#define N(k) cJSON_AddNumberToObject(c, #k, s_cfg.k)
    S(cast_key); S(interact_key); S(lure_key); S(open_key); S(trash_key);
    N(lure_interval_s); N(open_every); N(trash_every); N(cast_ignore_ms); N(max_listen_ms); N(max_casts); N(max_catches);
#undef S
#undef N
    unlock();
    return print(o);
}

static char *error(const char *action, const char *msg)
{
    cJSON *o = cJSON_CreateObject();
    cJSON_AddStringToObject(o, "status", "error");
    cJSON_AddStringToObject(o, "action", action);
    cJSON_AddStringToObject(o, "msg", msg);
    return print(o);
}

// ---------- 開始與停止 ----------

bool fish_armed(void) { return s_armed; }

const char *fish_arm(void)
{
    if (!usb_hid_is_mounted()) return "usb_not_ready";
    app_mode_set(APP_MODE_GAME);
    lock();
    bool fresh = !s_armed;
    if (fresh) {
        s_n.run_casts = s_n.run_catches = 0;
        s_state = CASTING;
        s_run++;
        s_armed = true;
    }
    unlock();
    if (fresh) push("armed", 0);
    return NULL;
}

void fish_disarm(void)
{
    if (!s_lock) return;
    lock();
    bool was = s_armed;
    s_armed = false;
    s_state = IDLE;
    unlock();
    if (!was) return;
    usb_hid_release_all();
    push("disarmed", 0);
}

void fish_view(fish_view_t *v)
{
    *v = (fish_view_t){ .armed = s_armed, .hearing = usb_audio_streaming(), .casts = s_n.run_casts, .catches = s_n.run_catches,
                        .level = usb_audio_level(), .threshold = s_cfg.threshold };
}

// ---------- 狀態機 ----------

// 已經停止或重新開始就不改，免得把停止蓋掉
static bool go(uint32_t run, state_t next, uint32_t *count)
{
    lock();
    bool ok = s_armed && s_run == run;
    if (ok) {
        s_state = next;
        if (count) (*count)++;
    }
    unlock();
    return ok;
}

static void fish_task(void *arg)
{
    uint32_t run = 0, since = 0, wait = 0, cast_at = 0, lure_at = 0, open_cast = 0, trash_cast = 0, beat = 0;
    for (;; vTaskDelay(pdMS_TO_TICKS(15))) {
        uint32_t t = ms_now();
        if (t - beat >= 2000) {
            beat = t;
            push("heartbeat", 0);
        }
        if (!s_armed) continue;
        if (!usb_hid_is_mounted() || app_mode_get() != APP_MODE_GAME) {
            ESP_LOGW(TAG, "電腦斷線、睡眠或離開遊戲模式，停止釣魚");
            fish_disarm();
            continue;
        }
        lock();
        config_t c = s_cfg;
        state_t st = s_state;
        uint32_t r = s_run, casts = s_n.casts, rc = s_n.run_casts, rk = s_n.run_catches;
        bool lure = s_want_lure, open = s_want_open, trash = s_want_trash;
        unlock();
        if (r != run) {
            run = r;
            lure_at = 0;
            open_cast = trash_cast = casts;
        }

        switch (st) {
        case CASTING:
            if ((c.max_casts && rc >= c.max_casts) || (c.max_catches && rk >= c.max_catches)) {
                fish_disarm();
                push("goal_reached", 0);
                break;
            }
            lure = lure || (c.lure_interval_s && (!lure_at || t - lure_at >= c.lure_interval_s * 1000));
            open = open || (c.open_every && casts - open_cast >= c.open_every);
            trash = trash || (c.trash_every && casts - trash_cast >= c.trash_every);
            if (lure || open || trash) {
                const char *key = lure ? c.lure_key : open ? c.open_key : c.trash_key;
                lock();
                if (lure) { s_want_lure = false; lure_at = t; }
                else if (open) { s_want_open = false; open_cast = casts; }
                else { s_want_trash = false; trash_cast = casts; }
                unlock();
                if (!go(run, lure ? LURE : open ? OPEN : TRASH, NULL)) break;
                if (usb_hid_tap_combo(key, HOLD_MS)) {
                    lock();
                    (*(lure ? &s_n.lures : open ? &s_n.opens : &s_n.trashes))++;
                    unlock();
                    push(lure ? "lure" : open ? "open" : "trash", 0);
                }
                wait = lure ? LURE_WAIT_MS : open ? OPEN_WAIT_MS : TRASH_WAIT_MS;
                since = ms_now();
            } else if (usb_hid_tap_combo(c.cast_key, HOLD_MS)) {
                lock();
                s_n.run_casts++;
                unlock();
                if (!go(run, COOLDOWN, &s_n.casts)) break;
                since = cast_at = ms_now();
                push("cast", 0);
            }
            break;
        case COOLDOWN:                                      // 甩竿本身的聲音不算
            if (t - since < c.cast_ignore_ms) break;
            usb_audio_reset_hits();
            go(run, LISTENING, NULL);
            since = t;
            break;
        case LISTENING:
            if (usb_audio_hits() >= BITE_HITS) {
                go(run, BITE, NULL);
                since = t;
                push("bite", t - cast_at);
            } else if (t - since >= c.max_listen_ms) {
                go(run, RECAST, &s_n.timeouts);
                wait = LOOT_WAIT_MS;
                since = t;
                push("timeout", t - cast_at);
            }
            break;
        case BITE:
            if (t - since < BITE_WAIT_MS) break;
            if (usb_hid_tap_combo(c.interact_key, HOLD_MS)) {
                lock();
                s_n.catches++;
                s_n.run_catches++;
                unlock();
                push("reel", t - cast_at);
            }
            go(run, RECAST, NULL);
            wait = LOOT_WAIT_MS;
            since = ms_now();
            break;
        case LURE:
        case OPEN:
        case TRASH:
        case RECAST:
            if (t - since >= wait) go(run, CASTING, NULL);
            break;
        case IDLE:
            break;
        }
    }
}

// ---------- 指令 ----------

static void set_num(const cJSON *doc, const char *key, uint32_t *out, uint32_t lo, uint32_t hi)
{
    const cJSON *j = cJSON_GetObjectItem(doc, key);
    if (cJSON_IsNumber(j)) *out = j->valuedouble < lo ? lo : j->valuedouble > hi ? hi : (uint32_t)j->valuedouble;
}

static void set_key(const cJSON *doc, const char *key, char out[16])
{
    const cJSON *j = cJSON_GetObjectItem(doc, key);
    if (cJSON_IsString(j) && j->valuestring[0] && strlen(j->valuestring) < 16) strcpy(out, j->valuestring);
}

char *fish_cmd(const char *action, const cJSON *doc, int sock, const struct sockaddr_in *from)
{
    if (strncmp(action, "fish_", 5) != 0 || !s_lock) return NULL;
    const char *what = action + 5;
    if (strcmp(what, "start") == 0) {
        // 遠端開始要明確帶確認；手機連按兩次後主控台才會帶
        const cJSON *j = cJSON_GetObjectItem(doc, "confirm");
        const char *err = cJSON_IsString(j) && strcmp(j->valuestring, "phone") == 0 ? fish_arm() : "boot_button_required";
        if (err) return error(action, err);
    } else if (strcmp(what, "stop") == 0) {
        fish_disarm();
    } else if (strcmp(what, "reset_stats") == 0) {
        lock();
        memset(&s_n, 0, sizeof(s_n));
        s_run++;                                            // 清包、開箱的間隔從頭算
        unlock();
        push("reset_stats", 0);
    } else if (strcmp(what, "action") == 0) {
        const cJSON *j = cJSON_GetObjectItem(doc, "what");
        const char *w = cJSON_IsString(j) ? j->valuestring : "";
        lock();
        if (strcmp(w, "lure") == 0) s_want_lure = true;
        else if (strcmp(w, "open") == 0) s_want_open = true;
        else if (strcmp(w, "trash") == 0) s_want_trash = true;
        unlock();
    } else if (strcmp(what, "subscribe") == 0) {
        const cJSON *j = cJSON_GetObjectItem(doc, "port");
        lock();
        s_sub = *from;
        if (cJSON_IsNumber(j) && j->valueint > 0 && j->valueint < 65536) s_sub.sin_port = htons(j->valueint);
        s_sock = sock;
        unlock();
    } else if (strcmp(what, "config") == 0) {
        lock();
        set_num(doc, "threshold", &s_cfg.threshold, 10, 950);
        set_key(doc, "cast_key", s_cfg.cast_key);
        set_key(doc, "interact_key", s_cfg.interact_key);
        set_key(doc, "lure_key", s_cfg.lure_key);
        set_key(doc, "open_key", s_cfg.open_key);
        set_key(doc, "trash_key", s_cfg.trash_key);
        set_num(doc, "lure_interval_s", &s_cfg.lure_interval_s, 0, 86400);
        set_num(doc, "open_every", &s_cfg.open_every, 0, 65535);
        set_num(doc, "trash_every", &s_cfg.trash_every, 0, 65535);
        set_num(doc, "cast_ignore_ms", &s_cfg.cast_ignore_ms, 500, 8000);
        set_num(doc, "max_listen_ms", &s_cfg.max_listen_ms, 5000, 35000);
        set_num(doc, "max_casts", &s_cfg.max_casts, 0, 1000000);
        set_num(doc, "max_catches", &s_cfg.max_catches, 0, 1000000);
        usb_audio_set_threshold(s_cfg.threshold);
        unlock();
    } else if (strcmp(what, "status") != 0) {
        return NULL;
    }
    return status(action);
}

esp_err_t fish_start(void)
{
    s_lock = xSemaphoreCreateMutex();
    if (!s_lock) return ESP_ERR_NO_MEM;
    // 不碰快閃記憶體，堆疊可以放外接記憶體
    return xTaskCreatePinnedToCoreWithCaps(fish_task, "fish", 6144, NULL, 5, NULL, 0, MALLOC_CAP_SPIRAM) == pdPASS ? ESP_OK : ESP_ERR_NO_MEM;
}
