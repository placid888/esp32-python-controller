package com.esp32hud.panel

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.SocketTimeoutException

/** 喚醒電腦：手機直接叫主按鍵器 ESP32 送 USB 喚醒（電腦睡著時主控台不會動） */
object EspWake {
    const val ESP_PORT = 8888

    /** 從主控台回報的位址取出 IPv4（可能帶埠號）；不是 IPv4 就回傳 null */
    fun hostOf(raw: String): String? {
        val ip = raw.trim().substringBefore(':')
        val parts = ip.split('.')
        if (parts.size != 4) return null
        if (parts.any { p -> p.toIntOrNull()?.let { it in 0..255 } != true }) return null
        if (ip == "0.0.0.0" || ip.startsWith("127.")) return null
        return ip
    }

    /** 走 USB 喚醒時的說明；走網路喚醒（S31 才有）回傳 null */
    private fun describeUsb(o: JSONObject): String? = when (o.optString("via")) {
        "wol", "" -> null
        "remote_wakeup" -> "已送出喚醒訊號，電腦應該會在幾秒內醒來"
        else -> "電腦本來就醒著（已輕推滑鼠）"
    }

    /** ESP32 回覆轉成給人看的文字 */
    fun describe(reply: String?): String {
        if (reply == null) return "ESP32 沒有回應：請確認手機和 ESP32 在同一個網路、ESP32 有電"
        val o = runCatching { JSONObject(reply) }.getOrNull() ?: return "ESP32 回覆看不懂：$reply"
        if (o.optString("status") == "ok") {
            return describeUsb(o) ?: "已送網路喚醒封包，電腦若是關機約 10–30 秒會開機"
        }
        return when (o.optString("msg")) {
            "wake_not_allowed" -> "電腦沒開放 ESP32 喚醒：到裝置管理員把 ESP32 鍵盤的「允許此裝置喚醒電腦」打勾"
            "usb_not_mounted" -> "ESP32 沒接上電腦，或電腦已經關機（關機叫不醒，請用睡眠）"
            "", "unknown_action" -> "ESP32 不認得喚醒指令，請更新 ESP32 韌體"
            else -> "喚醒失敗：${o.optString("msg")}"
        }
    }

    /** S31 開機板回覆轉成文字（筆電關機時用網路喚醒開機） */
    fun describeWol(reply: String?): String {
        if (reply == null) return "開機板沒有回應：請確認它有電、已連上 Wi-Fi"
        val o = runCatching { JSONObject(reply) }.getOrNull() ?: return "開機板回覆看不懂：$reply"
        if (o.optString("status") == "ok") {
            describeUsb(o)?.let { return it }
            val mac = o.optString("mac")
            return "已送開機封包${if (mac.isNotBlank()) "（$mac）" else ""}，筆電若是關機約 10–30 秒會開機"
        }
        return when (o.optString("msg")) {
            "no_target_mac" -> "開機板還不知道筆電網卡：筆電開著接上基座時，開機板會自動記住"
            "eth_no_link" -> "開機板的網路線沒接到基座，或基座沒插電"
            "eth_send_failed" -> "開機板送封包失敗，請重開開機板"
            "", "unknown_action" -> "開機板韌體不認得喚醒指令"
            else -> "開機失敗：${o.optString("msg")}"
        }
    }

    /** 兩塊板子同時叫：主按鍵器負責睡眠喚醒、開機板負責關機開機；有設定的才送 */
    suspend fun wakeAll(espHost: String, wakerHost: String): String = coroutineScope {
        val usb = if (espHost.isNotBlank()) async { describe(wake(espHost)) } else null
        val wol = if (wakerHost.isNotBlank()) async { describeWol(wake(wakerHost)) } else null
        val a = usb?.await()
        val b = wol?.await()
        when {
            a != null && b != null -> "睡眠喚醒：$a\n關機開機：$b"
            else -> a ?: b ?: "還沒設定任何板子的位址"
        }
    }

    /** 送出喚醒並等回覆（重試 3 次）；回傳 ESP32 的原始回覆，沒回應則 null */
    suspend fun wake(host: String): String? = withContext(Dispatchers.IO) {
        val addr = runCatching { InetAddress.getByName(host) }.getOrNull() ?: return@withContext null
        val payload = """{"action":"wake"}""".toByteArray()
        DatagramSocket().use { sock ->
            sock.soTimeout = 1_200
            repeat(3) {
                sock.send(DatagramPacket(payload, payload.size, addr, ESP_PORT))
                val buf = ByteArray(512)
                val pkt = DatagramPacket(buf, buf.size)
                try {
                    while (true) {
                        sock.receive(pkt)
                        val text = String(pkt.data, 0, pkt.length, Charsets.UTF_8)
                        if (text.contains("\"wake\"") || text.contains("unknown") || text.contains("error")) {
                            return@withContext text
                        }
                    }
                } catch (_: SocketTimeoutException) {
                }
            }
        }
        null
    }
}
