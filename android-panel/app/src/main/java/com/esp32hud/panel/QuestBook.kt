package com.esp32hud.panel

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Base64
import java.util.concurrent.ConcurrentHashMap
import java.util.zip.GZIPInputStream
import kotlin.concurrent.thread

/**
 * 全部任務攻略、升級路線、技能教學，一包一包從主控台收；格式見主控台的 `quest_book.rs`。
 * 先收目錄，再收版本不同的包；中斷了下次從還沒收完的包繼續。
 * [have] 是手機裡已經有的包；[done] 收好一包，存不進去回 false 就停下來；[finish] 全部收齊
 */
class QuestSync(
    private val have: MutableMap<String, String>,
    private val done: (name: String, hash: String, gz: ByteArray) -> Boolean,
    private val finish: (names: Map<String, String>) -> Unit,
) {
    private class Want(val hash: String, total: Int) {
        val parts = arrayOfNulls<String>(total)
        val left get() = parts.count { it == null }
    }

    private val wants = LinkedHashMap<String, Want>()

    /** 正在照哪一版目錄收，和那一版裡每一包的版本 */
    private var current = ""
    private var names: Map<String, String> = emptyMap()
    private var listGz: ByteArray? = null

    private var checkedAt = LONG_AGO
    private var askedAt = LONG_AGO
    private var movedAt = LONG_AGO
    private var asked = "" to 0..0

    /** 一次要幾段；掉了就少要一點，順利就慢慢加 */
    private var many = 8

    /** 要不要收內容；沒開也可以先問有多大 */
    @get:Synchronized @set:Synchronized
    var on = false

    /** 全部幾個位元組；0 是主控台還沒說 */
    @get:Synchronized
    var size = 0L
        private set

    /** 這一次總共要收幾段 */
    private var all = 0

    /** （收了幾段, 總共幾段） */
    @get:Synchronized
    val progress: Pair<Int, Int> get() = if (current.isEmpty()) 0 to 0 else all - wants.values.sumOf { it.left } to all

    @Synchronized
    fun receive(o: JSONObject, now: Long) {
        o.optJSONArray("l")?.let { l ->
            val a = l.each { x, i -> x.optJSONArray(i) }.firstOrNull { it.optString(0) == LIST } ?: return
            val hash = a.optString(1)
            val n = a.optInt(2)
            size = a.optLong(3)
            if (!on || !HASH.matches(hash) || n !in 1..MAX_PARTS || hash == have[LIST] || hash == current || wants[LIST]?.hash == hash) return
            wants.clear()
            current = ""
            wants[LIST] = Want(hash, n)
            moved(now)
            return
        }
        val name = o.optString("b")
        val w = wants[name]?.takeIf { it.hash == o.optString("h") } ?: return
        val i = o.optInt("i", -1)
        if (i !in w.parts.indices || w.parts[i] != null) return
        w.parts[i] = o.optString("d")
        movedAt = now
        // 這一批到齊就馬上要下一批
        if (asked.first == name && asked.second.none { it in w.parts.indices && w.parts[it] == null }) {
            askedAt = LONG_AGO
            many = minOf(many + 2, AT_ONCE)
        }
        if (w.left > 0) return
        val text = w.parts.joinToString("")
        val gz = if (BookSync.hash(text) == w.hash) runCatching { Base64.getDecoder().decode(text) }.getOrNull() else null
        if (gz == null) {
            // 內容不對，整包重收
            wants[name] = Want(w.hash, w.parts.size)
            return
        }
        wants.remove(name)
        if (name == LIST) start(w.hash, gz)
        else if (done(name, w.hash, gz)) have[name] = w.hash
        else return stop()
        if (wants.isEmpty() && current.isNotEmpty()) {
            // 目錄最後才存，存了就代表全部都有
            have.keys.retainAll(names.keys)
            if (listGz?.let { done(LIST, current, it) } != true) return stop()
            have[LIST] = current
            current = ""
            finish(names)
        }
    }

    private fun start(hash: String, gz: ByteArray) {
        val o = runCatching { JSONObject(unzip(gz)) }.getOrNull() ?: return
        val l = o.keys().asSequence().toList().sorted().mapNotNull { k ->
            val a = o.optJSONArray(k) ?: return@mapNotNull null
            Triple(k, a.optString(0), a.optInt(1)).takeIf { NAME.matches(k) && HASH.matches(it.second) && it.third in 1..MAX_PARTS }
        }
        // 路線、教學、名稱先收，還沒收完也用得到
        for ((k, h, n) in l.sortedBy { it.first !in FIRST }) if (have[k] != h) wants[k] = Want(h, n)
        names = l.associate { it.first to it.second }
        current = hash
        listGz = gz
        all = wants.values.sumOf { it.left }
    }

    private fun stop() {
        on = false
        wants.clear()
        current = ""
        all = 0
    }

    private fun moved(now: Long) {
        movedAt = now
        askedAt = LONG_AGO
    }

    /** 現在要問主控台什麼；沒事就 null */
    @Synchronized
    fun ask(now: Long): String? {
        val (name, w) = wants.entries.firstOrNull() ?: return check(now, if (have[LIST] != null) EVERY_MS else SOON_MS)
        // 主控台那邊換了一版，舊的要不到，重新對
        if (now - movedAt >= STUCK_MS) check(now, STUCK_MS)?.let { return it }
        // 第一段要等久一點，來了之後斷掉就是掉了
        if (askedAt > LONG_AGO) {
            if (now - askedAt < AGAIN_MS && (movedAt <= askedAt || now - movedAt < GAP_MS)) return null
            many = maxOf(many / 2, 1)
        }
        askedAt = now
        val from = w.parts.indexOfFirst { it == null }
        asked = name to (from until from + many)
        return "$name,${w.hash},$from,$many"
    }

    private fun check(now: Long, every: Long): String? = if (now - checkedAt < every) null else LIST.also { checkedAt = now }

    /** 刪掉以後從頭來 */
    @Synchronized
    fun clear() {
        have.clear()
        stop()
    }

    @get:Synchronized
    val busy: Boolean get() = wants.isNotEmpty()

    companion object {
        const val LIST = "quests"
        const val EVERY_MS = 60_000L
        const val SOON_MS = 4_000L
        const val STUCK_MS = 8_000L
        const val AGAIN_MS = 600L
        const val GAP_MS = 120L
        private const val LONG_AGO = Long.MIN_VALUE / 2
        private const val AT_ONCE = 24
        private const val MAX_PARTS = 20_000
        private const val MAX_BYTES = 64 shl 20
        val FIRST = setOf("qroute", "qskill", "qindex")
        val NAME = Regex("q(index|route|skill|\\d{1,3})")
        val HASH = Regex("[0-9a-f]{16}")

        fun unzip(gz: ByteArray): String = GZIPInputStream(gz.inputStream()).use { z ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(1 shl 16)
            while (true) {
                val n = z.read(buf)
                if (n < 0) break
                out.write(buf, 0, n)
                check(out.size() <= MAX_BYTES) { "太大" }
            }
            out.toString("UTF-8")
        }
    }
}

