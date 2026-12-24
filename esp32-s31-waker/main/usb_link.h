#pragma once
// 副屏的 USB 通道：和鍵鼠同一條線的另一個介面（WinUSB，免裝驅動），內容格式與 TCP 相同，見 pc_screen.h。
// 主控台先用控制傳輸開通道（帶一個號碼），板子清掉殘留資料、回 "S31O"+號碼，之後才開始傳。

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// 由同一個工作使用
void usb_link_wait_open(uint32_t *nonce);       // 等主控台開通道
bool usb_link_recv(void *p, size_t n);          // false：逾時、拔線、關閉或重開
bool usb_link_alive(void);

bool usb_link_send(const void *p, size_t n);    // 不會等；呼叫端自己排隊
