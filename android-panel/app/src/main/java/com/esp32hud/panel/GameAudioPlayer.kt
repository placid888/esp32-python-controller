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
import java.util.concurrent.LinkedBlockingDeque
import java.util.concurrent.TimeUnit

/**
 * 收聽主控台串流的遊戲聲音（UDP 8890）。
 *
 * 封包：`'G' 'A' 版本 聲道數 取樣率(u32) 序號(u32)` + i16 PCM（小端序），格式見主控台 game_audio.rs。
 * 收和播分成兩條執行緒：收音執行緒把封包解成 PCM 放進佇列，播放執行緒先攢夠 [PREBUFFER_MS]
 * 才開始播，之後持續寫入。網路一陣一陣到（行動網路、Tailscale 常見）也不會斷斷續續；
 * 佇列超過 [MAX_QUEUE_MS] 就丟最舊的，讓延遲維持在低點。
 */
object GameAudioPlayer {
    const val PORT = 8890
    private const val PREBUFFER_MS = 150
    private const val MAX_QUEUE_MS = 450
    private const val IDLE_RESET_MS = 1500L

    data class Status(
        val running: Boolean = false,
        val receiving: Boolean = false,
        val rate: Int = 0,
        val channels: Int = 0,
        val lastRxMs: Long = 0,
        /** 佇列太長丟掉的封包數 */
        val dropped: Long = 0,
        val error: String = "",
        /** 最近 0.5 秒收到的最大音量（0~100%，放大前） */
        val level: Int = 0,
        /** 播放頭卡住或寫入失敗而重建播放器的次數 */
        val rebuilds: Int = 0,
        /** 收到的聲音量佔即時所需的百分比（100% 表示網路跟得上） */
        val rxPercent: Int = 0,
        /** 佇列裡等著播的聲音長度 */
        val queuedMs: Int = 0,
        /** 播放器是否正在播 */
        val playing: Boolean = false,
        /** 播放器累計斷音（沒資料可播）次數 */
        val underruns: Int = 0,
        /** 已寫進播放器的秒數 */
        val playedSec: Int = 0,
        /** 最近一次寫入錯誤碼（0 表示沒有） */
        val writeErr: Int = 0,
    )

    private class Chunk(val rate: Int, val ch: Int, val pcm: ShortArray)

    private val _status = MutableStateFlow(Status())
    val status: StateFlow<Status> = _status.asStateFlow()

    @Volatile private var rxThread: Thread? = null
    @Volatile private var playThread: Thread? = null
    @Volatile private var socket: DatagramSocket? = null
    @Volatile private var volume = 0.9f
    @Volatile private var boost = 1

    private val queue = LinkedBlockingDeque<Chunk>()

    // 播放執行緒回報給狀態列的數字
    @Volatile private var pPlaying = false
    @Volatile private var pUnderruns = 0
    @Volatile private var pRebuilds = 0
    @Volatile private var pWrittenFrames = 0L
    @Volatile private var pWriteErr = 0
    @Volatile private var pError = ""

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

    /** 佇列裡的聲音有幾毫秒；每塊給（幀數, 取樣率），各塊可能不同格式 */
    fun queuedMs(chunks: Iterable<Pair<Int, Int>>): Int {
        var ms = 0L
        for ((frames, rate) in chunks) if (rate > 0) ms += frames * 1000L / rate
        return ms.toInt()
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
        if (rxThread != null) return
        queue.clear()
        pPlaying = false
        pUnderruns = 0
        pRebuilds = 0
        pWrittenFrames = 0
        pWriteErr = 0
        pError = ""
        _status.value = Status(running = true)
        val rx = Thread({ receiveLoop() }, "game-audio-rx")
        val play = Thread({ playLoop() }, "game-audio-play")
        rx.isDaemon = true
        play.isDaemon = true
        rxThread = rx
        playThread = play
        rx.start()
        play.start()
    }

    @Synchronized
    fun stop() {
        rxThread = null
        playThread?.interrupt()
        playThread = null
        socket?.close()
        socket = null
        queue.clear()
        _status.value = Status()
    }

    private fun queuedMsNow(): Int = queuedMs(queue.map { (it.pcm.size / it.ch) to it.rate })

