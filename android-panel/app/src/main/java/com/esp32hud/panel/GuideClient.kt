package com.esp32hud.panel

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.NetworkInterface
import java.net.URL
import java.net.URLEncoder

data class GuidePage(val id: Long, val title: String, val bytes: Int)

data class GuideBoard(val max: Int, val pages: List<GuidePage>) {
    val free get() = (max - pages.size).coerceAtLeast(0)
}

/** 訊息可以直接給人看 */
class GuideException(message: String, val badCode: Boolean = false) : Exception(message)

/** 跟 S31 收發攻略頁 */
object GuideClient {
    fun parse(text: String): GuideBoard {
        val o = JSONObject(text)
        val a = o.getJSONArray("pages")
        return GuideBoard(
            max = o.optInt("max", GuideLayout.MAX_PAGES),
            pages = (0 until a.length()).map { i ->
                val p = a.getJSONObject(i)
                GuidePage(p.getLong("id"), p.optString("title"), p.optInt("bytes"))
            },
        )
    }

    fun describe(status: Int, body: String): GuideException {
        val msg = runCatching { JSONObject(body).optString("msg") }.getOrDefault("")
        return when {
            status == 403 -> GuideException("配對碼不對，請看板子畫面上的 6 位數字", badCode = true)
            status == 507 -> GuideException("板子存滿了，請先刪掉幾頁")
            status == 413 -> GuideException("這一頁檔案太大，板子收不下")
            status == 404 && msg == "not_found" -> GuideException("這一頁已經不在板子上了")
            status == 404 -> GuideException("板子韌體還沒有攻略功能，請先更新 S31 韌體")
            msg == "bad_image" -> GuideException("板子看不懂這張圖")
            msg == "flash_failed" -> GuideException("板子存檔失敗，請再試一次")
            else -> GuideException("板子回覆錯誤（$status）")
        }
    }

    suspend fun list(host: String, code: String): GuideBoard {
        val text = call(host, code, "GET", "/guide")
        return runCatching { parse(text) }.getOrElse { throw GuideException("板子的回覆看不懂，請確認 IP 是 S31") }
    }

    suspend fun upload(host: String, code: String, title: String, jpeg: ByteArray, show: Boolean) {
        call(host, code, "POST", if (show) "/guide?show=1" else "/guide", jpeg, title)
    }

    /** id 為 null 就全部刪除 */
    suspend fun delete(host: String, code: String, id: Long?) {
        call(host, code, "POST", "/guide/delete?id=${id ?: "all"}", ByteArray(0))
    }

    private suspend fun call(
        host: String,
        code: String,
        method: String,
        path: String,
        body: ByteArray? = null,
        title: String? = null,
    ): String = withContext(Dispatchers.IO) {
        val c = URL("http://$host$path").openConnection() as HttpURLConnection
        try {
            c.requestMethod = method
            c.connectTimeout = 4_000
            c.readTimeout = 20_000
            c.useCaches = false
            c.setRequestProperty("X-Code", code)
            if (title != null) c.setRequestProperty("X-Title", URLEncoder.encode(title, "UTF-8").replace("+", "%20"))
            if (body != null) {
                c.doOutput = true
                c.setRequestProperty("Content-Type", "image/jpeg")
                // 固定長度：失敗時不會自己偷偷重送，避免同一頁存兩次
                c.setFixedLengthStreamingMode(body.size)
                c.outputStream.use { it.write(body) }
            }
            val status = c.responseCode
            val text = (if (status < 400) c.inputStream else c.errorStream)?.use { it.readBytes().decodeToString() } ?: ""
            if (status != 200) throw describe(status, text)
            text
        } catch (_: IOException) {
            throw GuideException("連不到板子（$host）：請確認它有電，手機和它在同一個 Wi-Fi")
        } finally {
            c.disconnect()
        }
    }

    /** 在區網廣播找 S31，回傳它的 IP */
    suspend fun find(): String? = withContext(Dispatchers.IO) {
        val targets = mutableSetOf<InetAddress>(InetAddress.getByName("255.255.255.255"))
        runCatching {
            for (n in NetworkInterface.getNetworkInterfaces()) {
                if (n.isUp && !n.isLoopback) targets += n.interfaceAddresses.mapNotNull { it.broadcast }
            }
        }
        val ping = """{"action":"ping"}""".toByteArray()
        runCatching {
            DatagramSocket().use { s ->
                s.broadcast = true
                s.soTimeout = 300
                val end = System.nanoTime() + 3_000_000_000
                var next = System.nanoTime()
                while (System.nanoTime() < end) {
                    if (System.nanoTime() >= next) {
                        for (t in targets) runCatching { s.send(DatagramPacket(ping, ping.size, t, EspWake.ESP_PORT)) }
                        next += 1_000_000_000
                    }
                    val p = DatagramPacket(ByteArray(1024), 1024)
                    if (runCatching { s.receive(p) }.isFailure) continue
                    val o = runCatching { JSONObject(String(p.data, 0, p.length)) }.getOrNull()
                    if (o?.optString("dev") == "s31-waker") return@use p.address.hostAddress
                }
                null
            }
        }.getOrNull()
    }

    /** 板子現在是不是遊戲模式；問不到就回傳 null */
    suspend fun inGameMode(host: String): Boolean? = withContext(Dispatchers.IO) {
        runCatching {
            DatagramSocket().use { s ->
                s.soTimeout = 1_000
                val q = """{"action":"mode"}""".toByteArray()
                s.send(DatagramPacket(q, q.size, InetAddress.getByName(host), EspWake.ESP_PORT))
                val p = DatagramPacket(ByteArray(1024), 1024)
                s.receive(p)
                JSONObject(String(p.data, 0, p.length)).getString("mode") == "game"
            }
        }.getOrNull()
    }
}
