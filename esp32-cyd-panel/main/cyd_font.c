/**
 * @file cyd_font.c
 * @brief Flash 分區 mmap 雙字號（16px + 20px）4-bit 抗鋸齒繁體字庫實作
 */

#include "cyd_font.h"
#include "cyd_display.h"
#include <string.h>
#include "esp_log.h"
#include "esp_partition.h"
#include "spi_flash_mmap.h"

static const char *TAG = "CYD_FONT";

typedef struct __attribute__((packed)) {
    char magic[4];
    uint16_t version;
    uint16_t table_count;
    uint32_t table0_off;
    uint32_t table1_off;
} font_file_hdr_t;

typedef struct __attribute__((packed)) {
    uint16_t codepoint;
    uint8_t adv_w;
    uint8_t box_w;
    uint8_t box_h;
    int8_t x_off;
    int8_t y_off;
    uint8_t reserved;
    uint32_t data_off;
} font_glyph_t;

typedef struct {
    uint16_t line_height;
    uint16_t glyph_count;
    const font_glyph_t *glyphs;
} font_table_view_t;

static const uint8_t *s_mmap_base = NULL;
static size_t s_mmap_size = 0;
static esp_partition_mmap_handle_t s_mmap_handle = 0;
static font_table_view_t s_tbl16 = {0};
static font_table_view_t s_tbl20 = {0};
static bool s_ready = false;

static bool parse_table(uint32_t off, font_table_view_t *out)
{
    if (off + 4 > s_mmap_size) return false;
    uint16_t lh = 0, cnt = 0;
    memcpy(&lh, s_mmap_base + off, 2);
    memcpy(&cnt, s_mmap_base + off + 2, 2);
    if (off + 4 + (size_t)cnt * sizeof(font_glyph_t) > s_mmap_size) return false;
    out->line_height = lh;
    out->glyph_count = cnt;
    out->glyphs = (const font_glyph_t *)(s_mmap_base + off + 4);
    return cnt > 0;
}

esp_err_t cyd_font_init(void)
{
    const esp_partition_t *part = esp_partition_find_first(ESP_PARTITION_TYPE_DATA, 0x40, "font_data");
    if (!part) {
        ESP_LOGW(TAG, "找不到 font_data 分區，將退回 5x7 ASCII 備援字型");
        return ESP_ERR_NOT_FOUND;
    }

    const void *ptr = NULL;
    esp_err_t err = esp_partition_mmap(part, 0, part->size, ESP_PARTITION_MMAP_DATA, &ptr, &s_mmap_handle);
    if (err != ESP_OK || !ptr) {
        ESP_LOGW(TAG, "mmap font_data 失敗: %s", esp_err_to_name(err));
        return err;
    }

    s_mmap_base = (const uint8_t *)ptr;
    s_mmap_size = part->size;

    const font_file_hdr_t *hdr = (const font_file_hdr_t *)s_mmap_base;
    if (memcmp(hdr->magic, "CYDF", 4) != 0 || hdr->version != 1 || hdr->table_count < 2) {
        ESP_LOGW(TAG, "font_data 尚未燒錄有效 CYDF 字庫（請燒錄 cyd_zh_font.bin 至 0x160000）");
        return ESP_ERR_INVALID_STATE;
    }

    if (!parse_table(hdr->table0_off, &s_tbl16) || !parse_table(hdr->table1_off, &s_tbl20)) {
        ESP_LOGE(TAG, "字庫索引損壞");
        return ESP_ERR_INVALID_SIZE;
    }

    s_ready = true;
    ESP_LOGI(TAG, "抗鋸齒繁體字庫就緒：%upx (%u 字) + %upx (%u 字)",
             s_tbl16.line_height, s_tbl16.glyph_count,
             s_tbl20.line_height, s_tbl20.glyph_count);
    return ESP_OK;
}

bool cyd_font_is_ready(void)
{
    return s_ready;
}

