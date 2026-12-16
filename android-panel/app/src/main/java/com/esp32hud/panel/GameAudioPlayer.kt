package com.esp32hud.panel

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * 收聽主控台串流的遊戲聲音（UDP 8890）。
 *
 * 封包：`'G' 'A' 版本 聲道數 取樣率(u32) 序號(u32)` + i16 PCM（小端序），格式見主控台 game_audio.rs。
 * 只收目前主控台 IP 送來的封包；緩衝超過 [MAX_LAG_MS] 就丟掉新封包，讓延遲維持在低點。
 */
object GameAudioPlayer {
    const val PORT = 8890
    private const val START_MS = 60
    private const val MAX_LAG_MS = 160

    data class Status(
        val running: Boolean = false,
        val receiving: Boolean = false,
        val rate: Int = 0,
        val channels: Int = 0,
        val lastRxMs: Long = 0,
        val dropped: Long = 0,
        val error: String = "",
        /** 最近 0.5 秒收到的最大音量（0~100%，放大前） */
        val level: Int = 0,
        /** 播放頭卡住而重建播放器的次數 */
        val rebuilds: Int = 0,
    )

    private val _status = MutableStateFlow(Status())
    val status: StateFlow<Status> = _status.asStateFlow()

    @Volatile private var thread: Thread? = null
    @Volatile private var socket: DatagramSocket? = null
    @Volatile private var volume = 0.9f
    @Volatile private var boost = 1

    fun setVolume(percent: Int) {
        volume = (percent.coerceIn(0, 100) / 100f)
    }

    /** 聲音放大倍數（1、2、4），超過上限會削峰 */
    fun setBoost(x: Int) {
        boost = x.coerceIn(1, 8)
    }

    /** 放大並削峰；回傳放大前的最大振幅 */
    fun amplify(samples: ShortArray, n: Int, gain: Int): Int {
        var peak = 0
        for (i in 0 until n) {
            val v = samples[i].toInt()
            val a = if (v < 0) -v else v
            if (a > peak) peak = a
            if (gain != 1) samples[i] = (v * gain).coerceIn(-32768, 32767).toShort()
        }
        return peak
    }

    /** 用和遊戲聲音相同的播放方式響一聲，確認手機這端出得了聲音 */
    fun testTone() {
        Thread({
            val rate = 24_000
            val n = rate * 6 / 10
            val pcm = ShortArray(n) { i ->
                val env = minOf(1.0, minOf(i, n - i) / 1200.0)
                (Math.sin(2 * Math.PI * 660 * i / rate) * 12_000 * env).toInt().toShort()
            }
            val t = newTrack(rate, 1)
            t.setVolume(volume)
            t.write(pcm, 0, n)
            t.play()
            Thread.sleep(900)
            t.release()
        }, "game-audio-test").start()
    }

    @Synchronized
    fun start() {
        if (thread != null) return
        val t = Thread({ loop() }, "game-audio")
        t.isDaemon = true
        thread = t
        _status.value = Status(running = true)
        t.start()
    }

    @Synchronized
    fun stop() {
        thread = null
        socket?.close()
        socket = null
        _status.value = Status()
    }

