package com.esp32hud.panel

import androidx.compose.ui.graphics.Color
import org.json.JSONArray
import org.json.JSONObject

/** 控制台的一格；和 S31 上的是同一格，[cols]/[col]/[row] 只用來告訴主控台按了哪一格 */
data class PanelCell(
    val cols: Int,
    val col: Int,
    val row: Int,
    val span: Int,
    val label: String,
    val value: String,
    val look: Look = Look.PLAIN,
    /** do 執行、open 換頁、step 數字、quest 看任務、guide 任務頁、back 返回、still 只是說明、off 現在不能按 */
    val kind: String = "do",
    /** 開關才有 */
    val on: Boolean? = null,
    /** Windows 圖示字型的字碼，0＝沒有 */
    val icon: Int = 0,
    val tone: Tone = Tone.CALM,
    /** 進度，0～1 */
    val bar: Float? = null,
    val quest: Long = 0,
) {
    enum class Look { PLAIN, ON, ASK, OFF }
    enum class Tone { CALM, GOOD, WARN }

    val tappable get() = kind != "still" && kind != "off"
}

data class PanelStat(val icon: Int, val text: String, val warn: Boolean)
data class PanelRow(val name: String, val part: Float, val text: String, val hit: Hit = Hit.PLAIN, val quality: Quality? = null) {
    val ink get() = quality?.ink
}

/** 之前按過的技能，或之前釣到的東西 */
data class PanelPast(val name: String, val hit: Hit = Hit.PLAIN, val quality: Quality? = null) {
    val ink get() = quality?.ink
}

/** 物品品質；顏色是遊戲裡的，調亮一點深色底才看得清楚 */
enum class Quality(val word: String, val ink: Color) {
    POOR("粗糙", Color(0xFF9D9D9D)),
    COMMON("普通", Color(0xFFE8ECF2)),
    UNCOMMON("優秀", Color(0xFF58E05A)),
    RARE("精良", Color(0xFF5CAEFF)),
    EPIC("史詩", Color(0xFFC78DFF)),
    LEGENDARY("傳說", Color(0xFFFF9A3D));

    companion object {
        /** 第 [i] 個是哪一種；-1 或舊版主控台沒有送就不知道 */
        fun at(a: JSONArray?, i: Int): Quality? = entries.getOrNull(a?.optInt(i, -1) ?: -1)
    }
}

/** 技能種類，和 S31 上標的一樣；舊版主控台沒有送就都當普通的 */
enum class Hit(val word: String) {
    PLAIN(""), BIG("大招"), FINISH("終結技");

    companion object {
        fun of(code: Int): Hit = entries.getOrElse(code) { PLAIN }

        /** 第 [i] 個是哪一種 */
        fun at(a: JSONArray?, i: Int): Hit = of(a?.optInt(i) ?: 0)
    }
}