/** 全部任務的名稱，給沒連線時搜尋；找法和主控台的 `quest_data::find` 一樣 */
class QuestIndex(private val all: List<Entry>) {
    class Entry(val id: Long, val title: String, val zone: String, val main: Boolean, en: String) {
        internal val keys = listOf(plain(title), plain(en))
        internal val place = plain(zone)
    }

    private val at by lazy { all.associateBy { it.id } }
    val count get() = all.size

    fun get(id: Long): Entry? = at[id]

    /** 總數與最相近的幾個 */
    fun find(text: String, max: Int): Pair<Int, List<Entry>> {
        val words = text.split(Regex("\\s+")).map(::plain).filter { it.isNotEmpty() }
        if (words.isEmpty()) return 0 to emptyList()
        val whole = words.joinToString("")
        val id = whole.toLongOrNull()
        fun score(e: Entry): Int? {
            if (id == e.id) return 0
            val best = e.keys.minOf { k -> if (k == whole) 1 else if (k.startsWith(whole)) 2 else if (whole in k) 3 else 4 }
            return best.takeIf { it < 4 || words.all { w -> w in e.place || e.keys.any { k -> w in k } } }
        }
        val hits = all.mapNotNull { e -> score(e)?.let { it to e } }
        return hits.size to hits.sortedWith(compareBy({ it.first }, { !it.second.main }, { -it.second.id })).take(max).map { it.second }
    }

    companion object {
        private fun plain(s: String): String = s.filter { it.isLetterOrDigit() }.lowercase()

        fun parse(a: JSONArray): QuestIndex = QuestIndex(
            a.each { x, i ->
                x.optJSONArray(i)?.let { q -> Entry(q.optLong(0), q.optString(1), q.optString(2), q.optInt(3) > 0, q.optString(4)) }?.takeIf { it.id > 0 }
            }.distinctBy { it.id },
        )

        /** 一包裡的一份攻略；內容和線上看的一樣 */
        fun page(pack: JSONObject, id: Long, title: String): QuestPage? {
            val q = pack.optJSONObject(id.toString()) ?: return null
            return QuestPage(
                id = id,
                title = title,
                total = 1,
                parts = mapOf(1 to q.optJSONArray("b").each { x, i -> x.optJSONArray(i)?.let { GuideBlock(it.optString(0).firstOrNull() ?: 't', it.optString(1)) } }),
                next = q.optJSONArray("x").each { x, i ->
                    x.optJSONArray(i)?.let { QuestNext(it.optLong(0), it.optString(1), it.optString(2), it.optString(3)) }
                }.filter { it.id > 0 }.distinctBy { it.id },
            )
        }
    }
}

/** 存在手機裡的任務攻略；檔案只放 App 自己的資料夾，一包一個檔 */
object QuestBook {
    /**
     * [on] 使用者按過「存到手機」；[saved] 全部收齊；[size] 全部幾個位元組，0 是還不知道；
     * [got]／[all] 是這一次收了幾段；[full] 是存不進手機
     */
    data class Status(val loaded: Boolean = false, val on: Boolean = false, val saved: Boolean = false, val size: Long = 0, val got: Int = 0, val all: Int = 0, val full: Boolean = false)

