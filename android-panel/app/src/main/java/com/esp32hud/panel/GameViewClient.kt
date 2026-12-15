package com.esp32hud.panel

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** 一張遊戲畫面：圖片與它在電腦桌面上對應的範圍（抓點時換算座標用） */
data class ViewFrame(
    val bitmap: Bitmap,
    val srcLeft: Int,
    val srcTop: Int,
    val srcW: Int,
    val srcH: Int,
    val atMs: Long,
) {
    /** 圖片上的位置（0~1）→ 桌面座標 */
    fun toDesktop(fx: Float, fy: Float): Pair<Int, Int> {
        val x = srcLeft + (fx.coerceIn(0f, 0.9999f) * srcW).toInt()
        val y = srcTop + (fy.coerceIn(0f, 0.9999f) * srcH).toInt()
        return x to y
    }

    /** 桌面座標 → 圖片上的位置（0~1）；不在畫面內回傳 null */
    fun fromDesktop(x: Int, y: Int): Pair<Float, Float>? {
        if (x < srcLeft || y < srcTop || x >= srcLeft + srcW || y >= srcTop + srcH) return null
        return (x - srcLeft + 0.5f) / srcW to (y - srcTop + 0.5f) / srcH
    }

    /** 圖片在桌面座標 (x, y) 的顏色（放大圖是 1:1 像素，JPEG 會有少許誤差） */
    fun colorAt(x: Int, y: Int): Int? {
        val (fx, fy) = fromDesktop(x, y) ?: return null
        val px = (fx * bitmap.width).toInt().coerceIn(0, bitmap.width - 1)
        val py = (fy * bitmap.height).toInt().coerceIn(0, bitmap.height - 1)
        return bitmap.getPixel(px, py)
    }
}

/**
 * 收主控台串流的遊戲畫面（UDP 8891），格式見主控台 game_view.rs。
 * 只在畫面頁開著時執行；請求與續約由畫面頁送 `gview`。
 */
object GameViewClient {
    const val PORT = 8891
    private const val META = 20

    private val _full = MutableStateFlow<ViewFrame?>(null)
    val full: StateFlow<ViewFrame?> = _full.asStateFlow()
    private val _zoom = MutableStateFlow<ViewFrame?>(null)
    val zoom: StateFlow<ViewFrame?> = _zoom.asStateFlow()
    private val _error = MutableStateFlow("")
    val error: StateFlow<String> = _error.asStateFlow()

    @Volatile private var thread: Thread? = null
    @Volatile private var socket: DatagramSocket? = null
    private var users = 0

    @Synchronized
    fun acquire() {
        users++
        if (thread != null) return
        val t = Thread({ loop() }, "game-view")
        t.isDaemon = true
        thread = t
        t.start()
    }

    @Synchronized
    fun release() {
        users = (users - 1).coerceAtLeast(0)
        if (users > 0) return
        thread = null
        socket?.close()
        socket = null
    }

    fun clearZoom() {
        _zoom.value = null
    }

    /** 組裝中的一張畫面 */
    private class Pending(val frame: Int, val count: Int) {
        val parts = arrayOfNulls<ByteArray>(count)
        var got = 0
    }

    private fun loop() {
        val me = Thread.currentThread()
        val s = try {
            DatagramSocket(null).apply {
                reuseAddress = true
                soTimeout = 500
                receiveBufferSize = 1024 * 1024
                bind(InetSocketAddress(PORT))
            }
        } catch (e: Exception) {
            _error.value = "無法開啟 UDP $PORT：${e.message}"
            thread = null
            return
        }
        _error.value = ""
        socket = s
        val buf = ByteArray(2048)
        val pkt = DatagramPacket(buf, buf.size)
        val pending = HashMap<Int, Pending>() // 種類 → 組裝中的畫面
        try {
            while (thread === me) {
                try {
                    s.receive(pkt)
                } catch (_: SocketTimeoutException) {
                    continue
                }
                val peer = PanelRepository.state.value.peer
                if (peer.isNotEmpty() && pkt.address.hostAddress != peer) continue
                val n = pkt.length
                if (n <= 12 || buf[0] != 'G'.code.toByte() || buf[1] != 'V'.code.toByte() || buf[2] != 1.toByte()) continue
                val bb = ByteBuffer.wrap(buf, 0, n).order(ByteOrder.LITTLE_ENDIAN)
                val kind = buf[3].toInt()
                val frame = bb.getInt(4)
                val idx = bb.getShort(8).toInt() and 0xFFFF
                val count = bb.getShort(10).toInt() and 0xFFFF
                if (count == 0 || idx >= count || count > 2000) continue
                var p = pending[kind]
                // 新的一張來了：舊的沒收齊就放棄
                if (p == null || p.frame != frame || p.count != count) {
                    p = Pending(frame, count)
                    pending[kind] = p
                }
                if (p.parts[idx] == null) {
                    p.parts[idx] = buf.copyOfRange(12, n)
                    p.got++
                }
                if (p.got == p.count) {
                    pending.remove(kind)
                    decode(kind, p)
                }
            }
        } catch (e: Exception) {
            if (thread === me) _error.value = e.message ?: "畫面串流中斷"
        } finally {
            s.close()
            if (thread === me) thread = null
        }
    }

    private fun decode(kind: Int, p: Pending) {
        val total = p.parts.sumOf { it?.size ?: 0 }
        if (total <= META) return
        val data = ByteArray(total)
        var off = 0
        for (part in p.parts) {
            part ?: return
            System.arraycopy(part, 0, data, off, part.size)
            off += part.size
        }
        val bb = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
        val left = bb.getInt(0)
        val top = bb.getInt(4)
        val w = bb.getInt(8)
        val h = bb.getInt(12)
        val bmp = BitmapFactory.decodeByteArray(data, META, total - META) ?: return
        val f = ViewFrame(bmp, left, top, w, h, System.currentTimeMillis())
        if (kind == 2) _zoom.value = f else _full.value = f
    }
}