    private fun receiveLoop() {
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
            rxThread = null
            return
        }
        socket = s
        val buf = ByteArray(2048)
        val pkt = DatagramPacket(buf, buf.size)
        var dropped = 0L
        var lastStatusMs = 0L
        var lastRx = 0L
        var peakWin = 0
        var framesWin = 0L
        var winStart = System.currentTimeMillis()
        var rate = 0
        var ch = 0
        var rxPercent = 0
        try {
            while (rxThread === me) {
                try {
                    s.receive(pkt)
                } catch (_: SocketTimeoutException) {
                    if (lastRx != 0L && System.currentTimeMillis() - lastRx > IDLE_RESET_MS) {
                        _status.value = _status.value.copy(receiving = false, playing = pPlaying)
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
                val count = (n - 12) / 2 / pc * pc
                if (count <= 0) continue
                lastRx = System.currentTimeMillis()
                if (lastRx - winStart > 5000) {
                    // 斷了一陣子才又收到：重新起算速率
                    framesWin = 0
                    winStart = lastRx
                }
                rate = pr
                ch = pc
                val pcm = ShortArray(count)
                ByteBuffer.wrap(buf, 12, count * 2).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer().get(pcm, 0, count)
                peakWin = maxOf(peakWin, amplify(pcm, count, boost))
                framesWin += count / pc
                queue.offerLast(Chunk(pr, pc, pcm))
                // 延遲太大：丟最舊的，追上即時
                while (queuedMsNow() > MAX_QUEUE_MS) {
                    if (queue.pollFirst() == null) break
                    dropped++
                }
                val now = lastRx
                if (now - winStart >= 2000) {
                    rxPercent = (framesWin * 100_000 / ((now - winStart) * rate)).toInt()
                    framesWin = 0
                    winStart = now
                }
                if (now - lastStatusMs > 500) {
                    lastStatusMs = now
                    _status.value = Status(
                        running = true,
                        receiving = true,
                        rate = rate,
                        channels = ch,
                        lastRxMs = now,
                        dropped = dropped,
                        error = pError,
                        level = peakWin * 100 / 32768,
                        rebuilds = pRebuilds,
                        rxPercent = rxPercent,
                        queuedMs = queuedMsNow(),
                        playing = pPlaying,
                        underruns = pUnderruns,
                        playedSec = (pWrittenFrames / rate).toInt(),
                        writeErr = pWriteErr,
                    )
                    peakWin = 0
                }
            }
        } catch (e: Exception) {
            if (rxThread === me) _status.value = _status.value.copy(error = e.message ?: "串流中斷")
        } finally {
            s.close()
            if (rxThread === me) rxThread = null
        }
    }

    private fun playLoop() {
        val me = Thread.currentThread()
        var track: AudioTrack? = null
        var rate = 0
        var ch = 0
        var started = false
        var writtenFrames = 0L
        var lastData = System.currentTimeMillis()
        var lastHead = -1L
        var headMovedAt = 0L
        fun release() {
            try {
                track?.stop()
            } catch (_: Exception) {
            }
            track?.release()
            track = null
            started = false
            writtenFrames = 0
            lastHead = -1
            pPlaying = false
        }
        fun begin(t: AudioTrack) {
            t.play()
            started = true
            pPlaying = true
            headMovedAt = System.currentTimeMillis()
        }
        try {
            while (playThread === me) {
                val c = queue.pollFirst(300, TimeUnit.MILLISECONDS)
                val now = System.currentTimeMillis()
                if (c == null) {
                    // 串流停了：放掉播放器，下次有聲音再重新攢緩衝
                    if (track != null && now - lastData > IDLE_RESET_MS) release()
                    continue
                }
                lastData = now
                if (track == null || c.rate != rate || c.ch != ch) {
                    release()
                    rate = c.rate
                    ch = c.ch
                    val t = try {
                        newTrack(rate, ch)
                    } catch (e: Exception) {
                        pError = "播放器建立失敗：${e.message}"
                        continue
                    }
                    if (t.state != AudioTrack.STATE_INITIALIZED) {
                        t.release()
                        pError = "播放器初始化失敗"
                        continue
                    }
                    pError = ""
                    track = t
                }
                val t = track ?: continue
                t.setVolume(volume)
                var off = 0
                var fullSince = 0L
                var failed = false
                while (off < c.pcm.size && playThread === me) {
                    val w = t.write(c.pcm, off, c.pcm.size - off, AudioTrack.WRITE_NON_BLOCKING)
                    if (w < 0) {
                        pWriteErr = w
                        failed = true
                        break
                    }
                    off += w
                    writtenFrames += w / ch
                    if (!started && writtenFrames * 1000 / rate >= PREBUFFER_MS) begin(t)
                    if (w == 0) {
                        // 播放器滿了：還沒開始就先開始，已開始就等它播掉一些
                        if (!started) begin(t)
                        val tn = System.currentTimeMillis()
                        if (fullSince == 0L) fullSince = tn
                        if (tn - fullSince > 1000) break
                        Thread.sleep(5)
                    } else {
                        fullSince = 0L
                    }
                }
                pWrittenFrames = writtenFrames
                if (failed) {
                    release()
                    pRebuilds++
                    continue
                }
                if (started) {
                    val head = t.playbackHeadPosition.toLong() and 0xFFFF_FFFFL
                    val tn = System.currentTimeMillis()
                    if (head != lastHead) {
                        lastHead = head
                        headMovedAt = tn
                    } else if (tn - headMovedAt > 1000) {
                        // 播放頭超過 1 秒沒動：播放器被系統卡住，重建
                        release()
                        pRebuilds++
                        continue
                    }
                    pUnderruns = t.underrunCount
                }
            }
        } catch (_: InterruptedException) {
        } catch (e: Exception) {
            pError = e.message ?: "播放中斷"
        } finally {
            release()
        }
    }

    private fun newTrack(rate: Int, ch: Int): AudioTrack {
        val mask = if (ch == 2) AudioFormat.CHANNEL_OUT_STEREO else AudioFormat.CHANNEL_OUT_MONO
        val min = AudioTrack.getMinBufferSize(rate, mask, AudioFormat.ENCODING_PCM_16BIT)
        // 緩衝放得下約 0.4 秒；延遲由佇列上限控制
        val size = maxOf(min, rate * ch * 2 * 4 / 10)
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
            .build()
    }
}
