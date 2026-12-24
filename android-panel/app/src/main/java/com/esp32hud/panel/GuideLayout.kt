package com.esp32hud.panel

import kotlin.math.ceil

/** S31 攻略頁的版面計算（純計算，不碰 Android 類別） */
object GuideLayout {
    /** 板子螢幕；JPEG 高度要是 16 的倍數，多出來的 8 行不會顯示 */
    const val W = 1024
    const val H = 600
    const val JPEG_H = 608
    const val MAX_PAGES = 31

    /** 長圖分頁時，上下兩頁大約重複這麼多，看得出接在哪 */
    private const val OVERLAP = 40
    private const val TITLE_BYTES = 95

    /** 寬度已縮放成 1024 的圖要切成幾頁：回傳每頁的起始高度。平均分配，最後一頁剛好貼到底 */
    fun slices(height: Int): List<Int> {
        val rest = height - H
        if (rest <= 0) return listOf(0)
        val steps = ceil((rest - OVERLAP) / (H - OVERLAP).toDouble()).toInt().coerceAtLeast(1)
        return (0..steps).map { (rest.toLong() * it / steps).toInt() }
    }

    /** 自動判斷：填滿寬度後比螢幕高出三成以上就分頁，否則整張縮小 */
    fun shouldFill(w: Int, h: Int): Boolean = w > 0 && h.toLong() * W / w > H * 13 / 10

    /** 文字分頁：lineBottom[i] 是第 i 行的下緣。回傳每頁的行範圍，不會把一行切成兩半 */
    fun textPages(lineBottom: List<Int>, room: Int): List<IntRange> {
        val out = mutableListOf<IntRange>()
        var first = 0
        var top = 0
        for (i in lineBottom.indices) {
            if (i > first && lineBottom[i] - top > room) {
                out += first until i
                first = i
                top = lineBottom[i - 1]
            }
        }
        if (first < lineBottom.size) out += first..lineBottom.lastIndex
        return out
    }

    /** 板子的 JPEG 解碼器用影片的亮度範圍（16~235）還原，送出前要先壓進這個範圍 */
    fun studioLevel(v: Int): Int = 16 + (v * 219 + 127) / 255

    /** 標題在板子上最多 95 個位元組，不能切壞中文字 */
    fun clipTitle(s: String): String {
        val t = s.replace(Regex("\\s+"), " ").trim()
        val sb = StringBuilder()
        var used = 0
        var i = 0
        while (i < t.length) {
            val c = String(Character.toChars(t.codePointAt(i)))
            used += c.toByteArray().size
            if (used > TITLE_BYTES) break
            sb.append(c)
            i += c.length
        }
        return sb.toString()
    }

    /** 分享來的只有一個網址：板子打不開網頁，要提醒使用者 */
    fun isOnlyUrl(s: String): Boolean = Regex("^https?://\\S+$", RegexOption.IGNORE_CASE).matches(s.trim())
}
