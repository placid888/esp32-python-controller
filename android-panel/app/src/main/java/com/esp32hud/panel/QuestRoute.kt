package com.esp32hud.panel

import org.json.JSONArray
import org.json.JSONObject

/** 要不要接；順序不能改，後面的比較重要 */
enum class Take(val text: String) {
    Skip("建議不接"),
    Along("順路就接"),
    Must("一定要接"),
    ;

    companion object {
        /** 不認得的（路線上沒有）是 null */
        fun of(n: Int): Take? = entries.getOrNull(n)
    }
}

/** 哪個角色；沒選過的欄位是空的。[side] A 聯盟、H 部落，[home] 走種族自己的新手區 */
data class RouteMe(
    val cls: String = "",
    val spec: String = "",
    val level: Int = 0,
    val race: String = "",
    val side: String = "",
    val era: String = "",
    val home: Boolean = false,
    val done: Set<Long> = emptySet(),
    val have: List<Long> = emptyList(),
) {
    companion object {
        private fun ids(a: JSONArray?): List<Long> = a.each { x, i -> x.optLong(i).takeIf { it > 0 } }

        fun parse(o: JSONObject) = RouteMe(
            cls = o.optString("class"),
            spec = o.optString("spec"),
            level = o.optInt("lv"),
            race = o.optString("race"),
            side = o.optString("side"),
            era = o.optString("era"),
            home = o.optBoolean("home"),
            done = ids(o.optJSONArray("done")).toSet(),
            have = ids(o.optJSONArray("have")),
        )
    }
}

/** 在手機上自己選的；空的欄位跟著遊戲裡的角色。只影響手機看到的 */
data class RoutePick(val cls: String = "", val race: String = "", val side: String = "", val era: String = "", val home: String = "") {
    /** 換了職業就不是遊戲裡那個角色，等級和做過的任務都不能用 */
    fun on(me: RouteMe?): RouteMe {
        val base = (me ?: RouteMe()).let { if (cls.isEmpty() || cls == it.cls) it else RouteMe(cls = cls, race = it.race, side = it.side, era = it.era, home = it.home) }
        return base.copy(
            race = race.ifEmpty { base.race },
            side = if (race.isEmpty()) base.side else side,
            era = era.ifEmpty { base.era },
            home = if (home.isEmpty()) base.home else home == "1",
        )
    }

    fun text() = listOf(cls, race, side, era, home).joinToString("|")

    companion object {
        fun parse(s: String): RoutePick = s.split('|').let { if (it.size == 5) RoutePick(it[0], it[1], it[2], it[3], it[4]) else RoutePick() }
    }
}

/** 路線上的一段；[group] 是第幾個階段，見 [QuestRoutes.LEVELS] */
data class RoutePart(val group: Int, val key: String)

/** [state] 0 還沒、1 在身上、2 做完了 */
data class RouteItem(val id: Long, val name: String, val take: Take, val why: String, val state: Int)

/**
 * 升級解任務路線：照種族、職業、陣營排好每一段要去哪裡，每個任務要不要接。
 * 算法和主控台的 `quest_routes.rs` 一樣，兩邊用 `route_case.json` 核對
 */
