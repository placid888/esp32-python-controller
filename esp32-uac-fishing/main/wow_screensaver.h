#pragma once

#include <stdint.h>

typedef void (*wow_draw_text_fn)(int x, int y, const char *s, int scale, uint16_t color);

/**
 * Render one frame of the WoW Chibi Alliance vs Horde all-classes battle screensaver
 * directly into the 240x135 RGB565 big-endian framebuffer.
 */
void wow_screensaver_render(uint16_t *fb, int w, int h, uint32_t now_ms, wow_draw_text_fn draw_text);
