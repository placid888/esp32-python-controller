#pragma once
// 7 吋螢幕：主頁（副屏與遊戲模式同一套按鈕）、電腦副屏、手機畫面、攻略、控制台、設定、螢幕保護（變暗＋時鐘換位置）、關背光。
// 觸碰或指令可喚醒。

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"
#include "esp_http_server.h"

typedef enum { SCREEN_STATUS = 0, SCREEN_SAVER, SCREEN_OFF, SCREEN_PC, SCREEN_GAME, SCREEN_GUIDE, SCREEN_PHONE, SCREEN_SETTINGS, SCREEN_UPDATE, SCREEN_PANEL } screen_mode_t;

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

// wake：使用者在螢幕上按「喚醒電腦」時呼叫，不能卡住
esp_err_t screen_start(screen_info_fn info, void (*wake)(void));
screen_mode_t screen_mode(void);
const char *screen_mode_name(void);
screen_cfg_t screen_get_cfg(void);
// 修正到合法範圍後套用並存進 NVS，回傳實際生效的值
screen_cfg_t screen_set_cfg(screen_cfg_t c);
// 立刻切換（測試或遙控用），之後照常計時
void screen_show(screen_mode_t m);
// 等於手指在這個位置點一下（遙控或測試用；副屏顯示中只會喚醒）
void screen_tap(int x, int y);
// 電腦滑鼠移到攻略頁或控制台上：on＝顯示游標、wheel＝往後翻幾頁（負數往前）、click＝在這裡點一下。其他頁面沒有作用
void screen_pointer(int x, int y, bool on, int wheel, bool click);
// 主控台定時來問：在任務清單上點了哪裡。n 每點一次加一（0＝還沒點過），page 是 -1 表示要看清單
void screen_guide_event(int *n, int *page, int *y, int *age_ms);
// 控制台：主控台定時來問有沒有打開、點了哪裡。n 每點一次加一，v 是點的時候顯示的是第幾版頁面
typedef struct { bool open; int n, x, y, v, age_ms; } panel_event_t;
void screen_panel_event(bool fight, bool guide, panel_event_t *e);    // fight＝戰鬥循環在跑；guide＝請打開任務攻略
// 主控台回報電腦目前的喇叭：1 原本的、2 S31
void screen_note_pc(int spk);
// 在主頁按了幾次「切喇叭」，主控台看到變了就去換
int screen_spk_taps(void);
// 亮起來並顯示一段訊息（例如已送出喚醒封包）；字要在 tools/gen_font.py 的字庫內
void screen_notice(const char *text);
// GET /screen.bmp：目前畫面內容，要帶配對碼（見 guide.h）
esp_err_t screen_bmp_handler(httpd_req_t *req);