    private fun loop() {
        val me = Thread.currentThread()
        val s = try {
            DatagramSocket(null).apply {
                reuseAddress = true
                soTimeout = 500
                receiveBufferSize = 256 * 1024
                bind(InetSocketAddress(PORT))
            }
        } catch (e: Exception) {
            _status.value = Status(running = true, error = "無法開啟 UDP $PORT：${e.message}")
            thread = null
            return
        }
        socket = s
        val buf = ByteArray(2048)
        val pkt = DatagramPacket(buf, buf.size)
        var track: AudioTrack? = null
        var rate = 0
        var ch = 0
        var written = 0L
        var playing = false
        var dropped = 0L
        var lastStatusMs = 0L
        var lastRx = 0L
        val pcm = ShortArray(1024)
        var peakWin = 0
        var lastHead = -1L
        var headMovedAt = 0L
        var rebuilds = 0
        try {
            while (thread === me) {
                try {
                    s.receive(pkt)
                } catch (_: SocketTimeoutException) {
                    // 串流停了：放掉播放器，下次有聲音再重新開始
                    if (track != null && System.currentTimeMillis() - lastRx > 1500) {
                        track.release()
                        track = null
                        playing = false
                        written = 0
                        _status.value = _status.value.copy(receiving = false)
                    }
                    continue
                }
                val peer = PanelRepository.state.value.peer
                if (peer.isNotEmpty() && pkt.address.hostAddress != peer) continue
                val n = pkt.length
                if (n < 14 || buf[0] != 'G'.code.toByte() || buf[1] != 'A'.code.toByte() || buf[2] != 1.toByte()) continue
                val bb = ByteBuffer.wrap(buf, 0, n).order(ByteOrder.LITTLE_ENDIAN)
                val pc = buf[3].toInt()
                val pr = bb.getInt(4)
                if (pc !in 1..2 || pr !in 8_000..96_000) continue
                lastRx = System.currentTimeMillis()
                if (track == null || pr != rate || pc != ch) {
                    track?.release()
                    rate = pr
                    ch = pc
                    track = newTrack(rate, ch)
                    written = 0
                    playing = false
                }
                val t = track ?: continue
                val frames = (n - 12) / 2 / ch
                val count = minOf(frames * ch, pcm.size)
                ByteBuffer.wrap(buf, 12, count * 2).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer().get(pcm, 0, count)
                peakWin = maxOf(peakWin, amplify(pcm, count, boost))
                // 播放頭位置是 32 位元無號數
                val played = t.playbackHeadPosition.toLong() and 0xFFFF_FFFFL
                if (played != lastHead) {
                    lastHead = played
                    headMovedAt = lastRx
                } else if (playing && lastRx - headMovedAt > 1000) {
                    // 播放頭超過 1 秒沒動：播放器被系統卡住，重建
                    t.release()
                    track = newTrack(rate, ch)
                    written = 0
                    playing = false
                    lastHead = -1
                    headMovedAt = lastRx
                    rebuilds++
                    continue
                }
                val lagMs = (written - played) * 1000 / rate
                if (playing && lagMs > MAX_LAG_MS) {
                    dropped++
                } else {
                    t.setVolume(volume)
                    val w = t.write(pcm, 0, count, AudioTrack.WRITE_NON_BLOCKING)
                    if (w > 0) written += w / ch
                    if (!playing && written * 1000 / rate >= START_MS) {
                        t.play()
                        playing = true
                        headMovedAt = lastRx
                    }
                }
                if (lastRx - lastStatusMs > 500) {
                    lastStatusMs = lastRx
                    _status.value = Status(true, true, rate, ch, lastRx, dropped, "", peakWin * 100 / 32768, rebuilds)
                    peakWin = 0
                }
            }
        } catch (e: Exception) {
            if (thread === me) _status.value = _status.value.copy(error = e.message ?: "串流中斷")
        } finally {
            track?.release()
            s.close()
            if (thread === me) thread = null
        }
    }

    private fun newTrack(rate: Int, ch: Int): AudioTrack {
        val mask = if (ch == 2) AudioFormat.CHANNEL_OUT_STEREO else AudioFormat.CHANNEL_OUT_MONO
        val min = AudioTrack.getMinBufferSize(rate, mask, AudioFormat.ENCODING_PCM_16BIT)
        // 緩衝放得下約 0.3 秒，實際延遲由 MAX_LAG_MS 控制
        val size = maxOf(min, rate * ch * 2 * 3 / 10)
        return AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_GAME)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build()
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(rate)
                    .setChannelMask(mask)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .build()
            )
            .setBufferSizeInBytes(size)
            .setTransferMode(AudioTrack.MODE_STREAM)
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .build()
    }
}
