package com.esp32hud.panel

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import kotlin.concurrent.thread
import kotlin.math.ceil

/** 從 [from] 級做到 [to] 級；[low]、[high] 是幾級開始不一定升、幾級以後不升 */
data class TradeStep(
    val name: String,
    val from: Int,
    val to: Int,
    val low: Int,
    val high: Int,
    val ups: Int,
    val learn: Int,
    val mats: List<Pair<Int, Int>>,
    val makes: Pair<Int, Int>?,
    val paper: String?,
) {
    /** 從 [rank] 級做到這一段結束，大約要做幾次 */
    fun crafts(rank: Int): Int {
        var n = 0.0
        for (r in maxOf(rank, from) until to) {
            val p = if (r < low) 1.0 else if (2 * r < low + high) 0.75 else 0.32
            n += 1.0 / (p * maxOf(ups, 1))
        }
        return ceil(n - 1e-6).toInt()
    }
}

/** 自己做得出來的材料；[slow] 是一天只能做一次 */
data class TradeMake(val name: String, val n: Int, val slow: Boolean, val mats: List<Pair<Int, Int>>)

/** 一個資料片的那一段 */
data class TradeLine(val id: Int, val name: String, val max: Int, val steps: List<TradeStep>, val make: List<TradeMake>)

data class TradeSkill(val id: Int, val name: String, val lines: List<TradeLine>) {
    val gathers get() = lines.all { it.steps.isEmpty() }

    /** 「艾澤拉斯裁縫」→「艾澤拉斯」 */
    fun place(l: TradeLine): String = l.name.removeSuffix(name).let { if (it == l.name) it.removeSuffix("鍊金") else it }.ifEmpty { l.name }
}

/** 要準備的材料：[short] 還要去買或去打，[make] 要自己先做，[others] 別的角色有幾個 */
data class TradeNeed(val name: String, val need: Int, val short: Int, val make: Int, val slow: Boolean, val others: Int)

/** [crafts] 每一段還要做幾次，0 是已經練過 */
data class TradePlan(val crafts: List<Int>, val needs: List<TradeNeed>)

class TradeRoutes(val skills: List<TradeSkill>, private val items: Map<Int, String>) {
    fun item(id: Int): String = items[id] ?: "物品 $id"

    /**
     * 從 [rank] 級練到頂；[stock] 是材料 →（這個角色拿得到的, 別的角色有的）。
     * 算法和主控台的 `trades.rs` 一樣，用同一份樣本核對
     */
    fun plan(line: TradeLine, rank: Int, stock: Map<String, Pair<Int, Int>>): TradePlan {
        class Count(var need: Int = 0, var short: Int = 0, var make: Int = 0, var slow: Boolean = false)

        val crafts = line.steps.map { it.crafts(rank) }
        val left = stock.mapValuesTo(HashMap()) { it.value.first }
        val needs = LinkedHashMap<String, Count>()
        fun want(name: String, n: Int, deep: Int) {
            val c = needs.getOrPut(name) { Count() }
            c.need += n
            val used = minOf(n, left[name] ?: 0)
            left[name] = (left[name] ?: 0) - used
            val miss = n - used
            if (miss == 0) return
            val m = line.make.firstOrNull { it.name == name }?.takeIf { deep < 6 }
            if (m == null) {
                c.short += miss
                return
            }
            val each = maxOf(m.n, 1)
            val times = (miss + each - 1) / each
            left[name] = (left[name] ?: 0) + times * each - miss
            c.make += miss
            c.slow = c.slow || m.slow
            for ((id, k) in m.mats) want(item(id), k * times, deep + 1)
        }
        line.steps.forEachIndexed { i, s ->
            val n = crafts[i]
            if (n == 0) return@forEachIndexed
            for ((id, k) in s.mats) want(item(id), k * n, 0)
            // 練等做出來的，後面用得到
            s.makes?.let { (id, k) -> left.merge(item(id), k * n, Int::plus) }
        }
        val out = needs.map { (name, c) -> TradeNeed(name, c.need, c.short, c.make, c.slow, stock[name]?.second ?: 0) }
        return TradePlan(crafts, out.sortedBy { if (it.short > 0) 0 else if (it.make > 0) 1 else 2 })
    }

