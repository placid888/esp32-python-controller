package com.esp32hud.panel

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GuideTest {
    @Test
    fun slicesCoverWholeImageWithoutGaps() {
        assertEquals(listOf(0), GuideLayout.slices(1))
        assertEquals(listOf(0), GuideLayout.slices(600))
        assertEquals(listOf(0, 600), GuideLayout.slices(1200))
        for (h in 601..20_000) {
            val s = GuideLayout.slices(h)
            assertEquals(0, s.first())
            assertEquals("沒貼到底 $h", h, s.last() + GuideLayout.H)
            s.zipWithNext { a, b ->
                assertTrue("順序錯 $h", b > a)
                assertTrue("有漏掉的地方 $h", b - a <= GuideLayout.H)
            }
        }
        // 手機截圖 1080×2400 → 寬 1024 時高 2275
        assertEquals(4, GuideLayout.slices(2275).size)
    }

    @Test
    fun autoFitSplitsOnlyTallImages() {
        assertTrue(GuideLayout.shouldFill(1080, 2400))
        assertFalse(GuideLayout.shouldFill(1920, 1080))
        assertFalse(GuideLayout.shouldFill(1024, 768))
        assertFalse(GuideLayout.shouldFill(0, 100))
    }

    @Test
    fun textPagesNeverSplitOrDropLines() {
        val p = GuideLayout.textPages((1..50).map { it * 50 }, 536)
        assertEquals(0..9, p.first())
        assertEquals((0..49).toList(), p.flatten())
        assertTrue(p.all { it.last - it.first < 10 })
        // 一行比一頁還高也要自己一頁，不能卡住
        assertEquals(listOf(0..0, 1..1), GuideLayout.textPages(listOf(900, 1800), 536))
        assertTrue(GuideLayout.textPages(emptyList(), 536).isEmpty())
    }

    @Test
    fun titleFitsBoardWithoutBreakingCharacters() {
        assertEquals("a b", GuideLayout.clipTitle("  a \n b "))
        assertEquals(31, GuideLayout.clipTitle("攻".repeat(60)).length)
        assertEquals(93, GuideLayout.clipTitle("a".repeat(93) + "\uD83D\uDE00").length)
    }

    @Test
    fun levelsStayInVideoRange() {
        assertEquals(16, GuideLayout.studioLevel(0))
        assertEquals(235, GuideLayout.studioLevel(255))
    }

    @Test
    fun detectsBareLink() {
        assertTrue(GuideLayout.isOnlyUrl(" https://example.com/a?b=c "))
        assertFalse(GuideLayout.isOnlyUrl("看這裡 https://example.com"))
    }

    @Test
    fun parsesBoardReplies() {
        val b = GuideClient.parse("""{"status":"ok","max":31,"max_bytes":258048,"pages":[{"id":7,"title":"坦克站位","bytes":49152}]}""")
        assertEquals(30, b.free)
        assertEquals(GuidePage(7, "坦克站位", 49152), b.pages.single())
        assertTrue(GuideClient.describe(403, "").badCode)
        assertTrue(GuideClient.describe(404, "Nothing matches the given URI").message!!.contains("更新"))
        assertTrue(GuideClient.describe(404, """{"status":"error","msg":"not_found"}""").message!!.contains("不在"))
    }

    @Test fun castHeaders() {
        assertEquals("S31P123456", String(CastLink.hello("123456"), 0, 10))
        assertEquals(12, CastLink.hello("123456").size)
        val h = CastLink.head(0x01020304, 5)
        assertEquals(16, h.size)
        assertEquals(listOf<Byte>(4, 3, 2, 1, 5, 0, 0, 0, 0, 0, 0, 0), h.drop(4))
    }
}
