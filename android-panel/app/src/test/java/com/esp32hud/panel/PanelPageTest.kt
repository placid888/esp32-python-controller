package com.esp32hud.panel

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PanelPageTest {
    private fun apply(json: String) = Protocol.apply(PanelState(), Protocol.parse(json)!!, 1_000).state

    @Test
    fun readsAPage() {
        val p = apply(
            """{"cmd":"panel","h":"ab","tabs":[["總覽",20],["戰鬥",0]],"root":0,"page":2,"deep":true,"line":"測試角色","warn":false,"lost":35,"xp":null,
            "c":[{"o":[3,0,0],"w":2,"l":"開始戰鬥循環","v":"要按兩次","k":"","a":"do","i":59240,"z":""},
                 {"o":[3,1,2],"w":1,"l":"低血保命","v":"開","k":"on","a":"do","t":true},
                 {"o":[2,0,1],"w":1,"l":"野狼","v":"目標 1 / 2","k":"","a":"quest","q":7,"b":500,"z":"warn"},
                 {"o":[3,1,1],"w":1,"l":"暫停送鍵","v":"","k":"off","a":"off"}]}""",
        ).panel!!
        assertEquals(listOf("總覽" to 20, "戰鬥" to 0), p.tabs)
        assertTrue(p.deep && p.lostPage == 35)
        assertNull(p.xp)
        assertEquals(listOf(null, true, null, null), p.cells.map { it.on })
        assertEquals(0.5f, p.cells[2].bar)
        assertEquals(7L to PanelCell.Tone.WARN, p.cells[2].quest to p.cells[2].tone)
        assertFalse(p.cells[3].tappable)
        val t = JSONObject(PanelPage.tap(p.cells[1]))
        assertEquals("[3,1,2]" to "低血保命", t.getJSONArray("o").toString() to t.getString("l"))
    }

    @Test
    fun wideTilesDoNotLeaveHoles() {
        fun c(span: Int, cols: Int = 3) = PanelCell(cols, 0, 0, span, "", "")
        assertEquals(listOf(2, 1, 1, 2, 2), PanelPage.spans(listOf(c(2), c(1), c(1), c(1), c(3)), 2))
        assertEquals(listOf(1, 1, 2), PanelPage.spans(listOf(c(1), c(1), c(1)), 4))
        assertEquals(listOf(1, 1, 1), PanelPage.spans(listOf(c(1, 7), c(1, 7), c(1, 7)), 5))
        assertEquals(listOf(2, 2), PanelPage.spans(listOf(c(1, 2), c(1, 2)), 2))
        assertEquals(listOf(1, 3), PanelPage.spans(listOf(c(1, 2), c(1, 2)), 4))
        assertEquals(emptyList<Int>(), PanelPage.spans(emptyList(), 2))
    }

    @Test
    fun readsSkillNames() {
        val n = apply("""{"cmd":"names","now":"剔骨","h":["邪惡攻擊","剔骨"],"m":{"3":"剔骨","S2":"疾跑"}}""").names!!
        assertEquals("剔骨", n.now)
        assertEquals("疾跑", n.bySlot["S2"])
        assertEquals(2, n.history.size)
        assertEquals("舊版主控台沒有送種類", Hit.PLAIN, n.hit)
    }

    @Test
    fun readsTheFishingPage() {
        val f = apply("""{"cmd":"panel","h":"a","page":47,"lab":"剛釣到　20:42","skill":"測試珍珠","qs":[2],"recent":["破靴子","寶箱"],"qr":[0,-1],"c":[]}""").panel!!
        assertEquals("剛釣到　20:42" to Quality.UNCOMMON, f.label to f.quality)
        assertEquals(listOf(Quality.POOR, null), f.recent.map { it.quality })
        val l = apply("""{"cmd":"panel","h":"b","page":48,"rows":[["鮭魚",1000,"9 個"]],"qr":[1],"c":[]}""").panel!!
        assertEquals(Quality.COMMON, l.rows[0].quality)
        val asked = JSONObject(PanelPage.follow(PanelPage.openTab(4)))
        assertTrue(asked.getBoolean("f") && asked.getInt("tab") == 4)
    }

    @Test
    fun marksBigHits() {
        val n = apply("""{"cmd":"names","now":"剔骨","nh":2,"h":["伏擊","邪惡攻擊","剔骨"],"hh":[1,0,2],"m":{}}""").names!!
        assertEquals(Hit.FINISH, n.hit)
        assertEquals(listOf(Hit.BIG, Hit.PLAIN, Hit.FINISH), n.history.map { it.second })
        val f = apply("""{"cmd":"panel","h":"a","page":7,"skill":"剔骨","hit":2,"recent":["伏擊","腳踢"],"hits":[1,0],"c":[]}""").panel!!
        assertEquals(Hit.FINISH to listOf(PanelPast("伏擊", Hit.BIG), PanelPast("腳踢")), f.hit to f.recent)
        assertEquals("剛按的技能" to null, f.label to f.quality)
        val r = apply("""{"cmd":"panel","h":"b","page":19,"best":"剔骨 59　暴擊","hit":2,"rows":[["剔骨",1000,"59"],["甲",10,"1"]],"hits":[2],"c":[]}""").panel!!
        assertEquals("剔骨 59　暴擊", r.best)
        assertEquals(listOf(Hit.FINISH, Hit.PLAIN), r.rows.map { it.hit })
        assertEquals("看不懂的代號當普通的", Hit.PLAIN, Hit.of(9))
    }
}
