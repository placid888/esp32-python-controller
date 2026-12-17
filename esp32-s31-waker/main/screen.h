#pragma once
// 7 吋螢幕：狀態頁或電腦副屏、螢幕保護（變暗＋時鐘換位置）、關背光。觸碰或指令可喚醒。

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"
#include "esp_http_server.h"

typedef enum { SCREEN_STATUS = 0, SCREEN_SAVER, SCREEN_OFF, SCREEN_PC } screen_mode_t;

typedef struct {
    uint16_t saver_s;   // 幾秒沒碰就進螢幕保護（10~3600，不能停用）
    uint32_t off_s;     // 幾秒沒碰就關背光（0＝不關，否則一定大於 saver_s）
    uint8_t bright;     // 狀態頁亮度 %
    uint8_t dim;        // 螢幕保護亮度 %
} screen_cfg_t;

// 狀態頁要顯示的內容，由 main.c 提供
typedef struct {
    bool wifi_up;
    bool setup_ap;      // 正在開設定熱點
    char ip[16];
    bool eth_ok;        // 網孔晶片初始化成功
    bool eth_link;
    bool target_set;
    char target[18];
} screen_info_t;

typedef void (*screen_info_fn)(screen_info_t *out);

esp_err_t screen_start(screen_info_fn info);
screen_mode_t screen_mode(void);
const char *screen_mode_name(void);
screen_cfg_t screen_get_cfg(void);
// 修正到合法範圍後套用並存進 NVS，回傳實際生效的值
screen_cfg_t screen_set_cfg(screen_cfg_t c);
// 立刻切換（測試或遙控用），之後照常計時
void screen_show(screen_mode_t m);
// 亮起來並顯示一段訊息（例如已送出喚醒封包）；字要在 tools/gen_font.py 的字庫內
void screen_notice(const char *text);
// GET /screen.bmp：目前畫面內容
esp_err_t screen_bmp_handler(httpd_req_t *req);