/* O(log N) 二分搜尋字元點陣 */
static const font_glyph_t *find_glyph(const font_table_view_t *tbl, uint16_t cp)
{
    int lo = 0, hi = (int)tbl->glyph_count - 1;
    while (lo <= hi) {
        int mid = lo + ((hi - lo) >> 1);
        uint16_t mcp = tbl->glyphs[mid].codepoint;
        if (mcp == cp) return &tbl->glyphs[mid];
        if (mcp < cp) lo = mid + 1;
        else hi = mid - 1;
    }
    return NULL;
}

/* 解碼單個 UTF-8 字元並推進指標 */
static uint32_t next_utf8(const char **p)
{
    const uint8_t *s = (const uint8_t *)(*p);
    if (!*s) return 0;
    uint32_t cp = 0;
    if ((s[0] & 0x80U) == 0) {
        cp = s[0];
        *p += 1;
    } else if ((s[0] & 0xE0U) == 0xC0U && s[1]) {
        cp = ((uint32_t)(s[0] & 0x1FU) << 6) | (s[1] & 0x3FU);
        *p += 2;
    } else if ((s[0] & 0xF0U) == 0xE0U && s[1] && s[2]) {
        cp = ((uint32_t)(s[0] & 0x0FU) << 12) | ((uint32_t)(s[1] & 0x3FU) << 6) | (s[2] & 0x3FU);
        *p += 3;
    } else if ((s[0] & 0xF8U) == 0xF0U && s[1] && s[2] && s[3]) {
        cp = '?'; /* Emoji 等 SMP 字元以安全符號替代，日常圖示請用 BMP 符號如 ★ ● ▲ */
        *p += 4;
    } else {
        cp = '?';
        *p += 1;
    }
    return cp;
}

int cyd_font_measure_utf8(const char *utf8, bool large)
{
    if (!utf8 || !*utf8) return 0;
    if (!s_ready) {
        /* 備援 5x7 字型：以「字元數」而非位元組數計算寬度 */
        int chars = 0;
        for (const unsigned char *q = (const unsigned char *)utf8; *q; q++) {
            if ((*q & 0xC0U) != 0x80U) chars++;
        }
        return chars * (large ? 12 : 6);
    }
    const font_table_view_t *primary = large ? &s_tbl20 : &s_tbl16;
    int width = 0;
    const char *p = utf8;
    while (*p) {
        uint32_t cp32 = next_utf8(&p);
        uint16_t cp = (cp32 <= 0xFFFFU) ? (uint16_t)cp32 : (uint16_t)'?';
        const font_glyph_t *g = find_glyph(primary, cp);
        if (!g && large) g = find_glyph(&s_tbl16, cp);
        if (!g) g = find_glyph(&s_tbl16, '?');
        width += g ? g->adv_w : (large ? 10 : 8);
    }
    return width;
}

