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
 * 只在畫面頁開著時執行；請求與續約由畫面頁送 `gview`（全畫面參數用 [fullArg]）。
 *
 * 全畫面有兩種：種類 1 是 JPEG 圖片；種類 3 是 H.264 影片（App 2.8 起），由 [VideoDecoder] 解成圖片，
 * 掉包或順序斷掉時丟到下一個關鍵格為止，並送 `gview:5` 請主控台立刻補關鍵格。
 * 解碼器開不起來時自動改回圖片模式。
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

    private val _videoInfo = MutableStateFlow("")
    /** 影片模式的即時狀態（每秒格數、流量） */
    val videoInfo: StateFlow<String> = _videoInfo.asStateFlow()

    /** 這次開 App 以來影片解碼失敗過：改回圖片模式 */
    @Volatile var videoFailed = false
        private set

    @Volatile private var thread: Thread? = null
    private var decoder: VideoDecoder? = null
    private var lastSeq = -1
    private var needKey = true
    private var lastKeyAsk = 0L
    private var winStart = 0L
    private var winFrames = 0
    private var winBytes = 0L
    private var lastPath = ""

    /** 全畫面請求參數：影片 `4,fps,kbps`，或圖片 `1` */
    fun fullArg(): String {
        val q = PanelRepository.prefs.value.viewQuality
        return if (q == 0 || videoFailed) "1" else videoArg(q)
    }

    /** 各畫質的每秒格數與位元率 */
    fun videoArg(q: Int): String = when (q) {
        1 -> "4,12,700"
        3 -> "4,30,2500"
        4 -> "4,30,5000,1280"
        5 -> "4,30,10000,1920"
        else -> "4,20,1500"
    }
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
        closeDecoder()
    }

    @Synchronized
    private fun closeDecoder() {
        decoder?.close()
        decoder = null
        needKey = true
        lastSeq = -1
        _videoInfo.value = ""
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
        closeDecoder()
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
                    if (kind == 3) video(p) else decode(kind, p)
                }
            }
        } catch (e: Exception) {
            if (thread === me) _error.value = e.message ?: "畫面串流中斷"
        } finally {
            s.close()
            if (thread === me) thread = null
        }
    }

    private fun join(p: Pending): ByteArray? {
        val total = p.parts.sumOf { it?.size ?: 0 }
        if (total <= META) return null
        val data = ByteArray(total)
        var off = 0
        for (part in p.parts) {
            part ?: return null
            System.arraycopy(part, 0, data, off, part.size)
            off += part.size
        }
        return data
    }

    /** 一格影片：檢查順序、必要時等關鍵格，再送進解碼器 */
    private fun video(p: Pending) {
        val data = join(p) ?: return
        if (data.size <= META + 1) return
        val bb = ByteBuffer.wrap(data).order(ByteOrder.LITTLE_ENDIAN)
        val left = bb.getInt(0)
        val top = bb.getInt(4)
        val sw = bb.getInt(8)
        val sh = bb.getInt(12)
        val w = bb.getShort(16).toInt() and 0xFFFF
        val h = bb.getShort(18).toInt() and 0xFFFF
        val flags = data[META].toInt()
        val key = (flags and 1) == 1
        lastPath = (if ((flags and 2) != 0) "內顯編碼" else "CPU 編碼") + " · " + (if ((flags and 8) != 0) "視窗擷取" else if ((flags and 4) != 0) "DXGI 截圖" else "GDI 截圖")
        val seq = p.frame
        val gap = lastSeq != -1 && seq != lastSeq + 1
        lastSeq = seq
        if (gap) needKey = true
        val now = System.currentTimeMillis()
        if (needKey && !key) {
            if (now - lastKeyAsk > 400) {
                lastKeyAsk = now
                PanelRepository.quietRemote("gview", "5")
            }
            return
        }
        var dec = decoder
        if (dec == null || dec.width != w || dec.height != h) {
            dec?.close()
            dec = try {
                VideoDecoder(w, h, { bmp ->
                    _full.value = ViewFrame(bmp, left, top, sw, sh, System.currentTimeMillis())
                }, { msg -> failVideo("影片解碼失敗，改用圖片：$msg") })
            } catch (e: Exception) {
                failVideo("這支手機無法解影片，改用圖片：${e.message}")
                return
            }
            decoder = dec
            if (!key) {
                needKey = true
                return
            }
        }
        needKey = false
        if (!dec.feed(data, META + 1, data.size - META - 1, seq.toLong() * 1000)) needKey = true
        winFrames++
        winBytes += data.size
        if (winStart == 0L) winStart = now
        if (now - winStart >= 2000) {
            val secs = (now - winStart) / 1000f
            val fps = (winFrames / secs).toInt()
            val kbps = (winBytes * 8 / secs / 1000).toInt()
            val shown = (dec.takeShown() / secs).toInt()
            // 手機解碼跟不上時才多寫一段，方便判斷瓶頸在哪一邊
            val slow = if (shown < fps - 3) "（手機顯示 $shown）" else ""
            _videoInfo.value = "影片 每秒 $fps 格$slow · ${if (kbps >= 1000) "%.1f Mbps".format(kbps / 1000f) else "$kbps kbps"} · $lastPath"
            winStart = now
            winFrames = 0
            winBytes = 0
        }
    }

    private fun failVideo(msg: String) {
        videoFailed = true
        _videoInfo.value = msg
        PanelRepository.quietRemote("gview", "1")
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
