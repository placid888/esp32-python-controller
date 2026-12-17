package com.esp32hud.panel

import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.hypot

/**
 * 全螢幕虛擬搖桿的資料與換算（不含畫面，方便單元測試）。
 *
 * 送給主控台的格式見主控台 gamepad.rs：`序號|按住的鍵|右鍵|dx|dy`。
 */

/** 自訂按鍵：位置是畫面寬高的比例（0~1，按鍵中心），key 是單一字元（`_` 代表空白鍵） */
data class PadButton(val id: Int, val label: String, val key: Char, val x: Float, val y: Float)

object Gamepad {
    /** 預設按鍵：跳躍、互動（採礦／採草）、快捷鍵 1~3 */
    val DEFAULT_BUTTONS = listOf(
        PadButton(1, "跳", '_', 0.80f, 0.42f),
        PadButton(2, "F", 'f', 0.70f, 0.30f),
        PadButton(3, "1", '1', 0.62f, 0.86f),
        PadButton(4, "2", '2', 0.62f, 0.68f),
        PadButton(5, "3", '3', 0.70f, 0.52f),
    )

    /** 允許的按鍵字元：英文小寫、數字、`_`（空白鍵） */
    fun normalizeKey(input: String): Char? {
        val t = input.trim().lowercase()
        if (t == "空白" || t == "space" || t == "_" || (input.isNotEmpty() && input.isBlank())) return '_'
        if (t.length != 1) return null
        val c = t[0]
        return if (c in 'a'..'z' || c in '0'..'9') c else null
    }

    fun keyLabel(c: Char): String = if (c == '_') "空白鍵" else c.uppercaseChar().toString()

    fun encodeButtons(list: List<PadButton>): String = JSONArray().apply {
        list.forEach {
            put(JSONObject().put("i", it.id).put("l", it.label).put("k", it.key.toString()).put("x", it.x.toDouble()).put("y", it.y.toDouble()))
        }
    }.toString()

    fun decodeButtons(raw: String?): List<PadButton> {
        if (raw.isNullOrBlank()) return DEFAULT_BUTTONS
        return try {
            val a = JSONArray(raw)
            (0 until a.length()).mapNotNull { i ->
                val o = a.getJSONObject(i)
                val k = normalizeKey(o.optString("k")) ?: return@mapNotNull null
                PadButton(
                    o.optInt("i", i + 1),
                    o.optString("l").take(6).ifBlank { keyLabel(k) },
                    k,
                    o.optDouble("x", 0.5).toFloat().coerceIn(0f, 1f),
                    o.optDouble("y", 0.5).toFloat().coerceIn(0f, 1f),
                )
            }
        } catch (_: Exception) {
            DEFAULT_BUTTONS
        }
    }

    /**
     * 十字鍵：手指相對中心的位置（-1~1）→ 按住的鍵。上下 W/S、左右 Q/E（平移），斜向同時按兩個。
     * 中心 25% 以內不動作。
     */
    fun dpadKeys(fx: Float, fy: Float): Set<Char> {
        if (hypot(fx, fy) < 0.25f) return emptySet()
        // 角度切成 8 份，每份 45°
        val deg = Math.toDegrees(atan2(-fy.toDouble(), fx.toDouble())).let { if (it < 0) it + 360 else it }
        val sector = ((deg + 22.5) / 45.0).toInt() % 8
        return when (sector) {
            0 -> setOf('e')
            1 -> setOf('w', 'e')
            2 -> setOf('w')
            3 -> setOf('w', 'q')
            4 -> setOf('q')
            5 -> setOf('s', 'q')
            6 -> setOf('s')
            else -> setOf('s', 'e')
        }
    }

    /**
     * 類比搖桿偏移（-1~1）→ 這一次（約 33 ms）滑鼠要移多少。平方曲線：小幅度精細、推到底快轉。
     * sens 1~100，推到底時每次移 sens 像素。
     */
    fun stickSpeed(v: Float, sens: Int): Float {
        val c = v.coerceIn(-1f, 1f)
        if (abs(c) < 0.08f) return 0f
        return c * abs(c) * sens.coerceIn(1, 100)
    }

    /**
     * 移動搖桿（-1~1，上為負）→ 按住的鍵與轉向量（-1~1）。像開車：
     * 往前推＝W 往前跑，同時左右偏多少就轉多少（主控台按住右鍵平滑橫移滑鼠）；
     * 正左／正右＝原地轉向；往後拉＝S 後退（轉向減半）。
     */
    fun steer(fx: Float, fy: Float): Pair<Set<Char>, Float> {
        val x = fx.coerceIn(-1f, 1f)
        val y = fy.coerceIn(-1f, 1f)
        if (hypot(x, y) < 0.2f) return emptySet<Char>() to 0f
        val turn = if (abs(x) < 0.12f) 0f else x
        return when {
            y < -0.25f -> setOf('w') to turn
            y > 0.5f && abs(x) < 0.7f -> setOf('s') to turn * 0.5f
            else -> emptySet<Char>() to x
        }
    }

    /** 搖桿（-1~1，往下為正）→ 手把數值（-100~100，往上為正），含小死區 */
    fun xpadAxis(v: Float, up: Boolean = false): Int {
        val c = v.coerceIn(-1f, 1f)
        if (abs(c) < 0.06f) return 0
        val r = (c * 100).toInt()
        return if (up) -r else r
    }

    /** 「一推就快跑」：離開中心（15%）就當成推到底，方向不變 */
    fun fullPush(x: Float, y: Float): Pair<Float, Float> {
        val d = hypot(x, y)
        return if (d < 0.15f) 0f to 0f else x / d to y / d
    }

    /** 組成送給主控台的一筆狀態；xpad＝手把模式的 lx, ly, rx, ry */
    fun encodeState(seq: Int, keys: Set<Char>, rmb: Boolean, dx: Int, dy: Int, xpad: IntArray? = null): String =
        "$seq|${keys.sorted().joinToString("")}|${if (rmb) 1 else 0}|$dx|$dy" +
            (xpad?.let { "|" + it.joinToString(",") } ?: "")
}