/** 主控台送來的一頁（`panel`） */
data class PanelPage(
    val hash: String,
    val tabs: List<Pair<String, Int>>,
    val root: Int,
    val page: Int,
    val deep: Boolean,
    val line: String,
    val warn: Boolean,
    /** 抓不到色塊時，警告頁的頁碼；0＝沒事 */
    val lostPage: Int,
    val cells: List<PanelCell>,
    val head: String = "",
    val good: Boolean = false,
    val xp: Int? = null,
    val stats: List<PanelStat> = emptyList(),
    val skill: String = "",
    /** 剛按的技能、或戰後報告最痛的一下是哪一種 */
    val hit: Hit = Hit.PLAIN,
    val recent: List<PanelPast> = emptyList(),
    val info: List<Pair<String, String>> = emptyList(),
    val rows: List<PanelRow> = emptyList(),
    val tips: List<String> = emptyList(),
    /** 整段說明（技能說明頁） */
    val text: String = "",
    /** 戰後報告：最痛的一下 */
    val best: String = "",
    /** [skill] 上面那一行小字 */
    val label: String = "剛按的技能",
    /** 釣魚畫面：剛釣到的那一件 */
    val quality: Quality? = null,
) {
    val ink get() = quality?.ink

    companion object {
        private fun <T> list(a: JSONArray?, f: (JSONArray, Int) -> T?): List<T> =
            if (a == null) emptyList() else (0 until a.length()).mapNotNull { f(a, it) }

        fun parse(o: JSONObject): PanelPage = PanelPage(
            hash = o.optString("h"),
            tabs = list(o.optJSONArray("tabs")) { a, i -> a.optJSONArray(i)?.let { it.optString(0) to it.optInt(1) } },
            root = o.optInt("root"),
            page = o.optInt("page"),
            deep = o.optBoolean("deep"),
            line = o.optString("line"),
            warn = o.optBoolean("warn"),
            lostPage = o.optInt("lost"),
            cells = list(o.optJSONArray("c")) { a, i -> a.optJSONObject(i)?.let(::cell) },
            head = o.optString("head"),
            good = o.optBoolean("good"),
            xp = if (o.isNull("xp")) null else o.optInt("xp"),
            stats = list(o.optJSONArray("stats")) { a, i ->
                a.optJSONArray(i)?.let { PanelStat(it.optInt(0), it.optString(1), it.optBoolean(2)) }
            },
            skill = o.optString("skill"),
            hit = Hit.of(o.optInt("hit")),
            recent = list(o.optJSONArray("recent")) { a, i -> PanelPast(a.optString(i), Hit.at(o.optJSONArray("hits"), i), Quality.at(o.optJSONArray("qr"), i)) },
            info = list(o.optJSONArray("info")) { a, i -> a.optJSONArray(i)?.let { it.optString(0) to it.optString(1) } },
            rows = list(o.optJSONArray("rows")) { a, i ->
                a.optJSONArray(i)?.let { PanelRow(it.optString(0), it.optInt(1) / 1000f, it.optString(2), Hit.at(o.optJSONArray("hits"), i), Quality.at(o.optJSONArray("qr"), i)) }
            },
            tips = list(o.optJSONArray("tips")) { a, i -> a.optString(i).takeIf(String::isNotBlank) },
            text = o.optString("text"),
            best = o.optString("best"),
            label = o.optString("lab", "剛按的技能"),
            quality = Quality.at(o.optJSONArray("qs"), 0),
        )

        private fun cell(o: JSONObject): PanelCell? {
            val at = o.optJSONArray("o") ?: return null
            return PanelCell(
                cols = at.optInt(0),
                col = at.optInt(1),
                row = at.optInt(2),
                span = o.optInt("w", 1),
                label = o.optString("l"),
                value = o.optString("v"),
                look = when (o.optString("k")) {
                    "on" -> PanelCell.Look.ON
                    "ask" -> PanelCell.Look.ASK
                    "off" -> PanelCell.Look.OFF
                    else -> PanelCell.Look.PLAIN
                },
                kind = o.optString("a", "still"),
                on = if (o.has("t")) o.optBoolean("t") else null,
                icon = o.optInt("i"),
                tone = when (o.optString("z")) {
                    "good" -> PanelCell.Tone.GOOD
                    "warn" -> PanelCell.Tone.WARN
                    else -> PanelCell.Tone.CALM
                },
                bar = if (o.has("b")) o.optInt("b") / 1000f else null,
                quest = o.optLong("q"),
            )
        }

        /** 告訴主控台按了哪一格；附上名稱，頁面剛好變了就不會按錯 */
        fun tap(c: PanelCell, step: Int = 0): String =
            JSONObject().put("o", JSONArray(listOf(c.cols, c.col, c.row))).put("l", c.label).put("s", step).toString()

        fun openTab(page: Int): String = JSONObject().put("tab", page).toString()
        fun back(): String = JSONObject().put("back", true).toString()
        fun poll(hash: String): String = JSONObject().put("h", hash).toString()

        /** 請主控台照「自動顯示」的設定幫這支手機換頁；每一則都要帶 */
        fun follow(arg: String): String = JSONObject(arg).put("f", true).toString()

        /**
         * 每一格佔幾欄：S31 上佔兩欄以上的、直拿時的任務，手機上自己一整列；
         * 它前面那格如果沒排滿，就撐到右邊，不留空洞
         */
        fun spans(cells: List<PanelCell>, columns: Int): List<Int> {
            val out = MutableList(cells.size) { 1 }
            var at = 0
            cells.forEachIndexed { i, c ->
                val full = c.cols <= 3 && (c.span >= 2 || c.cols == 2 && columns == 2)
                if (full && at > 0) {
                    out[i - 1] += columns - at
                    at = 0
                }
                if (full) out[i] = columns else at = (at + 1) % columns
            }
            if (at > 0 && cells.last().cols <= 3) out[cells.lastIndex] += columns - at
            return out
        }
    }
}

/** 技能名稱（`names`）：剛按的、之前按的（舊的在前）、每一格叫什麼 */
data class SkillNames(val now: String, val history: List<Pair<String, Hit>>, val bySlot: Map<String, String>, val hit: Hit = Hit.PLAIN) {
    companion object {
        fun parse(o: JSONObject): SkillNames {
            val h = o.optJSONArray("h")
            val m = o.optJSONObject("m")
            return SkillNames(
                now = o.optString("now"),
                history = if (h == null) emptyList() else (0 until h.length()).map { h.optString(it) to Hit.at(o.optJSONArray("hh"), it) },
                bySlot = m?.keys()?.asSequence()?.associateWith { m.optString(it) } ?: emptyMap(),
                hit = Hit.of(o.optInt("nh")),
            )
        }
    }
}