int cyd_font_draw_utf8(int x, int y, const char *utf8, uint16_t fg, uint16_t bg, bool large, int max_w)
{
    if (!utf8 || !*utf8) return x;
    if (!s_ready) {
        cyd_draw_ascii_fallback(x, y, utf8, fg, bg, large ? 2 : 1);
        return x + (int)strlen(utf8) * (large ? 12 : 6);
    }

    const font_table_view_t *primary = large ? &s_tbl20 : &s_tbl16;
    int line_h = primary->line_height;
    int limit_x = (max_w > 0) ? (x + max_w) : CYD_SCREEN_W;
    if (limit_x > CYD_SCREEN_W) limit_x = CYD_SCREEN_W;

    uint16_t cell_buf[32 * 28]; /* 足夠容納單一 16px 或 20px 字元完整行高區塊 */
    int cur_x = x;
    const char *p = utf8;

    while (*p) {
        uint32_t cp32 = next_utf8(&p);
        uint16_t cp = (cp32 <= 0xFFFFU) ? (uint16_t)cp32 : (uint16_t)'?';
        int extra_y = 0;
        const font_glyph_t *g = find_glyph(primary, cp);
        if (!g && large) {
            /* 20px 未收錄罕見次常用字時，自動退回 16px 垂直置中補位，絕不漏字 */
            g = find_glyph(&s_tbl16, cp);
            extra_y = 2;
        }
        if (!g) g = find_glyph(&s_tbl16, '?');
        if (!g) continue;

        int cell_w = g->adv_w;
        if (cell_w < 1) cell_w = 1;
        if (cell_w > 32) cell_w = 32;
        int cell_h = (line_h > 28) ? 28 : line_h;

        if (cur_x + cell_w > limit_x) break;

        for (int i = 0; i < cell_w * cell_h; i++) {
            cell_buf[i] = bg;
        }

        if (g->box_w > 0 && g->box_h > 0 && g->data_off > 0 &&
            g->data_off + ((size_t)g->box_w * g->box_h + 1) / 2 <= s_mmap_size) {
            const uint8_t *bmp = s_mmap_base + g->data_off;
            int px_idx = 0;
            for (int row = 0; row < g->box_h; row++) {
                int dst_y = g->y_off + extra_y + row;
                for (int col = 0; col < g->box_w; col++, px_idx++) {
                    int dst_x = g->x_off + col;
                    if (dst_x >= 0 && dst_x < cell_w && dst_y >= 0 && dst_y < cell_h) {
                        uint8_t byte_v = bmp[px_idx >> 1];
                        uint8_t alpha = (px_idx & 1) ? (byte_v & 0x0FU) : (byte_v >> 4);
                        if (alpha > 0) {
                            cell_buf[dst_y * cell_w + dst_x] = cyd_blend565(fg, bg, alpha);
                        }
                    }
                }
            }
        }

        if (cur_x >= 0 && y >= 0 && y + cell_h <= CYD_SCREEN_H) {
            cyd_blit_pixels(cur_x, y, cell_w, cell_h, cell_buf);
        }
        cur_x += cell_w;
    }
    return cur_x;
}

void cyd_font_draw_in_box(int box_x, int box_y, int box_w, int box_h,
                          const char *utf8, uint16_t fg, uint16_t bg, bool large)
{
    int lh = large ? 20 : 16;
    int tw = cyd_font_measure_utf8(utf8, large);
    int tx = box_x + ((tw < box_w) ? (box_w - tw) / 2 : 2);
    int ty = box_y + (box_h - lh) / 2;
    cyd_font_draw_utf8(tx, ty, utf8, fg, bg, large, box_w - 4);
}

/* 將單一字元點陣以 alpha 混色疊繪至分帶，只畫在 [0, limit_x) 內 */
static void blend_glyph_band(uint16_t *band_buf, int band_y0, int band_h, const font_glyph_t *g,
                             int cur_x, int y, int extra_y, uint16_t fg, int limit_x)
{
    if (g->box_w == 0 || g->box_h == 0 || g->data_off == 0 ||
        g->data_off + ((size_t)g->box_w * g->box_h + 1) / 2 > s_mmap_size) {
        return;
    }
    const uint8_t *bmp = s_mmap_base + g->data_off;
    int px_idx = 0;
    for (int row = 0; row < g->box_h; row++) {
        int sy = y + g->y_off + extra_y + row;
        if (sy < band_y0 || sy >= band_y0 + band_h) {
            px_idx += g->box_w;
            continue;
        }
        uint16_t *dst_row = band_buf + (sy - band_y0) * CYD_SCREEN_W;
        for (int col = 0; col < g->box_w; col++, px_idx++) {
            int sx = cur_x + g->x_off + col;
            if (sx >= 0 && sx < limit_x) {
                uint8_t byte_v = bmp[px_idx >> 1];
                uint8_t alpha = (px_idx & 1) ? (byte_v & 0x0FU) : (byte_v >> 4);
                if (alpha > 0) {
                    dst_row[sx] = cyd_blend565(fg, dst_row[sx], alpha);
                }
            }
        }
    }
}

