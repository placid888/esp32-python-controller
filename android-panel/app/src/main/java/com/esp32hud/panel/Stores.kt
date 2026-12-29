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
    /** 控制台和 S31 一樣自己換頁 */
    val panelFollow: Boolean = true,
    /** 使用者自選的資訊格代碼（依序）；空白代表沿用主控台為 CYD 選的 */
    val tileIds: List<String> = emptyList(),
    /** 音效總開關與音量（0~100） */
    val sfx: Boolean = true,
    val sfxVolume: Int = 80,
    /** 使用者改過的事件開關；沒改過的用事件預設值 */
    val sfxOverrides: Map<String, Boolean> = emptyMap(),
    /** 事件 id → App 私有目錄裡的自選音檔名 */
    val sfxCustom: Map<String, String> = emptyMap(),
    /** 遊戲警示：總開關、是否唸出內容 */
    val gameAlerts: Boolean = true,
    val gameAlertSpeak: Boolean = true,
    /** 收聽遊戲聲音：開關、品質（1 標準 2 高）、音量 0~100 */
    val gameAudio: Boolean = false,
    val gameAudioQuality: Int = 1,
    val gameAudioVolume: Int = 90,
    /** 遊戲聲音放大倍數 1／2／4 */
    val gameAudioBoost: Int = 1,
    /** 遊戲畫面傳送方式：0 圖片（舊方式）、1 影片省流量、2 影片一般、3 影片流暢 */
    val viewQuality: Int = 2,
    /** 全螢幕虛擬搖桿：是否顯示十字鍵與類比搖桿、鏡頭靈敏度 1~100、自訂按鍵（JSON，空字串用預設） */
    val padSticks: Boolean = true,
    val padSens: Int = 30,
    /** 左手移動方式：0＝轉向（邊跑邊轉）、1＝平移（W/S＋Q/E，用鏡頭搖桿轉身）、2＝手把（ESP32 模擬 Xbox 手把，需新韌體）、3＝十字鍵；轉向速度 1~100 */
    val padMove: Int = 0,
    val padTurn: Int = 35,
    /** 手把模式：true＝左搖桿一推就全速跑，false＝推越多越快（輕推慢走） */
    val padRun: Boolean = false,
    /** 「配合手機」的魔獸 3D 解析度百分比（30~100，預設 50） */
    val wowScale: Int = 50,
    val padButtons: String = "",
    /** 主按鍵器 ESP32 的 IP（從主控台學來，喚醒電腦時手機直接送給它） */
    val espHost: String = "",
    /** S31 開機板（網孔接基座，送網路喚醒封包）的 IP */
    val wakerHost: String = "",
    /** S31 主畫面上的 6 位數配對碼（傳攻略用） */
    val guideCode: String = "",
    /** 任務攻略、升級路線、技能教學存在手機裡 */
    val offlineQuests: Boolean = false,
    /** 在手機上自己選的升級路線，見 [RoutePick] */
    val routePick: String = "",
) {
    fun sfxEnabled(e: SfxEvent): Boolean = sfxOverrides[e.id] ?: e.defaultOn
}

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
            panelFollow = sp.getBoolean("panel_follow", true),
            tileIds = (sp.getString("tiles", "") ?: "").split(',').filter { it.isNotBlank() },
            sfx = sp.getBoolean("sfx", true),
            sfxVolume = sp.getInt("sfx_vol", 80),
            sfxOverrides = decodeMap(sp.getString("sfx_on", "")).mapValues { it.value == "1" },
            sfxCustom = decodeMap(sp.getString("sfx_custom", "")),
            gameAlerts = sp.getBoolean("ga_on", true),
            gameAlertSpeak = sp.getBoolean("ga_speak", true),
            gameAudio = sp.getBoolean("gs_on", false),
            gameAudioQuality = sp.getInt("gs_q", 1).coerceIn(1, 2),
            gameAudioVolume = sp.getInt("gs_vol", 90),
            gameAudioBoost = sp.getInt("gs_boost", 1).coerceIn(1, 4),
            viewQuality = sp.getInt("gv_q", 2).coerceIn(0, 5),
            padSticks = sp.getBoolean("pad_sticks", true),
            padSens = sp.getInt("pad_sens", 30).coerceIn(1, 100),
            padMove = sp.getInt("pad_move", 0).coerceIn(0, 3),
            padTurn = sp.getInt("pad_turn", 35).coerceIn(1, 100),
            padRun = sp.getBoolean("pad_run", false),
            wowScale = sp.getInt("wow_scale", 50).coerceIn(30, 100),
            padButtons = sp.getString("pad_buttons", "") ?: "",
            espHost = sp.getString("esp_host", "") ?: "",
            wakerHost = sp.getString("waker_host", "") ?: "",
            guideCode = sp.getString("guide_code", "") ?: "",
            offlineQuests = sp.getBoolean("offline_quests", false),
            routePick = sp.getString("route_pick", "") ?: "",
        )
    }

    fun save(p: Prefs) {
        sp.edit {
            putString("pair", p.pair)
            putBoolean("keep_on", p.keepScreenOn)
            putBoolean("voice", p.voice)
            putBoolean("vibrate", p.vibrate)
            putBoolean("panel_follow", p.panelFollow)
            putString("tiles", p.tileIds.joinToString(","))
            putBoolean("sfx", p.sfx)
            putInt("sfx_vol", p.sfxVolume)
            putString("sfx_on", encodeMap(p.sfxOverrides.mapValues { if (it.value) "1" else "0" }))
            putString("sfx_custom", encodeMap(p.sfxCustom))
            putBoolean("ga_on", p.gameAlerts)
            putBoolean("ga_speak", p.gameAlertSpeak)
            putBoolean("gs_on", p.gameAudio)
            putInt("gs_q", p.gameAudioQuality)
            putInt("gs_vol", p.gameAudioVolume)
            putInt("gs_boost", p.gameAudioBoost)
            putInt("gv_q", p.viewQuality)
            putBoolean("pad_sticks", p.padSticks)
            putInt("pad_sens", p.padSens)
            putInt("pad_move", p.padMove)
            putInt("pad_turn", p.padTurn)
            putBoolean("pad_run", p.padRun)
            putInt("wow_scale", p.wowScale)
            putString("pad_buttons", p.padButtons)
            putString("esp_host", p.espHost)
            putString("waker_host", p.wakerHost)
            putString("guide_code", p.guideCode)
            putBoolean("offline_quests", p.offlineQuests)
            putString("route_pick", p.routePick)
        }
    }

    companion object {
        fun isValidPair(p: String) = p.length == 6 && p.all { it.isDigit() }
        fun newPair(): String = Random.nextInt(0, 1_000_000).toString().padStart(6, '0')

        /** 「鍵=值|鍵=值」；鍵與值都是 App 自己產生的 id 與檔名，不含分隔符號 */
        fun encodeMap(m: Map<String, String>): String =
            m.entries.joinToString("|") { "${it.key}=${it.value}" }

        fun decodeMap(s: String?): Map<String, String> =
            (s ?: "").split('|').mapNotNull { part ->
                val i = part.indexOf('=')
                if (i <= 0) null else part.substring(0, i) to part.substring(i + 1)
            }.toMap()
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
