#pragma once
// 電腦副屏：從 USB（usb_link.h）或 TCP 8893 收主控台送來的 JPEG（1024×600），交給 screen.c 顯示。
//
// 主控台 → 板子，每格：
//   "S31F" + 長度 u32 + 序號 u32 + 旗標 u32 + JPEG
//   旗標 bit0＝電腦閒置，可進螢幕保護；bit2＝分條（畫質優先，會抖色）；bit3＝接受觸控；
//   bit4~5＝主控台設定的傳輸方式（1 自動、2 USB、3 Wi-Fi；0＝舊版主控台，下面的 S31I、S31W 都不送）
//   分條：每 24 行一張 JPEG，共 25 張，各加 16 位元組開頭（前 4 個是長度），補到 16 的倍數
//   長度 0 是保持連線用，畫面沒變時每秒一次
// 板子 → 主控台，每格收下後回：
//   "S31A" + 序號 u32
// 板子 → 主控台，手指按下、移動、放開時（主控台有設 bit3 才送）：
//   "S31T" + u32：bit0~11＝X、bit12~23＝Y、bit31＝按著
// 板子 → 主控台，每次保持連線與狀態改變時：
//   "S31I" + u32：bit0＝遊戲模式，bit4~5＝在板子上點選的傳輸方式（主控台照做後，從旗標看到就清掉）
//   "S31W" + 板子的 Wi-Fi 位址（聲音仍走 Wi-Fi）
// 同時只服務一條連線；USB 開通道時會中斷 TCP。
//
// 手機畫面：手機連 TCP 8895，先送 "S31P" + 6 位數配對碼 + 兩個 0（共 12 位元組），板子回 "S31O" + u32（0 可以、1 配對碼不對、2 忙碌）。
//   之後格式和上面相同（只有 S31F、S31A、S31I），JPEG 是 1024×608（最下面 8 行不顯示），旗標都是 0。
//   手機優先：接上時電腦副屏先停（S31I bit0 也會是 1），手機停了電腦再自己接回來。遊戲模式也能看，但刻意放慢，把時間留給按鍵。
// JPEG 的顏色要用 BT.601 縮限範圍（Y 16~235），不是一般 JPEG 的 0~255，因為硬體解碼器固定這樣還原。
// 數字都是 little-endian。4 秒沒收到東西就當斷線，回到狀態頁。

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include "esp_err.h"

#define PC_SCREEN_PORT 8893
#define PHONE_SCREEN_PORT 8895

typedef enum { PC_LINK_NONE, PC_LINK_AUTO, PC_LINK_USB, PC_LINK_WIFI } pc_link_t;

// notify：有新畫面或連線狀態改變時呼叫
esp_err_t pc_screen_start(void (*notify)(void));
// 遊戲模式時關掉：中斷目前連線、不接新連線
void pc_screen_set_enabled(bool on);
void pc_screen_halt(bool on);     // 更新韌體時：電腦與手機的畫面都不收
bool phone_screen_active(void);  // 手機正在傳，而且至少收到一格
bool pc_screen_active(void);     // 已連線而且至少收到一格
pc_link_t pc_screen_link(void);  // 目前走哪一條（NONE＝沒連線）
pc_link_t pc_screen_pref(void);  // 傳輸方式設定：剛在板子上點的，或主控台最後告訴我們的
void pc_screen_pref_next(void);  // 自動 → USB → Wi-Fi，請主控台照做
pc_link_t pc_screen_wish(void);  // 板子上點了、主控台還沒照做的（NONE＝沒有）
void pc_screen_note_pref(int v); // 主控台目前的設定（ping 帶來的）
bool pc_screen_idle(void);       // 主控台回報電腦閒置中
void pc_screen_touch(int x, int y, bool down);
uint32_t pc_screen_seq(void);    // 最新一格的編號（0＝沒有）
// 把最新一格解到 out（RGB565，1024×600，已抖色）
bool pc_screen_decode(uint16_t *out);

// 靜態圖：1024×608 的 JPEG 先解到 tmp（RGB888），抖色後放進 out（1024×600）。和 pc_screen_decode 由同一個工作呼叫
bool pc_screen_decode_still(const uint8_t *jpg, size_t len, uint8_t *tmp, size_t tmp_len, uint16_t *out);

// 顯示緩衝大小
#define PC_SCREEN_FB_BYTES (1024 * 600 * 2)
