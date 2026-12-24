#pragma once
// 聽聲音釣魚：甩竿 → 等水聲（USB 喇叭音量連續超過門檻）→ 收竿 → 再甩。
// 只在遊戲模式運作；切走、拔線、電腦睡眠都會自動停止。指令與回覆格式和 esp32-uac-fishing 相同。

#include <stdbool.h>
#include <stdint.h>
#include "cJSON.h"
#include "esp_err.h"
#include "lwip/sockets.h"

typedef struct {
    bool armed;
    bool hearing;                   // 電腦有在往板子的喇叭送聲音
    uint32_t casts, catches;        // 這一次的次數
    uint16_t level, threshold;
} fish_view_t;

esp_err_t fish_start(void);
// NULL 成功；否則是錯誤代碼。會自動切到遊戲模式
const char *fish_arm(void);
void fish_disarm(void);
bool fish_armed(void);
void fish_view(fish_view_t *out);
// 處理 fish_* 指令，回傳要送回去的 JSON 字串；不是這類指令就回 NULL
char *fish_cmd(const char *action, const cJSON *doc, int sock, const struct sockaddr_in *from);
