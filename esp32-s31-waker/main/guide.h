#pragma once
// 攻略頁：手機把圖文排成 1024×600 的頁面傳來，存在 Flash 的 guide 分割區，遊戲模式中翻看。
//
// HTTP（80 埠，都要帶標頭 X-Code: 螢幕上顯示的 6 位數配對碼；不對回 403）：
//   GET  /guide                    → {"status":"ok","max":31,"max_bytes":258048,"pages":[{"id":1,"title":"..","bytes":n},..]}
//   POST /guide?show=1             → 內容是一頁 JPEG，標頭 X-Title 是網址編碼的名稱；show＝馬上翻到這頁。回 {"status":"ok","id":n}
//   POST /guide/delete?id=3 或 all → 刪一頁或全部
//   POST /guide/live?show=1        → 即時頁（主控台送的任務攻略），只放記憶體、排在最前面，每次整組換掉；內容是一頁頁的「長度 u32 + JPEG」，
//                                    空的就清掉。show＝馬上翻到第幾頁（1 起算）；沒帶就只更新內容，不打擾目前的畫面。
//                                    再帶 &list=1 表示這組是任務清單：點一下不翻頁，而是由 UDP {"action":"guide"} 回報點了哪裡
//   POST /guide/panel?v=7         → 控制台頁面（一張 JPEG，只放記憶體）；v 是主控台的編號 1~9999，點選時會原樣回報，才知道當時點的是哪一版畫面
// JPEG：1024×608（最下面 8 行不顯示；手機壓的是 4:2:0，高度要是 16 的倍數），顏色同 pc_screen.h 用縮限範圍。

#include <stdbool.h>
#include <stdint.h>
#include "esp_err.h"
#include "esp_http_server.h"

#define GUIDE_MAX_BYTES (0x40000 - 0x1000)

esp_err_t guide_start(void (*notify)(void));
void guide_register(httpd_handle_t srv);
bool guide_allowed(httpd_req_t *req);     // 配對碼對不對；不對會先等 1 秒
const char *guide_code(void);
uint8_t *guide_scratch(size_t *len);      // 解 1024×608 用的暫存，只給畫面工作用
int guide_count(void);               // 即時頁加上存著的頁
int guide_live_count(void);
bool guide_live_list(void);          // 即時頁是不是任務清單
uint32_t guide_version(void);        // 內容有變就加一
int guide_take_show(void);           // 手機要求翻到第幾頁（0 起算），沒有回 -1；取走就清掉
// 把第 i 頁畫到 out（RGB565，1024×600），由畫面工作呼叫
bool guide_draw(int i, uint16_t *out);
// 控制台頁面：目前是第幾版（0＝還沒收到）、畫出來、離開時丟掉（下次打開才不會看到舊的狀態）
int guide_panel(void);
bool guide_panel_draw(uint16_t *out);
void guide_panel_clear(void);