    companion object {
        private fun pairs(a: JSONArray?): List<Pair<Int, Int>> =
            a.each { x, i -> x.optJSONArray(i)?.let { it.optInt(0) to it.optInt(1) } }

        fun parse(o: JSONObject): TradeRoutes {
            val items = o.optJSONObject("items")
            val skills = o.optJSONArray("skills").objects { s ->
                TradeSkill(
                    s.optInt("id"),
                    s.optString("name"),
                    s.optJSONArray("lines").objects { l ->
                        TradeLine(
                            l.optInt("id"),
                            l.optString("name"),
                            l.optInt("max"),
                            l.optJSONArray("steps").objects { t ->
                                TradeStep(
                                    name = t.optString("name"),
                                    from = t.optInt("from"),
                                    to = t.optInt("to"),
                                    low = t.optInt("low"),
                                    high = t.optInt("high"),
                                    ups = t.optInt("ups"),
                                    learn = t.optInt("learn"),
                                    mats = pairs(t.optJSONArray("mats")),
                                    makes = t.optJSONArray("makes")?.let { it.optInt(0) to it.optInt(1) },
                                    paper = if (t.isNull("paper")) null else t.optString("paper").ifBlank { null },
                                )
                            },
                            l.optJSONArray("make").objects { m ->
                                TradeMake(m.optString("name"), m.optInt("n"), m.optBoolean("slow"), pairs(m.optJSONArray("mats")))
                            },
                        )
                    },
                )
            }
            return TradeRoutes(skills, items?.keys()?.asSequence()?.mapNotNull { k -> k.toIntOrNull()?.let { it to items.optString(k) } }?.toMap().orEmpty())
        }
    }
}

internal fun <T> JSONArray?.each(f: (JSONArray, Int) -> T?): List<T> = if (this == null) emptyList() else (0 until length()).mapNotNull { f(this, it) }

internal fun <T> JSONArray?.objects(f: (JSONObject) -> T): List<T> = each { a, i -> a.optJSONObject(i)?.let(f) }

/** 一個角色：專業編號 → 等級，背包與銀行的材料 */
data class GoodsPerson(val name: String, val level: Int, val prof: Map<Int, Int>, val bag: Map<String, Int>, val bank: Map<String, Int>) {
    fun knows(s: TradeSkill) = s.id in prof || s.lines.any { it.id in prof }
}

/** 一種材料全部有幾個、各在哪裡 */
data class GoodsRow(val name: String, val total: Int, val where: List<Pair<String, Int>>)

/** 全部角色的材料；[war] 是戰隊銀行，全部角色共用；[me] 是遊戲裡現在這個角色，給升級路線用 */
data class Goods(val who: String, val people: List<GoodsPerson>, val war: Map<String, Int>, val me: RouteMe? = null) {
    /** 這個角色拿得到＝自己的背包、銀行，加上戰隊銀行 */
    fun stock(who: String): Map<String, Pair<Int, Int>> {
        val out = HashMap<String, Pair<Int, Int>>()
        fun add(m: Map<String, Int>, mine: Boolean) = m.forEach { (k, n) ->
            val (a, b) = out[k] ?: (0 to 0)
            out[k] = if (mine) a + n to b else a to b + n
        }
        add(war, true)
        for (p in people) {
            add(p.bag, p.name == who)
            add(p.bank, p.name == who)
        }
        return out
    }

    /** 多的在前 */
    val rows: List<GoodsRow> by lazy {
        val out = LinkedHashMap<String, MutableList<Pair<String, Int>>>()
        war.forEach { (k, n) -> out.getOrPut(k) { mutableListOf() } += "戰隊銀行" to n }
        for (p in people) for (k in p.bag.keys + p.bank.keys) {
            out.getOrPut(k) { mutableListOf() } += p.name to (p.bag[k] ?: 0) + (p.bank[k] ?: 0)
        }
        out.map { (k, l) -> GoodsRow(k, l.sumOf { it.second }, l.sortedByDescending { it.second }) }.sortedWith(compareBy({ -it.total }, { it.name }))
    }

    companion object {
        private fun counts(o: JSONObject?): Map<String, Int> = o?.keys()?.asSequence()?.associateWith { o.optInt(it) }.orEmpty()

        fun parse(o: JSONObject): Goods = Goods(
            who = o.optString("who"),
            people = o.optJSONArray("people").objects { p ->
                GoodsPerson(
                    name = p.optString("n"),
                    level = p.optInt("lv"),
                    prof = counts(p.optJSONObject("prof")).mapNotNull { (k, v) -> k.toIntOrNull()?.let { it to v } }.toMap(),
                    bag = counts(p.optJSONObject("bag")),
                    bank = counts(p.optJSONObject("bank")),
                )
            },
            war = counts(o.optJSONObject("war")),
            me = o.optJSONObject("me")?.let(RouteMe::parse),
        )
    }
}

typealias Tip = Pair<String, String>

/** 生活技能的入門介紹；跟著 App 一起裝，不用連過主控台 */
class TradeIntro(val start: List<Tip>, val skills: List<Triple<Int, String, List<Tip>>>, private val how: Map<Int, List<Tip>>) {
    fun about(skill: Int): List<Tip> = skills.firstOrNull { it.first == skill }?.third.orEmpty()

    /** 採集類怎麼練 */
    fun how(skill: Int, place: String): List<Tip> = how[skill].orEmpty().map { (a, b) -> a.replace("{}", place) to b }

