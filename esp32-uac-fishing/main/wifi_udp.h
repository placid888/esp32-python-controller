#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define UDP_SERVER_PORT 8888

void wifi_udp_start(void);
bool wifi_udp_is_connected(void);
void wifi_udp_get_ip(char *buf, size_t len);

// Push a real-time fishing event JSON packet to subscribed Python client (if any)
void wifi_udp_push_event(const char *event_name, uint16_t level, uint16_t peak, uint32_t elapsed_ms);