class QuestRoutes private constructor(
    private val why: List<String>,
    private val only: List<Triple<List<String>, List<String>, String>>,
    val races: List<Race>,
    private val start: Map<String, List<String>>,
    private val exile: Map<String, List<String>>,
    val eras: List<Era>,
    private val halls: Map<String, String>,
    private val tww: List<String>,
    private val mn: List<String>,
    private val later: Map<String, List<String>>,
    private val guides: Map<String, Guide>,
    private val names: Map<Long, String>,
) {
    /** [side] A 聯盟、H 部落、N 兩邊都有；[ten] 從 10 級開始 */
    class Race(val id: String, val name: String, val side: String, val intro: Map<String, List<String>>, val ten: Boolean)

    class Era(val id: String, val name: String, val tip: String, val ally: List<String>, val horde: List<String>)

    /** [why] 第幾個理由，[about] 理由提到的任務，[only] 只有誰能接 */
    internal class Task(val id: Long, val take: Int, val why: Int, val about: Long, val only: Int)

    class Guide internal constructor(val name: String, val tip: String, internal val tasks: List<Task>, internal val alt: Map<Long, Long>)

    private fun tasks(key: String): List<Task> = guides[key]?.tasks.orEmpty()

    /** 任務在哪幾段的第幾個 */
    private val at: Map<Long, List<Pair<String, Int>>> = HashMap<Long, MutableList<Pair<String, Int>>>().also { m ->
        for (k in guides.keys.sorted()) tasks(k).forEachIndexed { i, t -> m.getOrPut(t.id) { mutableListOf() } += k to i }
    }

    fun guide(key: String): Guide? = guides[key]

    fun race(id: String): Race? = races.firstOrNull { it.id == id }

    /** 選好的資料片；沒選就是推薦的第一個 */
    fun era(id: String): Era? = eras.firstOrNull { it.id == id } ?: eras.firstOrNull()

    /** 新手區可不可以選：英雄職業和同盟種族有自己固定的 */
    fun canChooseHome(me: RouteMe): Boolean = me.cls !in start && race(me.race)?.ten == false

    private fun fits(i: Int, me: RouteMe): Boolean {
        val (c, r, s) = only.getOrNull(i - 1) ?: return true
        // 不知道職業或種族時先當作可以接
        fun ok(l: List<String>, mine: String) = l.isEmpty() || mine.isEmpty() || mine in l
        // 還沒選種族時整條路線照聯盟排，這裡也一樣
        return ok(c, me.cls) && ok(r, me.race) && (s.isEmpty() || s == if (me.side == "H") "H" else "A")
    }

    /** 從頭到尾要走的每一段 */
    fun path(me: RouteMe): List<RoutePart> {
        val side = if (me.side == "H") "H" else "A"
        val race = race(me.race)
        val first = start[me.cls] ?: race?.intro?.get(side)?.takeIf { me.home || race.ten } ?: exile[side]
        val middle = era(me.era)?.let { e ->
            val l = (if (side == "H") e.horde else e.ally).toMutableList()
            if (e.id == "legion") halls[me.cls]?.let { l.add(minOf(l.size, 1), it) }
            l
        }
        return listOf(0 to first, 1 to middle, 2 to tww, 3 to mn, 4 to later[side], 4 to listOf(ALLY))
            .flatMap { (g, l) -> l.orEmpty().filter { it in guides }.map { RoutePart(g, it) } }
    }

    private fun why(i: Int, about: Long): String = why.getOrNull(i)?.replace("%", names[about] ?: "後面的任務").orEmpty()

    /** 一段裡我能接的任務，照順序 */
    fun items(key: String, me: RouteMe): List<RouteItem> {
        val have = me.have.toHashSet()
        val out = ArrayList<RouteItem>()
        // 同一個任務的不同版本只列一次：第一個版本 → 在第幾列；和還有幾個名稱不同的版本
        val at = HashMap<Long, Int>()
        val others = HashMap<Int, Int>()
        for (t in tasks(key)) {
            if (!fits(t.only, me)) continue
            val new = RouteItem(
                id = t.id,
                name = names[t.id] ?: "任務 ${t.id}",
                take = Take.of(t.take) ?: Take.Skip,
                why = why(t.why, t.about),
                state = if (t.id in have) 1 else if (t.id in me.done) 2 else 0,
            )
            val first = guides[key]?.alt?.get(t.id) ?: t.id
            val i = at[first]
            if (i == null) {
                at[first] = out.size
                out += new
                continue
            }
            var old = out[i]
            if (new.name != old.name) others.merge(i, 1, Int::plus)
            val better = new.take > old.take
            if (new.state != 0 && old.state != 1) old = old.copy(id = new.id, name = new.name, state = new.state)
            out[i] = if (better) old.copy(take = new.take, why = new.why) else old
        }
        for ((i, n) in others) if (out[i].state == 0) out[i] = out[i].copy(name = "${out[i].name}（或另外 $n 個的其中一個）")
        return out
    }

    /** 接下來先做哪一個：身上的先，再來是做過的後面第一個該接的；沒有是 -1 */
    fun next(items: List<RouteItem>): Int {
        fun want(i: RouteItem) = i.take > Take.Skip && i.state != 2
        val mine = items.indexOfFirst { it.state == 1 && want(it) }
        if (mine >= 0) return mine
        val from = items.indexOfLast { it.state == 2 } + 1
        return (from until items.size).firstOrNull { want(items[it]) } ?: -1
    }

    /** 現在在第幾段：身上任務最多的那一段；都對不上就看等級，挑還沒做完的 */
    fun now(me: RouteMe): Int {
        val path = path(me)
        val best = path.indices.map { i -> i to me.have.count { id -> at[id]?.any { it.first == path[i].key } == true } }.filter { it.second > 0 }.maxByOrNull { it.second }
        if (best != null) return best.first
        val group = when {
            me.level < 10 -> 0
            me.level < 70 -> 1
            me.level < 80 -> 2
            me.level < 90 -> 3
            else -> 4
        }
        val none = me.copy(have = emptyList())
        val mine = path.indices.filter { path[it].group == group }.map { it to items(path[it].key, none) }
        // 沒連著主控台時不知道做過哪些，所以從做過的最後面那一段開始找
        val from = maxOf(0, mine.indexOfLast { (_, l) -> l.any { it.state == 2 } })
        return (mine.drop(from).firstOrNull { (_, l) -> l.any { it.take == Take.Must && it.state != 2 } } ?: mine.firstOrNull())?.first ?: 0
    }

    /** 這個任務要不要接、為什麼；路線上沒有的是 null。給了角色就先看他自己的路線 */
    fun verdict(id: Long, me: RouteMe?): Pair<Take, String>? {
        val l = at[id] ?: return null
        val mine = me?.let { path(it).mapTo(HashSet()) { p -> p.key } }.orEmpty()
        val best = l.map { (k, i) -> (k in mine) to tasks(k)[i] }.maxWithOrNull(compareBy({ it.first }, { it.second.take }))?.second ?: return null
        return (Take.of(best.take) ?: Take.Skip) to why(best.why, best.about)
    }

    companion object {
        /** 開盟友種族那一段 */
        private const val ALLY = "ALLY"
        val LEVELS = listOf("1 到 10 級", "10 到 70 級", "70 到 80 級", "80 到 90 級", "滿級以後")

        private fun texts(a: JSONArray?): List<String> = a.each { x, i -> x.optString(i) }

        private fun <T> map(o: JSONObject?, f: (JSONObject, String) -> T?): Map<String, T> =
            o?.keys()?.asSequence()?.mapNotNull { k -> f(o, k)?.let { k to it } }?.toMap().orEmpty()

        private fun lists(o: JSONObject?) = map(o) { x, k -> texts(x.optJSONArray(k)) }

        fun parse(o: JSONObject): QuestRoutes = QuestRoutes(
            why = texts(o.optJSONArray("why")),
            only = o.optJSONArray("only").objects { Triple(texts(it.optJSONArray("c")), texts(it.optJSONArray("r")), it.optString("s")) },
            races = o.optJSONArray("races").objects { Race(it.optString("id"), it.optString("n"), it.optString("s"), lists(it.optJSONObject("intro")), it.optBoolean("ten")) },
            start = lists(o.optJSONObject("start")),
            exile = lists(o.optJSONObject("exile")),
            eras = o.optJSONArray("eras").objects { Era(it.optString("id"), it.optString("n"), it.optString("tip"), texts(it.optJSONArray("A")), texts(it.optJSONArray("H"))) },
            halls = map(o.optJSONObject("halls")) { x, k -> x.optString(k) },
            tww = texts(o.optJSONArray("tww")),
            mn = texts(o.optJSONArray("mn")),
            later = lists(o.optJSONObject("later")),
            guides = map(o.optJSONObject("guides")) { x, k ->
                x.optJSONObject(k)?.let { g ->
                    Guide(
                        g.optString("n"),
                        g.optString("tip"),
                        g.optJSONArray("q").each { a, i -> a.optJSONArray(i)?.let { Task(it.optLong(0), it.optInt(1), it.optInt(2), it.optLong(3), it.optInt(4)) } },
                        map(g.optJSONObject("alt")) { a, i -> a.optLong(i) }.mapNotNull { (a, b) -> a.toLongOrNull()?.let { it to b } }.toMap(),
                    )
                }
            },
            names = o.optJSONObject("names").let { n -> n?.keys()?.asSequence()?.mapNotNull { k -> k.toLongOrNull()?.let { it to n.optString(k) } }?.toMap().orEmpty() },
        )
    }
}

