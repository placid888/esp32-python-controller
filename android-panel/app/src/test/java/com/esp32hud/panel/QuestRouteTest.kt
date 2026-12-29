package com.esp32hud.panel

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class QuestRouteTest {
    private val case = JSONObject(javaClass.getResource("/route_case.json")!!.readText())
    private val routes = QuestRoutes.parse(case.getJSONObject("routes"))

    private fun list(a: JSONArray): List<Any?> = (0 until a.length()).map { i -> a.get(i).let { if (it == JSONObject.NULL) null else if (it is JSONArray) list(it) else it } }

    @Test
    fun choosesTheSameAsTheConsole() {
        val cases = case.getJSONArray("cases")
        assertTrue(cases.length() >= 5)
        for (i in 0 until cases.length()) {
            val c = cases.getJSONObject(i)
            val me = RouteMe.parse(c.getJSONObject("me"))
            val path = routes.path(me)
            assertEquals("$i path", list(c.getJSONArray("path")), path.map { listOf(it.group, it.key) })
            val now = routes.now(me)
            assertEquals("$i now", c.getInt("now"), now)
            val items = routes.items(path[now].key, me)
            assertEquals("$i items", list(c.getJSONArray("items")), items.map { listOf(it.id.toInt(), it.name, it.take.ordinal, it.why, it.state) })
            assertEquals("$i next", if (c.isNull("next")) -1 else c.getInt("next"), routes.next(items))
            val say = listOf(22L, 62L, 63L, 104L).map { id -> routes.verdict(id, me)?.let { (t, w) -> if (w.isEmpty()) t.text else "${t.text}：$w" } }
            assertEquals("$i say", list(c.getJSONArray("say")), say)
        }
    }

    @Test
    fun phoneChoicesDoNotBorrowAnotherCharactersProgress() {
        val game = RouteMe("mage", "frost", 72, "orc", "H", "legion", false, setOf(1), listOf(2))
        assertEquals(game, RoutePick().on(game))
        val other = RoutePick(cls = "rogue").on(game)
        assertEquals("rogue" to 0, other.cls to other.level)
        assertTrue(other.done.isEmpty() && other.have.isEmpty())
        assertEquals("orc", other.race)
        // 只換資料片，做過的還算
        assertEquals(game.copy(era = "df", home = true), RoutePick(era = "df", home = "1").on(game))
        val p = RoutePick("mage", "human", "A", "df", "0")
        assertEquals(p, RoutePick.parse(p.text()))
        assertEquals(RoutePick(), RoutePick.parse(""))
        assertEquals("human" to "A", p.on(null).let { it.race to it.side })
    }

    @Test
    fun goodsCarryTheCharacter() {
        val g = Goods.parse(JSONObject("""{"who":"甲","people":[],"war":{},"me":{"class":"mage","spec":"frost","lv":12,"race":"","side":"","era":"","home":false,"done":[3],"have":[7,8]}}"""))
        assertEquals(RouteMe("mage", "frost", 12, done = setOf(3), have = listOf(7, 8)), g.me)
        assertNull(Goods.parse(JSONObject("""{"me":null}""")).me)
        assertNull(Take.of(-1))
    }

    @Test
    fun readsLessons() {
        val m = """{"k":"1","n":"火球術","w":"一直按","f":true}"""
        val b = LessonBook.parse(
            JSONObject(
                """{"v":1,"why":[["先攢再花","說明"]],"all":[{"class":"mage","spec":"fire","name":"火焰","job":"法師","how":"打法","stages":[
                {"from":1,"to":9,"one":[$m],"heal":[],"many":[],"safe":[],"tip":""},{"from":10,"to":10,"one":[],"heal":[],"many":[],"safe":[],"tip":"注意"}],"top":[["開場","先開爆發"]]}]}""",
            ),
        )
        val l = b.all.single()
        assertEquals(LessonMove("火球術", "一直按", true), l.stages[0].one.single())
        assertEquals(listOf(0, 0, 1, 1), listOf(0, 9, 10, 80).map(l::at))
        assertEquals("1 到 9 級" to "10 級", l.stages[0].levels to l.stages[1].levels)
        assertTrue(!l.heals && b.why.size == 1 && l.top == listOf("開場" to "先開爆發"))
    }
}
