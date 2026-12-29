package com.esp32hud.panel

import android.os.Build
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.SocketTimeoutException
import java.util.concurrent.atomic.AtomicInteger

/**
 * UDP 8889：接收主控台推送、回應探測、送出觸控事件。
 * 只接受帶正確配對碼 `"k"` 的封包；ping／discover_cyd 例外（只回 pong）。
 */
class UdpLink(
    private val scope: CoroutineScope,
    private val onSignals: (List<Signal>) -> Unit,
) : PanelSender {
    private var socket: DatagramSocket? = null
    private var job: Job? = null
    @Volatile private var peer: InetSocketAddress? = null
    // 每次啟動從隨機序號開始：App 重開後不會撞上主控台 10 秒內記住的舊序號而被當成重送略過
    private val seq = AtomicInteger(kotlin.random.Random.nextInt(1, 1_000_000_000))
    @Volatile private var pendingSeq = 0
    /** 遙控指令等待 ack 的序號 */
    private val reliablePending = java.util.concurrent.ConcurrentHashMap.newKeySet<Int>()

    var lastError: String = ""
        private set

    fun start() {
        if (job != null) return
        job = scope.launch(Dispatchers.IO) {
            while (isActive) {
                try {
                    val s = DatagramSocket(null).apply {
                        reuseAddress = true
                        broadcast = true
                        soTimeout = 500
                        // 收攻略時一次來一串，太小會掉
                        runCatching { receiveBufferSize = 512 * 1024 }
                        bind(InetSocketAddress(Protocol.PORT))
                    }
                    socket = s
                    lastError = ""
                    receiveLoop(s)
                } catch (e: Exception) {
                    lastError = e.message ?: e.javaClass.simpleName
                    delay(2_000)
                } finally {
                    socket?.close()
                    socket = null
                }
            }
        }
    }

    fun stop() {
        job?.cancel()
        job = null
        socket?.close()
        socket = null
    }

    private suspend fun receiveLoop(s: DatagramSocket) {
        // 戰報分析、技能計算一包可能超過 4KB：用 UDP 上限，避免被截斷
        val buf = ByteArray(65_507)
        while (scope.isActive && !s.isClosed) {
            val pkt = DatagramPacket(buf, buf.size)
            try {
                s.receive(pkt)
            } catch (_: SocketTimeoutException) {
                continue
            }
            val text = String(pkt.data, 0, pkt.length, Charsets.UTF_8)
            val from = InetSocketAddress(pkt.address, pkt.port)
            for (line in text.lineSequence()) {
                handleLine(s, line, from)
            }
        }
    }

    private fun handleLine(s: DatagramSocket, line: String, from: InetSocketAddress) {
        val obj = Protocol.parse(line) ?: return
        val prefs = PanelRepository.prefs.value
        val keyOk = obj.optString("k") == prefs.pair
        if (Protocol.isProbe(obj)) {
            val pairing = System.currentTimeMillis() < PanelRepository.pairingUntil.value
            val reply = Protocol.pong(deviceName(), localIp(), if (pairing) prefs.pair else null)
            send(s, reply, from)
            if (!keyOk) return
        }
        if (!keyOk) return
        peer = from
        PanelRepository.setPeer(from.address.hostAddress ?: "")
        val signals = PanelRepository.reduce { Protocol.apply(it, obj, System.currentTimeMillis()) }
        for (sig in signals) {
            if (sig is Signal.Acked && sig.seq == pendingSeq) {
                pendingSeq = 0
                PanelRepository.setStop(StopState.CONFIRMED)
            }
            if (sig is Signal.Acked) reliablePending.remove(sig.seq)
        }
        if (signals.isNotEmpty()) onSignals(signals)
    }

    override fun sendEvent(name: String, value: String?, critical: Boolean, reliable: Boolean): Boolean {
        val target = peer ?: run {
            if (critical) PanelRepository.setStop(StopState.FAILED)
            return false
        }
        scope.launch(Dispatchers.IO) {
            val s = socket ?: return@launch
            if (!critical && reliable) {
                // 遙控指令：帶序號重送直到 ack（主控台會依序號去重，不會重複執行）
                val n = seq.getAndIncrement()
                reliablePending.add(n)
                val raw = Protocol.event(name, value, n, PanelRepository.prefs.value.pair)
                repeat(6) {
                    if (n !in reliablePending) return@launch
                    send(s, raw, target)
                    delay(300)
                }
                reliablePending.remove(n)
                return@launch
            }
            if (!critical) {
                send(s, Protocol.event(name, value, 0, PanelRepository.prefs.value.pair), target)
                return@launch
            }
            // 關鍵事件：帶序號重送直到主控台回 ack（最多約 3 秒）
            val n = seq.getAndIncrement()
            pendingSeq = n
            PanelRepository.setStop(StopState.SENDING)
            val raw = Protocol.event(name, value, n, PanelRepository.prefs.value.pair)
            repeat(8) {
                if (pendingSeq != n) return@launch
                send(s, raw, target)
                delay(400)
            }
            if (pendingSeq == n) {
                pendingSeq = 0
                PanelRepository.setStop(StopState.FAILED)
            }
        }
        return true
    }

    private fun send(s: DatagramSocket, raw: String, to: InetSocketAddress) {
        try {
            val bytes = raw.toByteArray(Charsets.UTF_8)
            s.send(DatagramPacket(bytes, bytes.size, to))
        } catch (_: Exception) {
        }
    }

    companion object {
        fun deviceName(): String = "Android ${Build.MODEL}".take(32)

        fun localIp(): String = try {
            NetworkInterface.getNetworkInterfaces().toList()
                .filter { it.isUp && !it.isLoopback }
                .flatMap { it.inetAddresses.toList() }
                .firstOrNull { it is Inet4Address && it.isSiteLocalAddress }
                ?.hostAddress ?: "0.0.0.0"
        } catch (_: Exception) {
            "0.0.0.0"
        }
    }
}
