package com.esp32hud.panel

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Locale

/** 板子現在的程式；pending＝剛更新完，還在確認能不能正常連線 */
data class BoardFirmware(val version: String, val built: String, val slot: String, val pending: Boolean, val maxBytes: Int)

/** 選好的更新檔 */
class FirmwareFile(val version: String, val built: String, val bytes: ByteArray)

class FirmwareException(message: String) : Exception(message)

/** S31 韌體更新（板子端見 esp32-s31-waker/main/ota.h） */
object FirmwareClient {
    private const val PROJECT = "esp32_s31_waker"
    private const val APP_DESC_AT = 32
    private const val APP_DESC_MAGIC = 0xABCD5432.toInt()
    private const val CHUNK = 16 * 1024

    /** 先在手機上確認選對檔案；晶片型號與內容完整與否由板子檢查 */
    fun inspect(b: ByteArray): FirmwareFile {
        val ok = b.size > APP_DESC_AT + 256 && b[0] == 0xE9.toByte() &&
            ByteBuffer.wrap(b).order(ByteOrder.LITTLE_ENDIAN).getInt(APP_DESC_AT) == APP_DESC_MAGIC
        if (!ok) throw FirmwareException("這不是韌體檔。請選檔名結尾是 .bin 的 S31 更新檔")
        fun text(at: Int, max: Int) = String(b, APP_DESC_AT + at, max, Charsets.UTF_8).substringBefore('\u0000')
        if (text(48, 32) != PROJECT) throw FirmwareException("這是別塊板子的韌體，不是 S31 的")
        return FirmwareFile(version = text(16, 32), built = "${text(96, 16)} ${text(80, 16)}", bytes = b)
    }

    fun parse(text: String): BoardFirmware {
        val o = JSONObject(text)
        return BoardFirmware(o.getString("version"), o.optString("built"), o.getString("slot"), o.optBoolean("pending"), o.optInt("max_bytes"))
    }

    fun describe(status: Int, body: String): String {
        val msg = runCatching { JSONObject(body).optString("msg") }.getOrDefault("")
        return when {
            status == 403 -> "配對碼不對，請看 S31 主頁上的 6 位數字"
            status == 404 || status == 405 -> "板子的韌體太舊，不能用手機更新，請用電腦更新一次"
            status == 413 -> "檔案太大，板子放不下"
            msg == "verifying" -> "板子剛更新完，還在確認，請等一分鐘再試"
            msg == "wrong_chip" || msg == "wrong_project" -> "這不是 S31 的韌體，板子沒有更新"
            msg == "not_firmware" || msg == "bad_image" -> "檔案壞了，板子沒有更新。請重新下載再試"
            msg == "flash_failed" || msg == "no_slot" -> "板子寫入失敗，還是用原本的版本。請再試一次"
            else -> "板子回覆錯誤（$status）"
        }
    }

    suspend fun info(host: String, code: String, timeoutMs: Int = 6_000): BoardFirmware = withContext(Dispatchers.IO) {
        val c = open(host, code, timeoutMs)
        try {
            val (status, text) = c.reply()
            if (status != 200) throw FirmwareException(describe(status, text))
            runCatching { parse(text) }.getOrElse { throw FirmwareException("板子的回覆看不懂，請確認 IP 是 S31") }
        } catch (_: IOException) {
            throw FirmwareException("連不到 S31（$host）：請確認它有電，手機和它在同一個 Wi-Fi")
        } finally {
            c.disconnect()
        }
    }

    /**
     * 送出更新檔，板子寫完才回來。progress 是送出的比例。
     * 全部送完後才斷線時不當成失敗：板子可能已經寫好在重開，由呼叫的人看版本確認
     */
    suspend fun upload(host: String, code: String, data: ByteArray, progress: (Float) -> Unit) = withContext(Dispatchers.IO) {
        val c = open(host, code, 90_000)
        var sent = 0
        try {
            c.requestMethod = "POST"
            c.doOutput = true
            c.setRequestProperty("Content-Type", "application/octet-stream")
            c.setFixedLengthStreamingMode(data.size)
            c.outputStream.use { o ->
                while (sent < data.size) {
                    ensureActive()
                    val n = minOf(CHUNK, data.size - sent)
                    o.write(data, sent, n)
                    sent += n
                    progress(sent.toFloat() / data.size)
                }
            }
            val (status, text) = c.reply()
            if (status != 200) throw FirmwareException(describe(status, text))
        } catch (_: IOException) {
            if (sent < data.size) throw FirmwareException("傳到一半斷線了，板子還是用原本的版本。請靠近路由器再試一次")
        } finally {
            c.disconnect()
        }
    }

    private fun open(host: String, code: String, timeoutMs: Int) = (URL("http://$host/update").openConnection() as HttpURLConnection).apply {
        connectTimeout = 4_000
        readTimeout = timeoutMs
        useCaches = false
        setRequestProperty("X-Code", code)
        setRequestProperty("Connection", "close")
    }

    private fun HttpURLConnection.reply(): Pair<Int, String> {
        val status = responseCode
        return status to ((if (status < 400) inputStream else errorStream)?.use { it.readBytes().decodeToString() } ?: "")
    }

    fun mb(bytes: Int): String = String.format(Locale.ROOT, "%.1f MB", bytes / 1_048_576f)
}
