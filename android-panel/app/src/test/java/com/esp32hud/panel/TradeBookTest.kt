package com.esp32hud.panel

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class TradeBookTest {
    private val case = JSONObject(javaClass.getResource("/trade_case.json")!!.readText())
    private val routes = TradeRoutes.parse(case.getJSONObject("routes"))

    private fun list(a: JSONArray): List<Any> = (0 until a.length()).map { a.get(it) }

    @Test
    fun countsTheSameAsTheConsole() {
        val line = routes.skills[0].lines[0]
        val cases = case.getJSONArray("cases")
        assertEquals(4, cases.length())
        for (i in 0 until cases.length()) {
            val c = cases.getJSONObject(i)
            val s = c.getJSONObject("stock")
            val stock = s.keys().asSequence().associateWith { k -> s.getJSONArray(k).let { it.getInt(0) to it.getInt(1) } }
            val p = routes.plan(line, c.getInt("rank"), stock)
            assertEquals(list(c.getJSONArray("crafts")), p.crafts)
            assertEquals(
                list(c.getJSONArray("needs")).map { list(it as JSONArray) },
                p.needs.map { listOf(it.name, it.need, it.short, it.make, it.slow, it.others) },
            )
        }
    }

    @Test
    fun readsRoutes() {
        val s = routes.skills[0]
        assertEquals("艾澤拉斯", s.place(s.lines[0]))
        assertTrue(!s.gathers && routes.skills[1].gathers)
        assertEquals(null to "圖樣：名字特別長的一種測試用成品披肩", s.lines[0].steps[0].paper to s.lines[0].steps[3].paper)
        assertEquals("物品 999", routes.item(999))
    }

    @Test
    fun goodsKnowWhoHasWhat() {
        val g = Goods.parse(JSONObject("""{"who":"甲","people":[{"n":"甲","lv":9,"prof":{"197":5,"2540":5},"bag":{"布":3},"bank":{"布":4,"線":1}},{"n":"乙","lv":8,"prof":{},"bag":{"布":50},"bank":{}}],"war":{"布":10}}"""))
        assertEquals(17 to 50, g.stock("甲")["布"])
        assertEquals(60 to 7, g.stock("乙")["布"])
        assertTrue(g.people[0].knows(routes.skills[0]) && !g.people[1].knows(routes.skills[0]))
        assertEquals(GoodsRow("布", 67, listOf("乙" to 50, "戰隊銀行" to 10, "甲" to 7)), g.rows[0])
    }

    private fun part(text: String, i: Int, n: Int) = JSONObject().put("b", "routes").put("h", BookSync.hash(text)).put("i", i).put("d", text.chunked((text.length + n - 1) / n)[i])
    private fun head(hash: String, n: Int) = JSONObject().put("l", JSONArray().put(JSONArray().put("routes").put(hash).put(n)))

    @Test
    fun asksAgainForWhatWasLost() {
        val got = mutableListOf<String>()
        val sync = BookSync(HashMap()) { _, t -> got += t }
        val text = "練專業的測試內容".repeat(5)
        assertEquals("", sync.ask(0))
        assertNull("剛問過", sync.ask(100))
        sync.receive(head(BookSync.hash(text), 4))
        assertEquals("routes,${BookSync.hash(text)},0,8", sync.ask(200))
        for (i in listOf(0, 2, 3)) sync.receive(part(text, i, 4))
        assertEquals("routes,${BookSync.hash(text)},1,8", sync.ask(400))
        sync.receive(part("別的版本", 0, 1))
        assertTrue(got.isEmpty())
        sync.receive(part(text, 1, 4))
        assertEquals(listOf(text), got)
        // 版本一樣就不再收
        sync.receive(head(BookSync.hash(text), 4))
        assertNull(sync.ask(500))
        assertEquals("", sync.ask(BookSync.EVERY_MS))
    }

    @Test
    fun damagedContentIsNotKept() {
        val sync = BookSync(HashMap()) { _, _ -> throw AssertionError("內容不對還收下") }
        sync.receive(head("0123456789abcdef", 1))
        sync.receive(JSONObject().put("b", "routes").put("h", "0123456789abcdef").put("i", 0).put("d", "壞掉的"))
        sync.receive(head("x", 0))
        assertEquals("", sync.ask(0))
        assertNull(sync.ask(1))
    }

    @Test
    fun introCoversEverySkill() {
        val i = TradeIntro.parse(JSONObject(File("../../shared/trade_intro.json").readText()))
        assertEquals(13 to 5, i.skills.size to i.start.size)
        for (s in routes.skills) assertEquals(s.name, 3, i.about(s.id).size)
        assertEquals("到「外域」的地圖採草", i.how(182, "外域")[0].first)
        assertTrue(i.how(197, "外域").isEmpty())
    }
}
