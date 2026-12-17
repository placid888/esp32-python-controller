package com.esp32hud.panel

import android.os.SystemClock
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.random.Random

/**
 * 手機 ↔ 主控台連線速度測試（主控台 net_test.rs）：量來回延遲，再請主控台依序用 1、3、6、12、25 Mbps
 * 各送 0.5 秒，看哪一段開始掉封包，推算串流畫面適合的傳送方式。一次約用 3 MB 流量。
 */
object NetSpeedTest {
    const val PORT = 8892
    val STEPS_MBPS = intArrayOf(1, 3, 6, 12, 25)
    private const val PACKET = 1200
    private const val STEP_MS = 500

    sealed interface State {
        data object Idle : State
        data class Running(val phase: String, val progress: Float) : State
        data class Done(val result: Result) : State
        data class Failed(val message: String) : State
    }

    /** pingMs：來回延遲中位數；okMbps：掉包 5% 以內的最高速度（0 表示連 1 Mbps 都不穩）；lossPct：每段掉包率 */
    data class Result(val pingMs: Int, val okMbps: Int, val lossPct: List<Float>, val suggest: Int) {
        val topReached: Boolean get() = okMbps == STEPS_MBPS.last()
    }

    private val _state = MutableStateFlow<State>(State.Idle)
    val state: StateFlow<State> = _state

    fun packetsFor(mbps: Int): Int = (mbps.toLong() * 1_000_000 / 8 * STEP_MS / 1000 / PACKET).toInt()

    /** 依結果建議傳送方式（對應 Prefs.viewQuality）：0 圖片、1 省流量、2 一般、3 流暢、4 高畫質、5 超清 */
    fun analyze(pingMs: Int, sent: IntArray, recv: IntArray): Result {
        val loss = STEPS_MBPS.indices.map { i ->
            val s = sent.getOrElse(i) { 0 }
            if (s <= 0) 100f else ((s - recv.getOrElse(i) { 0 }).coerceAtLeast(0) * 100f / s)
        }
        var ok = 0
        for (i in STEPS_MBPS.indices) {
            if (loss[i] <= 5f) ok = STEPS_MBPS[i] else break
        }
        // 畫面動起來時位元率最高到設定值的 1.5 倍，所以留一倍以上的餘裕
        val suggest = when {
            ok >= 25 && pingMs < 150 -> 5
            ok >= 12 && pingMs < 150 -> 4
            ok >= 6 && pingMs < 150 -> 3
            ok >= 3 -> 2
            ok >= 1 -> 1
            else -> 0
        }
        return Result(pingMs, ok, loss, suggest)
    }

    fun qualityName(q: Int): String = when (q) {
        0 -> "圖片"
        1 -> "省流量"
        3 -> "流暢"
        4 -> "高畫質"
        5 -> "超清"
        else -> "一般"
    }

    suspend fun run() {
        if (_state.value is State.Running) return
        _state.value = State.Running("測延遲…", 0f)
        _state.value = try {
            withContext(Dispatchers.IO) { measure() }
        } catch (e: Exception) {
            State.Failed("測試失敗：${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun measure(): State {
        val id = Random.nextInt(1, Int.MAX_VALUE)
        DatagramSocket(PORT).use { sock ->
            sock.receiveBufferSize = 4 * 1024 * 1024
            val buf = ByteArray(2048)
            val pkt = DatagramPacket(buf, buf.size)
            fun recv(timeoutMs: Int): ByteBuffer? {
                sock.soTimeout = timeoutMs.coerceAtLeast(1)
                return try {
                    pkt.setData(buf)
                    sock.receive(pkt)
                    ByteBuffer.wrap(buf, 0, pkt.length).order(ByteOrder.LITTLE_ENDIAN)
                        .takeIf { pkt.length >= 24 && buf[0] == 'N'.code.toByte() && buf[1] == 'T'.code.toByte() && it.getInt(4) == id }
                } catch (_: SocketTimeoutException) {
                    null
                }
            }

            // 1. 延遲：送 5 次，取中位數
            val rtts = mutableListOf<Int>()
            repeat(5) { n ->
                val t = SystemClock.elapsedRealtime()
                if (!PanelRepository.quietRemote("nettest", "p,$id,$t")) {
                    return State.Failed("還沒連上主控台")
                }
                val deadline = t + 1000
                while (SystemClock.elapsedRealtime() < deadline) {
                    val b = recv((deadline - SystemClock.elapsedRealtime()).toInt()) ?: continue
                    if (b.get(3).toInt() == 1 && b.getLong(13) == t) {
                        rtts += (SystemClock.elapsedRealtime() - t).toInt()
                        break
                    }
                }
                _state.value = State.Running("測延遲…", (n + 1) * 0.04f)
            }
            if (rtts.isEmpty()) {
                return State.Failed("主控台沒有回應。請確認電腦上的主控台是新版、手機已連上。")
            }
            val ping = rtts.sorted()[rtts.size / 2]

            // 2. 速度：主控台依序加速送出
            val recvCount = IntArray(STEPS_MBPS.size)
            var sent: IntArray? = null
            PanelRepository.quietRemote("nettest", "b,$id")
            val start = SystemClock.elapsedRealtime()
            val total = STEPS_MBPS.size * (STEP_MS + 60) + 1500L
            var lastUi = 0L
            while (SystemClock.elapsedRealtime() - start < total + 2000) {
                val b = recv(300)
                val now = SystemClock.elapsedRealtime()
                if (b != null) {
                    when (b.get(3).toInt()) {
                        2 -> b.get(8).toInt().let { s -> if (s in recvCount.indices) recvCount[s]++ }
                        3 -> if (pkt.length >= 24 + 4 * STEPS_MBPS.size) {
                            sent = IntArray(STEPS_MBPS.size) { i -> b.getInt(24 + 4 * i) }
                            break
                        }
                    }
                }
                if (now - lastUi > 150) {
                    lastUi = now
                    val p = 0.2f + 0.8f * ((now - start).toFloat() / total).coerceIn(0f, 1f)
                    _state.value = State.Running("測速度…", p)
                }
                // 已經超過預期時間又什麼都沒收到，就不必再等
                if (b == null && now - start > total && recvCount.sum() == 0) break
            }
            if (recvCount.sum() == 0) {
                return State.Failed("延遲 $ping ms，但收不到測速資料（可能被網路擋下 UDP $PORT）。")
            }
            val s = sent ?: IntArray(STEPS_MBPS.size) { packetsFor(STEPS_MBPS[it]) }
            return State.Done(analyze(ping, s, recvCount))
        }
    }
}