/* 查字：大字號缺字時退回 16px 並下移 2px 垂直置中；仍缺則以 '?' 代替 */
static const font_glyph_t *lookup_glyph(const font_table_view_t *primary, bool large,
                                        uint16_t cp, int *extra_y)
{
    *extra_y = 0;
    const font_glyph_t *g = find_glyph(primary, cp);
    if (!g && large) {
        g = find_glyph(&s_tbl16, cp);
        *extra_y = 2;
    }
    if (!g) g = find_glyph(&s_tbl16, '?');
    return g;
}

int cyd_font_blend_band(uint16_t *band_buf, int band_y0, int band_h,
                        int x, int y, const char *utf8, uint16_t fg, bool large, int max_w)
{
    if (!band_buf || !utf8 || !*utf8 || band_h <= 0) return x;
    if (!s_ready) {
        /* 字庫分區未燒錄：退回 5x7 ASCII，至少看得到英數與提示 */
        uint8_t scale = large ? 2 : 1;
        int gy = y + (large ? 2 : 4);
        if (gy + 8 * scale <= band_y0 || gy >= band_y0 + band_h) return x;
        return cyd_band_draw_ascii(band_buf, band_y0, x, gy, utf8, fg, scale, max_w);
    }
    const font_table_view_t *primary = large ? &s_tbl20 : &s_tbl16;
    int line_h = primary->line_height;
    int limit_x = (max_w > 0) ? (x + max_w) : CYD_SCREEN_W;
    if (limit_x > CYD_SCREEN_W) limit_x = CYD_SCREEN_W;
    /*
     * 字形點陣實際會超出行高（中文字底部約多 2~3px），判斷是否與本分帶重疊時需預留到 2 倍行高，
     * 否則文字底部剛好跨進下一條分帶時，那幾排像素會被整段略過（字的下緣被切掉）。
     * 略過時仍回傳正確的結束 x，讓「標籤＋數值」在每條分帶的排版位置一致。
     */
    if (y + line_h * 2 <= band_y0 || y >= band_y0 + band_h) {
        int w = cyd_font_measure_utf8(utf8, large);
        return (x + w > limit_x) ? limit_x : x + w;
    }

    /* 超出寬度時保留「…」的位置，讓使用者看得出文字被截斷 */
    int text_limit = limit_x;
    const font_glyph_t *ell = NULL;
    int ell_extra = 0;
    if (cyd_font_measure_utf8(utf8, large) > (limit_x - x)) {
        ell = find_glyph(primary, 0x2026);
        if (!ell && large) {
            ell = find_glyph(&s_tbl16, 0x2026);
            ell_extra = 2;
        }
        if (ell) text_limit = limit_x - ((ell->adv_w < 1) ? 1 : ell->adv_w);
    }

    int cur_x = x;
    const char *p = utf8;
    while (*p) {
        uint32_t cp32 = next_utf8(&p);
        uint16_t cp = (cp32 <= 0xFFFFU) ? (uint16_t)cp32 : (uint16_t)'?';
        int extra_y = 0;
        const font_glyph_t *g = lookup_glyph(primary, large, cp, &extra_y);
        if (!g) continue;

        int cell_w = (g->adv_w < 1) ? 1 : g->adv_w;
        if (cur_x + cell_w > text_limit) {
            if (ell) {
                blend_glyph_band(band_buf, band_y0, band_h, ell, cur_x, y, ell_extra, fg, limit_x);
                cur_x += (ell->adv_w < 1) ? 1 : ell->adv_w;
            }
            break;
        }
        blend_glyph_band(band_buf, band_y0, band_h, g, cur_x, y, extra_y, fg, limit_x);
        cur_x += cell_w;
    }
    return cur_x;
}

void cyd_font_blend_in_box_band(uint16_t *band_buf, int band_y0, int band_h,
                                int box_x, int box_y, int box_w, int box_h,
                                const char *utf8, uint16_t fg, bool large)
{
    int lh = large ? 20 : 16;
    int tw = cyd_font_measure_utf8(utf8, large);
    int tx = box_x + ((tw < box_w) ? (box_w - tw) / 2 : 2);
    int ty = box_y + (box_h - lh) / 2;
    cyd_font_blend_band(band_buf, band_y0, band_h, tx, ty, utf8, fg, large, box_w - 4);
}