    private val _status = MutableStateFlow(Status())
    val status: StateFlow<Status> = _status.asStateFlow()

    private val _index = MutableStateFlow<QuestIndex?>(null)
    val index: StateFlow<QuestIndex?> = _index.asStateFlow()

    private val _routes = MutableStateFlow<QuestRoutes?>(null)
    val routes: StateFlow<QuestRoutes?> = _routes.asStateFlow()

    private val _lessons = MutableStateFlow<LessonBook?>(null)
    val lessons: StateFlow<LessonBook?> = _lessons.asStateFlow()

    /** 開著攻略頁時就算沒按存，也先問有多大 */
    @Volatile
    var watching = false

    private var dir: File? = null

    @Volatile
    private var sync: QuestSync? = null
    private var have: MutableMap<String, String> = ConcurrentHashMap()

    /** 最近讀過的一包 */
    private var last: Pair<String, JSONObject>? = null

    fun init(context: Context, on: Boolean) {
        if (dir != null) return
        val d = File(context.filesDir, "quests").also { dir = it }
        thread(name = "quest-book") {
            d.mkdirs()
            val found = ConcurrentHashMap<String, String>()
            for (f in d.listFiles().orEmpty().sortedBy { it.lastModified() }) {
                val (name, hash) = f.name.substringBefore('-') to f.name.substringAfter('-').removeSuffix(".gz")
                // 寫到一半的
                if (f.name != "$name-$hash.gz") f.delete()
                else found.put(name, hash)?.let { old -> file(name, old)?.delete() }
            }
            have = found
            for (n in QuestSync.FIRST) found[n]?.let { h ->
                // 讀不懂就當作沒有，會再收一次
                if (!show(n, runCatching { file(n, h)!!.readBytes() }.getOrDefault(ByteArray(0)))) found.remove(n).also { found.remove(QuestSync.LIST) }
            }
            sync = QuestSync(found, ::keep, ::tidy).also { it.on = on }
            _status.value = Status(loaded = true, on = on, saved = found.containsKey(QuestSync.LIST))
        }
    }

    fun ask(now: Long): String? = sync?.takeIf { it.on || watching }?.ask(now)

    /** 正在收的時候要問得勤一點 */
    val busy get() = sync?.busy == true

    fun receive(o: JSONObject, now: Long) {
        val s = sync ?: return
        s.receive(o, now)
        val (got, all) = s.progress
        _status.update { it.copy(size = s.size, got = got, all = all) }
    }

    /** 開始存；之後連上主控台會自動補新的 */
    fun start() {
        sync?.on = true
        _status.update { it.copy(on = true, full = false) }
    }

    /** 刪掉手機裡的，也不再自動存 */
    fun delete() {
        val s = sync ?: return
        s.clear()
        _index.value = null
        _routes.value = null
        _lessons.value = null
        synchronized(this) { last = null }
        _status.update { it.copy(on = false, saved = false, got = 0, all = 0) }
        dir?.listFiles()?.forEach { it.delete() }
    }

    /** 手機裡存的一份攻略；沒存到就 null */
    suspend fun page(id: Long): QuestPage? = withContext(Dispatchers.IO) {
        val name = "q${id / 1000}"
        val hash = have[name] ?: return@withContext null
        val key = "$name-$hash"
        runCatching {
            val pack = synchronized(this@QuestBook) { last?.takeIf { it.first == key }?.second }
                ?: JSONObject(QuestSync.unzip(file(name, hash)!!.readBytes())).also { synchronized(this@QuestBook) { last = key to it } }
            QuestIndex.page(pack, id, index.value?.get(id)?.title ?: "任務 $id")
        }.getOrNull()
    }

    private fun file(name: String, hash: String) = dir?.let { File(it, "$name-$hash.gz") }

    private fun keep(name: String, hash: String, gz: ByteArray): Boolean {
        if (name in QuestSync.FIRST) show(name, gz)
        val f = file(name, hash) ?: return false
        return runCatching {
            val tmp = File(f.parentFile, f.name + ".tmp")
            tmp.writeBytes(gz)
            check(tmp.renameTo(f))
            f.parentFile?.listFiles { x -> x.name.startsWith("$name-") && x.name != f.name }?.forEach { it.delete() }
        }.onFailure { _status.update { it.copy(on = false, full = true) } }.isSuccess
    }

    private fun tidy(names: Map<String, String>) {
        dir?.listFiles()?.filter { it.name.substringBefore('-').let { n -> n != QuestSync.LIST && n !in names } }?.forEach { it.delete() }
        _status.update { it.copy(saved = true) }
    }

    private fun show(name: String, gz: ByteArray): Boolean = runCatching {
        val text = QuestSync.unzip(gz)
        when (name) {
            "qindex" -> _index.value = QuestIndex.parse(JSONArray(text))
            "qroute" -> _routes.value = QuestRoutes.parse(JSONObject(text))
            else -> _lessons.value = LessonBook.parse(JSONObject(text))
        }
    }.isSuccess
}
