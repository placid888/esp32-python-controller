package com.esp32hud.panel

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.util.Base64
import java.util.zip.GZIPOutputStream
import kotlin.random.Random

class QuestBookTest {
    /** 假的主控台：和 `quest_book.rs` 一樣的切法 */
    private class Console(docs: Map<String, String>) {
        class Pack(val gz: ByteArray) {
            val hash = BookSync.hash(Base64.getEncoder().encodeToString(gz))
            val parts = gz.toList().chunked(30).map { Base64.getEncoder().encodeToString(it.toByteArray()) }
        }

        val packs = docs.mapValues { Pack(zip(it.value)) }.toMutableMap()

        init {
            val l = JSONObject()
            packs.forEach { (n, p) -> l.put(n, JSONArray().put(p.hash).put(p.parts.size)) }
            packs["quests"] = Pack(zip(l.toString()))
        }

        var sent = 0

        fun answer(arg: String): List<JSONObject> {
            if (arg == "quests") {
                val p = packs["quests"]!!
                val l = JSONArray().put(JSONArray().put("routes").put("x").put(1))
                    .put(JSONArray().put("quests").put(p.hash).put(p.parts.size).put(packs.values.sumOf { it.gz.size }))
                return listOf(JSONObject().put("cmd", "book").put("l", l))
            }
            val (name, hash, from, n) = arg.split(',')
            val p = packs[name]?.takeIf { it.hash == hash } ?: return emptyList()
            return p.parts.withIndex().drop(from.toInt()).take(n.toInt()).map { (i, d) ->
                sent++
                JSONObject().put("b", name).put("h", hash).put("i", i).put("d", d)
            }
        }
    }

    private class Phone(val have: MutableMap<String, String> = HashMap(), val room: Boolean = true) {
        val got = LinkedHashMap<String, String>()
        var finished: Map<String, String>? = null
        val sync = QuestSync(have, { n, _, gz -> if (room) got[n] = QuestSync.unzip(gz); room }, { finished = it })
        var now = 1_000L

        /** 一直問到收齊；[lose] 平均每幾段掉一段 */
        fun run(c: Console, lose: Int = 0, most: Int = 5_000) {
            val luck = Random(7)
            repeat(most) {
                now += 100
                val a = sync.ask(now) ?: return@repeat
                for (o in c.answer(a)) if (o.has("l") || lose == 0 || luck.nextInt(lose) != 0) sync.receive(o, now)
                if (finished != null) return
            }
        }
    }

    private val docs = mapOf(
        "q0" to """{"7":{"b":[["h","目標"],["t","${"收集狼皮。".repeat(30)}"]],"x":[[8,"送信","下一個","村長"]]}}""",
        "q1" to """{"1200":{"b":[["t","打倒首領"]],"x":[]}}""",
        "qindex" to """[[7,"野狼的麻煩","測試森林",1,"Wolf Trouble"],[8,"送信","測試森林",0,""],[1200,"野狼的首領","雪山",0,"Alpha"]]""",
    )

    @Test
    fun collectsEverythingEvenWhenPiecesGetLost() {
        val c = Console(docs)
        val p = Phone()
        p.sync.on = true
        p.run(c, lose = 3)
        assertEquals(docs, p.got - "quests")
        assertEquals("名稱最先收", "qindex", p.got.keys.first())
        assertEquals("目錄最後存", "quests", p.got.keys.last())
        assertEquals(docs.keys, p.finished!!.keys)
        assertFalse(p.sync.busy)
        // 收齊之後隔很久才再問，版本一樣就不再收
        c.sent = 0
        p.finished = null
        p.run(c, most = 1_300)
        assertEquals(0, c.sent)
    }

    @Test
    fun onlyFetchesWhatChanged() {
        val p = Phone()
        p.sync.on = true
        p.run(Console(docs))
        p.got.clear()
        p.finished = null
        p.run(Console(docs - "q0" + ("q1" to """{"1200":{"b":[["t","改過了"]]}}""")))
        assertEquals(setOf("q1", "quests"), p.got.keys)
        assertFalse("不用的包要忘掉", "q0" in p.have)
    }

    @Test
    fun continuesAfterBeingInterrupted() {
        val c = Console(docs)
        val first = Phone()
        first.sync.on = true
        first.run(c, most = 3)
        assertNull(first.finished)
        assertTrue(first.have.isNotEmpty() && "quests" !in first.have)
        val again = Phone(HashMap(first.have))
        again.sync.on = true
        again.run(c)
        assertEquals(docs.keys - first.have.keys, again.got.keys - "quests")
        assertTrue(again.finished != null)
    }

    @Test
    fun asksForSizeButCollectsNothingUntilTold() {
        val c = Console(docs)
        val p = Phone()
        p.run(c, most = 200)
        assertEquals(c.packs.values.sumOf { it.gz.size }.toLong(), p.sync.size)
        assertEquals(0, c.sent)
        assertTrue(p.got.isEmpty())
    }

    @Test
    fun stopsWhenThePhoneIsFull() {
        val c = Console(docs)
        val p = Phone(room = false)
        p.sync.on = true
        p.run(c, most = 500)
        assertFalse(p.sync.on || p.sync.busy)
        assertTrue(p.have.isEmpty() && p.finished == null)
    }

    @Test
    fun findsLikeTheConsole() {
        val i = QuestIndex.parse(JSONArray(docs["qindex"]))
        fun ids(s: String) = i.find(s, 9).second.map { it.id }
        assertEquals(listOf(7L, 1200L), ids("野狼"))
        assertEquals(listOf(7L), ids("wolf trouble"))
        assertEquals(listOf(1200L), ids("雪山 野狼"))
        assertEquals(listOf(8L), ids("8"))
        assertEquals(2 to 1, i.find("野狼", 1).let { it.first to it.second.size })
        assertTrue(ids("，。").isEmpty() && ids("沒有這個").isEmpty())
    }

    @Test
    fun readsOneQuest() {
        val p = QuestIndex.page(JSONObject(docs["q0"]!!), 7, "野狼的麻煩")!!
        assertTrue(p.complete)
        assertEquals(GuideBlock('h', "目標"), p.blocks[0])
        assertEquals(listOf(QuestNext(8, "送信", "下一個", "村長")), p.next)
        assertNull(QuestIndex.page(JSONObject(docs["q0"]!!), 99, ""))
    }

    companion object {
        fun zip(s: String): ByteArray = ByteArrayOutputStream().also { o -> GZIPOutputStream(o).use { it.write(s.toByteArray()) } }.toByteArray()
    }
}
