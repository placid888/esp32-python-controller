package com.esp32hud.panel

import android.content.Context
import androidx.core.content.edit
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import kotlin.random.Random

/** 手機端偏好設定 */
data class Prefs(
    val pair: String,
    val keepScreenOn: Boolean = true,
    val voice: Boolean = true,
    val vibrate: Boolean = true,
    /** 使用者自選的資訊格代碼（依序）；空白代表沿用主控台為 CYD 選的 */
    val tileIds: List<String> = emptyList(),
)

class PrefsStore(context: Context) {
    private val sp = context.getSharedPreferences("panel", Context.MODE_PRIVATE)

    fun load(): Prefs {
        var pair = sp.getString("pair", "") ?: ""
        if (!isValidPair(pair)) {
            pair = newPair()
            sp.edit { putString("pair", pair) }
        }
        return Prefs(
            pair = pair,
            keepScreenOn = sp.getBoolean("keep_on", true),
            voice = sp.getBoolean("voice", true),
            vibrate = sp.getBoolean("vibrate", true),
            tileIds = (sp.getString("tiles", "") ?: "").split(',').filter { it.isNotBlank() },
        )
    }

    fun save(p: Prefs) {
        sp.edit {
            putString("pair", p.pair)
            putBoolean("keep_on", p.keepScreenOn)
            putBoolean("voice", p.voice)
            putBoolean("vibrate", p.vibrate)
            putString("tiles", p.tileIds.joinToString(","))
        }
    }

    companion object {
        fun isValidPair(p: String) = p.length == 6 && p.all { it.isDigit() }
        fun newPair(): String = Random.nextInt(0, 1_000_000).toString().padStart(6, '0')
    }
}

/** 戰報歷史：存在 App 私有目錄，最多 200 場 */
class HistoryStore(context: Context) {
    private val file = File(context.filesDir, "reports.json")

    fun load(): List<Report> = try {
        if (!file.exists()) emptyList() else decode(JSONArray(file.readText()))
    } catch (_: Exception) {
        emptyList()
    }

    fun save(list: List<Report>) {
        try {
            val tmp = File(file.parentFile, "reports.json.tmp")
            tmp.writeText(encode(list.takeLast(MAX)).toString())
            tmp.renameTo(file)
        } catch (_: Exception) {
        }
    }

    companion object {
        const val MAX = 200

        fun encode(list: List<Report>): JSONArray {
            val arr = JSONArray()
            for (r in list) {
                val spells = JSONArray()
                r.spells.forEach { spells.put(JSONArray().put(it.name).put(it.damage).put(it.casts)) }
                arr.put(
                    JSONObject()
                        .put("at", r.atMs).put("dps", r.dps).put("total", r.total).put("crit", r.critPct)
                        .put("dodge", r.dodge).put("parry", r.parry).put("block", r.block)
                        .put("intr", r.interrupts).put("miss", r.misses).put("full", r.full)
                        .put("slots", JSONArray(r.slots)).put("spells", spells)
                )
            }
            return arr
        }

        fun decode(arr: JSONArray): List<Report> = (0 until arr.length()).mapNotNull { i ->
            val o = arr.optJSONObject(i) ?: return@mapNotNull null
            val sp = o.optJSONArray("spells") ?: JSONArray()
            val sl = o.optJSONArray("slots") ?: JSONArray()
            Report(
                atMs = o.optLong("at"),
                dps = o.optDouble("dps", 0.0),
                total = o.optDouble("total", 0.0),
                critPct = o.optDouble("crit", 0.0),
                dodge = o.optInt("dodge"),
                parry = o.optInt("parry"),
                block = o.optInt("block"),
                interrupts = o.optInt("intr"),
                misses = o.optInt("miss"),
                full = o.optBoolean("full"),
                slots = (0 until sl.length()).map { sl.optString(it) },
                spells = (0 until sp.length()).mapNotNull { j ->
                    val a = sp.optJSONArray(j) ?: return@mapNotNull null
                    Spell(a.optString(0), a.optDouble(1, 0.0), a.optInt(2))
                },
            )
        }
    }
}