    companion object {
        val EMPTY = TradeIntro(emptyList(), emptyList(), emptyMap())

        private fun tips(a: JSONArray?): List<Tip> = a.each { x, i -> x.optJSONArray(i)?.let { it.optString(0) to it.optString(1) } }

        fun parse(o: JSONObject): TradeIntro {
            val how = o.optJSONObject("how")
            return TradeIntro(
                start = tips(o.optJSONArray("start")),
                skills = o.optJSONArray("skills").objects { s ->
                    Triple(s.optInt("id"), s.optString("name"), listOf("做什麼用" to s.optString("what"), "材料哪裡來" to s.optString("mats"), "適合一起學" to s.optString("pair")))
                },
                how = how?.keys()?.asSequence()?.associate { it.toInt() to tips(how.optJSONArray(it)) }.orEmpty(),
            )
        }
    }
}

/**
 * 跟主控台對版本、一段一段收；掉了就再要，全部到齊且核對過內容才算數。
 * [have] 是手機裡存的版本，[done] 收到完整的一份
 */
class BookSync(private val have: MutableMap<String, String>, private val done: (name: String, text: String) -> Unit) {
    private class Want(val hash: String, val total: Int) {
        val parts = arrayOfNulls<String>(total)
    }

    private val wants = LinkedHashMap<String, Want>()
    private var checkedAt = Long.MIN_VALUE / 2

    @Synchronized
    fun receive(o: JSONObject) {
        o.optJSONArray("l")?.let { l ->
            for (i in 0 until l.length()) {
                val a = l.optJSONArray(i) ?: continue
                val (name, hash, n) = Triple(a.optString(0), a.optString(1), a.optInt(2))
                if (name !in NAMES) continue
                if (hash == have[name] || n !in 1..MAX_PARTS) wants.remove(name)
                else if (wants[name]?.hash != hash) wants[name] = Want(hash, n)
            }
            return
        }
        val name = o.optString("b")
        val w = wants[name]?.takeIf { it.hash == o.optString("h") } ?: return
        val i = o.optInt("i", -1)
        if (i !in 0 until w.total) return
        w.parts[i] = o.optString("d")
        if (w.parts.any { it == null }) return
        wants.remove(name)
        val text = w.parts.joinToString("")
        if (hash(text) != w.hash) return
        have[name] = w.hash
        done(name, text)
    }

    /** 現在要問主控台什麼；沒事就 null */
    @Synchronized
    fun ask(now: Long): String? {
        val (name, w) = wants.entries.firstOrNull() ?: return if (now - checkedAt < EVERY_MS) null else "".also { checkedAt = now }
        // 主控台那邊換了一版，舊的要不到，隔一陣子重新對
        if (now - checkedAt >= EVERY_MS) {
            checkedAt = now
            return ""
        }
        return "$name,${w.hash},${w.parts.indexOfFirst { it == null }},$AT_ONCE"
    }

    companion object {
        val NAMES = listOf("routes", "goods")
        const val EVERY_MS = 15_000L
        private const val AT_ONCE = 8
        private const val MAX_PARTS = 2_000

        fun hash(text: String): String =
            MessageDigest.getInstance("SHA-256").digest(text.toByteArray()).take(8).joinToString("") { "%02x".format(it) }
    }
}

/** 存在手機裡的練專業資料；檔案只放 App 自己的資料夾 */
object TradeBook {
    data class Saved(val routes: TradeRoutes? = null, val goods: Goods? = null, val atMs: Long = 0, val loaded: Boolean = false)

    private val _saved = MutableStateFlow(Saved())
    val saved: StateFlow<Saved> = _saved.asStateFlow()

    var intro = TradeIntro.EMPTY
        private set

    private var dir: File? = null

    @Volatile
    private var sync: BookSync? = null

    fun init(context: Context) {
        if (dir != null) return
        dir = context.filesDir
        intro = runCatching { TradeIntro.parse(JSONObject(context.assets.open("trade_intro.json").bufferedReader().use { it.readText() })) }.getOrDefault(TradeIntro.EMPTY)
        thread(name = "trade-book") {
            val have = HashMap<String, String>()
            for (n in BookSync.NAMES) {
                val f = file(n) ?: continue
                val text = runCatching { f.readText() }.getOrNull() ?: continue
                if (show(n, text, f.lastModified())) have[n] = BookSync.hash(text)
            }
            _saved.update { it.copy(loaded = true) }
            sync = BookSync(have) { n, text ->
                if (show(n, text, System.currentTimeMillis())) save(n, text)
            }
        }
    }

    fun ask(now: Long): String? = sync?.ask(now)

    fun receive(o: JSONObject) {
        sync?.receive(o)
    }

    private fun file(name: String) = dir?.let { File(it, "book_$name.json") }

    private fun show(name: String, text: String, at: Long): Boolean = runCatching {
        val o = JSONObject(text)
        if (name == "routes") {
            val r = TradeRoutes.parse(o)
            _saved.update { it.copy(routes = r, atMs = maxOf(it.atMs, at)) }
        } else {
            val g = Goods.parse(o)
            _saved.update { it.copy(goods = g, atMs = maxOf(it.atMs, at)) }
        }
    }.isSuccess

    private fun save(name: String, text: String) {
        val f = file(name) ?: return
        runCatching {
            val tmp = File(f.parentFile, f.name + ".tmp")
            tmp.writeText(text)
            tmp.renameTo(f)
        }
    }
}