/** 一招：名稱、什麼時候按、是不是這幾級才學會 */
data class LessonMove(val name: String, val why: String, val fresh: Boolean)

/** 從 [from] 級到 [to] 級都一樣；清單都是前面的先按。[one] 補師是「沒人掉血時」，[heal] 只有補師有 */
data class LessonStage(
    val from: Int,
    val to: Int,
    val one: List<LessonMove>,
    val heal: List<LessonMove>,
    val many: List<LessonMove>,
    val safe: List<LessonMove>,
    val tip: String,
) {
    val levels get() = if (from == to) "$from 級" else "$from 到 $to 級"
}

/** 一個專精；[job] 職業名稱，[how] 一句話打法，[top] 滿級的打法 */
data class Lesson(val cls: String, val spec: String, val name: String, val job: String, val how: String, val stages: List<LessonStage>, val top: List<Tip>) {
    val heals get() = stages.any { it.heal.isNotEmpty() }

    fun at(level: Int): Int = stages.indexOfLast { it.from <= level }.coerceAtLeast(0)
}

/** 各等級技能怎麼按；由主控台的 `lessons.rs` 算好送來 */
class LessonBook(val why: List<Tip>, val all: List<Lesson>) {
    companion object {
        private fun tips(a: JSONArray?): List<Tip> = a.each { x, i -> x.optJSONArray(i)?.let { it.optString(0) to it.optString(1) } }

        private fun moves(a: JSONArray?) = a.objects { LessonMove(it.optString("n"), it.optString("w"), it.optBoolean("f")) }

        fun parse(o: JSONObject) = LessonBook(
            why = tips(o.optJSONArray("why")),
            all = o.optJSONArray("all").objects { l ->
                Lesson(
                    cls = l.optString("class"),
                    spec = l.optString("spec"),
                    name = l.optString("name"),
                    job = l.optString("job"),
                    how = l.optString("how"),
                    stages = l.optJSONArray("stages").objects { s ->
                        LessonStage(
                            s.optInt("from"),
                            s.optInt("to"),
                            moves(s.optJSONArray("one")),
                            moves(s.optJSONArray("heal")),
                            moves(s.optJSONArray("many")),
                            moves(s.optJSONArray("safe")),
                            s.optString("tip"),
                        )
                    },
                    top = tips(l.optJSONArray("top")),
                )
            }.filter { it.stages.isNotEmpty() },
        )
    }
}
