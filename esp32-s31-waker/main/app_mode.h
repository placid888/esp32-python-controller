#pragma once
// 副屏模式：全速顯示電腦畫面，按鍵停用。遊戲模式：停止收圖解碼，按鍵優先。
// 開機一律是副屏模式，按鍵要有人切過去才會啟用。USB 在兩種模式都保持連線。

#include <stdbool.h>

typedef enum { APP_MODE_SCREEN = 0, APP_MODE_GAME } app_mode_t;

void app_mode_init(void);
app_mode_t app_mode_get(void);
const char *app_mode_name(void);     // "screen"／"game"
// 可從任何工作呼叫；切換前一定先放開所有按鍵
void app_mode_set(app_mode_t m);
// 更新韌體時：切到副屏模式並鎖住，電腦與手機的畫面也不收
void app_mode_hold(bool on);